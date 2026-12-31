//! Host für Erweiterungen: `App` beantwortet die Host-Operationen (Faden der Oberfläche); `AppShared` die
//! nebenläufigen (Ereignisse, Aufträge, Befehlszeilen-Sitzungen mit Zugangsscheinen, SNMP, externe Programme).

use std::sync::{Arc, Mutex};

use rj_core::{Node, Protocol};
use rj_plugin_api::{CliOptions, CliTicket, DeviceInfo, DialogStep, Host, HostShared};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::app::App;
use crate::overview::inventory::Inventory;
use crate::cli_service::CliService;
use crate::jobs::ExternalJobs;
use crate::sessions::UiEvent;

fn empty_payload() -> rj_ipc::msg::CredentialPayload {
    rj_ipc::msg::CredentialPayload { username: String::new(), domain: None, password: rj_ipc::msg::SecretBytes(Vec::new()), private_key: None }
}

/// Adresse und Port aus einer Adresse oder URL (`https://host:8443/pfad`, `[::1]:443`, `host`).
fn split_host(raw: &str, port: Option<u16>) -> (String, Option<u16>) {
    let s = raw.trim();
    let s = s.split_once("://").map(|(_, r)| r).unwrap_or(s);
    let s = s.split(['/', '?', '#']).next().unwrap_or_default();
    let s = s.rsplit_once('@').map(|(_, r)| r).unwrap_or(s);
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((h, tail)) = rest.split_once(']') {
            let p = tail.strip_prefix(':').and_then(|p| p.parse().ok());
            return (h.to_string(), port.or(p));
        }
    }
    match s.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), port.or(p.parse().ok())),
        _ => (s.to_string(), port),
    }
}

fn id_of(a: &Value, k: &str) -> Result<Uuid, String> {
    a.get(k).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| format!("{k}: keine Kennung"))
}

/// Nebenläufiger Zugang (für Fäden der Erweiterungen).
pub struct AppShared {
    pub events: Arc<Mutex<Vec<UiEvent>>>,
    pub jobs: Arc<Mutex<ExternalJobs>>,
    pub cli: Arc<CliService>,
    pub cfgstores: Arc<crate::cfgstore::CfgStores>,
    /// Nachzuholende Host-Operationen (im Faden der Oberfläche, nächstes `poll`).
    pub deferred: Arc<Mutex<Vec<(String, Value)>>>,
}

impl HostShared for AppShared {
    fn call(&self, op: &str, a: Value) -> Result<Value, String> {
        match op {
            "event" => {
                let e = UiEvent::JobResult { job: a["job"].as_u64().unwrap_or(0), kind: a["kind"].as_str().unwrap_or_default().into(), target: a["target"].as_str().unwrap_or_default().into(), json: a["json"].as_str().unwrap_or("{}").into() };
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(e);
                Ok(Value::Null)
            }
            "tree_changed" => {
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::TreeChanged);
                Ok(Value::Null)
            }
            "defer" => {
                self.deferred.lock().unwrap_or_else(|e| e.into_inner()).push((a["op"].as_str().unwrap_or_default().to_string(), a["args"].clone()));
                Ok(Value::Null)
            }
            "maintenance_begin" => Ok(json!(self.jobs.lock().unwrap_or_else(|e| e.into_inner()).maintenance_begin())),
            "maintenance_end" => {
                self.jobs.lock().unwrap_or_else(|e| e.into_inner()).maintenance_end(a.as_u64().ok_or("Kennung fehlt")?);
                Ok(Value::Null)
            }
            "job_begin" => {
                let id = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).begin(a["label"].as_str().unwrap_or("Erweiterung"));
                // Statusleiste sofort nachführen (bisher erst beim Ende einer Aufgabe).
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::JobsChanged);
                Ok(json!({ "id": id }))
            }
            "job_end" => {
                self.jobs.lock().unwrap_or_else(|e| e.into_inner()).end(a["id"].as_u64().unwrap_or(0));
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::JobsChanged);
                Ok(Value::Null)
            }
            "job_label" => {
                self.jobs.lock().unwrap_or_else(|e| e.into_inner()).set_label(a["id"].as_u64().unwrap_or(0), a["label"].as_str().unwrap_or_default());
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::JobsChanged);
                Ok(Value::Null)
            }
            "job_cancelled" => Ok(json!(self.jobs.lock().unwrap_or_else(|e| e.into_inner()).cancelled(a["id"].as_u64().unwrap_or(0)))),
            "cli_run" => {
                let steps: Vec<DialogStep> = serde_json::from_value(a["steps"].clone()).map_err(|e| e.to_string())?;
                let opts: CliOptions = serde_json::from_value(a["options"].clone()).unwrap_or_default();
                let jobs = self.jobs.clone();
                let out = self.cli.run_abbrechbar(CliTicket(a["ticket"].as_u64().unwrap_or(0)), &steps, &opts, move |id| jobs.lock().unwrap_or_else(|e| e.into_inner()).cancelled(id))?;
                serde_json::to_value(out).map_err(|e| e.to_string())
            }
            "cli_abort" => {
                self.cli.abort(CliTicket(a["ticket"].as_u64().unwrap_or(0)));
                Ok(Value::Null)
            }
            "ps_run" => self.cli.ps_run(CliTicket(a["ticket"].as_u64().unwrap_or(0)), a["script"].as_str().unwrap_or_default()),
            "cli_ticket_info" => Ok(self.cli.info(CliTicket(a["ticket"].as_u64().unwrap_or(0)))),
            "file_list" | "file_get" | "file_put" | "file_mkdir" => {
                let proto = a["protocol"].as_str().unwrap_or("sftp");
                self.cli.file_op(CliTicket(a["ticket"].as_u64().unwrap_or(0)), proto, &op[5..], &a)
            }
            "ssh_host_keys" => crate::hostkeys::read(a["host"].as_str().unwrap_or_default(), a["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(22)),
            "http_request" => self.cli.http(CliTicket(a["ticket"].as_u64().unwrap_or(0)), &a),
            "snmp_walk" => {
                let max = a["max"].as_u64().unwrap_or(500).min(5000) as usize;
                self.cli.snmp_walk(CliTicket(a["ticket"].as_u64().unwrap_or(0)), a["host"].as_str().unwrap_or_default(), a["prefix"].as_str().unwrap_or_default(), max)
            }
            "snmp_get" => {
                let oids: Vec<String> = a["oids"].as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                self.cli.snmp_get(CliTicket(a["ticket"].as_u64().unwrap_or(0)), a["host"].as_str().unwrap_or_default(), &oids)
            }
            "run_external" => {
                let args: Vec<String> = a["args"].as_array().map(|l| l.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let env = a["env"].as_object().cloned().unwrap_or_default();
                self.cli.run_external(CliTicket(a["ticket"].as_u64().unwrap_or(0)), a["program"].as_str().unwrap_or_default(), &args, &env, a["cwd"].as_str().unwrap_or_default(), a["log"].as_str().unwrap_or_default(), a["stdin"].as_str()).map(|pid| json!({ "pid": pid }))
            }
            "external_stop" => {
                self.cli.external_stop(a["pid"].as_u64().unwrap_or(0) as u32);
                Ok(Value::Null)
            }
            "external_state" => Ok(self.cli.external_state(a["pid"].as_u64().unwrap_or(0) as u32)),
            "text" => Ok(json!(crate::texts::text(a["key"].as_str().unwrap_or_default()))),
            "cfgstore_close" => {
                self.cfgstores.close(a["handle"].as_u64().unwrap_or(0));
                Ok(Value::Null)
            }
            op if op.starts_with("cfgstore_") => self.cfgstores.call(op, &a),
            _ => Err(format!("Unbekannte Host-Operation „{op}“")),
        }
    }
}

fn target_mut(folder: &mut rj_core::Folder, id: Uuid) -> Option<&mut rj_core::Target> {
    folder.children.iter_mut().find_map(|node| match node {
        Node::Folder(child) => target_mut(child, id),
        Node::Target(t) if t.id == id => Some(t),
        _ => None,
    })
}

fn set_role(folder: &mut rj_core::Folder, id: Uuid, device: Option<&DeviceInfo>) -> bool {
    let Some(t) = target_mut(folder, id) else { return false };
    match device {
        Some(d) => { t.extra.insert("device_role".into(), json!(d)); }
        None => { t.extra.remove("device_role"); }
    }
    true
}

const MIGRATION: &str = "_migration16";

/// In der KDBX steht nur eine zufällige Kennung, kein Benutzer- oder Rechnername.
/// Kopiert man die KDBX in ein anderes Profil, darf es nichts nachimportieren.
#[derive(serde::Serialize, serde::Deserialize)]
struct Migration {
    profile: Uuid,
    done: std::collections::BTreeSet<String>,
}

fn migration_profile(path: &std::path::Path, create: bool) -> std::io::Result<Option<Uuid>> {
    use rj_core::fsutil::{WriteLock, atomic_write_locked};
    let file = path.with_added_extension("profile-id");
    if !file.try_exists()? {
        if !create { return Ok(None); }
        if let Some(parent) = file.parent() { std::fs::create_dir_all(parent)?; }
        let _lock = WriteLock::try_acquire(&file)?;
        if !file.try_exists()? {
            atomic_write_locked(&file, Uuid::new_v4().to_string().as_bytes())?;
        }
    }
    Uuid::parse_str(&std::fs::read_to_string(file)?).map(Some).map_err(std::io::Error::other)
}

impl App {
    pub(crate) fn restore_portable(&mut self) -> Result<(), String> {
        self.restore_from(&crate::plugins::all())
    }

    fn restore_from(&mut self, plugins: &[&dyn crate::plugins::Plugin]) -> Result<(), String> {
        let migrate = self.vault.as_ref().is_some_and(|v| v.index().original_version < 16 && !v.index().read_only);
        let mut state = self.index.portable.get(MIGRATION)
            .and_then(|v| serde_json::from_value::<Migration>(v.clone()).ok());
        let writable = self.vault.as_ref().is_some_and(|v| !v.index().read_only);
        let profile = match self.config_path.as_deref() {
            Some(path) if migrate => migration_profile(path, true)
                .map_err(|e| format!("Profil für Datenübernahme: {e}"))?,
            // Ohne eindeutige Zuordnung bleibt eine aktuelle KDBX benutzbar,
            // aber lokale Altdaten dürfen nicht nachgetragen werden.
            Some(path) if writable && state.is_some() => migration_profile(path, false).ok().flatten(),
            _ => None,
        };
        if migrate && state.is_none() {
            state = profile.map(|profile| Migration { profile, done: Default::default() });
        }
        let own = state.as_ref().is_some_and(|s| Some(s.profile) == profile);
        let mut scan_inventory = migrate;
        let mut identified = std::collections::HashMap::<Uuid, DeviceInfo>::new();
        self.portable_keys.clear();
        for plugin in plugins {
            let keys = match plugin.handle(self, "portable_keys", &Value::Null) {
                Some(Ok(v)) => match serde_json::from_value::<Vec<String>>(v) {
                    Ok(keys) => Some(keys),
                    Err(_) => continue,
                },
                Some(Err(_)) => continue,
                None => None,
            };
            if let Some(keys) = &keys {
                self.portable_keys.extend(keys.iter().filter(|k| k.as_str() != MIGRATION).cloned());
            }
            if !migrate && !own { continue; }
            let id = plugin.info().id;
            if state.as_ref().is_some_and(|s| s.done.contains(&id)) { continue; }
            let roles = plugin.handle(self, "portable_roles", &Value::Null);
            let fields = plugin.handle(self, "portable_import", &Value::Null);
            // Alte Bibliotheken kennen keine dieser Operationen. In diesem Fall
            // und bei Fehlern beim nächsten Öffnen erneut versuchen.
            if keys.is_none() && roles.is_none() && fields.is_none() { continue; }
            let roles = match roles {
                Some(Ok(v)) => match serde_json::from_value::<std::collections::HashMap<Uuid, DeviceInfo>>(v) {
                    Ok(r) => r,
                    Err(_) => continue,
                },
                Some(Err(_)) => continue,
                None => Default::default(),
            };
            match fields {
                Some(Ok(Value::Object(fields))) => {
                    for (key, value) in fields {
                        if key != MIGRATION { self.index.portable.entry(key).or_insert(value); }
                    }
                }
                None => {}
                _ => continue,
            }
            identified.extend(roles);
            for key in keys.unwrap_or_default() {
                if key == MIGRATION { continue; }
                if let Some(value) = self.config.features.extra.get(&key) {
                    self.index.portable.entry(key).or_insert_with(|| json!(value));
                }
            }
            if let Some(s) = &mut state {
                s.done.insert(id);
                // Erst jetzt kann die nachgeladene Erweiterung Geräte aus dem
                // lokalen Inventar erkennen. Nur beim Nachholen erneut suchen.
                scan_inventory = true;
            }
        }
        if let Some(s) = state.filter(|_| own) {
            self.index.portable.insert(MIGRATION.into(), json!(s));
        }
        self.overview.store.manual.clear();
        let local = if scan_inventory { self.overview.store.scan_devices() } else { Default::default() };
        self.overview.devices.clear();
        let mut roles = Vec::new();
        let mut manual = Vec::new();
        self.index.for_each_target(|t| {
            let fields = t.extra.get("inventory_manual").and_then(|v| serde_json::from_value::<Inventory>(v.clone()).ok())
                .unwrap_or_else(|| if migrate { self.overview.store.load(t.id) } else { Inventory::default() });
            manual.push((t.id, fields.portable_fields()));
            let role = t.extra.get("device_role").and_then(|v| serde_json::from_value::<DeviceInfo>(v.clone()).ok());
            if let Some(d) = role {
                self.overview.devices.insert(t.id, d);
            } else if let Some(d) = identified.remove(&t.id).or_else(|| local.get(&t.id).cloned()) {
                roles.push((t.id, d));
            }
        });
        for (id, fields) in manual {
            if migrate && fields != Inventory::default() {
                if let Some(t) = target_mut(&mut self.index.root, id) {
                    t.extra.insert("inventory_manual".into(), json!(fields));
                }
            }
            self.overview.store.manual.insert(id, fields);
        }
        for (id, d) in roles {
            set_role(&mut self.index.root, id, Some(&d));
            self.overview.devices.insert(id, d);
        }
        if migrate || own {
            if let Some(v) = self.vault.as_mut() {
                v.prepare_migration(self.index.clone()).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }


    /// Inventar eines Ziels (in der Vorführung nur im Speicher).
    pub(crate) fn remember_manual(&mut self, key: &str, inv: &Inventory) -> Result<(), String> {
        let Ok(id) = Uuid::parse_str(key) else { return Ok(()) };
        let Some(v) = self.vault.as_mut() else { return Ok(()) };
        let saved = inv.portable_fields();
        if self.overview.store.manual.get(&id) == Some(&saved) { return Ok(()); }
        let mut idx = self.index.clone();
        let Some(t) = target_mut(&mut idx.root, id) else { return Ok(()) };
        if saved == Inventory::default() {
            t.extra.remove("inventory_manual");
        } else {
            t.extra.insert("inventory_manual".into(), json!(saved));
        }
        v.set_index(idx.clone()).map_err(|e| e.to_string())?;
        self.index = idx;
        self.overview.store.manual.insert(id, saved);
        self.autosave.request(std::time::Instant::now());
        Ok(())
    }

    fn host_inventory(&self, key: &str) -> crate::overview::inventory::Inventory {
        if self.demo {
            self.overview.demo_inventory.get(key).cloned().unwrap_or_default()
        } else {
            self.overview.store.load_key(key)
        }
    }

    /// Automatische Messungen dürfen eine bereits gespeicherte Zuordnung nicht löschen.
    pub(crate) fn remember_inventory_role(&mut self, key: &str, manual: bool) -> Result<(), String> {
        let Ok(id) = Uuid::parse_str(key) else { return Ok(()) };
        let Some(Node::Target(t)) = rj_core::edit::node(&self.index, id) else { return Ok(()) };
        if !manual {
            if let Some(d) = t.extra.get("device_role").and_then(|v| serde_json::from_value(v.clone()).ok()) {
                self.overview.devices.insert(id, d);
                return Ok(());
            }
            if !self.overview.devices.contains_key(&id) { return Ok(()); }
        }
        let device = self.overview.devices.get(&id).cloned();
        self.host_call("set_device", json!({"id": id, "device": device}))?;
        Ok(())
    }

    fn host_inventory_save(&mut self, key: &str, inv: crate::overview::inventory::Inventory) -> Result<Value, String> {
        if self.demo {
            self.overview.demo_inventory.insert(key.to_string(), inv);
        } else {
            self.remember_manual(key, &inv)?;
            self.overview.save_inventory(key, &inv)?;
            self.remember_inventory_role(key, false)?;
        }
        Ok(Value::Null)
    }

    /// Zugangsschein für ein Ziel: SSH mit den Zugangsdaten des Ziels bzw. seines SSH-Wegs; Adresse aus der
    /// Dienstprüfung, falls abweichend. Wahlweise für eine andere Adresse und einen anderen Port.
    pub(crate) fn cli_ticket_for_target_at(&self, id: Uuid, host: Option<&str>, port: Option<u16>) -> Result<CliTicket, String> {
        let t = self.target(id).cloned().ok_or("Ziel nicht gefunden")?;
        let (view, r) = self.inventory_view(&t)?;
        let payload = self.credential_payload(&r, Protocol::Ssh)?;
        let host = host.map(str::to_string).unwrap_or_else(|| self.overview.services_ip(&id.to_string()).unwrap_or_else(|| t.host.trim().to_string()));
        let port = port.unwrap_or(if view.protocol == Protocol::Ssh { view.effective_port() } else { 22 });
        let spec = crate::cli_service::JobSpec { protocol: Protocol::Ssh, host, port, credentials: payload, transport: None, legacy: self.target_legacy_of(id) };
        Ok(self.cli.issue(spec, self.known_hosts_ref(), Some(r.reference.entry)))
    }

    /// Ticket für PowerShell-Remoting zu einem Windows-Ziel (Hauptweg RDP bzw. PowerShell-Remoting, Transport wie
    /// beim Inventar). Ab 0.1.85.
    pub(crate) fn ps_ticket_for_target(&self, id: Uuid) -> Result<CliTicket, String> {
        let t = self.target(id).cloned().ok_or("Ziel nicht gefunden")?;
        if !matches!(t.protocol, Protocol::Rdp | Protocol::Psrp) {
            return Err("Kein Windows-Ziel (RDP oder PowerShell-Remoting)".into());
        }
        let r = match rj_core::inherit::resolve_credential(&self.index, id).map_err(|e| e.to_string())? {
            rj_core::inherit::CredentialResolution::Found(r) => r,
            rj_core::inherit::CredentialResolution::Ambiguous(_) => return Err("Mehrere Zugangsdaten kommen in Frage. Bitte im Ziel einen Datensatz festlegen.".into()),
            _ => return Err("Für dieses Ziel sind keine Zugangsdaten hinterlegt".into()),
        };
        let creds = self.credential_payload(&r, t.protocol)?;
        let host = self.overview.services_ip(&id.to_string()).unwrap_or_else(|| t.host.trim().to_string());
        let spec = crate::cli_service::JobSpec { protocol: Protocol::Psrp, host, port: 0, credentials: creds, transport: rj_core::inherit::resolve_psrp_transport(&self.index, id).ok().flatten(), legacy: false };
        Ok(self.cli.issue(spec, self.known_hosts_ref(), None))
    }

    /// Zugangsschein für eine Adresse mit dem benannten Zugangsdatensatz `slot` eines Ordners (vererbt über die
    /// Ordnerkette bis zur Wurzel).
    fn cli_ticket_for_slot(&self, host: &str, port: u16, folder: Uuid, slot: &str, legacy: bool) -> Result<CliTicket, String> {
        let mut chain: Vec<&rj_core::Folder> = Vec::new();
        for n in self.index.path_to(folder).unwrap_or_default() {
            if let Node::Folder(f) = n {
                chain.push(f);
            }
        }
        chain.push(&self.index.root);
        let (fid, r) = chain.iter().rev().find_map(|f| f.settings.credentials.get(slot).map(|r| (f.id, r.clone()))).ok_or_else(|| format!("Anmeldeobjekt „{slot}“ fehlt am Standort"))?;
        let rc = rj_core::inherit::ResolvedCredential { name: slot.to_string(), reference: r, origin: rj_core::inherit::Origin::Folder(fid), overrides: Default::default() };
        let payload = self.credential_payload(&rc, Protocol::Ssh)?;
        let cred = rc.reference.entry;
        let spec = crate::cli_service::JobSpec { protocol: Protocol::Ssh, host: host.to_string(), port, credentials: payload, transport: None, legacy };
        Ok(self.cli.issue(spec, self.known_hosts_ref(), Some(cred)))
    }

    /// HTTPS-Ticket: Zugangsdaten aus einem benannten Geheimnis des Ziels (`target` + `secret`), einem Zugangsweg des
    /// Ziels (`target` + `way`: Name oder Kennung) bzw. dem Ziel selbst (`target`). Adresse aus dem Weg bzw. Ziel (bei Web aus der URL), `port` darf abweichen, Vorgabe 443; eine
    /// fremde Adresse ist nicht möglich. `auth` siehe [`crate::https_ticket::HttpAuth::from_json`].
    fn http_ticket(&self, a: &Value) -> Result<CliTicket, String> {
        let auth = crate::https_ticket::HttpAuth::from_json(&a["auth"])?;
        let (payload, host, port) = if let Some(target) = a.get("target").and_then(Value::as_str) {
            let t = self.target(Uuid::parse_str(target).map_err(|e| e.to_string())?).cloned().ok_or("Ziel nicht gefunden")?;
            let way = match a.get("way").and_then(Value::as_str).filter(|w| !w.is_empty()) {
                Some(w) => Some(t.ways.iter().find(|x| x.id.to_string() == w || x.label().eq_ignore_ascii_case(w)).cloned().ok_or_else(|| format!("Zugangsweg „{w}“ fehlt am Ziel"))?),
                None => None,
            };
            let secret = a.get("secret").and_then(Value::as_str).filter(|n| !n.is_empty());
            let payload = if auth == crate::https_ticket::HttpAuth::None {
                empty_payload()
            } else if let Some(name) = secret {
                // Benanntes Geheimnis des Ziels (z. B. API-Schlüssel).
                let r = t.settings.secrets.get(name).ok_or_else(|| format!("{name} fehlt (Eigenschaften des Ziels)"))?;
                let vault = self.vault.as_ref().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
                let c = vault.credential(r.entry).ok_or_else(|| format!("{name}: Eintrag nicht in der Schlüsseldatenbank"))?;
                if c.data.password.as_bytes().is_empty() {
                    return Err(format!("{name} fehlt (Eigenschaften des Ziels)"));
                }
                rj_ipc::msg::CredentialPayload { username: String::new(), domain: None, password: rj_ipc::msg::SecretBytes(c.data.password.as_bytes().to_vec()), private_key: None }
            } else {
                let (r, _) = self.check_credential(&t, way.as_ref())?;
                self.credential_payload(&r, Protocol::Web)?
            };
            let (h, p) = match &way {
                Some(w) if !w.host.trim().is_empty() => split_host(&w.host, w.port),
                Some(w) => split_host(&t.host, w.port),
                None => split_host(&t.host, t.port),
            };
            (payload, h, p)
        } else {
            // Nur Ziele: ihre Zugangsdaten gehen ausschließlich an ihre eigene Adresse.
            return Err("Ziel fehlt".into());
        };
        let explicit = a.get("host").and_then(Value::as_str).filter(|h| !h.trim().is_empty()).map(|h| h.trim().to_string());
        // Zugangsdaten eines Ziels gehen nur an dessen eigene Adresse (bzw. die seines Wegs), nie an eine fremde.
        if explicit.is_some() && a.get("target").is_some() {
            return Err("Bei einem Ziel kommt die Adresse aus dem Ziel bzw. Zugangsweg".into());
        }
        let host = explicit.unwrap_or(host);
        if host.is_empty() {
            return Err("Keine Adresse".into());
        }
        let port = a.get("port").and_then(Value::as_u64).map(|p| p as u16).or(port).unwrap_or(443);
        Ok(self.cli.issue_http(crate::https_ticket::HttpSpec { host, port, auth, credentials: payload, trust: self.trust_ref() }))
    }

    /// Hat der Ordner (oder einer darüber) den benannten Zugangsdatensatz `slot`?
    fn folder_has_slot(&self, folder: Uuid, slot: &str) -> bool {
        self.index.path_to(folder).unwrap_or_default().iter().any(|n| matches!(n, Node::Folder(f) if f.settings.credentials.contains_key(slot))) || self.index.root.settings.credentials.contains_key(slot)
    }

    /// Zugangsschein für eine Adresse mit einem Anmeldeobjekt (`login`).
    fn cli_ticket_for_login(&self, host: &str, port: u16, login: Uuid, legacy: bool) -> Result<CliTicket, String> {
        let l = self.index.logins.iter().find(|l| l.id == login).ok_or("Anmeldeobjekt nicht gefunden")?;
        let vault = self.vault.as_ref().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
        let c = vault.credential(l.entry.entry).ok_or("Anmeldeobjekt ohne Eintrag in der Schlüsseldatenbank")?;
        let (dom, user) = c.split_domain();
        let payload = rj_ipc::msg::CredentialPayload { username: user.to_string(), domain: dom.map(str::to_string), password: rj_ipc::msg::SecretBytes(c.data.password.as_bytes().to_vec()), private_key: None };
        let spec = crate::cli_service::JobSpec { protocol: Protocol::Ssh, host: host.to_string(), port, credentials: payload, transport: None, legacy };
        Ok(self.cli.issue(spec, self.known_hosts_ref(), Some(l.entry.entry)))
    }

    /// SNMPv3-Schein aus einem Anmeldeobjekt: `login`, `host`, `port` (Vorgabe 161), `auth` (`sha256`, `sha1`),
    /// `priv` (`aes128`, `none`), `lenient` (Höchstgröße der Gegenstelle begrenzen statt ablehnen). Die Werte
    /// verlassen den Kern nicht.
    fn snmp_ticket_for_login(&self, a: &Value) -> Result<CliTicket, String> {
        let login = id_of(a, "login")?;
        let host = a.get("host").and_then(Value::as_str).filter(|h| !h.is_empty()).ok_or("Adresse fehlt")?;
        let l = self.index.logins.iter().find(|l| l.id == login).ok_or("Anmeldeobjekt nicht gefunden")?;
        let vault = self.vault.as_ref().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
        let c = vault.credential(l.entry.entry).ok_or("Eintrag nicht in der Schlüsseldatenbank")?;
        let auth = match a.get("auth").and_then(Value::as_str).unwrap_or("sha256") {
            "sha1" => rj_snmp::AuthProto::Sha1,
            "sha256" => rj_snmp::AuthProto::Sha256,
            other => return Err(format!("SNMP-Authentisierung „{other}“ wird nicht unterstützt")),
        };
        let privacy = match a.get("priv").and_then(Value::as_str).unwrap_or("aes128") {
            "none" => None,
            "aes128" => Some((rj_snmp::PrivProto::Aes128, vault.field(c.uuid, rj_core::SNMP_PRIV_FIELD).unwrap_or_else(|| c.data.password.clone()))),
            other => return Err(format!("SNMP-Verschlüsselung „{other}“ wird nicht unterstützt")),
        };
        let credentials = rj_snmp::Credentials::V3 { user: c.data.username.clone(), auth, auth_password: c.data.password.clone(), privacy };
        let port = a.get("port").and_then(Value::as_u64).map(|p| p as u16).unwrap_or(161);
        let dev = rj_snmp::Device { host: host.to_string(), port, credentials, timeout: std::time::Duration::from_secs(2) };
        Ok(self.cli.issue_snmp_with(dev, a.get("lenient").and_then(Value::as_bool).unwrap_or(false)))
    }

    /// SNMP-Gerät eines Ordners (Einstellung „SNMP“ auf dem Weg zur Wurzel) mit Zugangsdaten als Schein.
    fn snmp_ticket_for_folder(&self, folder: Uuid) -> Result<(CliTicket, String), String> {
        let mut chain: Vec<&rj_core::Folder> = Vec::new();
        for n in self.index.path_to(folder).unwrap_or_default() {
            if let Node::Folder(f) = n {
                chain.push(f);
            }
        }
        chain.push(&self.index.root);
        let dev_id = chain
            .iter()
            .rev()
            .find_map(|f| match f.settings.snmp {
                Some(rj_core::SnmpSetting::Device(d)) => Some(Some(d)),
                Some(rj_core::SnmpSetting::None) => Some(None),
                None => None,
            })
            .flatten()
            .ok_or("Kein SNMP-Gerät für diesen Ordner")?;
        let d = self.index.snmp_devices.iter().find(|x| x.id == dev_id).ok_or("SNMP-Gerät nicht gefunden")?;
        let vault = self.vault.as_ref().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
        let credentials = crate::app::snmp_credentials(vault, d).ok_or("Keine SNMP-Zugangsdaten")?;
        let dev = rj_snmp::Device { host: d.host.clone(), port: d.port.unwrap_or(161), credentials, timeout: std::time::Duration::from_secs(2) };
        Ok((self.cli.issue_snmp(dev), d.name.clone()))
    }

    fn host_call(&mut self, op: &str, a: Value) -> Result<Value, String> {
        // Auch ältere Aufrufer, die das Ergebnis verwerfen, müssen den Hinweis sehen.
        if matches!(op, "index_set" | "index_apply") {
            if let Err(error) = check_model_version(&a) {
                let event = UiEvent::ModelMismatch { error: error.clone() };
                let mut events = self.plugin_events.lock().unwrap_or_else(|e| e.into_inner());
                if !events.contains(&event) { events.push(event); }
                return Err(error);
            }
        }
        match op {
            "edit" => {
                // Nur was dieser Aufruf selbst ändert, wird von selbst gespeichert; reine Abfragen lösen nichts aus.
                let entries = |app: &App| app.vault.as_ref().map_or(0, |v| v.pending_entry_changes());
                let before = (self.index.clone(), entries(self));
                let r: Value = serde_json::from_str(&self.edit(&a.to_string())).map_err(|e| e.to_string())?;
                match r.get("error").and_then(Value::as_str) {
                    Some(e) => Err(e.to_string()),
                    None => {
                        if self.has_unsaved_changes() && (before.1 != entries(self) || before.0 != self.index) {
                            self.autosave.request(std::time::Instant::now());
                        }
                        Ok(r)
                    }
                }
            }
            "index" => serde_json::to_value(&self.index).map_err(|e| e.to_string()),
            "index_set" => {
                let mut index: rj_core::Index = serde_json::from_value(a["index"].clone()).map_err(|e| e.to_string())?;
                rj_core::edit::keep_core_settings_index(&self.index, &mut index);
                check_index_apply(&self.index, &index)?;
                let before = std::mem::replace(&mut self.index, index);
                self.new_target_defaults(&before);
                Ok(Value::Null)
            }
            "index_apply" => {
                let mut index: rj_core::Index = serde_json::from_value(a["index"].clone()).map_err(|e| e.to_string())?;
                // Felder, die nur der Kern setzt, aus dem eigenen Stand (ältere Erweiterungen kennen sie nicht).
                rj_core::edit::keep_core_settings_index(&self.index, &mut index);
                // Schutz: Eine Erweiterung, die das Verzeichnis nicht vollständig lesen konnte, darf es nicht
                // ersetzen (Vorfall 01.12.2026: leeres Ersatzverzeichnis nach unbekanntem Zieltyp).
                check_index_apply(&self.index, &index)?;
                let before = std::mem::replace(&mut self.index, index);
                self.new_target_defaults(&before);
                self.commit(a["label"].as_str().unwrap_or("Erweiterung"), before);
                self.autosave.request(std::time::Instant::now());
                Ok(Value::Null)
            }
            "target" => {
                let id = id_of(&a, "id")?;
                serde_json::to_value(self.target(id)).map_err(|e| e.to_string())
            }
            "folder" => {
                let id = id_of(&a, "id")?;
                let f = if id == self.index.root.id { Some(&self.index.root) } else { rj_core::edit::folder(&self.index, id) };
                serde_json::to_value(f).map_err(|e| e.to_string())
            }
            "node_path" => {
                let id = id_of(&a, "id")?;
                let names: Vec<&str> = self.index.path_to(id).unwrap_or_default().iter().map(|n| n.name()).collect();
                Ok(json!({ "path": names.join(" / ") }))
            }
            "settings_extra" => {
                let mut values = json!(self.config.features.extra);
                for key in &self.portable_keys {
                    if let Some(map) = values.as_object_mut() { map.remove(key); }
                    if let Some(v) = self.index.portable.get(key) {
                        values[key.as_str()] = v.clone();
                    }
                }
                Ok(values)
            }
            "set_settings_extra" => {
                if let Value::Object(mut local) = a {
                    if let Some(v) = self.vault.as_mut() {
                        let mut idx = self.index.clone();
                        for key in &self.portable_keys {
                            if let Some(value) = local.remove(key) {
                                idx.portable.insert(key.clone(), value);
                            }
                        }
                        if idx != self.index {
                            v.set_index(idx.clone()).map_err(|e| e.to_string())?;
                            self.index = idx;
                            self.autosave.request(std::time::Instant::now());
                        }
                    }
                    self.config.features.set_section(&Value::Object(local));
                    if let Some(cp) = self.config_path.clone() {
                        self.config.save(&cp).map_err(|e| e.to_string())?;
                    }
                }
                Ok(Value::Null)
            }
            "settings_core" => Ok(json!({ "mcp_hide_addresses": self.config.features.mcp_hide_addresses, "mcp_hide_serials": self.config.features.mcp_hide_serials, "connect_all_parallel": self.config.connection.connect_all_parallel, "update_proxy": self.config.update.proxy })),
            "light" => {
                let id = id_of(&a, "id")?;
                Ok(serde_json::to_value(self.lights.get(&id)).unwrap_or(Value::Null))
            }
            "redact" => Ok(self.redact(a)),
            "login_kinds" => Ok(json!(crate::sitesetup::login_kinds())),
            "edition" => Ok(json!(crate::plugins::edition())),
            "program_version" => Ok(json!(rj_update::CURRENT_VERSION)),
            "mcp_target" => self.mcp_target_arg(&a).and_then(|t| serde_json::to_value(t).map_err(|e| e.to_string())),
            "plugin_op" => crate::plugins::dispatch(self, a["op"].as_str().unwrap_or_default(), &a["args"]).unwrap_or_else(|| Err("Unbekannte Operation der Erweiterung".into())),
            // Vermittlung zwischen Erweiterungen: Operation einer anderen, Anbieter einer Anschlussstelle.
            "plugin_call" => crate::plugins::call_other(self, a["to"].as_str().unwrap_or_default(), a["op"].as_str().unwrap_or_default(), &a["args"]),
            "providers" => Ok(json!(crate::plugins::providers(a["anschluss"].as_str().unwrap_or_default()))),
            "cfgstore_state" => self.cfgstore_state(id_of(&a, "folder")?, a["name"].as_str().unwrap_or_default()),
            "cfgstore_ensure_entry" => self.cfgstore_ensure_entry().map(|_| Value::Null),
            "cfgstore_open" => self.cfgstore_open(id_of(&a, "folder")?, a["name"].as_str().unwrap_or_default(), a["create"].as_bool().unwrap_or(false)).map(|h| json!({ "handle": h })),
            "login_create" => {
                let folder = id_of(&a, "folder")?;
                let name = a["name"].as_str().unwrap_or_default().to_string();
                let title = a["title"].as_str().map(str::to_string).unwrap_or_else(|| format!("Anmeldung: {name}"));
                let vault = self.vault.as_ref().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
                // Vorlage: Anmeldeobjekt passender Art im Vorlagenordner (Benutzername, Kennwort übernehmen).
                let template = a["template"].as_str().and_then(|label| {
                    let tf = crate::sitesetup::login_templates_folder(&self.index)?;
                    self.index.logins.iter().find(|l| l.folder == tf && crate::sitesetup::is_kind(l, label)).and_then(|l| vault.credential(l.entry.entry)).map(|c| (c.data.username.clone(), c.data.password.clone()))
                });
                let missing = a["template"].is_string() && template.is_none();
                let (username, password) = template.unwrap_or_default();
                let vault = self.vault.as_mut().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
                let entry = vault.add_credential(rj_kdbx::CredentialData { title: title.clone(), username, password, ..Default::default() }).map_err(|e| e.to_string())?;
                let lid = Uuid::new_v4();
                self.index.logins.push(rj_core::Login { id: lid, name, folder, entry: rj_core::CredentialRef { entry, last_title: Some(title) }, kind: None });
                rj_core::inherit::sync_logins(&mut self.index);
                self.autosave.request(std::time::Instant::now());
                Ok(json!({ "id": lid, "entry": entry, "missing_template": missing }))
            }
            "data_dir" => Ok(json!(rj_core::config::data_dir())),
            "text" => Ok(json!(crate::texts::text(a["key"].as_str().unwrap_or_default()))),
            "demo" => Ok(json!(self.demo)),
            "vault_open" => Ok(json!(self.vault.is_some())),
            "read_only" => Ok(json!(self.vault.as_ref().map_or(true, |v| v.index().read_only))),
            "device" => {
                let id = id_of(&a, "id")?;
                serde_json::to_value(self.overview.devices.get(&id)).map_err(|e| e.to_string())
            }
            // Alle Gerätearten in einem Aufruf (Ziel-ID → Schlüssel der Erweiterung). Ab 0.1.76.
            "device_keys" => Ok(Value::Object(self.overview.devices.iter().map(|(id, d)| (id.to_string(), json!(d.key))).collect())),
            "set_device" => {
                let id = id_of(&a, "id")?;
                let device = serde_json::from_value::<Option<DeviceInfo>>(a["device"].clone()).map_err(|e| e.to_string())?;
                if let Some(v) = self.vault.as_mut() {
                    let mut idx = self.index.clone();
                    if set_role(&mut idx.root, id, device.as_ref()) && idx != self.index {
                        v.set_index(idx.clone()).map_err(|e| e.to_string())?;
                        self.index = idx;
                        self.autosave.request(std::time::Instant::now());
                    }
                }
                match device {
                    Some(d) => {
                        self.overview.devices.insert(id, d);
                    }
                    None => {
                        self.overview.devices.remove(&id);
                    }
                }
                Ok(Value::Null)
            }
            "inventory" => {
                let key = a["key"].as_str().unwrap_or_default();
                let inv = self.host_inventory(key);
                Ok(if inv.fields.is_empty() { Value::Null } else { json!({ "fields": crate::overview::inventory_json(&inv), "web_way": inv.web_way }) })
            }
            "inventory_web_way" => {
                let key = a["key"].as_str().unwrap_or_default().to_string();
                let mut inv = self.host_inventory(&key);
                inv.web_way = true;
                self.host_inventory_save(&key, inv)
            }
            "inventory_offer" => {
                let key = a["key"].as_str().unwrap_or_default().to_string();
                let mut inv = self.host_inventory(&key);
                inv.offer(a["field"].as_str().unwrap_or_default(), a["value"].as_str().unwrap_or_default(), a["source"].as_str().unwrap_or("Erweiterung"), rj_plugin_api::now());
                self.host_inventory_save(&key, inv)
            }
            "services_ip" => Ok(json!(self.overview.services_ip(a["key"].as_str().unwrap_or_default()))),
            "cli_ticket" => {
                let t = if let Some(target) = a.get("target").and_then(Value::as_str) {
                    self.cli_ticket_for_target_at(Uuid::parse_str(target).map_err(|e| e.to_string())?, a["host"].as_str(), a["port"].as_u64().map(|p| p as u16))?
                } else {
                    let host = a["host"].as_str().unwrap_or_default();
                    let port = a["port"].as_u64().unwrap_or(22) as u16;
                    let legacy = a["legacy"].as_bool().unwrap_or(false);
                    if let Some(slot) = a.get("slot").and_then(Value::as_str) {
                        self.cli_ticket_for_slot(host, port, id_of(&a, "folder")?, slot, legacy)?
                    } else {
                        self.cli_ticket_for_login(host, port, id_of(&a, "login")?, legacy)?
                    }
                };
                Ok(json!({ "ticket": t.0 }))
            }
            "ps_ticket" => Ok(json!({ "ticket": self.ps_ticket_for_target(id_of(&a, "target")?)?.0 })),
            "http_ticket" => Ok(json!({ "ticket": self.http_ticket(&a)?.0 })),
            "secret_state" => Ok(json!({ "set": self.secret_state(id_of(&a, "target")?, a["name"].as_str().unwrap_or_default()) })),
            // Eigene Zugangsdaten eines Zugangswegs als Geheimnis des Ziels übernehmen und den Weg entfernen (Umstellung
            // älterer Einrichtungen; der Wert verlässt den Kern dabei nicht).
            "secret_from_way" => {
                let id = id_of(&a, "target")?;
                let (way, name) = (a["way"].as_str().unwrap_or_default().to_string(), a["name"].as_str().unwrap_or_default().to_string());
                if name.is_empty() || way.is_empty() {
                    return Err("Weg und Name nötig".into());
                }
                let mut idx = self.index.clone();
                let Some(Node::Target(t)) = rj_core::inherit::find_node_mut(&mut idx.root, id) else { return Err("Ziel nicht gefunden".into()) };
                let Some(pos) = t.ways.iter().position(|w| w.label().eq_ignore_ascii_case(&way)) else { return Ok(json!({ "moved": false })) };
                let w = t.ways.remove(pos);
                if let Some(own) = w.own {
                    t.settings.secrets.entry(name).or_insert(own);
                }
                if t.open_with == Some(w.id) {
                    t.open_with = None;
                }
                let before = std::mem::replace(&mut self.index, idx);
                self.commit("Geheimnis aus Zugangsweg übernehmen", before);
                Ok(json!({ "moved": true }))
            }
            "https_accept_certificate" => {
                crate::https_ticket::accept(&self.trust_ref(), a["host"].as_str().unwrap_or_default(), a["fingerprint"].as_str().unwrap_or_default())?;
                Ok(Value::Null)
            }
            // Liste erlaubter Host keys (Server, die ein Gerät selbst anspricht): lesen, ganz ersetzen, früheren eigenen
            // Bestand der Erweiterung zur Übernahme anbieten. Ab 0.1.92.
            "allowed_host_keys" => Ok(json!(self.allowed_host_keys())),
            "set_allowed_host_keys" => {
                self.set_allowed_host_keys(serde_json::from_value(a["keys"].clone()).map_err(|e| e.to_string())?)?;
                Ok(Value::Null)
            }
            "offer_allowed_host_keys" => {
                self.trust_offer(a["source"].as_str().unwrap_or_default(), a["origin"].as_str().unwrap_or_default(), serde_json::from_value(a["keys"].clone()).map_err(|e| e.to_string())?);
                Ok(Value::Null)
            }
            "folder_has_slot" => Ok(json!(self.folder_has_slot(id_of(&a, "folder")?, a["slot"].as_str().unwrap_or_default()))),
            "busy_set" => {
                self.overview.set_busy(a["key"].as_str().unwrap_or_default(), a["job"].as_u64().unwrap_or(0));
                Ok(Value::Null)
            }
            "busy_clear" => {
                self.overview.finish_busy(a["key"].as_str().unwrap_or_default());
                Ok(Value::Null)
            }
            "busy" => Ok(json!(self.overview.busy_job(a["key"].as_str().unwrap_or_default()))),
            "cli_revoke" => {
                self.cli.revoke(CliTicket(a["ticket"].as_u64().unwrap_or(0)));
                Ok(Value::Null)
            }
            "snmp_ticket" => {
                // Mit `login`: SNMPv3 über ein Anmeldeobjekt (Benutzer, Kennwort zur Authentisierung, geschütztes Feld
                // zur Verschlüsselung) für `host`; ohne: SNMP-Gerät des Ordners.
                if a.get("login").is_some() {
                    let t = self.snmp_ticket_for_login(&a)?;
                    return Ok(json!({ "ticket": t.0 }));
                }
                let (t, name) = self.snmp_ticket_for_folder(id_of(&a, "folder")?)?;
                Ok(json!({ "ticket": t.0, "name": name }))
            }
            "tree_changed" => {
                self.plugin_events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::TreeChanged);
                Ok(Value::Null)
            }
            // Ab 0.1.76 angeboten, seit 0.1.82 ohne Wirkung: Es gibt kein Diagnoseprotokoll mehr. Die Operation bleibt,
            // damit ältere Erweiterungen keinen Fehler bekommen.
            "diag" => Ok(Value::Null),
            // Nur Darstellung: `source` (Kennung der Erweiterung) meldet, welche Ziele unter welchem Ziel stehen
            // (`parents`: Kind → Eltern); ersetzt die frühere Meldung derselben Quelle. Ab 0.1.75.
            "tree_display_parents" => {
                let source = a["source"].as_str().filter(|s| !s.is_empty()).ok_or("Quelle fehlt")?.to_string();
                let map: std::collections::HashMap<Uuid, Uuid> = a["parents"]
                    .as_object()
                    .map(|o| o.iter().filter_map(|(c, p)| Some((Uuid::parse_str(c).ok()?, Uuid::parse_str(p.as_str()?).ok()?))).collect())
                    .unwrap_or_default();
                let changed = self.display_parents.get(&source) != Some(&map);
                if map.is_empty() {
                    self.display_parents.remove(&source);
                } else {
                    self.display_parents.insert(source, map);
                }
                if changed {
                    self.plugin_events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::TreeChanged);
                }
                Ok(json!({ "changed": changed }))
            }
            // Nur Darstellung: `source` meldet Ordner, die als gruppiert gelten (`ids`; eigenes Symbol, auf Wunsch vorn);
            // ersetzt die frühere Meldung derselben Quelle. Ab 0.1.76.
            "tree_grouped_folders" => {
                let source = a["source"].as_str().filter(|s| !s.is_empty()).ok_or("Quelle fehlt")?.to_string();
                let set: std::collections::HashSet<Uuid> = a["ids"].as_array().map(|v| v.iter().filter_map(|x| Uuid::parse_str(x.as_str()?).ok()).collect()).unwrap_or_default();
                let changed = self.grouped_folders.get(&source) != Some(&set);
                if set.is_empty() {
                    self.grouped_folders.remove(&source);
                } else {
                    self.grouped_folders.insert(source, set);
                }
                if changed {
                    self.plugin_events.lock().unwrap_or_else(|e| e.into_inner()).push(UiEvent::TreeChanged);
                }
                Ok(json!({ "changed": changed }))
            }
            other => self.shared().call(other, a),
        }
    }
}

impl Host for App {
    fn call(&mut self, op: &str, args: Value) -> Result<Value, String> {
        self.host_call(op, args)
    }

    fn shared(&self) -> Arc<dyn HostShared> {
        Arc::new(AppShared { events: self.plugin_events.clone(), jobs: self.jobs.external(), cli: self.cli.clone(), cfgstores: self.cfgstores.clone(), deferred: self.plugin_deferred.clone() })
    }

    fn index_ref(&self) -> &rj_core::Index {
        &self.index
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// Neu gebaut nur, wenn sich der Index seit dem letzten Mal geändert hat (Vergleich statt Buchführung über
    /// alle Stellen, die ihn ändern; der Vergleich kostet nur einen Bruchteil des Serialisierens).
    fn index_cached(&mut self) -> Option<(u64, Arc<String>)> {
        let fresh = matches!(&self.index_cache, Some((_, copy, _)) if *copy == self.index);
        if !fresh {
            let json = serde_json::to_string(&self.index).ok()?;
            self.index_gen += 1;
            self.index_cache = Some((self.index_gen, self.index.clone(), Arc::new(json)));
        }
        self.index_cache.as_ref().map(|(g, _, j)| (*g, j.clone()))
    }
}

/// Vorgabe des Nutzers: Kein älteres Datenmodell darf die Datenbank überschreiben. Eine Erweiterung nennt beim
/// Zurückschreiben die Datenbankversion, mit der sie gebaut ist (`datenmodell`); fehlt die Angabe oder ist sie
/// älter, darf sie lesen, aber nichts ändern – sonst gingen Felder verloren, die sie nicht kennt.
pub(crate) fn check_model_version(a: &Value) -> Result<(), String> {
    let own = u64::from(rj_core::model::SCHEMA_VERSION);
    let detail = match a.get("datenmodell").and_then(Value::as_u64) {
        Some(v) if v == own => return Ok(()),
        Some(v) => format!("Die Erweiterung verwendet Version {v} des Datenmodells. Erforderlich ist Version {own}."),
        None => format!("Die Erweiterung meldet keine Datenmodellversion. Erforderlich ist Version {own}."),
    };
    // Die Oberfläche verwendet den ersten Satz als Überschrift. Das Label des
    // Aufrufs bezeichnet die Aktion und ist kein Name der Erweiterung.
    Err(format!("Erweiterung nicht kompatibel. Die Änderung wurde nicht gespeichert. {detail} Bitte die Erweiterung aktualisieren."))
}

/// Prüft ein von einer Erweiterung zurückgeschriebenes Verzeichnis gegen das aktuelle: gleiche Wurzel und keine
/// große Zahl verschwundener Ziele (mehr als 10 und mehr als ein Fünftel). Übliche Änderungen (Ordner anlegen,
/// Ziele verschieben, einzelne Ziele löschen) bleiben erlaubt.
pub(crate) fn check_index_apply(current: &rj_core::Index, incoming: &rj_core::Index) -> Result<(), String> {
    if incoming.root.id != current.root.id {
        return Err("Änderung der Erweiterung abgelehnt: Sie bezog sich auf ein anderes Verzeichnis (fremde Wurzel). Bitte die Erweiterungen aktualisieren.".into());
    }
    fn ids(f: &rj_core::Folder, out: &mut std::collections::HashSet<uuid::Uuid>) {
        for n in &f.children {
            match n {
                rj_core::Node::Folder(s) => ids(s, out),
                rj_core::Node::Target(t) => {
                    out.insert(t.id);
                }
            }
        }
    }
    let (mut before, mut after) = (Default::default(), Default::default());
    ids(&current.root, &mut before);
    ids(&incoming.root, &mut after);
    let lost = before.difference(&after).count();
    if lost > 10 && lost * 5 > before.len() {
        return Err(format!(
            "Änderung der Erweiterung abgelehnt: {lost} von {} Zielen wären verschwunden. Bitte die Erweiterungen aktualisieren; nichts wurde geändert.",
            before.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod index_apply_tests {
    use super::{check_index_apply, check_model_version};

    /// Zurückschreiben nur mit der aktuellen Datenbankversion; ohne Angabe oder mit einer älteren klare Ablehnung.
    #[test]
    fn write_back_requires_the_current_database_version() {
        let own = rj_core::model::SCHEMA_VERSION;
        assert!(check_model_version(&serde_json::json!({ "datenmodell": own })).is_ok());
        let e = check_model_version(&serde_json::json!({ "datenmodell": own - 1 })).unwrap_err();
        assert!(e.contains("nicht gespeichert") && e.contains("aktualisieren"), "{e}");
        let e = check_model_version(&serde_json::json!({ "index": {} })).unwrap_err();
        assert!(e.contains("keine Datenmodellversion"), "{e}");
        assert!(check_model_version(&serde_json::json!({ "datenmodell": own + 1 })).is_err(), "nur genau die eigene Version");
    }
    use rj_core::{Folder, Index, Node, Protocol, Target};

    fn with_targets(n: usize) -> Index {
        let mut idx = Index::default();
        let mut f = Folder::new("Standort");
        for i in 0..n {
            f.children.push(Node::Target(Target::new(&format!("t{i}"), Protocol::Ssh, "192.0.2.1")));
        }
        idx.root.children.push(Node::Folder(f));
        idx
    }

    #[test]
    fn copied_vault_restores_role_and_only_selected_options() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let (mut a, path, key) = crate::testing::app_with_vault(dir.path());
        a.config_path = None;
        let target = Target::new("Test", Protocol::Web, "192.0.2.1");
        let id = target.id;
        a.index.root.children.push(Node::Target(target));
        a.portable_keys.insert("threshold".into());
        a.host_call("set_settings_extra", json!({"threshold": 17, "local_path": "/example"})).unwrap();
        let device = json!({"key": "test/model", "label": "Test", "class": "controller", "web_port": 8443});
        a.host_call("set_device", json!({"id": id, "device": device})).unwrap();
        let mut inv = super::Inventory::default();
        inv.set_manual("name", "example", 1).unwrap();
        inv.offer("uptime", "123", "test", 2);
        a.remember_manual(&id.to_string(), &inv).unwrap();
        a.vault.as_mut().unwrap().save(None).unwrap();
        let copy = dir.path().join("b.kdbx");
        std::fs::copy(path, &copy).unwrap();
        let mut b = crate::app::App::new(false);
        let v = rj_kdbx::Vault::open(&copy, key, rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        b.index = v.index().index.clone();
        b.vault = Some(v);
        b.restore_portable().unwrap();
        assert_eq!(b.host_call("device", json!({"id":id})).unwrap(), device);
        let fields = b.overview.store.load(id);
        assert_eq!(fields.value("name"), Some("example"));
        assert!(fields.value("uptime").is_none());
        assert_eq!(b.index.portable["threshold"], 17);
        assert!(!b.index.portable.contains_key("local_path"));
    }

    #[test]
    fn empty_or_foreign_index_from_a_plugin_is_refused() {
        let cur = with_targets(600);
        // Leeres Ersatzverzeichnis (eigene Wurzel) wie beim Vorfall: abgelehnt.
        assert!(check_index_apply(&cur, &Index::default()).unwrap_err().contains("fremde Wurzel"));
        // Gleiche Wurzel, aber fast alle Ziele weg: abgelehnt.
        let mut gone = cur.clone();
        gone.root.children.clear();
        assert!(check_index_apply(&cur, &gone).unwrap_err().contains("600 von 600"));
        // Übliche Änderungen: ein neuer Ordner, drei Ziele gelöscht – erlaubt.
        let mut ok = cur.clone();
        ok.root.children.push(Node::Folder(Folder::new("Neu")));
        if let Node::Folder(f) = &mut ok.root.children[0] {
            f.children.truncate(597);
        }
        assert!(check_index_apply(&cur, &ok).is_ok());
        // Kleiner Bestand: 8 von 10 gelöscht (unter der Schwelle von 10) – erlaubt.
        let small = with_targets(10);
        let mut s2 = small.clone();
        if let Node::Folder(f) = &mut s2.root.children[0] {
            f.children.truncate(2);
        }
        assert!(check_index_apply(&small, &s2).is_ok());
    }
}

#[cfg(test)]
mod https_tests {
    use super::split_host;

    #[test]
    fn host_and_port_come_from_address_or_url() {
        assert_eq!(split_host("https://192.0.2.5:8443/manage", None), ("192.0.2.5".into(), Some(8443)));
        assert_eq!(split_host("controller.local", None), ("controller.local".into(), None));
        assert_eq!(split_host("192.0.2.5:11443", Some(443)), ("192.0.2.5".into(), Some(443)));
        assert_eq!(split_host("https://[2001:db8::1]:8443/", None), ("2001:db8::1".into(), Some(8443)));
        assert_eq!(split_host("2001:db8::1", None), ("2001:db8::1".into(), None));
    }
}

#[cfg(test)]
mod secret_tests {
    use crate::testing::{app_with_vault, cmd};
    use rj_plugin_api::{Host, HostExt, HostSharedExt};
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn secret_is_stored_hidden_and_only_usable_by_ticket_to_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _p, _k) = app_with_vault(dir.path());
        let root = app.index.root.id;
        let id = Uuid::parse_str(cmd(&mut app, json!({ "op": "add", "parent": root, "kind": "web", "name": "Ctrl" }))["id"].as_str().unwrap()).unwrap();
        let r = cmd(&mut app, json!({ "op": "update", "id": id, "fields": { "options": { "url": "https://192.0.2.7/" }, "secrets": { "API-Schlüssel": "abc123" } } }));
        assert!(r.get("error").is_none() && r.get("errors").is_none(), "{r}");
        assert_eq!(cmd(&mut app, json!({ "op": "secret_state", "id": id, "name": "API-Schlüssel" }))["set"], true);
        // Nicht in den Eigenschaften als Text.
        assert!(!app.properties_json(id).contains("abc123"));
        let host: &mut dyn Host = &mut app;
        assert!(host.secret_state(id, "API-Schlüssel"));
        assert!(!host.secret_state(id, "anderes"));
        let t = host.http_ticket(json!({ "target": id, "secret": "API-Schlüssel", "auth": { "kind": "header", "name": "X-API-KEY" } })).unwrap();
        let info = host.shared().cli_ticket_info(t);
        assert_eq!(info["host"], "192.0.2.7");
        assert!(host.http_ticket(json!({ "target": id, "secret": "fehlt", "auth": { "kind": "header", "name": "X-API-KEY" } })).unwrap_err().contains("fehlt"));
        // Leer = unverändert, null = entfernen.
        let _ = cmd(&mut app, json!({ "op": "update", "id": id, "fields": { "secrets": { "API-Schlüssel": "" } } }));
        assert_eq!(cmd(&mut app, json!({ "op": "secret_state", "id": id, "name": "API-Schlüssel" }))["set"], true);
        let _ = cmd(&mut app, json!({ "op": "update", "id": id, "fields": { "secrets": { "API-Schlüssel": null } } }));
        assert_eq!(cmd(&mut app, json!({ "op": "secret_state", "id": id, "name": "API-Schlüssel" }))["set"], false);
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;
    use rj_core::config::IndexStorage::KdbxCustomData;
    use rj_kdbx::{MasterKey, Vault};
    use std::{fs, path::Path};

    fn open(path: &Path, profile: &Path) -> App {
        let v = Vault::open(path, MasterKey::password("test"), KdbxCustomData).unwrap();
        let mut app = App::new(false);
        app.config = Default::default();
        app.config_path = Some(profile.to_owned());
        app.index = v.index().index.clone();
        app.vault = Some(v);
        app
    }

    fn legacy(dir: &Path) -> App {
        let path = dir.join("old.kdbx");
        let mut v = Vault::create(&path, MasterKey::password("test"), rj_kdbx::KdfChoice::Weak, KdbxCustomData);
        v.save(None).unwrap();
        let key = || keepass::DatabaseKey::new().with_password("test");
        let mut db = keepass::Database::parse(&fs::read(&path).unwrap(), key()).unwrap();
        let mut old = json!(v.index().index);
        old["schema_version"] = json!(15);
        old["min_program"] = json!("0.1.92");
        old.as_object_mut().unwrap().remove("portable");
        rj_kdbx::index_store::write(&mut db, &serde_json::to_vec(&old).unwrap()).unwrap();
        let mut bytes = vec![];
        db.save(&mut bytes, key()).unwrap();
        fs::write(&path, bytes).unwrap();
        open(&path, &dir.join("a.toml"))
    }

    #[test]
    fn upgrade_without_loaded_modules_retains_import_origin() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = legacy(dir.path());
        app.restore_portable().unwrap();
        app.index.root.name = "edit".into();
        assert!(app.save_with(None).contains("\"saved\":true"));
        let next = open(&dir.path().join("old.kdbx"), &dir.path().join("a.toml"));
        assert_eq!(next.vault.as_ref().unwrap().index().original_version, 16);
        assert!(next.index.portable.contains_key("_migration16"));
    }

    struct Example(bool);
    impl crate::plugins::Plugin for Example {
        fn info(&self) -> rj_plugin_api::PluginInfo {
            rj_plugin_api::PluginInfo { id: "example".into(), modules: vec![], api: rj_plugin_api::API_VERSION }
        }
        fn configure(&self, _: &[String], _: bool) {}
        fn active_modules(&self) -> Vec<String> { vec![] }
        fn handle(&self, host: &mut dyn Host, op: &str, _: &Value) -> Option<Result<Value, String>> {
            match op {
                "portable_roles" if self.0 => {
                    let mut roles = json!({});
                    host.index_ref().for_each_target(|t| {
                        roles[t.id.to_string()] = json!({"key":"test/model","label":"Test","class":"controller","web_port":8443});
                    });
                    Some(Ok(roles))
                }
                "portable_keys" if self.0 => Some(Ok(json!(["threshold", "limit"]))),
                "portable_import" if self.0 => Some(Ok(json!({"extra_field": 5}))),
                _ => None,
            }
        }
    }

    #[test]
    fn upgrade_late_import_only_in_origin_and_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.toml");
        let b = dir.path().join("b.toml");
        let path = dir.path().join("old.kdbx");
        let mut old = legacy(dir.path());
        old.restore_from(&[&Example(false)]).unwrap();
        old.index.portable.insert("limit".into(), json!(42));
        let target = rj_core::Target::new("Test", Protocol::Web, "192.0.2.1");
        let id = target.id;
        old.index.root.children.push(Node::Target(target));
        old.save_with(None);

        let mut other = open(&path, &b);
        other.config.features.extra.insert("threshold".into(), 88i64.into());
        other.restore_from(&[&Example(true)]).unwrap();
        assert!(!other.overview.devices.contains_key(&id));
        assert!(!other.index.portable.contains_key("threshold"));
        assert!(!other.index.portable.contains_key("extra_field"));

        let mut same = open(&path, &a);
        for k in ["threshold", "limit", "local"] {
            same.config.features.extra.insert(k.into(), 9i64.into());
        }
        same.restore_from(&[&Example(true)]).unwrap();
        assert_eq!(same.index.portable["threshold"], 9);
        assert_eq!(same.index.portable["limit"], 42);
        assert_eq!(same.index.portable["extra_field"], 5);
        assert!(!same.index.portable.contains_key("local"));
        assert!(!same.has_unsaved_changes());
        same.save_with(None);
        let mut copy = open(&path, &b);
        copy.restore_from(&[&Example(true)]).unwrap();
        assert_eq!(copy.overview.devices[&id].key, "test/model");
        assert_eq!(copy.host_call("settings_extra", Value::Null).unwrap()["threshold"], 9);
        same.index.portable.remove("threshold");
        same.save_with(None);
        let mut again = open(&path, &a);
        again.config.features.extra.insert("threshold".into(), 77i64.into());
        again.restore_from(&[&Example(true)]).unwrap();
        assert!(!again.index.portable.contains_key("threshold"));
    }

    /// Liefert keine direkten Rollen. Die Erkennung gelingt ausschließlich über
    /// das Systemfeld der lokalen Inventardatei.
    struct InventoryReader;
    impl crate::plugins::Plugin for InventoryReader {
        fn info(&self) -> rj_plugin_api::PluginInfo {
            let module = rj_plugin_api::ModuleInfo { id: "reader".into(), name: "Reader".into() };
            rj_plugin_api::PluginInfo { id: module.id.clone(), modules: vec![module], api: rj_plugin_api::API_VERSION }
        }
        fn configure(&self, _: &[String], _: bool) {}
        fn active_modules(&self) -> Vec<String> { vec!["reader".into()] }
        fn handle(&self, _: &mut dyn Host, op: &str, _: &Value) -> Option<Result<Value, String>> {
            (op == "portable_keys").then(|| Ok(json!(["threshold"])))
        }
        fn device_info(&self, system: &str) -> Option<DeviceInfo> {
            (system == "Testsystem").then(|| serde_json::from_value(json!({
                "key":"test/reader", "label":"Test", "class":"switch", "web_port":443
            })).unwrap())
        }
    }

    #[test]
    fn upgrade_late_inventory_roles() {
        // Die Registrierung gilt pro Prozess. Parallele Tests dürfen den Leser nicht sehen.
        const CHILD: &str = "RJ_TEST_INVENTORY_READER";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env(CHILD, "1").env("REMOTEJOE_NO_PLUGINS", "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("inventory");
        let a = dir.path().join("a.toml");
        let b = dir.path().join("b.toml");
        let path = dir.path().join("old.kdbx");
        let mut old = legacy(dir.path());
        old.overview.store.dir = Some(data.clone());
        let mut inv = Inventory::default();
        inv.offer("system", "Testsystem", "test", 1);
        let mut ids = Vec::new();
        for _ in 0..13 {
            let target = rj_core::Target::new("Test", Protocol::Web, "192.0.2.1");
            ids.push(target.id);
            old.overview.store.save(target.id, &inv).unwrap();
            old.index.root.children.push(Node::Target(target));
        }
        old.restore_portable().unwrap();
        assert!(old.overview.devices.is_empty());
        old.index.root.name = "edit".into();
        assert!(old.save_as(None, false).contains("\"saved\":true"));

        crate::testing::register(vec![&InventoryReader], rj_plugin_api::Manifest { id: "reader".into(), ..Default::default() });
        let mut other = open(&path, &b);
        other.overview.store.dir = Some(data.clone());
        assert_eq!(other.overview.store.scan_devices().len(), 13);
        other.restore_portable().unwrap();
        assert!(other.overview.devices.is_empty());

        let mut same = open(&path, &a);
        same.overview.store.dir = Some(data.clone());
        same.restore_portable().unwrap();
        assert_eq!(same.overview.devices.len(), 13);
        assert!(!same.has_unsaved_changes());
        assert!(same.save_as(None, false).contains("\"saved\":true"));
        let mut copy = open(&path, &b);
        copy.overview.store.dir = None;
        copy.restore_from(&[]).unwrap();
        for id in &ids { assert_eq!(copy.overview.devices[id].key, "test/reader"); }

        // Spätere Änderungen müssen auch bei noch vorhandenen Inventardateien gelten.
        same.host_call("set_device", json!({"id": ids[0], "device": null})).unwrap();
        same.host_call("set_device", json!({"id": ids[1], "device": {
            "key":"test/manual", "label":"Test", "class":"controller", "web_port":443
        }})).unwrap();
        assert!(same.save_as(None, false).contains("\"saved\":true"));
        let mut again = open(&path, &a);
        again.overview.store.dir = Some(data);
        again.restore_portable().unwrap();
        assert!(!again.overview.devices.contains_key(&ids[0]));
        assert_eq!(again.overview.devices[&ids[1]].key, "test/manual");
    }

    #[test]
    fn upgrade_rejected_writes_are_visible_without_changing_data() {
        let mut app = App::new(false);
        let before = app.index.clone();
        for op in ["index_apply", "index_set"] {
            let error = app.host_call(op, json!({"datenmodell":15, "label":"Als Beispiel führen"})).unwrap_err();
            println!("{op}: {error}");
            assert!(!error.contains("Als Beispiel führen"));
            let (title, body) = error.split_once(". ").unwrap();
            assert_eq!(title, "Erweiterung nicht kompatibel");
            assert!(body.contains(&format!("Version {}", rj_core::model::SCHEMA_VERSION)));
            assert!(body.contains("Version 15") && body.contains("nicht gespeichert") && body.contains("aktualisieren"));
            assert_eq!(app.index, before);
            let event = app.plugin_events.lock().unwrap().pop().expect("Hinweis fehlt");
            assert_eq!(json!(event)["t"], "model_mismatch");
            assert_eq!(json!(event)["error"], error);
        }
    }

    #[test]
    fn upgrade_trust_autosaves_only_without_user_edits() {
        for edited in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = legacy(dir.path());
            let path = dir.path().join("old.kdbx");
            let before = fs::read(&path).unwrap();
            app.restore_portable().unwrap();
            assert_eq!(fs::read(&path).unwrap(), before);
            assert!(!app.has_unsaved_changes());
            if edited {
                app.index.root.name = "unsaved".into();
                app.vault.as_mut().unwrap().set_index(app.index.clone()).unwrap();
            }
            app.trust_sync();
            assert!(app.trust.accept_certificate(rj_core::TrustKind::Https, "192.0.2.1", 990, "aa"));
            app.trust_adopt();
            assert!(app.autosave_tick(std::time::Instant::now() + std::time::Duration::from_secs(5)).is_none());
            let next = open(&path, &dir.path().join("a.toml"));
            if edited {
                assert_eq!(fs::read(path).unwrap(), before);
                assert!(app.has_unsaved_changes());
            } else {
                assert_eq!(next.index.trusted.len(), 1);
                assert_eq!(next.index.trusted, app.index.trusted);
                assert_eq!(next.vault.unwrap().index().original_version, 16);
            }
        }
    }
}

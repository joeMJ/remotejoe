//! Angenommene Host keys und Zertifikate im Hauptprogramm: Übernahme in den Index (Schlüsseldatenbank), Mitgabe an die
//! Hilfsprozesse, einmalige Übernahme der Dateien aus älteren Fassungen und die Einstellungsseite.
//!
//! Hilfsprozesse speichern nichts selbst. Was sie als angenommen melden, gilt nur, wenn der Anwender in dieser Sitzung
//! genau diesem Fingerabdruck zugestimmt hat ([`confirmed`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rj_core::trust::{split_host_port, TrustStore, X509};
use rj_core::{Protocol, TrustEntry, TrustKind};
use rj_ipc::msg::SecurityInfo;
use rj_ipc::ConnectRequest;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::app::App;

/// Endung des Profils der unsichtbaren Felderkennung; ihre Zertifikate gelten für das Ziel selbst.
const PROBE_PROFILE: &str = "-erkennen";

pub(crate) fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn profile_target(profile: &str) -> &str {
    profile.strip_suffix(PROBE_PROFILE).unwrap_or(profile)
}

/// Kennung des Web-Profils wie im Hilfsprozess: die des Ziels, ohne eigene (z. B. Weboberfläche eines Hypervisors) aus
/// Rechner und Port; in der Schreibweise des Profilordners.
fn web_profile(options: &Value, host: &str, port: u16) -> String {
    let own = options["profile"].as_str().map(|p| profile_target(p).to_string());
    let key = own.unwrap_or_else(|| {
        let opts: rj_web::WebOptions = serde_json::from_value(options.clone()).unwrap_or_default();
        rj_web::start_url(&opts, host, port).map(|u| format!("{}-{}", u.host, u.port)).unwrap_or_default()
    });
    folder_name(&key)
}

fn folder_name(key: &str) -> String {
    rj_web::profile_dir(Path::new(""), key).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Ziel hinter einem Tunnel: Rechner und Port, unter denen angenommen wird, statt des lokalen Tunnelendes.
fn alias(options: &Value) -> Option<(String, u16)> {
    options["host_key_alias"].as_str().and_then(split_host_port)
}

/// `target` eines Eintrags zu einem Web-Profil.
pub(crate) fn web_target(profile: &str) -> String {
    folder_name(profile_target(profile))
}

/// Angenommene Zertifikate eines Web-Profils.
pub(crate) fn web_entries(store: &TrustStore, profile: &str) -> Vec<TrustEntry> {
    let p = folder_name(profile_target(profile));
    store.of(TrustKind::Web).into_iter().filter(|e| e.target.as_deref() == Some(p.as_str())).collect()
}

/// Verbindungsauftrag mit den Einträgen, die für dieses Ziel gelten. RDP bekommt ein eigenes Verzeichnis.
pub(crate) fn prepare(protocol: Protocol, req: &mut ConnectRequest, store: &TrustStore) -> Option<RdpDir> {
    let mut o: Value = serde_json::from_str(&req.options_json).unwrap_or_else(|_| json!({}));
    if !o.is_object() {
        o = json!({});
    }
    let real = alias(&o).unwrap_or_else(|| (req.host.clone(), req.port));
    let mut dir = None;
    match protocol {
        Protocol::Ssh => o["trust"] = json!(store.of(TrustKind::Ssh)),
        Protocol::Vnc => {
            let l = store.certificate(TrustKind::Vnc, &real.0, real.1).map(|fp| TrustEntry::new(TrustKind::Vnc, &req.host, req.port, X509, &fp));
            o["trust"] = json!(l.into_iter().collect::<Vec<_>>());
        }
        Protocol::Web | Protocol::Proxmox => o["trust"] = json!(web_entries(store, &web_profile(&o, &req.host, req.port))),
        Protocol::Rdp | Protocol::Hyperv if o["config_path"].is_null() => {
            dir = RdpDir::create(store, (&req.host, req.port), (&real.0, real.1));
            if let Some(d) = &dir {
                o["config_path"] = json!(d.path);
            }
        }
        _ => {}
    }
    req.options_json = o.to_string();
    dir
}

/// Eintrag, den ein Hilfsprozess meldet: nur gültig, wenn der Anwender genau diesem Fingerabdruck an dieser Stelle
/// zugestimmt hat. Rechner und Port eines Tunnelendes werden durch das Ziel ersetzt, das Profil durch das der Sitzung.
pub(crate) fn confirmed(mut e: TrustEntry, req: &ConnectRequest, accepted: &[SecurityInfo]) -> Option<TrustEntry> {
    let o: Value = serde_json::from_str(&req.options_json).unwrap_or_default();
    if e.kind == TrustKind::Ssh {
        // Der Fingerabdruck muss zum gemeldeten Schlüssel gehören.
        let key = russh_key(&e)?;
        if key != e.fingerprint {
            return None;
        }
    }
    let ok = accepted.iter().any(|i| i.fingerprint.eq_ignore_ascii_case(&e.fingerprint) && i.host.eq_ignore_ascii_case(&e.host) && i.port == e.port);
    if !ok {
        return None;
    }
    if e.kind != TrustKind::Ssh && e.kind != TrustKind::Web && (e.host.as_str(), e.port) == (req.host.as_str(), req.port) {
        if let Some((h, p)) = alias(&o) {
            (e.host, e.port) = (h, p);
        }
    }
    e.target = (e.kind == TrustKind::Web).then(|| web_profile(&o, &req.host, req.port));
    e.id = Uuid::new_v4();
    e.manual = false;
    Some(e)
}

fn russh_key(e: &TrustEntry) -> Option<String> {
    rj_ssh::known_hosts::fingerprint_openssh(&format!("{} {}", e.algorithm, e.data))
}

/// Verzeichnis für FreeRDP, je Verbindung aus der Schlüsseldatenbank angelegt; verschwindet mit der Sitzung.
pub(crate) struct RdpDir {
    pub path: PathBuf,
}

const LICENSES: &str = "licenses";

impl RdpDir {
    fn root() -> Option<PathBuf> {
        rj_core::config::data_dir().map(|d| d.join("freerdp-sitzungen"))
    }

    fn file(dir: &Path, host: &str, port: u16) -> PathBuf {
        dir.join("server").join(format!("{}_{port}.pem", host.to_ascii_lowercase()))
    }

    /// `wire`: Adresse, zu der FreeRDP verbindet; `real`: Ziel, unter dem angenommen wurde.
    pub fn create(store: &TrustStore, wire: (&str, u16), real: (&str, u16)) -> Option<RdpDir> {
        let path = Self::root()?.join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(path.join("server")).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
        let dir = RdpDir { path };
        // Lizenzen des Terminalservers bleiben je Arbeitsplatz erhalten.
        copy_files(&Self::licenses()?, &dir.path.join(LICENSES));
        for e in store.of(TrustKind::Rdp) {
            let (h, p) = if e.host.eq_ignore_ascii_case(real.0) && e.port == real.1 { wire } else { (e.host.as_str(), e.port) };
            let _ = std::fs::write(Self::file(&dir.path, h, p), &e.data);
        }
        Some(dir)
    }

    fn licenses() -> Option<PathBuf> {
        rj_core::config::data_dir().map(|d| d.join("freerdp").join(LICENSES))
    }

    /// Alle Zertifikate, die jetzt im Verzeichnis stehen.
    pub fn entries(&self) -> Vec<TrustEntry> {
        read_rdp(&self.path)
    }

    /// Reste abgestürzter Läufe entfernen (älter als ein Tag).
    pub fn clean_old() {
        for d in Self::root().and_then(|r| std::fs::read_dir(r).ok()).into_iter().flatten().flatten() {
            let old = d.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > std::time::Duration::from_secs(86_400));
            if old {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
    }
}

impl Drop for RdpDir {
    fn drop(&mut self) {
        if let Some(l) = Self::licenses() {
            copy_files(&self.path.join(LICENSES), &l);
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn copy_files(from: &Path, to: &Path) {
    for f in std::fs::read_dir(from).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
        if std::fs::create_dir_all(to).is_ok() {
            let _ = std::fs::copy(f.path(), to.join(f.file_name()));
        }
    }
}

/// Zertifikate aus der Ablage von FreeRDP (`server/<rechner>_<port>.pem`).
fn read_rdp(dir: &Path) -> Vec<TrustEntry> {
    std::fs::read_dir(dir.join("server"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            let (host, port) = name.strip_suffix(".pem")?.rsplit_once('_')?;
            let pem = std::fs::read_to_string(f.path()).ok()?;
            let fp = crate::certcheck::pem_fingerprint(&pem)?;
            Some(TrustEntry { data: pem, ..TrustEntry::new(TrustKind::Rdp, host, port.parse().ok()?, X509, &fp) })
        })
        .collect()
}

/// Alles, was ältere Fassungen an diesem Arbeitsplatz als Dateien abgelegt haben.
pub(crate) fn read_files(data: &Path) -> Vec<TrustEntry> {
    let mut out = rj_ssh::known_hosts::KnownHosts::new(data.join("known_hosts")).entries();
    out.extend(read_rdp(&data.join("freerdp")));
    for d in std::fs::read_dir(data.join("web-profile")).into_iter().flatten().flatten() {
        let profile = d.file_name().to_string_lossy().into_owned();
        let certs = rj_web::AcceptedCerts::load(&d.path());
        // Einträge ohne Port gelten je Rechner; mit Port 0 bleibt das so.
        rj_core::trust::put(
            &mut out,
            certs
                .hosts
                .iter()
                .map(|(k, fp)| rj_web::AcceptedCerts::entry(k, fp, Some(profile_target(&profile))))
                .collect(),
        );
    }
    let map = |name: &str| -> BTreeMap<String, String> { std::fs::read(data.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() };
    let mut certs = |kind, l: Vec<(String, String)>| out.extend(l.into_iter().filter_map(|(k, fp)| split_host_port(&k).map(|(h, p)| TrustEntry::new(kind, &h, p, X509, &fp))));
    certs(TrustKind::Https, map("https-zertifikate.json").into_iter().collect());
    certs(TrustKind::Hypervisor, map("proxmox-zertifikate.json").into_iter().collect());
    certs(TrustKind::Vnc, rj_vnc::client::KnownCerts::new(data.join("vnc_certs")).all());
    out
}

/// Zur Übernahme angebotener Bestand.
#[derive(Default)]
pub(crate) struct Import {
    /// Neu für die Schlüsseldatenbank.
    fresh: Vec<TrustEntry>,
    /// Widerspruch: (Eintrag dieses Arbeitsplatzes, Eintrag der Schlüsseldatenbank).
    conflicts: Vec<(TrustEntry, TrustEntry)>,
    sources: Vec<String>,
}

/// Laufende Übernahme: in Blöcken, damit die Oberfläche den Fortschritt zeigen kann.
pub(crate) struct Run {
    rest: std::vec::IntoIter<TrustEntry>,
    total: usize,
    done: usize,
    added: usize,
    sources: Vec<String>,
    /// Stand davor, falls das Speichern scheitert.
    before: Vec<TrustEntry>,
}

/// Quelle „Dateien dieses Arbeitsplatzes“ im Merker.
const SOURCE_FILES: &str = "dateien";

fn marker_file() -> Option<PathBuf> {
    rj_core::config::data_dir().map(|d| d.join("vertrauen-uebernommen.json"))
}

fn marker() -> BTreeMap<String, Vec<String>> {
    marker_file().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn compare(found: Vec<TrustEntry>, have: &[TrustEntry], sources: Vec<String>) -> Import {
    let mut i = Import { sources, ..Default::default() };
    for e in found {
        let same = |x: &&TrustEntry| {
            if e.kind == TrustKind::Allowed && x.kind == e.kind {
                let eq = |a: &str, b: &str| !a.is_empty() && a == b;
                return x.port == e.port && x.host.eq_ignore_ascii_case(&e.host) && (eq(&x.fingerprint, &e.fingerprint) || eq(&x.fingerprint_md5, &e.fingerprint_md5));
            }
            x.same_place(&e)
        };
        match have.iter().find(same) {
            None => i.fresh.push(e),
            Some(x) if x.kind != TrustKind::Allowed && x.fingerprint != e.fingerprint => i.conflicts.push((e, x.clone())),
            Some(_) => {}
        }
    }
    i
}

fn view(e: &TrustEntry) -> Value {
    json!({ "id": e.id, "kind": e.kind, "host": e.host, "port": e.port, "algorithm": e.algorithm, "fingerprint": e.fingerprint, "fingerprint_md5": e.fingerprint_md5, "accepted": e.accepted, "manual": e.manual, "target": e.target })
}

impl App {
    pub(crate) fn trust_writable(&self) -> bool {
        !self.demo && !self.locked && self.vault.as_ref().is_some_and(|v| !v.index().read_only)
    }

    /// Zwischenstand aus dem Index füllen.
    pub(crate) fn trust_sync(&self) {
        self.trust.load(self.index.trusted.clone(), self.trust_writable());
    }

    /// Im Takt der Oberfläche: Angenommenes in den Index übernehmen. Gespeichert wird von selbst, sofern sonst nichts
    /// ungespeichert ist; sonst kommt es mit dem nächsten Speichern mit.
    pub(crate) fn trust_adopt(&mut self) {
        // Während einer Übernahme nichts dazwischenschieben; kommt danach an die Reihe.
        if self.trust_run.is_some() {
            return;
        }
        let mut added = self.trust.take_added();
        if added.is_empty() || !self.trust_writable() {
            return;
        }
        let at = now();
        added.iter_mut().filter(|e| e.accepted.is_empty()).for_each(|e| e.accepted = at.clone());
        self.trust_change(|l| rj_core::trust::put(l, added) > 0);
    }

    /// Liste ändern, ohne Schritt für „Rückgängig“.
    fn trust_change(&mut self, f: impl FnOnce(&mut Vec<TrustEntry>) -> bool) -> bool {
        let clean = !self.has_unsaved_changes();
        let changed = f(&mut self.index.trusted);
        if changed {
            if let Some(v) = self.vault.as_mut() {
                let _ = v.set_index(self.index.clone());
            }
            if clean {
                self.autosave.request(std::time::Instant::now());
            }
        }
        self.trust_sync();
        changed
    }

    /// Bestand, den eine Erweiterung bisher selbst geführt hat, zur Übernahme anbieten (`source`: ihr Name dafür, `origin`: Herkunft für den
    /// Anwender).
    pub(crate) fn trust_offer(&mut self, source: &str, origin: &str, list: Vec<TrustEntry>) {
        self.trust_offers.insert(source.to_string(), (origin.to_string(), list));
    }

    /// Operation `trust`. `do`: `list`; `delete` (`ids`); `change` (`id`, `host`, `port`); `import_info`, `import_begin`, `import_step`, `import_save`
    /// (`mine`: Kennungen der Widersprüche, bei denen der Eintrag dieses Arbeitsplatzes gelten soll).
    pub(crate) fn op_trust(&mut self, c: &Value) -> Result<Value, String> {
        let open = |app: &App| if app.trust_writable() { Ok(()) } else { Err("Die Schlüsseldatenbank ist gesperrt oder nur lesbar.".to_string()) };
        let ids = |k: &str| -> Vec<Uuid> { c[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok())).collect() };
        match c["do"].as_str().unwrap_or("list") {
            "list" => {
                self.trust_adopt();
                let mut names = std::collections::HashMap::new();
                // Ziele unter derselben Adresse, damit sich ein Eintrag auch über den Namen finden lässt.
                let mut at: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
                self.index.for_each_target(|t| {
                    names.insert(t.id.to_string(), t.name.clone());
                    for h in std::iter::once(&t.host).chain(t.ways.iter().map(|w| &w.host)).filter(|h| !h.trim().is_empty()) {
                        let l = at.entry(h.trim().to_lowercase()).or_default();
                        if !l.contains(&t.name) {
                            l.push(t.name.clone());
                        }
                    }
                });
                let rows: Vec<Value> = self
                    .index
                    .trusted
                    .iter()
                    .map(|e| {
                        let mut v = view(e);
                        v["target_name"] = json!(e.target.as_ref().and_then(|t| names.get(t)));
                        v["names"] = json!(at.get(&e.host.to_lowercase()));
                        v
                    })
                    .collect();
                Ok(json!({ "rows": rows, "open": self.vault.is_some(), "writable": self.trust_writable() }))
            }
            "delete" => {
                open(self)?;
                let l = ids("ids");
                self.trust_change(|t| {
                    let n = t.len();
                    t.retain(|e| !l.contains(&e.id));
                    t.len() != n
                });
                Ok(json!({ "ok": true }))
            }
            "change" => {
                open(self)?;
                let id = c["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or("Eintrag fehlt")?;
                let host = c["host"].as_str().unwrap_or_default().trim().to_string();
                if host.is_empty() || host.chars().count() > 250 || host.contains(|x: char| x.is_whitespace() || x == '/') {
                    return Err("Bitte Adresse oder Namen eintragen, ohne „/“ und Leerzeichen.".into());
                }
                let mut e = self.index.trusted.iter().find(|e| e.id == id).cloned().ok_or("Eintrag nicht gefunden")?;
                let port = c["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0 || e.port == 0).ok_or("Bitte einen Port von 1 bis 65535 eintragen.")?;
                if (e.host.as_str(), e.port) == (host.as_str(), port) {
                    return Ok(json!({ "ok": true }));
                }
                (e.host, e.port, e.manual) = (host, port, true);
                if self.index.trusted.iter().any(|x| x.id != id && x.same_place(&e)) {
                    return Err("Für diese Adresse gibt es schon einen Eintrag.".into());
                }
                self.trust_change(|t| t.iter_mut().find(|x| x.id == id).map(|x| *x = e).is_some());
                Ok(json!({ "ok": true }))
            }
            "import_info" => Ok(self.trust_import_info()),
            // Übernehmen in drei Schritten: beginnen (`mine`: Einträge, bei denen dieser Arbeitsplatz gilt), blockweise
            // eintragen bis `done` = `total`, dann speichern. Erst danach gilt die Übernahme als erledigt; scheitert das
            // Speichern, bleibt alles wie vorher und die Frage kommt nach dem nächsten Entsperren wieder.
            "import_begin" => {
                open(self)?;
                let i = self.trust_import.take().ok_or("Nichts zu übernehmen")?;
                let mine = ids("mine");
                let at = now();
                let mut l = i.fresh;
                l.extend(i.conflicts.into_iter().map(|c| c.0).filter(|e| mine.contains(&e.id)));
                l.iter_mut().filter(|e| e.accepted.is_empty()).for_each(|e| e.accepted = at.clone());
                let total = l.len();
                self.trust_run = Some(Run { rest: l.into_iter(), total, done: 0, added: 0, sources: i.sources, before: self.index.trusted.clone() });
                Ok(json!({ "total": total }))
            }
            "import_step" => {
                let r = self.trust_run.as_mut().ok_or("Die Übernahme wurde unterbrochen (Schlüsseldatenbank gesperrt?)")?;
                let block: Vec<TrustEntry> = r.rest.by_ref().take((r.total / 40).max(25)).collect();
                r.done += block.len();
                r.added += rj_core::trust::put(&mut self.index.trusted, block);
                Ok(json!({ "done": r.done, "total": r.total }))
            }
            "import_save" => {
                let r = self.trust_run.take().ok_or("Die Übernahme wurde unterbrochen (Schlüsseldatenbank gesperrt?)")?;
                match self.trust_import_save(r.done == r.total) {
                    Ok(()) => {
                        self.trust_import_done(&r.sources);
                        self.trust_sync();
                        Ok(json!({ "added": r.added }))
                    }
                    Err(e) => {
                        self.index.trusted = r.before;
                        if let Some(v) = self.vault.as_mut() {
                            let _ = v.set_index(self.index.clone());
                        }
                        self.trust_sync();
                        Err(e)
                    }
                }
            }
            x => Err(format!("Unbekannte Aktion „{x}“")),
        }
    }

    /// Nach dem Entsperren: Was gibt es an diesem Arbeitsplatz zu übernehmen? Leer, wenn schon geschehen oder nichts da
    /// ist. Vorhandene Dateien bleiben liegen und werden danach nicht mehr gelesen.
    fn trust_import_info(&mut self) -> Value {
        self.trust_import = None;
        if !self.trust_writable() {
            return json!({});
        }
        let Some(key) = self.vault.as_ref().map(|v| v.path().display().to_string()) else { return json!({}) };
        let done = marker().get(&key).cloned().unwrap_or_default();
        let mut sources = Vec::new();
        let mut found = Vec::new();
        if !done.iter().any(|d| d == SOURCE_FILES) {
            sources.push(SOURCE_FILES.to_string());
            found.extend(rj_core::config::data_dir().map(|d| read_files(&d)).unwrap_or_default());
        }
        // Herkunft der Einträge, die nicht aus den Dateien dieses Arbeitsplatzes stammen.
        let mut origins = std::collections::HashMap::new();
        for (s, (origin, l)) in self.trust_offers.iter().filter(|(s, _)| !done.contains(s)) {
            sources.push(s.clone());
            for e in l {
                origins.insert(e.id, origin.clone());
                found.push(e.clone());
            }
        }
        if sources.is_empty() {
            return json!({});
        }
        let i = compare(found, &self.index.trusted, sources);
        if i.fresh.is_empty() && i.conflicts.is_empty() {
            self.trust_import_done(&i.sources);
            return json!({});
        }
        // Je Herkunft (leer: Dateien dieses Arbeitsplatzes) und Art.
        let mut counts: BTreeMap<(Option<&String>, TrustKind), usize> = BTreeMap::new();
        i.fresh.iter().for_each(|e| *counts.entry((origins.get(&e.id), e.kind)).or_default() += 1);
        let r = json!({
            "counts": counts.iter().map(|((o, k), n)| json!({ "kind": k, "count": n, "origin": o })).collect::<Vec<_>>(),
            "conflicts": i.conflicts.iter().map(|(m, d)| json!({ "mine": view(m), "database": view(d) })).collect::<Vec<_>>(),
        });
        self.trust_import = Some(i);
        r
    }

    fn trust_import_save(&mut self, complete: bool) -> Result<(), String> {
        if !complete {
            return Err("Die Übernahme ist nicht vollständig".into());
        }
        if !self.trust_writable() {
            return Err("Die Schlüsseldatenbank ist gesperrt oder nur lesbar.".into());
        }
        let index = self.index.clone();
        self.vault.as_mut().ok_or("Die Schlüsseldatenbank ist gesperrt")?.set_index(index).map_err(|e| e.to_string())?;
        self.save_now(std::time::Instant::now()).map_or(Ok(()), Err)
    }

    fn trust_import_done(&self, sources: &[String]) {
        let (Some(p), Some(v)) = (marker_file(), self.vault.as_ref()) else { return };
        let mut m = marker();
        let l = m.entry(v.path().display().to_string()).or_default();
        l.extend(sources.iter().filter(|s| !l.contains(s)).cloned().collect::<Vec<_>>());
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = rj_core::fsutil::atomic_write_with_backup(&p, &serde_json::to_vec_pretty(&m).unwrap_or_default()) {
            eprintln!("Merker der Übernahme nicht gespeichert: {e}");
        }
    }

    /// Liste erlaubter Host keys einer Erweiterung lesen bzw. ganz ersetzen (Host-Operationen `allowed_host_keys` und
    /// `set_allowed_host_keys`).
    pub(crate) fn allowed_host_keys(&self) -> Vec<TrustEntry> {
        self.index.trusted.iter().filter(|e| e.kind == TrustKind::Allowed).cloned().collect()
    }

    pub(crate) fn set_allowed_host_keys(&mut self, list: Vec<TrustEntry>) -> Result<(), String> {
        if !self.trust_writable() {
            return Err("Die Schlüsseldatenbank ist gesperrt oder nur lesbar.".into());
        }
        let list: Vec<TrustEntry> = list.into_iter().map(|e| TrustEntry { kind: TrustKind::Allowed, target: None, data: String::new(), ..e }).collect();
        self.trust_change(|t| {
            let before = t.clone();
            t.retain(|e| e.kind != TrustKind::Allowed);
            t.extend(list);
            *t != before
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::app_with_vault;

    const KEY: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIKyAnCq2Gk7BPfqYFQiNcGYgWfm4W8KibIapJ/jZJJGt";

    fn req(options: Value) -> ConnectRequest {
        ConnectRequest { host: "127.0.0.1".into(), port: 40001, width: 1, height: 1, options_json: options.to_string(), connect_timeout_secs: 1, keepalive_secs: 1 }
    }

    fn info(host: &str, port: u16, fp: &str) -> SecurityInfo {
        SecurityInfo { host: host.into(), port, fingerprint: fp.into(), ..Default::default() }
    }

    /// Ein Hilfsprozess kann nichts eintragen, dem der Anwender nicht zugestimmt hat.
    #[test]
    fn only_what_the_user_confirmed_is_kept() {
        let r = req(json!({ "host_key_alias": "192.0.2.7:5900", "profile": "ziel-erkennen" }));
        let e = TrustEntry::new(TrustKind::Vnc, "127.0.0.1", 40001, X509, "aa:bb");
        assert!(confirmed(e.clone(), &r, &[]).is_none());
        assert!(confirmed(e.clone(), &r, &[info("127.0.0.1", 40001, "aa:cc")]).is_none(), "anderer Fingerabdruck");
        assert!(confirmed(e.clone(), &r, &[info("192.0.2.9", 40001, "aa:bb")]).is_none(), "anderer Rechner");
        let k = confirmed(e, &r, &[info("127.0.0.1", 40001, "AA:BB")]).unwrap();
        assert_eq!((k.host.as_str(), k.port, k.target), ("192.0.2.7", 5900, None), "Tunnelende durch das Ziel ersetzt");
        let w = confirmed(TrustEntry::new(TrustKind::Web, "ap", 443, X509, "aa"), &r, &[info("ap", 443, "AA")]).unwrap();
        assert_eq!(w.target.as_deref(), Some("ziel"));
        // SSH: Fingerabdruck und Schlüssel müssen zusammengehören.
        let mut s = TrustEntry { data: KEY.into(), ..TrustEntry::new(TrustKind::Ssh, "h", 22, "ssh-ed25519", "SHA256:falsch") };
        assert!(confirmed(s.clone(), &r, &[info("h", 22, "SHA256:falsch")]).is_none());
        s.fingerprint = russh_key(&s).unwrap();
        assert!(confirmed(s.clone(), &r, &[info("h", 22, &s.fingerprint)]).is_some());
    }

    #[test]
    fn requests_carry_only_what_belongs_to_the_target() {
        let web = |t: &str| TrustEntry { target: Some(t.into()), ..TrustEntry::new(TrustKind::Web, "ap", 443, X509, "aa") };
        let store = TrustStore::with(vec![web("a"), web("b"), TrustEntry::new(TrustKind::Vnc, "192.0.2.7", 5900, X509, "cc")]);
        let trust = |p, o: Value| -> Vec<TrustEntry> {
            let mut r = req(o);
            prepare(p, &mut r, &store);
            serde_json::from_value(serde_json::from_str::<Value>(&r.options_json).unwrap()["trust"].clone()).unwrap()
        };
        assert_eq!(trust(Protocol::Web, json!({ "profile": "a" })).len(), 1);
        assert!(trust(Protocol::Web, json!({ "profile": "c" })).is_empty());
        assert!(trust(Protocol::Vnc, json!({})).is_empty());
        let v = trust(Protocol::Vnc, json!({ "host_key_alias": "192.0.2.7:5900" }));
        assert_eq!((v[0].host.as_str(), v[0].port, v[0].fingerprint.as_str()), ("127.0.0.1", 40001, "cc"));
    }

    /// Weboberfläche ohne eigenes Profil: Angenommenes wird unter Rechner und Port wiedergefunden.
    #[test]
    fn web_interface_without_a_profile_is_found_again() {
        let mut r = req(json!({ "clipboard_limit": 1 }));
        (r.host, r.port) = ("192.0.2.8".into(), 8006);
        let e = confirmed(TrustEntry::new(TrustKind::Web, "192.0.2.8", 8006, X509, "aa"), &r, &[info("192.0.2.8", 8006, "AA")]).unwrap();
        let store = TrustStore::with(vec![e]);
        prepare(Protocol::Proxmox, &mut r, &store);
        assert_eq!(serde_json::from_str::<Value>(&r.options_json).unwrap()["trust"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn files_of_older_versions_are_read_completely() {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let p = d.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        w("known_hosts", &format!("192.0.2.1 ssh-ed25519 {KEY}\n[192.0.2.1]:2222 ssh-ed25519 {KEY}\n"));
        w("freerdp/server/srv_01.example.test_3389.pem", "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n");
        w("web-profile/z1/zertifikate.json", r#"{"hosts":{"ap":"AA:BB","ap:4343":"AA:CC"}}"#);
        w("web-profile/z1-erkennen/zertifikate.json", r#"{"hosts":{"ap":"AA:BB"}}"#);
        w("https-zertifikate.json", r#"{"192.0.2.2:443":"aa"}"#);
        w("proxmox-zertifikate.json", r#"{"192.0.2.3:8006":"bb"}"#);
        w("vnc_certs", "192.0.2.4:5900 cc\n");
        let l = read_files(d.path());
        let n = |k| l.iter().filter(|e| e.kind == k).count();
        assert_eq!([TrustKind::Ssh, TrustKind::Rdp, TrustKind::Web, TrustKind::Https, TrustKind::Hypervisor, TrustKind::Vnc].map(n), [2, 1, 2, 1, 1, 1]);
        let rdp = l.iter().find(|e| e.kind == TrustKind::Rdp).unwrap();
        assert_eq!((rdp.host.as_str(), rdp.port), ("srv_01.example.test", 3389));
        // Zweiter Arbeitsplatz: Gleiches entfällt, Fehlendes kommt dazu, Widersprüche entscheidet der Anwender.
        let mut have = l.clone();
        have.retain(|e| e.kind != TrustKind::Vnc);
        have.iter_mut().filter(|e| e.kind == TrustKind::Https).for_each(|e| e.fingerprint = "zz".into());
        let i = compare(l, &have, Vec::new());
        assert_eq!((i.fresh.len(), i.conflicts.len()), (1, 1));
        assert_eq!((i.conflicts[0].0.fingerprint.as_str(), i.conflicts[0].1.fingerprint.as_str()), ("aa", "zz"));
    }

    #[test]
    fn accepted_keys_reach_the_database_and_lock_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        app.trust_sync();
        assert!(app.trust.accept_certificate(TrustKind::Https, "192.0.2.1", 443, "aa"));
        app.trust_adopt();
        assert!(!app.index.trusted[0].accepted.is_empty());
        // Rückgängig nimmt die Annahme nicht zurück, eine Erweiterung kann sie nicht überschreiben.
        let label = app.history.last_label().map(str::to_string);
        assert_ne!(label.as_deref(), Some("trust"));
        app.save_with(None);
        let v = rj_kdbx::Vault::open(&path, key, rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        assert_eq!(v.index().index.trusted, app.index.trusted);
        let id = app.index.trusted[0].id;
        app.op_trust(&json!({ "do": "change", "id": id, "host": "192.0.2.5", "port": 8443 })).unwrap();
        assert_eq!(app.trust.certificate(TrustKind::Https, "192.0.2.5", 8443).as_deref(), Some("aa"));
        assert!(app.op_trust(&json!({ "do": "change", "id": id, "host": "a b", "port": 1 })).is_err());
        app.op_trust(&json!({ "do": "delete", "ids": [id] })).unwrap();
        assert!(app.trust.entries().is_empty() && app.index.trusted.is_empty());
        app.trust.accept_certificate(TrustKind::Https, "192.0.2.1", 443, "aa");
        let list = json!({ "do": "list" });
        let before = app.op_trust(&list).unwrap();
        assert_eq!(before["open"], true);
        assert_eq!(before["rows"].as_array().unwrap().len(), 1);
        app.lock(false).unwrap();
        let after = app.op_trust(&list).unwrap();
        assert_eq!(after["open"], false);
        assert_eq!(after["writable"], false);
        assert_eq!(after["rows"], json!([]));
        assert!(app.trust.entries().is_empty(), "gesperrt: nichts bleibt im Speicher");
        assert!(!app.trust.accept_certificate(TrustKind::Https, "192.0.2.1", 443, "aa"));
    }
}

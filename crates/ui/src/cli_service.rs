//! Dienst für Befehlszeilen-Sitzungen, SNMP und externe Programme mit den Zugangsdaten des Kerns. Erweiterungen
//! bekommen Zugangsscheine (Nummern); die Zugangsdaten bleiben hier und werden beim Sperren verworfen.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rj_plugin_api::{CliOptions, CliOutput, CliTicket, DialogStep};
use rj_ssh::known_hosts::KnownHosts;
use serde_json::{json, Value};

use crate::cli::{ssh_try_steps, CliError, Cred, Telnet};
use rj_core::{Protocol, PsrpTransport};
use rj_ipc::CredentialPayload;

/// Alles, was eine Aufgabe für ein Ziel braucht (vorab aus Index und KDBX ermittelt).
pub struct JobSpec {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub credentials: CredentialPayload,
    pub transport: Option<PsrpTransport>,
    /// Ältere SSH-Verfahren zulassen (Option des Ziels).
    pub legacy: bool,
}

enum Ticket {
    /// SSH (bei Bedarf Telnet) zu einer Adresse mit aufgelösten Zugangsdaten; `cred`: Eintrag der Zugangsdaten in
    /// der Schlüsseldatenbank (Kennung, kein Geheimnis – zum Erkennen gleicher Zugangsdaten); `einmal`: Fingerabdruck
    /// eines geänderten Host-Schlüssels, dem für dieses Ticket zugestimmt wurde.
    Cli { spec: JobSpec, known: KnownHosts, cred: Option<uuid::Uuid>, einmal: Option<String> },
    /// Offene SSH-Verbindung des Kerns (Inventar): Befehle laufen darauf, der Kern trennt danach. Mit den Angaben
    /// für eine frische Verbindung (Geräte, die nach einem Befehl den Kanal schließen).
    Open { open: OpenSsh },
    /// SNMP-Zugangsdaten eines Geräts.
    /// `lenient`: Höchstgröße der Gegenstelle begrenzen statt ablehnen (siehe `rj_snmp::Client::open_with`).
    Snmp { device: rj_snmp::Device, lenient: bool },
    /// HTTPS mit den Zugangsdaten eines Ziels bzw. Wegs (siehe [`crate::https_ticket`]).
    Http { spec: Arc<crate::https_ticket::HttpSpec> },
    /// Wird gerade benutzt (aus der Tabelle genommen).
    Busy,
}

/// Offene SSH-Verbindung samt Angaben zum Neuverbinden (Host-Schlüssel sind nach der ersten Verbindung bekannt).
pub struct OpenSsh {
    pub rt: tokio::runtime::Runtime,
    pub conn: rj_ssh::client::SshConnection,
    pub params: rj_ssh::client::SshParams,
    pub known: KnownHosts,
    pub ask: crate::overview::remote::AskSender,
}

#[derive(Default)]
pub struct CliService {
    tickets: Mutex<HashMap<u64, Ticket>>,
    next: AtomicU64,
    /// Gestartete externe Programme (Prozessnummer → Kind), zum Beenden und für den Zustand.
    children: Mutex<HashMap<u32, std::process::Child>>,
    /// Abbruch je laufendem Schein (siehe [`CliService::abort`]).
    aborts: Mutex<HashMap<u64, Arc<std::sync::atomic::AtomicBool>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl CliService {
    fn put(&self, t: Ticket) -> CliTicket {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.tickets).insert(id, t);
        CliTicket(id)
    }

    /// Schein für SSH/Telnet mit aufgelösten Zugangsdaten (`cred`: Eintrag in der Schlüsseldatenbank).
    pub fn issue(&self, spec: JobSpec, known: KnownHosts, cred: Option<uuid::Uuid>) -> CliTicket {
        self.put(Ticket::Cli { spec, known, cred, einmal: crate::hostkeys::zugestimmt() })
    }

    /// Schein für eine offene Verbindung (der Aufrufer holt sie mit [`take_open`](Self::take_open) zurück).
    pub fn issue_open(&self, open: OpenSsh) -> CliTicket {
        self.put(Ticket::Open { open })
    }

    pub fn issue_snmp(&self, device: rj_snmp::Device) -> CliTicket {
        self.put(Ticket::Snmp { device, lenient: false })
    }

    /// SNMP-Schein mit Option „Höchstgröße der Gegenstelle begrenzen“.
    pub fn issue_snmp_with(&self, device: rj_snmp::Device, lenient: bool) -> CliTicket {
        self.put(Ticket::Snmp { device, lenient })
    }

    /// Schein für HTTPS-Anfragen (Zugangsdaten bleiben im Kern).
    pub fn issue_http(&self, spec: crate::https_ticket::HttpSpec) -> CliTicket {
        self.put(Ticket::Http { spec: Arc::new(spec) })
    }

    /// HTTPS-Anfrage über einen Schein (siehe [`crate::https_ticket::request`]); mehrere Anfragen dürfen gleichzeitig
    /// laufen.
    pub fn http(&self, t: CliTicket, a: &Value) -> Result<Value, String> {
        let spec = match lock(&self.tickets).get(&t.0) {
            Some(Ticket::Http { spec }) => spec.clone(),
            Some(_) => return Err("Kein HTTPS-Ticket".into()),
            None => return Err("Ticket unbekannt oder verfallen (Schlüsseldatenbank gesperrt?)".into()),
        };
        crate::https_ticket::request(&spec, a)
    }

    pub fn take_open(&self, t: CliTicket) -> Option<OpenSsh> {
        match lock(&self.tickets).remove(&t.0) {
            Some(Ticket::Open { open }) => Some(open),
            _ => None,
        }
    }

    /// Laufenden Dialog über diesen Schein abbrechen.
    pub fn abort(&self, t: CliTicket) {
        if let Some(f) = lock(&self.aborts).get(&t.0) {
            f.store(true, Ordering::SeqCst);
        }
    }

    /// Wie [`CliService::run`], abbrechbar über [`CliService::abort`] und über den Auftrag `o.job` (`cancelled`).
    pub fn run_abbrechbar(&self, t: CliTicket, steps: &[DialogStep], o: &CliOptions, job_cancelled: impl Fn(u64) -> bool + Send + Sync + 'static) -> Result<CliOutput, String> {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        lock(&self.aborts).insert(t.0, flag.clone());
        let job = o.job;
        let r = crate::cli::mit_abbruch(Arc::new(move || flag.load(Ordering::SeqCst) || (job != 0 && job_cancelled(job))), || self.run(t, steps, o));
        lock(&self.aborts).remove(&t.0);
        r
    }

    pub fn revoke(&self, t: CliTicket) {
        lock(&self.tickets).remove(&t.0);
    }

    /// Beim Sperren: alle Scheine verwerfen.
    pub fn clear(&self) {
        for flag in lock(&self.aborts).values() {
            flag.store(true, Ordering::SeqCst);
        }
        lock(&self.tickets).clear();
    }

    /// Adresse und Port hinter einem Schein (ohne Zugangsdaten).
    pub fn info(&self, t: CliTicket) -> Value {
        match lock(&self.tickets).get(&t.0) {
            Some(Ticket::Cli { spec, cred, .. }) => json!({ "host": spec.host, "port": spec.port, "user": spec.credentials.username, "legacy": spec.legacy, "cred_id": cred }),
            Some(Ticket::Snmp { device, .. }) => json!({ "host": device.host, "port": device.port }),
            Some(Ticket::Http { spec }) => json!({ "https": true, "host": spec.host, "port": spec.port, "user": spec.credentials.username }),
            Some(Ticket::Open { open }) => json!({ "open": true, "host": open.params.host, "port": open.params.port, "user": open.params.user }),
            Some(Ticket::Busy) => json!({ "busy": true }),
            None => Value::Null,
        }
    }

    /// Sitzung: je Aufruf eine Verbindung, die Schritte, dann trennen. Switch-CLI: SSH, bei abgelehntem
    /// Schlüsseltausch ältere Verfahren, bei abgelehnter Verbindung Telnet (wenn erlaubt). Sonst die einfache Shell
    /// mit Eingabeaufforderung (Controller, APs) über die offene bzw. neue Verbindung.
    /// PowerShell-Skript über ein Ticket eines Windows-Ziels (PowerShell-Remoting mit dem Transport des Ziels).
    /// Liefert die Ausgabezeilen und die Fehlerzeilen getrennt. Ab 0.1.85.
    pub fn ps_run(&self, t: CliTicket, script: &str) -> Result<Value, String> {
        let taken = {
            let mut tab = lock(&self.tickets);
            match tab.get(&t.0) {
                Some(Ticket::Cli { spec, .. }) if spec.protocol == rj_core::Protocol::Psrp => {}
                Some(Ticket::Busy) => return Err("Ticket ist gerade in Benutzung".into()),
                Some(_) => return Err("Kein PowerShell-Ticket".into()),
                None => return Err("Ticket unbekannt oder verfallen (Schlüsseldatenbank gesperrt?)".into()),
            }
            let taken = tab.remove(&t.0).ok_or("Ticket unbekannt")?;
            tab.insert(t.0, Ticket::Busy);
            taken
        };
        let result = match &taken {
            Ticket::Cli { spec, .. } => {
                let transport = rj_core::PsrpTransport::effective(spec.transport.clone(), None);
                let pt = rj_psrp::PsTarget { host: spec.host.clone(), username: spec.credentials.username.clone(), domain: spec.credentials.domain.clone(), transport };
                rj_psrp::PsSession::start(&pt, &rj_core::Secret::from_bytes(spec.credentials.password.0.clone())).map_err(|e| rj_psrp::explain(e.to_string())).and_then(|mut sess| {
                    let mut lines = Vec::new();
                    let mut errors = Vec::new();
                    sess.run(script, |r| {
                        if r.stream == "error" {
                            errors.push(r.text.clone());
                        } else {
                            lines.push(r.text.clone());
                        }
                    })
                    .map_err(|e| rj_psrp::explain(e.to_string()))?;
                    Ok(json!({ "lines": lines, "errors": errors }))
                })
            }
            _ => Err("Kein PowerShell-Ticket".into()),
        };
        let mut tab = lock(&self.tickets);
        // Gesperrt während des Laufs: Ticket ist verworfen und bleibt es.
        if let Some(Ticket::Busy) = tab.remove(&t.0) {
            tab.insert(t.0, taken);
        }
        result
    }

    pub fn run(&self, t: CliTicket, steps: &[DialogStep], o: &CliOptions) -> Result<CliOutput, String> {
        // Ein Ticket in Benutzung bleibt unangetastet (sonst ginge es dem verloren, der es gerade benutzt).
        let taken = {
            let mut tab = lock(&self.tickets);
            if matches!(tab.get(&t.0), Some(Ticket::Busy)) {
                return Err("Ticket ist gerade in Benutzung".into());
            }
            let taken = tab.remove(&t.0).ok_or("Ticket unbekannt oder verfallen (Schlüsseldatenbank gesperrt?)")?;
            // Während der Sitzung steht das Ticket als „in Benutzung“ in der Tabelle, damit ein Sperren es verwirft.
            tab.insert(t.0, Ticket::Busy);
            taken
        };
        let limit = Duration::from_secs(o.limit_secs.max(1));
        // Rückfragen mit Kennwort aus einem anderen Ticket (z. B. Dateiserver, den das Gerät selbst anspricht).
        let steps: Vec<DialogStep> = match self.resolve_secrets(steps) {
            Ok(s) => s,
            Err(e) => {
                let mut tab = lock(&self.tickets);
                if let Some(Ticket::Busy) = tab.remove(&t.0) {
                    tab.insert(t.0, taken);
                }
                return Err(e);
            }
        };
        let steps = steps.as_slice();
        let (result, back) = match taken {
            Ticket::Cli { spec, known, cred, einmal } => {
                let used = match &o.host {
                    Some(h) if !h.is_empty() => JobSpec { protocol: spec.protocol, host: h.clone(), port: spec.port, credentials: spec.credentials.clone(), transport: spec.transport.clone(), legacy: spec.legacy },
                    _ => JobSpec { protocol: spec.protocol, host: spec.host.clone(), port: spec.port, credentials: spec.credentials.clone(), transport: spec.transport.clone(), legacy: spec.legacy },
                };
                let r = crate::hostkeys::einmal(einmal.as_deref(), || if o.switch_cli { switch_session(&used, &known, steps, o, limit) } else { shell_session(&used, known.clone(), steps, o, limit) });
                (r, Some(Ticket::Cli { spec, known, cred, einmal }))
            }
            Ticket::Open { mut open } => {
                // Manche Geräte trennen die ganze Verbindung, sobald eine Sitzung bzw. ein Befehl endet: dann neu verbinden.
                if o.fresh || open.conn.is_closed() {
                    open.rt.block_on(open.conn.disconnect());
                    match open.rt.block_on(rj_ssh::client::SshConnection::connect(&open.params, open.known.clone(), open.ask.clone())) {
                        Ok(c) => open.conn = c,
                        Err(e) => {
                            lock(&self.tickets).remove(&t.0);
                            return Err(e.to_string());
                        }
                    }
                }
                let mut r = open_session(&open, steps, o, limit);
                // Hat das Gerät die Verbindung inzwischen getrennt (manche tun das nach jeder Sitzung, erkennbar erst
                // nach einem Moment), einmal neu verbinden und wiederholen.
                if r.as_ref().is_err_and(|e| verbindung_weg(e)) && !crate::cli::abgebrochen() {
                    if let Ok(c) = open.rt.block_on(rj_ssh::client::SshConnection::connect(&open.params, open.known.clone(), open.ask.clone())) {
                        open.rt.block_on(open.conn.disconnect());
                        open.conn = c;
                        r = open_session(&open, steps, o, limit);
                    }
                }
                (r, Some(Ticket::Open { open }))
            }
            Ticket::Snmp { device, lenient } => (Err("Kein Befehlszeilen-Schein".into()), Some(Ticket::Snmp { device, lenient })),
            Ticket::Http { spec } => (Err("Kein Befehlszeilen-Schein".into()), Some(Ticket::Http { spec })),
            Ticket::Busy => (Err("Ticket ist gerade in Benutzung".into()), None),
        };
        let mut tab = lock(&self.tickets);
        match (tab.remove(&t.0), back) {
            // Zwischenzeitlich verworfen (Sperre): nicht wieder eintragen.
            (Some(Ticket::Busy), Some(b)) => {
                tab.insert(t.0, b);
            }
            _ => {}
        }
        result
    }

    /// Dateiübertragung über ein Ticket: `protocol` sftp (SFTP-Subsystem der SSH-Verbindung, keine
    /// Shell), ftp oder ftps (explizit, Zertifikat über die HTTPS-Zertifikatsablage). `op`: `list` (`path`,
    /// `depth`), `get` (`remote`, `local`), `put` (`local`, `remote`). Je Aufruf eine Verbindung; für offene
    /// SSH-Verbindungen deren Kanal.
    pub fn file_op(&self, t: CliTicket, protocol: &str, op: &str, a: &Value) -> Result<Value, String> {
        let taken = {
            let mut tab = lock(&self.tickets);
            if matches!(tab.get(&t.0), Some(Ticket::Busy)) {
                return Err("Ticket ist gerade in Benutzung".into());
            }
            let taken = tab.remove(&t.0).ok_or("Ticket unbekannt oder verfallen (Schlüsseldatenbank gesperrt?)")?;
            tab.insert(t.0, Ticket::Busy);
            taken
        };
        let path = a["path"].as_str().unwrap_or(".");
        let depth = a["depth"].as_u64().unwrap_or(0).min(8) as u32;
        let remote = a["remote"].as_str().unwrap_or_default();
        let local = std::path::PathBuf::from(a["local"].as_str().unwrap_or_default());
        let sftp_on = |rt: &tokio::runtime::Runtime, conn: &rj_ssh::client::SshConnection| -> Result<Value, String> {
            match op {
                "list" => rt.block_on(conn.sftp_list(path, depth)).map_err(|e| e.to_string()).and_then(|l| serde_json::to_value(l).map_err(|e| e.to_string())),
                "get" => rt.block_on(conn.sftp_get(remote, &local)).map(|n| json!({ "bytes": n })).map_err(|e| e.to_string()),
                "put" => rt.block_on(conn.sftp_put(&local, remote)).map(|n| json!({ "bytes": n })).map_err(|e| e.to_string()),
                "mkdir" => rt.block_on(conn.sftp_mkdir(path)).map(|()| json!({ "ok": true })).map_err(|e| e.to_string()),
                _ => Err(format!("Unbekannte Dateioperation „{op}“")),
            }
        };
        let (result, back) = match taken {
            Ticket::Cli { spec, known, cred, einmal } => {
                let r = crate::hostkeys::einmal(einmal.as_deref(), || match rj_files::Scheme::parse(protocol) {
                    Some(scheme) => ftp_op(&spec, &known.store(), scheme, op, path, depth, remote, &local),
                    None if protocol.eq_ignore_ascii_case("sftp") => crate::overview::remote::ssh_open(&spec, spec.port, known.clone()).and_then(|(rt, conn, _, _, _)| {
                        let r = sftp_on(&rt, &conn);
                        rt.block_on(conn.disconnect());
                        r
                    }),
                    None => Err(format!("Unbekanntes Protokoll „{protocol}“ (sftp, ftp, ftps)")),
                });
                (r, Some(Ticket::Cli { spec, known, cred, einmal }))
            }
            Ticket::Open { open } => {
                let r = if protocol.eq_ignore_ascii_case("sftp") { sftp_on(&open.rt, &open.conn) } else { Err("Offene Verbindung: nur sftp".into()) };
                (r, Some(Ticket::Open { open }))
            }
            Ticket::Snmp { device, lenient } => (Err("Kein Befehlszeilen-Schein".into()), Some(Ticket::Snmp { device, lenient })),
            Ticket::Http { spec } => (Err("Kein Befehlszeilen-Schein".into()), Some(Ticket::Http { spec })),
            Ticket::Busy => (Err("Ticket ist gerade in Benutzung".into()), None),
        };
        let mut tab = lock(&self.tickets);
        if let (Some(Ticket::Busy), Some(b)) = (tab.remove(&t.0), back) {
            tab.insert(t.0, b);
        }
        result
    }

    /// `secret_ticket` der Schritte durch das Kennwort des genannten Tickets ersetzen (als geheime Antwort, die
    /// nie ins Protokoll gelangt). Unbekannter Schein = Fehler, damit kein Befehl ohne Antwort hängen bleibt.
    fn resolve_secrets(&self, steps: &[DialogStep]) -> Result<Vec<DialogStep>, String> {
        let tab = lock(&self.tickets);
        steps
            .iter()
            .map(|s| {
                let Some(id) = s.secret_ticket else { return Ok(s.clone()) };
                let pass = match tab.get(&id) {
                    Some(Ticket::Cli { spec, .. }) => String::from_utf8_lossy(&spec.credentials.password.0).into_owned(),
                    Some(Ticket::Http { spec }) => String::from_utf8_lossy(&spec.credentials.password.0).into_owned(),
                    Some(Ticket::Busy) => return Err("Ticket für die Kennwortabfrage ist gerade in Benutzung".into()),
                    _ => return Err("Ticket für die Kennwortabfrage unbekannt oder verfallen".into()),
                };
                Ok(DialogStep { answer: Some(pass), ..s.clone() })
            })
            .collect()
    }

    /// SNMP-Werte über den Schein eines Geräts.
    pub fn snmp_get(&self, t: CliTicket, host: &str, oids: &[String]) -> Result<Value, String> {
        let (d, lenient) = self.snmp_device(t, host)?;
        let mut cl = rj_snmp::Client::open_with(&d, lenient).map_err(|e| e.to_string())?;
        let refs: Vec<&str> = oids.iter().map(String::as_str).collect();
        Ok(snmp_json(cl.get(&refs).map_err(|e| e.to_string())?))
    }

    /// SNMP: Teilbaum lesen (GETNEXT bis zum Ende des Präfixes), höchstens `max` Werte.
    pub fn snmp_walk(&self, t: CliTicket, host: &str, prefix: &str, max: usize) -> Result<Value, String> {
        let (d, lenient) = self.snmp_device(t, host)?;
        let mut cl = rj_snmp::Client::open_with(&d, lenient).map_err(|e| e.to_string())?;
        let mut all = cl.walk(prefix).map_err(|e| e.to_string())?;
        all.truncate(max.max(1));
        Ok(snmp_json(all))
    }

    fn snmp_device(&self, t: CliTicket, host: &str) -> Result<(rj_snmp::Device, bool), String> {
        match lock(&self.tickets).get(&t.0) {
            Some(Ticket::Snmp { device, lenient }) => Ok((rj_snmp::Device { host: if host.is_empty() { device.host.clone() } else { host.to_string() }, ..device.clone() }, *lenient)),
            _ => Err("Kein SNMP-Schein".into()),
        }
    }

    /// Externes Programm mit den Zugangsdaten eines Scheins: `{{user}}`/`{{password}}` in Argumenten, Umgebung und
    /// der ersten Eingabezeile (`stdin`, danach geschlossen); Ausgabe und Fehlerausgabe gehen in die Datei `log`.
    /// Unter Windows ohne Konsolenfenster.
    pub fn run_external(&self, t: CliTicket, program: &str, args: &[String], env: &serde_json::Map<String, Value>, cwd: &str, log: &str, stdin: Option<&str>) -> Result<u32, String> {
        let (user, pass) = match lock(&self.tickets).get(&t.0) {
            Some(Ticket::Cli { spec, .. }) => (spec.credentials.username.clone(), String::from_utf8_lossy(&spec.credentials.password.0).into_owned()),
            _ => return Err("Kein Ticket".into()),
        };
        // JSON-gerecht einsetzen (Anführungszeichen und Rückstriche im Kennwort).
        let fill = |s: &str| s.replace("{{user}}", &json_inner(&user)).replace("{{password}}", &json_inner(&pass));
        let mut cmd = std::process::Command::new(program);
        cmd.args(args.iter().map(|a| fill(a)));
        for (k, v) in env {
            cmd.env(k, fill(v.as_str().unwrap_or_default()));
        }
        if !cwd.is_empty() {
            cmd.current_dir(cwd);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let out = std::fs::File::create(log).map_err(|e| e.to_string())?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        cmd.stdout(out).stderr(err).stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() });
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        if let (Some(text), Some(mut sin)) = (stdin, child.stdin.take()) {
            use std::io::Write;
            let mut line = fill(text).into_bytes();
            let _ = sin.write_all(&line);
            zeroize::Zeroize::zeroize(&mut line);
        }
        let pid = child.id();
        lock(&self.children).insert(pid, child);
        Ok(pid)
    }

    /// Externes Programm beenden.
    pub fn external_stop(&self, pid: u32) {
        if let Some(c) = lock(&self.children).get_mut(&pid) {
            let _ = c.kill();
        }
    }

    /// Zustand eines externen Programms: läuft es noch, sonst sein Rückgabewert (danach vergessen).
    pub fn external_state(&self, pid: u32) -> Value {
        let mut tab = lock(&self.children);
        let Some(c) = tab.get_mut(&pid) else { return json!({ "running": false, "code": Value::Null, "known": false }) };
        match c.try_wait() {
            Ok(Some(st)) => {
                let code = st.code();
                tab.remove(&pid);
                json!({ "running": false, "code": code, "known": true })
            }
            Ok(None) => json!({ "running": true, "known": true }),
            Err(e) => {
                tab.remove(&pid);
                json!({ "running": false, "code": Value::Null, "known": true, "error": e.to_string() })
            }
        }
    }
}

/// Text wie in einem JSON-String (ohne die umschließenden Anführungszeichen).
fn json_inner(s: &str) -> String {
    let j = serde_json::to_string(s).unwrap_or_default();
    j[1..j.len().saturating_sub(1)].to_string()
}

/// Fehler, nach dem die Verbindung selbst weg ist (nicht nur der Befehl gescheitert).
fn verbindung_weg(e: &str) -> bool {
    let l = e.to_lowercase();
    ["disconnected", "channel send error", "channel closed", "connection closed", "broken pipe", "connection reset"].iter().any(|m| l.contains(m))
}

/// Schritte auf einer offenen Verbindung: Switch-Engine (Begrüßung, Seitenumbruch) oder einfache Shell.
fn open_session(open: &OpenSsh, steps: &[DialogStep], o: &CliOptions, limit: Duration) -> Result<CliOutput, String> {
    if o.switch_cli {
        let st = cli_steps(steps);
        let shell = open.rt.block_on(open.conn.open_shell("vt100", o.cols.max(80), 50)).map_err(|e| e.to_string())?;
        let mut ch = crate::cli::SshChan { rt: &open.rt, shell };
        let mut log = String::new();
        let r = crate::cli::run_steps_logged(&mut ch, None, &st, limit, &mut log);
        open.rt.block_on(ch.shell.close());
        return match r {
            Ok(s) => Ok(CliOutput { outputs: s.outputs, times: s.times, timed_out: s.timed_out, log, note: None, via: "ssh".into() }),
            Err(CliError::Auth) => Err("Anmeldung abgelehnt".into()),
            Err(CliError::Other(e)) => Err(e),
        };
    }
    let st: Vec<crate::overview::remote::CliStep> = steps.iter().map(|s| crate::overview::remote::CliStep { command: s.command.clone(), prompt: s.prompt.clone(), answer: s.answer.clone() }).collect();
    let r = open.rt.block_on(crate::overview::remote::cli_session_steps_with(&open.conn, &st, limit, &style_of(o)))?;
    Ok(CliOutput { timed_out: r.outputs.len() < steps.len(), outputs: r.outputs, log: r.raw, note: None, via: "ssh".into(), times: Vec::new() })
}

/// Switch-Befehlszeile: SSH, bei abgelehntem Schlüsseltausch mit älteren Verfahren, bei abgelehnter Verbindung
/// Telnet (abschaltbar). Gemeinsam für die Abfragen der Erweiterungen und das Inventar.
fn switch_session(spec: &JobSpec, known: &KnownHosts, steps: &[DialogStep], o: &CliOptions, limit: Duration) -> Result<CliOutput, String> {
    let ip: std::net::Ipv4Addr = spec.host.trim().parse().map_err(|_| format!("{}: keine IPv4-Adresse", spec.host))?;
    let cred = Cred { name: "", payload: spec.credentials.clone() };
    let st = cli_steps(steps);
    let mut log = String::new();
    let mut via = "ssh";
    if o.telnet_only {
        let user = cred.payload.username.clone();
        let pass = String::from_utf8_lossy(&cred.payload.password.0).into_owned();
        let r = match Telnet::connect(std::net::IpAddr::V4(ip), 23, Duration::from_secs(5)) {
            Ok(mut t) => crate::cli::run_steps_logged(&mut t, Some((&user, &pass)), &st, limit, &mut log),
            Err(e) => Err(CliError::Other(e)),
        };
        return match r {
            Ok(s) => Ok(CliOutput { outputs: s.outputs, times: s.times, timed_out: s.timed_out, log, note: None, via: "telnet".into() }),
            Err(CliError::Auth) => Err(mit_protokoll("Anmeldung abgelehnt", &log)),
            Err(CliError::Other(e)) => Err(if log.is_empty() { e } else { mit_protokoll(&e, &log) }),
        };
    }
    let mut r = ssh_try_steps(ip, &cred, spec.legacy, known, &st, limit, &mut log);
    let msg = |r: &Result<_, CliError>| match r {
        Err(CliError::Other(e)) => e.to_lowercase(),
        _ => String::new(),
    };
    let m = msg(&r);
    let kex_failed = m.contains("key exchange") || m.contains("kex") || m.contains("no common");
    // Ältere Verfahren nur, wenn die Einstellungen sie zulassen (Cipher-Suites).
    if o.legacy_retry && !spec.legacy && kex_failed && rj_ssh::client::legacy_allowed() > 0 {
        if o.marks {
            log.push_str("\n----- erneut mit älteren SSH-Verfahren -----\n");
        }
        r = ssh_try_steps(ip, &cred, true, known, &st, limit, &mut log);
    }
    // Scheitert der Schlüsselaustausch weiter (bzw. ohne Rückfall), den Weg zur Einstellung nennen.
    if rj_ssh::client::legacy_allowed() < 2 {
        let m = msg(&r);
        if m.contains("key exchange") || m.contains("kex") || m.contains("no common") {
            if let Err(CliError::Other(e)) = &mut r {
                e.push_str(&format!(" – {}", rj_ssh::client::LEGACY_HINT));
            }
        }
    }
    let m = msg(&r);
    if o.telnet && telnet_statt_ssh(&m) {
        if o.marks {
            log.push_str("\n----- Telnet -----\n");
        }
        let user = cred.payload.username.clone();
        let pass = String::from_utf8_lossy(&cred.payload.password.0).into_owned();
        via = "telnet";
        r = match Telnet::connect(std::net::IpAddr::V4(ip), 23, Duration::from_secs(5)) {
            Ok(mut t) => crate::cli::run_steps_logged(&mut t, Some((&user, &pass)), &st, limit, &mut log),
            Err(e) => Err(CliError::Other(e)),
        };
    }
    match r {
        Ok(s) => Ok(CliOutput { outputs: s.outputs, times: s.times, timed_out: s.timed_out, log, note: None, via: via.into() }),
        Err(CliError::Auth) => Err(mit_protokoll("Anmeldung abgelehnt", &log)),
        Err(CliError::Other(e)) => Err(if log.is_empty() { e } else { mit_protokoll(&e, &log) }),
    }
}

/// Fehlermeldung mit dem, was das Gerät bis dahin geantwortet hat. Fehlertexte landen in Ansichten, Berichten und
/// Protokollen; deshalb schon hier ohne Zugangsdaten.
fn mit_protokoll(e: &str, log: &str) -> String {
    format!("{e}\n{}", crate::redact::mask_output(log))
}

/// Darf nach diesem SSH-Fehler (in Kleinbuchstaben) Telnet versucht werden? Nur, wenn keine Verbindung zustande kam. Nach
/// einem abgelehnten Host-Schlüssel nie: Das Kennwort ginge im Klartext an dieses Gerät.
fn telnet_statt_ssh(m: &str) -> bool {
    !m.contains("host-schlüssel") && (m.contains("refused") || m.contains("verbind") || m.contains("connect"))
}

/// Einfache Shell mit Eingabeaufforderung (Controller, AP): Verbindung öffnen, Schritte, trennen.
fn shell_session(spec: &JobSpec, known: KnownHosts, steps: &[DialogStep], o: &CliOptions, limit: Duration) -> Result<CliOutput, String> {
    let (rt, conn, note, _, _) = crate::overview::remote::ssh_open(spec, spec.port, known)?;
    let st: Vec<crate::overview::remote::CliStep> = steps.iter().map(|s| crate::overview::remote::CliStep { command: s.command.clone(), prompt: s.prompt.clone(), answer: s.answer.clone() }).collect();
    let r = rt.block_on(crate::overview::remote::cli_session_steps_with(&conn, &st, limit, &style_of(o)));
    rt.block_on(conn.disconnect());
    let r = r?;
    Ok(CliOutput { timed_out: r.outputs.len() < steps.len(), outputs: r.outputs, log: r.raw, note, via: "ssh".into(), times: Vec::new() })
}

/// Behandlung von Eingabeaufforderung und Zeilenende laut Optionen.
fn style_of(o: &CliOptions) -> crate::overview::remote::ShellStyle {
    crate::overview::remote::ShellStyle { prompt_gt: o.prompt_gt, newline_cr: o.newline_cr, rows: o.rows, pager: o.pager.clone(), prompt_dollar: o.prompt_dollar, set_prompt: o.set_prompt }
}

/// SNMP-Werte als JSON-Objekt (OID → Zahl, Text oder `null`).
fn snmp_json(values: Vec<(String, rj_snmp::Val)>) -> Value {
    let mut out = serde_json::Map::new();
    for (oid, v) in values {
        let j = match v {
            rj_snmp::Val::Int(i) => json!(i),
            rj_snmp::Val::Counter32(c) | rj_snmp::Val::Gauge(c) | rj_snmp::Val::Ticks(c) => json!(c),
            rj_snmp::Val::Counter64(c) => json!(c),
            rj_snmp::Val::Text(t) | rj_snmp::Val::Oid(t) => json!(t),
            rj_snmp::Val::Missing => Value::Null,
        };
        out.insert(oid, j);
    }
    Value::Object(out)
}

/// FTP/FTPS mit den Zugangsdaten eines Scheins. Unbekanntes oder geändertes Zertifikat: Fehler mit
/// `{"certificate":{"host","fingerprint","old"}}` wie bei HTTPS, annehmbar über `https_accept_certificate`.
fn ftp_op(spec: &JobSpec, trust: &rj_core::trust::TrustStore, scheme: rj_files::Scheme, op: &str, path: &str, depth: u32, remote: &str, local: &std::path::Path) -> Result<Value, String> {
    let key = format!("{}:{}", spec.host, spec.port);
    let accepted = trust.certificate(rj_core::TrustKind::Https, &spec.host, spec.port);
    let password = String::from_utf8_lossy(&spec.credentials.password.0).into_owned();
    let acc = rj_files::Account { scheme, host: &spec.host, port: spec.port, user: &spec.credentials.username, password: &password, accepted: accepted.clone(), accept_once: crate::keyerrors::accept(), timeout: Duration::from_secs(30) };
    let r = match op {
        "list" => rj_files::list(&acc, path, depth).and_then(|l| serde_json::to_value(l).map_err(|e| rj_files::FilesError::Protocol(e.to_string()))),
        "get" => rj_files::get(&acc, remote, local).map(|n| json!({ "bytes": n })),
        "put" => rj_files::put(&acc, local, remote).map(|n| json!({ "bytes": n })),
        "mkdir" => rj_files::mkdir(&acc, path).map(|()| json!({ "ok": true })),
        _ => return Err(format!("Unbekannte Dateioperation „{op}“")),
    };
    r.map_err(|e| match e {
        rj_files::FilesError::Certificate { fingerprint } => {
            crate::https_ticket::note_seen(&key, &fingerprint);
            json!({ "certificate": { "host": key, "fingerprint": fingerprint, "old": accepted } }).to_string()
        }
        e => e.to_string(),
    })
}

/// Dialogschritte für die Switch-Befehlszeile ([`crate::cli::Step`]): Hauptrückfrage und weitere Rückfragen; eine
/// Antwort aus einem Ticket (`secret_ticket`) ist geheim.
fn cli_steps(steps: &[DialogStep]) -> Vec<crate::cli::Step> {
    steps
        .iter()
        .map(|s| {
            let mut answers = Vec::new();
            if let (Some(p), Some(a)) = (&s.prompt, &s.answer) {
                answers.push(crate::cli::StepAnswer { prompt: p.clone(), answer: a.clone(), secret: s.secret_ticket.is_some(), only_if: None });
            }
            // Bedingte Antworten zuerst: Eine allgemeinere Rückfrage darf ihnen nicht zuvorkommen.
            answers.extend(s.checked.iter().map(|c| crate::cli::StepAnswer { prompt: c.prompt.clone(), answer: c.answer.clone(), secret: false, only_if: Some((c.expected.clone(), c.otherwise.clone())) }));
            answers.extend(s.answers.iter().map(|(p, a)| crate::cli::StepAnswer { prompt: p.clone(), answer: a.clone(), secret: false, only_if: None }));
            crate::cli::Step { command: s.command.clone(), answers }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fehlertext_ohne_zugangsdaten() {
        let t = mit_protokoll("Verbindung getrennt", "host-1# show running-config\nserver 192.0.2.5 key \"GEHEIM01\"\ncommunity GEHEIM02 ro\nhost-1#");
        assert!(t.starts_with("Verbindung getrennt\nhost-1# show running-config") && !t.contains("GEHEIM"), "{t}");
    }

    #[test]
    fn nach_geaendertem_hostschluessel_kein_telnet() {
        assert!(telnet_statt_ssh("verbindung zu 192.0.2.5:22 fehlgeschlagen: connection refused"));
        let q = rj_ssh::known_hosts::HostKeyQuestion { host: "192.0.2.5".into(), port: 22, algorithm: "ssh-rsa".into(), fingerprint: "SHA256:x".into(), status: rj_ssh::known_hosts::HostKeyStatus::Unknown, key: String::new() };
        let text = crate::hostkeys::fehlertext(&q).to_lowercase();
        assert!(!telnet_statt_ssh(&text) && !telnet_statt_ssh(&format!("{text} verbinden")));
    }
}

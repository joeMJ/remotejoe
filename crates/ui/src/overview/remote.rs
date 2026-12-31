//! Inventar mit Anmeldung: Linux über SSH, Windows über PowerShell (WinRM bzw. SSH).
//! Zugangsdaten kommen aus der KDBX (`JobSpec`); unbekannte Host-Schlüssel werden abgelehnt.

use std::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};

/// Beim Sperren auch eine laufende Netzwerkoperation abbrechen. Die Future
/// bleibt zwischen den Abfragen dieselbe und wird bei Abbruch verworfen.
pub(crate) async fn until_lock<T>(stop: &AtomicBool, work: impl std::future::Future<Output = T>) -> Result<T, String> {
    let mut work = std::pin::pin!(work);
    while !stop.load(Ordering::Acquire) && !crate::cli::abgebrochen() {
        if let Ok(value) = tokio::time::timeout(Duration::from_millis(100), &mut work).await {
            return Ok(value);
        }
    }
    Err("Vorgang abgebrochen".into())
}

use rj_core::{PsrpTransport, Secret};
use rj_ssh::client::{Auth, ShellEvent, SshConnection, SshParams};
use rj_ssh::known_hosts::KnownHosts;

use super::inventory::format_bytes;
use crate::cli_service::JobSpec;

/// Zugang der Erweiterungen aus Aufgaben-Fäden (nebenläufiger Host und Dienst für Tickets).
#[derive(Clone)]
pub struct PluginCtx {
    stop: std::sync::Arc<AtomicBool>,
    pub shared: std::sync::Arc<dyn rj_plugin_api::HostShared>,
    pub cli: std::sync::Arc<crate::cli_service::CliService>,
}

impl PluginCtx {
    pub fn of(app: &crate::app::App) -> Self {
        PluginCtx { stop: app.inventory_stop.clone(), shared: rj_plugin_api::Host::shared(app), cli: app.cli.clone() }
    }
}

/// Gefundene Werte: (Feld, Wert).
pub type Found = Vec<(&'static str, String)>;

/// Ein Befehl für `sh`, Abschnitte mit Markierungen; ohne root lauffähig.
const LINUX_SCRIPT: &str = "sh -c 'echo @@name; hostname; echo @@os; (. /etc/os-release && echo \"$PRETTY_NAME\") 2>/dev/null || uname -sr; \
echo @@osver; cat /etc/debian_version /etc/alpine-release 2>/dev/null; \
echo @@cpu; nproc 2>/dev/null || getconf _NPROCESSORS_ONLN; echo @@mem; grep -m1 MemTotal /proc/meminfo; \
echo @@uptime; cat /proc/uptime 2>/dev/null; \
echo @@ip; ip -o -4 addr show scope global 2>/dev/null; echo @@link; ip -o link 2>/dev/null; echo @@end'";

fn sections(out: &str) -> std::collections::HashMap<String, Vec<String>> {
    let mut m = std::collections::HashMap::new();
    let mut cur: Option<String> = None;
    for l in out.lines() {
        let l = l.trim_end_matches('\r');
        if let Some(k) = l.strip_prefix("@@") {
            cur = Some(k.trim().to_string());
            continue;
        }
        if let Some(k) = &cur {
            if !l.trim().is_empty() {
                m.entry(k.clone()).or_insert_with(Vec::new).push(l.trim().to_string());
            }
        }
    }
    m
}

/// Auswertung der Linux-Ausgabe. `ip`: Adresse, unter der das Ziel erreicht wurde (wählt Schnittstelle und MAC).
/// Genaue Version in die Systemzeile: `PRETTY_NAME` nennt bei Debian nur die Hauptversion („Debian GNU/Linux 13
/// (trixie)“), bei Alpine Haupt- und Nebenversion („Alpine Linux v3.16“); `/etc/debian_version` bzw.
/// `/etc/alpine-release` haben die volle („13.1“, „3.16.9“). Nur ersetzt, wenn die volle Version die kurze fortsetzt
/// (Ubuntu hat in `/etc/debian_version` etwa „trixie/sid“).
fn precise_os(os: &str, full: Option<&str>) -> String {
    let Some(full) = full.map(str::trim).filter(|v| v.contains('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.')) else {
        return os.to_string();
    };
    if !(os.starts_with("Debian") || os.starts_with("Alpine")) {
        return os.to_string();
    }
    let words: Vec<String> = os
        .split(' ')
        .map(|w| {
            let (prefix, num) = w.strip_prefix('v').map_or(("", w), |n| ("v", n));
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '.') && full.starts_with(&format!("{num}.")) {
                format!("{prefix}{full}")
            } else {
                w.to_string()
            }
        })
        .collect();
    words.join(" ")
}

/// Laufzeit kurz: Tage nur ab einem Tag, Stunden ab einer Stunde („2 T 0 Std 5 Min“, „3 Std 56 Min“, „4 Min“).
fn uptime_text(secs: u64) -> String {
    let (days, hours, mins) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if days > 0 {
        format!("{days} T {hours} Std {mins} Min")
    } else if hours > 0 {
        format!("{hours} Std {mins} Min")
    } else {
        format!("{mins} Min")
    }
}

pub fn parse_linux(out: &str, ip: Option<&str>) -> Option<Found> {
    let s = sections(out);
    if !s.contains_key("end") && !out.contains("@@end") {
        return None;
    }
    let first = |k: &str| s.get(k).and_then(|v| v.first()).cloned();
    let mut f: Found = Vec::new();
    if let Some(n) = first("name") {
        f.push(("name", n));
    }
    if let Some(o) = first("os") {
        f.push(("system", precise_os(&o, first("osver").as_deref())));
    }
    if let Some(c) = first("cpu").filter(|c| c.parse::<u32>().is_ok()) {
        f.push(("vcpu", c));
    }
    // „/proc/uptime“: Sekunden seit dem Start („123456.78 …“) → „1 T 10 Std 17 Min“.
    if let Some(secs) = first("uptime").and_then(|u| u.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())) {
        f.push(("uptime", uptime_text(secs as u64)));
    }
    if let Some(kb) = first("mem").and_then(|m| m.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok())) {
        f.push(("memory", format_bytes(kb * 1024)));
    }
    // „2: eth0    inet 192.0.2.5/24 brd …“
    let addrs: Vec<(String, String)> = s
        .get("ip")
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let i = c.iter().position(|w| *w == "inet")?;
            Some((c.get(1)?.trim_end_matches(':').to_string(), c.get(i + 1)?.split('/').next()?.to_string()))
        })
        .collect();
    // „2: eth0: <…> … link/ether aa:bb:… brd …“
    let macs: Vec<(String, String)> = s
        .get("link")
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let i = c.iter().position(|w| *w == "link/ether")?;
            Some((c.get(1)?.trim_end_matches(':').split('@').next()?.to_string(), c.get(i + 1)?.to_ascii_lowercase()))
        })
        .collect();
    let chosen = ip.and_then(|ip| addrs.iter().find(|(_, a)| a == ip)).or(addrs.first());
    if let Some((dev, a)) = chosen {
        f.push(("ip", a.clone()));
        if let Some((_, m)) = macs.iter().find(|(d, _)| d == dev) {
            f.push(("mac", m.clone()));
        }
    } else if let Some((_, m)) = macs.first() {
        f.push(("mac", m.clone()));
    }
    Some(f)
}

/// Auswertung der JSON-Zeile des Windows-Skripts (Felder nach Schlüsseln).
pub fn parse_windows(line: &str, ip: Option<&str>) -> Option<Found> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    let list = |k: &str| -> Vec<String> {
        match v.get(k) {
            Some(serde_json::Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            Some(serde_json::Value::String(x)) => vec![x.clone()],
            _ => Vec::new(),
        }
    };
    let mut f: Found = Vec::new();
    if let Some(n) = s("name") {
        f.push(("name", n));
    }
    if let Some(o) = s("os") {
        f.push(("system", o));
    }
    if let Some(c) = v.get("vcpu").and_then(|x| x.as_u64()).filter(|c| *c > 0) {
        f.push(("vcpu", c.to_string()));
    }
    if let Some(m) = v.get("mem_bytes").and_then(|x| x.as_u64()).filter(|m| *m > 0) {
        f.push(("memory", format_bytes(m)));
    }
    let ips = list("ips");
    let v4: Vec<&String> = ips.iter().filter(|a| a.parse::<std::net::Ipv4Addr>().is_ok()).collect();
    if let Some(a) = ip.and_then(|ip| ips.iter().find(|a| *a == ip)).or(v4.first().copied()).or(ips.first()) {
        f.push(("ip", a.clone()));
    }
    let macs = list("macs");
    if macs.len() == 1 {
        f.push(("mac", macs[0].clone()));
    }
    (!f.is_empty()).then_some(f)
}

fn ssh_params(spec: &JobSpec, port: u16) -> SshParams {
    let pw = Secret::from_bytes(spec.credentials.password.0.clone());
    let mut auth = Vec::new();
    if let Some(k) = &spec.credentials.private_key {
        auth.push(Auth::Key { pem: Secret::from_bytes(k.0.clone()), passphrase: None });
    }
    auth.push(Auth::Password(pw.clone()));
    auth.push(Auth::KeyboardInteractive(pw));
    SshParams { host: spec.host.clone(), port, user: spec.credentials.username.clone(), auth, connect_timeout: Duration::from_secs(10), keepalive: Duration::from_secs(30), legacy: spec.legacy }
}

/// Inventarskript der Windows-Ziele als Befehl für OpenSSH unter Windows (Standard-Shell cmd oder PowerShell).
fn windows_command() -> String {
    format!("powershell -NoProfile -NonInteractive -EncodedCommand {}", rj_psrp::encoded(rj_psrp::inventory::windows_inventory_script()))
}

/// SSH mit den Zugangsdaten aus der KDBX: Linux-Befehl und Windows-PowerShell (über OpenSSH), Reihenfolge nach
/// `prefer_windows`; liefert beides nichts, `show version` in einer Shell.
pub fn ssh_inventory(spec: &JobSpec, port: u16, ip: Option<&str>, known: KnownHosts, prefer_windows: bool, px: &PluginCtx) -> Result<(Found, &'static str, Option<String>), String> {
    let (rt, conn, note, params, ask) = ssh_open_until(spec, port, known.clone(), &px.stop)?;
    ssh_inventory_on(spec, port, rt, conn, note, params, ask, known, ip, prefer_windows, px)
}

pub(crate) type AskSender = tokio::sync::mpsc::UnboundedSender<(rj_ssh::known_hosts::HostKeyQuestion, tokio::sync::oneshot::Sender<rj_ssh::client::HostKeyAnswer>)>;

// Hintergrundaufträge dürfen keinen neuen Schlüssel dauerhaft eintragen.
// Die Übernahme erfolgt separat über die bestätigte Karte in hostkeys::uebernehmen.
fn background_key_answer(question: &rj_ssh::known_hosts::HostKeyQuestion, once: Option<&str>, allow_errors: bool) -> rj_ssh::client::HostKeyAnswer {
    use rj_ssh::client::HostKeyAnswer;
    if once == Some(question.fingerprint.as_str()) {
        return HostKeyAnswer::AcceptOnce;
    }
    if allow_errors {
        let changed = matches!(question.status, rj_ssh::known_hosts::HostKeyStatus::Changed { .. });
        crate::keyerrors::warn(crate::keyerrors::text("hostkey", &question.host, question.port, &question.algorithm, &question.fingerprint, changed));
        return HostKeyAnswer::AcceptOnce;
    }
    HostKeyAnswer::Reject
}

/// SSH für Inventar, CLI und SFTP. Unbekannte und geänderte Schlüssel lösen dieselbe Rückfrage aus.
#[allow(clippy::type_complexity)]
pub fn ssh_open(spec: &JobSpec, port: u16, known: KnownHosts) -> Result<(tokio::runtime::Runtime, SshConnection, Option<String>, rj_ssh::client::SshParams, AskSender), String> {
    ssh_open_until(spec, port, known, &AtomicBool::new(false))
}

#[allow(clippy::type_complexity)]
pub(crate) fn ssh_open_until(spec: &JobSpec, port: u16, known: KnownHosts, stop: &AtomicBool) -> Result<(tokio::runtime::Runtime, SshConnection, Option<String>, rj_ssh::client::SshParams, AskSender), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let (ask, mut q) = tokio::sync::mpsc::unbounded_channel::<(rj_ssh::known_hosts::HostKeyQuestion, tokio::sync::oneshot::Sender<rj_ssh::client::HostKeyAnswer>)>();
    let seen: std::sync::Arc<std::sync::Mutex<Option<rj_ssh::known_hosts::HostKeyQuestion>>> = Default::default();
    let seen2 = seen.clone();
    crate::hostkeys::vergessen(&spec.host, port);
    // Zustimmung „nur dieses Mal“: gilt für diesen Vorgang und genau diesen Fingerabdruck.
    let einmal = crate::hostkeys::zugestimmt();
    rt.spawn(async move {
        while let Some((question, r)) = q.recv().await {
            let answer = background_key_answer(&question, einmal.as_deref(), crate::keyerrors::accept());
            *seen2.lock().unwrap_or_else(|e| e.into_inner()) = Some(question);
            let _ = r.send(answer);
        }
    });
    let mut params = ssh_params(spec, port);
    let mut connected = rt.block_on(until_lock(stop, SshConnection::connect(&params, known.clone(), ask.clone())))?;
    // Ältere Geräte (z. B. KVM-Konsolen) bieten nur alte Verfahren an: für diese lesende Abfrage einmal mit ihnen versuchen.
    let mut legacy_used = false;
    // Manche Switches melden statt „No common …“ oft nur „Key exchange init failed“.
    if !params.legacy && connected.as_ref().err().is_some_and(|e| {
        let e = e.to_string().to_lowercase();
        e.contains("no common") || e.contains("key exchange") || e.contains("kex")
    }) {
        params.legacy = true;
        legacy_used = true;
        connected = rt.block_on(until_lock(stop, SshConnection::connect(&params, known.clone(), ask.clone())))?;
    }
    let question = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let notes: Vec<String> = [
        question.as_ref().filter(|_| connected.is_ok()).map(|q| {
            let kind = if q.status == rj_ssh::known_hosts::HostKeyStatus::Unknown { "Unbekannter" } else { "Geänderter" };
            format!("{kind} SSH-Host-Schlüssel von {}:{} nur für diese Verbindung angenommen: {} {}", q.host, q.port, q.algorithm, q.fingerprint)
        }),
        legacy_used.then(|| "Ältere SSH-Verfahren verwendet – das Gerät bietet nur diese an".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let note = (!notes.is_empty()).then(|| notes.join(". "));
    let conn = connected.map_err(|e| {
        let msg = match (e, question.as_ref()) {
            (rj_ssh::client::SshError::HostKeyRejected, Some(q)) => {
                crate::hostkeys::abgelehnt(q);
                crate::hostkeys::fehlertext(q)
            }
            (rj_ssh::client::SshError::HostKeyRejected, None) => "Host-Schlüssel abgelehnt".to_string(),
            (e, _) => e.to_string(),
        };
        match &note {
            Some(n) => format!("{msg}. {n}"),
            None => msg,
        }
    })?;
    Ok((rt, conn, note, params, ask))
}

#[allow(clippy::too_many_arguments)]
fn ssh_inventory_on(
    spec: &JobSpec,
    port: u16,
    rt: tokio::runtime::Runtime,
    conn: SshConnection,
    note: Option<String>,
    params: rj_ssh::client::SshParams,
    ask: AskSender,
    known: KnownHosts,
    ip: Option<&str>,
    prefer_windows: bool,
    px: &PluginCtx,
) -> Result<(Found, &'static str, Option<String>), String> {
    let _ = (spec, port);
    // Windows mit OpenSSH zuerst, wenn es danach aussieht; sonst Linux zuerst.
    let order: [bool; 2] = if prefer_windows { [true, false] } else { [false, true] };
    for windows in order {
        let cmd = if windows { windows_command() } else { LINUX_SCRIPT.to_string() };
        let r = rt.block_on(until_lock(&px.stop, async { tokio::time::timeout(Duration::from_secs(20), conn.exec(&cmd)).await }))?;
        if let Ok(Ok((out, _, _))) = &r {
            let text = String::from_utf8_lossy(out);
            let f = if windows { text.lines().find_map(|l| parse_windows(l, ip)) } else { parse_linux(&text, ip) };
            if let Some(f) = f {
                rt.block_on(conn.disconnect());
                return Ok((f, if windows { "SSH (PowerShell)" } else { "SSH" }, note));
            }
        }
    }
    // Erweiterungen (z. B. Netzgeräte mit eigener Befehlszeile): die offene Verbindung als Ticket. Manche Geräte
    // lehnen einzelne Befehle über SSH ab und trennen dann die Verbindung: in dem Fall einmal neu verbinden, sonst
    // bekäme die Erweiterung eine geschlossene Verbindung („Disconnected“).
    if crate::plugins::any_active() {
        let conn = if conn.is_closed() {
            rt.block_on(until_lock(&px.stop, SshConnection::connect(&params, known.clone(), ask.clone())))?.map_err(|e| match &note {
                Some(n) => format!("{e}. {n}"),
                None => e.to_string(),
            })?
        } else {
            conn
        };
        let open = crate::cli_service::OpenSsh { rt, conn, params, known, ask };
        return match crate::plugins::ssh_inventory(&px.shared, &px.cli, open, ip) {
            Ok((f, src, n)) => Ok((f, src, n.or(note))),
            Err(e) => Err(match &note {
                Some(n) if !e.contains(n.as_str()) => format!("{e}. {n}"),
                _ => e,
            }),
        };
    }
    rt.block_on(conn.disconnect());
    Err(format!("Keine verwertbare Antwort über SSH (weder Linux noch Windows-PowerShell){}", note.map(|n| format!(". {n}")).unwrap_or_default()))
}

/// Windows über PowerShell-Remoting mit dem Transport des Ziels.
pub fn ps_inventory(spec: &JobSpec, ip: Option<&str>) -> Result<(Found, &'static str, Option<String>), String> {
    let transport = PsrpTransport::effective(spec.transport.clone(), None);
    let t = rj_psrp::PsTarget { host: spec.host.clone(), username: spec.credentials.username.clone(), domain: spec.credentials.domain.clone(), transport };
    let mut s = rj_psrp::PsSession::start(&t, &Secret::from_bytes(spec.credentials.password.0.clone())).map_err(|e| rj_psrp::explain(e.to_string()))?;
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    s.run(rj_psrp::inventory::windows_inventory_script(), |r| {
        if r.stream == "error" {
            errors.push(r.text.clone());
        } else {
            lines.push(r.text.clone());
        }
    })
    .map_err(|e| rj_psrp::explain(e.to_string()))?;
    lines.iter().find_map(|l| parse_windows(l, ip)).map(|f| (f, "PowerShell", None)).ok_or_else(|| errors.first().cloned().unwrap_or_else(|| "Keine Antwort des Inventarskripts".into()))
}

/// Ergebnis einer CLI-Sitzung: Rohtext (mit Eingabeaufforderungen und Echos) und je gesendetem Befehl dessen Ausgabe
/// ohne Echo und Eingabeaufforderung.
pub struct CliResult {
    pub raw: String,
    pub outputs: Vec<String>,
}

/// Wie eine Sitzung Eingabeaufforderung und Zeilenende behandelt (Vorgabe: nur `#`, Zeilenvorschub).
#[derive(Debug, Clone, Default)]
pub struct ShellStyle {
    /// Auch eine Zeile, die auf `>` endet (allein oder `name>`), gilt als Eingabeaufforderung.
    pub prompt_gt: bool,
    /// Befehle mit Wagenrücklauf abschließen.
    pub newline_cr: bool,
    /// Höhe des Terminals in Zeilen (0 = 50).
    pub rows: u32,
    /// Text der Blätter-Rückfrage (leer = aus): mit Leertaste beantworten, Zeile aus der Ausgabe entfernen.
    pub pager: String,
    /// Auch eine Zeile, die auf `$` endet (ohne Leerzeichen, z. B. `nutzer@host:~$`), gilt als Eingabeaufforderung.
    pub prompt_dollar: bool,
    /// Wird nach dem Anmelden keine Eingabeaufforderung erkannt: einmal eine eigene setzen (`PS1`) und mit ihr
    /// weiterarbeiten – für Shells mit Leerzeichen oder Farben in der Eingabeaufforderung oder nur `# `.
    pub set_prompt: bool,
}

/// Eigene Eingabeaufforderung (siehe [`ShellStyle::set_prompt`]); ohne Leerzeichen, endet auf `#`.
pub const OWN_PROMPT: &str = "rjprompt#";

/// Letzte nicht leere Zeile ist eine Eingabeaufforderung wie `name#` (ohne Leerzeichen; „Serial #“ in der Kopfzeile
/// von `show aps` endet ebenfalls auf „#“, enthält aber ein Leerzeichen).
fn is_prompt(line: &str) -> bool {
    let l = line.trim();
    l.ends_with('#') && l.len() > 1 && !l.contains(char::is_whitespace)
}

fn is_prompt_with(line: &str, style: &ShellStyle) -> bool {
    if is_prompt(line) {
        return true;
    }
    let l = line.trim();
    if style.prompt_dollar && l.ends_with('$') && l.len() > 1 && !l.contains(char::is_whitespace) {
        return true;
    }
    // `name>` ohne Leerzeichen, oder eine kurze Zeile, die mit `>` beginnt (z. B. `>` bzw. `>(ro)`).
    style.prompt_gt && ((l.ends_with('>') && !l.starts_with('<') && !l.contains(char::is_whitespace)) || (l.starts_with('>') && l.chars().count() <= 24))
}

/// Terminal-Steuerfolgen entfernen (CSI `ESC [ … Endzeichen`, OSC `ESC ] … BEL` bzw. `ESC \\`, zweistellige wie
/// `ESC =`), nur für die Erkennung von Echo und Eingabeaufforderung: Manche Terminals setzen den Cursor oder den
/// Fenstertitel rund um die Eingabeaufforderung (z. B. eine Pseudokonsole), dann endet die Zeile nicht auf `#`.
fn strip_escapes(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('[') => {
                for d in it.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&d) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(d) = it.next() {
                    if d == '\u{7}' || (d == '\u{1b}' && it.peek() == Some(&'\\')) {
                        if d == '\u{1b}' {
                            it.next();
                        }
                        break;
                    }
                }
            }
            Some('(' | ')') => {
                it.next();
            }
            _ => {}
        }
    }
    out
}

fn seg_lines(seg: &str) -> Vec<&str> {
    seg.split('\n').map(|l| l.trim_end_matches('\r')).collect()
}

/// Ausgabe eines Befehls fertig? Erst das Echo des Befehls, danach eine Eingabeaufforderung als letzte Zeile.
/// Eine Eingabeaufforderung vor dem Echo (z. B. eine verirrte leere Zeile) zählt nicht.
#[cfg(test)]
fn command_done(seg: &str, cmd: &str) -> Option<String> {
    command_done_with(seg, cmd, &ShellStyle::default())
}

/// Cursor-Setzen (`ESC [ z;s H`) als Zeilenumbruch: Eine Pseudokonsole schreibt eine neue Zeile manchmal nur so.
fn cursor_breaks(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    let mut rest = seg;
    while let Some(i) = rest.find("\u{1b}[") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let end = tail.find(|c: char| ('\u{40}'..='\u{7e}').contains(&c));
        match end {
            Some(e) if tail[e..].starts_with('H') && tail[..e].chars().all(|c| c.is_ascii_digit() || c == ';') => {
                out.push('\n');
                rest = &tail[e + 1..];
            }
            Some(e) => {
                out.push_str(&rest[i..i + 2 + e + 1]);
                rest = &tail[e + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Wie [`command_done`], mit eigenem Stil der Befehlszeile.
#[cfg(test)]
fn command_done_with(seg: &str, cmd: &str, style: &ShellStyle) -> Option<String> {
    command_done_learned(seg, cmd, style, None)
}

/// Eingabeaufforderung nach Stil oder zum gelernten Gerätenamen, auch in Untermodi mit Leerzeichen
/// („name (config) # “, siehe [`crate::cli::prompt_with`]).
fn prompt_line(line: &str, style: &ShellStyle, learned: Option<&str>) -> bool {
    is_prompt_with(line, style) || learned.is_some_and(|b| crate::cli::prompt_with(line, Some(b)))
}

/// Ausgabe eines Befehls fertig (siehe [`command_done_lines`])? `learned`: der zu Beginn gelernte Gerätename.
fn command_done_learned(seg: &str, cmd: &str, style: &ShellStyle, learned: Option<&str>) -> Option<String> {
    // Rückfall nur, wenn die Zeilen selbst nichts ergeben: Cursor-Setzen als Zeilenumbruch (Pseudokonsole).
    command_done_lines(seg, cmd, style, learned).or_else(|| if seg.contains("\u{1b}[") { command_done_lines(&cursor_breaks(seg), cmd, style, learned) } else { None })
}

fn command_done_lines(seg: &str, cmd: &str, style: &ShellStyle, learned: Option<&str>) -> Option<String> {
    let cleaned: String;
    let seg = if style.pager.is_empty() {
        seg
    } else {
        cleaned = seg.replace(&format!("{}\r", style.pager), "").replace(style.pager.as_str(), "");
        cleaned.as_str()
    };
    let lines = seg_lines(seg);
    // Erkennung ohne Steuerfolgen (je Zeile, Zeilenzahl bleibt gleich); die Ausgabe bleibt unverändert.
    let plain: Vec<String> = lines.iter().map(|l| strip_escapes(l)).collect();
    let echo = plain.iter().position(|l| l.contains(cmd))?;
    let last = plain.iter().rposition(|l| !l.trim().is_empty())?;
    (last > echo && prompt_line(&plain[last], style, learned)).then(|| lines[echo + 1..last].join("\n"))
}

/// Interaktive Shell: auf die Eingabeaufforderung warten, dann
/// je Befehl senden (nur `\n` – `\r\n` wertet die CLI als zwei Eingaben) und lesen, bis nach seinem Echo die nächste
/// Eingabeaufforderung kommt. Breites Terminal, weil die Tabelle von `show aps` mehrere hundert Zeichen breit ist.
/// Nur lesende Befehle; Gesamtfrist 30 s.
pub async fn cli_session(conn: &SshConnection, cmds: &[&str]) -> Result<CliResult, String> {
    let steps: Vec<CliStep> = cmds.iter().map(|c| CliStep { command: c.to_string(), prompt: None, answer: None }).collect();
    cli_session_steps(conn, &steps, Duration::from_secs(30)).await
}

/// Ein Schritt einer Sitzung: Befehl und, falls das Gerät nachfragt, die erwartete Rückfrage (Teiltext) und die
/// Antwort darauf (z. B. „(y/n)“ → „y“).
#[derive(Debug, Clone)]
pub struct CliStep {
    pub command: String,
    pub prompt: Option<String>,
    pub answer: Option<String>,
}

/// Wie [`cli_session`], aber je Schritt mit möglicher Rückfrage: Erscheint nach dem Befehl der erwartete Teiltext,
/// wird die Antwort gesendet und weiter auf die Eingabeaufforderung gewartet. Gesamtfrist `limit`.
pub async fn cli_session_steps(conn: &SshConnection, steps: &[CliStep], limit: Duration) -> Result<CliResult, String> {
    cli_session_steps_with(conn, steps, limit, &ShellStyle::default()).await
}

/// Wie [`cli_session_steps`], mit eigener Behandlung von Eingabeaufforderung und Zeilenende.
pub async fn cli_session_steps_with(conn: &SshConnection, steps: &[CliStep], limit: Duration, style: &ShellStyle) -> Result<CliResult, String> {
    let nl = if style.newline_cr { "\r" } else { "\n" };
    let cmds: Vec<&str> = steps.iter().map(|s| s.command.as_str()).collect();
    let mut sh = conn.open_shell("vt100", 1000, if style.rows == 0 { 50 } else { style.rows }).await.map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let mut outputs = Vec::new();
    let deadline = tokio::time::Instant::now() + limit;
    let mut answered = false;
    // Ohne erkennbare Eingabeaufforderung nach 3 s trotzdem senden (Gerät ohne Prompt-Zeile).
    let mut waiting = true;
    let mut first_wait = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut prompt_set = false;
    let mut idx = 0;
    let mut mark = 0;
    // Position nach der letzten beantworteten Blätter-Rückfrage.
    let mut pager_mark = 0;
    // Gerätename aus der ersten Eingabeaufforderung („name#“): gilt danach auch in Untermodi mit Leerzeichen.
    let mut learned: Option<String> = None;
    while idx < cmds.len() {
        let now = tokio::time::Instant::now();
        let until = if waiting { first_wait.min(deadline) } else { deadline };
        if now >= deadline {
            break;
        }
        if crate::cli::abgebrochen() {
            // Was das Gerät bis dahin geantwortet hat (z. B. eine offene Rückfrage), ohne Zugangsdaten anhängen.
            let bisher = crate::redact::mask_output(&String::from_utf8_lossy(&buf));
            return Err(if bisher.trim().is_empty() { crate::cli::ABGEBROCHEN.into() } else { format!("{}\n{bisher}", crate::cli::ABGEBROCHEN) });
        }
        // Höchstens 300 ms am Stück warten, damit ein Abbruch schnell ankommt.
        let until = until.min(now + Duration::from_millis(300));
        match tokio::time::timeout(until.saturating_duration_since(now), sh.events.recv()).await {
            Err(_) if tokio::time::Instant::now() < if waiting { first_wait.min(deadline) } else { deadline } => continue,
            Ok(Some(ShellEvent::Data(d))) => {
                buf.extend_from_slice(&d);
                let text = String::from_utf8_lossy(&buf[mark..]).into_owned();
                if waiting {
                    if let Some(l) = seg_lines(&text).iter().map(|l| strip_escapes(l)).rev().find(|l| !l.trim().is_empty()).filter(|l| is_prompt_with(l, style)) {
                        learned = crate::cli::prompt_base(&l);
                        waiting = false;
                        sh.write(format!("{}{nl}", cmds[0]).as_bytes()).await.map_err(|e| e.to_string())?;
                        mark = buf.len();
                    }
                } else if !style.pager.is_empty() && String::from_utf8_lossy(&buf[pager_mark.max(mark)..]).trim_end().ends_with(style.pager.trim_end()) {
                    // Gerät blättert: weiter mit der Leertaste (die Zeile entfällt in der Ausgabe).
                    sh.write(b" ").await.map_err(|e| e.to_string())?;
                    pager_mark = buf.len();
                } else if let Some(out) = command_done_learned(&text, cmds[idx], style, learned.as_deref()) {
                    outputs.push(out);
                    idx += 1;
                    answered = false;
                    if idx < cmds.len() {
                        sh.write(format!("{}{nl}", cmds[idx]).as_bytes()).await.map_err(|e| e.to_string())?;
                    }
                    mark = buf.len();
                } else if !answered {
                    // Rückfrage des Geräts (z. B. „reset the system (y/n)“): mit dem vorgesehenen Text antworten.
                    if let (Some(p), Some(a)) = (&steps[idx].prompt, &steps[idx].answer) {
                        if text.contains(p.as_str()) {
                            answered = true;
                            sh.write(format!("{a}{nl}").as_bytes()).await.map_err(|e| e.to_string())?;
                        }
                    }
                }
            }
            Ok(Some(_)) | Ok(None) => break,
            Err(_) if waiting && style.set_prompt && !prompt_set => {
                // Keine erkennbare Eingabeaufforderung: eigene setzen und erneut warten.
                prompt_set = true;
                sh.write(format!("PS1='{OWN_PROMPT} '; PROMPT_COMMAND=''{nl}").as_bytes()).await.map_err(|e| e.to_string())?;
                first_wait = tokio::time::Instant::now() + Duration::from_secs(5);
                mark = buf.len();
            }
            Err(_) if waiting => {
                waiting = false;
                sh.write(format!("{}{nl}", cmds[0]).as_bytes()).await.map_err(|e| e.to_string())?;
                mark = buf.len();
            }
            Err(_) => break,
        }
    }
    sh.close().await;
    // Unvollständig gelesene Befehle: was da ist, ohne Echo.
    if idx < cmds.len() && !waiting {
        let text = String::from_utf8_lossy(&buf[mark..]).into_owned();
        let lines = seg_lines(&text);
        let start = lines.iter().position(|l| l.contains(cmds[idx])).map_or(0, |i| i + 1);
        outputs.push(lines[start..].join("\n"));
    }
    let raw = String::from_utf8_lossy(&buf).into_owned();
    // Diagnose: Antwort der Sitzung anhängen (nur mit RJ_CLI_DUMP=<Datei>), ohne Geheimnisse.
    if let Some(path) = std::env::var_os("RJ_CLI_DUMP") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "===== {} {} von {} Befehlen fertig, {} Bytes =====\n{}", crate::overview::inventory::now(), outputs.len().min(idx), cmds.len(), buf.len(), crate::redact::mask_output(&raw));
        }
    }
    Ok(CliResult { raw, outputs })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_pending_work_and_prevents_restart() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let stop = AtomicBool::new(false);
        rt.block_on(async {
            let waiting = async {
                stop.store(true, Ordering::Release);
                std::future::pending::<()>().await
            };
            let result = tokio::time::timeout(Duration::from_secs(2), until_lock(&stop, waiting)).await;
            assert!(result.expect("Abbruch muss die laufende Operation beenden").is_err());
            assert!(until_lock(&stop, async { panic!("erneuter Start trotz Sperre") }).await.is_err());
            let next = AtomicBool::new(false);
            assert_eq!(until_lock(&next, async { 7 }).await, Ok(7));
        });
    }

    #[test]
    fn background_host_keys_require_consent() {
        use rj_ssh::client::HostKeyAnswer;
        use rj_ssh::known_hosts::{HostKeyQuestion, HostKeyStatus};
        for status in [HostKeyStatus::Unknown, HostKeyStatus::Changed { previous_fingerprint: "SHA256:alt".into() }] {
            let q = HostKeyQuestion { host: "192.0.2.3".into(), port: 22, algorithm: "ssh-ed25519".into(), fingerprint: "SHA256:neu".into(), status, key: String::new() };
            assert_eq!(background_key_answer(&q, None, false), HostKeyAnswer::Reject);
            assert_eq!(background_key_answer(&q, Some("SHA256:alt"), false), HostKeyAnswer::Reject);
            assert_eq!(background_key_answer(&q, Some("SHA256:neu"), false), HostKeyAnswer::AcceptOnce);
        }
    }

    #[test]
    fn gt_prompt_only_with_option() {
        let gt = ShellStyle { prompt_gt: true, newline_cr: true, rows: 0, pager: String::new(), prompt_dollar: false, set_prompt: false };
        assert!(is_prompt_with(&format!("{OWN_PROMPT} "), &ShellStyle::default()));
        let dollar = ShellStyle { prompt_dollar: true, ..ShellStyle::default() };
        assert!(is_prompt_with("nutzer@host:~$", &dollar));
        assert!(!is_prompt_with("nutzer@host:~$", &ShellStyle::default()));
        assert!(!is_prompt_with("kostet 5 $", &dollar));
        assert!(!is_prompt_with("$", &dollar));
        let gt = &gt;
        let seg = "> show uptime\r\nLaufzeit 3 Tage\r\n\r\nuser@GW:/\r\n> ";
        assert_eq!(command_done(seg, "show uptime"), None, "ohne Option wie bisher");
        assert_eq!(command_done_with(seg, "show uptime", gt).as_deref(), Some("Laufzeit 3 Tage\n\nuser@GW:/"));
        assert!(is_prompt_with("router>", gt) && is_prompt_with(">", gt));
        assert!(is_prompt_with(">(ro) ", gt));
        let ro = "\r\n>(ro) show uptime\r\n\r\nLaufzeit 3 Tage\r\n\r\nuser@GW:/\r\n>(ro) ";
        assert!(command_done_with(ro, "show uptime", gt).is_some());
        assert!(!is_prompt_with("<br>", gt) && !is_prompt_with("a -> b>", gt));
        assert!(!is_prompt_with("> eine lange Zeile, die mit einem Pfeil beginnt", gt));
        assert!(!is_prompt_with("router>", &ShellStyle::default()));
        assert!(is_prompt_with("sw1#", &ShellStyle::default()));
        // Untermodi mit Leerzeichen zum gelernten Namen (Weg der Erweiterungen ohne Switch-Engine).
        let st = ShellStyle::default();
        let seg = "configure terminal\r\nHinweis des Geräts.\r\ngeraet-1 (config) # ";
        assert_eq!(command_done_learned(seg, "configure terminal", &st, None), None, "ohne gelernten Namen nicht erkannt");
        assert_eq!(command_done_learned(seg, "configure terminal", &st, Some("geraet-1")).as_deref(), Some("Hinweis des Geräts."));
        let seg2 = "profil gast\r\ngeraet-1 (Profil \"gast\") # ";
        assert!(command_done_learned(seg2, "profil gast", &st, Some("geraet-1")).is_some());
        assert_eq!(crate::cli::prompt_base("geraet-1# ").as_deref(), Some("geraet-1"));
        // Blätter-Rückfrage wird aus der Ausgabe entfernt.
        let pg = ShellStyle { prompt_gt: true, newline_cr: true, rows: 0, pager: "-- weiter --".into(), prompt_dollar: false, set_prompt: false };
        let paged = ">(ro) show a\r\nZeile 1\r\n-- weiter --\rZeile 2\r\n\r\nuser@GW:/\r\n>(ro) ";
        assert_eq!(command_done_with(paged, "show a", &pg).as_deref(), Some("Zeile 1\nZeile 2\n\nuser@GW:/"));
    }

    #[test]
    fn prompt_behind_terminal_escapes() {
        // Pseudokonsole: Cursor und Sichtbarkeit rund um die Eingabeaufforderung, Fenstertitel davor.
        let seg = "\u{1b}[?25l\u{1b}[6;1Hrjprompt#set S=QUJD\u{1b}[?25h\r\n\r\n\u{1b}[?25l\u{1b}[7;1Hrjprompt#\u{1b}[?25h";
        assert_eq!(command_done(seg, "set S=QUJD").as_deref(), Some(""));
        let titled = "Ausgabe\r\n\u{1b}]0;Administrator: C:\\WINDOWS\\system32\\conhost.exe\u{7}\u{1b}[?25l\u{1b}[9;1Hrjprompt#\u{1b}[?25h";
        assert!(command_done(&format!("echo x\r\n{titled}"), "echo x").is_some());
        // bash mit „bracketed paste“: Ende der Einfügemarke und Eingabeaufforderung in einer Zeile.
        let bp = "S=QUJD\r\n\u{1b}[?2004l\r\u{1b}[?2004hroot@host:~# ";
        assert_eq!(command_done(bp, "S=QUJD").as_deref(), Some(""), "nach dem Filtern steht der Wagenrücklauf vorn");
        // Pseudokonsole ohne Zeilenumbruch: Eingabeaufforderung per Cursor-Sprung direkt hinter dem Echo.
        let jump = "\u{1b}[?25lset S=%S%QUJD\u{1b}[13;1Hrjprompt#\u{1b}[?25h";
        assert_eq!(command_done(jump, "set S=%S%QUJD").as_deref(), Some(""));
        assert_eq!(cursor_breaks("a\u{1b}[13;1Hb\u{1b}[?25hc\u{1b}[Hd"), "a\nb\u{1b}[?25hc\nd");
        assert_eq!(strip_escapes("\u{1b}[1;32mgrün\u{1b}[0m \u{1b}(Bx\u{1b}=y"), "grün xy");
        // Ausgabe bleibt unverändert (mit Steuerfolgen).
        let colored = "ls\r\n\u{1b}[34mordner\u{1b}[0m\r\nsw1#";
        assert_eq!(command_done(colored, "ls").as_deref(), Some("\u{1b}[34mordner\u{1b}[0m"));
    }

    #[test]
    fn linux_uptime_from_proc() {
        assert_eq!(uptime_text(240), "4 Min");
        assert_eq!(uptime_text(3 * 3600 + 56 * 60 + 26), "3 Std 56 Min");
        assert_eq!(uptime_text(2 * 86_400 + 5 * 60), "2 T 0 Std 5 Min");
        let out = "@@name\nct\n@@os\nAlpine Linux v3.16\n@@uptime\n123456.78 98765.43\n@@end\n";
        let f = parse_linux(out, None).unwrap();
        assert!(f.contains(&("uptime", "1 T 10 Std 17 Min".to_string())), "{f:?}");
        // Ohne /proc/uptime (leerer Abschnitt): keine Laufzeit.
        let f = parse_linux("@@name\nct\n@@uptime\n@@end\n", None).unwrap();
        assert!(!f.iter().any(|(k, _)| *k == "uptime"));
    }

    #[test]
    fn precise_version_for_debian_and_alpine() {
        assert_eq!(precise_os("Debian GNU/Linux 13 (trixie)", Some("13.1")), "Debian GNU/Linux 13.1 (trixie)");
        assert_eq!(precise_os("Alpine Linux v3.16", Some("3.16.9")), "Alpine Linux v3.16.9");
        assert_eq!(precise_os("Ubuntu 24.04.4 LTS", Some("trixie/sid")), "Ubuntu 24.04.4 LTS");
        assert_eq!(precise_os("Debian GNU/Linux 13 (trixie)", Some("12.9")), "Debian GNU/Linux 13 (trixie)");
        assert_eq!(precise_os("Debian GNU/Linux 13 (trixie)", None), "Debian GNU/Linux 13 (trixie)");
        let out = "@@name\nct\n@@os\nDebian GNU/Linux 13 (trixie)\n@@osver\n13.1\n@@cpu\n2\n@@end\n";
        let f = parse_linux(out, None).unwrap();
        assert!(f.contains(&("system", "Debian GNU/Linux 13.1 (trixie)".to_string())), "{f:?}");
    }

    #[test]
    fn linux_output_is_read_and_the_reached_interface_wins() {
        let out = "@@name\nweb01\n@@os\nUbuntu 24.04.1 LTS\n@@cpu\n4\n@@mem\nMemTotal:        8130000 kB\n@@ip\n\
                   2: eth0    inet 192.0.2.5/24 brd 192.0.2.255 scope global eth0\\       valid_lft forever\n\
                   3: eth1    inet 198.51.100.7/24 brd 198.51.100.255 scope global eth1\n@@link\n\
                   1: lo: <LOOPBACK,UP> mtu 65536 qdisc noqueue state UNKNOWN mode DEFAULT group default qlen 1000\\    link/loopback 00:00:00:00:00:00 brd 00:00:00:00:00:00\n\
                   2: eth0: <BROADCAST,UP> mtu 1500 qdisc fq state UP mode DEFAULT\\    link/ether 52:54:00:AA:00:01 brd ff:ff:ff:ff:ff:ff\n\
                   3: eth1@if7: <BROADCAST,UP> mtu 1500\\    link/ether 52:54:00:aa:00:02 brd ff:ff:ff:ff:ff:ff\n@@end\n";
        let f = parse_linux(out, Some("198.51.100.7")).unwrap();
        let get = |k| f.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("name"), Some("web01"));
        assert_eq!(get("system"), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(get("vcpu"), Some("4"));
        assert_eq!(get("memory"), Some("7,8 GiB"));
        assert_eq!((get("ip"), get("mac")), (Some("198.51.100.7"), Some("52:54:00:aa:00:02")));
        let f = parse_linux(out, None).unwrap();
        assert_eq!(f.iter().find(|(n, _)| *n == "mac").map(|(_, v)| v.as_str()), Some("52:54:00:aa:00:01"));
        assert!(parse_linux("Invalid command\n", None).is_none(), "keine Linux-Shell");
    }

    #[test]
    fn windows_command_fits_on_a_command_line() {
        let c = windows_command();
        assert!(c.starts_with("powershell -NoProfile -NonInteractive -EncodedCommand ") && c.len() < 8000, "{}", c.len());
    }

    #[test]
    fn cli_command_ends_only_with_prompt_after_its_echo() {
        // Ablauf wie am Test-AP: „no paging“ ist dort ein Parse error; danach kam eine leere Eingabeaufforderung.
        let p = "02:00:5e:00:53:12#";
        let seg = format!("no paging\r\n                       ^\r\n% Parse error\r\n{p} ");
        assert_eq!(command_done(&seg, "no paging").as_deref(), Some("                       ^\n% Parse error"));
        // Verirrte leere Eingabeaufforderung vor dem Echo: noch nicht fertig.
        let early = format!("\r\n{p} ");
        assert!(command_done(&early, "show version").is_none());
        let partial = format!("\r\n{p} show version\r\nBeispiel-OS (MODEL: 515), Version 8.10.0.23 LSR\r\n");
        assert!(command_done(&partial, "show version").is_none(), "Ausgabe noch ohne Eingabeaufforderung");
        let full = format!("{partial}AP uptime is 3 hours 56 minutes 26 seconds\r\n{p}");
        let out = command_done(&full, "show version").unwrap();
        assert!(out.contains("MODEL: 515") && out.contains("uptime") && !out.contains('#'), "{out}");
        // „Serial #“ in der Kopfzeile von show aps ist keine Eingabeaufforderung.
        assert!(command_done("show aps\r\nName  IP Address  Serial #\r\n", "show aps").is_none());
        assert!(!is_prompt("Name  IP Address  Serial #") && is_prompt("ap-flur-1#") && !is_prompt("#"));
    }

    #[test]
    fn windows_json_in_any_key_order() {
        let l = r#"{"macs":["08:00:27:12:34:56"],"name":"PC7","vcpu":12,"mem_bytes":34359267328,"ips":["fe80::1","192.0.2.9"],"os":"Microsoft Windows 10 Pro 10.0.19045"}"#;
        let f = parse_windows(l, None).unwrap();
        let get = |k| f.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!((get("name"), get("vcpu"), get("memory")), (Some("PC7"), Some("12"), Some("32,0 GiB")));
        assert_eq!((get("ip"), get("mac")), (Some("192.0.2.9"), Some("08:00:27:12:34:56")));
        assert_eq!(get("system"), Some("Microsoft Windows 10 Pro 10.0.19045"));
        // Einzelwerte statt Listen (ConvertTo-Json bei einem Element) und mehrere MACs ohne Zuordnung.
        let f = parse_windows(r#"{"name":"X","ips":"192.0.2.3","macs":["a","b"]}"#, None).unwrap();
        assert!(f.contains(&("ip", "192.0.2.3".into())) && !f.iter().any(|(n, _)| *n == "mac"));
        assert!(parse_windows("kein json", None).is_none());
    }
}

//! „Schlüssel und Zertifikate prüfen“: Für viele Ziele den Server-Schlüssel bzw. das Zertifikat
//! abholen, ohne sich anzumelden, und als Liste zeigen (neu, bekannt, geändert, gültig, nicht erreichbar).
//! Nach Bestätigung werden nur die **neuen** als vertrauenswürdig gespeichert; geänderte nie
//! automatisch – die bleiben beim nächsten Verbinden einzeln zu prüfen.
//!
//! Gespeichert wird in der Liste angenommener Host keys und Zertifikate der Schlüsseldatenbank.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rj_core::trust::TrustStore;
use rj_core::{Protocol, TrustEntry, TrustKind};
use rj_ssh::known_hosts::{fingerprint, HostKeyStatus, KnownHosts};
use serde_json::{json, Value};
use sha2::Digest;
use uuid::Uuid;

/// Zeitlimit je Ziel für Verbindungsaufbau und Handshake.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Höchstens so viele Ziele gleichzeitig.
const PARALLEL: usize = 8;

/// Was für ein Ziel geprüft wird.
#[derive(Debug, Clone)]
pub struct ProbeSpec {
    pub target: Uuid,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub legacy: bool,
    /// Optionen wie an den Worker (für Web: Adresse, Profil, Zertifikatsprüfung abgeschaltet).
    pub options_json: String,
    /// Ziel wird nicht geprüft (Grund für die Liste), z. B. Verbindung über einen Tunnel.
    pub skip: Option<String>,
    /// Zusätzliche Prüfung (SSH auf Port 22 bei RDP- und PowerShell-Zielen, für „Inventar abfragen“):
    /// antwortet dort niemand, entfällt die Zeile.
    pub extra: bool,
    /// HTTPS-Zertifikat für die Zugriffe der Erweiterungen (HTTPS-Tickets des Kerns, `https-zertifikate.json`)
    /// statt für das Browserprofil.
    pub ticket: bool,
}

/// Zustand einer Zeile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckState {
    New,
    Known,
    Changed { previous: String },
    /// Öffentlich anerkanntes Zertifikat: Es kommt ohnehin keine Warnung.
    Valid,
    Unreachable(String),
    Skipped(String),
    /// Nach dem Übernehmen.
    Saved,
}

/// Was zum Speichern gebraucht wird.
#[derive(Debug, Clone)]
pub enum SaveData {
    None,
    Entry(Box<TrustEntry>),
}

fn entry(kind: TrustKind, spec: &ProbeSpec, fp: &str) -> SaveData {
    SaveData::Entry(Box::new(TrustEntry::new(kind, &spec.host, spec.port, rj_core::trust::X509, fp)))
}

/// Abgeholtes Zertifikat mit dem angenommenen vergleichen.
fn compare(kind: TrustKind, spec: &ProbeSpec, stores: &TrustStore, fp: String) -> (String, CheckState, SaveData) {
    let state = match stores.certificate(kind, &spec.host, spec.port) {
        Some(o) if o == fp => CheckState::Known,
        Some(o) => CheckState::Changed { previous: o },
        None => CheckState::New,
    };
    let save = entry(kind, spec, &fp);
    (fp, state, save)
}

#[derive(Debug, Clone)]
pub struct CheckRow {
    pub spec: ProbeSpec,
    pub kind: &'static str,
    pub fingerprint: String,
    pub state: CheckState,
    pub save: SaveData,
}

impl CheckRow {
    pub fn json(&self) -> Value {
        let (state, detail) = match &self.state {
            CheckState::New => ("new", String::new()),
            CheckState::Known => ("known", String::new()),
            CheckState::Changed { previous } => ("changed", previous.clone()),
            CheckState::Valid => ("valid", String::new()),
            CheckState::Unreachable(e) => ("unreachable", e.clone()),
            CheckState::Skipped(e) => ("skipped", e.clone()),
            CheckState::Saved => ("saved", String::new()),
        };
        json!({
            "target": self.spec.target,
            "name": self.spec.name,
            "protocol": self.spec.protocol.as_str(),
            "address": self.spec.address(),
            "kind": self.kind,
            "fingerprint": self.fingerprint,
            "state": state,
            "detail": detail,
        })
    }
}

/// Protokolle, die dieser Prüflauf kennt.
pub fn supported(p: Protocol) -> bool {
    matches!(p, Protocol::Ssh | Protocol::Rdp | Protocol::Vnc | Protocol::Web | Protocol::Proxmox)
}

fn kind_of(p: Protocol) -> &'static str {
    match p {
        Protocol::Ssh => "SSH-Host-Schlüssel",
        Protocol::Rdp => "RDP-Zertifikat",
        Protocol::Vnc => "VNC-Zertifikat (VeNCrypt)",
        Protocol::Web => "Web-Zertifikat",
        Protocol::Proxmox => "Proxmox-Zertifikat",
        _ => "Zertifikat",
    }
}

/// Prüft alle Ziele (läuft im Hintergrundfaden, blockiert bis zum Ende oder Abbruch).
pub fn run(rt: &tokio::runtime::Handle, specs: Vec<ProbeSpec>, cancel: Arc<std::sync::atomic::AtomicBool>, stores: TrustStore) -> Vec<CheckRow> {
    run_with_progress(rt, specs, cancel, stores, Arc::new(std::sync::atomic::AtomicUsize::new(0)))
}

/// Wie `run`; `done` zählt die fertig geprüften Ziele (Fortschritt „n von x“).
pub fn run_with_progress(
    rt: &tokio::runtime::Handle,
    specs: Vec<ProbeSpec>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    stores: TrustStore,
    done: Arc<std::sync::atomic::AtomicUsize>,
) -> Vec<CheckRow> {
    // Zertifizierungsstellen des Systems nur laden, wenn ein Web-Ziel dabei ist.
    let roots = specs.iter().any(|s| s.protocol == Protocol::Web && s.skip.is_none()).then(system_roots).flatten();
    rt.block_on(async move {
        let sem = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
        let mut set = tokio::task::JoinSet::new();
        for (i, spec) in specs.into_iter().enumerate() {
            let (sem, cancel, stores, roots) = (sem.clone(), cancel.clone(), stores.clone(), roots.clone());
            set.spawn(async move {
                let _permit = sem.acquire_owned().await;
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    let kind = kind_of(spec.protocol);
                    return (i, row(spec, kind, String::new(), CheckState::Skipped("abgebrochen".into()), SaveData::None));
                }
                let result = if spec.protocol == Protocol::Ssh {
                    match crate::overview::remote::until_lock(&cancel, probe(spec.clone(), stores, roots, cancel.clone())).await {
                        Ok(r) => r,
                        Err(_) => row(spec, kind_of(Protocol::Ssh), String::new(), CheckState::Skipped("abgebrochen".into()), SaveData::None),
                    }
                } else {
                    probe(spec, stores, roots, cancel).await
                };
                (i, result)
            });
        }
        let mut rows: Vec<(usize, CheckRow)> = Vec::new();
        while let Some(r) = set.join_next().await {
            done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Ok(r) = r {
                rows.push(r);
            }
        }
        rows.sort_by_key(|(i, _)| *i);
        rows.into_iter().map(|(_, r)| r).filter(|r| !(r.spec.extra && matches!(r.state, CheckState::Unreachable(_)))).collect()
    })
}

fn row(spec: ProbeSpec, kind: &'static str, fingerprint: String, state: CheckState, save: SaveData) -> CheckRow {
    CheckRow { spec, kind, fingerprint, state, save }
}

async fn probe(spec: ProbeSpec, stores: TrustStore, roots: Option<Arc<rustls::RootCertStore>>, cancel: Arc<std::sync::atomic::AtomicBool>) -> CheckRow {
    let kind = kind_of(spec.protocol);
    if let Some(why) = spec.skip.clone() {
        return row(spec, kind, String::new(), CheckState::Skipped(why), SaveData::None);
    }
    if spec.protocol == Protocol::Ssh {
        return probe_ssh(spec, &KnownHosts::from_store(stores)).await;
    }
    // Die übrigen Prüfungen arbeiten mit blockierenden Sockets.
    let s2 = spec.clone();
    let stop = cancel.clone();
    match tokio::task::spawn_blocking(move || {
        rj_core::check_io::with_sockets(&stop, || probe_blocking(s2, &stores, roots))
    }).await {
        _ if cancel.load(std::sync::atomic::Ordering::Acquire) => row(spec, kind, String::new(), CheckState::Skipped("abgebrochen".into()), SaveData::None),
        Ok(r) => r,
        Err(e) => row(spec, kind, String::new(), CheckState::Unreachable(e.to_string()), SaveData::None),
    }
}

async fn probe_ssh(spec: ProbeSpec, known: &KnownHosts) -> CheckRow {
    let kind = kind_of(spec.protocol);
    let key = match rj_ssh::client::probe_host_key(&spec.host, spec.port, PROBE_TIMEOUT, spec.legacy).await {
        Ok(k) => k,
        Err(e) => return row(spec, kind, String::new(), CheckState::Unreachable(e.to_string()), SaveData::None),
    };
    let fp = fingerprint(&key);
    let state = match known.check(&spec.host, spec.port, &key) {
        HostKeyStatus::Known => CheckState::Known,
        HostKeyStatus::Changed { previous_fingerprint } => CheckState::Changed { previous: previous_fingerprint },
        HostKeyStatus::Unknown => CheckState::New,
    };
    let openssh = key.to_openssh().unwrap_or_default();
    let mut part = openssh.split_whitespace();
    let (alg, data) = (part.next().unwrap_or_default(), part.next().unwrap_or_default());
    let e = TrustEntry { data: data.into(), ..TrustEntry::new(TrustKind::Ssh, &spec.host, spec.port, alg, &fp) };
    row(spec, kind, fp, state, SaveData::Entry(Box::new(e)))
}

fn probe_blocking(spec: ProbeSpec, stores: &TrustStore, roots: Option<Arc<rustls::RootCertStore>>) -> CheckRow {
    let kind = if spec.ticket { "HTTPS-Zertifikat (Erweiterungen)" } else { kind_of(spec.protocol) };
    let r = match spec.protocol {
        _ if spec.ticket => probe_ticket(&spec, stores),
        Protocol::Rdp => probe_rdp(&spec, stores),
        Protocol::Vnc => probe_vnc(&spec, stores),
        Protocol::Web => probe_web(&spec, stores, roots),
        Protocol::Proxmox => probe_proxmox(&spec, stores),
        _ => Err(Outcome::Skip("Protokoll wird nicht geprüft".into())),
    };
    match r {
        Ok((fp, state, save)) => row(spec, kind, fp, state, save),
        Err(Outcome::Skip(why)) => row(spec, kind, String::new(), CheckState::Skipped(why), SaveData::None),
        Err(Outcome::Fail(e)) => row(spec, kind, String::new(), CheckState::Unreachable(e), SaveData::None),
    }
}

/// Kein Ergebnis: nichts zu prüfen (`Skip`) oder Fehler beim Abholen (`Fail`).
enum Outcome {
    Skip(String),
    Fail(String),
}

type Probed = Result<(String, CheckState, SaveData), Outcome>;

fn fail(e: impl std::fmt::Display) -> Outcome {
    Outcome::Fail(e.to_string())
}

fn hex(der: &[u8], upper: bool) -> String {
    sha2::Sha256::digest(der).iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect::<Vec<_>>().join(":")
}

/// Netzwerkfehler auf Deutsch (wie bei SSH), sonst der Text des Systems.
fn io_text(e: std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::TimedOut | K::WouldBlock => "Zeitüberschreitung".into(),
        K::ConnectionRefused => "Verbindung abgelehnt".into(),
        K::HostUnreachable | K::NetworkUnreachable => "nicht erreichbar".into(),
        K::ConnectionReset | K::ConnectionAborted => "Verbindung von der Gegenstelle getrennt".into(),
        _ => e.to_string(),
    }
}

fn connect(host: &str, port: u16) -> Result<TcpStream, Outcome> {
    let addr = (host, port).to_socket_addrs().map_err(|e| fail(io_text(e)))?.next().ok_or_else(|| fail("Adresse nicht auflösbar"))?;
    let s = rj_core::check_io::connect_timeout(&addr, PROBE_TIMEOUT).map_err(|e| fail(io_text(e)))?;
    s.set_read_timeout(Some(PROBE_TIMEOUT)).map_err(fail)?;
    s.set_write_timeout(Some(PROBE_TIMEOUT)).map_err(fail)?;
    Ok(s)
}

// ---------------------------------------------------------------- TLS

/// Prüfer, der nur mitschreibt: das Serverzertifikat und – mit `roots` – ob es öffentlich anerkannt ist.
/// Er lehnt immer ab und beendet so den Handshake, bevor irgendetwas anderes passiert.
struct Capture {
    provider: Arc<rustls::crypto::CryptoProvider>,
    roots: Option<Arc<rustls::client::WebPkiServerVerifier>>,
    seen: Arc<Mutex<Option<(Vec<u8>, bool)>>>,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Capture")
    }
}

impl rustls::client::danger::ServerCertVerifier for Capture {
    fn verify_server_cert(
        &self,
        end: &rustls::pki_types::CertificateDer<'_>,
        inter: &[rustls::pki_types::CertificateDer<'_>],
        name: &rustls::pki_types::ServerName<'_>,
        ocsp: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let trusted = self.roots.as_ref().is_some_and(|v| v.verify_server_cert(end, inter, name, ocsp, now).is_ok());
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some((end.as_ref().to_vec(), trusted));
        Err(rustls::Error::General("nur Zertifikat abgeholt".into()))
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn system_roots() -> Option<Arc<rustls::RootCertStore>> {
    let mut roots = rustls::RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    (!roots.is_empty()).then(|| Arc::new(roots))
}

/// TLS-Handshake auf einer offenen Verbindung bis zum Serverzertifikat. Gibt (DER, öffentlich anerkannt) zurück.
fn tls_certificate(mut sock: TcpStream, host: &str, roots: Option<Arc<rustls::RootCertStore>>) -> Result<(Vec<u8>, bool), Outcome> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = match roots {
        Some(r) => Some(rustls::client::WebPkiServerVerifier::builder_with_provider(r, provider.clone()).build().map_err(fail)?),
        None => None,
    };
    let seen: Arc<Mutex<Option<(Vec<u8>, bool)>>> = Arc::default();
    let capture = Arc::new(Capture { provider: provider.clone(), roots: verifier, seen: seen.clone() });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(fail)?
        .dangerous()
        .with_custom_certificate_verifier(capture)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.trim_start_matches('[').trim_end_matches(']').to_string()).map_err(fail)?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(fail)?;
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut sock) {
            if seen.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                break;
            }
            return Err(fail(format!("TLS: {e}")));
        }
    }
    let got = seen.lock().unwrap_or_else(|e| e.into_inner()).take();
    got.ok_or_else(|| fail("kein Zertifikat erhalten"))
}

// ---------------------------------------------------------------- RDP

/// RDP: X.224-Verbindungsanfrage mit Wunsch nach TLS bzw. NLA, dann TLS-Handshake bis zum Zertifikat.
/// Es werden keine Zugangsdaten gesendet (NLA beginnt erst nach dem TLS-Handshake).
fn probe_rdp(spec: &ProbeSpec, stores: &TrustStore) -> Probed {
    let mut sock = connect(&spec.host, spec.port)?;
    // TPKT (4) + X.224 Connection Request (7) + RDP_NEG_REQ (8): requestedProtocols = SSL | HYBRID.
    let req: [u8; 19] = [0x03, 0x00, 0x00, 0x13, 0x0e, 0xe0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x08, 0x00, 0x03, 0x00, 0x00, 0x00];
    sock.write_all(&req).map_err(fail)?;
    let mut head = [0u8; 4];
    sock.read_exact(&mut head).map_err(fail)?;
    if head[0] != 0x03 {
        return Err(fail("keine RDP-Antwort"));
    }
    let len = u16::from_be_bytes([head[2], head[3]]) as usize;
    if !(11..=512).contains(&len) {
        return Err(fail("unerwartete RDP-Antwort"));
    }
    let mut rest = vec![0u8; len - 4];
    sock.read_exact(&mut rest).map_err(fail)?;
    if rest.get(1).map(|c| c & 0xf0) != Some(0xd0) {
        return Err(fail("RDP-Verbindung abgelehnt"));
    }
    let neg = rest.get(7..15).ok_or_else(|| Outcome::Skip("Server ohne TLS (nur Standard-RDP-Sicherheit)".into()))?;
    let value = u32::from_le_bytes([neg[4], neg[5], neg[6], neg[7]]);
    match neg[0] {
        0x02 if value != 0 => {}
        0x02 => return Err(Outcome::Skip("Server ohne TLS (nur Standard-RDP-Sicherheit)".into())),
        0x03 => return Err(Outcome::Skip(format!("Server lehnt TLS ab (Code {value})"))),
        _ => return Err(fail("unerwartete RDP-Antwort")),
    }
    let (der, _) = tls_certificate(sock, &spec.host, None)?;
    let fp = hex(&der, false);
    let pem = pem_encode(&der);
    let (fp, state, save) = compare(TrustKind::Rdp, spec, stores, fp);
    let save = match save {
        SaveData::Entry(e) => SaveData::Entry(Box::new(TrustEntry { data: pem, ..*e })),
        s => s,
    };
    Ok((fp, state, save))
}

/// SHA-256 eines Zertifikats im PEM-Format (klein, mit Doppelpunkten).
pub(crate) fn pem_fingerprint(pem: &str) -> Option<String> {
    pem_decode(pem).filter(|d| !d.is_empty()).map(|d| hex(&d, false))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// PEM wie OpenSSL bzw. FreeRDP es schreibt (64 Zeichen je Zeile, Zeilenende `\n`).
fn pem_encode(der: &[u8]) -> String {
    let mut b = String::with_capacity(der.len() * 4 / 3 + 4);
    for c in der.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                b.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                b.push('=');
            }
        }
    }
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in b.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

fn pem_decode(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect::<String>().chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for ch in body.bytes().take_while(|b| *b != b'=') {
        let v = B64.iter().position(|b| *b == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- VNC, Web, Proxmox

fn probe_vnc(spec: &ProbeSpec, stores: &TrustStore) -> Probed {
    let der = match rj_vnc::client::probe_certificate(&spec.host, spec.port, PROBE_TIMEOUT) {
        Ok(Some(d)) => d,
        Ok(None) => return Err(Outcome::Skip("kein VeNCrypt mit Zertifikat (nichts zu prüfen)".into())),
        Err(e) => return Err(fail(e)),
    };
    let fp = rj_vnc::client::cert_fingerprint(&der);
    Ok(compare(TrustKind::Vnc, spec, stores, fp))
}

impl ProbeSpec {
    /// Angezeigte Adresse; ein Web-Ziel nur mit URL zeigt Rechner und Port aus der URL.
    fn address(&self) -> String {
        if self.host.trim().is_empty() && matches!(self.protocol, Protocol::Web | Protocol::Proxmox) {
            let opts: rj_web::WebOptions = serde_json::from_str(&self.options_json).unwrap_or_default();
            if let Ok(u) = rj_web::start_url(&opts, &self.host, self.port) {
                return format!("{}:{}", u.host, u.port);
            }
        }
        format!("{}:{}", self.host, self.port)
    }
}

fn probe_web(spec: &ProbeSpec, stores: &TrustStore, roots: Option<Arc<rustls::RootCertStore>>) -> Probed {
    let opts: rj_web::WebOptions = serde_json::from_str(&spec.options_json).unwrap_or_default();
    let url = rj_web::start_url(&opts, &spec.host, spec.port).map_err(fail)?;
    if !url.https {
        return Err(Outcome::Skip("unverschlüsselt (HTTP), kein Zertifikat".into()));
    }
    if opts.ignore_certificate {
        return Err(Outcome::Skip("Zertifikatsprüfung bei diesem Ziel abgeschaltet".into()));
    }
    let sock = connect(&url.host, url.port)?;
    let (der, trusted) = tls_certificate(sock, &url.host, roots)?;
    let fp = rj_web::AcceptedCerts::fingerprint(&der);
    if trusted {
        return Ok((fp, CheckState::Valid, SaveData::None));
    }
    let profile = opts.profile.clone().unwrap_or_else(|| format!("{}-{}", url.host, url.port));
    let key = rj_web::AcceptedCerts::key(&url.host, url.port);
    let state = match rj_web::AcceptedCerts::from_entries(&crate::trust::web_entries(stores, &profile)).decide(&key, &der, &["?".to_string()]) {
        rj_web::CertDecision::Accepted => CheckState::Known,
        rj_web::CertDecision::Ask { previous: Some(o), .. } => CheckState::Changed { previous: o },
        _ => CheckState::New,
    };
    let e = rj_web::AcceptedCerts::entry(&key, &fp, Some(&crate::trust::web_target(&profile)));
    Ok((fp, state, SaveData::Entry(Box::new(e))))
}

fn probe_proxmox(spec: &ProbeSpec, stores: &TrustStore) -> Probed {
    let sock = connect(&spec.host, spec.port)?;
    let (der, _) = tls_certificate(sock, &spec.host, None)?;
    Ok(compare(TrustKind::Hypervisor, spec, stores, rj_proxmox::net::fingerprint(&der)))
}

/// HTTPS-Zertifikat für die Zugriffe der Erweiterungen: Abdruck wie die HTTPS-Tickets (SHA-256 des Serverzertifikats).
/// Anerkannte Zertifikate zählen hier nicht – die Tickets verlangen den Abdruck.
fn probe_ticket(spec: &ProbeSpec, stores: &TrustStore) -> Probed {
    let sock = connect(&spec.host, spec.port)?;
    let (der, _) = tls_certificate(sock, &spec.host, None)?;
    Ok(compare(TrustKind::Https, spec, stores, rj_proxmox::net::fingerprint(&der)))
}

// ---------------------------------------------------------------- Speichern

/// Speichert alle neuen Zeilen. Gibt (gespeichert, Fehlermeldungen) zurück; gespeicherte Zeilen
/// stehen danach auf `Saved`. Geänderte, bekannte, gültige und nicht erreichbare bleiben unberührt.
pub fn accept_new(rows: &mut [CheckRow], stores: &TrustStore) -> (usize, Vec<String>) {
    accept_new_with_progress(rows, stores, &std::sync::atomic::AtomicUsize::new(0))
}

/// Wie `accept_new`; `progress` zählt die übernommenen Einträge (Fortschritt „n von x“).
pub fn accept_new_with_progress(rows: &mut [CheckRow], stores: &TrustStore, progress: &std::sync::atomic::AtomicUsize) -> (usize, Vec<String>) {
    let new: Vec<(usize, TrustEntry)> = rows.iter().enumerate().filter(|(_, r)| r.state == CheckState::New).filter_map(|(i, r)| if let SaveData::Entry(e) = &r.save { Some((i, (**e).clone())) } else { None }).collect();
    if new.is_empty() {
        return (0, Vec::new());
    }
    let ok = stores.accept(new.iter().map(|(_, e)| e.clone()).collect());
    progress.fetch_add(new.len(), std::sync::atomic::Ordering::Relaxed);
    if !ok {
        return (0, vec!["Die Schlüsseldatenbank ist gesperrt oder nur lesbar; nichts übernommen.".into()]);
    }
    new.iter().for_each(|(i, _)| rows[*i].state = CheckState::Saved);
    (new.len(), Vec::new())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::Path;

    fn spec(protocol: Protocol, host: &str, port: u16) -> ProbeSpec {
        ProbeSpec { target: Uuid::new_v4(), name: "t".into(), protocol, host: host.into(), port, legacy: false, options_json: String::new(), skip: None, extra: false, ticket: false }
    }

    fn stores() -> TrustStore {
        TrustStore::with(Vec::new())
    }

    #[test]
    fn accepting_hundreds_of_new_keys_at_once() {
        let s = stores();
        let mk = |i: usize| {
            let sp = spec(Protocol::Vnc, &format!("198.51.{}.{}", i / 250, i % 250), 5900);
            let e = entry(TrustKind::Vnc, &sp, "aa");
            row(sp, "VNC", "aa".into(), CheckState::New, e)
        };
        let mut rows: Vec<CheckRow> = (0..1200).map(mk).collect();
        assert_eq!(accept_new(&mut rows, &s), (1200, Vec::new()));
        assert!(rows.iter().all(|r| r.state == CheckState::Saved));
        accept_new(&mut (0..3).map(mk).collect::<Vec<_>>(), &s);
        assert_eq!(s.entries().len(), 1200, "erneut übernehmen ändert nichts doppelt");
        assert_eq!(accept_new(&mut [mk(1)], &TrustStore::default()).0, 0, "gesperrt: nichts übernommen");
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
    }

    pub(crate) fn observe_disconnect(listener: std::net::TcpListener, stop: Arc<std::sync::atomic::AtomicBool>) -> std::thread::JoinHandle<bool> {
        use std::io::Read;
        use std::sync::atomic::Ordering;
        std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                if let Ok((s, _)) = listener.accept() { break s; }
                assert!(std::time::Instant::now() < deadline, "kein Verbindungsaufbau");
                std::thread::sleep(Duration::from_millis(10));
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            stop.store(true, Ordering::Release);
            match socket.read_to_end(&mut Vec::new()) {
                Ok(_) => true,
                Err(e) => e.kind() == std::io::ErrorKind::ConnectionReset,
            }
        })
    }

    #[test]
    fn lock_closes_pending_certificate_connections() {
        use std::sync::atomic::AtomicBool;
        let runtime = rt();
        for protocol in [Protocol::Web, Protocol::Rdp, Protocol::Vnc, Protocol::Proxmox] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let mut probe = spec(protocol, "127.0.0.1", port);
            if probe.protocol == Protocol::Web {
                probe.options_json = format!(r#"{{"url":"https://127.0.0.1:{port}/"}}"#);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let peer = observe_disconnect(listener, cancel.clone());
            let rows = run(runtime.handle(), vec![probe], cancel, stores());
            assert!(peer.join().unwrap(), "Verbindung nach Sperre noch offen");
            assert!(matches!(rows[0].state, CheckState::Skipped(_)));
        }
    }

    #[test]
    fn closed_port_is_unreachable_and_skips_are_reported() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut tunnel = spec(Protocol::Ssh, "198.51.100.1", 22);
        tunnel.skip = Some("über Tunnel".into());
        let mut http = spec(Protocol::Web, "127.0.0.1", 80);
        http.options_json = r#"{"url":"http://127.0.0.1:80/"}"#.into();
        let rows = run(rt().handle(), vec![spec(Protocol::Ssh, "127.0.0.1", closed), tunnel, spec(Protocol::Rdp, "127.0.0.1", closed), http], Default::default(), TrustStore::default());
        assert_eq!(rows.len(), 4);
        assert!(matches!(rows[0].state, CheckState::Unreachable(_)), "{:?}", rows[0].state);
        assert_eq!(rows[1].state, CheckState::Skipped("über Tunnel".into()));
        assert_eq!(rows[1].json()["state"], "skipped");
        assert!(matches!(rows[2].state, CheckState::Unreachable(_)), "{:?}", rows[2].state);
        assert!(matches!(&rows[3].state, CheckState::Skipped(w) if w.contains("HTTP")), "{:?}", rows[3].state);
    }

    #[test]
    fn extra_ssh_rows_only_when_someone_answers() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut extra = spec(Protocol::Ssh, "127.0.0.1", closed);
        extra.extra = true;
        let rows = run(rt().handle(), vec![spec(Protocol::Rdp, "127.0.0.1", closed), extra], Default::default(), TrustStore::default());
        assert_eq!(rows.len(), 1, "zusätzliche SSH-Zeile ohne Antwort entfällt");
        assert_eq!(rows[0].spec.protocol, Protocol::Rdp);
    }

    #[test]
    fn only_new_rows_are_saved() {
        let s = stores();
        let mk = |host: &str, state| {
            let sp = spec(Protocol::Proxmox, host, 8006);
            let e = entry(TrustKind::Hypervisor, &sp, "fp");
            row(sp, "x", "fp".into(), state, e)
        };
        let mut rows = vec![mk("a", CheckState::Changed { previous: "alt".into() }), mk("b", CheckState::Known), mk("c", CheckState::New)];
        let (n, errors) = accept_new(&mut rows, &s);
        assert_eq!((n, errors.len()), (1, 0));
        assert!(matches!(rows[0].state, CheckState::Changed { .. }));
        assert_eq!(rows[2].state, CheckState::Saved);
        assert_eq!(s.entries().iter().map(|e| e.host.as_str()).collect::<Vec<_>>(), ["c"]);
    }

    /// Das PEM muss Zeichen für Zeichen dem von OpenSSL (und damit FreeRDP) entsprechen.
    #[test]
    fn pem_matches_openssl_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let (key, cert) = (dir.path().join("k.pem"), dir.path().join("c.pem"));
        let ok = std::process::Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1", "-subj", "/CN=probe.example.test", "-keyout"])
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("ÜBERSPRUNGEN: openssl fehlt");
            return;
        }
        // openssl aus Git für Windows (MSYS) schreibt CRLF; verglichen wird der Inhalt.
        let text = std::fs::read_to_string(&cert).unwrap().replace("\r\n", "\n");
        let der = pem_decode(&text).unwrap();
        assert_eq!(pem_encode(&der), text);
        for n in [1usize, 2, 3, 4, 5, 47, 48, 49] {
            let d: Vec<u8> = (0..n as u8).collect();
            assert_eq!(pem_decode(&pem_encode(&d)).unwrap(), d, "Länge {n}");
        }
    }

    /// Echter `sshd` als normaler Benutzer (nur Schlüsselaustausch, keine Anmeldung nötig).
    struct UserSshd {
        child: std::process::Child,
        port: u16,
        fingerprint: String,
        _dir: tempfile::TempDir,
    }

    impl Drop for UserSshd {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn user_sshd() -> Option<UserSshd> {
        if !Path::new("/usr/sbin/sshd").exists() {
            eprintln!("ÜBERSPRUNGEN: /usr/sbin/sshd fehlt");
            return None;
        }
        let dir = tempfile::tempdir().ok()?;
        let key = dir.path().join("hostkey");
        let ok = std::process::Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key).status().ok()?.success();
        if !ok {
            return None;
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok()?.port();
        let cfg = dir.path().join("cfg");
        std::fs::write(&cfg, format!("Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile none\nUsePAM no\n", key.display())).ok()?;
        let child = std::process::Command::new("/usr/sbin/sshd").args(["-D", "-e", "-f"]).arg(&cfg).stderr(std::process::Stdio::null()).spawn().ok()?;
        // Fingerabdruck wie OpenSSH ihn zeigt („256 SHA256:… Kommentar“).
        let out = std::process::Command::new("ssh-keygen").arg("-lf").arg(dir.path().join("hostkey.pub")).output().ok()?;
        let fp = String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1)?.to_string();
        let s = UserSshd { child, port, fingerprint: fp, _dir: dir };
        for _ in 0..50 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("ÜBERSPRUNGEN: sshd als Benutzer startet nicht");
        None
    }

    #[test]
    fn ssh_key_is_new_then_saved_then_known_and_a_different_key_is_changed() {
        let Some(sshd) = user_sshd() else { return };
        let rt = rt();
        let s = stores();
        let specs = || vec![spec(Protocol::Ssh, "127.0.0.1", sshd.port)];

        let mut rows = run(rt.handle(), specs(), Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::New, "{:?}", rows[0].state);
        assert_eq!(rows[0].fingerprint, sshd.fingerprint);
        let (n, errors) = accept_new(&mut rows, &s);
        assert_eq!((n, errors.len()), (1, 0));
        assert_eq!(rows[0].state, CheckState::Saved);

        let rows = run(rt.handle(), specs(), Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::Known);

        // Anderer Schlüssel unter derselben Adresse gespeichert: „geändert“, und Übernehmen lässt ihn stehen.
        let s2 = stores();
        KnownHosts::from_store(s2.clone()).remember_openssh("127.0.0.1", sshd.port, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGq6lxXqVOFtYi0gm3VYw6c1BZrfF1t6wEXeL1qD5xQ9").unwrap();
        let before = s2.entries();
        let mut rows = run(rt.handle(), specs(), Default::default(), s2.clone());
        assert!(matches!(rows[0].state, CheckState::Changed { .. }), "{:?}", rows[0].state);
        let (n, _) = accept_new(&mut rows, &s2);
        assert_eq!(n, 0);
        assert_eq!(s2.entries(), before);
    }

    /// TLS-Server mit selbst ausgestelltem Zertifikat (`openssl s_server`), für Web und Proxmox.
    fn tls_server(dir: &Path) -> Option<(std::process::Child, u16, String)> {
        let (key, cert) = (dir.join("k.pem"), dir.join("c.pem"));
        let ok = std::process::Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1", "-subj", "/CN=localhost", "-keyout"])
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return None;
        }
        let der = pem_decode(&std::fs::read_to_string(&cert).ok()?)?;
        // Der ausgesuchte Port kann inzwischen einem anderen Test gehören; dann endet openssl gleich wieder: nächster Port.
        for _ in 0..5 {
            let port = std::net::TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok()?.port();
            let mut child = std::process::Command::new("openssl")
                .args(["s_server", "-quiet", "-accept"])
                .arg(format!("127.0.0.1:{port}"))
                .arg("-cert")
                .arg(&cert)
                .arg("-key")
                .arg(&key)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            for _ in 0..50 {
                if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    std::thread::sleep(Duration::from_millis(200));
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if matches!(child.try_wait(), Ok(None)) {
                return Some((child, port, hex(&der, false)));
            }
        }
        None
    }

    #[test]
    fn self_signed_web_and_proxmox_certificates_are_new_then_known() {
        let dir = tempfile::tempdir().unwrap();
        let Some((mut child, port, fp)) = tls_server(dir.path()) else {
            eprintln!("ÜBERSPRUNGEN: openssl fehlt");
            return;
        };
        let rt = rt();
        let s = stores();
        let mut web = spec(Protocol::Web, "localhost", port);
        web.options_json = format!(r#"{{"url":"https://localhost:{port}/","profile":"ziel-1"}}"#);
        let px = spec(Protocol::Proxmox, "127.0.0.1", port);
        let specs = || vec![web.clone(), px.clone()];
        let mut rows = run(rt.handle(), specs(), Default::default(), s.clone());
        // Windows: „localhost“ löst zuerst zu ::1 auf, openssl s_server lauscht nur auf 127.0.0.1, und die Prüfung
        // versucht nur die erste Adresse. Dann ist der Prüfserver für das Web-Ziel nicht erreichbar.
        if (cfg!(windows) || cfg!(target_os = "macos")) && matches!(rows[0].state, CheckState::Unreachable(_)) {
            eprintln!("ÜBERSPRUNGEN (Windows/macOS): Prüfserver über „localhost“ nicht erreichbar: {:?}", rows[0].state);
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        assert_eq!(rows[0].state, CheckState::New, "{:?}", rows[0].state);
        assert_eq!(rows[0].fingerprint, fp.to_uppercase());
        assert_eq!(rows[1].state, CheckState::New, "{:?}", rows[1].state);
        assert_eq!(rows[1].fingerprint, fp);
        assert_eq!(accept_new(&mut rows, &s).0, 2);
        // Gespeichert genau dort, wo der Web-Worker und die Proxmox-Anbindung nachsehen.
        let saved = rj_web::AcceptedCerts::from_entries(&crate::trust::web_entries(&s, "ziel-1"));
        assert_eq!(saved.hosts.get(&rj_web::AcceptedCerts::key("localhost", port)), Some(&fp.to_uppercase()), "Schlüssel mit Port");
        assert_eq!(s.certificate(TrustKind::Hypervisor, "127.0.0.1", port), Some(fp.clone()));
        let rows = run(rt.handle(), specs(), Default::default(), s.clone());
        assert_eq!((rows[0].state.clone(), rows[1].state.clone()), (CheckState::Known, CheckState::Known));
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Zugriffe der Erweiterungen: gleicher Abdruck wie die HTTPS-Tickets, eigene Verbindungsart.
    #[test]
    fn extension_https_certificates_go_to_the_ticket_store() {
        let dir = tempfile::tempdir().unwrap();
        let Some((mut child, port, fp)) = tls_server(dir.path()) else {
            eprintln!("ÜBERSPRUNGEN: openssl fehlt");
            return;
        };
        let rt = rt();
        let s = stores();
        let mut t = spec(Protocol::Web, "127.0.0.1", port);
        t.ticket = true;
        let mut rows = run(rt.handle(), vec![t.clone()], Default::default(), s.clone());
        // Windows/macOS: openssl s_server antwortet dort im Testprozess nicht zuverlässig (wie beim Test oben); dann
        // nichts prüfbar.
        if (cfg!(windows) || cfg!(target_os = "macos")) && matches!(rows[0].state, CheckState::Unreachable(_)) {
            eprintln!("ÜBERSPRUNGEN (Windows/macOS): Prüfserver nicht erreichbar: {:?}", rows[0].state);
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        assert_eq!(rows[0].kind, "HTTPS-Zertifikat (Erweiterungen)");
        assert_eq!(rows[0].state, CheckState::New, "{:?}", rows[0].state);
        assert_eq!(rows[0].fingerprint, fp);
        assert_eq!(accept_new(&mut rows, &s).0, 1);
        assert_eq!(s.certificate(TrustKind::Https, "127.0.0.1", port), Some(fp.clone()));
        let rows = run(rt.handle(), vec![t], Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::Known);
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Nachahmer eines RDP- bzw. VNC-Servers (Python): beantwortet die Begrüßung, dann TLS mit Testzertifikat.
    const FAKE: &str = r#"
import socket, ssl, struct, sys
mode, cert, key = sys.argv[1], sys.argv[2], sys.argv[3]
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); ctx.load_cert_chain(cert, key)
# Den freien Port wählt der Server selbst und nennt ihn; ein vorher ausgesuchter kann inzwischen einem anderen Test gehören.
srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4)
print(srv.getsockname()[1], flush=True)
def exact(c, n):
    b = b""
    while len(b) < n:
        d = c.recv(n - len(b))
        if not d: raise EOFError
        b += d
    return b
while True:
    c, _ = srv.accept()
    try:
        if mode == "rdp":
            exact(c, 19)
            # X.224 Connection Confirm + RDP_NEG_RSP (PROTOCOL_HYBRID)
            c.sendall(bytes([3,0,0,19, 14, 0xd0, 0,0, 0,0, 0, 2,0, 8,0, 2,0,0,0]))
        else:
            c.sendall(b"RFB 003.008\n"); exact(c, 12)
            c.sendall(bytes([1, 19])); exact(c, 1)
            c.sendall(bytes([0, 2])); exact(c, 2)
            c.sendall(bytes([0, 1]) + struct.pack(">I", 260)); exact(c, 4)
            c.sendall(bytes([1]))
        t = ctx.wrap_socket(c, server_side=True)
        t.close()
    except Exception:
        c.close()
"#;

    fn fake_server(mode: &str, dir: &Path) -> Option<(std::process::Child, u16, Vec<u8>)> {
        let (key, cert) = (dir.join("k.pem"), dir.join("c.pem"));
        let ok = std::process::Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "1", "-subj", "/CN=localhost", "-keyout"])
            .arg(&key)
            .arg("-out")
            .arg(&cert)
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return None;
        }
        let script = dir.join("fake.py");
        std::fs::write(&script, FAKE).ok()?;
        let mut child = std::process::Command::new("python3")
            .arg("-I")
            .arg(&script)
            .arg(mode)
            .arg(&cert)
            .arg(&key)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let der = pem_decode(&std::fs::read_to_string(&cert).ok()?)?;
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take()?), &mut line).ok()?;
        if let Ok(port) = line.trim().parse() {
            return Some((child, port, der));
        }
        None
    }

    #[test]
    fn rdp_certificate_is_fetched_without_login_and_stored_like_freerdp() {
        let dir = tempfile::tempdir().unwrap();
        let Some((mut child, port, der)) = fake_server("rdp", dir.path()) else {
            eprintln!("ÜBERSPRUNGEN: openssl oder python3 fehlt");
            return;
        };
        let s = stores();
        let rt = rt();
        let mut rows = run(rt.handle(), vec![spec(Protocol::Rdp, "127.0.0.1", port)], Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::New, "{:?}", rows[0].state);
        assert_eq!(rows[0].fingerprint, hex(&der, false));
        assert_eq!(accept_new(&mut rows, &s).0, 1);
        // Manche OpenSSL-Builds unter Windows schreiben CRLF. Nur die Referenz auf LF vereinheitlichen.
        let expected = std::fs::read_to_string(dir.path().join("c.pem")).unwrap().replace("\r\n", "\n");
        assert_eq!(s.of(TrustKind::Rdp)[0].data, expected);
        let rows = run(rt.handle(), vec![spec(Protocol::Rdp, "127.0.0.1", port)], Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::Known);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn vnc_vencrypt_certificate_is_fetched_and_stored() {
        let dir = tempfile::tempdir().unwrap();
        let Some((mut child, port, der)) = fake_server("vnc", dir.path()) else {
            eprintln!("ÜBERSPRUNGEN: openssl oder python3 fehlt");
            return;
        };
        let s = stores();
        let rt = rt();
        let mut rows = run(rt.handle(), vec![spec(Protocol::Vnc, "127.0.0.1", port)], Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::New, "{:?}", rows[0].state);
        assert_eq!(rows[0].fingerprint, hex(&der, false));
        assert_eq!(accept_new(&mut rows, &s).0, 1);
        assert_eq!(s.certificate(TrustKind::Vnc, "127.0.0.1", port), Some(hex(&der, false)));
        let rows = run(rt.handle(), vec![spec(Protocol::Vnc, "127.0.0.1", port)], Default::default(), s.clone());
        assert_eq!(rows[0].state, CheckState::Known);
        let _ = child.kill();
        let _ = child.wait();
    }
}

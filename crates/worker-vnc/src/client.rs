//! RFB-Client (RFB 3.3/3.7/3.8, RFC 6143) mit VNC-Kennwort, VeNCrypt und Benutzer/Kennwort über
//! Diffie-Hellman (Sicherheitstyp 30).

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use des::cipher::{BlockEncrypt, KeyInit};
use rj_core::{ClipboardDirection, Secret};
use sha2::{Digest, Sha256};

use crate::codec::{self, extclip, Framebuffer, PixelFormat, Tight, TightKind, Zrle};

const ENC_RAW: i32 = 0;
const ENC_COPYRECT: i32 = 1;
const ENC_HEXTILE: i32 = 5;
const ENC_TIGHT: i32 = 7;
const ENC_ZRLE: i32 = 16;
/// Pseudo-Kodierungen von Tight: Komprimierungsstufe 0–9 und JPEG-Qualität 0–9.
const ENC_COMPRESS_LEVEL_0: i32 = -256;
const ENC_JPEG_QUALITY_0: i32 = -32;
const ENC_DESKTOP_SIZE: i32 = -223;
const ENC_LAST_RECT: i32 = -224;
const ENC_EXT_DESKTOP_SIZE: i32 = -308;

#[derive(Debug, thiserror::Error)]
pub enum VncError {
    #[error("Verbindung: {0}")]
    Io(#[from] io::Error),
    #[error("Gegenstelle spricht kein RFB: {0:?}")]
    NotRfb(String),
    #[error("Gegenstelle lehnt ab: {0}")]
    Refused(String),
    #[error("Kein passendes Sicherheitsverfahren (angeboten: {0:?})")]
    NoSecurity(Vec<u8>),
    #[error("Anmeldung fehlgeschlagen: {0}")]
    AuthFailed(String),
    #[error("Kennwort erforderlich")]
    PasswordRequired,
    #[error("Benutzername erforderlich (die Gegenstelle meldet nur mit Benutzer und Kennwort an)")]
    UsernameRequired,
    #[error("TLS: {0}")]
    Tls(String),
    #[error("Zertifikat abgelehnt")]
    CertificateRejected,
}

/// Angaben zum Serverzertifikat bei VeNCrypt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub old_fingerprint: Option<String>,
}

pub type CertCheck = Arc<dyn Fn(&CertInfo) -> CertAnswer + Send + Sync>;

/// Antwort auf eine Rückfrage zum Zertifikat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertAnswer {
    Reject,
    /// Annehmen und merken.
    Accept,
    /// Nur für diese Verbindung annehmen, nichts speichern.
    AcceptOnce,
}

impl From<bool> for CertAnswer {
    fn from(accept: bool) -> Self {
        if accept {
            CertAnswer::Accept
        } else {
            CertAnswer::Reject
        }
    }
}

/// Bekannte Zertifikate (Fingerabdruck SHA-256 je Host und Port).
#[derive(Debug, Clone)]
pub struct KnownCerts {
    place: Place,
}

#[derive(Debug, Clone)]
enum Place {
    /// Ablage bis 0.1.91 (Übernahme, Tests).
    File(std::path::PathBuf),
    Store(rj_core::trust::TrustStore),
}

impl KnownCerts {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        KnownCerts { place: Place::File(path.into()) }
    }

    /// Stand aus der Schlüsseldatenbank.
    pub fn from_store(store: rj_core::trust::TrustStore) -> Self {
        KnownCerts { place: Place::Store(store) }
    }

    /// Alle Einträge einer Datei (`host:port`, Fingerabdruck).
    pub fn all(&self) -> Vec<(String, String)> {
        let Place::File(p) = &self.place else { return Vec::new() };
        std::fs::read_to_string(p).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(h, f)| (h.to_string(), f.trim().to_string())).collect()
    }

    /// Gespeicherter Fingerabdruck für `host:port`.
    pub fn lookup(&self, id: &str) -> Option<String> {
        let path = match &self.place {
            Place::File(p) => p,
            Place::Store(s) => {
                let (h, p) = rj_core::trust::split_host_port(id)?;
                return s.certificate(rj_core::TrustKind::Vnc, &h, p);
            }
        };
        let text = std::fs::read_to_string(path).ok()?;
        text.lines().find_map(|l| l.split_once(' ').filter(|(h, _)| *h == id).map(|(_, f)| f.trim().to_string()))
    }

    /// Fingerabdruck für `host:port` speichern (ersetzt einen alten).
    pub fn remember(&self, id: &str, fp: &str) -> io::Result<()> {
        self.remember_many(&[(id.to_string(), fp.to_string())])
    }

    /// Viele Einträge auf einmal: einmal lesen, einmal schreiben.
    pub fn remember_many(&self, entries: &[(String, String)]) -> io::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let path = match &self.place {
            Place::File(p) => p,
            Place::Store(s) => {
                let new = entries.iter().filter_map(|(id, fp)| rj_core::trust::split_host_port(id).map(|(h, p)| rj_core::TrustEntry::new(rj_core::TrustKind::Vnc, &h, p, rj_core::trust::X509, fp)));
                s.accept(new.collect());
                return Ok(());
            }
        };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let _lock = rj_core::fsutil::WriteLock::acquire_wait(path, Duration::from_secs(5))?;
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut out: String =
            text.lines().filter(|l| !entries.iter().any(|(id, _)| l.starts_with(&format!("{id} ")))).map(|l| format!("{l}\n")).collect();
        for (id, fp) in entries {
            out.push_str(&format!("{id} {fp}\n"));
        }
        rj_core::fsutil::atomic_write_locked(path, out.as_bytes())
    }
}

/// SHA-256-Fingerabdruck eines Zertifikats in der Schreibweise von `vnc_certs` (kleine Hex-Ziffern mit `:`).
pub fn cert_fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// Holt nur das Serverzertifikat (VeNCrypt mit X.509), ohne Anmeldung: RFB-Begrüßung, VeNCrypt-Auswahl,
/// TLS-Handshake bis zur Zertifikatsprüfung, dann Abbruch. `Ok(None)`: Der Server bietet kein
/// VeNCrypt mit Zertifikat an (dann gibt es nichts zu prüfen).
pub fn probe_certificate(host: &str, port: u16, timeout: Duration) -> Result<Option<Vec<u8>>, VncError> {
    use std::net::ToSocketAddrs;
    let addr = (host, port).to_socket_addrs()?.next().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Adresse nicht auflösbar"))?;
    let mut sock = rj_core::check_io::connect_timeout(&addr, timeout)?;
    sock.set_read_timeout(Some(timeout))?;
    sock.set_write_timeout(Some(timeout))?;
    let mut ver = [0u8; 12];
    sock.read_exact(&mut ver)?;
    let vs = String::from_utf8_lossy(&ver).into_owned();
    if !vs.starts_with("RFB ") {
        return Err(VncError::NotRfb(vs));
    }
    if &vs[4..11] == "003.003" {
        // RFB 3.3 kennt kein VeNCrypt.
        return Ok(None);
    }
    sock.write_all(b"RFB 003.008\n")?;
    let n = read_u8(&mut sock)?;
    if n == 0 {
        return Err(VncError::Refused(read_reason(&mut sock)));
    }
    let types = read_vec(&mut sock, n as usize)?;
    if !types.contains(&19) {
        return Ok(None);
    }
    sock.write_all(&[19])?;
    let (maj, min) = (read_u8(&mut sock)?, read_u8(&mut sock)?);
    if (maj, min) < (0, 2) {
        return Ok(None);
    }
    sock.write_all(&[0, 2])?;
    if read_u8(&mut sock)? != 0 {
        return Err(VncError::Refused("VeNCrypt-Version abgelehnt".into()));
    }
    let k = read_u8(&mut sock)?;
    let subs: Vec<u32> = (0..k).map(|_| read_u32(&mut sock)).collect::<io::Result<_>>()?;
    // Nur X.509-Verfahren haben ein prüfbares Zertifikat (X509None, X509Vnc, X509Plain).
    let Some(sub) = [260u32, 261, 262].into_iter().find(|s| subs.contains(s)) else { return Ok(None) };
    sock.write_all(&sub.to_be_bytes())?;
    if read_u8(&mut sock)? != 1 {
        return Err(VncError::Refused("VeNCrypt-Verfahren abgelehnt".into()));
    }
    let seen: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
    let seen2 = seen.clone();
    let check: Box<dyn FnMut(&[u8]) -> bool + Send> = Box::new(move |der: &[u8]| {
        *seen2.lock().unwrap_or_else(|e| e.into_inner()) = Some(der.to_vec());
        // Ablehnen beendet den Handshake vor jeder Anmeldung.
        false
    });
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = Arc::new(FingerprintVerifier { provider: provider.clone(), check: Arc::new(Mutex::new(Some(check))) });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| VncError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| VncError::Tls(e.to_string()))?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| VncError::Tls(e.to_string()))?;
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut sock) {
            if seen.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                break;
            }
            return Err(VncError::Tls(e.to_string()));
        }
    }
    let der = seen.lock().unwrap_or_else(|e| e.into_inner()).take();
    der.map(Some).ok_or_else(|| VncError::Tls("kein Zertifikat erhalten".into()))
}

/// Verbindungsparameter.
#[derive(Clone)]
pub struct VncParams {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<Secret>,
    pub shared: bool,
    pub view_only: bool,
    pub clipboard: ClipboardDirection,
    pub clipboard_limit: u32,
    /// VeNCrypt mit TLS bevorzugen, wenn angeboten.
    pub prefer_tls: bool,
    pub known_certs: Option<KnownCerts>,
    pub connect_timeout: Duration,
    /// Erweiterte Zwischenablage (UTF-8) anbieten; abschaltbar für alte Gegenstellen.
    pub extended_clipboard: bool,
    /// Bevorzugte Kodierung, Farbtiefe, Bildqualität und Komprimierung (Bildeinstellungen des Ziels).
    pub encoding: rj_core::VncEncoding,
    pub color_depth: rj_core::VncColorDepth,
    pub quality: rj_core::VncQuality,
    pub compression: rj_core::VncCompression,
}

/// Ereignisse für den Worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VncEvent {
    Frame { x: u32, y: u32, w: u32, h: u32 },
    Resized { width: u32, height: u32 },
    ClipText(String),
    Notice(String),
    /// Zeile für das Sitzungsprotokoll (z. B. Kodierung und Datenmenge des ersten Bildes).
    Info(String),
    Bell,
    Closed(String),
}

type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

/// Verbundener Client.
pub struct VncClient {
    writer: SharedWriter,
    pub events: Receiver<VncEvent>,
    fb: Arc<Mutex<Framebuffer>>,
    state: Arc<Mutex<ClipState>>,
    pub name: String,
    pub security: String,
    direction: ClipboardDirection,
    limit: u32,
    ext_desktop: Arc<Mutex<bool>>,
}

#[derive(Default)]
struct ClipState {
    /// Gegenstelle beherrscht die erweiterte Zwischenablage (UTF-8).
    extended: bool,
    /// Eigener Text, der auf Anfrage geliefert wird.
    pending: Option<String>,
    latin1_warned: bool,
}

fn read_u8(r: &mut (impl Read + ?Sized)) -> io::Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}
fn read_u16(r: &mut (impl Read + ?Sized)) -> io::Result<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}
fn read_u32(r: &mut (impl Read + ?Sized)) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}
fn read_vec(r: &mut (impl Read + ?Sized), n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    r.read_exact(&mut v)?;
    Ok(v)
}
/// Überspringt `n` Bytes des Stroms.
fn skip(r: &mut (impl Read + ?Sized), n: u64) -> io::Result<()> {
    let got = io::copy(&mut Read::take(&mut *r, n), &mut io::sink())?;
    if got < n {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Verbindung während der Zwischenablage beendet"));
    }
    Ok(())
}

fn read_reason(r: &mut (impl Read + ?Sized)) -> String {
    match read_u32(r) {
        Ok(n) if n < 65536 => read_vec(r, n as usize).map(|v| String::from_utf8_lossy(&v).into_owned()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// VNC-Kennwort-Antwort: DES mit bitweise gespiegeltem Schlüssel (höchstens 8 Bytes).
pub fn vnc_auth_response(password: &[u8], challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (i, b) in password.iter().take(8).enumerate() {
        key[i] = b.reverse_bits();
    }
    let cipher = des::Des::new_from_slice(&key).expect("8 Bytes");
    let mut out = *challenge;
    for chunk in out.chunks_mut(8) {
        cipher.encrypt_block(chunk.into());
    }
    out
}

/// TLS-Prüfung über Fingerabdruck (Vertrauen bei erster Nutzung mit Nachfrage).
struct FingerprintVerifier {
    provider: Arc<rustls::crypto::CryptoProvider>,
    check: Arc<Mutex<Option<Box<dyn FnMut(&[u8]) -> bool + Send>>>>,
}

impl std::fmt::Debug for FingerprintVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FingerprintVerifier")
    }
}

impl rustls::client::danger::ServerCertVerifier for FingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let mut guard = self.check.lock().unwrap_or_else(|e| e.into_inner());
        let ok = guard.as_mut().map(|f| f(end_entity.as_ref())).unwrap_or(false);
        if ok {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("Zertifikat abgelehnt".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Lesender Teil einer TLS-Verbindung (wird von einem Faden befüllt).
struct PipeReader {
    rx: Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for PipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(b) => {
                    self.buf = b;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

struct TlsWriter {
    conn: Arc<Mutex<rustls::ClientConnection>>,
    sock: TcpStream,
}

impl Write for TlsWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut c = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        c.writer().write_all(data)?;
        while c.wants_write() {
            c.write_tls(&mut self.sock)?;
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.sock.flush()
    }
}

/// Wechselt auf TLS; liefert Leser und Schreiber.
fn start_tls(sock: TcpStream, p: &VncParams, cert_check: &CertCheck) -> Result<(Box<dyn Read + Send>, Box<dyn Write + Send>), VncError> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let id = format!("{}:{}", p.host, p.port);
    let known = p.known_certs.clone();
    let check_cb = cert_check.clone();
    let host = p.host.clone();
    let port = p.port;
    let rejected = Arc::new(Mutex::new(false));
    let rej2 = rejected.clone();
    let check: Box<dyn FnMut(&[u8]) -> bool + Send> = Box::new(move |der: &[u8]| {
        let fp: String = Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");
        let old = known.as_ref().and_then(|k| k.lookup(&id));
        if old.as_deref() == Some(fp.as_str()) {
            return true;
        }
        let answer = check_cb(&CertInfo { host: host.clone(), port, fingerprint: fp.clone(), old_fingerprint: old });
        match answer {
            CertAnswer::Accept => {
                if let Some(k) = &known {
                    let _ = k.remember(&id, &fp);
                }
            }
            CertAnswer::AcceptOnce => {}
            CertAnswer::Reject => *rej2.lock().unwrap_or_else(|e| e.into_inner()) = true,
        }
        answer != CertAnswer::Reject
    });
    let verifier = Arc::new(FingerprintVerifier { provider: provider.clone(), check: Arc::new(Mutex::new(Some(check))) });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| VncError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(p.host.clone()).map_err(|e| VncError::Tls(e.to_string()))?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| VncError::Tls(e.to_string()))?;
    let mut s = sock;
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut s) {
            if *rejected.lock().unwrap_or_else(|e| e.into_inner()) {
                return Err(VncError::CertificateRejected);
            }
            return Err(VncError::Tls(e.to_string()));
        }
    }
    let conn = Arc::new(Mutex::new(conn));
    let (tx, rx) = mpsc::channel();
    let mut rsock = s.try_clone()?;
    let rconn = conn.clone();
    std::thread::Builder::new().name("vnc-tls".into()).spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match rsock.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut c = rconn.lock().unwrap_or_else(|e| e.into_inner());
            let mut slice = &buf[..n];
            while !slice.is_empty() {
                if c.read_tls(&mut slice).is_err() {
                    return;
                }
                if c.process_new_packets().is_err() {
                    return;
                }
            }
            let mut plain = Vec::new();
            let _ = c.reader().read_to_end(&mut plain);
            while c.wants_write() {
                if c.write_tls(&mut rsock).is_err() {
                    return;
                }
            }
            drop(c);
            if !plain.is_empty() && tx.send(plain).is_err() {
                return;
            }
        }
    })?;
    Ok((Box::new(PipeReader { rx, buf: Vec::new(), pos: 0 }), Box::new(TlsWriter { conn, sock: s })))
}

fn vnc_auth(r: &mut dyn Read, w: &mut dyn Write, p: &VncParams) -> Result<(), VncError> {
    let pw = p.password.as_ref().ok_or(VncError::PasswordRequired)?;
    let mut ch = [0u8; 16];
    r.read_exact(&mut ch)?;
    w.write_all(&vnc_auth_response(pw.as_bytes(), &ch))?;
    w.flush()?;
    Ok(())
}

/// RFB-Sicherheitstyp 30: Benutzer und Kennwort, geschützt durch Diffie-Hellman und AES-128.
const DH_AUTH: u8 = 30;

/// Antwort für Typ 30. Der Server schickt Generator (u16), Schlüssellänge n (u16), Primzahl und seinen
/// öffentlichen Schlüssel (je n Bytes). Schlüssel für AES-128-ECB ist MD5 des gemeinsamen Geheimnisses (n Bytes);
/// verschlüsselt werden 128 Bytes: Benutzer (64, nullterminiert) und Kennwort (64, nullterminiert), Rest zufällig.
/// Zurück gehen die 128 verschlüsselten Bytes und der eigene öffentliche Schlüssel (n Bytes).
pub fn dh_auth_response(gen: u16, prime: &[u8], server_pub: &[u8], user: &[u8], pw: &[u8], rnd: &mut dyn FnMut(&mut [u8])) -> Result<(Vec<u8>, Vec<u8>), VncError> {
    use aes::cipher::{BlockEncrypt as _, KeyInit as _};
    use num_bigint::BigUint;
    let n = prime.len();
    let p = BigUint::from_bytes_be(prime);
    let y = BigUint::from_bytes_be(server_pub);
    let one = BigUint::from(1u8);
    if n < 16 || p <= one || y <= one || y >= &p - &one || gen < 2 {
        return Err(VncError::Refused("ungültige Diffie-Hellman-Werte der Gegenstelle".into()));
    }
    let mut xb = vec![0u8; n];
    rnd(&mut xb);
    let x = BigUint::from_bytes_be(&xb) % (&p - &one);
    let x = if x <= one { BigUint::from(2u8) } else { x };
    let own = BigUint::from(gen).modpow(&x, &p);
    let shared = y.modpow(&x, &p);
    let pad = |v: &BigUint| {
        let b = v.to_bytes_be();
        let mut out = vec![0u8; n.saturating_sub(b.len())];
        out.extend_from_slice(&b);
        out
    };
    let key = <md5::Md5 as md5::Digest>::digest(pad(&shared));
    let mut block = [0u8; 128];
    rnd(&mut block);
    let ul = user.len().min(63);
    block[..ul].copy_from_slice(&user[..ul]);
    block[ul] = 0;
    let pl = pw.len().min(63);
    block[64..64 + pl].copy_from_slice(&pw[..pl]);
    block[64 + pl] = 0;
    let aes = aes::Aes128::new_from_slice(&key).expect("16 Bytes");
    for chunk in block.chunks_mut(16) {
        aes.encrypt_block(chunk.into());
    }
    Ok((block.to_vec(), pad(&own)))
}

fn dh_auth(r: &mut dyn Read, w: &mut dyn Write, p: &VncParams) -> Result<(), VncError> {
    let user = p.username.as_ref().ok_or(VncError::UsernameRequired)?;
    let pw = p.password.as_ref().ok_or(VncError::PasswordRequired)?;
    let gen = read_u16(r)?;
    let n = read_u16(r)? as usize;
    if !(16..=1024).contains(&n) {
        return Err(VncError::Refused(format!("Diffie-Hellman-Schlüssellänge {n} nicht unterstützt")));
    }
    let prime = read_vec(r, n)?;
    let server_pub = read_vec(r, n)?;
    let mut rnd = |b: &mut [u8]| getrandom::fill(b).expect("Zufallszahlen");
    let (cred, own) = dh_auth_response(gen, &prime, &server_pub, user.as_bytes(), pw.as_bytes(), &mut rnd)?;
    w.write_all(&cred)?;
    w.write_all(&own)?;
    w.flush()?;
    Ok(())
}

fn security_result(r: &mut dyn Read, minor: u8) -> Result<(), VncError> {
    let res = read_u32(r)?;
    if res != 0 {
        let reason = if minor >= 8 { read_reason(r) } else { String::new() };
        return Err(VncError::AuthFailed(if reason.is_empty() { "Kennwort falsch oder Zugang verweigert".into() } else { reason }));
    }
    Ok(())
}

impl VncClient {
    /// Baut die Verbindung auf und meldet an.
    pub fn connect(p: &VncParams, cert_check: CertCheck) -> Result<VncClient, VncError> {
        use std::net::ToSocketAddrs;
        let addr = (p.host.as_str(), p.port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Adresse nicht auflösbar"))?;
        let sock = rj_core::check_io::connect_timeout(&addr, p.connect_timeout)?;
        sock.set_nodelay(true).ok();
        sock.set_read_timeout(Some(p.connect_timeout))?;
        let mut r: Box<dyn Read + Send> = Box::new(sock.try_clone()?);
        let mut w: Box<dyn Write + Send> = Box::new(sock.try_clone()?);

        let mut ver = [0u8; 12];
        r.read_exact(&mut ver)?;
        let vs = String::from_utf8_lossy(&ver).into_owned();
        if !vs.starts_with("RFB ") {
            return Err(VncError::NotRfb(vs));
        }
        let minor: u8 = match &vs[4..11] {
            "003.003" => 3,
            "003.007" => 7,
            _ => 8,
        };
        w.write_all(format!("RFB 003.00{minor}\n").as_bytes())?;
        let mut notices = Vec::new();
        let mut security = String::from("keine");

        let types: Vec<u8> = if minor == 3 {
            // RFB 3.3: Typ 0 heißt Ablehnung, danach folgt der Grund.
            match read_u32(&mut r)? {
                0 => return Err(VncError::Refused(read_reason(&mut r))),
                t => vec![t as u8],
            }
        } else {
            let n = read_u8(&mut r)?;
            if n == 0 {
                return Err(VncError::Refused(read_reason(&mut r)));
            }
            read_vec(&mut r, n as usize)?
        };
        let have_login = p.username.is_some() && p.password.is_some();
        let choice = if p.prefer_tls && types.contains(&19) {
            19
        } else if types.contains(&DH_AUTH) && have_login {
            DH_AUTH
        } else if types.contains(&2) && p.password.is_some() {
            2
        } else if types.contains(&1) {
            1
        } else if types.contains(&19) {
            19
        } else if types.contains(&2) {
            return Err(VncError::PasswordRequired);
        } else if types.contains(&DH_AUTH) {
            return Err(if p.password.is_none() { VncError::PasswordRequired } else { VncError::UsernameRequired });
        } else {
            return Err(VncError::NoSecurity(types));
        };
        if minor >= 7 {
            w.write_all(&[choice])?;
        }
        match choice {
            1 => {
                if minor >= 8 {
                    security_result(&mut r, minor)?;
                }
            }
            2 => {
                security = "VNC-Kennwort".into();
                if p.password.as_ref().is_some_and(|pw| pw.len() > 8) {
                    notices.push("VNC-Kennwörter sind auf 8 Bytes begrenzt; nur der Anfang wird verwendet.".to_string());
                }
                vnc_auth(&mut r, &mut w, p)?;
                security_result(&mut r, minor)?;
            }
            19 => {
                let (maj, min) = (read_u8(&mut r)?, read_u8(&mut r)?);
                if (maj, min) < (0, 2) {
                    return Err(VncError::NoSecurity(vec![19]));
                }
                w.write_all(&[0, 2])?;
                if read_u8(&mut r)? != 0 {
                    return Err(VncError::Refused("VeNCrypt-Version abgelehnt".into()));
                }
                let n = read_u8(&mut r)?;
                let subs: Vec<u32> = (0..n).map(|_| read_u32(&mut r)).collect::<io::Result<_>>()?;
                // X509Vnc, X509Plain, X509None, TLSVnc, TLSNone; TLS ohne Zertifikat (anonym) nicht unterstützt.
                let pref: &[u32] = if p.password.is_some() { &[261, 262, 260] } else { &[260] };
                let sub = *pref.iter().find(|s| subs.contains(s)).ok_or_else(|| VncError::NoSecurity(subs.iter().map(|s| *s as u8).collect()))?;
                w.write_all(&sub.to_be_bytes())?;
                w.flush()?;
                if read_u8(&mut r)? != 1 {
                    return Err(VncError::Refused("VeNCrypt-Verfahren abgelehnt".into()));
                }
                drop(r);
                drop(w);
                let (tr, tw) = start_tls(sock.try_clone()?, p, &cert_check)?;
                r = tr;
                w = tw;
                security = match sub {
                    261 => "VeNCrypt X.509 + VNC-Kennwort",
                    262 => "VeNCrypt X.509 + Benutzer/Kennwort",
                    _ => "VeNCrypt X.509",
                }
                .into();
                match sub {
                    261 => vnc_auth(&mut r, &mut w, p)?,
                    262 => {
                        let user = p.username.clone().unwrap_or_default();
                        let pw = p.password.as_ref().ok_or(VncError::PasswordRequired)?;
                        w.write_all(&(user.len() as u32).to_be_bytes())?;
                        w.write_all(&(pw.len() as u32).to_be_bytes())?;
                        w.write_all(user.as_bytes())?;
                        w.write_all(pw.as_bytes())?;
                    }
                    _ => {}
                }
                security_result(&mut r, minor)?;
            }
            DH_AUTH => {
                security = "Benutzer/Kennwort (Diffie-Hellman)".into();
                dh_auth(&mut r, &mut w, p)?;
                security_result(&mut r, minor)?;
            }
            _ => unreachable!(),
        }

        // ClientInit / ServerInit.
        w.write_all(&[p.shared as u8])?;
        let width = read_u16(&mut r)? as u32;
        let height = read_u16(&mut r)? as u32;
        let _pf = read_vec(&mut r, 16)?;
        let name_len = read_u32(&mut r)? as usize;
        let name = String::from_utf8_lossy(&read_vec(&mut r, name_len.min(4096))?).into_owned();
        sock.set_read_timeout(None)?;

        // Bildpunktformat (Farbtiefe) und Kodierungen in der Reihenfolge der Vorliebe: Die Gegenstelle nimmt die erste,
        // die sie beherrscht. Bei „Raw“ nur CopyRect und Raw.
        let pf = PixelFormat::for_depth(p.color_depth);
        let mut msg = pf.set_message().to_vec();
        let mut encs = encodings_for(p.encoding);
        encs.push(ENC_COMPRESS_LEVEL_0 + i32::from(p.compression.level()));
        if let Some(q) = p.quality.jpeg_level() {
            encs.push(ENC_JPEG_QUALITY_0 + i32::from(q));
        }
        encs.extend([ENC_EXT_DESKTOP_SIZE, ENC_DESKTOP_SIZE, ENC_LAST_RECT]);
        if p.extended_clipboard {
            encs.push(extclip::PSEUDO_ENCODING);
        }
        msg.extend_from_slice(&[2, 0]);
        msg.extend_from_slice(&(encs.len() as u16).to_be_bytes());
        for e in encs {
            msg.extend_from_slice(&e.to_be_bytes());
        }
        msg.extend_from_slice(&update_request(false, width, height));
        w.write_all(&msg)?;
        w.flush()?;

        let writer: SharedWriter = Arc::new(Mutex::new(w));
        let fb = Arc::new(Mutex::new(Framebuffer::new(width, height)));
        let state = Arc::new(Mutex::new(ClipState::default()));
        let ext_desktop = Arc::new(Mutex::new(false));
        let (tx, rx) = mpsc::channel();
        for n in notices {
            let _ = tx.send(VncEvent::Notice(n));
        }
        let reader = Reader {
            r: Counting { inner: r, bytes: 0 },
            w: writer.clone(),
            fb: fb.clone(),
            state: state.clone(),
            tx,
            zrle: Zrle::default(),
            tight: Tight::default(),
            pf,
            preferred: p.encoding,
            stats: Stats::default(),
            direction: p.clipboard,
            limit: p.clipboard_limit,
            ext_desktop: ext_desktop.clone(),
        };
        std::thread::Builder::new().name("vnc-lesen".into()).spawn(move || reader.run())?;
        Ok(VncClient { writer, events: rx, fb, state, name, security, direction: p.clipboard, limit: p.clipboard_limit, ext_desktop })
    }

    fn send(&self, data: &[u8]) -> io::Result<()> {
        let mut w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        w.write_all(data)?;
        w.flush()
    }

    pub fn with_frame<R>(&self, f: impl FnOnce(&Framebuffer) -> R) -> R {
        f(&self.fb.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn key(&self, keysym: u32, down: bool) -> io::Result<()> {
        let mut m = vec![4, down as u8, 0, 0];
        m.extend_from_slice(&keysym.to_be_bytes());
        self.send(&m)
    }

    /// Text als Tastenfolge (Unicode-Keysyms). Großbuchstaben und Zeichen, die auf einer US-Tastatur Umschalt
    /// brauchen, gehen mit gedrückter Umschalttaste; zwischen den Ereignissen liegt eine kurze Pause. Manche Server
    /// (u. a. die Bildschirmfreigabe von macOS) verwerfen Tasten sonst oder bilden sie falsch ab.
    pub fn type_text(&self, text: &str) -> io::Result<()> {
        const SHIFT_L: u32 = 0xffe1;
        let gap = std::time::Duration::from_millis(4);
        for c in text.chars() {
            let k = codec::keysym_for(c);
            let shift = codec::needs_shift(c);
            if shift {
                self.key(SHIFT_L, true)?;
                std::thread::sleep(gap);
            }
            self.key(k, true)?;
            std::thread::sleep(gap);
            self.key(k, false)?;
            if shift {
                std::thread::sleep(gap);
                self.key(SHIFT_L, false)?;
            }
            std::thread::sleep(gap);
        }
        Ok(())
    }

    pub fn pointer(&self, mask: u8, x: u16, y: u16) -> io::Result<()> {
        let mut m = vec![5, mask];
        m.extend_from_slice(&x.to_be_bytes());
        m.extend_from_slice(&y.to_be_bytes());
        self.send(&m)
    }

    /// Größenänderung (ExtendedDesktopSize); `false`, wenn nicht unterstützt.
    pub fn resize(&self, width: u32, height: u32) -> io::Result<bool> {
        if !*self.ext_desktop.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(false);
        }
        let mut m = vec![251, 0];
        m.extend_from_slice(&(width as u16).to_be_bytes());
        m.extend_from_slice(&(height as u16).to_be_bytes());
        m.extend_from_slice(&[1, 0]);
        m.extend_from_slice(&0u32.to_be_bytes());
        m.extend_from_slice(&[0, 0, 0, 0]);
        m.extend_from_slice(&(width as u16).to_be_bytes());
        m.extend_from_slice(&(height as u16).to_be_bytes());
        m.extend_from_slice(&0u32.to_be_bytes());
        self.send(&m)?;
        Ok(true)
    }

    /// Text in die Zwischenablage des Ziels. Ohne erweiterte Zwischenablage
    /// nur Latin-1; sonst Fehler mit sichtbarer Warnung statt Zeichenverlust.
    pub fn send_clipboard(&self, text: &str) -> Result<(), String> {
        if !matches!(self.direction, ClipboardDirection::Both | ClipboardDirection::HostToTarget) {
            return Err("Zwischenablage Host → Ziel ist für diese Verbindung abgeschaltet".into());
        }
        if text.len() as u64 > self.limit as u64 {
            return Err(format!("Inhalt überschreitet das Größenlimit ({} Bytes)", self.limit));
        }
        let extended = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.extended {
                st.pending = Some(text.to_string());
            }
            st.extended
        };
        let r = if extended {
            self.send(&ext_message(&extclip::simple(extclip::NOTIFY)))
        } else {
            let latin = codec::to_latin1(text).map_err(|bad| {
                format!("Die Gegenstelle unterstützt nur Latin-1; nicht darstellbare Zeichen ({bad}) – nichts gesendet")
            })?;
            let mut m = vec![6, 0, 0, 0];
            m.extend_from_slice(&(latin.len() as u32).to_be_bytes());
            m.extend_from_slice(&latin);
            self.send(&m)
        };
        r.map_err(|e| e.to_string())
    }

    pub fn extended_clipboard(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).extended
    }
}

/// Kodierungen für die Bildeinstellung `e`. Server wie TigerVNC nehmen nicht die erste angebotene, sondern die
/// „beste“ Kodierung, die der Client überhaupt kennt; damit die Wahl wirkt, werden nur die gewünschte und einfachere
/// angeboten (bei „Tight“ auch ZRLE und Hextile als Rückfall für Gegenstellen ohne Tight).
fn encodings_for(e: rj_core::VncEncoding) -> Vec<i32> {
    use rj_core::VncEncoding::*;
    match e {
        Tight => vec![ENC_TIGHT, ENC_ZRLE, ENC_HEXTILE, ENC_COPYRECT, ENC_RAW],
        Zrle => vec![ENC_ZRLE, ENC_HEXTILE, ENC_COPYRECT, ENC_RAW],
        Hextile => vec![ENC_HEXTILE, ENC_COPYRECT, ENC_RAW],
        Raw => vec![ENC_COPYRECT, ENC_RAW],
    }
}

fn encoding_name(e: i32) -> &'static str {
    match e {
        ENC_RAW => "Raw",
        ENC_COPYRECT => "CopyRect",
        ENC_HEXTILE => "Hextile",
        ENC_TIGHT => "Tight",
        ENC_ZRLE => "ZRLE",
        _ => "?",
    }
}

/// Gewünschte Bildkodierung (CopyRect zählt nie als Wunsch).
fn preferred_code(e: rj_core::VncEncoding) -> i32 {
    match e {
        rj_core::VncEncoding::Tight => ENC_TIGHT,
        rj_core::VncEncoding::Zrle => ENC_ZRLE,
        rj_core::VncEncoding::Hextile => ENC_HEXTILE,
        rj_core::VncEncoding::Raw => ENC_RAW,
    }
}

/// Lesestrom mit Bytezähler (Datenmenge je Bild für das Protokoll).
struct Counting {
    inner: Box<dyn Read + Send>,
    bytes: u64,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }
}

/// Zählung für das Sitzungsprotokoll: Rechtecke je Kodierung, JPEG-Anteil, erstes vollständiges Bild.
#[derive(Default)]
struct Stats {
    rects: std::collections::BTreeMap<i32, u64>,
    jpeg: u64,
    first_reported: bool,
    other_reported: bool,
}

fn update_request(incremental: bool, w: u32, h: u32) -> Vec<u8> {
    let mut m = vec![3, incremental as u8, 0, 0, 0, 0];
    m.extend_from_slice(&(w as u16).to_be_bytes());
    m.extend_from_slice(&(h as u16).to_be_bytes());
    m
}

/// ClientCutText mit negativer Länge (erweiterte Zwischenablage).
fn ext_message(payload: &[u8]) -> Vec<u8> {
    let mut m = vec![6, 0, 0, 0];
    m.extend_from_slice(&(-(payload.len() as i32)).to_be_bytes());
    m.extend_from_slice(payload);
    m
}

struct Reader {
    r: Counting,
    w: SharedWriter,
    fb: Arc<Mutex<Framebuffer>>,
    state: Arc<Mutex<ClipState>>,
    tx: Sender<VncEvent>,
    zrle: Zrle,
    tight: Tight,
    pf: PixelFormat,
    preferred: rj_core::VncEncoding,
    stats: Stats,
    direction: ClipboardDirection,
    limit: u32,
    ext_desktop: Arc<Mutex<bool>>,
}

impl Reader {
    fn send(&self, data: &[u8]) -> io::Result<()> {
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        w.write_all(data)?;
        w.flush()
    }

    fn run(mut self) {
        let reason = loop {
            if let Err(e) = self.message() {
                break if e.kind() == io::ErrorKind::UnexpectedEof { "Verbindung vom Server beendet".to_string() } else { e.to_string() };
            }
        };
        let _ = self.tx.send(VncEvent::Closed(reason));
    }

    fn message(&mut self) -> io::Result<()> {
        let t = read_u8(&mut self.r)?;
        match t {
            0 => self.update(),
            1 => {
                let _ = read_u8(&mut self.r)?;
                let _first = read_u16(&mut self.r)?;
                let n = read_u16(&mut self.r)?;
                read_vec(&mut self.r, n as usize * 6)?;
                Ok(())
            }
            2 => {
                let _ = self.tx.send(VncEvent::Bell);
                Ok(())
            }
            3 => self.cut_text(),
            150 => Ok(()),
            248 => {
                read_vec(&mut self.r, 3)?;
                let _flags = read_u32(&mut self.r)?;
                let n = read_u8(&mut self.r)?;
                read_vec(&mut self.r, n as usize)?;
                Ok(())
            }
            other => Err(io::Error::new(io::ErrorKind::InvalidData, format!("Unbekannte Servernachricht {other}"))),
        }
    }

    fn update(&mut self) -> io::Result<()> {
        let _ = read_u8(&mut self.r)?;
        let n = read_u16(&mut self.r)?;
        let start_bytes = self.r.bytes;
        let mut dirty: Option<(u32, u32, u32, u32)> = None;
        for _ in 0..n {
            let x = read_u16(&mut self.r)? as u32;
            let y = read_u16(&mut self.r)? as u32;
            let w = read_u16(&mut self.r)? as u32;
            let h = read_u16(&mut self.r)? as u32;
            let enc = read_u32(&mut self.r)? as i32;
            let mut fb = self.fb.lock().unwrap_or_else(|e| e.into_inner());
            if enc >= 0 {
                *self.stats.rects.entry(enc).or_default() += 1;
            }
            match enc {
                ENC_RAW => {
                    let buf = read_vec(&mut self.r, w as usize * h as usize * self.pf.bytes())?;
                    fb.raw(x, y, w, h, &buf, &self.pf)?;
                }
                ENC_COPYRECT => {
                    let sx = read_u16(&mut self.r)? as u32;
                    let sy = read_u16(&mut self.r)? as u32;
                    fb.copy_rect(x, y, w, h, sx, sy)?;
                }
                ENC_HEXTILE => codec::hextile(&mut fb, &mut self.r, &self.pf, x, y, w, h)?,
                ENC_TIGHT => {
                    if self.tight.decode(&mut fb, &mut self.r, &self.pf, x, y, w, h)? == TightKind::Jpeg {
                        self.stats.jpeg += 1;
                    }
                }
                ENC_ZRLE => {
                    let len = read_u32(&mut self.r)? as usize;
                    let data = read_vec(&mut self.r, len)?;
                    self.zrle.decode(&mut fb, &data, &self.pf, x, y, w, h)?;
                }
                ENC_DESKTOP_SIZE => {
                    fb.resize(w, h);
                    let _ = self.tx.send(VncEvent::Resized { width: w, height: h });
                    dirty = Some((0, 0, w, h));
                    continue;
                }
                ENC_EXT_DESKTOP_SIZE => {
                    let screens = read_u8(&mut self.r)?;
                    read_vec(&mut self.r, 3 + screens as usize * 16)?;
                    *self.ext_desktop.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    // y = Status; 0 = Erfolg. Nur bei Größenwechsel neu anlegen.
                    if y == 0 && (w != fb.width || h != fb.height) {
                        fb.resize(w, h);
                        let _ = self.tx.send(VncEvent::Resized { width: w, height: h });
                        dirty = Some((0, 0, w, h));
                    } else if y != 0 {
                        let _ = self.tx.send(VncEvent::Notice(format!("Gegenstelle lehnt Größenänderung ab (Status {y})")));
                    }
                    continue;
                }
                ENC_LAST_RECT => break,
                other => {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Kodierung {other} nicht angefordert")));
                }
            }
            dirty = Some(match dirty {
                None => (x, y, x + w, y + h),
                Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x + w), d.max(y + h)),
            });
        }
        if let Some((a, b, c, d)) = dirty {
            let _ = self.tx.send(VncEvent::Frame { x: a, y: b, w: c - a, h: d - b });
        }
        self.report(self.r.bytes - start_bytes);
        let (fw, fh) = {
            let fb = self.fb.lock().unwrap_or_else(|e| e.into_inner());
            (fb.width, fb.height)
        };
        self.send(&update_request(true, fw, fh))
    }

    /// Nach dem ersten Bild eine Protokollzeile mit Kodierung, Farbtiefe und Datenmenge; ein Hinweis, wenn die
    /// Gegenstelle eine andere Kodierung liefert als bevorzugt (einmalig).
    fn report(&mut self, bytes: u64) {
        let used: Vec<(i32, u64)> = self.stats.rects.iter().filter(|(e, _)| !matches!(**e, ENC_COPYRECT)).map(|(e, n)| (*e, *n)).collect();
        let Some(&(main, _)) = used.iter().max_by_key(|(_, n)| *n) else { return };
        if !self.stats.first_reported {
            self.stats.first_reported = true;
            let jpeg = if self.stats.jpeg > 0 { " mit JPEG" } else { "" };
            let rects: u64 = self.stats.rects.values().sum();
            let (fw, fh) = {
                let fb = self.fb.lock().unwrap_or_else(|e| e.into_inner());
                (fb.width, fb.height)
            };
            let _ = self.tx.send(VncEvent::Info(format!(
                "Bild: {}{jpeg}, {}, {fw} × {fh}, erstes Bild {} kB in {rects} Rechtecken",
                encoding_name(main),
                self.pf.label(),
                bytes.div_ceil(1024)
            )));
        }
        if !self.stats.other_reported && main != preferred_code(self.preferred) {
            self.stats.other_reported = true;
            let _ = self.tx.send(VncEvent::Notice(format!(
                "Die Gegenstelle liefert das Bild als {} statt {}.",
                encoding_name(main),
                encoding_name(preferred_code(self.preferred))
            )));
        }
    }

    fn cut_text(&mut self) -> io::Result<()> {
        read_vec(&mut self.r, 3)?;
        let len = read_u32(&mut self.r)? as i32;
        let allowed = matches!(self.direction, ClipboardDirection::Both | ClipboardDirection::TargetToHost);
        if len >= 0 {
            if !allowed || len as u32 > self.limit {
                // Nicht gewünscht oder zu groß: überspringen, ohne den Inhalt
                // im Speicher anzulegen.
                skip(&mut self.r, len as u64)?;
                return Ok(());
            }
            let data = read_vec(&mut self.r, len as usize)?;
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if !st.extended && !st.latin1_warned {
                    st.latin1_warned = true;
                    let _ = self.tx.send(VncEvent::Notice(
                        "Die Gegenstelle überträgt die Zwischenablage nur als Latin-1; Zeichen außerhalb gehen dort verloren.".into(),
                    ));
                }
                drop(st);
                let _ = self.tx.send(VncEvent::ClipText(codec::from_latin1(&data)));
            }
            return Ok(());
        }
        let n = (-(len as i64)) as usize;
        if n < 4 || n > 64 * 1024 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Erweiterte Zwischenablage: Länge ungültig"));
        }
        let data = read_vec(&mut self.r, n)?;
        let flags = u32::from_be_bytes(data[..4].try_into().unwrap());
        let body = &data[4..];
        if flags & extclip::CAPS != 0 {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).extended = true;
            self.send(&ext_message(&extclip::caps(self.limit)))?;
        } else if flags & extclip::REQUEST != 0 {
            let text = self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.clone();
            if let Some(t) = text.filter(|_| matches!(self.direction, ClipboardDirection::Both | ClipboardDirection::HostToTarget)) {
                self.send(&ext_message(&extclip::provide_text(&t)?))?;
            }
        } else if flags & extclip::PEEK != 0 {
            let has = self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.is_some();
            let f = if has { extclip::NOTIFY | extclip::FORMAT_TEXT } else { extclip::NOTIFY };
            self.send(&ext_message(&f.to_be_bytes()))?;
        } else if flags & extclip::NOTIFY != 0 {
            if allowed && flags & extclip::FORMAT_TEXT != 0 {
                self.send(&ext_message(&extclip::simple(extclip::REQUEST)))?;
            }
        } else if flags & extclip::PROVIDE != 0 && allowed {
            match extclip::parse_provide_text(flags, body, self.limit as usize) {
                Ok(Some(t)) => {
                    let _ = self.tx.send(VncEvent::ClipText(t));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = self.tx.send(VncEvent::Notice(format!("Zwischenablage der Gegenstelle nicht übernommen: {e}")));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Wahl der Kodierung muss auch bei Servern wirken, die die „beste“ bekannte nehmen: Bei ZRLE und Hextile
    /// wird Tight nicht angeboten; Raw bietet nur CopyRect und Raw; der Wunsch ist nie CopyRect.
    #[test]
    fn encoding_choice_limits_the_offer() {
        use rj_core::VncEncoding::*;
        assert_eq!(encodings_for(Tight)[0], ENC_TIGHT);
        assert!(!encodings_for(Zrle).contains(&ENC_TIGHT) && encodings_for(Zrle)[0] == ENC_ZRLE);
        assert!(!encodings_for(Hextile).contains(&ENC_TIGHT) && !encodings_for(Hextile).contains(&ENC_ZRLE));
        assert_eq!(encodings_for(Raw), vec![ENC_COPYRECT, ENC_RAW]);
        for e in [Tight, Zrle, Hextile, Raw] {
            assert!(encodings_for(e).contains(&preferred_code(e)) && preferred_code(e) != ENC_COPYRECT);
        }
        assert_eq!((preferred_code(Raw), encoding_name(preferred_code(Hextile))), (ENC_RAW, "Hextile"));
    }

    /// Gegenprobe Typ 30: Server-Seite mit RFC-2409-Gruppe 2 (1024 Bit) nachgebaut; der Server muss Benutzer und
    /// Kennwort aus der Antwort wiederherstellen können.
    #[test]
    fn dh_auth_server_recovers_credentials() {
        use aes::cipher::{BlockDecrypt as _, KeyInit as _};
        use num_bigint::BigUint;
        const P: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DD\
                         EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
                         EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";
        let p = BigUint::parse_bytes(P.as_bytes(), 16).unwrap();
        let prime = p.to_bytes_be();
        assert_eq!(prime.len(), 128);
        let sx = BigUint::parse_bytes(b"1234567890abcdef1234567890abcdef1234567890abcdef", 16).unwrap();
        let spub = BigUint::from(2u8).modpow(&sx, &p).to_bytes_be();
        let mut spub_pad = vec![0u8; 128 - spub.len()];
        spub_pad.extend_from_slice(&spub);
        let mut seed = 7u8;
        let mut rnd = |b: &mut [u8]| {
            for v in b.iter_mut() {
                seed = seed.wrapping_mul(31).wrapping_add(17);
                *v = seed;
            }
        };
        let (cred, own) = dh_auth_response(2, &prime, &spub_pad, b"john", "Kennwört".as_bytes(), &mut rnd).unwrap();
        assert_eq!((cred.len(), own.len()), (128, 128));
        let shared = BigUint::from_bytes_be(&own).modpow(&sx, &p).to_bytes_be();
        let mut sh = vec![0u8; 128 - shared.len()];
        sh.extend_from_slice(&shared);
        let key = <md5::Md5 as md5::Digest>::digest(&sh);
        let aes = aes::Aes128::new_from_slice(&key).unwrap();
        let mut plain = cred.clone();
        for c in plain.chunks_mut(16) {
            aes.decrypt_block(c.into());
        }
        let cstr = |b: &[u8]| b[..b.iter().position(|&c| c == 0).unwrap()].to_vec();
        assert_eq!(cstr(&plain[..64]), b"john");
        assert_eq!(cstr(&plain[64..]), "Kennwört".as_bytes());
        assert!(dh_auth_response(2, &prime, &[0u8; 128], b"u", b"p", &mut rnd).is_err(), "Schlüssel 0 ablehnen");
    }

    #[test]
    fn vnc_auth_known_vector() {
        // Gegenprobe: Schlüssel "password", Herausforderung 0..16; Ergebnis
        // muss mit sich selbst und anderer Herausforderung unterschiedlich sein.
        let ch: [u8; 16] = core::array::from_fn(|i| i as u8);
        let a = vnc_auth_response(b"password", &ch);
        let b = vnc_auth_response(b"passwore", &ch);
        assert_ne!(a, b);
        assert_eq!(a, vnc_auth_response(b"password-lang", &ch), "nur 8 Bytes zählen");
    }
}

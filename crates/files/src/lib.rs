//! Dateiübertragung per FTP und FTPS (explizit, `AUTH TLS`): Verzeichnisse lesen, Dateien holen und ablegen.
//! Neutraler Baustein des Kerns; Zugangsdaten kommen vom aufrufenden Dienst, Zertifikate werden wie bei HTTPS
//! über den angenommenen Fingerabdruck (SHA-256) geprüft.

use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use suppaftp::list::File;
use suppaftp::rustls;
use suppaftp::types::FileType;
use suppaftp::{FtpError, ImplFtpStream, RustlsConnector, RustlsFtpStream};

pub mod session;

/// Eintrag einer Verzeichnisliste: Pfad relativ zum Startpfad, Name, Verzeichnis ja/nein, Größe in Bytes und
/// Änderungszeit (Sekunden seit 1970), soweit der Server sie liefert. Gleiches Format wie beim SSH-Worker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Ftp,
    Ftps,
}

impl Scheme {
    pub fn parse(s: &str) -> Option<Scheme> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ftp" => Some(Scheme::Ftp),
            "ftps" => Some(Scheme::Ftps),
            _ => None,
        }
    }
}

/// Zugang zu einem Server. `accepted`: angenommener Zertifikats-Fingerabdruck (nur FTPS); `accept_once`: ein noch
/// nicht angenommenes Zertifikat für diese Verbindung durchlassen (Einstellung „bei Schlüsselfehlern fortfahren“).
pub struct Account<'a> {
    pub scheme: Scheme,
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub password: &'a str,
    pub accepted: Option<String>,
    pub accept_once: bool,
    pub timeout: Duration,
}

#[derive(Debug, thiserror::Error)]
pub enum FilesError {
    #[error("Verbindung zu {0}: {1}")]
    Connect(String, String),
    #[error("Anmeldung abgelehnt: {0}")]
    Login(String),
    /// Zertifikat nicht angenommen; `fingerprint` ist der vorgelegte Abdruck.
    #[error("Zertifikat nicht angenommen ({fingerprint})")]
    Certificate { fingerprint: String },
    #[error("{0}")]
    Protocol(String),
    #[error("Datei: {0}")]
    Io(#[from] std::io::Error),
    /// Server lehnt `AUTH TLS` ab (Antwort des Servers).
    #[error("TLS abgelehnt: {0}")]
    TlsRefused(String),
    #[error("abgebrochen")]
    Cancelled,
}

type Result<T> = std::result::Result<T, FilesError>;

/// Prüft das Serverzertifikat nur über den angenommenen Fingerabdruck (SHA-256 des Zertifikats), wie der Kern
/// bei HTTPS. Der vorgelegte Abdruck wird in `seen` abgelegt, damit der Aufrufer ihn zur Annahme anbieten kann.
#[derive(Debug)]
pub(crate) struct Pinned {
    pub(crate) provider: Arc<rustls::crypto::CryptoProvider>,
    pub(crate) accepted: Option<String>,
    pub(crate) accept_once: bool,
    pub(crate) seen: Arc<Mutex<Option<String>>>,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end: &rustls::pki_types::CertificateDer<'_>,
        _i: &[rustls::pki_types::CertificateDer<'_>],
        _n: &rustls::pki_types::ServerName<'_>,
        _o: &[u8],
        _t: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let fp = fingerprint(end.as_ref());
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(fp.clone());
        if self.accepted.as_deref() == Some(fp.as_str()) || self.accept_once {
            return Ok(rustls::client::danger::ServerCertVerified::assertion());
        }
        Err(rustls::Error::General("Zertifikat abgelehnt".into()))
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// SHA-256 eines Zertifikats als `aa:bb:…` (Kleinbuchstaben), das Format der HTTPS-Zertifikatsablage.
pub fn fingerprint(der: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// Verbindung aufbauen und anmelden. Bei FTPS: `AUTH TLS` vor der Anmeldung, Datenkanal verschlüsselt (`PROT P`).
fn open(acc: &Account<'_>) -> Result<RustlsFtpStream> {
    let where_ = format!("{}:{}", acc.host, acc.port);
    let addr = (acc.host, acc.port).to_socket_addrs().map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?.next().ok_or_else(|| FilesError::Connect(where_.clone(), "Adresse nicht auflösbar".into()))?;
    let tcp = TcpStream::connect_timeout(&addr, acc.timeout).map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?;
    tcp.set_read_timeout(Some(acc.timeout))?;
    tcp.set_write_timeout(Some(acc.timeout))?;
    let mut s: RustlsFtpStream = ImplFtpStream::connect_with_stream(tcp).map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?;
    if acc.scheme == Scheme::Ftps {
        let seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = Arc::new(Pinned { provider: provider.clone(), accepted: acc.accepted.clone(), accept_once: acc.accept_once, seen: seen.clone() });
        let config = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| FilesError::Protocol(e.to_string()))?.dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth();
        s = match s.into_secure(RustlsConnector::from(Arc::new(config)), acc.host) {
            Ok(s) => s,
            Err(e) => {
                if let Some(fp) = seen.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    if acc.accepted.as_deref() != Some(fp.as_str()) {
                        return Err(FilesError::Certificate { fingerprint: fp });
                    }
                }
                return Err(FilesError::Connect(where_, format!("TLS: {e}")));
            }
        };
    }
    s.login(acc.user, acc.password).map_err(|e| match e {
        FtpError::UnexpectedResponse(r) => FilesError::Login(String::from_utf8_lossy(&r.body).trim().to_string()),
        e => FilesError::Login(e.to_string()),
    })?;
    s.transfer_type(FileType::Binary).map_err(|e| FilesError::Protocol(e.to_string()))?;
    Ok(s)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "." {
        name.to_string()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Zeilen einer Verzeichnisliste (MLSD oder LIST) in Einträge wandeln; `.`/`..` und unlesbare Zeilen fallen weg.
pub fn parse_listing(dir: &str, root: &str, lines: &[String]) -> Vec<FileEntry> {
    let mut out: Vec<FileEntry> = lines
        .iter()
        .filter_map(|l| l.parse::<File>().ok())
        .filter(|f| f.name() != "." && f.name() != "..")
        .map(|f| {
            let full = join(dir, f.name());
            let rel = full.strip_prefix(root).map(|r| r.trim_start_matches('/').to_string()).unwrap_or_else(|| full.clone());
            let mtime = f.modified().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            FileEntry { path: rel, name: f.name().to_string(), dir: f.is_directory(), size: f.size() as u64, mtime }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Verzeichnis lesen: `path` auf dem Server, Unterverzeichnisse bis `depth` Ebenen (0 = nur `path`). Einträge in
/// Leserichtung, Verzeichnisse vor ihrem Inhalt, Namen je Verzeichnis sortiert. Verknüpfungen werden nicht verfolgt.
pub fn list(acc: &Account<'_>, path: &str, depth: u32) -> Result<Vec<FileEntry>> {
    let mut s = open(acc)?;
    let mlsd = s.feat().map(|f| f.contains_key("MLST") || f.contains_key("MLSD")).unwrap_or(false);
    let mut out = Vec::new();
    let mut queue: std::collections::VecDeque<(String, u32)> = std::collections::VecDeque::new();
    queue.push_back((path.to_string(), 0));
    while let Some((dir, level)) = queue.pop_front() {
        let lines = if mlsd { s.mlsd(Some(dir.as_str())) } else { s.list(Some(dir.as_str())) }.map_err(|e| FilesError::Protocol(format!("{dir}: {e}")))?;
        for e in parse_listing(&dir, path, &lines) {
            if e.dir && level < depth {
                queue.push_back((join(&dir, &e.name), level + 1));
            }
            out.push(e);
        }
    }
    let _ = s.quit();
    Ok(out)
}

/// Datei holen: `remote` auf dem Server nach `local` (wird überschrieben). Liefert die Anzahl Bytes.
pub fn get(acc: &Account<'_>, remote: &str, local: &Path) -> Result<u64> {
    let mut s = open(acc)?;
    let mut f = std::fs::File::create(local)?;
    let n = s.retr(remote, |r| {
        let mut buf = [0u8; 64 * 1024];
        let mut n = 0u64;
        loop {
            let k = r.read(&mut buf).map_err(FtpError::ConnectionError)?;
            if k == 0 {
                break;
            }
            f.write_all(&buf[..k]).map_err(FtpError::ConnectionError)?;
            n += k as u64;
        }
        Ok(n)
    }).map_err(|e| FilesError::Protocol(format!("{remote}: {e}")))?;
    f.flush()?;
    let _ = s.quit();
    Ok(n)
}

/// Datei ablegen: `local` nach `remote` auf dem Server (wird überschrieben). Liefert die Anzahl Bytes.
pub fn put(acc: &Account<'_>, local: &Path, remote: &str) -> Result<u64> {
    let mut s = open(acc)?;
    let mut f = std::fs::File::open(local)?;
    let n = s.put_file(remote, &mut f).map_err(|e| FilesError::Protocol(format!("{remote}: {e}")))?;
    let _ = s.quit();
    Ok(n)
}

/// Verzeichnis auf dem Server anlegen (eine Ebene). Ab 0.1.90.
pub fn mkdir(acc: &Account<'_>, path: &str) -> Result<()> {
    let mut s = open(acc)?;
    let r = s.mkdir(path).map_err(|e| FilesError::Protocol(format!("{path}: {e}")));
    let _ = s.quit();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_lines_become_sorted_entries_without_dot_dirs() {
        let lines = vec![
            "drwxr-xr-x 2 u g 4096 Nov  5 13:46 .".to_string(),
            "drwxr-xr-x 2 u g 4096 Nov  5 13:46 ..".to_string(),
            "-rw-r--r-- 1 u g 1234 Nov  5 13:46 zwei.bin".to_string(),
            "drwxr-xr-x 2 u g 4096 Nov  5 13:46 eins".to_string(),
        ];
        let e = parse_listing("/ablage/a", "/ablage", &lines);
        assert_eq!(e.iter().map(|x| (x.path.as_str(), x.dir, x.size)).collect::<Vec<_>>(), vec![("a/eins", true, 4096), ("a/zwei.bin", false, 1234)]);
        let m = parse_listing("/ablage", "/ablage", &["type=file;size=7;modify=20261202120000; drei.txt".to_string()]);
        assert_eq!(m.len(), 1);
        assert!(m[0].path == "drei.txt" && m[0].size == 7 && m[0].mtime > 1_700_000_000, "{m:?}");
    }

    #[test]
    fn scheme_and_join() {
        assert_eq!(Scheme::parse(" FTPS "), Some(Scheme::Ftps));
        assert_eq!(Scheme::parse("sftp"), None);
        assert_eq!(join("/a/", "b"), "/a/b");
        assert_eq!(join(".", "b"), "b");
        assert_eq!(fingerprint(b"abc"), "ba:78:16:bf:8f:01:cf:ea:41:41:40:de:5d:ae:22:23:b0:03:61:a3:96:17:7a:9c:b4:10:ff:61:f2:00:15:ad");
    }

    /// Gegen einen echten Server, nur mit `RJ_FTP_HOST`, `RJ_FTP_USER`, `RJ_FTP_PASSWORD`, optional `RJ_FTP_PORT`,
    /// `RJ_FTP_SCHEME` (ftp/ftps), `RJ_FTP_PATH`, `RJ_FTP_ACCEPT` (Fingerabdruck) und `RJ_FTP_PUT` (Zielname):
    /// `cargo test -p remotejoe-files real_ -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_server_list_get_put() {
        let (Ok(host), Ok(user), Ok(pass)) = (std::env::var("RJ_FTP_HOST"), std::env::var("RJ_FTP_USER"), std::env::var("RJ_FTP_PASSWORD")) else {
            eprintln!("ÜBERSPRUNGEN: RJ_FTP_HOST/USER/PASSWORD fehlen");
            return;
        };
        let scheme = Scheme::parse(&std::env::var("RJ_FTP_SCHEME").unwrap_or_else(|_| "ftp".into())).unwrap();
        let port: u16 = std::env::var("RJ_FTP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(21);
        let path = std::env::var("RJ_FTP_PATH").unwrap_or_else(|_| ".".into());
        let mut acc = Account { scheme, host: &host, port, user: &user, password: &pass, accepted: std::env::var("RJ_FTP_ACCEPT").ok(), accept_once: false, timeout: Duration::from_secs(15) };
        let listed = match list(&acc, &path, 2) {
            Err(FilesError::Certificate { fingerprint }) => {
                eprintln!("Zertifikat vorgelegt: {fingerprint}; nehme es für diesen Lauf an");
                acc.accepted = Some(fingerprint);
                list(&acc, &path, 2).expect("Liste mit angenommenem Zertifikat")
            }
            r => r.expect("Liste"),
        };
        for e in &listed {
            eprintln!("{} {:>10} {}", if e.dir { "d" } else { "-" }, e.size, e.path);
        }
        if let Ok(target) = std::env::var("RJ_FTP_PUT") {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("quelle.bin");
            std::fs::write(&src, vec![7u8; 100_000]).unwrap();
            assert_eq!(put(&acc, &src, &target).expect("Ablegen"), 100_000);
            let back = dir.path().join("zurueck.bin");
            assert_eq!(get(&acc, &target, &back).expect("Holen"), 100_000);
            assert_eq!(std::fs::read(&back).unwrap(), vec![7u8; 100_000]);
            let after = list(&acc, &path, 1).unwrap();
            assert!(after.iter().any(|e| target.ends_with(e.name.as_str())), "{after:?}");
        }
    }
}

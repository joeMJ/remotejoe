//! Verbindung einer Dateitransfer-Karte: SFTP über den SSH-Baustein, FTP/FTPS über `rj_files::session`. Beide
//! hinter derselben Schnittstelle, synchron (je Verbindung ein eigener Faden).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rj_core::{FilesCharset, FilesOptions, FilesScheme, FtpEncryption, TransferMode};
use rj_files::session::{self as ftp, LogKind};
use rj_ssh::client::{Auth, HostKeyAnswer, SshConnection, SshParams};
use rj_ssh::known_hosts::{HostKeyStatus, KnownHosts};
use rj_ssh::sftp::SftpFiles;
use zeroize::Zeroizing;

use super::{Question, Shared};

/// Alles, was eine Verbindung braucht (Zugangsdaten nur im Speicher, beim Sperren verworfen).
#[derive(Clone)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Arc<Zeroizing<Vec<u8>>>,
    pub key: Option<Arc<Zeroizing<Vec<u8>>>>,
    pub opts: FilesOptions,
    pub legacy: bool,
    pub connect_timeout: Duration,
    pub keepalive: Duration,
}

impl Endpoint {
    pub fn label(&self) -> String {
        format!("{} · {}:{}", self.opts.scheme_label(), self.host, self.port)
    }
}

/// Eintrag einer Verzeichnisliste (gleich für SFTP und FTP).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    pub mtime: u64,
    pub perms: Option<u32>,
    pub owner: String,
    pub group: String,
}

impl From<ftp::Entry> for Entry {
    fn from(e: ftp::Entry) -> Self {
        Entry { name: e.name, dir: e.dir, link: e.link, size: e.size, mtime: e.mtime, perms: e.perms, owner: e.owner, group: e.group }
    }
}

impl From<rj_ssh::sftp::SftpItem> for Entry {
    fn from(e: rj_ssh::sftp::SftpItem) -> Self {
        Entry { name: e.name, dir: e.dir, link: e.link, size: e.size, mtime: e.mtime, perms: e.perms, owner: e.owner, group: e.group }
    }
}

/// Fehler einer Verbindung: `lost` = Verbindung weg (beim nächsten Befehl neu verbinden).
#[derive(Debug)]
pub struct ConnError {
    pub text: String,
    pub lost: bool,
    pub cancelled: bool,
}

impl std::fmt::Display for ConnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

fn from_ftp(e: rj_files::FilesError) -> ConnError {
    let cancelled = matches!(e, rj_files::FilesError::Cancelled);
    let text = e.to_string();
    let lower = text.to_lowercase();
    let lost = !cancelled
        && (matches!(e, rj_files::FilesError::Connect(..))
            || lower.contains("connection error")
            || lower.contains("broken pipe")
            || lower.contains("connection reset")
            || lower.contains("421 ")
            || lower.contains("timed out")
            || lower.contains("os error 104")
            || lower.contains("os error 32"));
    ConnError { text, lost, cancelled }
}

fn from_ssh(e: rj_ssh::client::SshError) -> ConnError {
    let text = e.to_string();
    let cancelled = text.ends_with(rj_ssh::sftp::CANCELLED);
    let lower = text.to_lowercase();
    let lost = !cancelled && (lower.contains("channel") || lower.contains("disconnect") || lower.contains("closed") || lower.contains("timeout") || lower.contains("eof"));
    ConnError { text, lost, cancelled }
}

pub type Res<T> = Result<T, ConnError>;

/// Offene Verbindung.
pub enum Conn {
    Ftp(Box<ftp::Session>),
    Sftp { rt: tokio::runtime::Runtime, conn: SshConnection, f: SftpFiles },
}

impl Conn {
    /// Verbinden. Unbekannte Host-Schlüssel und Zertifikate werden über die Karte erfragt (`shared`).
    pub fn open(ep: &Endpoint, shared: &Arc<Shared>, known: &KnownHosts) -> Res<Conn> {
        Self::open_until(ep, shared, known, &shared.closing)
    }

    pub(super) fn open_until(ep: &Endpoint, shared: &Arc<Shared>, known: &KnownHosts, stop: &std::sync::atomic::AtomicBool) -> Res<Conn> {
        let r = match ep.opts.scheme {
            FilesScheme::Ftp => open_ftp(ep, shared, &known.store()),
            FilesScheme::Sftp => open_sftp(ep, shared, known, stop),
        };
        // Jeder Fehlschlag steht im Protokoll (auch nach angenommenem Zertifikat oder Schlüssel).
        if let Err(e) = &r {
            shared.log(LogKind::Fehler, &e.text);
        }
        r
    }

    pub fn home(&mut self) -> Res<String> {
        match self {
            Conn::Ftp(s) => s.pwd().map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.home()).map_err(from_ssh),
        }
    }

    pub fn list(&mut self, dir: &str) -> Res<Vec<Entry>> {
        match self {
            Conn::Ftp(s) => s.list(dir).map(|v| v.into_iter().map(Entry::from).collect()).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.list(dir)).map(|v| v.into_iter().map(Entry::from).collect()).map_err(from_ssh),
        }
    }

    pub fn stat(&mut self, path: &str) -> Res<Option<Entry>> {
        match self {
            Conn::Ftp(s) => s.stat(path).map(|o| o.map(Entry::from)).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.stat(path)).map(|o| o.map(Entry::from)).map_err(from_ssh),
        }
    }

    /// Genaue Änderungszeit (FTP: MDTM; die Liste nennt bei älteren Dateien nur den Tag).
    pub fn mtime(&mut self, path: &str, listed: u64) -> u64 {
        match self {
            Conn::Ftp(s) => s.mtime(path).unwrap_or(listed),
            Conn::Sftp { .. } => listed,
        }
    }

    pub fn mkdir(&mut self, path: &str) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.mkdir(path).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.mkdir(path)).map_err(from_ssh),
        }
    }

    pub fn rmdir(&mut self, path: &str) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.rmdir(path).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.rmdir(path)).map_err(from_ssh),
        }
    }

    pub fn remove(&mut self, path: &str) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.remove(path).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.remove(path)).map_err(from_ssh),
        }
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.rename(from, to).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.rename(from, to)).map_err(from_ssh),
        }
    }

    pub fn chmod(&mut self, path: &str, mode: u32) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.chmod(path, mode).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.chmod(path, mode)).map_err(from_ssh),
        }
    }

    /// Änderungszeit setzen; `false`, wenn der Server es nicht kann.
    pub fn set_mtime(&mut self, path: &str, mtime: u64) -> bool {
        match self {
            Conn::Ftp(s) => s.set_mtime(path, mtime),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.set_mtime(path, mtime)).is_ok(),
        }
    }

    pub fn create_empty(&mut self, path: &str) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.create_empty(path).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.create_empty(path)).map_err(from_ssh),
        }
    }

    pub fn get(&mut self, remote: &str, local: &Path, offset: u64, progress: &mut (dyn FnMut(u64) -> bool + Send)) -> Res<u64> {
        match self {
            Conn::Ftp(s) => s.get(remote, local, offset, progress).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.get(remote, local, offset, progress)).map_err(from_ssh),
        }
    }

    pub fn put(&mut self, local: &Path, remote: &str, offset: u64, progress: &mut (dyn FnMut(u64) -> bool + Send)) -> Res<u64> {
        match self {
            Conn::Ftp(s) => s.put(local, remote, offset, progress).map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.put(local, remote, offset, progress)).map_err(from_ssh),
        }
    }

    /// Verbindung wach halten (FTP: NOOP).
    pub fn keepalive(&mut self) -> Res<()> {
        match self {
            Conn::Ftp(s) => s.noop().map_err(from_ftp),
            Conn::Sftp { rt, f, .. } => rt.block_on(f.keepalive()).map_err(from_ssh),
        }
    }

    pub fn close(self) {
        match self {
            Conn::Ftp(s) => s.quit(),
            Conn::Sftp { rt, conn, f } => {
                rt.block_on(f.close());
                rt.block_on(conn.disconnect());
            }
        }
    }
}

fn ftp_options(ep: &Endpoint, accepted: Option<String>, accept_once: bool) -> ftp::Options {
    ftp::Options {
        host: ep.host.clone(),
        port: ep.port,
        user: if ep.opts.anonymous { String::new() } else { ep.user.clone() },
        password: if ep.opts.anonymous { String::new() } else { String::from_utf8_lossy(&ep.password).into_owned() },
        tls: match ep.opts.encryption {
            FtpEncryption::TlsIfAvailable => ftp::Tls::IfAvailable,
            FtpEncryption::TlsRequired => ftp::Tls::Required,
            FtpEncryption::Plain => ftp::Tls::Plain,
        },
        mode: match ep.opts.transfer_mode {
            TransferMode::Default => ftp::DataMode::Default,
            TransferMode::Active => ftp::DataMode::Active,
            TransferMode::Passive => ftp::DataMode::Passive,
        },
        charset: match ep.opts.charset {
            FilesCharset::Auto => ftp::Charset::Auto,
            FilesCharset::Utf8 => ftp::Charset::Utf8,
            FilesCharset::Custom => ftp::Charset::Named(ep.opts.charset_name.clone()),
        },
        accepted,
        accept_once,
        timeout: ep.connect_timeout.max(Duration::from_secs(10)),
    }
}

fn ftps_question(host: &str, port: u16, fingerprint: &str, previous: Option<&str>) -> Question {
    let key = format!("{host}:{port}");
    let changed = previous.is_some();
    let text = if changed {
        format!("Das Zertifikat von {key} hat sich geändert. Das kann auf einen Angriff hindeuten.")
    } else {
        format!("Das Zertifikat von {key} ist unbekannt. Prüfen Sie den Fingerabdruck, bevor Sie dem Server vertrauen.")
    };
    let detail = match previous {
        Some(old) => format!("SHA-256: {fingerprint}\nBisher: {old}"),
        None => format!("SHA-256: {fingerprint}"),
    };
    Question::security("cert", &text, &detail, host, port, rj_core::trust::X509, fingerprint, previous, changed)
}

fn confirm_ftps(host: &str, port: u16, fingerprint: &str, previous: Option<&str>,
                trust: &rj_core::trust::TrustStore, ask: impl FnOnce(Question) -> bool) -> bool {
    if !ask(ftps_question(host, port, fingerprint, previous)) {
        return false;
    }
    // Eine zwischenzeitlich geänderte Vertrauensliste nicht mit einer veralteten Antwort überschreiben.
    if trust.certificate(rj_core::TrustKind::Https, host, port).as_deref() != previous {
        return false;
    }
    if !trust.accept_certificate(rj_core::TrustKind::Https, host, port, fingerprint) {
        trust.note_once();
    }
    true
}

fn open_ftp(ep: &Endpoint, shared: &Arc<Shared>, trust: &rj_core::trust::TrustStore) -> Res<Conn> {
    let key = format!("{}:{}", ep.host, ep.port);
    let log = shared.log_sink();
    let accepted = trust.certificate(rj_core::TrustKind::Https, &ep.host, ep.port);
    match ftp::Session::connect(ftp_options(ep, accepted.clone(), false), log.clone()) {
        Ok(s) => Ok(Conn::Ftp(Box::new(s))),
        Err(rj_files::FilesError::Certificate { fingerprint }) => {
            crate::https_ticket::note_seen(&key, &fingerprint);
            // Die bestehende Ausnahme gilt nur für den gerade gesehenen Fingerabdruck.
            if accepted.is_some() && crate::keyerrors::accept() {
                crate::keyerrors::warn(crate::keyerrors::text("cert", &ep.host, ep.port, rj_core::trust::X509, &fingerprint, true));
                shared.log(LogKind::Fehler, &format!("Geändertes Zertifikat nur für diese Verbindung angenommen: {fingerprint}"));
                return ftp::Session::connect(ftp_options(ep, Some(fingerprint), false), log).map(|s| Conn::Ftp(Box::new(s))).map_err(from_ftp);
            }
            let ok = confirm_ftps(&ep.host, ep.port, &fingerprint, accepted.as_deref(), trust, |q| {
                shared.ask(q).is_some_and(|a| a.accept) && !shared.closing.load(std::sync::atomic::Ordering::Acquire)
            });
            if !ok {
                return Err(ConnError { text: "Zertifikat nicht angenommen".into(), lost: false, cancelled: false });
            }
            shared.log(LogKind::Status, &format!("Zertifikat angenommen: {fingerprint}"));
            ftp::Session::connect(ftp_options(ep, Some(fingerprint), false), log).map(|s| Conn::Ftp(Box::new(s))).map_err(from_ftp)
        }
        Err(rj_files::FilesError::Login(m)) if ep.opts.anonymous && ep.opts.encryption != FtpEncryption::Plain => Err(ConnError {
            text: format!("Anmeldung abgelehnt: {m}. Viele Server erlauben anonyme Anmeldungen nur unverschlüsselt (Verschlüsselung: „Nur einfaches FTP verwenden“)."),
            lost: false,
            cancelled: false,
        }),
        Err(e) => Err(from_ftp(e)),
    }
}

fn open_sftp(ep: &Endpoint, shared: &Arc<Shared>, known: &KnownHosts, stop: &std::sync::atomic::AtomicBool) -> Res<Conn> {
    use crate::overview::remote::until_lock;
    let cancelled = |text| ConnError { text, lost: false, cancelled: true };
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().map_err(|e| ConnError { text: e.to_string(), lost: false, cancelled: false })?;
    let (ask, mut q) = tokio::sync::mpsc::unbounded_channel::<(rj_ssh::known_hosts::HostKeyQuestion, tokio::sync::oneshot::Sender<HostKeyAnswer>)>();
    let sh = shared.clone();
    let store = known.store();
    rt.spawn(async move {
        while let Some((question, reply)) = q.recv().await {
            let (sh, store) = (sh.clone(), store.clone());
            let answer = tokio::task::spawn_blocking(move || {
                if question.status == HostKeyStatus::Unknown {
                    let qq = Question::security("hostkey", &question.text(), &question.detail(), &question.host, question.port, &question.algorithm, &question.fingerprint, None, false);
                    match sh.ask(qq) {
                        Some(a) if a.accept => {
                            if !store.writable() {
                                store.note_once();
                            }
                            sh.log(LogKind::Status, &format!("Server-Schlüssel angenommen: {} {}", question.algorithm, question.fingerprint));
                            HostKeyAnswer::Accept
                        }
                        _ => HostKeyAnswer::Reject,
                    }
                } else if crate::keyerrors::accept() {
                    crate::keyerrors::warn(crate::keyerrors::text("hostkey", &question.host, question.port, &question.algorithm, &question.fingerprint, true));
                    sh.log(LogKind::Fehler, &format!("Geänderter Server-Schlüssel nur für diese Verbindung angenommen: {} {}", question.algorithm, question.fingerprint));
                    HostKeyAnswer::AcceptOnce
                } else {
                    // Geänderter Schlüssel blockiert wie bei SSH-Zielen.
                    let t = question.text();
                    sh.log(LogKind::Fehler, &t);
                    sh.push_notice(&format!("{t} Verbindung abgelehnt."));
                    HostKeyAnswer::Reject
                }
            })
            .await
            .unwrap_or(HostKeyAnswer::Reject);
            let _ = reply.send(answer);
        }
    });
    let pw = rj_core::Secret::from_bytes(ep.password.to_vec());
    let mut auth = Vec::new();
    if let Some(k) = &ep.key {
        auth.push(Auth::Key { pem: rj_core::Secret::from_bytes(k.to_vec()), passphrase: None });
    }
    auth.push(Auth::Password(pw.clone()));
    auth.push(Auth::KeyboardInteractive(pw));
    let params = SshParams { host: ep.host.clone(), port: ep.port, user: ep.user.clone(), auth, connect_timeout: ep.connect_timeout, keepalive: ep.keepalive, legacy: ep.legacy };
    shared.log(LogKind::Status, &format!("Verbinde mit {}:{} …", ep.host, ep.port));
    let conn = rt.block_on(until_lock(stop, SshConnection::connect(&params, known.clone(), ask))).map_err(cancelled)?.map_err(|e| ConnError { text: e.to_string(), lost: false, cancelled: false })?;
    shared.log(LogKind::Status, &format!("Angemeldet als {}", ep.user));
    shared.log(LogKind::Befehl, "sftp (Subsystem)");
    let f = rt.block_on(until_lock(stop, conn.sftp_files())).map_err(cancelled)?.map_err(|e| ConnError { text: e.to_string(), lost: false, cancelled: false })?;
    shared.log(LogKind::Status, "SFTP-Sitzung bereit");
    Ok(Conn::Sftp { rt, conn, f })
}

#[cfg(test)]
mod certificate_tests {
    use super::*;

    #[test]
    fn ftps_question_identifies_certificate_and_shows_both_fingerprints() {
        for old in [None, Some("old")] {
            let q = ftps_question("example.org", 21, "new", old);
            assert_eq!(q.kind, "cert");
            assert_eq!(q.data["key_type"], "X.509");
            assert_eq!(q.data["changed"], old.is_some());
            assert_eq!(q.data["previous"].as_str(), old);
            assert_eq!(q.data["fingerprint"], "new");
            assert!(q.data["detail"].as_str().unwrap().contains("SHA-256: new"));
        }
    }

    #[test]
    fn ftps_replace_only_after_explicit_confirmation() {
        let trust = rj_core::trust::TrustStore::with(Vec::new());
        let kind = rj_core::TrustKind::Https;
        let host = "example.org";
        assert!(trust.accept_certificate(kind, host, 21, "old"));
        assert!(!confirm_ftps(host, 21, "new", Some("old"), &trust, |_| false));
        assert_eq!(trust.certificate(kind, host, 21).as_deref(), Some("old"));
        assert!(confirm_ftps(host, 21, "new", Some("old"), &trust, |_| true));
        assert!(!confirm_ftps(host, 21, "other", Some("old"), &trust, |_| true));
        assert_eq!(trust.certificate(kind, host, 21).as_deref(), Some("new"));
    }
}

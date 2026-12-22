//! SSH-Verbindung: Anmeldung, Host-Schlüssel-Prüfung, interaktive Shell.

use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use rj_core::Secret;
use tokio::sync::{mpsc, oneshot};

use crate::known_hosts::{fingerprint, HostKeyQuestion, HostKeyStatus, KnownHosts};

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    #[error("Verbindung zu {0} fehlgeschlagen: {1}")]
    Connect(String, String),
    #[error("Zeitüberschreitung beim Verbindungsaufbau")]
    Timeout,
    #[error("Host-Schlüssel abgelehnt")]
    HostKeyRejected,
    #[error("Anmeldung fehlgeschlagen (versucht: {0})")]
    AuthFailed(String),
    #[error("Schlüssel nicht lesbar: {0}")]
    BadKey(String),
    #[error("Kennwort ist kein gültiges UTF-8")]
    PasswordEncoding,
    #[error("SSH: {0}")]
    Protocol(#[from] russh::Error),
    #[error("Kanal geschlossen")]
    Closed,
    #[error("SFTP: {0}")]
    Sftp(String),
}

/// Eintrag einer SFTP-Verzeichnisliste (`sftp_list`): Pfad relativ zum Startpfad, Name, Verzeichnis ja/nein,
/// Größe in Bytes und Änderungszeit (Sekunden seit 1970), soweit der Server sie liefert.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SftpEntry {
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: u64,
}

/// Anmeldeverfahren in der Reihenfolge der Versuche.
#[derive(Clone)]
pub enum Auth {
    Password(Secret),
    /// Privater Schlüssel im OpenSSH-Format (Ed25519, RSA, ECDSA), optional mit Passphrase.
    Key { pem: Secret, passphrase: Option<Secret> },
    /// Tastatur-interaktiv; jede Abfrage ohne Echo wird mit dem Kennwort beantwortet.
    KeyboardInteractive(Secret),
}

impl Auth {
    fn name(&self) -> &'static str {
        match self {
            Auth::Password(_) => "Kennwort",
            Auth::Key { .. } => "Schlüssel",
            Auth::KeyboardInteractive(_) => "tastatur-interaktiv",
        }
    }
}

/// Rückfrage mit Antwortkanal.
pub type HostKeyAsk = mpsc::UnboundedSender<(HostKeyQuestion, oneshot::Sender<HostKeyAnswer>)>;

/// Antwort auf eine Rückfrage zum Host-Schlüssel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyAnswer {
    Reject,
    /// Annehmen und in `known_hosts` merken.
    Accept,
    /// Nur für diese Verbindung annehmen; `known_hosts` bleibt unverändert.
    AcceptOnce,
}

impl From<bool> for HostKeyAnswer {
    fn from(accept: bool) -> Self {
        if accept {
            HostKeyAnswer::Accept
        } else {
            HostKeyAnswer::Reject
        }
    }
}

/// Verbindungsparameter.
#[derive(Clone)]
pub struct SshParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Vec<Auth>,
    pub connect_timeout: Duration,
    pub keepalive: Duration,
    /// Ältere, unsichere Verfahren zusätzlich anbieten (SHA-1-Schlüsselaustausch, CBC, HMAC-SHA1, DSA).
    pub legacy: bool,
}

struct Handler {
    host: String,
    port: u16,
    known: KnownHosts,
    ask: HostKeyAsk,
    server_key: Option<PublicKey>,
    /// Zeit, die der Benutzer für Rückfragen gebraucht hat; sie zählt nicht
    /// zum Zeitlimit des Verbindungsaufbaus.
    asking: Arc<std::sync::Mutex<AskClock>>,
}

#[derive(Debug, Default)]
struct AskClock {
    since: Option<std::time::Instant>,
    spent: Duration,
}

impl client::Handler for Handler {
    type Error = SshError;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => PublicKey::from(c.public_key().clone()),
        };
        self.server_key = Some(key.clone());
        let status = self.known.check(&self.host, self.port, &key);
        if status == HostKeyStatus::Known {
            return Ok(true);
        }
        let q = HostKeyQuestion {
            host: self.host.clone(),
            port: self.port,
            algorithm: key.algorithm().to_string(),
            fingerprint: fingerprint(&key),
            status,
            key: key.to_openssh().unwrap_or_default(),
        };
        let (tx, rx) = oneshot::channel();
        if self.ask.send((q, tx)).is_err() {
            return Ok(false);
        }
        self.asking.lock().unwrap_or_else(|e| e.into_inner()).since = Some(std::time::Instant::now());
        let answer = rx.await.unwrap_or(HostKeyAnswer::Reject);
        {
            let mut c = self.asking.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = c.since.take() {
                c.spent += t.elapsed();
            }
        }
        if answer == HostKeyAnswer::Accept {
            self.known
                .remember(&self.host, self.port, &key)
                .map_err(|e| SshError::Connect(self.host.clone(), format!("Host-Schlüssel nicht speicherbar: {e}")))?;
        }
        Ok(answer != HostKeyAnswer::Reject)
    }
}

/// Holt nur den Host-Schlüssel des Servers: Handshake bis zur Schlüsselprüfung, dann Abbruch.
/// Es findet keine Anmeldung statt (kein Kontosperren-Risiko); `known_hosts` bleibt unverändert.
pub async fn probe_host_key(host: &str, port: u16, timeout: Duration, legacy: bool) -> Result<PublicKey, SshError> {
    probe_with(host, port, timeout, preferred(legacy)).await
}

/// Host-Schlüssel des Servers je Schlüsselart (Ed25519, ECDSA, RSA): je Art ein Handshake wie [`probe_host_key`], ohne
/// Anmeldung. Arten, die der Server nicht anbietet, fehlen; ist er nicht erreichbar, endet die Abfrage sofort.
pub async fn probe_host_keys(host: &str, port: u16, timeout: Duration) -> Result<Vec<PublicKey>, SshError> {
    use russh::keys::{Algorithm, EcdsaCurve, HashAlg};
    let ecdsa = |curve| vec![Algorithm::Ecdsa { curve }];
    let kinds = [
        vec![Algorithm::Ed25519],
        ecdsa(EcdsaCurve::NistP256),
        ecdsa(EcdsaCurve::NistP384),
        ecdsa(EcdsaCurve::NistP521),
        vec![Algorithm::Rsa { hash: Some(HashAlg::Sha512) }, Algorithm::Rsa { hash: Some(HashAlg::Sha256) }, Algorithm::Rsa { hash: None }],
    ];
    let mut found: Vec<PublicKey> = Vec::new();
    let mut last = None;
    for kind in kinds {
        let wanted = russh::Preferred { key: kind.into(), ..preferred(false) };
        match probe_with(host, port, timeout, wanted).await {
            Ok(k) if !found.iter().any(|f| f.key_data() == k.key_data()) => found.push(k),
            Ok(_) => {}
            Err(e @ (SshError::Connect(..) | SshError::Timeout)) => return Err(e),
            Err(e) => last = Some(e),
        }
    }
    match last {
        Some(e) if found.is_empty() => Err(e),
        _ => Ok(found),
    }
}

async fn probe_with(host: &str, port: u16, timeout: Duration, preferred: russh::Preferred) -> Result<PublicKey, SshError> {
    struct Probe(Option<oneshot::Sender<PublicKey>>);
    impl client::Handler for Probe {
        type Error = SshError;
        async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
            let key = match key {
                PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
                PublicKeyOrCertificate::Certificate(c) => PublicKey::from(c.public_key().clone()),
            };
            if let Some(tx) = self.0.take() {
                let _ = tx.send(key);
            }
            // Ablehnen beendet den Handshake vor jeder Anmeldung.
            Ok(false)
        }
    }
    let stream = tokio::time::timeout(timeout, tokio::net::TcpStream::connect((host, port)))
        .await
        .map_err(|_| SshError::Timeout)?
        .map_err(|e| SshError::Connect(format!("{host}:{port}"), e.to_string()))?;
    let config = Arc::new(client::Config { inactivity_timeout: Some(timeout), preferred, ..Default::default() });
    let (tx, mut rx) = oneshot::channel();
    let outcome = tokio::time::timeout(timeout, client::connect_stream(config, stream, Probe(Some(tx)))).await;
    match rx.try_recv() {
        Ok(key) => Ok(key),
        Err(_) => Err(match outcome {
            Err(_) => SshError::Timeout,
            Ok(Err(e)) => e,
            Ok(Ok(_)) => SshError::Closed,
        }),
    }
}

impl From<russh::keys::Error> for SshError {
    fn from(e: russh::keys::Error) -> Self {
        SshError::BadKey(e.to_string())
    }
}

/// Angemeldete SSH-Verbindung.
pub struct SshConnection {
    handle: Handle<Handler>,
}

fn pw_str(s: &Secret) -> Result<String, SshError> {
    // RFC 4252: Kennwörter werden als UTF-8 übertragen; byte-genau, ohne Normalisierung.
    s.as_str().map(str::to_string).ok_or(SshError::PasswordEncoding)
}

/// Verfahren, die wir anbieten: die Standardliste, dazu `ecdh-sha2-nistp256/384/521` (kein Mangel,
/// aber manche Geräte können nur diese). Mit `legacy` zusätzlich ältere Verfahren, ganz hinten; außerdem kommt
/// ECDH dann vor alle DH-Verfahren und der Gruppenaustausch (`diffie-hellman-group-exchange-*`) ans Ende: Manche
/// Geräte (z. B. ältere Switches) schicken beim Gruppenaustausch eine Gruppe, die die Bibliothek
/// ablehnt („Key exchange init failed“), während ECDH mit ihnen funktioniert.
/// Zugelassene Stufe älterer Verfahren (Einstellungen → Sicherheit → Cipher-Suites): 0 keine, 1 ältere,
/// 2 auch sehr alte (3DES, Diffie-Hellman-Gruppe 1). Gilt für den ganzen Prozess; Vorgabe 0.
static LEGACY_ALLOWED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Stufe älterer Verfahren für diesen Prozess setzen (Oberfläche beim Start und bei Änderung, Worker beim Start).
pub fn set_legacy_allowed(level: u8) {
    LEGACY_ALLOWED.store(level.min(2), std::sync::atomic::Ordering::Relaxed);
}

/// Zugelassene Stufe älterer Verfahren (0–2).
pub fn legacy_allowed() -> u8 {
    LEGACY_ALLOWED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Hinweis, wenn der Schlüsselaustausch mit den angebotenen Verfahren scheitert.
pub const LEGACY_HINT: &str = "Das Gerät kann womöglich nur ältere, unsichere Verfahren. Prüfe zuerst, ob neuere Firmware verfügbar ist; sonst unter Einstellungen → Sicherheit → Cipher-Suites ältere Verfahren zulassen.";

/// Scheiterte der Schlüsselaustausch, weil es keine gemeinsamen Verfahren gab?
pub fn is_kex_failure(text: &str) -> bool {
    text.contains("Key exchange init failed") || text.contains("No common")
}

fn preferred(legacy: bool) -> russh::Preferred {
    preferred_with(legacy, legacy_allowed())
}

/// Wie `preferred`, mit ausdrücklicher Stufe: Ältere Verfahren kommen nur hinzu, wenn das Ziel sie wünscht
/// (`legacy`) und die Einstellung sie zulässt (`level`); die Rangfolge (ECDH vor DH) ändert sich schon beim Wunsch.
fn preferred_with(legacy: bool, level: u8) -> russh::Preferred {
    use russh::{cipher, kex, mac};
    let level = if legacy { level } else { 0 };
    fn add<T: Clone + PartialEq>(list: &mut Vec<T>, extra: impl IntoIterator<Item = T>) {
        for e in extra {
            if !list.contains(&e) {
                list.push(e);
            }
        }
    }
    let mut p = russh::Preferred::DEFAULT;
    let mut k = p.kex.to_vec();
    add(&mut k, [kex::ECDH_SHA2_NISTP256, kex::ECDH_SHA2_NISTP384, kex::ECDH_SHA2_NISTP521]);
    if legacy {
        if level >= 1 {
            add(&mut k, [kex::DH_GEX_SHA1, kex::DH_G14_SHA1]);
        }
        if level >= 2 {
            add(&mut k, [kex::DH_G1_SHA1]);
        }
        // Reihenfolge: hybride bzw. curve25519 wie bisher, dann ECDH, feste DH-Gruppen, Gruppenaustausch, group1.
        let rank = |n: &kex::Name| -> u8 {
            if [kex::ECDH_SHA2_NISTP256, kex::ECDH_SHA2_NISTP384, kex::ECDH_SHA2_NISTP521].contains(n) {
                1
            } else if [kex::DH_GEX_SHA256, kex::DH_GEX_SHA1].contains(n) {
                3
            } else if *n == kex::DH_G1_SHA1 {
                4
            } else if n.as_ref().starts_with("diffie-hellman") {
                2
            } else if n.as_ref().starts_with("ext-info") || n.as_ref().starts_with("kex-strict") {
                5
            } else {
                0
            }
        };
        k.sort_by_key(rank);
    }
    if legacy && level >= 1 {
        let mut c = p.cipher.to_vec();
        add(&mut c, [cipher::AES_128_CBC, cipher::AES_192_CBC, cipher::AES_256_CBC]);
        // Sehr alte Switches bieten nur noch 3DES an (nur Stufe 2).
        if level >= 2 {
            add(&mut c, [cipher::TRIPLE_DES_CBC]);
        }
        p.cipher = c.into();
        let mut m = p.mac.to_vec();
        add(&mut m, [mac::HMAC_SHA1, mac::HMAC_SHA1_ETM]);
        p.mac = m.into();
        let mut keys = p.key.to_vec();
        add(&mut keys, [russh::keys::Algorithm::Dsa]);
        p.key = keys.into();
    }
    p.kex = k.into();
    p
}

impl SshConnection {
    /// Baut die Verbindung über TCP auf und meldet an.
    pub async fn connect(params: &SshParams, known: KnownHosts, ask: HostKeyAsk) -> Result<Self, SshError> {
        let addr = (params.host.as_str(), params.port);
        let stream = tokio::time::timeout(params.connect_timeout, tokio::net::TcpStream::connect(addr))
            .await
            .map_err(|_| SshError::Timeout)?
            .map_err(|e| SshError::Connect(format!("{}:{}", params.host, params.port), e.to_string()))?;
        stream.set_nodelay(true).ok();
        Self::connect_stream(params, stream, known, ask).await
    }

    /// Baut die Verbindung über einen vorhandenen Datenstrom auf (z. B. Tunnel).
    pub async fn connect_stream<S>(params: &SshParams, stream: S, known: KnownHosts, ask: HostKeyAsk) -> Result<Self, SshError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let config = Arc::new(client::Config {
            keepalive_interval: Some(params.keepalive),
            keepalive_max: 3,
            inactivity_timeout: None,
            nodelay: true,
            preferred: preferred(params.legacy),
            ..Default::default()
        });
        let asking = Arc::new(std::sync::Mutex::new(AskClock::default()));
        let handler = Handler { host: params.host.clone(), port: params.port, known, ask, server_key: None, asking: asking.clone() };
        // Zeitlimit ohne die Zeit, in der eine Rückfrage beim Benutzer liegt;
        // die Frist für die Rückfrage setzt der Hauptprozess.
        let start = tokio::time::Instant::now();
        let connecting = client::connect_stream(config, stream, handler);
        tokio::pin!(connecting);
        let result = loop {
            let deadline = {
                let c = asking.lock().unwrap_or_else(|e| e.into_inner());
                let d = start + params.connect_timeout + c.spent;
                // Während einer Rückfrage nur selten nachsehen.
                if c.since.is_some() { d.max(tokio::time::Instant::now() + Duration::from_secs(1)) } else { d }
            };
            tokio::select! {
                r = &mut connecting => break r,
                _ = tokio::time::sleep_until(deadline) => {
                    let c = asking.lock().unwrap_or_else(|e| e.into_inner());
                    if c.since.is_none() && tokio::time::Instant::now() >= start + params.connect_timeout + c.spent {
                        return Err(SshError::Timeout);
                    }
                }
            }
        };
        let mut handle = result
            .map_err(|e| match e {
                SshError::Protocol(russh::Error::UnknownKey) => SshError::HostKeyRejected,
                other => other,
            })?;

        let mut tried = Vec::new();
        for auth in &params.auth {
            tried.push(auth.name());
            let ok = match auth {
                Auth::Password(pw) => handle.authenticate_password(&params.user, pw_str(pw)?).await?.success(),
                Auth::Key { pem, passphrase } => {
                    let text = pem.as_str().ok_or_else(|| SshError::BadKey("kein Text".into()))?;
                    let pass = passphrase.as_ref().map(pw_str).transpose()?;
                    let key: PrivateKey = russh::keys::decode_secret_key(text, pass.as_deref())?;
                    let hash = handle.best_supported_rsa_hash().await?.flatten();
                    handle
                        .authenticate_publickey(&params.user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                        .await?
                        .success()
                }
                Auth::KeyboardInteractive(pw) => {
                    let mut resp = handle.authenticate_keyboard_interactive_start(&params.user, None).await?;
                    let mut rounds = 0;
                    loop {
                        match resp {
                            KeyboardInteractiveAuthResponse::Success => break true,
                            KeyboardInteractiveAuthResponse::Failure { .. } => break false,
                            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                                rounds += 1;
                                if rounds > 5 {
                                    break false;
                                }
                                let answers = prompts
                                    .iter()
                                    .map(|p| if p.echo { Ok(params.user.clone()) } else { pw_str(pw) })
                                    .collect::<Result<Vec<_>, _>>()?;
                                resp = handle.authenticate_keyboard_interactive_respond(answers).await?;
                            }
                        }
                    }
                }
            };
            if ok {
                return Ok(SshConnection { handle });
            }
        }
        Err(SshError::AuthFailed(tried.join(", ")))
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Öffnet eine interaktive Shell mit Terminal.
    pub async fn open_shell(&self, term: &str, cols: u32, rows: u32) -> Result<Shell, SshError> {
        let ch = self.handle.channel_open_session().await?;
        ch.request_pty(true, term, cols, rows, 0, 0, &[]).await?;
        ch.request_shell(true).await?;
        let (mut read, write) = ch.split();
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            // Sauberes Ende: Die Gegenstelle schließt den Kanal (EOF/Close). Endet der Strom ohne das, ist die
            // Verbindung abgerissen.
            let mut clean = false;
            while let Some(msg) = read.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        if tx.send(ShellEvent::Data(data.to_vec())).is_err() {
                            return;
                        }
                    }
                    ChannelMsg::ExtendedData { data, .. } => {
                        let _ = tx.send(ShellEvent::Data(data.to_vec()));
                    }
                    ChannelMsg::ExitStatus { exit_status } => {
                        let _ = tx.send(ShellEvent::Exit(exit_status));
                    }
                    ChannelMsg::Eof | ChannelMsg::Close => {
                        clean = true;
                        break;
                    }
                    _ => {}
                }
            }
            let _ = tx.send(if clean { ShellEvent::Ended } else { ShellEvent::Closed });
        });
        Ok(Shell { write: Writer::Ssh(write), events: rx })
    }

    /// Führt einen Befehl ohne Terminal aus und sammelt Ausgabe und Rückgabewert.
    pub async fn exec(&self, command: &str) -> Result<(Vec<u8>, Vec<u8>, Option<u32>), SshError> {
        let mut ch = self.handle.channel_open_session().await?;
        ch.exec(true, command).await?;
        let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => out.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } => err.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok((out, err, code))
    }

    /// Kanal zu einem Ziel hinter dem Server (für Tunnel).
    pub async fn direct_tcpip(&self, host: &str, port: u16) -> Result<russh::ChannelStream<client::Msg>, SshError> {
        let ch = self.handle.channel_open_direct_tcpip(host, port as u32, "127.0.0.1", 0).await?;
        Ok(ch.into_stream())
    }

    /// SFTP-Sitzung über das Subsystem `sftp` der bestehenden Verbindung (keine Shell).
    pub(crate) async fn sftp_open(&self) -> Result<russh_sftp::client::SftpSession, SshError> {
        self.sftp_session().await
    }

    async fn sftp_session(&self) -> Result<russh_sftp::client::SftpSession, SshError> {
        let ch = self.handle.channel_open_session().await?;
        ch.request_subsystem(true, "sftp").await.map_err(|e| SshError::Sftp(format!("Subsystem nicht verfügbar: {e}")))?;
        russh_sftp::client::SftpSession::new(ch.into_stream()).await.map_err(|e| SshError::Sftp(e.to_string()))
    }

    /// Verzeichnis per SFTP lesen: `path` auf dem Server, Unterverzeichnisse bis `depth` Ebenen tief (0 = nur
    /// `path`). Einträge in Leserichtung, Verzeichnisse vor ihrem Inhalt, Namen sortiert; `.` und `..` fehlen.
    /// Symbolische Verknüpfungen werden nicht verfolgt.
    pub async fn sftp_list(&self, path: &str, depth: u32) -> Result<Vec<SftpEntry>, SshError> {
        let sftp = self.sftp_session().await?;
        let mut out = Vec::new();
        let mut queue: std::collections::VecDeque<(String, u32)> = std::collections::VecDeque::new();
        queue.push_back((path.to_string(), 0));
        while let Some((dir, level)) = queue.pop_front() {
            let mut entries: Vec<_> = sftp.read_dir(dir.as_str()).await.map_err(|e| SshError::Sftp(format!("{dir}: {e}")))?.collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let name = e.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let m = e.metadata();
                let full = if dir.ends_with('/') { format!("{dir}{name}") } else { format!("{dir}/{name}") };
                let rel = full.strip_prefix(path).map(|r| r.trim_start_matches('/').to_string()).unwrap_or_else(|| full.clone());
                let is_dir = m.is_dir();
                out.push(SftpEntry { path: rel, name, dir: is_dir, size: m.size.unwrap_or(0), mtime: m.mtime.map(u64::from).unwrap_or(0) });
                if is_dir && level < depth {
                    queue.push_back((full, level + 1));
                }
            }
        }
        let _ = sftp.close().await;
        Ok(out)
    }

    /// Datei per SFTP holen: `remote` auf dem Server nach `local` (wird überschrieben). Liefert die Anzahl Bytes.
    pub async fn sftp_get(&self, remote: &str, local: &std::path::Path) -> Result<u64, SshError> {
        let sftp = self.sftp_session().await?;
        let mut src = sftp.open(remote).await.map_err(|e| SshError::Sftp(format!("{remote}: {e}")))?;
        let mut dst = tokio::fs::File::create(local).await.map_err(|e| SshError::Sftp(format!("{}: {e}", local.display())))?;
        let n = tokio::io::copy(&mut src, &mut dst).await.map_err(|e| SshError::Sftp(format!("{remote}: {e}")))?;
        let _ = src.close().await;
        tokio::io::AsyncWriteExt::flush(&mut dst).await.map_err(|e| SshError::Sftp(e.to_string()))?;
        let _ = sftp.close().await;
        Ok(n)
    }

    /// Datei per SFTP ablegen: `local` nach `remote` auf dem Server (wird überschrieben). Liefert die Anzahl Bytes.
    pub async fn sftp_put(&self, local: &std::path::Path, remote: &str) -> Result<u64, SshError> {
        let sftp = self.sftp_session().await?;
        let mut src = tokio::fs::File::open(local).await.map_err(|e| SshError::Sftp(format!("{}: {e}", local.display())))?;
        let mut dst = sftp.create(remote).await.map_err(|e| SshError::Sftp(format!("{remote}: {e}")))?;
        let n = tokio::io::copy(&mut src, &mut dst).await.map_err(|e| SshError::Sftp(format!("{remote}: {e}")))?;
        tokio::io::AsyncWriteExt::shutdown(&mut dst).await.map_err(|e| SshError::Sftp(format!("{remote}: {e}")))?;
        let _ = dst.close().await;
        let _ = sftp.close().await;
        Ok(n)
    }

    /// Verzeichnis per SFTP anlegen (eine Ebene). Ab 0.1.90.
    pub async fn sftp_mkdir(&self, path: &str) -> Result<(), SshError> {
        let sftp = self.sftp_session().await?;
        let r = sftp.create_dir(path).await.map_err(|e| SshError::Sftp(format!("{path}: {e}")));
        let _ = sftp.close().await;
        r
    }

    pub async fn disconnect(&self) {
        let _ = self.handle.disconnect(Disconnect::ByApplication, "", "de").await;
    }
}

/// Ereignis einer Shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    Data(Vec<u8>),
    Exit(u32),
    /// Verbindung abgerissen (Lesefehler, Zeitüberschreitung, Gegenstelle weg).
    Closed,
    /// Die Gegenstelle hat die Sitzung sauber beendet (z. B. exit, logout): gewolltes Ende.
    Ended,
}

/// Befehle an eine Shell über einen einfachen Datenstrom (Telnet, siehe `crate::telnet`).
#[derive(Debug)]
pub enum StreamCmd {
    Data(Vec<u8>),
    Resize(u32, u32),
    Close,
}

enum Writer {
    Ssh(russh::ChannelWriteHalf<client::Msg>),
    Stream(mpsc::UnboundedSender<StreamCmd>),
}

/// Interaktive Shell (SSH-Kanal oder Telnet-Strom).
pub struct Shell {
    write: Writer,
    pub events: mpsc::UnboundedReceiver<ShellEvent>,
}

impl Shell {
    /// Shell über einen Datenstrom: Befehle gehen an `tx`, Ereignisse kommen über `events`.
    pub fn from_stream(tx: mpsc::UnboundedSender<StreamCmd>, events: mpsc::UnboundedReceiver<ShellEvent>) -> Shell {
        Shell { write: Writer::Stream(tx), events }
    }

    pub async fn write(&self, data: &[u8]) -> Result<(), SshError> {
        match &self.write {
            Writer::Ssh(w) => w.data_bytes(data.to_vec()).await.map_err(|_| SshError::Closed),
            Writer::Stream(tx) => tx.send(StreamCmd::Data(data.to_vec())).map_err(|_| SshError::Closed),
        }
    }

    pub async fn resize(&self, cols: u32, rows: u32) -> Result<(), SshError> {
        match &self.write {
            Writer::Ssh(w) => w.window_change(cols, rows, 0, 0).await.map_err(|_| SshError::Closed),
            Writer::Stream(tx) => tx.send(StreamCmd::Resize(cols, rows)).map_err(|_| SshError::Closed),
        }
    }

    pub async fn close(&self) {
        match &self.write {
            Writer::Ssh(w) => {
                let _ = w.eof().await;
                let _ = w.close().await;
            }
            Writer::Stream(tx) => {
                let _ = tx.send(StreamCmd::Close);
            }
        }
    }
}

/// Blockierender Zugriff auf eine Shell für die Makro-Engine. Darf nicht
/// innerhalb der Laufzeit aufgerufen werden (z. B. aus `spawn_blocking`).
pub struct BlockingShell<'a> {
    pub rt: tokio::runtime::Handle,
    pub shell: &'a mut Shell,
}

impl rj_tasks::macros::MacroIo for BlockingShell<'_> {
    fn send(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.rt.block_on(self.shell.write(data)).map_err(|e| std::io::Error::other(e.to_string()))
    }

    fn recv(&mut self, timeout: Duration) -> std::io::Result<Option<Vec<u8>>> {
        match self.rt.block_on(async { tokio::time::timeout(timeout, self.shell.events.recv()).await }) {
            Err(_) => Ok(None),
            Ok(Some(ShellEvent::Data(d))) => Ok(Some(d)),
            Ok(Some(ShellEvent::Exit(_))) => Ok(Some(Vec::new())),
            Ok(Some(ShellEvent::Closed | ShellEvent::Ended)) | Ok(None) => {
                Err(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "Verbindung beendet"))
            }
        }
    }
}

#[cfg(test)]
mod preferred_tests {
    use super::preferred_with;
    use russh::{cipher, kex};
    fn preferred(legacy: bool) -> russh::Preferred {
        preferred_with(legacy, 2)
    }

    #[test]
    fn weak_methods_only_with_the_allowed_level() {
        // Vorgabe (Stufe 0): auch mit Wunsch am Ziel keine schwachen Verfahren, nur die Rangfolge ändert sich.
        let off = preferred_with(true, 0);
        assert!(!off.kex.contains(&kex::DH_G14_SHA1) && !off.cipher.contains(&cipher::AES_128_CBC) && !off.mac.contains(&russh::mac::HMAC_SHA1));
        // Stufe 1: ältere, aber kein 3DES und keine Gruppe 1.
        let one = preferred_with(true, 1);
        assert!(one.kex.contains(&kex::DH_G14_SHA1) && one.cipher.contains(&cipher::AES_128_CBC));
        assert!(!one.cipher.contains(&cipher::TRIPLE_DES_CBC) && !one.kex.contains(&kex::DH_G1_SHA1));
        // Stufe 2: auch 3DES und Gruppe 1; ohne Wunsch am Ziel nie.
        let two = preferred_with(true, 2);
        assert!(two.cipher.contains(&cipher::TRIPLE_DES_CBC) && two.kex.contains(&kex::DH_G1_SHA1));
        assert!(!preferred_with(false, 2).cipher.contains(&cipher::AES_128_CBC));
    }

    #[test]
    fn ecdh_is_always_offered_and_weak_methods_only_on_request() {
        let p = preferred(false);
        assert!(p.kex.contains(&kex::ECDH_SHA2_NISTP256) && p.kex.contains(&kex::ECDH_SHA2_NISTP521));
        assert!(!p.kex.contains(&kex::DH_G14_SHA1) && !p.cipher.contains(&cipher::AES_128_CBC));
        let l = preferred(true);
        assert!(l.kex.contains(&kex::DH_G14_SHA1) && l.cipher.contains(&cipher::AES_128_CBC) && l.cipher.contains(&cipher::TRIPLE_DES_CBC));
        assert!(!p.cipher.contains(&cipher::TRIPLE_DES_CBC), "3DES nur im Rückfall");
        assert_eq!(l.kex.iter().position(|k| *k == kex::MLKEM768X25519_SHA256), p.kex.iter().position(|k| *k == kex::MLKEM768X25519_SHA256), "Reihenfolge der sicheren bleibt");
    }

    #[test]
    fn second_attempt_prefers_ecdh_over_group_exchange() {
        let pos = |l: &russh::Preferred, n: kex::Name| l.kex.iter().position(|k| *k == n).unwrap();
        // Erster Versuch unverändert: Gruppenaustausch vor ECDH (Standardliste der Bibliothek, ECDH angehängt).
        let p = preferred(false);
        assert!(pos(&p, kex::DH_GEX_SHA256) < pos(&p, kex::ECDH_SHA2_NISTP256));
        // Zweiter Versuch: curve25519 vor ECDH vor festen DH-Gruppen vor Gruppenaustausch vor group1.
        let l = preferred(true);
        assert!(pos(&l, kex::CURVE25519) < pos(&l, kex::ECDH_SHA2_NISTP256));
        assert!(pos(&l, kex::ECDH_SHA2_NISTP521) < pos(&l, kex::DH_G14_SHA256));
        assert!(pos(&l, kex::DH_G14_SHA1) < pos(&l, kex::DH_GEX_SHA256));
        assert!(pos(&l, kex::DH_GEX_SHA1) < pos(&l, kex::DH_G1_SHA1));
        assert!(pos(&l, kex::DH_G1_SHA1) < pos(&l, kex::EXTENSION_SUPPORT_AS_CLIENT));
        // Gegen die Liste eines älteren Switches: erstes gemeinsames Verfahren ist ecdh-sha2-nistp256.
        let server = ["ecdh-sha2-nistp256", "ecdh-sha2-nistp384", "ecdh-sha2-nistp521", "diffie-hellman-group-exchange-sha256", "diffie-hellman-group14-sha1"];
        assert_eq!(l.kex.iter().find(|k| server.contains(&k.as_ref())).map(|k| k.as_ref()), Some("ecdh-sha2-nistp256"));
    }
}

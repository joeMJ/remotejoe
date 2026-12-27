//! Dauerhafte FTP/FTPS-Verbindung für die Dateitransfer-Karte: Verzeichnisse, Anlegen, Umbenennen, Löschen,
//! Rechte (`SITE CHMOD`), Holen und Ablegen mit Fortsetzen, Fortschritt und Abbruch. Jeder Befehl wird über
//! [`Session::set_log`] gemeldet (Kennwörter nie), damit die Karte ihn im Protokoll zeigt.

use std::io::{Read, Seek, SeekFrom, Write};
use std::net::ToSocketAddrs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use suppaftp::list::File;
use suppaftp::rustls;
use suppaftp::types::{FileType, Mode};
use suppaftp::{FtpError, ImplFtpStream, RustlsConnector, RustlsFtpStream};

use crate::{fingerprint, FilesError, Pinned};

/// Verschlüsselung der Steuer- und Datenverbindung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tls {
    /// `AUTH TLS` versuchen; lehnt der Server ab, unverschlüsselt weiter (mit Protokollzeile).
    IfAvailable,
    /// `AUTH TLS` erforderlich.
    Required,
    /// Unverschlüsselt.
    Plain,
}

/// Übertragungsmodus der Datenverbindung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataMode {
    /// Passiv; scheitert die Datenverbindung, einmal aktiv.
    Default,
    Active,
    Passive,
}

/// Zeichensatz der Dateinamen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Charset {
    /// UTF-8, wenn der Server es meldet (`OPTS UTF8 ON`).
    Auto,
    /// Immer UTF-8.
    Utf8,
    /// Benannter Zeichensatz (z. B. `ISO-8859-15`, `windows-1252`, `Shift_JIS`).
    Named(String),
}

/// Art einer Protokollzeile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogKind {
    Status,
    Befehl,
    Antwort,
    Fehler,
}

/// Empfänger der Protokollzeilen.
pub type LogSink = Arc<dyn Fn(LogKind, &str) + Send + Sync>;

/// Zugang für eine dauerhafte Verbindung.
#[derive(Clone)]
pub struct Options {
    pub host: String,
    pub port: u16,
    /// Leer bei anonymer Anmeldung (dann `anonymous`).
    pub user: String,
    pub password: String,
    pub tls: Tls,
    pub mode: DataMode,
    pub charset: Charset,
    /// Angenommener Zertifikats-Fingerabdruck (SHA-256, `aa:bb:…`).
    pub accepted: Option<String>,
    /// Nicht angenommenes Zertifikat für diese Verbindung durchlassen.
    pub accept_once: bool,
    pub timeout: Duration,
}

/// Eintrag einer Verzeichnisliste mit allem, was die Karte zeigt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    /// Sekunden seit 1970 (0 = unbekannt).
    pub mtime: u64,
    /// Rechte als Zahl (z. B. 0o644), soweit bekannt.
    pub perms: Option<u32>,
    pub owner: String,
    pub group: String,
}

type Result<T> = std::result::Result<T, FilesError>;

/// Benannter Zeichensatz für die Steuerverbindung.
#[derive(Debug)]
struct NamedEncoding(&'static encoding_rs::Encoding);

impl suppaftp::Encoding for NamedEncoding {
    fn decode(&self, bytes: &[u8]) -> String {
        self.0.decode_without_bom_handling(bytes).0.into_owned()
    }
    fn encode(&self, text: &str) -> std::io::Result<Vec<u8>> {
        let (b, _, bad) = self.0.encode(text);
        if bad {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("„{text}“ lässt sich in {} nicht darstellen", self.0.name())));
        }
        Ok(b.into_owned())
    }
}

/// Prüft einen Zeichensatznamen; liefert den gültigen Namen (z. B. „ISO-8859-15“).
pub fn charset_name(label: &str) -> Option<&'static str> {
    encoding_rs::Encoding::for_label(label.trim().as_bytes()).map(|e| e.name())
}

/// Offene FTP-Verbindung.
pub struct Session {
    s: RustlsFtpStream,
    o: Options,
    log: LogSink,
    mlsd: bool,
    mfmt: bool,
    /// Tatsächlich verwendeter Modus (nach einem Wechsel bei „Standard“).
    mode: Mode,
    /// Verschlüsselt (TLS ausgehandelt).
    pub secure: bool,
}

fn proto(cmd: &str, e: FtpError) -> FilesError {
    FilesError::Protocol(format!("{cmd}: {}", short(&e)))
}

/// Fehlertext ohne Rauschen: bei Serverantworten Code und Text.
fn short(e: &FtpError) -> String {
    match e {
        FtpError::UnexpectedResponse(r) => resp_text(r),
        e => e.to_string(),
    }
}

/// Antwort als Text; der Text beginnt meist schon mit dem Code („550 Permission denied.“).
fn resp_text(r: &suppaftp::types::Response) -> String {
    let body = String::from_utf8_lossy(&r.body).trim().to_string();
    let code = r.status.code().to_string();
    if body.starts_with(&code) {
        body
    } else {
        format!("{code} {body}")
    }
}

/// Datenverbindung gescheitert (Anlass für den Wechsel auf aktiv bei „Standard“)?
fn data_failed(e: &FtpError) -> bool {
    match e {
        FtpError::ConnectionError(_) => true,
        FtpError::UnexpectedResponse(r) => matches!(r.status.code(), 425 | 426),
        _ => false,
    }
}

impl Session {
    /// Verbindung aufbauen, verschlüsseln (je nach `tls`), anmelden, Binärmodus, Zeichensatz.
    pub fn connect(o: Options, log: LogSink) -> Result<Session> {
        match Self::connect_with(o.clone(), log.clone(), o.tls != Tls::Plain) {
            Err(FilesError::TlsRefused(m)) if o.tls == Tls::IfAvailable => {
                log(LogKind::Status, &format!("Server bietet kein TLS an ({m}); Verbindung wird unverschlüsselt aufgebaut"));
                Self::connect_with(o, log, false)
            }
            Err(FilesError::TlsRefused(m)) => Err(FilesError::Connect(format!("{}:{}", o.host, o.port), format!("TLS erforderlich, Server lehnt ab: {m}"))),
            r => r,
        }
    }

    fn connect_with(o: Options, log: LogSink, tls: bool) -> Result<Session> {
        let where_ = format!("{}:{}", o.host, o.port);
        log(LogKind::Status, &format!("Verbinde mit {where_} …"));
        let addr = (o.host.as_str(), o.port).to_socket_addrs().map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?.next().ok_or_else(|| FilesError::Connect(where_.clone(), "Adresse nicht auflösbar".into()))?;
        let tcp = rj_core::check_io::connect_timeout(&addr, o.timeout).map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?;
        tcp.set_read_timeout(Some(o.timeout))?;
        tcp.set_write_timeout(Some(o.timeout))?;
        // Frist für eingehende Datenverbindungen im Aktiv-Modus; der Modus selbst wird nach der Anmeldung gesetzt.
        let mut s: RustlsFtpStream = ImplFtpStream::connect_with_stream(tcp).map_err(|e| FilesError::Connect(where_.clone(), e.to_string()))?.active_mode(o.timeout);
        s.set_mode(Mode::Passive);
        if let Some(w) = s.get_welcome_msg() {
            log(LogKind::Antwort, w.trim());
        }
        let mut secure = false;
        if tls {
            log(LogKind::Befehl, "AUTH TLS");
            let seen: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let verifier = Arc::new(Pinned { provider: provider.clone(), accepted: o.accepted.clone(), accept_once: o.accept_once, seen: seen.clone() });
            let config = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| FilesError::Protocol(e.to_string()))?.dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth();
            s = match s.into_secure(RustlsConnector::from(Arc::new(config)), &o.host) {
                Ok(s) => s,
                Err(e) => {
                    if let Some(fp) = seen.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        if o.accepted.as_deref() != Some(fp.as_str()) && !o.accept_once {
                            return Err(FilesError::Certificate { fingerprint: fp });
                        }
                    }
                    return match e {
                        // Server kennt AUTH TLS nicht (500/502/504/530 …): bei „wenn verfügbar“ unverschlüsselt weiter.
                        FtpError::UnexpectedResponse(r) => Err(FilesError::TlsRefused(resp_text(&r))),
                        e => Err(FilesError::Connect(where_, format!("TLS: {e}"))),
                    };
                }
            };
            secure = true;
            log(LogKind::Status, "TLS-Verbindung hergestellt");
        }
        // Bei einer Prüfung auch die passive Datenverbindung des Verzeichnisabrufs beenden.
        if rj_core::check_io::in_check() {
            let timeout = o.timeout;
            s = s.passive_stream_builder(move |addr| {
                rj_core::check_io::connect_timeout(&addr, timeout).map_err(FtpError::ConnectionError)
            });
        }
        let anonymous = o.user.trim().is_empty();
        let (user, pass) = if anonymous { ("anonymous", "anonymous@") } else { (o.user.as_str(), o.password.as_str()) };
        log(LogKind::Befehl, &format!("USER {user}"));
        log(LogKind::Befehl, "PASS ****");
        s.login(user, pass).map_err(|e| match e {
            FtpError::UnexpectedResponse(r) => FilesError::Login(String::from_utf8_lossy(&r.body).trim().to_string()),
            e => FilesError::Login(e.to_string()),
        })?;
        log(LogKind::Status, "Angemeldet");
        let feat = s.feat().unwrap_or_default();
        let mlsd = feat.contains_key("MLST") || feat.contains_key("MLSD");
        let mfmt = feat.contains_key("MFMT");
        match &o.charset {
            Charset::Auto if feat.contains_key("UTF8") => {
                log(LogKind::Befehl, "OPTS UTF8 ON");
                let _ = s.opts("UTF8", Some("ON"));
            }
            Charset::Auto => {}
            Charset::Utf8 => {
                log(LogKind::Befehl, "OPTS UTF8 ON");
                if let Err(e) = s.opts("UTF8", Some("ON")) {
                    log(LogKind::Antwort, &short(&e));
                }
            }
            Charset::Named(n) => match encoding_rs::Encoding::for_label(n.trim().as_bytes()) {
                Some(enc) => {
                    log(LogKind::Status, &format!("Zeichensatz der Dateinamen: {}", enc.name()));
                    s.set_encoding(NamedEncoding(enc));
                }
                None => return Err(FilesError::Protocol(format!("Unbekannter Zeichensatz „{n}“"))),
            },
        }
        log(LogKind::Befehl, "TYPE I");
        s.transfer_type(FileType::Binary).map_err(|e| proto("TYPE I", e))?;
        let mode = match o.mode {
            DataMode::Active => Mode::Active,
            _ => Mode::Passive,
        };
        let mut session = Session { s, o, log, mlsd, mfmt, mode, secure };
        session.apply_mode();
        Ok(session)
    }

    /// Aktiv: eigener Lauschport je Datenverbindung (die Firewall muss eingehende Verbindungen zulassen).
    fn apply_mode(&mut self) {
        self.s.set_mode(self.mode);
    }

    fn log(&self, k: LogKind, t: &str) {
        (self.log)(k, t)
    }

    /// Bei „Standard“: nach gescheiterter Datenverbindung einmal auf aktiv wechseln und erneut versuchen.
    fn with_data<T>(&mut self, cmd: &str, mut f: impl FnMut(&mut RustlsFtpStream) -> std::result::Result<T, FtpError>) -> Result<T> {
        self.log(LogKind::Befehl, cmd);
        match f(&mut self.s) {
            Err(e) if self.o.mode == DataMode::Default && self.mode == Mode::Passive && data_failed(&e) => {
                self.log(LogKind::Fehler, &format!("Passive Datenverbindung gescheitert ({}); wechsle auf aktiv", short(&e)));
                self.mode = Mode::Active;
                self.apply_mode();
                f(&mut self.s).map_err(|e| proto(cmd, e))
            }
            r => r.map_err(|e| proto(cmd, e)),
        }
    }

    fn simple(&mut self, cmd: String, f: impl FnOnce(&mut RustlsFtpStream) -> std::result::Result<(), FtpError>) -> Result<()> {
        self.log(LogKind::Befehl, &cmd);
        f(&mut self.s).map_err(|e| {
            let e = proto(&cmd, e);
            self.log(LogKind::Fehler, &e.to_string());
            e
        })?;
        Ok(())
    }

    /// Aktuelles Verzeichnis (nach der Anmeldung das Startverzeichnis des Benutzers).
    pub fn pwd(&mut self) -> Result<String> {
        self.log(LogKind::Befehl, "PWD");
        let p = self.s.pwd().map_err(|e| proto("PWD", e))?;
        self.log(LogKind::Antwort, &format!("257 \"{p}\""));
        Ok(p)
    }

    /// Verzeichnis lesen (ohne `.` und `..`), sortiert: Verzeichnisse zuerst, dann nach Namen.
    pub fn list(&mut self, dir: &str) -> Result<Vec<Entry>> {
        let mlsd = self.mlsd;
        let cmd = if mlsd { format!("MLSD {dir}") } else { format!("LIST {dir}") };
        let lines = self.with_data(&cmd, |s| if mlsd { s.mlsd(Some(dir)) } else { s.list(Some(dir)) }).inspect_err(|e| self.log(LogKind::Fehler, &e.to_string()))?;
        let entries = parse_entries(&lines);
        self.log(LogKind::Status, &format!("Verzeichnisinhalt von „{dir}“ erfolgreich gelesen ({})", entries_text(entries.len())));
        Ok(entries)
    }

    /// Eintrag zu einem Pfad (über die Liste des Elternverzeichnisses); `None`, wenn er fehlt.
    pub fn stat(&mut self, path: &str) -> Result<Option<Entry>> {
        let (dir, name) = split(path);
        Ok(self.list(&dir)?.into_iter().find(|e| e.name == name))
    }

    /// Größe einer Datei (`SIZE`), `None`, wenn sie fehlt.
    pub fn size(&mut self, path: &str) -> Option<u64> {
        self.log(LogKind::Befehl, &format!("SIZE {path}"));
        match self.s.size(path) {
            Ok(n) => Some(n as u64),
            Err(e) => {
                self.log(LogKind::Antwort, &short(&e));
                None
            }
        }
    }

    /// Genaue Änderungszeit (`MDTM`); Listen älterer Dateien nennen oft nur den Tag.
    pub fn mtime(&mut self, path: &str) -> Option<u64> {
        self.log(LogKind::Befehl, &format!("MDTM {path}"));
        let t = self.s.mdtm(path).ok()?;
        let days = days_from_civil(i64::from(t.year()), t.month() as u32, t.day() as u32);
        u64::try_from(days * 86_400 + i64::from(t.hour()) * 3600 + i64::from(t.minute()) * 60 + i64::from(t.second())).ok()
    }

    pub fn mkdir(&mut self, path: &str) -> Result<()> {
        self.simple(format!("MKD {path}"), |s| s.mkdir(path))
    }

    pub fn rmdir(&mut self, path: &str) -> Result<()> {
        self.simple(format!("RMD {path}"), |s| s.rmdir(path))
    }

    pub fn remove(&mut self, path: &str) -> Result<()> {
        self.simple(format!("DELE {path}"), |s| s.rm(path))
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        self.simple(format!("RNFR {from} / RNTO {to}"), |s| s.rename(from, to))
    }

    /// Rechte setzen (`SITE CHMOD`); nicht jeder Server erlaubt das, die Antwort steht dann im Fehler.
    pub fn chmod(&mut self, path: &str, mode: u32) -> Result<()> {
        let cmd = format!("SITE CHMOD {:o} {path}", mode & 0o7777);
        self.log(LogKind::Befehl, &cmd);
        match self.s.site(format!("CHMOD {:o} {path}", mode & 0o7777)) {
            Ok(r) => {
                self.log(LogKind::Antwort, &resp_text(&r));
                Ok(())
            }
            Err(e) => {
                let e = proto(&cmd, e);
                self.log(LogKind::Fehler, &e.to_string());
                Err(e)
            }
        }
    }

    /// Änderungszeit setzen (`MFMT`, sonst `MDTM` mit Zeit); `false`, wenn der Server beides nicht kann.
    pub fn set_mtime(&mut self, path: &str, mtime: u64) -> bool {
        let t = fmt_time(mtime);
        let cmd = if self.mfmt { format!("MFMT {t} {path}") } else { format!("MDTM {t} {path}") };
        self.log(LogKind::Befehl, &cmd);
        let verb = if self.mfmt { "MFMT" } else { "MDTM" };
        match self.s.custom_command(format!("{verb} {t} {path}"), &[suppaftp::Status::File, suppaftp::Status::CommandOk, suppaftp::Status::RequestedFileActionOk]) {
            Ok(_) => true,
            Err(e) => {
                self.log(LogKind::Antwort, &short(&e));
                false
            }
        }
    }

    /// Leere Datei anlegen.
    pub fn create_empty(&mut self, path: &str) -> Result<()> {
        self.with_data(&format!("STOR {path}"), |s| s.put_file(path, &mut std::io::empty()).map(|_| ()))?;
        Ok(())
    }

    /// Steuerverbindung wach halten.
    pub fn noop(&mut self) -> Result<()> {
        self.s.noop().map_err(|e| proto("NOOP", e))
    }

    /// Datei holen ab `offset` (0 = ganz; sonst wird angehängt, `REST`). `progress` bekommt die übertragenen
    /// Bytes dieses Aufrufs; gibt es `false` zurück, wird abgebrochen (`ABOR`) und `FilesError::Cancelled` gemeldet.
    pub fn get(&mut self, remote: &str, local: &Path, offset: u64, progress: &mut dyn FnMut(u64) -> bool) -> Result<u64> {
        let mut f = if offset > 0 { std::fs::OpenOptions::new().append(true).open(local)? } else { std::fs::File::create(local)? };
        let cmd = if offset > 0 { format!("REST {offset} / RETR {remote}") } else { format!("RETR {remote}") };
        let mut stream = self.with_data(&cmd, |s| {
            if offset > 0 {
                s.resume_transfer(offset as usize)?;
            }
            s.retr_as_stream(remote)
        })?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut n = 0u64;
        loop {
            let k = match stream.read(&mut buf) {
                Ok(k) => k,
                Err(e) => {
                    drop(stream);
                    return Err(FilesError::Io(e));
                }
            };
            if k == 0 {
                break;
            }
            f.write_all(&buf[..k])?;
            n += k as u64;
            if !progress(n) {
                // Datenverbindung schließen und die Schlussantwort lesen (426, oder 226, wenn der Server schon fertig
                // war). ABOR brächte bei kleinen Dateien Antwort und Befehl durcheinander.
                let _ = stream.finish();
                self.log(LogKind::Status, "Übertragung abgebrochen");
                return Err(FilesError::Cancelled);
            }
        }
        f.flush()?;
        stream.finish().map_err(|e| proto(&cmd, e))?;
        self.log(LogKind::Status, &format!("Datei übertragen: {} Bytes", offset + n));
        Ok(n)
    }

    /// Datei ablegen ab `offset` (0 = neu; sonst `APPE` mit dem Rest der lokalen Datei).
    pub fn put(&mut self, local: &Path, remote: &str, offset: u64, progress: &mut dyn FnMut(u64) -> bool) -> Result<u64> {
        let mut f = std::fs::File::open(local)?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset))?;
        }
        let cmd = if offset > 0 { format!("APPE {remote}") } else { format!("STOR {remote}") };
        let mut stream = self.with_data(&cmd, |s| if offset > 0 { s.append_with_stream(remote) } else { s.put_with_stream(remote) })?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut n = 0u64;
        loop {
            let k = f.read(&mut buf)?;
            if k == 0 {
                break;
            }
            if let Err(e) = stream.write_all(&buf[..k]) {
                drop(stream);
                return Err(FilesError::Io(e));
            }
            n += k as u64;
            if !progress(n) {
                // Beim Ablegen genügt es, die Datenverbindung zu schließen: Der Server bestätigt die Teildatei
                // (226); ein ABOR danach brächte Antwort und Befehl durcheinander (225 „No transfer to ABOR“).
                let _ = stream.finish();
                self.log(LogKind::Status, "Übertragung abgebrochen");
                return Err(FilesError::Cancelled);
            }
        }
        stream.finish().map_err(|e| proto(&cmd, e))?;
        self.log(LogKind::Status, &format!("Datei übertragen: {} Bytes", offset + n));
        Ok(n)
    }

    /// Verbindung höflich beenden.
    pub fn quit(mut self) {
        self.log(LogKind::Befehl, "QUIT");
        let _ = self.s.quit();
    }

    /// Fingerabdruck eines DER-Zertifikats (Hilfsfunktion für Tests und Anzeigen).
    pub fn fingerprint_of(der: &[u8]) -> String {
        fingerprint(der)
    }
}

/// `YYYYMMDDHHMMSS` (UTC) für MFMT/MDTM.
fn fmt_time(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil(days as i64);
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Tage seit 1970 → Jahr, Monat, Tag (proleptischer Gregorianischer Kalender).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Jahr, Monat, Tag → Tage seit 1970 (Umkehrung von [`civil`]).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// „1 Eintrag“ bzw. „n Einträge“.
pub fn entries_text(n: usize) -> String {
    if n == 1 {
        "1 Eintrag".into()
    } else {
        format!("{n} Einträge")
    }
}

/// Pfad in Elternverzeichnis und Namen teilen.
pub fn split(path: &str) -> (String, String) {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        Some(0) => ("/".into(), p[1..].into()),
        Some(i) => (p[..i].into(), p[i + 1..].into()),
        None => (".".into(), p.into()),
    }
}

/// Besitzer und Gruppe aus einer Unix-Zeile von `LIST` (Felder 3 und 4).
fn owner_group(line: &str) -> (String, String) {
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() >= 9 && f[0].len() >= 10 && matches!(f[0].as_bytes()[0], b'-' | b'd' | b'l' | b'b' | b'c' | b'p' | b's') {
        (f[2].to_string(), f[3].to_string())
    } else {
        (String::new(), String::new())
    }
}

/// Rechte aus einer Unix-Zeile (`rwxr-xr-x`) bzw. aus `UNIX.mode=` einer MLSD-Zeile.
fn perms_of(line: &str) -> Option<u32> {
    if let Some(i) = line.to_ascii_lowercase().find("unix.mode=") {
        let v: String = line[i + 10..].chars().take_while(|c| c.is_ascii_digit()).collect();
        return u32::from_str_radix(&v, 8).ok();
    }
    let f = line.split_whitespace().next()?;
    let b = f.as_bytes();
    if b.len() < 10 || !matches!(b[0], b'-' | b'd' | b'l' | b'b' | b'c' | b'p' | b's') {
        return None;
    }
    let mut m = 0u32;
    for (i, c) in b[1..10].iter().enumerate() {
        let bit = 1 << (8 - i);
        match c {
            b'r' | b'w' | b'x' => m |= bit,
            b's' | b't' => m |= bit | if i == 2 { 0o4000 } else if i == 5 { 0o2000 } else { 0o1000 },
            b'S' | b'T' => m |= if i == 2 { 0o4000 } else if i == 5 { 0o2000 } else { 0o1000 },
            _ => {}
        }
    }
    Some(m)
}

/// Besitzer und Gruppe aus einer MLSD-Zeile (`UNIX.owner=`/`UNIX.ownername=` …).
fn mlsd_owner(line: &str) -> (String, String) {
    let facts = line.split(' ').next().unwrap_or_default();
    let mut owner = String::new();
    let mut group = String::new();
    for f in facts.split(';') {
        let Some((k, v)) = f.split_once('=') else { continue };
        match k.to_ascii_lowercase().as_str() {
            "unix.ownername" => owner = v.to_string(),
            "unix.owner" | "unix.uid" if owner.is_empty() => owner = v.to_string(),
            "unix.groupname" => group = v.to_string(),
            "unix.group" | "unix.gid" if group.is_empty() => group = v.to_string(),
            _ => {}
        }
    }
    (owner, group)
}

/// Zeilen einer Liste (MLSD oder LIST) in Einträge wandeln.
pub fn parse_entries(lines: &[String]) -> Vec<Entry> {
    let mut out: Vec<Entry> = lines
        .iter()
        .filter_map(|l| {
            let f = l.parse::<File>().ok()?;
            if f.name() == "." || f.name() == ".." {
                return None;
            }
            let is_mlsd = l.contains(';') && l.to_ascii_lowercase().contains("type=");
            if is_mlsd && (l.to_ascii_lowercase().contains("type=cdir") || l.to_ascii_lowercase().contains("type=pdir")) {
                return None;
            }
            let (owner, group) = if is_mlsd { mlsd_owner(l) } else { owner_group(l) };
            let mtime = f.modified().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            Some(Entry { name: f.name().to_string(), dir: f.is_directory(), link: f.is_symlink(), size: f.size() as u64, mtime, perms: perms_of(l), owner, group })
        })
        .collect();
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gegen den Testserver (`RJ_FT_HOST`, `RJ_FT_USER`, `RJ_FT_PASSWORD`; optional `RJ_FT_MODE` = active/passive/
    /// default, `RJ_FT_TLS` = plain/required/auto): Liste, Anlegen, Hochladen mit Abbruch und Fortsetzen, Holen
    /// mit Fortsetzen, Rechte, Zeit, Umbenennen, Löschen. Erfolgreiche Zertifikate werden für den Lauf angenommen.
    /// `cargo test -p remotejoe-files session::tests::real_ -- --ignored --nocapture --test-threads 1`
    #[test]
    #[ignore]
    fn real_session_full_cycle() {
        let (Ok(host), Ok(user), Ok(password)) = (std::env::var("RJ_FT_HOST"), std::env::var("RJ_FT_USER"), std::env::var("RJ_FT_PASSWORD")) else {
            eprintln!("ÜBERSPRUNGEN: RJ_FT_HOST/USER/PASSWORD fehlen");
            return;
        };
        let mode = match std::env::var("RJ_FT_MODE").as_deref() {
            Ok("active") => DataMode::Active,
            Ok("passive") => DataMode::Passive,
            _ => DataMode::Default,
        };
        let tls = match std::env::var("RJ_FT_TLS").as_deref() {
            Ok("plain") => Tls::Plain,
            Ok("required") => Tls::Required,
            _ => Tls::IfAvailable,
        };
        let lines: Arc<Mutex<Vec<String>>> = Default::default();
        let l2 = lines.clone();
        let log: LogSink = Arc::new(move |k, t| {
            eprintln!("{k:?}: {t}");
            l2.lock().unwrap().push(t.to_string());
        });
        let mut o = Options { host, port: 21, user, password, tls, mode, charset: Charset::Auto, accepted: None, accept_once: false, timeout: Duration::from_secs(15) };
        let mut s = match Session::connect(o.clone(), log.clone()) {
            Err(FilesError::Certificate { fingerprint }) => {
                o.accepted = Some(fingerprint);
                Session::connect(o.clone(), log.clone()).expect("Verbindung mit angenommenem Zertifikat")
            }
            r => r.expect("Verbindung"),
        };
        assert_eq!(s.secure, tls != Tls::Plain);
        assert!(!lines.lock().unwrap().iter().any(|l| l.contains(&o.password)), "Kennwort im Protokoll");
        let home = s.pwd().unwrap();
        let base = format!("{}/rj-test-{}", home.trim_end_matches('/'), std::process::id());
        s.mkdir(&base).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("quelle.bin");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        let remote = format!("{base}/datei.bin");
        // Hochladen nach 100 kB abbrechen, dann mit APPE fortsetzen.
        let r = s.put(&src, &remote, 0, &mut |n| n < 100_000);
        assert!(matches!(r, Err(FilesError::Cancelled)), "{r:?}");
        let have = s.size(&remote).unwrap_or(0);
        assert!(have > 0 && have < 300_000, "Teilgröße {have}");
        s.put(&src, &remote, have, &mut |_| true).unwrap();
        assert_eq!(s.size(&remote), Some(300_000));
        // Holen in zwei Teilen (Fortsetzen mit REST).
        let back = dir.path().join("zurueck.bin");
        let r = s.get(&remote, &back, 0, &mut |n| n < 120_000);
        assert!(matches!(r, Err(FilesError::Cancelled)), "{r:?}");
        let part = std::fs::metadata(&back).unwrap().len();
        s.get(&remote, &back, part, &mut |_| true).unwrap();
        assert_eq!(std::fs::read(&back).unwrap(), data);
        s.chmod(&remote, 0o600).unwrap();
        let st = s.stat(&remote).unwrap().expect("Eintrag");
        assert_eq!(st.perms, Some(0o600), "{st:?}");
        assert!(s.set_mtime(&remote, 1_700_000_000));
        assert_eq!(s.mtime(&remote), Some(1_700_000_000));
        s.rename(&remote, &format!("{base}/umbenannt.bin")).unwrap();
        s.create_empty(&format!("{base}/leer.txt")).unwrap();
        let names: Vec<String> = s.list(&base).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["leer.txt", "umbenannt.bin"]);
        s.remove(&format!("{base}/umbenannt.bin")).unwrap();
        s.remove(&format!("{base}/leer.txt")).unwrap();
        s.rmdir(&base).unwrap();
        assert!(s.stat(&base).unwrap().is_none());
        s.noop().unwrap();
        s.quit();
    }

    #[test]
    fn unix_lines_give_perms_owner_and_order() {
        let lines = vec![
            "-rw-r----- 1 rjtest rjtest 20 Dec 02 23:16 test.txt".to_string(),
            "drwxr-xr-x 3 1000 1000 4096 Dec 02 23:16 ordner1".to_string(),
            "lrwxrwxrwx 1 root root 7 Dec 02 23:16 verweis -> test.txt".to_string(),
            "drwxr-xr-x 2 u g 4096 Nov  5 13:46 .".to_string(),
        ];
        let e = parse_entries(&lines);
        assert_eq!(e.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["ordner1", "test.txt", "verweis"]);
        assert_eq!(e[1].perms, Some(0o640));
        assert_eq!((e[1].owner.as_str(), e[1].group.as_str()), ("rjtest", "rjtest"));
        assert!(e[0].dir && e[2].link);
    }

    #[test]
    fn mlsd_lines_give_mode_and_owner() {
        let e = parse_entries(&["type=file;size=7;modify=20261202120000;UNIX.mode=0644;UNIX.owner=1000;UNIX.group=100; drei.txt".to_string(), "type=cdir;modify=20261202120000; .".to_string()]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].perms, Some(0o644));
        assert_eq!((e[0].owner.as_str(), e[0].group.as_str()), ("1000", "100"));
    }

    #[test]
    fn times_and_paths() {
        assert_eq!(fmt_time(0), "19700101000000");
        assert_eq!(fmt_time(1_764_676_800), "20251202120000");
        assert_eq!(days_from_civil(2025, 12, 2) * 86_400 + 12 * 3600, 1_764_676_800);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(split("/a/b/c.txt"), ("/a/b".into(), "c.txt".into()));
        assert_eq!(split("/c.txt"), ("/".into(), "c.txt".into()));
        assert_eq!(split("c.txt"), (".".into(), "c.txt".into()));
        assert_eq!(perms_of("-rwsr-xr-t 1 a b 1 Jan 1 2020 x"), Some(0o5755));
        assert_eq!(charset_name("latin1"), Some("windows-1252"));
        assert_eq!(charset_name("ISO-8859-15"), Some("ISO-8859-15"));
        assert_eq!(charset_name("gibt-es-nicht"), None);
    }
}

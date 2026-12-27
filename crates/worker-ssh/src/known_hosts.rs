//! Eigene Liste bekannter Host-Schlüssel.
//!
//! Format wie OpenSSH (`known_hosts`): `<host> <algorithmus> <schlüssel>`,
//! bei anderem Port als 22 `[host]:port`.
//! Neue oder geänderte Schlüssel werden nie still angenommen; die
//! Entscheidung trifft der Benutzer.

use std::path::{Path, PathBuf};

use rj_core::trust::TrustStore;
use rj_core::{TrustEntry, TrustKind};
use russh::keys::ssh_key::{HashAlg, PublicKey};

/// Ergebnis der Prüfung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    Known,
    Unknown,
    Changed { previous_fingerprint: String },
}

/// Rückfrage an den Benutzer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyQuestion {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub status: HostKeyStatus,
    /// Schlüssel im OpenSSH-Format (zum Merken nach Zustimmung).
    pub key: String,
}

impl HostKeyQuestion {
    pub fn text(&self) -> String {
        match &self.status {
            HostKeyStatus::Unknown => format!(
                "Der Host-Schlüssel von {}:{} ist unbekannt. Prüfen Sie den Fingerabdruck, bevor Sie ihn annehmen.",
                self.host, self.port
            ),
            HostKeyStatus::Changed { .. } => format!(
                "WARNUNG: Der Host-Schlüssel von {}:{} hat sich geändert. Das kann auf einen Angriff hinweisen.",
                self.host, self.port
            ),
            HostKeyStatus::Known => String::new(),
        }
    }

    /// Angaben für die Rückfrage-Leiste.
    pub fn info(&self) -> rj_ipc::msg::SecurityInfo {
        rj_ipc::msg::SecurityInfo {
            kind: "hostkey".into(),
            host: self.host.clone(),
            port: self.port,
            key_type: self.algorithm.clone(),
            fingerprint: self.fingerprint.clone(),
            previous: match &self.status {
                HostKeyStatus::Changed { previous_fingerprint } => Some(previous_fingerprint.clone()),
                _ => None,
            },
        }
    }

    pub fn detail(&self) -> String {
        match &self.status {
            HostKeyStatus::Changed { previous_fingerprint } => format!(
                "{} {}\nbisher: {}",
                self.algorithm, self.fingerprint, previous_fingerprint
            ),
            _ => format!("{} {}", self.algorithm, self.fingerprint),
        }
    }
}

pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// Fingerabdruck eines Schlüssels in OpenSSH-Schreibweise.
pub fn fingerprint_openssh(key: &str) -> Option<String> {
    PublicKey::from_openssh(key).ok().map(|k| fingerprint(&k))
}

/// Fingerabdruck in der älteren Schreibweise (MD5, 16 Bytes mit Doppelpunkten), die manche Geräte noch anzeigen.
pub fn fingerprint_md5(key: &PublicKey) -> Option<String> {
    use md5::Digest;
    let sum = md5::Md5::digest(key.to_bytes().ok()?);
    Some(sum.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"))
}

/// Eine Zeile der Datei.
#[derive(Debug, Clone)]
enum Line {
    /// Eintrag: Hostmuster, Algorithmus, Schlüssel (Base64).
    Entry { hosts: String, alg: String, key: String },
    /// Kommentar, Leerzeile, Zeile mit Markierung (`@cert-authority`,
    /// `@revoked`) oder unlesbare Zeile: bleibt beim Schreiben unverändert.
    Other(String),
}

/// Hostkennung wie bei OpenSSH: Port 22 ohne Klammern, sonst `[host]:port`.
pub fn host_id(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// Erkennt das frühere eigene Format `host:port` (ohne Klammern) und liefert
/// die OpenSSH-Schreibweise. Eine vollständige IPv6-Adresse gilt als
/// OpenSSH-Eintrag für Port 22.
fn legacy_id(field: &str) -> Option<String> {
    if field.contains(',') || field.starts_with('[') || field.starts_with('|') || field.parse::<std::net::Ipv6Addr>().is_ok() {
        return None;
    }
    let (h, p) = field.rsplit_once(':')?;
    let port: u16 = p.parse().ok()?;
    (!h.is_empty()).then(|| host_id(h, port))
}

/// Einfacher Mustervergleich wie bei OpenSSH (`*` und `?`).
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match (pattern.first(), text.first()) {
        (None, None) => true,
        (Some(b'*'), _) => glob(&pattern[1..], text) || (!text.is_empty() && glob(pattern, &text[1..])),
        (Some(b'?'), Some(_)) => glob(&pattern[1..], &text[1..]),
        (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => glob(&pattern[1..], &text[1..]),
        _ => false,
    }
}

/// Gehashter Eintrag `|1|salz|hmac` (HMAC-SHA1 über die Hostkennung).
fn hashed_matches(field: &str, id: &str) -> bool {
    use base64::Engine;
    use hmac::{Hmac, Mac};
    let mut parts = field.strip_prefix("|1|").unwrap_or_default().split('|');
    let (Some(salt), Some(hash)) = (parts.next(), parts.next()) else { return false };
    let b64 = base64::engine::general_purpose::STANDARD;
    let (Ok(salt), Ok(hash)) = (b64.decode(salt), b64.decode(hash)) else { return false };
    let Ok(mut mac) = Hmac::<sha1::Sha1>::new_from_slice(&salt) else { return false };
    mac.update(id.as_bytes());
    mac.verify_slice(&hash).is_ok()
}

/// Passt das Hostfeld einer Zeile (Liste mit Kommas, gehasht, mit
/// Platzhaltern, Verneinung mit `!`) auf die Hostkennung?
fn hosts_match(field: &str, id: &str) -> bool {
    if field.starts_with("|1|") {
        return hashed_matches(field, id);
    }
    let mut hit = false;
    for pat in field.split(',') {
        if let Some(neg) = pat.strip_prefix('!') {
            if glob(neg.as_bytes(), id.as_bytes()) {
                return false;
            }
        } else if glob(pat.as_bytes(), id.as_bytes()) {
            hit = true;
        }
    }
    hit
}

/// Liste bekannter Host-Schlüssel: im Programm der Stand aus der Schlüsseldatenbank ([`KnownHosts::from_store`]), für die
/// Übernahme alter Bestände und in Tests eine Datei im Format von OpenSSH
/// (`known_hosts`). Gelesen werden auch gehashte Einträge, Listen und
/// Platzhalter sowie das frühere eigene Format `host:port`, das beim
/// nächsten Schreiben umgestellt wird.
#[derive(Debug, Clone)]
pub struct KnownHosts {
    place: Place,
}

#[derive(Debug, Clone)]
enum Place {
    File(PathBuf),
    Store(TrustStore),
}

/// Zeile einer OpenSSH-Datei als Eintrag der Schlüsseldatenbank. Muster, Listen und verschlüsselte Namen behalten ihr
/// Feld als Rechner (Port 0).
fn entry_of(hosts: &str, alg: &str, key: &str) -> TrustEntry {
    let plain = !hosts.starts_with('|') && !hosts.contains([',', '*', '?', '!']);
    let (host, port) = match hosts.strip_prefix('[').and_then(|h| h.rsplit_once("]:")).and_then(|(h, p)| Some((h.to_string(), p.parse().ok()?))) {
        Some(x) if plain => x,
        _ if plain => (hosts.to_string(), 22),
        _ => (hosts.to_string(), 0),
    };
    let fp = PublicKey::from_openssh(&format!("{alg} {key}")).map(|k| fingerprint(&k)).unwrap_or_default();
    TrustEntry { data: key.to_string(), ..TrustEntry::new(TrustKind::Ssh, &host, port, alg, &fp) }
}

impl KnownHosts {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        KnownHosts { place: Place::File(path.into()) }
    }

    /// Stand aus der Schlüsseldatenbank.
    pub fn from_store(store: TrustStore) -> Self {
        KnownHosts { place: Place::Store(store) }
    }

    /// Der Zwischenstand dahinter (alle Verbindungsarten); bei einer Datei ein leerer.
    pub fn store(&self) -> TrustStore {
        match &self.place {
            Place::Store(s) => s.clone(),
            Place::File(_) => TrustStore::default(),
        }
    }

    /// Ablage bis 0.1.91: `known_hosts` im Datenordner des Programms. Nur noch für die Übernahme.
    pub fn default_location() -> Option<Self> {
        rj_core::config::data_dir().map(|d| KnownHosts::new(d.join("known_hosts")))
    }

    pub fn path(&self) -> &Path {
        match &self.place {
            Place::File(p) => p,
            Place::Store(_) => Path::new(""),
        }
    }

    /// Alle Einträge für die Schlüsseldatenbank.
    pub fn entries(&self) -> Vec<TrustEntry> {
        self.lines().iter().filter_map(|l| if let Line::Entry { hosts, alg, key } = l { Some(entry_of(hosts, alg, key)) } else { None }).collect()
    }

    fn lines(&self) -> Vec<Line> {
        let path = match &self.place {
            Place::File(p) => p,
            Place::Store(s) => {
                let hosts = |e: &TrustEntry| if e.port == 0 { e.host.clone() } else { host_id(&e.host, e.port) };
                return s.of(TrustKind::Ssh).iter().map(|e| Line::Entry { hosts: hosts(e), alg: e.algorithm.clone(), key: e.data.clone() }).collect();
            }
        };
        let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
        let Ok(text) = rj_core::charset::validate_utf8(&bytes, &path.display().to_string()) else {
            return Vec::new();
        };
        text.lines()
            .map(|l| {
                let t = l.trim_start();
                if t.is_empty() || t.starts_with('#') || t.starts_with('@') {
                    return Line::Other(l.to_string());
                }
                let mut it = t.split_whitespace();
                match (it.next(), it.next(), it.next()) {
                    (Some(h), Some(a), Some(k)) => {
                        let hosts = legacy_id(h).unwrap_or_else(|| h.to_string());
                        Line::Entry { hosts, alg: a.to_string(), key: k.to_string() }
                    }
                    _ => Line::Other(l.to_string()),
                }
            })
            .collect()
    }

    pub fn check(&self, host: &str, port: u16, key: &PublicKey) -> HostKeyStatus {
        let id = host_id(host, port);
        let alg = key.algorithm().to_string();
        let mine = key.to_openssh().unwrap_or_default();
        let b64 = mine.split_whitespace().nth(1).unwrap_or_default().to_string();
        let mut changed = None;
        for line in self.lines() {
            let Line::Entry { hosts, alg: a, key: k, .. } = line else { continue };
            if !hosts_match(&hosts, &id) {
                continue;
            }
            if a == alg && k == b64 {
                return HostKeyStatus::Known;
            }
            // Auch ein bekannter Schlüssel eines anderen Algorithmus gilt als
            // Änderung: Ein Angreifer könnte sonst mit einem anderen
            // Schlüsseltyp eine harmlose Erstabfrage auslösen.
            if a == alg || changed.is_none() {
                let prev = PublicKey::from_openssh(&format!("{a} {k}"))
                    .map(|p| fingerprint(&p))
                    .unwrap_or_else(|_| "unlesbar".into());
                changed = Some(prev);
            }
        }
        match changed {
            Some(previous_fingerprint) => HostKeyStatus::Changed { previous_fingerprint },
            None => HostKeyStatus::Unknown,
        }
    }

    /// Speichert einen Schlüssel im OpenSSH-Format (nach Zustimmung des Benutzers).
    /// Viele Schlüssel in OpenSSH-Schreibweise auf einmal (Host, Port, Schlüssel).
    pub fn remember_openssh_many(&self, keys: &[(String, u16, String)]) -> std::io::Result<()> {
        let mut parsed = Vec::with_capacity(keys.len());
        for (h, p, k) in keys {
            let k = PublicKey::from_openssh(k).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
            parsed.push((h.clone(), *p, k));
        }
        self.remember_many(&parsed)
    }

    pub fn remember_openssh(&self, host: &str, port: u16, key: &str) -> std::io::Result<()> {
        let k = PublicKey::from_openssh(key).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        self.remember(host, port, &k)
    }

    /// Speichert den Schlüssel; ein bisheriger Schlüssel desselben
    /// Algorithmus für denselben Host (Zeile nur mit diesem Host) wird
    /// ersetzt. Alle übrigen Zeilen bleiben erhalten, Zeilen im früheren
    /// Format werden in die OpenSSH-Schreibweise umgestellt.
    pub fn remember(&self, host: &str, port: u16, key: &PublicKey) -> std::io::Result<()> {
        self.remember_many(&[(host.to_string(), port, key.clone())])
    }

    /// Wie `remember`, für viele Schlüssel auf einmal: die Datei wird nur einmal gelesen und
    /// einmal geschrieben (Schlüsselprüfung mit Hunderten neuer Einträge).
    pub fn remember_many(&self, keys: &[(String, u16, PublicKey)]) -> std::io::Result<()> {
        let mut new = Vec::new();
        for (host, port, key) in keys {
            let openssh = key.to_openssh().map_err(|e| std::io::Error::other(e.to_string()))?;
            let b64 = openssh.split_whitespace().nth(1).unwrap_or_default().to_string();
            new.push((host_id(host, *port), key.algorithm().to_string(), b64));
        }
        if new.is_empty() {
            return Ok(());
        }
        let path = match &self.place {
            Place::File(p) => p,
            // Gesperrt oder nur lesbar: gilt für diese Verbindung, gemerkt wird nichts (der Kern weist darauf hin).
            Place::Store(s) => {
                s.accept(new.iter().map(|(id, alg, b64)| entry_of(id, alg, b64)).collect());
                return Ok(());
            }
        };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        // Lesen und Schreiben unter einer Sperre, damit gleichzeitig angenommene
        // Schlüssel anderer Sitzungen nicht verloren gehen.
        let _lock = rj_core::fsutil::WriteLock::acquire_wait(path, std::time::Duration::from_secs(5))?;
        let mut out = String::new();
        for line in self.lines() {
            match line {
                Line::Entry { hosts, alg: a, .. } if new.iter().any(|(id, alg, _)| *id == hosts && *alg == a) => {}
                Line::Entry { hosts, alg, key, .. } => out.push_str(&format!("{hosts} {alg} {key}\n")),
                Line::Other(l) => {
                    out.push_str(&l);
                    out.push('\n');
                }
            }
        }
        for (id, alg, b64) in &new {
            out.push_str(&format!("{id} {alg} {b64}\n"));
        }
        rj_core::fsutil::atomic_write_locked(path, out.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKyAnCq2Gk7BPfqYFQiNcGYgWfm4W8KibIapJ/jZJJGt";
    const EC: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBL1MlyS6HseQE+xcGL7FDKQgEp1uooPqOjQP6+WcjwleyCFZ0R/VYlRyAPxTEjsJiPKtURy/j5Wvy0iBdrCEP4Q=";

    #[test]
    fn other_key_type_counts_as_changed() {
        let dir = tempfile::tempdir().unwrap();
        let kh = KnownHosts::new(dir.path().join("known_hosts"));
        let ed = PublicKey::from_openssh(ED).unwrap();
        let ec = PublicKey::from_openssh(EC).unwrap();
        assert_eq!(kh.check("srv.example.test", 22, &ed), HostKeyStatus::Unknown);
        kh.remember("srv.example.test", 22, &ed).unwrap();
        assert_eq!(kh.check("srv.example.test", 22, &ed), HostKeyStatus::Known);
        match kh.check("srv.example.test", 22, &ec) {
            HostKeyStatus::Changed { previous_fingerprint } => assert_eq!(previous_fingerprint, fingerprint(&ed)),
            s => panic!("erwartet Änderung, erhalten {s:?}"),
        }
        // Anderer Port ist ein anderer Host.
        assert_eq!(kh.check("srv.example.test", 2222, &ec), HostKeyStatus::Unknown);
    }

    #[test]
    fn openssh_notation_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let kh = KnownHosts::new(dir.path().join("known_hosts"));
        let ed = PublicKey::from_openssh(ED).unwrap();
        let ec = PublicKey::from_openssh(EC).unwrap();
        kh.remember("a.example.test", 22, &ed).unwrap();
        kh.remember("a.example.test", 2222, &ec).unwrap();
        kh.remember("2001:db8::7", 22, &ed).unwrap();
        kh.remember("2001:db8::7", 2200, &ed).unwrap();
        let text = std::fs::read_to_string(kh.path()).unwrap();
        let ids: Vec<&str> = text.lines().map(|l| l.split(' ').next().unwrap()).collect();
        assert_eq!(ids, ["a.example.test", "[a.example.test]:2222", "2001:db8::7", "[2001:db8::7]:2200"]);
        assert_eq!(kh.check("a.example.test", 22, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("a.example.test", 2222, &ec), HostKeyStatus::Known);
        assert_eq!(kh.check("2001:db8::7", 22, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("2001:db8::7", 2200, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("2001:db8::7", 2201, &ed), HostKeyStatus::Unknown);
    }

    #[test]
    fn legacy_entries_are_read_and_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let kh = KnownHosts::new(dir.path().join("known_hosts"));
        std::fs::write(kh.path(), format!("# eigene Notiz\nold.example.test:22 {ED}\nold.example.test:2222 {ED}\n@cert-authority *.example.test {EC}\n")).unwrap();
        let ed = PublicKey::from_openssh(ED).unwrap();
        let ec = PublicKey::from_openssh(EC).unwrap();
        assert_eq!(kh.check("old.example.test", 22, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("old.example.test", 2222, &ed), HostKeyStatus::Known);
        kh.remember("new.example.test", 22, &ec).unwrap();
        let text = std::fs::read_to_string(kh.path()).unwrap();
        assert_eq!(
            text,
            format!("# eigene Notiz\nold.example.test {ED}\n[old.example.test]:2222 {ED}\n@cert-authority *.example.test {EC}\nnew.example.test {EC}\n")
        );
    }

    #[test]
    fn hashed_lists_and_patterns() {
        use base64::Engine;
        use hmac::{Hmac, Mac};
        let b64 = base64::engine::general_purpose::STANDARD;
        let salt = [7u8; 20];
        let mut mac = Hmac::<sha1::Sha1>::new_from_slice(&salt).unwrap();
        mac.update(b"[h.example.test]:2222");
        let hashed = format!("|1|{}|{}", b64.encode(salt), b64.encode(mac.finalize().into_bytes()));
        let dir = tempfile::tempdir().unwrap();
        let kh = KnownHosts::new(dir.path().join("known_hosts"));
        std::fs::write(kh.path(), format!("{hashed} {ED}\nx.example.test,192.0.2.5 {ED}\n*.wild.example.test,!bad.wild.example.test {ED}\n")).unwrap();
        let ed = PublicKey::from_openssh(ED).unwrap();
        assert_eq!(kh.check("h.example.test", 2222, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("h.example.test", 22, &ed), HostKeyStatus::Unknown);
        assert_eq!(kh.check("192.0.2.5", 22, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("a.wild.example.test", 22, &ed), HostKeyStatus::Known);
        assert_eq!(kh.check("bad.wild.example.test", 22, &ed), HostKeyStatus::Unknown);
    }

    /// Der Stand aus der Schlüsseldatenbank prüft wie die Datei; Muster und andere Ports bleiben erhalten.
    #[test]
    fn store_behaves_like_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = KnownHosts::new(dir.path().join("known_hosts"));
        std::fs::write(file.path(), format!("# Kommentar\n[192.0.2.1]:2222 {ED}\n*.example.test {ED}\n2001:db8::1 {EC}\n")).unwrap();
        let store = TrustStore::with(file.entries());
        let db = KnownHosts::from_store(store.clone());
        assert_eq!(store.entries().iter().map(|e| (e.host.as_str(), e.port)).collect::<Vec<_>>(), [("192.0.2.1", 2222), ("*.example.test", 0), ("2001:db8::1", 22)]);
        let (ed, ec) = (PublicKey::from_openssh(ED).unwrap(), PublicKey::from_openssh(EC).unwrap());
        for (h, p, k) in [("192.0.2.1", 2222, &ed), ("192.0.2.1", 22, &ed), ("a.example.test", 22, &ed), ("a.example.test", 22, &ec), ("2001:db8::1", 22, &ec), ("2001:db8::1", 22, &ed)] {
            assert_eq!(db.check(h, p, k), file.check(h, p, k), "{h}:{p}");
        }
        db.remember("192.0.2.9", 22, &ed).unwrap();
        assert_eq!(db.check("192.0.2.9", 22, &ed), HostKeyStatus::Known);
        let added = store.take_added();
        assert_eq!((added.len(), added[0].fingerprint.as_str()), (1, fingerprint(&ed).as_str()));
        // Gesperrt: kein Fehler, aber nichts gemerkt.
        store.clear();
        db.remember("192.0.2.9", 22, &ed).unwrap();
        assert_eq!(db.check("192.0.2.9", 22, &ed), HostKeyStatus::Unknown);
    }
}

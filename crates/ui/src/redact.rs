//! Geheimnisse schwärzen: Benutzernamen und Kennwörter aller Zugangsdaten der Schlüsseldatenbank aus Texten und
//! JSON entfernen (für Berichte der Erweiterungen, die nie Zugangsdaten sehen). Anmeldenamen nur in Zeilen mit
//! Anmeldebezug (sonst träfe z. B. ein Konto „root“ jedes „Designated root“ einer STP-Ausgabe), Kennwörter überall
//! als ganzes Wort.

use serde_json::Value;
use uuid::Uuid;

use crate::app::App;

/// `secret` nur als ganzes Wort ersetzen: davor und danach kein Buchstabe, keine Ziffer, kein `_` (sonst würde ein
/// Anmeldename wie „joe“ auch „remotejoe“ treffen).
pub fn replace_word(text: &str, secret: &str) -> String {
    if secret.is_empty() || !text.contains(secret) {
        return text.to_string();
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(secret) {
        let before = rest[..pos].chars().next_back().or_else(|| out.chars().next_back());
        let after = rest[pos + secret.len()..].chars().next();
        out.push_str(&rest[..pos]);
        if word(before) || word(after) {
            out.push_str(secret);
        } else {
            out.push_str("[entfernt]");
        }
        rest = &rest[pos + secret.len()..];
    }
    out.push_str(rest);
    out
}

/// Zu ersetzende Geheimnisse.
#[derive(Default)]
pub struct Secrets {
    pub users: Vec<String>,
    pub passwords: Vec<String>,
}

impl Drop for Secrets {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.users.zeroize();
        self.passwords.zeroize();
    }
}

/// Zeile mit Anmeldebezug (Anmeldename kann vorkommen).
fn login_line(line: &str) -> bool {
    let l = line.to_lowercase();
    ["user", "login", "logged", "username", "benutzer", "konto", "account", "anmeld"].iter().any(|k| l.contains(k))
}

/// Eine Zeile bereinigen: Kennwörter immer, Anmeldenamen nur in Zeilen mit Anmeldebezug.
pub fn scrub_line(line: &str, secrets: &Secrets) -> String {
    let mut out = line.to_string();
    for p in &secrets.passwords {
        out = replace_word(&out, p);
    }
    if login_line(&out) {
        for u in &secrets.users {
            out = replace_word(&out, u);
        }
    }
    out
}

/// Alle Texte eines JSON-Werts (in beliebiger Tiefe) zeilenweise bereinigen.
pub fn scrub(v: &mut Value, secrets: &Secrets) {
    match v {
        Value::Object(o) => o.values_mut().for_each(|x| scrub(x, secrets)),
        Value::Array(a) => a.iter_mut().for_each(|x| scrub(x, secrets)),
        Value::String(s) => {
            if !secrets.users.is_empty() || !secrets.passwords.is_empty() {
                *s = s.split('\n').map(|l| scrub_line(l, secrets)).collect::<Vec<_>>().join("\n");
            }
        }
        _ => {}
    }
}

impl App {
    /// Benutzernamen und Kennwörter aller Zugangsdaten im Index (Kennwörter ab 4, Namen ab 3 Zeichen).
    pub(crate) fn secrets(&self) -> Secrets {
        let Some(vault) = self.vault.as_ref() else { return Secrets::default() };
        let mut entries: Vec<Uuid> = self.index.logins.iter().map(|l| l.entry.entry).collect();
        self.index.for_each_settings(|s| entries.extend(s.credentials.values().map(|r| r.entry)));
        entries.sort();
        entries.dedup();
        let mut out = Secrets::default();
        for e in entries {
            if let Some(c) = vault.credential(e) {
                let user = c.data.username.trim().to_string();
                if user.chars().count() >= 3 {
                    out.users.push(user);
                }
                let pw = String::from_utf8_lossy(c.data.password.as_bytes()).into_owned();
                if pw.chars().count() >= 4 {
                    out.passwords.push(pw);
                }
            }
        }
        // Längere zuerst, damit Teilstücke nicht vorher ersetzt werden.
        for v in [&mut out.users, &mut out.passwords] {
            v.sort_by_key(|s| std::cmp::Reverse(s.len()));
            v.dedup();
        }
        out
    }

    /// JSON-Wert ohne Geheimnisse der Schlüsseldatenbank.
    pub(crate) fn redact(&self, mut v: Value) -> Value {
        let secrets = self.secrets();
        scrub(&mut v, &secrets);
        v
    }
}

/// Ausgabe einer Befehlszeile für die Diagnosedatei (`RJ_CLI_DUMP`): Hinter einem Wort, das ein Geheimnis ankündigt,
/// entfällt der Rest der Zeile; auch die Folgezeile, wenn das Wort am Zeilenende steht. Absichtlich grob und ohne
/// Kenntnis einzelner Geräte: Die Datei dient der Fehlersuche am Ablauf einer Sitzung, nicht dem Inhalt.
pub fn mask_output(text: &str) -> String {
    const GONE: &str = "[entfernt]";
    const WORDS: [&str; 15] = ["password", "passwd", "passphrase", "passwort", "kennwort", "secret", "community", "ciphertext", "plaintext", "cleartext", "credential", "token", "psk", "hash", "encrypted"];
    // Wortteile: `x-passphrase`, `auth_key`, `key=…`, `"secret":`.
    let hit = |w: &str| {
        let w = w.to_lowercase();
        WORDS.iter().any(|k| w.contains(k)) || w.split(|c: char| !c.is_alphanumeric()).any(|p| p == "key" || p.ends_with("key") || p == "pass")
    };
    let (mut block, mut carry) = (false, false);
    let mut out = Vec::new();
    for l in text.split('\n') {
        if l.contains("-----BEGIN") && l.contains("PRIVATE") {
            block = true;
            out.push(l.to_string());
            continue;
        }
        if block {
            block = !l.contains("-----END");
            out.push(if block { GONE.into() } else { l.to_string() });
            continue;
        }
        if std::mem::take(&mut carry) && !l.trim().is_empty() && !l.trim_end().ends_with(['#', '>', '$']) {
            out.push(GONE.into());
            continue;
        }
        let mut cut = None;
        let mut at = 0;
        for w in l.split_inclusive(char::is_whitespace) {
            let end = at + w.trim_end().len();
            if hit(w) {
                // `name=wert` und `"name":"wert"` in einem Wort: der Wert beginnt hinter dem Trennzeichen.
                cut = Some(w.find(['=', ':']).map_or(end, |p| at + p + 1));
                break;
            }
            at += w.len();
        }
        match cut {
            Some(c) if !l[c..].trim().is_empty() => out.push(format!("{} {GONE}", l[..c].trim_end())),
            Some(c) => {
                carry = !l[..c].trim_end().ends_with(':');
                out.push(l.to_string());
            }
            None => out.push(l.to_string()),
        }
        // Schlüssel in Tabellen haben nur eine Spaltenüberschrift: lange Hex- und Base64-Wörter entfallen überall.
        if let Some(last) = out.last_mut() {
            let long = |w: &str| {
                let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                (w.len() >= 16 && w.chars().all(|c| c.is_ascii_hexdigit())) || (w.len() >= 40 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c)))
            };
            if last.split_whitespace().any(long) {
                *last = last.split(' ').map(|w| if long(w.trim()) { GONE } else { w }).collect::<Vec<_>>().join(" ");
            }
        }
    }
    out.join("\n")
}

/// Text ohne Zugangsdaten in eine Datei schreiben, die nur der eigene Benutzer lesen kann (Windows: Rechte des Ordners).
pub fn save_masked(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Kein Dateiname"))?;
    // Erst daneben, dann umbenennen: Der Text steht nie mit fremden Rechten da, und eine vorhandene Datei bleibt ganz.
    let mut tmp = std::ffi::OsString::from(".");
    tmp.push(name);
    tmp.push(".neu");
    let tmp = path.with_file_name(tmp);
    let r = (|| {
        let f = std::fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        drop(f);
        std::fs::write(&tmp, mask_output(text))?;
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Ältere Fassungen haben serielle Sitzungen von selbst und unverdeckt mitgeschrieben (`protokolle/konsole`). Diese Dateien
/// einmal nachträglich verdecken; später nur noch, was seitdem dazukam. Im Hintergrund.
pub fn clean_old_console_logs() {
    let Some(dir) = rj_core::config::data_dir().map(|d| d.join("protokolle").join("konsole")).filter(|d| d.is_dir()) else { return };
    let _ = std::thread::Builder::new().name("konsole-verdecken".into()).spawn(move || clean_console_dir(&dir));
}

fn clean_console_dir(dir: &std::path::Path) -> usize {
    let begin = std::time::SystemTime::now();
    let mark = dir.join(".verdeckt");
    let since = std::fs::metadata(&mark).and_then(|m| m.modified()).ok();
    let (mut n, mut all) = (0, true);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if !e.file_type().is_ok_and(|t| t.is_file()) || p.extension().is_none_or(|x| x != "txt") {
            continue;
        }
        if since.is_some_and(|s| e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m < s)) {
            continue;
        }
        // Steuerzeichen des Terminals können mitten in einem Schlüsselwort stehen: vorher entfernen.
        let Ok(b) = std::fs::read(&p) else {
            all = false;
            continue;
        };
        let text = crate::cli::clean(&b);
        // Schon verdeckt: unverändert lassen.
        if mask_output(&text).as_bytes() == b {
            continue;
        }
        match save_masked(&p, &text) {
            Ok(()) => n += 1,
            Err(_) => all = false,
        }
    }
    // Was nicht ging (zum Beispiel gesperrt), ist beim nächsten Start wieder dran.
    if all && std::fs::write(&mark, "").is_ok() {
        if let Ok(f) = std::fs::File::options().write(true).open(&mark) {
            let _ = f.set_modified(begin);
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Früher mitgeschriebene Konsolen: einmal verdeckt, auch wenn Steuerzeichen das Schlüsselwort zerteilen.
    #[test]
    fn old_console_logs_are_masked_once() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("host-1.txt");
        std::fs::write(&f, b"### Beginn\r\nhost-1# user a pass\x1b[0mword GEHEIM01\r\nvlan 24\r\n").unwrap();
        assert_eq!(clean_console_dir(d.path()), 1);
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(!t.contains("GEHEIM") && t.contains("### Beginn") && t.contains("vlan 24"), "{t}");
        assert_eq!(clean_console_dir(d.path()), 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(save_masked(std::path::Path::new(""), "x").is_err());
    }

    /// Diagnosedatei: Hinter Schlüsselwörtern bleibt nichts stehen, der Ablauf der Sitzung bleibt lesbar.
    #[test]
    fn mask_output_cuts_after_secret_words() {
        for l in ["host-1# user a password ciphertext GEHEIM", "server 192.0.2.5 key \"GEHEIM\" port 1812", "a.b.psk=GEHEIM", "{\"x_passphrase\":\"GEHEIM\",\"y\":1}", "  community GEHEIM ro", "auth-key : GEHEIM", "Kennwort GEHEIM"] {
            let m = mask_output(l);
            assert!(!m.contains("GEHEIM") && m.contains("[entfernt]"), "{l} → {m}");
        }
        assert!(!mask_output("user a password\nGEHEIM\nhost-1#").contains("GEHEIM"));
        // Kopf und Fuß erst zur Laufzeit zusammensetzen: Die Veröffentlichungsprüfung sperrt den Kopf wörtlich in der Quelle.
        let k = ["PRIVATE", "KEY"].join(" ");
        assert!(!mask_output(&format!("-----BEGIN {k}-----\nGEHEIM\n-----END {k}-----")).contains("GEHEIM"));
        let m = mask_output("name 192.0.2.5 1812 00112233445566778899aabbccdd 5");
        assert_eq!(m, "name 192.0.2.5 1812 [entfernt] 5");
        let t = "host-1# show version\r\nVersion 1.2\r\nPassword:\nhost-1#\nvlan 24\n name \"a\"";
        assert_eq!(mask_output(t), t);
    }

    #[test]
    fn secrets_are_replaced_only_as_whole_words() {
        assert_eq!(replace_word("remotejoe 0.1", "joe"), "remotejoe 0.1");
        assert_eq!(replace_word("login as: joe", "joe"), "login as: [entfernt]");
        assert_eq!(replace_word("joe,joes p15,(joe)", "joe"), "[entfernt],joes p15,([entfernt])");
        assert_eq!(replace_word("user_joe joe_x", "joe"), "user_joe joe_x");
        let mut v = json!({ "meta": { "program": "remotejoe" }, "x": "Konto „joe“ ist kein Admin-Konto" });
        scrub(&mut v, &Secrets { users: vec!["joe".into()], passwords: vec![] });
        assert_eq!(v["meta"]["program"], "remotejoe");
        assert_eq!(v["x"], "Konto „[entfernt]“ ist kein Admin-Konto");
    }

    #[test]
    fn user_names_only_in_login_lines_passwords_everywhere() {
        let sec = Secrets { users: vec!["root".into()], passwords: vec!["Geheim-123".into()] };
        let mut v = json!("Designated root has priority 32768\nThis bridge is the root\nUser \"root\" has logged in 8 times\nkey Geheim-123 here\n");
        scrub(&mut v, &sec);
        let out = v.as_str().unwrap();
        assert!(out.contains("Designated root has priority"), "{out}");
        assert!(out.contains("This bridge is the root"), "{out}");
        assert!(out.contains("User \"[entfernt]\" has logged in"), "{out}");
        assert!(!out.contains("Geheim-123"), "{out}");
    }
}

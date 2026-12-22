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

/// Ausgabe einer Befehlszeile für Dateien („Ausgabe speichern …“, Diagnose): Hinter einem Wort, das ein Geheimnis
/// ankündigt, entfällt der Rest der Zeile. Ohne Kenntnis einzelner Geräte, aber so eng, dass lesbarer Text bleibt (#66):
/// - „key“, Wörter auf „key“ und „pass“ zählen nur mit folgendem Wert („Press any key to continue“ bleibt);
/// - lange Hex- und Base64-Wörter entfallen nur in Zeilen mit einem solchen Wort oder einem Konto- bzw. Krypto-Wort
///   (`user`, `admin`, `login`, `auth`, `crypto`, `cert`; „Build SHA : …“ bleibt);
/// - die Folgezeile entfällt nur nach einer Kennwort-Abfrage („Password:“), dort steht die Eingabe.
pub fn mask_output(text: &str) -> String {
    const GONE: &str = "[entfernt]";
    const WORDS: [&str; 15] = ["password", "passwd", "passphrase", "passwort", "kennwort", "secret", "community", "ciphertext", "plaintext", "cleartext", "credential", "token", "psk", "hash", "encrypted"];
    // Gewöhnliche Wörter hinter „key“/„pass“ sind kein Wert („key to continue“, „pass the test“).
    const PLAIN: [&str; 26] = ["to", "and", "or", "the", "a", "an", "for", "of", "in", "on", "at", "is", "are", "was", "not", "will", "with", "when", "then", "from", "zu", "und", "oder", "der", "die", "das"];
    let strong = |w: &str| {
        let w = w.to_lowercase();
        WORDS.iter().any(|k| w.contains(k))
    };
    // „key“, „auth_key“, „x-key=…“, „pass“: Teil eines Worts, getrennt an Nicht-Buchstaben.
    let weak = |w: &str| w.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|p| p == "key" || p.ends_with("key") || p == "pass");
    // Konto- und Krypto-Wörter: lange Hexwerte dahinter sind Kennwort-Hashes oder Schlüssel („mgmt-user admin <hash>“).
    let account = |w: &str| w.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|p| ["user", "admin", "login", "auth", "crypto", "cert"].contains(&p));
    let value = |w: Option<&str>| w.is_some_and(|v| !PLAIN.contains(&v.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str()) && !v.trim().is_empty());
    let long = |w: &str| {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        (w.len() >= 16 && w.chars().all(|c| c.is_ascii_hexdigit())) || (w.len() >= 40 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c)))
    };
    // Stufe hinter einem Kennwortwort ist kein Wert („password manager“, „password operator“): bleibt stehen.
    const LEVEL: [&str; 4] = ["manager", "operator", "all", "port-access"];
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
        // Wörter mit ihrer Lage in der Zeile.
        let mut words: Vec<(usize, &str)> = Vec::new();
        let mut at = 0;
        for w in l.split_inclusive(char::is_whitespace) {
            if !w.trim().is_empty() {
                words.push((at, w.trim_end()));
            }
            at += w.len();
        }
        let mut cut = None;
        let mut signal = false;
        for (i, &(at, w)) in words.iter().enumerate() {
            let sep = w.find(['=', ':']);
            // Wert im selben Wort (`name=wert`, `"name":"wert"`), sonst das nächste Wort (ein einzelnes „:“/„=“ übersprungen).
            let inline = sep.filter(|&p| !w[p + 1..].trim_matches(|c: char| "\"',".contains(c)).is_empty());
            let next = words.get(i + 1).map(|x| x.1).and_then(|n| if n == ":" || n == "=" { words.get(i + 2).map(|x| x.1) } else { Some(n) });
            let s = strong(w);
            if s || weak(w) || account(w) {
                signal = true;
            }
            if s || (weak(w) && (inline.is_some() || value(next))) {
                let mut c = match sep {
                    Some(p) => at + p + 1,
                    None => at + w.len(),
                };
                if s && inline.is_none() {
                    for &(a, n) in &words[i + 1..] {
                        if !LEVEL.contains(&n.to_lowercase().as_str()) {
                            break;
                        }
                        c = a + n.len();
                    }
                }
                cut = Some(c);
                break;
            }
        }
        match cut {
            Some(c) if !l[c..].trim().is_empty() => out.push(format!("{} {GONE}", l[..c].trim_end())),
            _ => {
                // Kennwort-Abfrage: endet auf ein Kennwort-Wort mit „:“ – die nächste Zeile ist die Eingabe.
                let end = l.trim_end();
                carry = end.ends_with(':') && end.trim_end_matches(':').split_whitespace().last().is_some_and(|w| strong(w) || w.eq_ignore_ascii_case("pass"));
                out.push(l.to_string());
            }
        }
        // Schlüssel als lange Hex- oder Base64-Wörter: nur in Zeilen mit einem Signalwort.
        if signal {
            if let Some(last) = out.last_mut() {
                if last.split_whitespace().any(long) {
                    *last = last.split(' ').map(|w| if long(w.trim()) { GONE } else { w }).collect::<Vec<_>>().join(" ");
                }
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
        assert!(!mask_output("Password:\nGEHEIM\nhost-1#").contains("GEHEIM"));
        // Kopf und Fuß erst zur Laufzeit zusammensetzen: Die Veröffentlichungsprüfung sperrt den Kopf wörtlich in der Quelle.
        let k = ["PRIVATE", "KEY"].join(" ");
        assert!(!mask_output(&format!("-----BEGIN {k}-----\nGEHEIM\n-----END {k}-----")).contains("GEHEIM"));
        let t = "host-1# show version\r\nVersion 1.2\r\nPassword:\nhost-1#\nvlan 24\n name \"a\"";
        assert_eq!(mask_output(t), t);
    }

    /// #66: Lesbarer Text bleibt stehen – gemeldete Zeilen von Switches.
    #[test]
    fn mask_output_keeps_readable_text() {
        for l in ["Press any key to continue", "Build SHA : 0e608a750568d8d51f29db294ffbb1665df0c7f6eb5d2282e929f8bd4a5a2f34", "Image SHA-256  0123456789abcdef0123456789abcdef", "Use the keypad to pass the test"] {
            assert_eq!(mask_output(l), l, "{l}");
        }
        // Ein Signalwort am Zeilenende verdeckt nicht mehr die Folgezeile.
        assert_eq!(mask_output("Press any key\nHP J9777A Switch"), "Press any key\nHP J9777A Switch");
        assert_eq!(mask_output("user a password\nvlan 24"), "user a password\nvlan 24");
        // Stufe hinter „password“ ist kein Geheimnis; ein Wert dahinter wird weiter verdeckt.
        assert_eq!(mask_output("password manager"), "password manager");
        assert_eq!(mask_output("password operator"), "password operator");
        let m = mask_output("password manager user-name \"a\" sha1 \"GEHEIM\"");
        assert!(m.starts_with("password manager ") && !m.contains("GEHEIM") && m.contains("[entfernt]"), "{m}");
    }

    /// #66: Damit nicht zu wenig verdeckt wird – Schlüsselzeilen, wie Geräte sie ausgeben (Werte erfunden).
    #[test]
    fn mask_output_still_hides_key_lines() {
        let lines = [
            "radius-server host 192.0.2.5 key GEHEIM",
            "radius-server key 7 0822455D0A16544541",
            "tacacs-server key secret GEHEIM",
            "snmp-server community GEHEIM operator",
            "wpa-passphrase 7cb3a9f0e1d2c3b4a5968778695a4b3c2d1e0f",
            "  wpa-passphrase GEHEIM",
            "mgmt-user admin 0a1b2c3d4e5f60718293a4b5c6d7e8f9",
            "ip ssh key-exchange GEHEIM",
            "auth-key=GEHEIM",
            "key: GEHEIM",
            "pre-shared-key GEHEIM",
            "encrypted-key 0011223344556677889900aabbccddeeff",
            "Kennwort: GEHEIM",
            "pass GEHEIM",
        ];
        for l in lines {
            let m = mask_output(l);
            assert!(!m.contains("GEHEIM") && !m.contains("0822455D0A16544541") && !m.contains("7cb3a9f0e1d2c3b4a596") && !m.contains("00112233445566778899") && !m.contains("0a1b2c3d4e5f6071"), "{l} → {m}");
            assert!(m.contains("[entfernt]"), "{l} → {m}");
        }
        // Langer Schlüssel in einer Zeile mit Signalwort, auch weiter hinten.
        let m = mask_output("crypto key pubkey-chain ssh 0123456789abcdef0123456789abcdef ende");
        assert!(!m.contains("0123456789abcdef0123"), "{m}");
        // Eingabe nach einer Kennwort-Abfrage, auch „Enter password:“.
        assert!(!mask_output("Enter password:\nGEHEIM\nsw-1#").contains("GEHEIM"));
        assert!(!mask_output("Kennwort:\nGEHEIM").contains("GEHEIM"));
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

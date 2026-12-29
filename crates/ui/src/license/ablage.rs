//! Quelle aus der Lizenz: HTTPS-Repository oder Freigabe-Link (`/d/<token>/`).
//!
//! Beim Freigabe-Link wie im Browser: Seite laden (Cookie `csrftoken`, verborgene Felder), Kennwort per POST senden
//! (Sitzungs-Cookie), dann Ordner über `/api/v2.1/share-links/<token>/dirents/?path=…` lesen und Dateien über
//! `/d/<token>/files/?p=…&dl=1` laden. Aufbau der Ablage: je Version ein Ordner (`0.1.50/`), darin je Plattform
//! `windows/`, `ubuntu2404/`, `ubuntu2604/` mit Paket, `SHA256SUMS` und `SHA256SUMS.sig`.
//! Geprüft wird wie bei jedem Update: erst die Signatur von `SHA256SUMS` mit dem eingebauten Update-Schlüssel,
//! dann die Prüfsumme des Pakets. Das Kennwort steht nie in Protokollen oder Fehlermeldungen.

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Mutex;

use base64::Engine;
use rj_update::http::{self, Control};
use rj_update::Version;
use rj_update::Limits;

/// Sitzung an der lizenzierten Quelle. Alle Abrufe laufen über einen Client mit offener Verbindung
/// (keep-alive), damit nicht jede Anfrage und jede Weiterleitung eine neue Verbindung öffnet.
pub struct Sitzung {
    base: String,
    link: String,
    token: String,
    basic: Option<zeroize::Zeroizing<String>>,
    cookies: Vec<(String, String)>,
    client: Mutex<http::Client>,
}

/// Ein Eintrag eines Ordners der Ablage.
#[derive(Debug, Clone, PartialEq)]
pub struct Eintrag {
    pub name: String,
    pub ordner: bool,
    pub groesse: u64,
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn form_enc(s: &str) -> String {
    enc(s).replace('/', "%2F")
}

/// `https://host/d/<token>/` → (Basis `https://host`, Token).
pub fn parse_link(url: &str) -> Result<(String, String), String> {
    let u = url.trim();
    let rest = u.strip_prefix("https://").ok_or("Der Freigabe-Link muss mit https:// beginnen.")?;
    let (host, path) = rest.split_once('/').ok_or("Freigabe-Link ohne Pfad")?;
    let token = path.strip_prefix("d/").map(|t| t.trim_end_matches('/')).filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .ok_or("Freigabe-Link nicht im Format https://<server>/d/<kennung>/")?;
    Ok((format!("https://{host}"), token.to_string()))
}

/// Wert eines verborgenen Formularfelds (`name="…" value="…"`).
pub fn field(html: &str, name: &str) -> Option<String> {
    let key = format!("name=\"{name}\"");
    let i = html.find(&key)?;
    let tag_start = html[..i].rfind('<')?;
    let tag_end = i + html[i..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let v = tag.find("value=\"")? + 7;
    let end = tag[v..].find('"')? + v;
    Some(tag[v..end].to_string())
}

/// `Set-Cookie`-Zeilen in die Sammlung übernehmen (nur Name und Wert).
pub fn merge_cookies(cookies: &mut Vec<(String, String)>, headers: &[(String, String)]) {
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let first = v.split(';').next().unwrap_or("").trim();
        if let Some((n, val)) = first.split_once('=') {
            let (n, val) = (n.trim().to_string(), val.trim().to_string());
            cookies.retain(|(k, _)| *k != n);
            if !val.is_empty() {
                cookies.push((n, val));
            }
        }
    }
}

fn is_password_form(html: &str) -> bool {
    html.contains("share-passwd-form")
}

impl Sitzung {
    fn cookie_header(&self) -> (String, String) {
        ("Cookie".into(), self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
    }

    fn client(&self) -> std::sync::MutexGuard<'_, http::Client> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Rechner der Quelle für Meldungen.
    fn host(&self) -> &str {
        self.base.trim_start_matches("https://").trim_start_matches("http://")
    }

    /// Zahl der bisher geöffneten Verbindungen dieser Sitzung.
    pub fn verbindungen(&self) -> u64 {
        self.client().connections()
    }

    fn headers(&self) -> Vec<(String, String)> {
        if let Some(auth) = &self.basic {
            return vec![("Authorization".into(), auth.to_string())];
        }
        vec![self.cookie_header(), ("Referer".into(), self.link.clone()), ("Accept".into(), "application/json, */*".into())]
    }

    /// Freigabe anmelden oder HTTPS-Zugang vorbereiten. Das Repository prüft beim ersten Dateiabruf.
    pub fn anmelden(url: &str, kennwort: &str, cancel: Option<&AtomicBool>) -> Result<Sitzung, String> {
        let url = url.trim();
        let parsed = http::Url::parse(url).map_err(|_| "Ungültige Adresse der Update-Quelle.")?;
        if !parsed.tls || url.contains(['?', '#', '\\']) || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("Die Update-Quelle benötigt eine gültige HTTPS-Adresse ohne Abfrage oder Fragment.".into());
        }
        if parsed.path != "/d" && !parsed.path.starts_with("/d/") {
            let path = parsed.path.trim_end_matches('/');
            if path.split('/').skip(1).any(|p| p.is_empty() || matches!(p, "." | "..") || p.contains('%')) {
                return Err("Ungültiger Pfad der Update-Quelle.".into());
            }
            let base = url.trim_start_matches("https://").split('/').next().unwrap_or_default();
            let base = format!("https://{base}");
            let link = format!("{base}{}", path.strip_suffix("/erweiterungen").unwrap_or(path));
            let credentials = zeroize::Zeroizing::new(format!("remotejoe:{kennwort}"));
            let mut auth = zeroize::Zeroizing::new(String::from("Basic "));
            base64::engine::general_purpose::STANDARD.encode_string(credentials.as_bytes(), &mut auth);
            return Ok(Sitzung { base, link, token: String::new(), basic: Some(auth), cookies: Vec::new(), client: Mutex::new(http::Client::new()) });
        }
        let (base, token) = parse_link(url)?;
        let link = format!("{base}/d/{token}/");
        let ctl = Control::new(Limits { max_bytes: 2 * 1024 * 1024, timeout: std::time::Duration::from_secs(30) }, cancel);
        let mut s = Sitzung { base, link: link.clone(), token, basic: None, cookies: Vec::new(), client: Mutex::new(http::Client::new()) };
        let r = s.client().request("GET", &link, &[], &[], &ctl).map_err(|e| format!("Update-Quelle {} nicht erreichbar (beim Laden der Anmeldeseite): {}", s.host(), http::describe(&e)))?;
        if r.status == 404 {
            return Err("Freigabe-Link nicht gefunden (abgelaufen oder gelöscht).".into());
        }
        merge_cookies(&mut s.cookies, &r.headers);
        let html = String::from_utf8_lossy(&r.body).into_owned();
        if !is_password_form(&html) {
            return Ok(s);
        }
        let csrf = field(&html, "csrfmiddlewaretoken").ok_or("Anmeldeseite der Update-Quelle unbekannt (kein csrfmiddlewaretoken)")?;
        let form_token = field(&html, "token").unwrap_or_else(|| s.token.clone());
        let body = format!("csrfmiddlewaretoken={}&token={}&password={}", form_enc(&csrf), form_enc(&form_token), form_enc(kennwort));
        let mut hs = s.headers();
        hs.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
        let r = s.client().request("POST", &link, &hs, body.as_bytes(), &ctl).map_err(|e| format!("Anmeldung an der Update-Quelle {}: {}", s.host(), http::describe(&e)))?;
        merge_cookies(&mut s.cookies, &r.headers);
        // Erfolg: Weiterleitung oder Seite ohne Kennwortformular.
        let ok = matches!(r.status, 301 | 302 | 303) || (r.status == 200 && !is_password_form(&String::from_utf8_lossy(&r.body)));
        if !ok {
            return Err("Zugang zur Update-Quelle abgelehnt – das Kennwort stimmt nicht mehr. Bitte eine neue Lizenz einfügen.".into());
        }
        Ok(s)
    }

    /// Einträge eines Ordners (`/` bzw. `/0.1.50/windows/`). `Ok(None)`: den Ordner gibt es nicht (404 bzw. keine
    /// Ordnerliste als Antwort – für einen fehlenden Ordner liefert die Freigabe eine Seite). Netz- und andere
    /// Fehler bleiben Fehler, mit Schritt und Rechner.
    pub fn ordner(&self, pfad: &str, cancel: Option<&AtomicBool>) -> Result<Option<Vec<Eintrag>>, String> {
        if self.direkt() {
            return Err("Diese Update-Quelle unterstützt keine Ordnerlisten.".into());
        }
        let ctl = Control::new(Limits { max_bytes: 2 * 1024 * 1024, timeout: std::time::Duration::from_secs(30) }, cancel);
        let url = format!("{}/api/v2.1/share-links/{}/dirents/?path={}", self.base, self.token, enc(pfad));
        let r = self.client().request("GET", &url, &self.headers(), &[], &ctl).map_err(|e| format!("Fehler beim Auflisten von „{pfad}“ auf {}: {}", self.host(), http::describe(&e)))?;
        match r.status {
            200 => Ok(parse_dirents(&r.body).ok()),
            404 => Ok(None),
            st => Err(format!("Fehler beim Auflisten von „{pfad}“ auf {}: Server meldet {st}", self.host())),
        }
    }

    pub fn direkt(&self) -> bool {
        self.basic.is_some()
    }

    // Nur bekannte Dateipfade unterhalb der lizenzierten Basis. Keine Verzeichnisauflistung.
    fn direkt_laden(&self, pfad: &str, ctl: &Control) -> Result<Option<Vec<u8>>, String> {
        if !pfad.starts_with("/erweiterungen/") || pfad.split('/').skip(1).any(|p| p.is_empty() || matches!(p, "." | "..") || p.contains('\\')) {
            return Err("Ungültiger Dateipfad in der Update-Quelle.".into());
        }
        let url = format!("{}{}", self.link, enc(pfad));
        let r = self.client().request("GET", &url, &self.headers(), &[], ctl)
            .map_err(|e| format!("Abruf von {} fehlgeschlagen: {}", self.host(), http::describe(&e)))?;
        match r.status {
            200 => Ok(Some(r.body)),
            404 => Ok(None),
            401 | 403 => Err(format!("Zugang zur Update-Quelle {} abgelehnt (HTTP {}).", self.host(), r.status)),
            status => Err(format!("Abruf von {} fehlgeschlagen (HTTP {status}).", self.host())),
        }
    }

    /// Datei laden (mit Größengrenze und optionaler Fortschrittsanzeige).
    pub fn datei(&self, pfad: &str, limits: Limits, cancel: Option<&AtomicBool>, progress: Option<&AtomicU64>) -> Result<Vec<u8>, String> {
        let mut ctl = Control::new(limits, cancel);
        ctl.progress = progress;
        if self.direkt() {
            return self.direkt_laden(pfad, &ctl)?.ok_or_else(|| format!("Datei „{pfad}“ fehlt in der Update-Quelle."));
        }
        let url = format!("{}/d/{}/files/?p={}&dl=1", self.base, self.token, form_enc(pfad));
        let name = pfad.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(pfad);
        self.client().get(&url, &self.headers(), pfad, &ctl).map_err(|e| format!("Fehler beim Laden von „{name}“ von {}: {}", self.host(), http::describe(&e)))
    }
}

/// Sitzung gegen einen lokalen Testserver (`http://127.0.0.1:<port>`), ohne Anmeldung.
#[cfg(test)]
pub(crate) fn test_sitzung(base: &str) -> Sitzung {
    Sitzung { base: base.into(), link: format!("{base}/d/tok/"), token: "tok".into(), basic: None, cookies: Vec::new(), client: Mutex::new(http::Client::new()) }
}

/// Testserver: Antwort je Pfadanfang aus `routes`; „schliessen“ beendet die Verbindung ohne Antwort.
#[cfg(test)]
pub(crate) fn test_server(routes: Vec<(&'static str, &'static str)>) -> String {
    use std::io::{BufRead, BufReader, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { return };
            let routes = routes.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                loop {
                    let mut first = String::new();
                    if r.read_line(&mut first).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut h = String::new();
                    while r.read_line(&mut h).unwrap_or(0) > 0 && h != "\r\n" {
                        h.clear();
                    }
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                    let body = routes.iter().find(|(p, _)| path.starts_with(p)).map(|(_, b)| *b).unwrap_or("404");
                    let resp = match body {
                        "schliessen" => return,
                        "401" => "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string(),
                        "404" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                        b => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{b}", b.len()),
                    };
                    if c.write_all(resp.as_bytes()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// Antwort von `dirents` lesen.
pub fn parse_dirents(body: &[u8]) -> Result<Vec<Eintrag>, String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "Antwort der Update-Quelle unlesbar")?;
    let list = v.get("dirent_list").and_then(|l| l.as_array()).ok_or("Antwort der Update-Quelle ohne Liste")?;
    Ok(list
        .iter()
        .map(|e| {
            let ordner = e.get("is_dir").and_then(|b| b.as_bool()).unwrap_or(false);
            let name = e.get(if ordner { "folder_name" } else { "file_name" }).and_then(|n| n.as_str()).unwrap_or("").to_string();
            Eintrag { name, ordner, groesse: e.get("size").and_then(|s| s.as_u64()).unwrap_or(0) }
        })
        .filter(|e| !e.name.is_empty())
        .collect())
}

/// Höchste Version unter den Ordnernamen (andere Ordner und Vorabversionen zählen nicht).
pub fn neueste(eintraege: &[Eintrag]) -> Option<Version> {
    eintraege.iter().filter(|e| e.ordner).filter_map(|e| Version::parse(&e.name).ok()).filter(|v| !v.is_prerelease()).max()
}

/// Unterordner einer Version für diese Plattform (`rj_update::platform()`).
pub fn ordner_for(platform: &str) -> Result<&'static str, String> {
    match platform {
        "windows-x86_64" => Ok("windows"),
        "linux-x86_64-ubuntu2404" => Ok("ubuntu2404"),
        "linux-x86_64" => Ok("ubuntu2604"), #[cfg(target_os = "macos")] "macos-aarch64" => Ok("macos"),
        other => Err(format!("Für diese Plattform ({other}) gibt es keine Pakete bei der Update-Quelle.")),
    }
}

/// Unterordner und Paketname des Programms für diese Plattform.
pub fn paket(version: &Version, platform: &str) -> Result<(&'static str, String), String> {
    let v = version.to_string();
    let ordner = ordner_for(platform)?;
    let name = match platform {
        "windows-x86_64" => format!("remotejoe-{v}-windows-x86_64.msi"),
        _ => format!("remotejoe-{v}-{platform}.tar.zst"),
    };
    Ok((ordner, name))
}

/// Optionale kleine Metadaten direkt laden. Nur 404 bedeutet „nicht vorhanden“.
/// Beim Freigabe-Link ist die Verfügbarkeit aus der Ordnerliste bereits bekannt.
pub fn metadaten(s: &Sitzung, dir: &str, name: &str, key: &ed25519_dalek::VerifyingKey,
                 limits: Limits, cancel: Option<&AtomicBool>) -> Result<Option<Vec<u8>>, String> {
    if !s.direkt() {
        return datei_geprueft(s, dir, name, key, limits, cancel, None).map(Some);
    }
    let Some(data) = s.direkt_laden(&format!("{dir}{name}"), &Control::new(limits, cancel))? else {
        return Ok(None);
    };
    let sig = s.datei(&format!("{dir}{}", rj_update::sign::SIG), limits, cancel, None)?;
    let sums = s.datei(&format!("{dir}{}", rj_update::sign::SUMS), limits, cancel, None)?;
    rj_update::sign::verify_package(key, &sums, &sig, name, &data).map_err(|e| e.to_string())?;
    Ok(Some(data))
}

/// Datei `name` aus dem Ablageordner `dir` (mit `/` am Ende) laden und prüfen: Signatur der `SHA256SUMS` des
/// Ordners mit `key`, dann die Prüfsumme der Datei.
pub fn datei_geprueft(
    s: &Sitzung,
    dir: &str,
    name: &str,
    key: &ed25519_dalek::VerifyingKey,
    limits: Limits,
    cancel: Option<&AtomicBool>,
    progress: Option<&AtomicU64>,
) -> Result<Vec<u8>, String> {
    let small = Limits { max_bytes: 1024 * 1024, ..limits };
    let sig = s.datei(&format!("{dir}{}", rj_update::sign::SIG), small, cancel, None)?;
    let sums = s.datei(&format!("{dir}{}", rj_update::sign::SUMS), small, cancel, None)?;
    rj_update::sign::verify(key, &sums, &sig).map_err(|e| format!("Signatur der Prüfsummen: {e}"))?;
    let want = rj_update::sign::sums_lookup(&sums, name).map_err(|e| e.to_string())?;
    let data = s.datei(&format!("{dir}{name}"), limits, cancel, progress)?;
    if rj_update::sign::sha256_hex(&data) != want {
        return Err("Prüfsumme des Pakets stimmt nicht – nichts installiert.".into());
    }
    Ok(data)
}

/// Paket laden und prüfen: Signatur der `SHA256SUMS` (eingebauter Update-Schlüssel), dann Prüfsumme.
pub fn laden_geprueft(
    s: &Sitzung,
    version: &Version,
    platform: &str,
    key: &ed25519_dalek::VerifyingKey,
    limits: Limits,
    cancel: Option<&AtomicBool>,
    progress: Option<&AtomicU64>,
) -> Result<(String, Vec<u8>), String> {
    let (ordner, name) = paket(version, platform)?;
    let data = datei_geprueft(s, &format!("/{version}/{ordner}/"), &name, key, limits, cancel, progress)?;
    Ok((name, data))
}

/// Releasenotes einer Version (`RELEASENOTES-<v>.md`), falls vorhanden.
pub fn notizen(s: &Sitzung, version: &Version, cancel: Option<&AtomicBool>) -> Option<String> {
    let lim = Limits { max_bytes: 256 * 1024, timeout: std::time::Duration::from_secs(20) };
    s.datei(&format!("/{version}/RELEASENOTES-{version}.md"), lim, cancel, None).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head><title>Private Seafile</title></head><body>
<form action="/d/a1b2c3/" method="post" id="share-passwd-form">
<input type="hidden" name="csrfmiddlewaretoken" value="Xy12abc">
<input type="hidden" name="token" value="a1b2c3" />
<input type="password" name="password" id="password" class="form-control" autofocus />
</form></body></html>"#;

    #[test]
    fn direct_source_needs_no_directory_login() {
        let s = Sitzung::anmelden("https://example.org/downloads/", "test", None).unwrap();
        assert_eq!(s.host(), "example.org");
        assert_eq!(s.link, "https://example.org/downloads");
        assert!(s.ordner("/", None).is_err());
        for url in ["https://user@example.org/files/", "https://example.org/a/../b", "https://example.org/d/bad/path", "https://example.org/files/?token=bad"] {
            assert!(Sitzung::anmelden(url, "test", None).is_err());
        }
        assert!(Sitzung::anmelden("http://example.org/downloads/", "test", None).is_err());
        assert!(Sitzung::anmelden("https://example.org/d/", "test", None).is_err());
    }

    #[test]
    fn direct_source_checks_metadata_and_package_without_listing() {
        use rj_update::sign;
        let key = sign::generate().unwrap();
        let sums = sign::sums_text(&[
            ("index.json".into(), sign::sha256_hex(b"index")),
            ("paket".into(), sign::sha256_hex(b"inhalt")),
            ("defekt".into(), sign::sha256_hex(b"anderer Inhalt")),
        ]);
        let sig = sign::sign(&key, sums.as_bytes());
        let base = test_server(vec![
            ("/repo/erweiterungen/SHA256SUMS.sig", Box::leak(sig.into_boxed_str())),
            ("/repo/erweiterungen/SHA256SUMS", Box::leak(sums.into_boxed_str())),
            ("/repo/erweiterungen/index.json", "index"),
            ("/repo/erweiterungen/paket", "inhalt"),
            ("/repo/erweiterungen/defekt", "inhalt"),
            ("/repo/erweiterungen/gesperrt", "401"),
        ]);
        let dir = "/erweiterungen/";
        let mut s = Sitzung::anmelden("https://example.org/repo/erweiterungen/", "test", None).unwrap();
        assert_eq!(s.link, "https://example.org/repo");
        assert_eq!(s.headers(), vec![("Authorization".to_string(), "Basic cmVtb3Rlam9lOnRlc3Q=".to_string())]);
        s.link = format!("{base}/repo");
        let read = |name| metadaten(&s, dir, name, &key.verifying_key(), Limits::default(), None);
        assert_eq!(read("index.json").unwrap().unwrap(), b"index");
        assert_eq!(read("fehlt").unwrap(), None);
        assert!(read("gesperrt").unwrap_err().contains("401"));
        assert!(read("../extern").is_err());
        assert!(read("defekt").is_err());
        let other = sign::generate().unwrap();
        assert!(metadaten(&s, dir, "index.json", &other.verifying_key(), Limits::default(), None).is_err());
        let data = datei_geprueft(&s, dir, "paket", &key.verifying_key(), Limits::default(), None, None).unwrap();
        assert_eq!(data, b"inhalt");
    }

    #[test]
    fn link_form_and_cookies() {
        assert_eq!(parse_link("https://ablage.example.org/d/a1b2c3/").unwrap(), ("https://ablage.example.org".into(), "a1b2c3".into()));
        assert!(parse_link("http://ablage.example.org/d/a1b2c3/").is_err());
        assert!(parse_link("https://ablage.example.org/seafdav/").is_err());
        assert!(is_password_form(PAGE));
        assert_eq!(field(PAGE, "csrfmiddlewaretoken").as_deref(), Some("Xy12abc"));
        assert_eq!(field(PAGE, "token").as_deref(), Some("a1b2c3"));
        assert_eq!(field(PAGE, "fehlt"), None);
        let mut c = Vec::new();
        merge_cookies(&mut c, &[("Set-Cookie".into(), "csrftoken=abc; Path=/; SameSite=Lax".into())]);
        merge_cookies(&mut c, &[("set-cookie".into(), "sessionid=s1; HttpOnly".into()), ("Set-Cookie".into(), "csrftoken=neu; Path=/".into())]);
        assert_eq!(c, vec![("sessionid".to_string(), "s1".to_string()), ("csrftoken".to_string(), "neu".to_string())]);
        assert_eq!(form_enc("a b&c=d/ä"), "a%20b%26c%3Dd%2F%C3%A4");
    }

    #[test]
    fn dirents_versions_and_packages() {
        let body = br#"{"dirent_list":[{"is_dir":true,"folder_name":"0.1.40","size":0},{"is_dir":true,"folder_name":"0.1.50","size":0},
            {"is_dir":true,"folder_name":"0.1.60-beta.1","size":0},{"is_dir":true,"folder_name":"alt","size":0},{"is_dir":false,"file_name":"0.1.99","size":3}]}"#;
        let e = parse_dirents(body).unwrap();
        assert_eq!(e.len(), 5);
        assert_eq!(neueste(&e).map(|v| v.to_string()).as_deref(), Some("0.1.50"));
        let v = Version::parse("0.1.50").unwrap();
        assert_eq!(paket(&v, "windows-x86_64").unwrap(), ("windows", "remotejoe-0.1.50-windows-x86_64.msi".into()));
        assert_eq!(paket(&v, "linux-x86_64-ubuntu2404").unwrap().0, "ubuntu2404");
        assert_eq!(paket(&v, "linux-x86_64").unwrap(), ("ubuntu2604", "remotejoe-0.1.50-linux-x86_64.tar.zst".into()));
        assert_eq!(paket(&v, "macos-aarch64").is_err(), !cfg!(target_os = "macos"), "macOS-Ordner nur im macOS-Bau");
        assert!(parse_dirents(b"{}").is_err());
    }

    /// Ordner fehlt (404 oder Seite statt Liste) ist kein Fehler; ein Netzfehler beim Auflisten oder Laden schon –
    /// mit Schritt und Rechner, nie als „fehlt“.
    #[test]
    fn listing_errors_are_errors_with_step_and_host() {
        let base = test_server(vec![
            ("/api/v2.1/share-links/tok/dirents/?path=/da/", r#"{"dirent_list":[{"is_dir":false,"file_name":"index.json","size":3}]}"#),
            ("/api/v2.1/share-links/tok/dirents/?path=/seite/", "<html>Seite</html>"),
            ("/api/v2.1/share-links/tok/dirents/?path=/kaputt/", "schliessen"),
            ("/d/tok/files/?p=%2Fkaputt%2Findex.json", "schliessen"),
        ]);
        let host = base.trim_start_matches("http://").to_string();
        let s = test_sitzung(&base);
        assert_eq!(s.ordner("/da/", None).unwrap().unwrap()[0].name, "index.json");
        assert_eq!(s.ordner("/fehlt/", None).unwrap(), None, "404");
        assert_eq!(s.ordner("/seite/", None).unwrap(), None, "Seite statt Liste");
        let e = s.ordner("/kaputt/", None).unwrap_err();
        assert!(e.starts_with(&format!("Fehler beim Auflisten von „/kaputt/“ auf {host}: Netzwerk:")), "{e}");
        let e = s.datei("/kaputt/index.json", Limits::default(), None, None).unwrap_err();
        assert!(e.starts_with(&format!("Fehler beim Laden von „index.json“ von {host}: ")), "{e}");
    }

    /// Nur von Hand (`--ignored`): echte Ablage, Kennwort aus dem Schlüsselbund (`dienst remotejoe-freigabe`),
    /// Link aus `RJ_ABLAGE_LINK`. Lädt und prüft das Paket für Ubuntu 26.04 der neuesten Version, installiert nichts.
    #[test]
    #[ignore]
    fn live_ablage_laden_und_pruefen() {
        let link = std::env::var("RJ_ABLAGE_LINK").expect("RJ_ABLAGE_LINK");
        let out = std::process::Command::new("secret-tool").args(["lookup", "dienst", "remotejoe-freigabe"]).output().unwrap();
        let pw = String::from_utf8(out.stdout).unwrap();
        assert!(!pw.is_empty(), "Kennwort im Schlüsselbund fehlt");
        let s = Sitzung::anmelden(&link, &pw, None).unwrap();
        let v = neueste(&s.ordner("/", None).unwrap().expect("Wurzel fehlt")).expect("keine Version");
        let key = rj_update::sign::public_key_from_text(crate::update::UPDATE_KEY).unwrap();
        let (name, data) = laden_geprueft(&s, &v, "linux-x86_64", &key, Limits::default(), None, None).unwrap();
        eprintln!("neueste Version {v}: {name}, {} Bytes, Signatur und Prüfsumme in Ordnung, {} Verbindung(en)", data.len(), s.verbindungen());
        assert!(Sitzung::anmelden(&link, "falsch", None).is_err(), "falsches Kennwort muss scheitern");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    #[test]
    fn macos_folder_and_package_name() {
        let v = Version::parse("0.1.81").unwrap();
        assert_eq!(rj_update::platform(), "macos-aarch64");
        assert_eq!(paket(&v, "macos-aarch64").unwrap(), ("macos", "remotejoe-0.1.81-macos-aarch64.tar.zst".into()));
    }
}

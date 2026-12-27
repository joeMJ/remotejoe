//! Unbekannte und geänderte Host-Schlüssel bei Hintergrundabfragen (Inventar, Befehlszeilen-Tickets, Dateiübertragung): Die Verbindung
//! wird abgelehnt, bevor Zugangsdaten gesendet werden. Was abgelehnt wurde, merkt sich diese Stelle, damit die Oberfläche
//! den Benutzer fragen kann: neuen Schlüssel übernehmen, nur dieses eine Mal annehmen oder nichts tun.
//!
//! Die Zustimmung gilt immer nur für den angezeigten Fingerabdruck. „Nur dieses Mal“ gilt für einen einzigen Vorgang
//! ([`einmal`] bzw. das Ticket dieses Vorgangs); gespeichert wird dabei nichts.

use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rj_ssh::known_hosts::{HostKeyQuestion, HostKeyStatus, KnownHosts};
use serde_json::{json, Value};

struct Offen {
    frage: HostKeyQuestion,
    seit: Instant,
    /// Eine Ansicht zeigt die Warnung schon.
    gezeigt: bool,
}

static OFFEN: Mutex<Vec<Offen>> = Mutex::new(Vec::new());

/// So lange hat die Ansicht, die abgefragt hat, um die Warnung selbst zu zeigen; danach zeigt sie das Hauptfenster.
const FRIST: Duration = Duration::from_secs(3);

thread_local! {
    static EINMAL: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn offen() -> std::sync::MutexGuard<'static, Vec<Offen>> {
    OFFEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Host-Schlüssel eines SSH-Servers je Schlüsselart lesen (ohne Anmeldung, nichts wird gespeichert):
/// `[{ algorithm, sha256, md5 }]`. Blockiert.
pub fn read(host: &str, port: u16) -> Result<Value, String> {
    let host = host.trim();
    if host.is_empty() || port == 0 {
        return Err("Server oder Port fehlt".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let keys = rt.block_on(rj_ssh::client::probe_host_keys(host, port, Duration::from_secs(8))).map_err(|e| e.to_string())?;
    Ok(keys.iter().map(|k| json!({ "algorithm": k.algorithm().to_string(), "sha256": rj_ssh::known_hosts::fingerprint(k), "md5": rj_ssh::known_hosts::fingerprint_md5(k) })).collect())
}

/// Vorgang mit Zustimmung „nur dieses Mal“ für genau diesen Fingerabdruck; gilt nur in diesem Faden und nur für `f`.
pub fn einmal<T>(fingerprint: Option<&str>, f: impl FnOnce() -> T) -> T {
    struct Zurueck(Option<String>);
    impl Drop for Zurueck {
        fn drop(&mut self) {
            EINMAL.with(|e| *e.borrow_mut() = self.0.take());
        }
    }
    let _zurueck = Zurueck(EINMAL.with(|e| std::mem::replace(&mut *e.borrow_mut(), fingerprint.filter(|f| !f.is_empty()).map(str::to_string))));
    f()
}

/// Fingerabdruck, dem für den laufenden Vorgang zugestimmt wurde.
pub fn zugestimmt() -> Option<String> {
    EINMAL.with(|e| e.borrow().clone())
}

/// Neue Verbindung zu dieser Adresse: Eine frühere Ablehnung ist überholt.
pub fn vergessen(host: &str, port: u16) {
    offen().retain(|o| o.frage.host != host || o.frage.port != port);
}

/// Unbekannter oder geänderter Schlüssel abgelehnt.
pub fn abgelehnt(q: &HostKeyQuestion) {
    let mut l = offen();
    l.retain(|o| o.frage.host != q.host || o.frage.port != q.port);
    l.push(Offen { frage: q.clone(), seit: Instant::now(), gezeigt: false });
}

/// Fehlertext der Ablehnung; er enthält Adresse und Fingerabdruck, daran erkennt ihn [`frage`] wieder.
pub fn fehlertext(q: &HostKeyQuestion) -> String {
    let reason = if q.status == HostKeyStatus::Unknown { "ist unbekannt" } else { "hat sich geändert" };
    format!("Der Host-Schlüssel von {}:{} {reason} ({} {}). Es wurde nichts abgefragt und kein Kennwort gesendet.", q.host, q.port, q.algorithm, q.fingerprint)
}

fn angaben(q: &HostKeyQuestion) -> Value {
    let vorher = match &q.status {
        HostKeyStatus::Changed { previous_fingerprint } => previous_fingerprint.as_str(),
        _ => "",
    };
    json!({ "unknown": q.status == HostKeyStatus::Unknown, "host": q.host, "port": q.port, "key_type": q.algorithm, "fingerprint": q.fingerprint, "previous": vorher })
}

/// Gehört ein Fehlertext zu einem abgelehnten Schlüssel? Dann die Angaben für die Warnung; sie gilt damit als gezeigt.
pub fn frage(text: &str) -> Option<Value> {
    let mut l = offen();
    let o = l.iter_mut().find(|o| text.contains(&o.frage.fingerprint) && text.contains(&format!("{}:{}", o.frage.host, o.frage.port)))?;
    o.gezeigt = true;
    Some(angaben(&o.frage))
}

/// Abgelehnte Schlüssel, die nach kurzer Frist keine Ansicht zeigt: jeder wird einmal gemeldet.
pub fn faellig() -> Vec<Value> {
    offen()
        .iter_mut()
        .filter(|o| !o.gezeigt && o.seit.elapsed() >= FRIST)
        .map(|o| {
            o.gezeigt = true;
            angaben(&o.frage)
        })
        .collect()
}

/// Neuen Schlüssel übernehmen: nur der zuletzt abgelehnte dieser Adresse, und nur mit dem angezeigten Fingerabdruck.
pub fn uebernehmen(known: &KnownHosts, host: &str, port: u16, fingerprint: &str) -> Result<(), String> {
    let key = {
        let l = offen();
        let o = l.iter().find(|o| o.frage.host == host && o.frage.port == port).ok_or("Dieser Schlüssel steht nicht mehr zur Entscheidung. Bitte erneut verbinden.")?;
        if o.frage.fingerprint != fingerprint {
            return Err("Das Gerät zeigt inzwischen einen anderen Schlüssel. Bitte erneut verbinden und prüfen.".into());
        }
        o.frage.key.clone()
    };
    known.remember_openssh(host, port, &key).map_err(|e| format!("Host-Schlüssel nicht speicherbar: {e}"))?;
    vergessen(host, port);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKyAnCq2Gk7BPfqYFQiNcGYgWfm4W8KibIapJ/jZJJGt";

    fn q(host: &str) -> HostKeyQuestion {
        HostKeyQuestion { host: host.into(), port: 22, algorithm: "ssh-ed25519".into(), fingerprint: format!("SHA256:{host}"), status: HostKeyStatus::Changed { previous_fingerprint: "SHA256:alt".into() }, key: ED.into() }
    }

    #[test]
    fn unbekannter_schluessel_erst_nach_bestaetigung() {
        let dir = tempfile::tempdir().unwrap();
        let known = KnownHosts::new(dir.path().join("known_hosts"));
        let mut q = q("198.51.100.73");
        q.status = HostKeyStatus::Unknown;
        abgelehnt(&q);
        let text = fehlertext(&q);
        assert!(text.contains("ist unbekannt") && rj_plugin_api::host_key_changed(&text));
        let info = frage(&text).unwrap();
        assert_eq!(info["unknown"], true);
        assert_eq!(info["previous"], "");
        assert!(!known.path().exists());
        uebernehmen(&known, &q.host, q.port, &q.fingerprint).unwrap();
        assert!(known.path().exists());
        assert!(frage(&text).is_none());
    }

    #[test]
    fn nur_der_angezeigte_schluessel() {
        let dir = tempfile::tempdir().unwrap();
        let known = KnownHosts::new(dir.path().join("known_hosts"));
        let q = q("198.51.100.71");
        abgelehnt(&q);
        assert!(frage("ein anderer Fehler").is_none());
        assert!(rj_plugin_api::host_key_changed(&fehlertext(&q)) && !rj_plugin_api::host_key_changed("Host-Schlüssel abgelehnt"));
        let v = frage(&format!("Einlesen: {}\nProtokoll", fehlertext(&q))).unwrap();
        assert_eq!((v["host"].as_str(), v["previous"].as_str()), (Some("198.51.100.71"), Some("SHA256:alt")));
        assert!(uebernehmen(&known, "198.51.100.71", 22, "SHA256:anderer").is_err());
        assert!(uebernehmen(&known, "198.51.100.72", 22, &q.fingerprint).is_err());
        assert!(!dir.path().join("known_hosts").exists(), "nichts gespeichert");
        uebernehmen(&known, "198.51.100.71", 22, &q.fingerprint).unwrap();
        assert!(std::fs::read_to_string(known.path()).unwrap().starts_with("198.51.100.71 ssh-ed25519 "));
        assert!(frage(&fehlertext(&q)).is_none(), "erledigt");
    }

    #[test]
    fn einmal_gilt_nur_fuer_den_vorgang() {
        assert_eq!(zugestimmt(), None);
        einmal(Some("SHA256:x"), || {
            assert_eq!(zugestimmt().as_deref(), Some("SHA256:x"));
            assert_eq!(std::thread::spawn(zugestimmt).join().unwrap(), None);
            einmal(None, || assert_eq!(zugestimmt(), None));
            assert_eq!(zugestimmt().as_deref(), Some("SHA256:x"));
        });
        assert_eq!(zugestimmt(), None);
    }
}

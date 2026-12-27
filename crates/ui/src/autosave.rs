//! Änderungen aus Erweiterungen von selbst speichern, Ungespeichertes vor dem Sperren sichern.
//!
//! Die Karten der Erweiterungen kennen kein eigenes „Speichern“ der Schlüsseldatenbank: Was dort übernommen wird, gilt
//! für den Benutzer als gespeichert. Mehrere Änderungen kurz nacheinander werden zusammengefasst, weil jedes Speichern
//! die Datei ganz schreibt.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::app::App;

/// So lange nach der letzten Änderung wird gespeichert …
const QUIET: Duration = Duration::from_secs(2);
/// … spätestens aber so lange nach der ersten.
const MAX_WAIT: Duration = Duration::from_secs(10);
/// Höchstens so oft legt ein Speichern von selbst auch eine Sicherung an. Sonst verdrängten viele kleine Änderungen die
/// älteren Sicherungen.
const BACKUP_EVERY: Duration = Duration::from_secs(600);

#[derive(Debug, Default)]
pub(crate) struct Autosave {
    first: Option<Instant>,
    last: Option<Instant>,
    backup: Option<Instant>,
}

impl Autosave {
    /// Eine Änderung ist zu speichern.
    pub(crate) fn request(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// Nichts mehr offen (gespeichert oder gesperrt).
    pub(crate) fn clear(&mut self) {
        self.first = None;
        self.last = None;
    }

    fn due(&self, now: Instant) -> bool {
        let since = |t: Option<Instant>, d: Duration| t.is_some_and(|t| now.saturating_duration_since(t) >= d);
        since(self.last, QUIET) || since(self.first, MAX_WAIT)
    }
}

impl App {
    /// Im Takt der Oberfläche: fällige Änderungen speichern. Ein Fehler wird einmal gemeldet; die Änderungen bleiben
    /// offen und kommen mit der nächsten Änderung, mit „Speichern“ oder vor dem Sperren wieder an die Reihe.
    pub(crate) fn autosave_tick(&mut self, now: Instant) -> Option<String> {
        if !self.autosave.due(now) {
            return None;
        }
        self.save_now(now)
    }

    /// Sofort speichern, was offen ist (z. B. nach dem Anlegen des Vorlagenordners), sonst wie beim Speichern von
    /// selbst: Fehlertext oder `None`.
    pub(crate) fn save_now(&mut self, now: Instant) -> Option<String> {
        self.autosave.clear();
        if !self.has_unsaved_changes() {
            return None;
        }
        let backup = self.autosave.backup.is_none_or(|t| now.saturating_duration_since(t) >= BACKUP_EVERY);
        let r: Value = serde_json::from_str(&self.save_as(None, backup)).unwrap_or_default();
        if r.get("conflict").is_some() {
            return Some("Die Schlüsseldatenbank wurde inzwischen von einem anderen Programm geändert".into());
        }
        if let Some(e) = r["error"].as_str() {
            return Some(e.to_string());
        }
        if backup && r["saved"] == true {
            self.autosave.backup = Some(now);
        }
        None
    }

    /// Vor dem Sperren oder Wechseln der Schlüsseldatenbank: Ungespeichertes speichern. Hat ein anderes Programm die
    /// Datei geändert, bleiben beide Fassungen erhalten (wie „Beide behalten“).
    pub(crate) fn save_before_closing(&mut self) -> Result<(), String> {
        if !self.has_unsaved_changes() {
            return Ok(());
        }
        let r: Value = serde_json::from_str(&self.save_with(Some("both"))).map_err(|e| e.to_string())?;
        match r["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::app_with_vault;
    use rj_core::config::IndexStorage;
    use rj_kdbx::Vault;
    use rj_plugin_api::{Host, HostExt};
    use serde_json::json;

    fn erweiterung_legt_ordner_an(app: &mut App, name: &str) {
        let mut idx = app.index.clone();
        let root = idx.root.id;
        assert_eq!(root, app.index.root.id);
        idx.root.children.push(rj_core::Node::Folder(rj_core::Folder::new(name)));
        (app as &mut dyn Host).index_apply(&idx, "Änderung einer Erweiterung").unwrap();
    }

    fn ordner(i: &rj_core::Index) -> Vec<String> {
        i.root.children.iter().map(|n| n.name().to_string()).collect()
    }

    #[test]
    fn aenderung_einer_erweiterung_wird_gebuendelt_gespeichert() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        let gespeichert = || ordner(&Vault::open(&path, key.clone(), IndexStorage::KdbxCustomData).unwrap().index().index);
        erweiterung_legt_ordner_an(&mut app, "Eins");
        let t = Instant::now();
        assert!(app.autosave_tick(t).is_none() && app.has_unsaved_changes(), "nicht bei jeder Änderung");
        erweiterung_legt_ordner_an(&mut app, "Zwei");
        assert!(app.autosave_tick(t + QUIET * 2).is_none());
        assert!(!app.has_unsaved_changes());
        assert!(gespeichert().contains(&"Eins".to_string()) && gespeichert().contains(&"Zwei".to_string()));
        // Eine Änderung am Baum von Hand bleibt bis „Speichern“ offen.
        let root = app.index.root.id;
        app.edit(&json!({ "op": "add", "parent": root, "kind": "folder", "name": "Hand" }).to_string());
        assert!(app.autosave_tick(t + Duration::from_secs(3600)).is_none() && app.has_unsaved_changes());
        // Auch dann, wenn eine Erweiterung nur etwas abfragt.
        (&mut app as &mut dyn Host).edit(json!({ "op": "logins" })).unwrap();
        assert!(app.autosave_tick(t + Duration::from_secs(3600)).is_none() && app.has_unsaved_changes());
    }

    /// „Erstellen“ des Vorlagenordners speichert sofort (keine Rückfrage beim Beenden); bei einer fremden Änderung
    /// der Datei bleibt es offen, und die Antwort nennt den Grund.
    #[test]
    fn vorlagenordner_erstellen_speichert_sofort() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        let r: Value = serde_json::from_str(&app.edit(&json!({ "op": "templates_folder_create" }).to_string())).unwrap();
        assert!(r["created"].as_u64().unwrap() > 0 && r["saved"] == true && r.get("save_error").is_none(), "{r}");
        assert!(!app.has_unsaved_changes());
        assert!(ordner(&Vault::open(&path, key.clone(), IndexStorage::KdbxCustomData).unwrap().index().index).contains(&"Templates".to_string()));
        // Nichts zu ergänzen: kein Speichern.
        let r: Value = serde_json::from_str(&app.edit(&json!({ "op": "templates_folder_create" }).to_string())).unwrap();
        assert!(r["created"] == 0 && r.get("saved").is_none(), "{r}");
        // Fremde Änderung der Datei: nicht gespeichert, Grund in `save_error`.
        let dir2 = tempfile::tempdir().unwrap();
        let (mut app2, path2, key2) = app_with_vault(dir2.path());
        app2.save_with(None);
        let mut fremd = Vault::open(&path2, key2, IndexStorage::KdbxCustomData).unwrap();
        let mut idx = fremd.index().index.clone();
        idx.root.children.push(rj_core::Node::Folder(rj_core::Folder::new("Fremd")));
        fremd.set_index(idx).unwrap();
        fremd.save(None).unwrap();
        let r: Value = serde_json::from_str(&app2.edit(&json!({ "op": "templates_folder_create" }).to_string())).unwrap();
        assert!(r["save_error"].as_str().is_some_and(|e| !e.is_empty()) && app2.has_unsaved_changes(), "{r}");
    }

    #[test]
    fn sperren_speichert_vorher() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        let root = app.index.root.id;
        app.edit(&json!({ "op": "add", "parent": root, "kind": "folder", "name": "Hand" }).to_string());
        app.lock(false).unwrap();
        assert!(app.locked && app.vault.is_none());
        assert!(ordner(&Vault::open(&path, key, IndexStorage::KdbxCustomData).unwrap().index().index).contains(&"Hand".to_string()));
    }

    #[test]
    fn sperre_nach_leerlauf_speichert_vorher() {
        use crate::sessions::UiEvent;
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        let root = app.index.root.id;
        app.edit(&json!({ "op": "add", "parent": root, "kind": "folder", "name": "Hand" }).to_string());
        let d = Duration::from_secs(61);
        app.idle = crate::idle::IdleWatch::new(1, Instant::now() - d, std::time::SystemTime::now() - d);
        let ev = app.poll();
        assert!(ev.iter().any(|e| matches!(e, UiEvent::Locked { .. })), "{ev:?}");
        assert!(ordner(&Vault::open(&path, key, IndexStorage::KdbxCustomData).unwrap().index().index).contains(&"Hand".to_string()));
    }

    #[test]
    fn sperren_behaelt_bei_fremder_aenderung_beide_fassungen() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = app_with_vault(dir.path());
        app.save_with(None);
        let mut fremd = Vault::open(&path, key.clone(), IndexStorage::KdbxCustomData).unwrap();
        let mut idx = fremd.index().index.clone();
        idx.root.children.push(rj_core::Node::Folder(rj_core::Folder::new("Fremd")));
        fremd.set_index(idx).unwrap();
        fremd.save(None).unwrap();
        erweiterung_legt_ordner_an(&mut app, "Eigen");
        // Von selbst wird bei einer fremden Änderung nichts entschieden, nur gemeldet.
        assert!(app.autosave_tick(Instant::now() + MAX_WAIT).is_some() && app.has_unsaved_changes());
        app.lock(false).unwrap();
        let v = Vault::open(&path, key, IndexStorage::KdbxCustomData).unwrap();
        assert!(ordner(&v.index().index).contains(&"Eigen".to_string()));
        assert!(rj_kdbx::index_store::read_backup(v.database(), "theirs").unwrap().contains("Fremd"), "fremde Fassung als Sicherung");
    }

    #[cfg(unix)]
    #[test]
    fn speicherfehler_sperrt_und_erhaelt_aenderungen() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, _key) = app_with_vault(dir.path());
        app.save_with(None);
        erweiterung_legt_ordner_an(&mut app, "Eigen");
        // Die Datei lässt sich nicht mehr schreiben: An ihrer Stelle steht ein Ordner.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        app.lock(false).unwrap();
        assert!(app.locked && app.vault.is_none() && app.has_unsaved_changes());
        let file = path.display().to_string();
        app.unlock(file.clone(), rj_core::Secret::from_str_exact("falsch"), None, false);
        app.poll();
        assert!(app.locked && app.vault.is_none() && app.has_unsaved_changes());
        app.unlock(file, rj_core::Secret::from_str_exact("Prüf ✓"), None, false);
        app.poll();
        assert!(!app.locked && app.has_unsaved_changes());
        assert!(ordner(&app.index).contains(&"Eigen".to_string()));
    }
}

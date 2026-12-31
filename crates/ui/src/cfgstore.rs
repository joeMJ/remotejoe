//! Lokale Archive nach Wurzel, Kennworteintrag und Ordner. Alte Dateien bleiben unverändert.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use rj_core::Secret;
use rj_kdbx::configstore::{random_password, ConfigStore};
use rj_kdbx::{CredentialData, KdfChoice};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::app::App;

/// Titel des Eintrags in der Haupt-KDBX.
pub const ENTRY_TITLE: &str = "Configuration Backup";
/// Titel desselben Eintrags bis 0.1.91; wird weiter gefunden und beim nächsten Speichern umbenannt.
pub const ENTRY_TITLE_OLD: &str = "Konfigsicherung";
/// Notiz des Eintrags (neu angelegt) und ihre Fassung bis 0.1.91 (wird mit umgestellt, wenn sie unverändert ist).
const ENTRY_NOTES: &str = "Kennwort der Configuration Backups je Ordner (Ordner daten/configuration-backup). Nicht ändern oder löschen – sonst lassen sich die Backups nicht mehr öffnen.";
const ENTRY_NOTES_OLD: &str = "Kennwort der Konfigsicherungen je Ordner (Ordner daten/konfigsicherung). Nicht ändern oder löschen – sonst lassen sich die Sicherungen nicht mehr öffnen.";

/// Ordner der Ablagen im Datenordner und sein Name bis 0.1.91.
const STORE_DIR: &str = "configuration-backup";
const STORE_DIR_OLD: &str = "konfigsicherung";

fn archive_path(data: &std::path::Path, root: Uuid, entry: Uuid, folder: Uuid) -> PathBuf {
    data.join(STORE_DIR).join(root.simple().to_string()).join(entry.simple().to_string())
        .join(format!("{}.kdbx", folder.simple()))
}

/// Nur einen eindeutigen Altbestand berücksichtigen. Keine Umbenennung beim Lesen.
fn legacy_path(data: &std::path::Path, folder: Uuid) -> Option<PathBuf> {
    let tag = format!(" [{}].kdbx", &folder.simple().to_string()[..8]);
    let mut found = None;
    for dir in [STORE_DIR, STORE_DIR_OLD] {
        let entries = match std::fs::read_dir(data.join(dir)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        for item in entries {
            let item = item.ok()?;
            if item.file_name().to_string_lossy().ends_with(&tag) && item.file_type().ok()?.is_file() {
                if found.is_some() { return None; }
                found = Some(item.path());
            }
        }
    }
    found
}

#[derive(Default)]
pub struct CfgStores {
    open: Mutex<HashMap<u64, ConfigStore>>,
    next: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl CfgStores {
    /// Geöffnete Ablage verwahren; liefert den Griff.
    pub fn put(&self, store: ConfigStore) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.open).insert(id, store);
        id
    }

    pub fn close(&self, handle: u64) {
        lock(&self.open).remove(&handle);
    }

    pub fn clear(&self) {
        lock(&self.open).clear();
    }

    /// Operation auf einer geöffneten Ablage (aus beliebigen Fäden).
    pub fn call(&self, op: &str, a: &Value) -> Result<Value, String> {
        let handle = a["handle"].as_u64().unwrap_or(0);
        let mut tab = lock(&self.open);
        let store = tab.get_mut(&handle).ok_or("Konfigurationsspeicher nicht geöffnet")?;
        let device = || a["device"].as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| "Gerät fehlt".to_string());
        match op {
            "cfgstore_add" => {
                let d = device()?;
                let s = |k: &str| a[k].as_str().unwrap_or_default();
                let changed = store.add_with_refresh(
                    d, s("group"), s("title"), s("url"), s("series"), s("stamp"), s("reason"), s("text"),
                    a["keep"].as_u64().unwrap_or(5) as usize, a["refresh_latest"].as_str(),
                );
                Ok(json!({ "changed": changed, "stands": store.stands(d).len() }))
            }
            "cfgstore_save" => store.save().map(|size| json!({ "size": size })).map_err(|e| e.to_string()),
            "cfgstore_devices" => Ok(json!(store.devices())),
            "cfgstore_stands" => {
                let d = device()?;
                Ok(json!(store.stands(d).into_iter().map(|s| json!({ "name": s.name, "size": s.size, "reason": s.reason })).collect::<Vec<_>>()))
            }
            "cfgstore_checked" => Ok(json!(store.checked(device()?))),
            "cfgstore_text" => Ok(json!(store.text(device()?, a["name"].as_str().unwrap_or_default()))),
            _ => Err(format!("Unbekannte Operation „{op}“")),
        }
    }
}

impl App {
    /// Eintrag „Configuration Backup“ der Haupt-KDBX (in der Gruppe `remotejoe`) und ob er noch den Titel
    /// aus Version 0.1.91 trägt. Ohne Bindung muss genau ein Kandidat vorliegen.
    fn cfgstore_entry(&self) -> Option<(Uuid, bool)> {
        let v = self.vault.as_ref()?;
        let own: Vec<_> = v.entries().into_iter().filter(|e| e.group_path.first().map(String::as_str) == Some(rj_kdbx::GROUP_NAME)).collect();
        if let Some(id) = self.index.archive_entry {
            return own.iter().find(|e| e.uuid == id).map(|e| (id, e.title == ENTRY_TITLE_OLD));
        }
        let mut matches = own.iter().filter(|e| e.title == ENTRY_TITLE || e.title == ENTRY_TITLE_OLD);
        let first = matches.next()?;
        matches.next().is_none().then_some((first.uuid, first.title == ENTRY_TITLE_OLD))
    }

    pub(crate) fn bind_archive(&mut self) -> Result<(), String> {
        if self.index.archive_entry.is_none() {
            if let Some((id, _)) = self.cfgstore_entry() {
                let mut idx = self.index.clone();
                idx.archive_entry = Some(id);
                self.vault.as_mut().unwrap().set_index(idx.clone()).map_err(|e| e.to_string())?;
                self.index = idx;
            }
        }
        Ok(())
    }

    /// Kennwort der Ablagen aus dem Eintrag der Haupt-KDBX (neuer oder alter Titel).
    fn cfgstore_password(&self) -> Option<Secret> {
        let (uuid, _) = self.cfgstore_entry()?;
        Some(self.vault.as_ref()?.credential(uuid)?.data.password)
    }

    /// Eintrag mit dem alten Titel auf „Configuration Backup“ umstellen (Kennwort und Benutzer
    /// bleiben; die Notiz nur, wenn sie noch die vorgegebene ist). Geschieht vor jedem Speichern der Haupt-KDBX, die
    /// Änderung steht also mit dem nächsten Speichern in der Datei. `true`, wenn umgestellt wurde.
    pub(crate) fn cfgstore_rename_old_entry(&mut self) -> bool {
        let Some((uuid, true)) = self.cfgstore_entry() else { return false };
        let Some(v) = self.vault.as_mut() else { return false };
        let Some(c) = v.credential(uuid) else { return false };
        let mut data = c.data;
        data.title = ENTRY_TITLE.into();
        // Ganz alte Einträge nennen „je Standort“ statt „je Ordner“.
        if data.notes.as_deref().is_some_and(|n| n == ENTRY_NOTES_OLD || n.starts_with("Kennwort der Konfigsicherungen je Standort")) {
            data.notes = Some(ENTRY_NOTES.into());
        }
        v.update_credential(uuid, data).is_ok()
    }

    /// Eintrag „Configuration Backup“ anlegen, falls er fehlt (die Haupt-KDBX wird dabei gespeichert).
    pub(crate) fn cfgstore_ensure_entry(&mut self) -> Result<(), String> {
        if self.cfgstore_password().is_some() {
            return Ok(());
        }
        let pw = Secret::from_str_exact(&random_password());
        let v = self.vault.as_mut().ok_or("Die Schlüsseldatenbank ist nicht geöffnet")?;
        if v.index().read_only { return Err("Die Schlüsseldatenbank ist schreibgeschützt".into()); }
        if self.index.archive_entry.is_none() && v.entries().iter().any(|e| {
            e.group_path.first().map(String::as_str) == Some(rj_kdbx::GROUP_NAME)
                && (e.title == ENTRY_TITLE || e.title == ENTRY_TITLE_OLD)
        }) {
            return Err("Mehrere Sicherungseinträge vorhanden. Bitte die Zuordnung prüfen.".into());
        }
        let id = v.add_credential(CredentialData {
            title: ENTRY_TITLE.into(),
            username: "remotejoe".into(),
            password: pw,
            notes: Some(ENTRY_NOTES.into()),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        let mut idx = self.index.clone();
        idx.archive_entry = Some(id);
        v.set_index(idx.clone()).map_err(|e| e.to_string())?;
        self.index = idx;
        self.save().map_err(|e| format!("Haupt-KDBX konnte nicht gespeichert werden: {e}"))?;
        Ok(())
    }

    fn archive_location(&self, folder: Uuid) -> Result<(PathBuf, Option<ConfigStore>), String> {
        let data = rj_core::config::data_dir().ok_or("Datenordner unbekannt")?;
        self.archive_location_in(&data, folder)
    }

    fn archive_location_in(&self, data: &std::path::Path, folder: Uuid) -> Result<(PathBuf, Option<ConfigStore>), String> {
        let Some((entry, _)) = self.cfgstore_entry() else { return Ok((data.join(STORE_DIR), None)) };
        let path = archive_path(data, self.index.root.id, entry, folder);
        if path.try_exists().map_err(|e| e.to_string())? {
            return Ok((path, None));
        }
        let legacy = legacy_path(data, folder).and_then(|old| {
            let mut store = ConfigStore::open_or_create(&old, &self.cfgstore_password()?, KdfChoice::RandomKey, "").ok()?;
            let targets = rj_core::edit::targets_below(&self.index, folder);
            if !store.devices().iter().any(|id| targets.contains(id)) { return None; }
            store.save_as_new(path.clone());
            Some(store)
        });
        Ok((path, legacy))
    }

    pub(crate) fn cfgstore_state(&self, folder: Uuid, _name: &str) -> Result<Value, String> {
        let (path, legacy) = self.archive_location(folder)?;
        let needs = self.cfgstore_password().is_none();
        Ok(json!({ "path": path.to_string_lossy(), "exists": !needs && (path.is_file() || legacy.is_some()), "needs_entry": needs }))
    }

    pub(crate) fn cfgstore_open(&self, folder: Uuid, name: &str, create: bool) -> Result<Option<u64>, String> {
        if self.cfgstore_password().is_none() && !create { return Ok(None); }
        let pw = self.cfgstore_password().ok_or("Eintrag „Configuration Backup“ fehlt in der KDBX")?;
        let v = self.vault.as_ref().ok_or("Datenbank geschlossen")?;
        if create && (v.index().read_only || self.cfgstore_entry().is_some_and(|(id, _)| v.created_this_session(id) && v.pending_entry_changes() != 0)) {
            return Err("Bitte zuerst die Haupt-KDBX speichern".into());
        }
        let (path, legacy) = self.archive_location(folder)?;
        if let Some(store) = legacy { return Ok(Some(self.cfgstores.put(store))); }
        if !path.try_exists().map_err(|e| e.to_string())? && !create { return Ok(None); }
        let store = ConfigStore::open_or_create(&path, &pw, KdfChoice::RandomKey, &format!("Configuration Backup {name}")).map_err(|e| e.to_string())?;
        Ok(Some(self.cfgstores.put(store)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_archives_and_no_rename_on_read() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path();
        let root = Uuid::new_v4();
        let entry = Uuid::new_v4();
        let folder = Uuid::from_u128(1);
        let path = archive_path(data, root, entry, folder);
        assert_ne!(path, archive_path(data, root, entry, Uuid::from_u128(2)));
        assert_ne!(path, archive_path(data, root, Uuid::new_v4(), folder));
        assert_ne!(path, archive_path(data, Uuid::new_v4(), entry, folder));
        let old = data.join(STORE_DIR_OLD);
        std::fs::create_dir(&old).unwrap();
        let file = old.join("A [00000000].kdbx");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(legacy_path(data, folder), Some(file.clone()));
        std::fs::write(old.join("B [00000000].kdbx"), b"y").unwrap();
        assert_eq!(legacy_path(data, folder), None);
        assert_eq!(std::fs::read(file).unwrap(), b"x");
    }

    #[test]
    fn copied_database_ignores_foreign_local_archive() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (mut app, path, key) = crate::testing::app_with_vault(a.path());
        app.config_path = None;
        app.cfgstore_ensure_entry().unwrap();
        let copy = b.path().join("copy.kdbx");
        std::fs::copy(path, &copy).unwrap();
        let v = rj_kdbx::Vault::open(&copy, key, rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        app.index = v.index().index.clone();
        app.vault = Some(v);
        let id = app.index.root.id;
        let old = b.path().join(STORE_DIR).join(format!("Test [{}].kdbx", &id.simple().to_string()[..8]));
        let foreign = Secret::from_str_exact(&random_password());
        ConfigStore::open_or_create(&old, &foreign, KdfChoice::Weak, "Test").unwrap().save().unwrap();
        let before = std::fs::read(&old).unwrap();
        let (new, legacy) = app.archive_location_in(b.path(), id).unwrap();
        assert_ne!(new, old);
        assert!(legacy.is_none());
        let pw = app.cfgstore_password().unwrap();
        ConfigStore::open_or_create(&new, &pw, KdfChoice::Weak, "Test").unwrap().save().unwrap();
        assert!(ConfigStore::open_or_create(&new, &pw, KdfChoice::Weak, "Test").is_ok());
        assert_eq!(std::fs::read(old).unwrap(), before);
    }

    /// Schlüsseldatenbank mit dem Eintrag, wie ihn remotejoe bis 0.1.91 angelegt hat: Der Eintrag
    /// wird weiter gefunden, eine damit geschriebene Ablage bleibt lesbar, und beim nächsten Speichern heißt er
    /// „Configuration Backup“ – auch nach dem Wiederöffnen der Datei, ohne dass ein zweiter Eintrag entsteht.
    #[test]
    fn old_entry_is_found_renamed_on_save_and_backups_stay_readable() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, path, key) = crate::testing::app_with_vault(dir.path());
        app.config_path = None;
        let pw = Secret::from_str_exact(&random_password());
        let old = app
            .vault
            .as_mut()
            .unwrap()
            .add_credential(CredentialData { title: ENTRY_TITLE_OLD.into(), username: "remotejoe".into(), password: pw.clone(), notes: Some(ENTRY_NOTES_OLD.into()), ..Default::default() })
            .unwrap();
        app.vault.as_mut().unwrap().save(None).unwrap();
        // Ablage, wie sie mit dem alten Eintrag entstanden ist.
        let store = dir.path().join("Ordner Test [12345678].kdbx");
        let dev = Uuid::from_u128(7);
        let mut s = ConfigStore::open_or_create(&store, &pw, KdfChoice::Weak, "Konfigsicherung Ordner Test").unwrap();
        assert!(s.add(dev, "Switches", "SW-EG", "ssh://192.0.2.240", "Serie-A", "2026-11-16_10-00-00", "manuell", "hostname SW-EG\nvlan 1\n", 5));
        s.save().unwrap();
        drop(s);

        // Vor dem Speichern: alter Titel, aber gefunden; kein „Eintrag fehlt“.
        assert_eq!(app.cfgstore_entry(), Some((old, true)));
        assert_eq!(app.cfgstore_password().unwrap().as_str(), pw.as_str());
        assert!(app.cfgstore_ensure_entry().is_ok());
        assert_eq!(app.vault.as_ref().unwrap().entries().len(), 1, "kein zweiter Eintrag");

        // Speichern stellt den Titel um; Kennwort und Benutzer bleiben.
        assert!(app.save().unwrap());
        assert_eq!(app.cfgstore_entry(), Some((old, false)));
        let c = app.vault.as_ref().unwrap().credential(old).unwrap();
        assert_eq!((c.data.title.as_str(), c.data.username.as_str(), c.data.notes.as_deref()), (ENTRY_TITLE, "remotejoe", Some(ENTRY_NOTES)));
        assert_eq!(c.data.password.as_str(), pw.as_str());
        assert!(!app.cfgstore_rename_old_entry(), "nur einmal");

        // Wieder geöffnet: neuer Titel in der Datei, die alte Ablage lässt sich mit dem Kennwort des Eintrags lesen.
        let v = rj_kdbx::Vault::open(&path, key, rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        let titles: Vec<String> = v.entries().into_iter().map(|e| e.title).collect();
        assert_eq!(titles, vec![ENTRY_TITLE.to_string()]);
        app.vault = Some(v);
        let again = ConfigStore::open_or_create(&store, &app.cfgstore_password().unwrap(), KdfChoice::Weak, "x").unwrap();
        assert_eq!(again.text(dev, &again.stands(dev)[0].name).as_deref(), Some("hostname SW-EG\nvlan 1\n"));
    }
}

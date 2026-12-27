//! Configuration Backup: verschlüsselte Ablage von Gerätekonfigurationen je Ordner in einer eigenen KDBX
//! (`daten/configuration-backup/<Name> [<ID>].kdbx`, siehe [`rj_kdbx::configstore`]). Das Kennwort dieser Dateien liegt
//! als ein einziger Eintrag „Configuration Backup“ in der Haupt-KDBX; er wird einmalig nach Rückfrage angelegt.
//! Bis 0.1.91 hießen Eintrag und Ordner „Konfigsicherung“ bzw. `daten/konfigsicherung`: Ein solcher Eintrag wird weiter
//! gefunden und beim nächsten Speichern umbenannt, ein solcher Ordner beim ersten Zugriff. Erweiterungen bekommen Griffe
//! auf geöffnete Ablagen, nie das Kennwort.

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

/// Ordner der Ablagen unter `data`. Gibt es nur den Ordner mit dem alten Namen, wird er umbenannt; gelingt das nicht
/// (Datei in Benutzung, Rechte), gilt der alte weiter, damit vorhandene Ablagen erreichbar bleiben.
fn store_dir_in(data: &std::path::Path) -> PathBuf {
    let (new, old) = (data.join(STORE_DIR), data.join(STORE_DIR_OLD));
    if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
        return old;
    }
    new
}

#[derive(Default)]
pub struct CfgStores {
    open: Mutex<HashMap<u64, ConfigStore>>,
    next: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Dateiname ohne Zeichen, die Windows nicht erlaubt.
fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() { "Ordner".into() } else { t }
}

/// Datei des Ordners `folder` (Name `name`); eine vorhandene Datei mit derselben Kennung, aber altem Namen wird
/// umbenannt.
pub fn store_path(folder: Uuid, name: &str) -> Option<PathBuf> {
    let dir = store_dir_in(&rj_core::config::data_dir()?);
    let tag = format!(" [{}].kdbx", &folder.simple().to_string()[..8]);
    let want = dir.join(format!("{}{tag}", safe_name(name)));
    if !want.exists() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().ends_with(&tag) {
                    let _ = std::fs::rename(e.path(), &want);
                    break;
                }
            }
        }
    }
    Some(want)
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
                let changed = store.add(d, s("group"), s("title"), s("url"), s("series"), s("stamp"), s("reason"), s("text"), a["keep"].as_u64().unwrap_or(5) as usize);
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
    /// Eintrag „Configuration Backup“ der Haupt-KDBX (in der Gruppe `remotejoe`) und ob er noch den alten Titel
    /// „Konfigsicherung“ trägt. Gibt es beide, gilt der mit dem neuen Titel.
    fn cfgstore_entry(&self) -> Option<(Uuid, bool)> {
        let v = self.vault.as_ref()?;
        let own: Vec<_> = v.entries().into_iter().filter(|e| e.group_path.first().map(String::as_str) == Some(rj_kdbx::GROUP_NAME)).collect();
        if let Some(e) = own.iter().find(|e| e.title == ENTRY_TITLE) {
            return Some((e.uuid, false));
        }
        own.iter().find(|e| e.title == ENTRY_TITLE_OLD).map(|e| (e.uuid, true))
    }

    /// Kennwort der Ablagen aus dem Eintrag der Haupt-KDBX (neuer oder alter Titel).
    fn cfgstore_password(&self) -> Option<Secret> {
        let (uuid, _) = self.cfgstore_entry()?;
        Some(self.vault.as_ref()?.credential(uuid)?.data.password)
    }

    /// Eintrag mit dem alten Titel „Konfigsicherung“ auf „Configuration Backup“ umstellen (Kennwort und Benutzer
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
        v.add_credential(CredentialData {
            title: ENTRY_TITLE.into(),
            username: "remotejoe".into(),
            password: pw,
            notes: Some(ENTRY_NOTES.into()),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        self.save().map_err(|e| format!("Haupt-KDBX konnte nicht gespeichert werden: {e}"))?;
        Ok(())
    }

    /// Stand für die Oberfläche: Datei, ob sie schon existiert, ob der Eintrag in der Haupt-KDBX fehlt.
    pub(crate) fn cfgstore_state(&self, folder: Uuid, name: &str) -> Result<Value, String> {
        let path = store_path(folder, name).ok_or("Datenordner unbekannt")?;
        Ok(json!({ "path": path.to_string_lossy(), "exists": path.exists(), "needs_entry": self.cfgstore_password().is_none() }))
    }

    /// Ablage eines Ordners öffnen (`create`: auch anlegen); `None`, wenn es sie nicht gibt und nicht angelegt wird.
    pub(crate) fn cfgstore_open(&self, folder: Uuid, name: &str, create: bool) -> Result<Option<u64>, String> {
        let path = store_path(folder, name).ok_or("Datenordner unbekannt")?;
        if !path.exists() && !create {
            return Ok(None);
        }
        let pw = self.cfgstore_password().ok_or("Eintrag „Configuration Backup“ fehlt in der KDBX")?;
        let store = ConfigStore::open_or_create(&path, &pw, KdfChoice::RandomKey, &format!("Configuration Backup {name}")).map_err(|e| e.to_string())?;
        Ok(Some(self.cfgstores.put(store)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ordner mit dem Namen bis 0.1.91 (`konfigsicherung`): Er wird beim ersten Zugriff umbenannt, die Dateien darin
    /// bleiben; danach und ohne alten Ordner gilt der neue Name.
    #[test]
    fn old_store_dir_is_renamed_with_its_files() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(store_dir_in(data.path()), data.path().join(STORE_DIR), "ohne Ordner: neuer Name, nichts angelegt");
        assert!(!data.path().join(STORE_DIR).exists());
        let old = data.path().join(STORE_DIR_OLD);
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("Standort A [12345678].kdbx"), b"x").unwrap();
        let dir = store_dir_in(data.path());
        assert_eq!(dir, data.path().join(STORE_DIR));
        assert!(!old.exists(), "alter Ordner ist weg");
        assert_eq!(std::fs::read(dir.join("Standort A [12345678].kdbx")).unwrap(), b"x");
        assert_eq!(store_dir_in(data.path()), dir, "zweiter Zugriff ändert nichts");
    }

    /// Schlüsseldatenbank mit dem Eintrag, wie ihn remotejoe bis 0.1.91 angelegt hat („Konfigsicherung“): Der Eintrag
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

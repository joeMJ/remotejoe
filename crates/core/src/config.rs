//! Programmkonfiguration (`config.toml`). Enthält nie Kennwörter.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::charset::{validate_utf8, Utf8Error};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Konfiguration konnte nicht gelesen werden: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Utf8(#[from] Utf8Error),
    #[error("Konfiguration fehlerhaft: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("Konfiguration nicht speicherbar: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Ablageort des Index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndexStorage {
    /// In der KDBX als Datenbank-`CustomData`.
    #[default]
    KdbxCustomData,
    /// Nur für den Import einer früheren verschlüsselten Datei neben der KDBX (`<name>.rjindex`).
    IndexFile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pfad der KDBX-Datei.
    pub kdbx_path: Option<PathBuf>,
    /// Optionale Schlüsseldatei.
    pub key_file: Option<PathBuf>,
    pub index_storage: IndexStorage,
    /// Allgemein: Sitzungen und Ziele (#78).
    pub general: GeneralSettings,
    pub window: WindowState,
    pub connection: ConnectionDefaults,
    pub security: SecurityDefaults,
    /// Schrift und Farben des SSH-Terminals.
    pub terminal: crate::termcolors::TerminalSettings,
    /// Update-Einstellungen (Quelle fest: GitHub).
    pub update: UpdateSettings,
    /// Farbschema und Fokusrahmen.
    pub appearance: AppearanceSettings,
    /// Zuschaltbare Funktionen.
    pub features: FeatureSettings,
    /// Sicherungen der KDBX.
    pub backup: BackupSettings,
    /// Zwischenspeicher der Web-Profile.
    pub web_cache: WebCacheSettings,
}

/// Allgemeine Einstellungen (Bereich „Sitzungen und Ziele“).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// Nach einem gewollten Ende der Sitzung am Ziel (exit, logout, Abmelden): `keep` = Tab offen lassen
    /// (Wiederverbinden), `close` = Tab schließen. Abbrüche lassen den Tab immer offen.
    pub session_end: String,
    /// Neue Ziele: „Übersichtsseite bei Einfachklick nicht öffnen“ vorbelegen.
    pub new_target_no_overview: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        GeneralSettings { session_end: "keep".into(), new_target_no_overview: false }
    }
}

impl GeneralSettings {
    pub fn close_on_end(&self) -> bool {
        self.session_end == "close"
    }
}

/// Zwischenspeicher der Web-Profile (`daten/web-profile/<Ziel>`): Grenze je Ziel und Aufbewahrung. Anmeldung
/// (Cookies, Speicher der Seite) und angenommene Zertifikate bleiben beim Aufräumen erhalten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebCacheSettings {
    /// Höchstens so viele MB Zwischenspeicher je Ziel.
    pub limit_mb: u32,
    /// Ziele, die so viele Tage nicht geöffnet wurden, verlieren ihren Zwischenspeicher; Profile gelöschter Ziele
    /// werden nach dieser Zeit ganz entfernt.
    pub keep_days: u32,
}

impl Default for WebCacheSettings {
    fn default() -> Self {
        WebCacheSettings { limit_mb: 50, keep_days: 7 }
    }
}

/// Sicherungen der KDBX (siehe [`crate::backup`]): nach jedem Speichern und vor jedem Update, im Ordner
/// `Sicherungen` neben der KDBX und wahlweise an einem zweiten Ort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub enabled: bool,
    /// Neueste Sicherungen, die bleiben.
    pub keep_last: u32,
    /// Dazu die erste Sicherung jedes der letzten so vielen Tage.
    pub keep_days: u32,
    /// Sicherungen vor einem Update, die bleiben.
    pub keep_update: u32,
    /// Zusätzlich an einen zweiten Ort sichern (z. B. NAS).
    pub second_enabled: bool,
    pub second_dir: String,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings { enabled: true, keep_last: 10, keep_days: 7, keep_update: 3, second_enabled: false, second_dir: String::new() }
    }
}

impl BackupSettings {
    pub fn retention(&self) -> crate::backup::Retention {
        crate::backup::Retention { keep_last: self.keep_last as usize, keep_days: self.keep_days as usize, keep_update: self.keep_update as usize }
    }
}

/// Zuschaltbare Funktionen des Kerns und – unter `extra` – die Einstellungen von Erweiterungen (Plugins). Der Kern
/// deutet die Zusatzschlüssel nicht; sie bleiben beim Laden und Speichern erhalten (auch ohne die Erweiterung).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeatureSettings {
    /// Claude-Anbindung (MCP), Vorgabe aus.
    pub mcp: bool,
    /// Adressen (IP, MAC) bzw. Seriennummern gegenüber Claude ausblenden.
    pub mcp_hide_addresses: bool,
    pub mcp_hide_serials: bool,
    /// Für Claude freigegebene Ordner und Anmeldeobjekte, je Schlüsseldatenbank (Pfad → IDs).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mcp_folders: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub mcp_logins: std::collections::BTreeMap<String, Vec<String>>,
    /// Seit 0.1.82 ohne Wirkung (Diagnoseprotokoll entfernt); bleibt nur, damit alte Einstellungsdateien lesbar sind.
    pub diag: bool,
    /// Einstellungen von Erweiterungen (Schlüssel → Wert), unverändert durchgereicht.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, toml::Value>,
}

impl Default for FeatureSettings {
    fn default() -> Self {
        FeatureSettings { mcp: false, mcp_hide_addresses: false, mcp_hide_serials: false, mcp_folders: Default::default(), mcp_logins: Default::default(), diag: false, extra: Default::default() }
    }
}

impl FeatureSettings {
    /// Einstellungen einer Erweiterung als Struktur (Schlüssel aus `extra`; fehlende Schlüssel = Vorgaben der Struktur).
    pub fn section<T: serde::de::DeserializeOwned + Default>(&self) -> T {
        let table = toml::Value::Table(self.extra.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        table.try_into().unwrap_or_default()
    }

    /// Einstellungen einer Erweiterung ablegen: ihre Schlüssel ersetzen die bisherigen in `extra`.
    pub fn set_section<T: serde::Serialize>(&mut self, value: &T) {
        if let Ok(toml::Value::Table(t)) = toml::Value::try_from(value) {
            for (k, v) in t {
                self.extra.insert(k, v);
            }
        }
    }
}

/// Darstellung: Farbschema (`system`, `hell`, `dunkel`, `eingebaut:<Name>` oder `datei:<Name>` für eine eigene Palette)
/// und der Rahmen um die Sitzung mit dem Tastaturfokus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub scheme: String,
    pub focus_frame: bool,
    /// Bei `scheme = system`: Palette im hellen bzw. dunklen Modus des Systems
    /// (`system` = Farben des Desktops, sonst eine Kennung wie bei `scheme`).
    pub light_theme: String,
    pub dark_theme: String,
    /// Größe des Eintragbaums: `klein`, `mittel` oder `gross` (Zeilenhöhe, Symbole, Schrift).
    pub tree_size: String,
    /// Farbstil der Symbole: `einheitlich` oder `je_typ`.
    pub icon_style: String,
    /// Eigene Symbolfarben je Art (`rdp`, `ssh`, …, `folder` → `#rrggbb`); leer = dem Theme folgen.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub icon_colors: std::collections::BTreeMap<String, String>,
    /// Runde Fensterecken (Linux; unter Windows 11 rundet das System). Wirkt nach einem Neustart.
    pub round_corners: bool,
    /// Ordner „Favoriten“ oben im Baum.
    pub show_favorites: bool,
    /// „Inhalt alphabetisch sortieren“: Unterordner vor Zielen.
    pub sort_folders_first: bool,
    /// „Inhalt alphabetisch sortieren“: Ordner, die eine Erweiterung als gruppiert meldet, vor den übrigen.
    pub grouped_first: bool,
    /// Gäste von Hypervisoren (Proxmox, Hyper-V) beim Aufklappen im Baum live abfragen; je Ziel überschreibbar
    /// (`Settings::live_guests`). Aus: Aufklappen zeigt nur Einträge, die eine Erweiterung darunter meldet.
    pub live_guests: bool,
    /// Vorgabe für neue Ziele und Ordner: Symbolfarbe (Name aus `ICON_COLORS`, leer = Design). Ab 0.1.85.
    #[serde(default)]
    pub new_icon_color: String,
    /// Vorgabe für neue Ordner: Symbol (`fa:<Name>` bzw. `eigen:<Datei>`, leer = Ordner). Ab 0.1.85.
    #[serde(default)]
    pub new_folder_icon: String,
    /// Zielbereich (F9-Block) angeheftet; sonst klappt er ein und öffnet beim Überfahren der Registerkarte „Ziele“.
    pub tree_pinned: bool,
    /// Verzögerung beim Aufklappen (Verweilen über „Ziele“) und Zuklappen (nach dem Verlassen), in Millisekunden.
    pub flyout_open_ms: u32,
    pub flyout_close_ms: u32,
    /// Hinweise beim ersten Start („Nicht mehr anzeigen“).
    pub first_hints_off: bool,
    /// Zuletzt gezeigte Releasenotes (Programmversion); leer = noch nie.
    pub notes_seen: String,
    /// Zuletzt gezeigter Stand der Releasenotes der Erweiterungen (erste Überschrift); leer = noch nie.
    pub ext_notes_seen: String,
    /// Suche im Zielbaum: erst ab so vielen Zeichen (Enter sucht immer), nur mit Enter oder schon beim Tippen, beim
    /// Tippen nach so vielen Sekunden Pause.
    pub search_min_chars: u32,
    pub search_on_enter: bool,
    pub search_delay_s: u32,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        AppearanceSettings {
            scheme: "system".into(),
            focus_frame: true,
            light_theme: "system".into(),
            dark_theme: "system".into(),
            tree_size: "mittel".into(),
            icon_style: "einheitlich".into(),
            icon_colors: Default::default(),
            round_corners: true,
            show_favorites: true,
            sort_folders_first: true,
            grouped_first: false,
            live_guests: true,
            new_icon_color: String::new(),
            new_folder_icon: String::new(),
            tree_pinned: true,
            flyout_open_ms: 300,
            flyout_close_ms: 500,
            first_hints_off: false,
            notes_seen: String::new(),
            ext_notes_seen: String::new(),
            search_min_chars: 4,
            search_on_enter: false,
            search_delay_s: 3,
        }
    }
}

/// Einstellungen der Update-Funktion. Die Quelle ist fest: die Veröffentlichungen von remotejoe auf
/// GitHub (`joeMJ/remotejoe`); ältere Einträge für Quelle, Adresse und Zugriffsschlüssel werden ignoriert.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Beim Start im Hintergrund prüfen (Voreinstellung aus).
    pub check_on_start: bool,
    /// Proxy: leer = automatisch (Systemeinstellung bzw. Umgebung), „none“ = keiner, sonst `Rechner:Port`.
    pub proxy: String,
    /// In regelmäßigen Abständen prüfen (solange remotejoe läuft): alle `every` Einheiten (`stunden`, `tage`, `wochen`).
    pub periodic: bool,
    pub every: u32,
    pub unit: String,
    /// Zeitpunkt der letzten Prüfung (Sekunden seit 1970); 0 = noch nie.
    pub last_check: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            kdbx_path: None,
            key_file: None,
            index_storage: IndexStorage::default(),
            general: GeneralSettings::default(),
            window: WindowState::default(),
            connection: ConnectionDefaults::default(),
            security: SecurityDefaults::default(),
            terminal: Default::default(),
            update: UpdateSettings::default(),
            appearance: AppearanceSettings::default(),
            features: FeatureSettings::default(),
            backup: BackupSettings::default(),
            web_cache: WebCacheSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    /// Breite des Baums in Bildpunkten.
    pub tree_width: u32,
    /// Wurde beim Beenden gespeichert; vorher gelten die Voreinstellungen des Fensters nicht.
    pub saved: bool,
    /// Platzsparmodus: Menü im Hamburger-Knopf, Tabs in der Titelzeile.
    pub compact: bool,
    /// Baum eingeklappt.
    pub tree_hidden: bool,
    /// Aufgeklappte Ordner beim Start, je Schlüsseldatenbank (Pfad → Ordner-IDs); fehlt der Eintrag, gilt die Vorgabe.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tree_start: std::collections::BTreeMap<String, Vec<String>>,
}

impl Default for WindowState {
    fn default() -> Self {
        WindowState { x: 100, y: 100, width: 1280, height: 800, maximized: false, tree_width: 280, saved: false, compact: false, tree_hidden: false, tree_start: Default::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionDefaults {
    /// Zeitlimit für den Verbindungsaufbau in Sekunden.
    pub connect_timeout_secs: u32,
    /// Keepalive bei Leerlauf in Sekunden.
    pub keepalive_secs: u32,
    pub auto_reconnect: bool,
    /// Obergrenze des Rückstaus beim Wiederverbinden in Sekunden.
    pub reconnect_max_secs: u32,
    /// Größenlimit der Zwischenablage in Bytes.
    pub clipboard_limit: u64,
    /// „Alle im Ordner verbinden“: höchstens so viele Verbindungsaufbauten
    /// gleichzeitig.
    pub connect_all_parallel: u32,
    /// Tastenkürzel des Desktops (Windows-Taste, Alt+Tab, Menütaste) gehen an RDP/VNC, solange die
    /// Sitzung den Tastaturfokus hat.
    pub keyboard_capture: bool,
    /// Strg+Umschalt+W schließt den aktiven Tab: „outside“ (nur wenn der Fokus nicht in einer Sitzung liegt),
    /// „always“ oder „never“.
    pub close_tab_key: String,
    /// Strg+F springt in die Suche über dem Baum: „outside“ (nur wenn der Fokus nicht in einer Sitzung liegt),
    /// „always“ oder „never“. Die Suche in einer Web-Seite bleibt davon unberührt.
    pub find_key: String,
    /// Tab nach links/rechts wechseln (Tastenfolgen `tab_prev_keys`/`tab_next_keys`): „outside“ (nur wenn der Fokus
    /// nicht in einer Sitzung liegt), „always“ oder „never“.
    pub tab_switch_key: String,
    /// Tastenfolge „Tab nach links“ (Qt-Schreibweise, z. B. „Ctrl+Shift+PgUp“).
    pub tab_prev_keys: String,
    /// Tastenfolge „Tab nach rechts“.
    pub tab_next_keys: String,
    /// Administrativer Tastaturmodus (RDP): Belegung (KLID, z. B. „00000407“), wenn das Ziel keine eigene nennt.
    pub admin_keys_layout: String,
    /// … und Abschalten nach so vielen Minuten ohne Eingabe (0 = nie).
    pub admin_keys_timeout_mins: u32,
}

impl Default for ConnectionDefaults {
    fn default() -> Self {
        ConnectionDefaults {
            connect_timeout_secs: 15,
            keepalive_secs: 30,
            auto_reconnect: false,
            reconnect_max_secs: 60,
            clipboard_limit: 16 * 1024 * 1024,
            connect_all_parallel: 4,
            keyboard_capture: true,
            close_tab_key: "outside".into(),
            find_key: "outside".into(),
            tab_switch_key: "outside".into(),
            tab_prev_keys: "Ctrl+Shift+PgUp".into(),
            tab_next_keys: "Ctrl+Shift+PgDown".into(),
            admin_keys_layout: "00000407".into(),
            admin_keys_timeout_mins: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityDefaults {
    /// Sperren nach Leerlauf in Minuten; 0 = aus (Vorgabe).
    pub lock_after_idle_mins: u32,
    /// Altbestand für die Konfigurationsdatei. Sperren trennt unabhängig von diesem Wert.
    pub disconnect_on_lock: bool,
    /// Sekunden, nach denen ein kopiertes Kennwort aus der Zwischenablage gelöscht wird; 0 = nie.
    pub clipboard_clear_secs: u32,
    /// Das Hauptkennwort liegt (auf Wunsch) im Schlüsselbund des Systems; der Start entsperrt damit.
    pub keyring_unlock: bool,
    /// Bei Schlüsselfehlern (unbekannte oder geänderte Host-Schlüssel und Zertifikate) ohne Rückfrage fortfahren,
    /// nur für die jeweilige Verbindung; gemeldet wird es trotzdem. Vorgabe: aus.
    pub accept_key_errors: bool,
    /// Cipher-Suites, Stufe 1: ältere SSH-Verfahren für Altgeräte zulassen (SHA-1-Schlüsselaustausch, AES-CBC,
    /// HMAC-SHA1, DSA-Schlüssel). Vorgabe: aus. Ohne diese Stufe bietet remotejoe nur aktuelle Verfahren an, auch
    /// wenn ein Ziel „Ältere Verfahren“ eingeschaltet hat.
    pub ssh_legacy_ciphers: bool,
    /// Cipher-Suites, Stufe 2 (nur zusammen mit Stufe 1): sehr alte Verfahren (3DES, Diffie-Hellman-Gruppe 1).
    pub ssh_very_old_ciphers: bool,
}

impl SecurityDefaults {
    /// Zugelassene Stufe älterer SSH-Verfahren: 0 keine, 1 ältere, 2 auch sehr alte.
    pub fn ssh_legacy_level(&self) -> u8 {
        match (self.ssh_legacy_ciphers, self.ssh_very_old_ciphers) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        }
    }
}

impl Default for SecurityDefaults {
    fn default() -> Self {
        SecurityDefaults { lock_after_idle_mins: 0, disconnect_on_lock: false, clipboard_clear_secs: 30, keyring_unlock: false, accept_key_errors: false, ssh_legacy_ciphers: false, ssh_very_old_ciphers: false }
    }
}

/// Alter Konfigurationsordner: Linux nach XDG, Windows `%APPDATA%`.
fn legacy_config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("remotejoe"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|p| p.join("remotejoe"))
    }
}

/// Alter Datenordner (Linux `XDG_DATA_HOME`, Windows `%LOCALAPPDATA%`).
fn legacy_data_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("remotejoe"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|p| p.join("remotejoe"))
    }
}

/// Der eine Ordner für alles (Einstellungen `config.toml`, Paletten, Daten unter `daten/`):
/// 1. `REMOTEJOE_HOME`, wenn gesetzt;
/// 2. wer `XDG_CONFIG_HOME` oder `XDG_DATA_HOME` selbst setzt, behält die alten Ordner (`None`);
/// 3. `~/remotejoe`, sobald dort eine `config.toml` liegt;
/// 4. eine vorhandene alte Installation (alte `config.toml` oder `known_hosts`) bleibt, wo sie ist (`None`);
/// 5. sonst `~/remotejoe` (neue Installation).
/// `None` heißt: die alten Ordner gelten, es geht nichts verloren und nichts wird verschoben.
pub fn home_dir() -> Option<PathBuf> {
    resolve_home(&|k| std::env::var_os(k).filter(|v| !v.is_empty()), &|p| p.exists())
}

/// Wie `home_dir`, mit austauschbarer Umgebung und Dateiprüfung (für Tests).
fn resolve_home(get: &dyn Fn(&str) -> Option<std::ffi::OsString>, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    if let Some(p) = get("REMOTEJOE_HOME") {
        return Some(PathBuf::from(p));
    }
    #[cfg(not(windows))]
    if get("XDG_CONFIG_HOME").is_some() || get("XDG_DATA_HOME").is_some() {
        return None;
    }
    #[cfg(windows)]
    let (home, old_config, old_data) = (get("USERPROFILE").map(PathBuf::from)?, get("APPDATA").map(|p| PathBuf::from(p).join("remotejoe")), get("LOCALAPPDATA").map(|p| PathBuf::from(p).join("remotejoe")));
    #[cfg(not(windows))]
    let (home, old_config, old_data) = {
        let h = PathBuf::from(get("HOME")?);
        (h.clone(), Some(h.join(".config/remotejoe")), Some(h.join(".local/share/remotejoe")))
    };
    let new = home.join("remotejoe");
    if exists(&new.join("config.toml")) {
        return Some(new);
    }
    let old_in_use = old_config.is_some_and(|d| exists(&d.join("config.toml"))) || old_data.is_some_and(|d| exists(&d.join("known_hosts")));
    if old_in_use {
        return None;
    }
    Some(new)
}

/// Konfigurationsordner (`config.toml`, `paletten/`): der eine Ordner, sonst der alte.
pub fn config_dir() -> Option<PathBuf> {
    home_dir().or_else(legacy_config_dir)
}

/// Datenordner (bekannte Host-Schlüssel, FreeRDP- und Web-Profile): `daten/` im einen Ordner, sonst der alte.
pub fn data_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join("daten")).or_else(legacy_data_dir)
}

pub fn default_config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.toml"))
}

impl Config {
    /// Liest die Konfiguration; fehlt die Datei, gelten die Standardwerte.
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e.into()),
        };
        let text = validate_utf8(&bytes, &path.display().to_string())?;
        Ok(toml::from_str(text)?)
    }

    /// Erst nach erfolgreicher Kontrolle der gespeicherten KDBX aufrufen.
    /// Die aktuelle Datei bearbeiten, damit Kommentare und fremde Optionen erhalten bleiben.
    pub fn finish_index_import(&mut self, path: &Path) -> Result<(), ConfigError> {
        if self.index_storage != IndexStorage::IndexFile { return Ok(()); }
        let _lock = crate::fsutil::WriteLock::try_acquire(path)?;
        let text = std::fs::read_to_string(path)?;
        let mut doc = text.parse::<toml_edit::Document>()
            .map_err(|_| std::io::Error::other("config.toml konnte nicht bearbeitet werden"))?;
        match doc.get("index_storage").and_then(|item| item.as_str()) {
            Some("index-file") => {
                doc.remove("index_storage");
                let updated = doc.to_string();
                let check: Config = toml::from_str(&updated)?;
                if check.index_storage != IndexStorage::KdbxCustomData || std::fs::read_to_string(path)? != text {
                    return Err(std::io::Error::other("config.toml wurde zwischenzeitlich geändert").into());
                }
                crate::fsutil::atomic_write_locked(path, updated.as_bytes())?;
            }
            None if !doc.contains_key("index_storage") => {}
            _ => return Err(std::io::Error::other("Einstellung für die Indexablage wurde geändert").into()),
        }
        self.index_storage = IndexStorage::KdbxCustomData;
        Ok(())
    }

    /// Speichert die Konfiguration.
    ///
    /// - Einträge der vorhandenen Datei, die diese Programmversion nicht kennt (aus einer neueren Version), bleiben
    ///   erhalten, in jedem Abschnitt. Bekannte Einträge kommen allein aus `self`; ein geleerter Wert kehrt nicht aus
    ///   der alten Datei zurück.
    /// - Hat sich am Inhalt nichts geändert, wird nicht geschrieben (auch die Sicherungskopie bleibt, wie sie ist).
    /// - Beim Schreiben vermerkt die Datei unter [`WRITTEN_BY_KEY`] die Programmversion. Der Vermerk ist nur Auskunft.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut table: toml::Table = toml::from_str(&toml::to_string(self)?)?;
        // Vorhandene Datei: als Tabelle (alles, was dort steht) und nach dem Einlesen in die Struktur (das, was
        // diese Version kennt). Ist sie nicht lesbar, gilt wie bisher allein der eigene Stand.
        let old: Option<toml::Table> = std::fs::read(path).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|text| {
            let old: toml::Table = toml::from_str(&text).ok()?;
            let typed: Config = toml::from_str(&text).ok()?;
            let known: toml::Table = toml::from_str(&toml::to_string(&typed).ok()?).ok()?;
            keep_unknown(&mut table, &old, &known);
            Some(old)
        });
        // Der Standard braucht keinen Eintrag. Nach einer Übernahme auch bei späteren
        // Änderungen nicht wieder einfügen. Bestehende explizite Standardwerte belassen.
        if self.index_storage == IndexStorage::KdbxCustomData
            && old.as_ref().and_then(|t| t.get("index_storage")).and_then(toml::Value::as_str) != Some("kdbx-custom-data")
        {
            table.remove("index_storage");
        }
        if old.as_ref() == Some(&table) {
            return Ok(());
        }
        table.insert(WRITTEN_BY_KEY.into(), toml::Value::String(crate::schema::PROGRAM_VERSION.into()));
        let text = toml::to_string_pretty(&table)?;
        crate::fsutil::atomic_write_with_backup(path, text.as_bytes())?;
        Ok(())
    }
}

/// Vermerk in der Datei: die Programmversion, die sie zuletzt geschrieben hat (nur Auskunft, keine Sperre).
pub const WRITTEN_BY_KEY: &str = "written_by";

/// Übernimmt aus `old` nach `own`, was diese Programmversion nicht kennt. `known` ist `old` nach dem Einlesen in die
/// Struktur und erneutem Schreiben: Was dort fehlt, ginge beim Speichern sonst verloren.
fn keep_unknown(own: &mut toml::Table, old: &toml::Table, known: &toml::Table) {
    for (k, v) in old {
        match (known.get(k), v) {
            (None, _) => {
                if !own.contains_key(k) {
                    own.insert(k.clone(), v.clone());
                }
            }
            (Some(toml::Value::Table(kn)), toml::Value::Table(o)) => {
                if let Some(toml::Value::Table(ow)) = own.get_mut(k) {
                    keep_unknown(ow, o, kn);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let c = Config::load(&dir.path().join("fehlt.toml")).unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.connection.connect_timeout_secs, 15);
        assert_eq!(c.connection.keepalive_secs, 30);
    }

    #[test]
    fn window_state_old_file_and_new_fields() {
        // Alte Konfiguration ohne Platzsparmodus und Baumzustand lädt mit Voreinstellung.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "[window]\nx = 5\ny = 6\nwidth = 900\nheight = 700\nsaved = true\n").unwrap();
        let c = Config::load(&p).unwrap();
        assert!(c.window.saved && !c.window.compact && !c.window.tree_hidden);
        let mut c = c;
        c.window.compact = true;
        c.window.tree_hidden = true;
        c.save(&p).unwrap();
        let again = Config::load(&p).unwrap();
        assert!(again.window.compact && again.window.tree_hidden);
    }

    #[test]
    fn roundtrip_with_umlaut_path() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Ordner mit Ümlaut").join("config.toml");
        let c = Config {
            kdbx_path: Some(dir.path().join("Schlüssel 🔑.kdbx")),
            index_storage: IndexStorage::IndexFile,
            ..Config::default()
        };
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap(), c);
    }

    #[test]
    fn import_cleanup_preserves_other_settings_and_waits_for_writable_config() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let text = "# Kommentar\nindex_storage = 'index-file'\n[other]\nindex_storage = 'unrelated'\n";
        std::fs::write(&p, text).unwrap();
        let mut c = Config::load(&p).unwrap();
        let lock = crate::fsutil::WriteLock::try_acquire(&p).unwrap();
        assert!(c.finish_index_import(&p).is_err());
        assert_eq!(c.index_storage, IndexStorage::IndexFile);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        drop(lock);
        c.finish_index_import(&p).unwrap();
        assert_eq!(c.index_storage, IndexStorage::KdbxCustomData);
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(after.contains("[other]\nindex_storage = 'unrelated'"));
        assert_eq!(Config::load(&p).unwrap(), c);
        assert_eq!(std::fs::read_to_string(crate::fsutil::backup_path(&p)).unwrap(), text);
    }

    #[test]
    fn internal_storage_does_not_restore_retired_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let mut c = Config { index_storage: IndexStorage::IndexFile, ..Default::default() };
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap().index_storage, IndexStorage::IndexFile);
        c.index_storage = IndexStorage::KdbxCustomData;
        c.save(&p).unwrap();
        c.save(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("index_storage"));
        assert_eq!(Config::load(&p).unwrap(), c);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.toml");
        std::fs::write(&p, "[connection]\nkeepalive_secs = 10\n").unwrap();
        let c = Config::load(&p).unwrap();
        assert_eq!(c.connection.keepalive_secs, 10);
        assert_eq!(c.connection.connect_timeout_secs, 15);
    }

    #[test]
    fn general_settings_default_and_roundtrip() {
        // Ohne Abschnitt [general]: Tab offen lassen, keine Vorbelegung (Verhalten wie bisher).
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.toml");
        std::fs::write(&p, "[connection]\nkeepalive_secs = 10\n").unwrap();
        let mut c = Config::load(&p).unwrap();
        assert_eq!(c.general.session_end, "keep");
        assert!(!c.general.close_on_end());
        assert!(!c.general.new_target_no_overview);
        c.general.session_end = "close".into();
        c.general.new_target_no_overview = true;
        c.save(&p).unwrap();
        let t: toml::Table = toml::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(t["general"]["session_end"].as_str(), Some("close"));
        assert_eq!(t["general"]["new_target_no_overview"].as_bool(), Some(true));
        assert!(Config::load(&p).unwrap().general.close_on_end());
    }

    #[test]
    fn unknown_entries_survive_saving_in_every_section() {
        // Eine neuere Programmversion hat Einträge geschrieben, die diese nicht kennt: oben, in bekannten
        // Abschnitten und als eigener Abschnitt.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "neu_oben = 7\n\n[window]\nx = 5\nneu_im_fenster = \"a\"\n\n[connection]\nkeepalive_secs = 10\nneu_verbindung = true\n\n[ganz_neu]\nwert = [1, 2]\n").unwrap();
        let mut c = Config::load(&p).unwrap();
        c.connection.keepalive_secs = 20;
        c.save(&p).unwrap();
        let t: toml::Table = toml::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(t["neu_oben"].as_integer(), Some(7));
        assert_eq!(t["window"]["neu_im_fenster"].as_str(), Some("a"));
        assert_eq!(t["window"]["x"].as_integer(), Some(5));
        assert_eq!(t["connection"]["neu_verbindung"].as_bool(), Some(true));
        assert_eq!(t["connection"]["keepalive_secs"].as_integer(), Some(20), "bekannte Werte kommen aus dem Programm");
        assert_eq!(t["ganz_neu"]["wert"].as_array().map(|a| a.len()), Some(2));
        assert_eq!(t[WRITTEN_BY_KEY].as_str(), Some(crate::schema::PROGRAM_VERSION));
        // Die Datei bleibt lesbar, der Vermerk stört nicht.
        assert_eq!(Config::load(&p).unwrap().connection.keepalive_secs, 20);
    }

    #[test]
    fn saving_without_change_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let c = Config::default();
        c.save(&p).unwrap();
        // Gleicher Inhalt, andere Bytes: Bleibt der Kommentar stehen, wurde nicht geschrieben.
        let marked = std::fs::read_to_string(&p).unwrap() + "# bleibt\n";
        std::fs::write(&p, &marked).unwrap();
        c.save(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), marked, "ohne Änderung nicht neu geschrieben");
        // Eine Änderung schreibt.
        let mut d = c.clone();
        d.connection.keepalive_secs += 1;
        d.save(&p).unwrap();
        assert!(!std::fs::read_to_string(&p).unwrap().contains("# bleibt"));
        assert_eq!(Config::load(&p).unwrap(), d);
    }

    #[test]
    fn cleared_known_value_does_not_return_from_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let mut c = Config { key_file: Some(dir.path().join("schluessel.key")), ..Config::default() };
        c.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("key_file"));
        c.key_file = None;
        c.save(&p).unwrap();
        assert!(!std::fs::read_to_string(&p).unwrap().contains("key_file"), "geleerter Wert bleibt leer");
        assert_eq!(Config::load(&p).unwrap(), c);
    }

    #[test]
    fn file_without_note_from_an_older_version_stays_readable() {
        // Datei einer älteren Version: kein Vermerk. Ohne Änderung wird auch keiner nachgetragen.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        let old = "[connection]\nkeepalive_secs = 10\n";
        std::fs::write(&p, old).unwrap();
        let c = Config::load(&p).unwrap();
        assert_eq!(c.connection.keepalive_secs, 10);
        let mut d = c.clone();
        d.connection.keepalive_secs = 11;
        d.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains(WRITTEN_BY_KEY));
    }

    #[test]
    fn invalid_utf8_reported() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.toml");
        std::fs::write(&p, b"kdbx_path = \"\xFF\"\n").unwrap();
        assert!(matches!(Config::load(&p), Err(ConfigError::Utf8(_))));
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::OsString;

    fn run(env: &[(&str, &str)], files: &[&str]) -> Option<PathBuf> {
        let files: HashSet<PathBuf> = files.iter().map(PathBuf::from).collect();
        let env: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        resolve_home(&|k| env.iter().find(|(n, _)| n == k).map(|(_, v)| OsString::from(v)), &|p| files.contains(p))
    }

    #[cfg(not(windows))]
    #[test]
    fn one_folder_for_new_installations_and_old_ones_stay_put() {
        let h = [("HOME", "/home/u")];
        // Neue Installation: ein Ordner unter dem persönlichen Ordner.
        assert_eq!(run(&h, &[]), Some(PathBuf::from("/home/u/remotejoe")));
        // Vorhandene alte Installation bleibt (nichts wird verschoben oder abgespalten).
        assert_eq!(run(&h, &["/home/u/.config/remotejoe/config.toml"]), None);
        assert_eq!(run(&h, &["/home/u/.local/share/remotejoe/known_hosts"]), None);
        // Sobald der neue Ordner eine config.toml hat, gilt er.
        assert_eq!(run(&h, &["/home/u/remotejoe/config.toml", "/home/u/.config/remotejoe/config.toml"]), Some(PathBuf::from("/home/u/remotejoe")));
        // Eigene XDG-Ordner und REMOTEJOE_HOME haben Vorrang.
        assert_eq!(run(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "/x")], &[]), None);
        assert_eq!(run(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/x")], &[]), None);
        assert_eq!(run(&[("HOME", "/home/u"), ("REMOTEJOE_HOME", "/daten/rj"), ("XDG_DATA_HOME", "/x")], &[]), Some(PathBuf::from("/daten/rj")));
        // Ohne persönlichen Ordner gibt es keinen neuen Ordner.
        assert_eq!(run(&[], &[]), None);
    }
}

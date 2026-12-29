//! Datenmodell des Index.
//!
//! Der Index beschreibt Struktur und Einstellungen (Ordner, Ziele, Tunnel,
//! SNMP-Geräte, Aufgaben, Makros, Ansichten). Geheimnisse liegen nie im Index,
//! sondern in der KDBX; der Index verweist per UUID auf KDBX-Einträge.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

/// Datenbankversion (Schema des Index). Sie steigt bei jeder Änderung am Datenmodell, auch bei neuen Feldern;
/// jede gespeicherte Datenbank trägt sie und verlangt mindestens das Programm, das sie eingeführt hat
/// ([`MODEL_MIN_PROGRAM`]). Kein älteres Programm öffnet oder überschreibt sie. Keine Ausnahmen.
/// Beim Anheben: [`MODEL_MIN_PROGRAM`] auf die neue Programmversion setzen, [`MODEL_FINGERPRINT`] erneuern
/// (der Test in `schema.rs` nennt den neuen Wert), eine Migrationsstufe in `schema::migrate_step` ergänzen.
///
/// Geschichte: 1–2 Umbau der Einstellungen, 3 Vorlagen/Favoriten, 4 Zugangswege, 5 Zugangsdaten an Wegen,
/// 6 (0.1.87) jede Datenbank verlangt ihre Programmversion, 7 (0.1.87) Bildeinstellungen an VNC-Zielen,
/// 8 (0.1.87) Tastenfolge nach dem Verbinden an VNC-Zielen, 9 (0.1.87) Schritt „Klick“ in der Tastenfolge,
/// 10 (0.1.87) „Klick“ in Prozent des Bildes, 11 (0.1.88) Angaben von Erweiterungen an Zielen (`Target::extra`),
/// 12 (0.1.88) Angaben von Erweiterungen an Ordnern und Zielen in neuer Form (Vererbung über Ordnerebenen),
/// 13 (0.1.88) Angaben von Erweiterungen an Ordnern mit eigenen Vorgabewerten, 14 (0.1.89) Vorlagenordner mit den Ordnern
/// der Erweiterungen (Festlegung des Nutzers), 15 (0.1.92) angenommene Host keys und Zertifikate (`Index::trusted`) und
/// feste Kennzeichen der Vorlagen (`Login::kind`, `Folder::template`), 16 (0.1.93) portable Einstellungen und Archivbindung.
pub const SCHEMA_VERSION: u32 = 16;
/// Programmversion, die [`SCHEMA_VERSION`] eingeführt hat: Mindestversion jeder gespeicherten Datenbank.
pub const MODEL_MIN_PROGRAM: &str = "0.1.93";
/// Fingerabdruck der Typdefinitionen in dieser Datei zur Datenbankversion (Test `data_model_change_requires_a_higher_database_version`
/// in `schema.rs`): ändert sich das Datenmodell, schlägt der Test fehl, bis die Datenbankversion steigt und der Wert erneuert ist.
pub const MODEL_FINGERPRINT: (u32, u64) = (16, 0xfd46eedb5cafc5);
/// Bis 0.1.86: Ohne zusätzliche Zugangswege wurde Schema 3 geschrieben, mit Zugangswegen Schema 4. Nur noch für
/// den Hinweis beim Laden älterer Dateien.
pub const SCHEMA_VERSION_WITHOUT_WAYS: u32 = 3;

/// Name des Zugangsdatensatzes, wenn das Ziel keinen nennt.
pub const DEFAULT_CREDENTIAL: &str = "default";

/// Gesamter Index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub schema_version: u32,
    /// Revisionszähler; wird bei jedem Speichern erhöht.
    #[serde(default)]
    pub revision: u64,
    /// Nur explizit freigegebene fachliche Optionen. Unbekannte Felder bleiben erhalten.
    #[serde(default)]
    pub portable: BTreeMap<String, serde_json::Value>,
    /// Kennworteintrag für lokale Archive. Ein neuer Eintrag eröffnet eine neue Generation.
    #[serde(default)]
    pub archive_entry: Option<Uuid>,
    pub root: Folder,
    #[serde(default)]
    pub tunnels: Vec<TunnelDef>,
    #[serde(default)]
    pub snmp_devices: Vec<SnmpDevice>,
    #[serde(default)]
    pub tasks: Vec<TaskDef>,
    #[serde(default)]
    pub macros: Vec<MacroDef>,
    #[serde(default)]
    pub views: Vec<View>,
    /// Vorlagen für neue Ziele (ohne Kennwörter).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<Template>,
    /// Favoriten (Ziele oder Ordner) in Anzeigereihenfolge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<Uuid>,
    /// Anmeldeobjekte: wiederverwendbare Zugangsdaten, im Baum in einem Ordner abgelegt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<Login>,
    /// Angenommene Host keys und Zertifikate aller Verbindungsarten; sie gelten an allen Arbeitsplätzen (siehe
    /// [`crate::trust`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted: Vec<TrustEntry>,
}

/// Verbindungsart eines angenommenen Host keys oder Zertifikats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustKind {
    /// SSH, SFTP und Tunnel.
    Ssh,
    Rdp,
    /// Webseiten der Web-Ziele, je Ziel.
    Web,
    /// HTTPS-Zugriffe der Erweiterungen und FTPS.
    Https,
    /// Abfragen der Hypervisoren.
    Hypervisor,
    Vnc,
    /// Vom Anwender erlaubte Host keys eines Servers, den ein Gerät selbst anspricht (Liste einer Erweiterung).
    Allowed,
}

/// Angenommener Host key bzw. angenommenes Zertifikat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEntry {
    pub id: Uuid,
    pub kind: TrustKind,
    /// Rechner; bei Mustern und verschlüsselten Namen aus einer OpenSSH-Datei das ganze Feld (dann `port` 0).
    pub host: String,
    pub port: u16,
    /// Schlüsselart, z. B. `ssh-ed25519`, bei Zertifikaten `X.509`.
    pub algorithm: String,
    /// `SHA256:…` bei Host keys, sonst SHA-256 als Bytes mit Doppelpunkten (klein).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
    /// Ältere Schreibweise (MD5) zu demselben Host key, nur in der Liste erlaubter Host keys.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fingerprint_md5: String,
    /// Der Host key selbst (Base64 wie in OpenSSH) bzw. das Zertifikat (PEM), wo die Verbindungsart ihn braucht.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// Angenommen am (`JJJJ-MM-TT HH:MM`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub accepted: String,
    /// Von Hand eingetragen oder geändert.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    /// Gilt nur für dieses Ziel (Web-Ziele: Kennung des Profils).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Anmeldeobjekt: Name, Ablageordner und der KDBX-Eintrag mit Benutzername und Kennwort.
/// Ordner und Ziele verweisen darauf (`Settings::login`); eine Änderung gilt überall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    pub id: Uuid,
    pub name: String,
    /// Ordner im Baum, in dem das Objekt steht.
    pub folder: Uuid,
    pub entry: CredentialRef,
    /// Art der Anmelde-Vorlage (Schlüssel aus [`SITE_LOGIN_KINDS`] oder einer Erweiterung). Nur an Vorlagen; daran wird
    /// sie erkannt, auch wenn sie umbenannt ist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl Index {
    pub fn login(&self, id: Uuid) -> Option<&Login> {
        self.logins.iter().find(|l| l.id == id)
    }
}

impl Default for Index {
    fn default() -> Self {
        Index {
            schema_version: SCHEMA_VERSION,
            revision: 0,
            portable: BTreeMap::new(),
            archive_entry: None,
            root: Folder::new("Wurzel"),
            tunnels: Vec::new(),
            snmp_devices: Vec::new(),
            tasks: Vec::new(),
            macros: Vec::new(),
            views: Vec::new(),
            templates: Vec::new(),
            favorites: Vec::new(),
            logins: Vec::new(),
            trusted: Vec::new(),
        }
    }
}

/// Ordner im Baum. Die Reihenfolge der Kinder ist fest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Settings::is_empty")]
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Meta::is_empty")]
    pub meta: Meta,
    #[serde(default)]
    pub children: Vec<Node>,
    /// Besondere Rolle des Ordners (eigenes Symbol, Vorlagen ganz oben). Ältere Fassungen kennen das Feld nicht und
    /// lassen es beim Speichern weg; der Ordner bleibt dann ein gewöhnlicher Ordner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<FolderRole>,
    /// Kennzeichen eines Vorlagenordners der Erweiterungen (Pfad seiner ursprünglichen Namen, mit `/` verbunden); daran
    /// wird er erkannt, auch wenn er umbenannt ist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Angaben von Erweiterungen (Plugins) an diesem Ordner, je Schlüssel ein JSON-Wert. Der Kern deutet sie nicht;
    /// sie bleiben beim Laden und Speichern unverändert erhalten, auch ohne die Erweiterung.
    #[serde(default, flatten, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Rolle eines Ordners: Vorlagenordner (`Templates`, im Root immer oben), darin die Vorlagen der Anmeldeobjekte
/// (`Loginobjects`), sowie Unterordner für Netzwerk- und Serverkomponenten und für Zugangsdaten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRole {
    Templates,
    LoginTemplates,
    Network,
    Servers,
    /// Zugangsdaten eines Standorts (Anmeldeobjekte); ab remotejoe 0.1.69, siehe `schema::required_program`.
    Credentials,
}

impl FolderRole {
    pub fn as_str(self) -> &'static str {
        match self {
            FolderRole::Templates => "templates",
            FolderRole::LoginTemplates => "login_templates",
            FolderRole::Network => "network",
            FolderRole::Servers => "servers",
            FolderRole::Credentials => "credentials",
        }
    }
}

/// Arten der Standard-Anmeldeobjekte eines solchen Ordners, die der Kern kennt: Schlüssel, Anzeigename (zugleich
/// Name der Vorlage in `Templates/Loginobjects`), Netzwerkkomponente (sonst Server). Die Arten der Netzgeräte
/// (Switch-Serien, WiFi) melden die Adapter.
pub const SITE_LOGIN_KINDS: [(&str, &str, bool); 2] = [("rdp", "RDP", false), ("ssh", "SSH", false)];

impl Folder {
    pub fn new(name: impl Into<String>) -> Self {
        Folder {
            id: Uuid::new_v4(),
            name: name.into(),
            settings: Settings::default(),
            meta: Meta::default(),
            children: Vec::new(),
            role: None,
            template: None,
            extra: std::collections::BTreeMap::new(),
        }
    }
}

/// Knoten im Baum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Node {
    Folder(Folder),
    Target(Target),
}

impl Node {
    pub fn id(&self) -> Uuid {
        match self {
            Node::Folder(f) => f.id,
            Node::Target(t) => t.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Node::Folder(f) => &f.name,
            Node::Target(t) => &t.name,
        }
    }

    pub fn settings(&self) -> &Settings {
        match self {
            Node::Folder(f) => &f.settings,
            Node::Target(t) => &t.settings,
        }
    }
}

/// Protokoll eines Ziels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Rdp,
    Ssh,
    Vnc,
    Web,
    Proxmox,
    Hyperv,
    Psrp,
    /// Terminal über Telnet (unverschlüsselt; Ziele dieses Typs verlangen 0.1.75, siehe `schema::required_program`).
    Telnet,
    /// Terminal über eine serielle Schnittstelle (Konsolenkabel); `host` ist der Name der Schnittstelle
    /// (`COM3`, `/dev/ttyUSB0`), es gibt keinen Port. Ziele dieses Typs verlangen 0.1.77.
    Serial,
    /// Dateitransfer über SFTP, FTP oder FTPS (Karte mit lokalem und entferntem Verzeichnis, Warteschlange);
    /// Optionen in [`FilesOptions`]. Ziele dieses Typs verlangen 0.1.81.
    Files,
}

impl Protocol {
    /// Name für die Anzeige.
    pub fn label(self) -> &'static str {
        match self {
            Protocol::Rdp => "RDP",
            Protocol::Ssh => "SSH",
            Protocol::Vnc => "VNC",
            Protocol::Web => "Web",
            Protocol::Proxmox => "Proxmox",
            Protocol::Hyperv => "Hyper-V",
            Protocol::Psrp => "PowerShell",
            Protocol::Telnet => "Telnet",
            Protocol::Serial => "Konsole (seriell)",
            Protocol::Files => "Dateitransfer",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Rdp | Protocol::Hyperv => 3389,
            Protocol::Ssh => 22,
            Protocol::Vnc => 5900,
            Protocol::Web => 443,
            Protocol::Proxmox => 8006,
            Protocol::Psrp => 5986,
            Protocol::Telnet => 23,
            // Keine Netzadresse: der Wert ist bedeutungslos und wird nirgends gezeigt.
            Protocol::Serial => 0,
            // SFTP; FTP und FTPS: 21 (siehe `Target::effective_port`).
            Protocol::Files => 22,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Rdp => "rdp",
            Protocol::Ssh => "ssh",
            Protocol::Vnc => "vnc",
            Protocol::Web => "web",
            Protocol::Proxmox => "proxmox",
            Protocol::Hyperv => "hyperv",
            Protocol::Psrp => "psrp",
            Protocol::Telnet => "telnet",
            Protocol::Serial => "serial",
            Protocol::Files => "files",
        }
    }

    /// Sitzung mit Terminal (SSH, Telnet, serielle Konsole): gleiche Darstellung, Tastenfolgen und Makros.
    pub fn is_terminal(self) -> bool {
        matches!(self, Protocol::Ssh | Protocol::Telnet | Protocol::Serial)
    }

    /// Ziel ohne Netzadresse (serielle Konsole): kein Port, kein Ping, keine Portprüfung, kein Tunnel.
    pub fn is_local_port(self) -> bool {
        self == Protocol::Serial
    }
}

/// Ziel einer Verbindung.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub id: Uuid,
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    /// Fehlt der Port, gilt der Standardport des Protokolls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "ProtocolOptions::is_none")]
    pub options: ProtocolOptions,
    /// Name des benötigten Zugangsdatensatzes; sonst `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    #[serde(default, skip_serializing_if = "Settings::is_empty")]
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Meta::is_empty")]
    pub meta: Meta,
    /// Weitere Zugangswege neben dem Hauptweg (z. B. Web-Oberfläche eines SSH-Geräts).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways: Vec<AccessWay>,
    /// Weg beim Doppelklick: fehlt er, der Hauptweg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_with: Option<Uuid>,
    /// Angaben von Erweiterungen (Plugins) an diesem Ziel, je Schlüssel ein JSON-Wert – wie `Folder::extra`. Der Kern
    /// deutet sie nicht; sie bleiben beim Laden, Speichern, Kopieren und Verschieben unverändert erhalten, auch ohne die
    /// Erweiterung. Neu ab Datenbankversion 11.
    #[serde(default, flatten, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Weiterer Zugangsweg eines Ziels: eigenes Protokoll, eigene Adresse bzw. URL, eigene Zugangsdaten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessWay {
    pub id: Uuid,
    /// Anzeigename, z. B. „Web-Oberfläche“; leer = Protokollname.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub protocol: Protocol,
    /// Adresse bzw. bei Web die URL; leer = Adresse des Ziels.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "ProtocolOptions::is_none")]
    pub options: ProtocolOptions,
    #[serde(default, skip_serializing_if = "WayCredential::is_target")]
    pub credential: WayCredential,
    /// Eigene Zugangsdaten des Wegs (eigener KDBX-Eintrag); hat Vorrang vor `credential`. Eigenes Feld statt
    /// einer weiteren Art in `credential`, damit ältere Fassungen die Datei (schreibgeschützt) noch lesen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<CredentialRef>,
}

/// Zugangsdaten eines Zugangswegs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "lowercase")]
pub enum WayCredential {
    /// Wie das Ziel (Hauptweg).
    #[default]
    Target,
    /// Aus einem Anmeldeobjekt.
    Login(Uuid),
    /// Keine (Anmeldung von Hand, z. B. auf einer Web-Seite).
    None,
}

impl WayCredential {
    pub fn is_target(&self) -> bool {
        matches!(self, WayCredential::Target)
    }
}

impl AccessWay {
    pub fn new(protocol: Protocol) -> Self {
        AccessWay { id: Uuid::new_v4(), name: String::new(), protocol, host: String::new(), port: None, options: ProtocolOptions::None, credential: WayCredential::Target, own: None }
    }

    /// Anzeigename: eigener Name, sonst das Protokoll.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.protocol.label().to_string()
        } else {
            self.name.clone()
        }
    }
}

impl Target {
    pub fn new(name: impl Into<String>, protocol: Protocol, host: impl Into<String>) -> Self {
        Target {
            id: Uuid::new_v4(),
            name: name.into(),
            protocol,
            host: host.into(),
            port: None,
            options: ProtocolOptions::None,
            credential: None,
            settings: Settings::default(),
            meta: Meta::default(),
            ways: Vec::new(),
            open_with: None,
            extra: std::collections::BTreeMap::new(),
        }
    }

    /// Ziel, wie es über den Zugangsweg `way` aussieht: Protokoll, Adresse, Port und Optionen des Wegs; alles
    /// andere (ID, Name, Einstellungen, Tunnel) vom Ziel. `None` bei unbekanntem Weg.
    pub fn via(&self, way: Uuid) -> Option<Target> {
        let w = self.ways.iter().find(|w| w.id == way)?;
        let mut t = self.clone();
        t.protocol = w.protocol;
        if !w.host.trim().is_empty() {
            t.host = w.host.clone();
        }
        t.port = w.port;
        t.options = w.options.clone();
        // Web: Steht im Weg eine URL, gilt sie; Rechner und Port (Tunnel, Prüfungen) kommen aus ihr.
        if w.protocol == Protocol::Web && w.host.contains("://") {
            let mut o = match &w.options {
                ProtocolOptions::Web(o) => o.clone(),
                _ => WebOptions::default(),
            };
            o.url = Some(w.host.trim().to_string());
            if let Some((h, port)) = crate::weburl::endpoint(w.host.trim()) {
                t.host = h;
                t.port = Some(port);
            }
            t.options = ProtocolOptions::Web(o);
        }
        t.name = format!("{} – {}", self.name, w.label());
        t.ways.clear();
        t.open_with = None;
        Some(t)
    }

    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or_else(|| match (&self.protocol, &self.options) {
            (Protocol::Files, ProtocolOptions::Files(o)) => o.default_port(),
            _ => self.protocol.default_port(),
        })
    }

    pub fn credential_name(&self) -> &str {
        self.credential.as_deref().unwrap_or(DEFAULT_CREDENTIAL)
    }
}

/// Protokollspezifische Optionen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ProtocolOptions {
    #[default]
    None,
    Rdp(RdpOptions),
    Ssh(SshOptions),
    Vnc(VncOptions),
    Web(WebOptions),
    Serial(SerialOptions),
    Files(FilesOptions),
}

impl ProtocolOptions {
    pub fn is_none(&self) -> bool {
        matches!(self, ProtocolOptions::None)
    }
}

/// Richtung der Zwischenablage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardDirection {
    Off,
    HostToTarget,
    TargetToHost,
    #[default]
    Both,
}

/// Grafikkanal (RDPGFX) einer RDP-Verbindung. Vorgabe: an (ohne ihn überträgt z. B. Windows 11 das Bild
/// sehr träge); `Auto` versucht es zuerst ohne und bei einem Abbruch im Verbindungsaufbau einmal mit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GfxMode {
    Auto,
    #[default]
    On,
    Off,
}

impl GfxMode {
    pub fn is_default(&self) -> bool {
        *self == GfxMode::On
    }
}

/// Ordnerfreigabe einer RDP-Verbindung: lokaler Ordner `path`, im Server sichtbar als „`name` auf <Rechner>“.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveShare {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RdpOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default)]
    pub clipboard: ClipboardDirection,
    /// Größenlimit der Zwischenablage in Bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_limit: Option<u64>,
    /// Dateien über die Zwischenablage: Richtung; fehlt = aus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_files: Option<ClipboardDirection>,
    /// Größenlimit für Dateien je Vorgang (alle Dateien zusammen) in Bytes; fehlt = 16 MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_files_limit: Option<u64>,
    /// Ablageordner für vom Ziel empfangene Dateien; fehlt = Datenordner `zwischenablage/<Ziel>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_files_dir: Option<String>,
    /// Ordnerfreigaben (Laufwerksumleitung) eingeschaltet; die Einträge bleiben auch ausgeschaltet erhalten.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drives_enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drives: Vec<DriveShare>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_layout: Option<String>,
    #[serde(default)]
    pub ignore_certificate: bool,
    #[serde(default, skip_serializing_if = "GfxMode::is_default")]
    pub gfx: GfxMode,
    /// Tastenfolge, die nach dem Verbinden automatisch gesendet wird.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_keys: Option<crate::autokeys::AutoKeys>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SshOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    /// OSC 52: Schreiben der lokalen Zwischenablage durch das Ziel.
    #[serde(default = "yes")]
    pub osc52_write: bool,
    /// OSC 52: Lesen der lokalen Zwischenablage (fragt nach).
    #[serde(default)]
    pub osc52_read: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_secs: Option<u32>,
    /// Ältere, unsichere SSH-Verfahren zusätzlich zulassen (für alte Geräte).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_algorithms: bool,
    /// Tastenfolge, die nach dem Verbinden automatisch gesendet wird (z. B. Verzeichniswechsel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_keys: Option<crate::autokeys::AutoKeys>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VncOptions {
    #[serde(default)]
    pub clipboard: ClipboardDirection,
    #[serde(default)]
    pub view_only: bool,
    /// Bevorzugte Kodierung des Bildes (ab 0.1.87); die Gegenstelle nimmt die erste, die sie beherrscht.
    #[serde(default, skip_serializing_if = "is_default")]
    pub encoding: VncEncoding,
    /// Farbtiefe des Bildes (ab 0.1.87).
    #[serde(default, skip_serializing_if = "is_default")]
    pub color_depth: VncColorDepth,
    /// Bildqualität bei Tight: verlustfrei oder JPEG in Stufen (ab 0.1.87).
    #[serde(default, skip_serializing_if = "is_default")]
    pub quality: VncQuality,
    /// Komprimierungsstufe bei Tight (ab 0.1.87).
    #[serde(default, skip_serializing_if = "is_default")]
    pub compression: VncCompression,
    /// Tastenfolge, die nach dem Verbinden automatisch gesendet wird (ab 0.1.87).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_keys: Option<crate::autokeys::AutoKeys>,
}

/// Bevorzugte Bildkodierung einer VNC-Verbindung.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VncEncoding {
    #[default]
    Tight,
    Zrle,
    Hextile,
    Raw,
}

/// Farbtiefe einer VNC-Verbindung: voll (24 Bit), mittel (16 Bit), niedrig (8 Bit).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VncColorDepth {
    #[default]
    Full,
    Medium,
    Low,
}

/// Bildqualität bei Tight: verlustfrei oder JPEG-Stufe (hoch 9, mittel 6, niedrig 3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VncQuality {
    Lossless,
    #[default]
    High,
    Medium,
    Low,
}

impl VncQuality {
    /// JPEG-Stufe 0–9 für die Pseudo-Kodierung; `None` heißt verlustfrei.
    pub fn jpeg_level(self) -> Option<u8> {
        match self {
            VncQuality::Lossless => None,
            VncQuality::High => Some(9),
            VncQuality::Medium => Some(6),
            VncQuality::Low => Some(3),
        }
    }
}

/// Komprimierungsstufe bei Tight (niedrig 1: wenig Rechenlast, hoch 9: wenig Daten).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VncCompression {
    #[default]
    Low,
    Medium,
    High,
}

impl VncCompression {
    /// Stufe 0–9 für die Pseudo-Kodierung.
    pub fn level(self) -> u8 {
        match self {
            VncCompression::Low => 1,
            VncCompression::Medium => 5,
            VncCompression::High => 9,
        }
    }
}

/// Einstellungen einer seriellen Konsole. Alles frei wählbar; die Vorgaben passen zu den meisten Netzgeräten
/// (115200 8N1 ohne Flusskontrolle). Erweiterungen können Vorlagen je Gerätefamilie anbieten (Operation
/// `serial_presets`), der Kern kennt keine Gerätelogik.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialOptions {
    pub baud: u32,
    /// 5 bis 8.
    pub data_bits: u8,
    /// `none`, `even`, `odd`.
    pub parity: String,
    /// 1 oder 2.
    pub stop_bits: u8,
    /// `none`, `hardware` (RTS/CTS), `software` (XON/XOFF).
    pub flow: String,
    /// Zeilenende beim Senden von Enter: `cr`, `lf`, `crlf`.
    pub line_end: String,
    /// Früher: Mitschrieb der Sitzung in den Datenordner. Ohne Wirkung; bleibt für ältere Fassungen in den Angaben.
    pub log: bool,
    /// Tastenfolge nach dem Verbinden (wie bei SSH).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_keys: Option<serde_json::Value>,
}

impl Default for SerialOptions {
    fn default() -> Self {
        SerialOptions { baud: 115200, data_bits: 8, parity: "none".into(), stop_bits: 1, flow: "none".into(), line_end: "cr".into(), log: true, auto_keys: None }
    }
}

impl SerialOptions {
    /// Prüft die Werte; Fehlertext für die Oberfläche.
    pub fn validate(&self) -> Result<(), String> {
        if !(50..=4_000_000).contains(&self.baud) {
            return Err("Baudrate muss zwischen 50 und 4000000 liegen".into());
        }
        if !(5..=8).contains(&self.data_bits) {
            return Err("Datenbits: 5 bis 8".into());
        }
        if !matches!(self.parity.as_str(), "none" | "even" | "odd") {
            return Err("Parität: none, even oder odd".into());
        }
        if !matches!(self.stop_bits, 1 | 2) {
            return Err("Stoppbits: 1 oder 2".into());
        }
        if !matches!(self.flow.as_str(), "none" | "hardware" | "software") {
            return Err("Flusskontrolle: none, hardware oder software".into());
        }
        if !matches!(self.line_end.as_str(), "cr" | "lf" | "crlf") {
            return Err("Zeilenende: cr, lf oder crlf".into());
        }
        Ok(())
    }

    /// Kurzform für Anzeigen, z. B. `115200 8N1`.
    pub fn summary(&self) -> String {
        let p = match self.parity.as_str() { "even" => 'E', "odd" => 'O', _ => 'N' };
        format!("{} {}{p}{}", self.baud, self.data_bits, self.stop_bits)
    }
}

/// Protokoll eines Dateitransfer-Ziels (Reiter Allgemein, Feld „Protokoll“).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilesScheme {
    /// SFTP - SSH File Transfer Protocol.
    #[default]
    Sftp,
    /// FTP - File Transfer Protocol (Verschlüsselung siehe [`FtpEncryption`]).
    Ftp,
}

/// Verschlüsselung bei FTP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FtpEncryption {
    /// „Wenn verfügbar, explizites FTP über TLS verwenden“.
    #[default]
    TlsIfAvailable,
    /// „Explizites FTP über TLS erfordern“.
    TlsRequired,
    /// „Nur einfaches FTP verwenden (unsicher)“.
    Plain,
}

/// Übertragungsmodus bei FTP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferMode {
    /// Passiv, bei Fehlschlag der Datenverbindung einmal aktiv.
    #[default]
    Default,
    Active,
    Passive,
}

/// Zeichensatz der Dateinamen (nur FTP; SFTP ist immer UTF-8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilesCharset {
    /// „Automatische Erkennung“: UTF-8, wenn der Server es meldet.
    #[default]
    Auto,
    /// „UTF-8 erzwingen“.
    Utf8,
    /// „Benutzerdefinierten Zeichensatz verwenden“ (Name in `charset_name`).
    Custom,
}

/// Einstellungen eines Dateitransfer-Ziels bzw. -Zugangswegs. Server, Port und Anmeldeobjekt kommen wie bei allen
/// Zielen aus dem Ziel; die Einträge der Warteschlange sind reine Daten (Grundlage späterer Makro-Schritte).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesOptions {
    pub scheme: FilesScheme,
    #[serde(skip_serializing_if = "is_default")]
    pub encryption: FtpEncryption,
    /// Anmeldung ohne Anmeldeobjekt (FTP: Benutzer `anonymous`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub anonymous: bool,
    /// „Lokales Standard-Verzeichnis“.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub local_dir: String,
    /// „Standard-Verzeichnis auf Server“.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_dir: String,
    #[serde(skip_serializing_if = "is_default")]
    pub transfer_mode: TransferMode,
    /// „Anzahl gleichzeitiger Verbindungen begrenzen“; sonst gilt [`FilesOptions::UNLIMITED`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub limit_connections: bool,
    pub max_connections: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub charset: FilesCharset,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub charset_name: String,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Default for FilesOptions {
    fn default() -> Self {
        FilesOptions {
            scheme: FilesScheme::Sftp,
            encryption: FtpEncryption::TlsIfAvailable,
            anonymous: false,
            local_dir: String::new(),
            remote_dir: String::new(),
            transfer_mode: TransferMode::Default,
            limit_connections: false,
            max_connections: 1,
            charset: FilesCharset::Auto,
            charset_name: String::new(),
        }
    }
}

impl FilesOptions {
    /// Gleichzeitige Übertragungen ohne Begrenzung.
    pub const UNLIMITED: u32 = 2;

    pub fn default_port(&self) -> u16 {
        match self.scheme {
            FilesScheme::Sftp => 22,
            FilesScheme::Ftp => 21,
        }
    }

    /// Gleichzeitige Übertragungen der Warteschlange (mindestens 1, höchstens 10).
    pub fn connections(&self) -> u32 {
        if self.limit_connections {
            self.max_connections.clamp(1, 10)
        } else {
            Self::UNLIMITED
        }
    }

    /// Kurzname für Anzeigen: `SFTP`, `FTP`, `FTPS` (TLS erforderlich) oder `FTP(S)` (TLS, wenn verfügbar).
    pub fn scheme_label(&self) -> &'static str {
        match (self.scheme, self.encryption) {
            (FilesScheme::Sftp, _) => "SFTP",
            (FilesScheme::Ftp, FtpEncryption::Plain) => "FTP",
            (FilesScheme::Ftp, FtpEncryption::TlsRequired) => "FTPS",
            (FilesScheme::Ftp, FtpEncryption::TlsIfAvailable) => "FTP(S)",
        }
    }

    /// Prüft die Werte; Fehlertext für die Oberfläche.
    pub fn validate(&self) -> Result<(), String> {
        if self.limit_connections && !(1..=10).contains(&self.max_connections) {
            return Err("Anzahl gleichzeitiger Verbindungen: 1 bis 10".into());
        }
        if self.charset == FilesCharset::Custom && self.charset_name.trim().is_empty() {
            return Err("Bitte einen Zeichensatz angeben (z. B. ISO-8859-15)".into());
        }
        if self.anonymous && self.scheme == FilesScheme::Sftp {
            return Err("Anonyme Anmeldung gibt es nur bei FTP".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WebOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit_selector: Option<String>,
    #[serde(default)]
    pub ignore_certificate: bool,
}

/// Verweis auf einen KDBX-Eintrag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialRef {
    /// UUID des KDBX-Eintrags.
    pub entry: Uuid,
    /// Zuletzt bekannter Titel des Eintrags (für Meldungen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_title: Option<String>,
}

/// Überschreibbare Felder eines Zugangsdatensatzes. Das Kennwort gehört
/// ausdrücklich nicht dazu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}

impl FieldOverrides {
    pub fn is_empty(&self) -> bool {
        self.username.is_none() && self.domain.is_none()
    }
}

/// Tunnel-Einstellung an Ordner oder Ziel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelSetting {
    /// Vererbten Tunnel abschalten.
    None,
    /// Tunnel aus der Tunnelliste des Index.
    Use(Uuid),
}

impl Serialize for TunnelSetting {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            TunnelSetting::None => s.serialize_str("none"),
            TunnelSetting::Use(id) => s.serialize_str(&id.to_string()),
        }
    }
}

impl<'de> Deserialize<'de> for TunnelSetting {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s == "none" {
            Ok(TunnelSetting::None)
        } else {
            Uuid::parse_str(&s)
                .map(TunnelSetting::Use)
                .map_err(|_| serde::de::Error::custom(format!("ungültiger Tunnelverweis: {s}")))
        }
    }
}

/// Transport für PowerShell-Remoting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PsrpTransport {
    Winrm {
        #[serde(default = "yes")]
        https: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        auth: WinrmAuth,
        /// Zertifikatsprüfung; abschalten nur mit Warnung.
        #[serde(default = "yes")]
        verify_certificate: bool,
    },
    Ssh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
    },
    /// Automatisch: unter Windows WinRM über HTTPS, sonst SSH (PowerShell 7 hat unter Linux
    /// keinen WinRM-Client).
    Auto,
}

impl PsrpTransport {
    /// Transport, den dieses Betriebssystem ohne Vorgabe nimmt (`winrm_port` nur für WinRM).
    pub fn for_this_os(winrm_port: Option<u16>) -> Self {
        if cfg!(windows) {
            PsrpTransport::Winrm { https: true, port: winrm_port, auth: WinrmAuth::Ntlm, verify_certificate: true }
        } else {
            PsrpTransport::Ssh { port: None }
        }
    }

    /// `Auto` durch den Transport dieses Betriebssystems ersetzen.
    pub fn resolved(self, winrm_port: Option<u16>) -> Self {
        match self {
            PsrpTransport::Auto => Self::for_this_os(winrm_port),
            t => t,
        }
    }

    /// Fehlende Vorgabe oder `Auto` → Transport dieses Betriebssystems.
    pub fn effective(t: Option<Self>, winrm_port: Option<u16>) -> Self {
        t.map(|t| t.resolved(winrm_port)).unwrap_or_else(|| Self::for_this_os(winrm_port))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WinrmAuth {
    Kerberos,
    Ntlm,
    Basic,
}

/// SNMP-Zuordnung: Gerät aus der Geräteliste des Index oder abgeschaltet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "type", content = "device")]
pub enum SnmpSetting {
    None,
    Device(Uuid),
}

/// Vererbbare Einstellungen an Ordner oder Ziel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Benannte Zugangsdatensätze (Name → KDBX-Eintrag).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub credentials: BTreeMap<String, CredentialRef>,
    /// Überschriebene Felder je Zugangsdatensatz-Name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, FieldOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<TunnelSetting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psrp_transport: Option<PsrpTransport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snmp: Option<SnmpSetting>,
    /// Zugangsdaten an dieser Stelle ausdrücklich abgeschaltet (auch für alle
    /// Unterobjekte, die nichts Eigenes festlegen).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub credentials_off: bool,
    /// Name des Zugangsdatensatzes für Unterobjekte ohne eigenen Namen
    /// (Suche nach oben, z. B. `admin`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_name: Option<String>,
    /// Vorgabe der Zwischenablage-Richtung für neue Ziele in diesem Ordner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<ClipboardDirection>,
    /// Zugangsdaten aus einem Anmeldeobjekt. Der KDBX-Eintrag steht zusätzlich unter dem Namen des
    /// Zugangsdatensatzes in `credentials`, damit die Auflösung (und ältere Fassungen) ihn finden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<Uuid>,
    /// Inventar mit Anmeldung (SSH/PowerShell) erlaubt; `None` = geerbt, sonst Vorgabe (siehe
    /// `inherit::resolve_inventory`: bei Web-Zielen aus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory: Option<bool>,
    /// Benannte Geheimnisse eines Ziels (z. B. ein API-Schlüssel), je ein eigener KDBX-Eintrag (Kennwort). Werden nicht
    /// vererbt und nie angezeigt; Erweiterungen können sie nur setzen und über ein HTTPS-Ticket nutzen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, CredentialRef>,
    /// Einfachklick im Baum öffnet für dieses Ziel keine Übersichtsseite (nur auswählen). Wird nicht vererbt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_overview: bool,
    /// Hypervisor-Ziel: Gäste beim Aufklappen live abfragen (`None` = wie in den Einstellungen). Neues Feld ab
    /// 0.1.85; ältere Fassungen überlesen es. Wird nicht vererbt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_guests: Option<bool>,
    /// Eigenes Symbol im Baum: `fa:<Name>` (eingebaute Auswahl) oder `eigen:<Datei>` (Ordner `symbole/` im
    /// Datenordner). Neues Feld ab 0.1.85; ältere Fassungen überlesen es.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Farbe des Symbols als Name ([`ICON_COLORS`]); der Ton kommt aus dem Design (hell/dunkel). Ab 0.1.85.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<String>,
    /// Ordner: Symbol und Farbe an alle Ziele darin weitergeben, die selbst keins haben. Ab 0.1.85.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub icon_inherit: bool,
}

/// Namen der wählbaren Symbolfarben (Ton je Design).
pub const ICON_COLORS: [&str; 8] = ["blue", "green", "purple", "orange", "teal", "red", "pink", "yellow"];

/// Symbolangabe gültig? `fa:` mit Kleinbuchstaben, Ziffern und `-`; `eigen:` mit einem Dateinamen (SVG/PNG) ohne Pfad.
pub fn icon_valid(icon: &str) -> bool {
    if let Some(n) = icon.strip_prefix("fa:") {
        return !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    }
    if let Some(f) = icon.strip_prefix("eigen:") {
        let lower = f.to_ascii_lowercase();
        return !f.is_empty() && f.len() <= 128 && !f.starts_with('.') && f.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')) && (lower.ends_with(".svg") || lower.ends_with(".png"));
    }
    false
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        self.credentials.is_empty()
            && self.overrides.is_empty()
            && self.tunnel.is_none()
            && self.psrp_transport.is_none()
            && self.snmp.is_none()
            && !self.credentials_off
            && self.credential_name.is_none()
            && self.clipboard.is_none()
            && self.login.is_none()
            && self.inventory.is_none()
            && self.secrets.is_empty()
            && !self.no_overview
            && self.live_guests.is_none()
            && self.icon.is_none()
            && self.icon_color.is_none()
            && !self.icon_inherit
    }
}

/// Tunneldefinition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelDef {
    pub id: Uuid,
    pub name: String,
    pub kind: TunnelKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TunnelKind {
    /// SSH-Tunnel über eine oder mehrere Stufen (Sprungserver der Reihe nach).
    Ssh { hops: Vec<SshHop> },
    /// WireGuard im Benutzerbereich; Konfiguration als Anhang eines KDBX-Eintrags.
    Wireguard { config_entry: CredentialRef },
    /// Vorhandener Systemtunnel: es wird nur die Erreichbarkeit geprüft.
    System { probe_host: String, probe_port: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshHop {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Zugangsdatensatz-Name für diese Stufe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// Ältere, unsichere SSH-Verfahren für diese Stufe zusätzlich zulassen (alte Geräte als Sprungserver).
    /// Gilt auch, wenn das Ziel hinter dem Tunnel „Ältere Verfahren“ eingeschaltet hat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_algorithms: bool,
}

/// SNMP-Gerät.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnmpDevice {
    pub id: Uuid,
    pub name: String,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub version: SnmpVersion,
    /// KDBX-Eintrag mit Community bzw. v3-Benutzer und Schlüsseln: v2c
    /// Community im Kennwortfeld; v3 Benutzername, Kennwort zur
    /// Authentisierung im Kennwortfeld, Kennwort zur Verschlüsselung im
    /// geschützten Feld `SNMP-Verschlüsselung` (fehlt es, gilt das Kennwort
    /// zur Authentisierung).
    pub credential: CredentialRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<u32>,
    /// v3: Verfahren der Authentisierung (Vorgabe SHA-1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_proto: Option<SnmpAuth>,
    /// v3: Verfahren der Verschlüsselung (Vorgabe AES-128).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priv_proto: Option<SnmpPriv>,
}

/// SNMPv3-Authentisierung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnmpAuth {
    Md5,
    Sha1,
    Sha256,
}

/// SNMPv3-Verschlüsselung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnmpPriv {
    None,
    Des,
    Aes128,
}

/// Geschütztes KDBX-Feld mit dem SNMPv3-Kennwort zur Verschlüsselung.
pub const SNMP_PRIV_FIELD: &str = "SNMP-Verschlüsselung";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnmpVersion {
    V2c,
    V3,
}

/// Aufgabe (z. B. Aktualisierungen).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDef {
    pub id: Uuid,
    pub name: String,
    /// Kennung der eingebauten Aufgabe oder `script`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

/// Makro: Folge von Schritten.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MacroDef {
    pub id: Uuid,
    pub name: String,
    pub steps: Vec<serde_json::Value>,
    /// Schlagwörter (Suche; Weitergabe über Ordner mit „Makros für enthaltene Ziele“).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Passt für Sitzungsarten („ssh“, „telnet“, „serial“); leer = alle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
    /// Passt für Gerätearten („server“, „switch“, „netz“); leer = alle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
}

impl MacroDef {
    /// Passt das Makro zur Sitzungsart `session` („ssh“, „telnet“, „serial“) und Geräteart `device` („server“,
    /// „switch“, „netz“)? Leere Listen passen immer.
    pub fn fits(&self, session: &str, device: &str) -> bool {
        (self.sessions.is_empty() || self.sessions.iter().any(|s| s == session)) && (self.devices.is_empty() || self.devices.iter().any(|d| d == device))
    }
}

/// Beschreibende Angaben an Ordner oder Ziel (keine Geheimnisse).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Eigene Felder (Name → Wert).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// Zugeordnete Aufgaben (IDs aus `Index::tasks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Uuid>,
    /// Zugeordnete Makros (IDs aus `Index::macros`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<Uuid>,
    /// Ordner: Makros mit diesen Schlagwörtern gelten für alle enthaltenen Ziele (vererbt).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macro_tags: Vec<String>,
    /// Ziel bzw. Ordner: die Makros der Ordner darüber nicht erben.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub macro_tags_off: bool,
}

impl Meta {
    pub fn is_empty(&self) -> bool {
        self.description.is_empty() && self.notes.is_empty() && self.fields.is_empty() && self.tasks.is_empty() && self.macros.is_empty() && self.macro_tags.is_empty() && !self.macro_tags_off
    }
}

/// Art der Zugangsdaten in einer Vorlage. Vorlagen verweisen nie auf
/// KDBX-Einträge und enthalten keine Kennwörter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "name", rename_all = "lowercase")]
pub enum TemplateCredential {
    #[default]
    Inherit,
    None,
    Named(String),
}

/// Vorlage für neue Ziele eines Protokolls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub id: Uuid,
    pub name: String,
    pub protocol: Protocol,
    /// Standardeinstellung des Protokolls (eine je Protokoll).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "ProtocolOptions::is_none")]
    pub options: ProtocolOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<TunnelSetting>,
    #[serde(default)]
    pub credential: TemplateCredential,
}

/// Ansicht: benannte Auswahl von Zielen; ein Ziel darf in mehreren Ansichten stehen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: Uuid,
    pub name: String,
    pub targets: Vec<Uuid>,
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Index {
    /// Sucht einen Knoten und liefert den Pfad von der Wurzel (ohne Wurzel)
    /// bis einschließlich des Knotens.
    pub fn path_to(&self, id: Uuid) -> Option<Vec<&Node>> {
        fn walk<'a>(f: &'a Folder, id: Uuid, path: &mut Vec<&'a Node>) -> bool {
            for n in &f.children {
                path.push(n);
                if n.id() == id {
                    return true;
                }
                if let Node::Folder(sub) = n {
                    if walk(sub, id, path) {
                        return true;
                    }
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        walk(&self.root, id, &mut path).then_some(path)
    }

    /// Ruft `f` für jedes Ziel in Baumreihenfolge auf.
    /// Repariert Web-Ziele aus älteren Importen, bei denen die ganze Adresse im Host-Feld stand
    /// (`http://…`): Adresse in die Optionen, Host und Port daraus. Liefert die Zahl der Ziele.
    pub fn repair_web_targets(&mut self) -> usize {
        fn walk(folder: &mut Folder, n: &mut usize) {
            for c in &mut folder.children {
                match c {
                    Node::Folder(sub) => walk(sub, n),
                    Node::Target(t) if t.protocol == Protocol::Web && t.host.contains("://") => {
                        if let Some((h, p)) = crate::weburl::endpoint(&t.host) {
                            let url = t.host.trim().to_string();
                            t.host = h;
                            t.port = (p != Protocol::Web.default_port()).then_some(p);
                            match &mut t.options {
                                ProtocolOptions::Web(o) if o.url.as_deref().is_some_and(|u| !u.is_empty()) => {}
                                ProtocolOptions::Web(o) => o.url = Some(url),
                                other => *other = ProtocolOptions::Web(WebOptions { url: Some(url), ..Default::default() }),
                            }
                            *n += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut n = 0;
        walk(&mut self.root, &mut n);
        n
    }

    pub fn for_each_target<'a>(&'a self, mut f: impl FnMut(&'a Target)) {
        fn walk<'a>(folder: &'a Folder, f: &mut impl FnMut(&'a Target)) {
            for n in &folder.children {
                match n {
                    Node::Folder(sub) => walk(sub, f),
                    Node::Target(t) => f(t),
                }
            }
        }
        walk(&self.root, &mut f);
    }

    /// Ruft `f` für jede Einstellungsgruppe (Wurzel, Ordner, Ziele) auf.
    pub fn for_each_settings<'a>(&'a self, mut f: impl FnMut(&'a Settings)) {
        fn walk<'a>(folder: &'a Folder, f: &mut impl FnMut(&'a Settings)) {
            f(&folder.settings);
            for n in &folder.children {
                match n {
                    Node::Folder(sub) => walk(sub, f),
                    Node::Target(t) => f(&t.settings),
                }
            }
        }
        walk(&self.root, &mut f);
    }

    /// Alle KDBX-UUIDs, auf die der Index verweist.
    pub fn referenced_entries(&self) -> std::collections::BTreeSet<Uuid> {
        let mut out = std::collections::BTreeSet::new();
        self.for_each_settings(|s| out.extend(s.credentials.values().chain(s.secrets.values()).map(|c| c.entry)));
        for t in &self.tunnels {
            if let TunnelKind::Wireguard { config_entry } = &t.kind {
                out.insert(config_entry.entry);
            }
        }
        for d in &self.snmp_devices {
            out.insert(d.credential.entry);
        }
        // Anmeldeobjekte: ihr Eintrag ist zugeordnet, auch wenn (noch) kein Ziel sie verwendet.
        out.extend(self.logins.iter().map(|l| l.entry.entry));
        fn ways(f: &Folder, out: &mut std::collections::BTreeSet<Uuid>) {
            for n in &f.children {
                match n {
                    Node::Target(t) => out.extend(t.ways.iter().filter_map(|w| w.own.as_ref().map(|r| r.entry))),
                    Node::Folder(sub) => ways(sub, out),
                }
            }
        }
        ways(&self.root, &mut out);
        out
    }
}

#[cfg(test)]
mod gfx_tests {
    use super::*;

    #[test]
    fn gfx_option_defaults_to_on_and_is_not_written_then() {
        let o: RdpOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(o.gfx, GfxMode::On);
        assert!(!serde_json::to_string(&o).unwrap().contains("gfx"));
        let o: RdpOptions = serde_json::from_str(r#"{"gfx":"auto"}"#).unwrap();
        assert_eq!(o.gfx, GfxMode::Auto);
        assert!(serde_json::to_string(&o).unwrap().contains(r#""gfx":"auto""#));
        let o: RdpOptions = serde_json::from_str(r#"{"gfx":"off"}"#).unwrap();
        assert!(serde_json::to_string(&o).unwrap().contains(r#""gfx":"off""#), "ausdrücklich aus bleibt aus");
        assert!(serde_json::from_str::<RdpOptions>(r#"{"gfx":"x"}"#).is_err());
    }
}

#[cfg(test)]
mod web_repair_tests {
    use super::*;

    #[test]
    fn old_import_with_the_url_in_the_host_field_is_repaired() {
        let mut idx = Index::default();
        let mut f = Folder::new("alt");
        f.children.push(Node::Target(Target::new("a", Protocol::Web, "http://host-a.example.test:3000/x")));
        f.children.push(Node::Target(Target::new("b", Protocol::Web, "host-b.example.test")));
        f.children.push(Node::Target(Target::new("c", Protocol::Ssh, "ssh://nicht-anfassen")));
        idx.root.children.push(Node::Folder(f));
        assert_eq!(idx.repair_web_targets(), 1);
        let mut got = Vec::new();
        idx.for_each_target(|t| got.push((t.name.clone(), t.host.clone(), t.port, matches!(&t.options, ProtocolOptions::Web(o) if o.url.as_deref() == Some("http://host-a.example.test:3000/x")))));
        assert_eq!(got[0], ("a".into(), "host-a.example.test".into(), Some(3000), true));
        assert_eq!(got[1].1, "host-b.example.test");
        assert_eq!(got[2].1, "ssh://nicht-anfassen", "andere Protokolle bleiben unberührt");
        assert_eq!(idx.repair_web_targets(), 0, "zweiter Lauf ändert nichts");
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    #[test]
    fn extra_fields_survive_a_round_trip_and_plain_folders_stay_unchanged() {
        let mut f = Folder::new("Ordner A");
        f.extra.insert("site".into(), serde_json::json!({ "layout": "segmented", "mgmt_nets": ["192.0.2.0/24"] }));
        let json = serde_json::to_string(&Node::Folder(f.clone())).unwrap();
        assert!(json.contains("\"site\":{"), "{json}");
        let Node::Folder(back) = serde_json::from_str::<Node>(&json).unwrap() else { panic!("kein Ordner") };
        assert_eq!(back.extra, f.extra);
        // Gewöhnlicher Ordner: keine Zusatzfelder im gespeicherten Index.
        let plain = serde_json::to_string(&Node::Folder(Folder::new("B"))).unwrap();
        assert!(!plain.contains("site") && !plain.contains("extra"));
        // Ein Index einer anderen Fassung mit unbekannten Feldern bleibt beim Rundlauf vollständig.
        let old = r#"{"kind":"folder","id":"00000000-0000-0000-0000-000000000001","name":"X","children":[],"site":{"root":"192.0.2.1"},"fremd":7}"#;
        let Node::Folder(x) = serde_json::from_str::<Node>(old).unwrap() else { panic!() };
        assert_eq!(x.extra["site"]["root"], "192.0.2.1");
        assert_eq!(x.extra["fremd"], 7);
        assert!(serde_json::to_string(&Node::Folder(x)).unwrap().contains("\"fremd\":7"));
    }

    #[test]
    fn target_extra_survives_a_round_trip_and_plain_targets_stay_unchanged() {
        let mut t = Target::new("ziel-a", Protocol::Ssh, "192.0.2.10");
        t.extra.insert("beispiel".into(), serde_json::json!({ "werte": { "a": 1 }, "liste": ["198.51.100.0/24"] }));
        let json = serde_json::to_string(&Node::Target(t.clone())).unwrap();
        assert!(json.contains("\"beispiel\":{"), "{json}");
        let Node::Target(back) = serde_json::from_str::<Node>(&json).unwrap() else { panic!("kein Ziel") };
        assert_eq!(back, t);
        // Gewöhnliches Ziel: keine Zusatzfelder.
        let plain = serde_json::to_string(&Node::Target(Target::new("b", Protocol::Ssh, "192.0.2.11"))).unwrap();
        assert!(!plain.contains("beispiel") && !plain.contains("extra"));
        // Ziel aus einem Index der Version 10 (ohne Zusatzfelder) lädt unverändert; unbekannte Felder bleiben erhalten.
        let old = r#"{"kind":"target","id":"00000000-0000-0000-0000-000000000002","name":"X","protocol":"ssh","host":"192.0.2.12","fremd":{"x":7}}"#;
        let Node::Target(x) = serde_json::from_str::<Node>(old).unwrap() else { panic!() };
        assert_eq!((x.host.as_str(), x.extra["fremd"]["x"].as_i64()), ("192.0.2.12", Some(7)));
        assert!(serde_json::to_string(&Node::Target(x)).unwrap().contains("\"fremd\":{\"x\":7}"));
    }

    #[test]
    fn folder_role_survives_a_round_trip_and_is_omitted_when_unset() {
        let mut f = Folder::new("Templates");
        f.role = Some(FolderRole::LoginTemplates);
        let json = serde_json::to_string(&Node::Folder(f.clone())).unwrap();
        assert!(json.contains("\"role\":\"login_templates\""));
        let Node::Folder(back) = serde_json::from_str::<Node>(&json).unwrap() else { panic!("kein Ordner") };
        assert_eq!(back.role, Some(FolderRole::LoginTemplates));
        assert!(!serde_json::to_string(&Node::Folder(Folder::new("B"))).unwrap().contains("role"));
    }

    #[test]
    fn older_index_without_extra_fields_still_loads() {
        // So sieht eine ältere Fassung einen solchen Ordner: Das unbekannte Feld wird ignoriert, der Ordner bleibt.
        #[derive(serde::Deserialize)]
        struct OldFolder {
            name: String,
            #[serde(default)]
            children: Vec<serde_json::Value>,
        }
        let mut f = Folder::new("Ordner A");
        f.extra.insert("site".into(), serde_json::json!({}));
        let json = serde_json::to_value(&f).unwrap();
        let old: OldFolder = serde_json::from_value(json).unwrap();
        assert_eq!(old.name, "Ordner A");
        assert!(old.children.is_empty());
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn icon_names() {
        assert!(icon_valid("fa:server") && icon_valid("fa:r-folder") && icon_valid("eigen:proxmox.svg") && icon_valid("eigen:Mein Logo_1.png"));
        for bad in ["server", "fa:", "fa:Server", "fa:../x", "eigen:../x.svg", "eigen:a/b.svg", "eigen:x.exe", "eigen:.svg", "eigen:a\\b.png"] {
            assert!(!icon_valid(bad), "{bad}");
        }
        let s = Settings { icon: Some("fa:server".into()), ..Default::default() };
        assert!(!s.is_empty());
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        // Ältere Dateien ohne die Felder bleiben lesbar.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.icon.is_none() && !old.icon_inherit);
    }
}

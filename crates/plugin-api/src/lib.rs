//! Schnittstelle zwischen dem Kern von remotejoe und seinen Erweiterungen (Plugins).
//!
//! Der Kern kennt keine Hersteller und keine Fachfunktionen der Erweiterungen. Er stellt einer Erweiterung einen [`Host`] zur Verfügung
//! (Index, Einstellungen, Inventar, Texte, Datenordner, Bearbeitungsbefehle) und einen nebenläufig nutzbaren
//! [`HostShared`] (Ereignisse, Aufträge, Befehlszeilen-Sitzungen zu Geräten mit den Zugangsdaten des Kerns, SNMP).
//! Die Erweiterung sieht nie Kennwörter: Sie löst im Kern einen Zugangsschein (`cli_ticket`) für ein Ziel, und der
//! Kern baut damit die Verbindung auf.
//!
//! Alle Operationen sind JSON rein, JSON raus, damit dieselbe Schnittstelle später über eine C-Schnittstelle zu
//! Bibliotheken in `plugins/` des Datenordners führt.

pub mod cli;
pub mod ffi;
pub mod netutil;

use std::any::Any;
use std::sync::Arc;

use rj_core::{Folder, Index, Target};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

pub use rj_core;

/// Gefundene Inventarwerte: (Feld, Wert).
pub type Found = Vec<(&'static str, String)>;

/// Sekunden seit 1970 (Zeitstempel von Inventar und Ständen).
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Virtueller Eintrag unter einem Ordner (kein Ziel; eine Erweiterung öffnet ihn).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VirtualChild {
    pub id: Uuid,
    pub name: String,
}

/// Angaben einer Erweiterung für den Baum in EINEM Aufruf (ab 0.1.76): markierte Ordner (eigenes Symbol, eigene
/// Karte), virtuelle Einträge je Ordner und Gerätearten von Zielen, die die Erweiterung an Ordnern führt. Ersetzt
/// die Rundfrage je Ordner über die Grenze zur Bibliothek (die den ganzen Ordnerinhalt je Aufruf serialisierte).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TreeMarks {
    #[serde(default)]
    pub marked: std::collections::HashSet<Uuid>,
    #[serde(default)]
    pub virtual_children: std::collections::HashMap<Uuid, Vec<VirtualChild>>,
    #[serde(default)]
    pub devices: Vec<(Uuid, String)>,
    /// Symbolvorschläge je Ziel (ab 0.1.86): Dateinamen im Ordner der eigenen Symbole, in absteigender Vorliebe. Der
    /// Baum zeigt die erste vorhandene Datei, wenn das Ziel kein eigenes (oder vom Ordner weitergegebenes) Symbol hat.
    /// Der Kern liefert keine Dateien; liegt keine passende im Ordner, bleibt das bisherige Symbol.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub symbols: std::collections::HashMap<Uuid, Vec<String>>,
    /// Ordner, die eine Erweiterung als einzelnen Eintrag zeigt (ab 0.1.88): Ordner-ID → Symbol aus der eingebauten
    /// Sammlung (`fa:<Name>`). Der Baum zeigt den Ordner mit diesem Symbol (ohne eigenes Symbol des Anwenders) und
    /// nimmt nichts per Ablegen auf; ein Klick geht wie bei jedem Ordner zuerst an die Erweiterungen. Ältere
    /// Fassungen kennen das Feld nicht und zeigen einen gewöhnlichen Ordner.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub folder_symbols: std::collections::HashMap<Uuid, String>,
    /// Nur Symbol (ab 0.1.88): Ordner-ID → Symbol aus der eingebauten Sammlung (`fa:<Name>`). Der Ordner bleibt ein
    /// gewöhnlicher Ordner (aufklappbar, nimmt Abgelegtes auf) und zeigt das Symbol in der Farbe der Vorlagenordner,
    /// solange der Anwender kein eigenes gesetzt hat. Gemeldet über [`Plugin::tree_marks`].
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub folder_icons: std::collections::HashMap<Uuid, String>,
    /// Farbe des Ordnersymbols (ab 0.1.88): Ordner-ID → Name aus [`rj_core::ICON_COLORS`]. Gilt nur für die Anzeige und
    /// geht der Farbe des Anwenders vor; die gespeicherte Farbe bleibt und gilt wieder, sobald die Meldung entfällt.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub folder_colors: std::collections::HashMap<Uuid, String>,
    /// Zusatztext hinter dem Ordnernamen (ab 0.1.88), nur Anzeige: kurz und ohne Umbruch.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub folder_notes: std::collections::HashMap<Uuid, String>,
}

impl TreeMarks {
    /// Aus den Methoden je Ordner (`folder_marked`, `folder_virtual_children`, `folder_devices`, `folder_symbol`)
    /// über den ganzen Index, ohne Aufrufe über eine Grenze. `folder_devices` und `folder_symbol` nur für Ordner mit
    /// Angaben von Erweiterungen (`extra` nicht leer).
    pub fn collect<P: Plugin + ?Sized>(p: &P, index: &Index) -> TreeMarks {
        fn walk<P: Plugin + ?Sized>(p: &P, f: &Folder, out: &mut TreeMarks) {
            if p.folder_marked(f) {
                out.marked.insert(f.id);
            }
            if !f.extra.is_empty() {
                if let Some(s) = p.folder_symbol(f).filter(|s| s.starts_with("fa:") && rj_core::icon_valid(s)) {
                    out.folder_symbols.insert(f.id, s);
                }
            }
            let v = p.folder_virtual_children(f);
            if !v.is_empty() {
                out.virtual_children.insert(f.id, v);
            }
            if !f.extra.is_empty() {
                out.devices.extend(p.folder_devices(f));
            }
            for n in &f.children {
                if let rj_core::Node::Folder(sub) = n {
                    walk(p, sub, out);
                }
            }
        }
        let mut out = TreeMarks::default();
        walk(p, &index.root, &mut out);
        out
    }

    pub fn merge(&mut self, other: TreeMarks) {
        self.marked.extend(other.marked);
        for (k, v) in other.virtual_children {
            self.virtual_children.entry(k).or_default().extend(v);
        }
        self.devices.extend(other.devices);
        for (k, v) in other.symbols {
            self.symbols.entry(k).or_default().extend(v);
        }
        // Erste Meldung gilt (Ladereihenfolge der Erweiterungen).
        for (k, v) in other.folder_symbols {
            self.folder_symbols.entry(k).or_insert(v);
        }
        for (k, v) in other.folder_icons.into_iter().filter(|(_, v)| v.starts_with("fa:") && rj_core::icon_valid(v)) {
            self.folder_icons.entry(k).or_insert(v);
        }
        for (k, v) in other.folder_colors.into_iter().filter(|(_, v)| rj_core::ICON_COLORS.contains(&v.as_str())) {
            self.folder_colors.entry(k).or_insert(v);
        }
        for (k, v) in other.folder_notes {
            let v: String = v.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
            if !v.is_empty() {
                self.folder_notes.entry(k).or_insert(v);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.marked.is_empty() && self.virtual_children.is_empty() && self.devices.is_empty() && self.symbols.is_empty() && self.folder_symbols.is_empty() && self.folder_icons.is_empty() && self.folder_colors.is_empty() && self.folder_notes.is_empty()
    }
}

/// Geräteart eines Ziels, wie eine Erweiterung sie aus dem Inventar erkennt (neutral für Baum, Symbole, Übersicht).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeviceInfo {
    /// Klasse: `switch`, `controller`, `ap`, `gateway`, `router` (eigenes Symbol im Baum).
    pub class: String,
    /// Anzeigename, z. B. „WiFi-Controller (Serie X)“.
    pub label: String,
    /// Schlüssel der Erweiterung (undurchsichtig für den Kern), z. B. „hersteller-adapter/serie-8“.
    pub key: String,
    /// Port der Web-Oberfläche, falls abweichend.
    pub web_port: Option<u16>,
}

impl DeviceInfo {
    pub fn is_switch(&self) -> bool {
        self.class == "switch"
    }

    pub fn is_controller(&self) -> bool {
        self.class == "controller"
    }

    /// Klasse als fester Schlüssel für Baum und Symbole.
    pub fn class_key(&self) -> &'static str {
        match self.class.as_str() {
            "switch" => "switch",
            "controller" => "controller",
            "ap" => "ap",
            "gateway" => "gateway",
            "router" => "router",
            "radiolink" => "radiolink",
            _ => "device",
        }
    }
}

/// Ausgaben einer Befehlszeilen-Sitzung: je gesendetem Befehl eine Ausgabe, dazu das bereinigte Protokoll.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CliOutput {
    pub outputs: Vec<String>,
    /// Sekunden ab Sitzungsbeginn, zu denen die Ausgabe je Befehl vollständig war.
    pub times: Vec<f32>,
    /// Die Zeitgrenze wurde erreicht, bevor alle Befehle beantwortet waren.
    pub timed_out: bool,
    pub log: String,
    /// Hinweis der Verbindung (z. B. übernommener Host-Schlüssel, ältere Verfahren).
    pub note: Option<String>,
    /// Tatsächlich benutzter Weg: `ssh` oder `telnet`.
    pub via: String,
}

/// Ergebnis eines PowerShell-Skripts über ein Ticket (siehe [`HostSharedExt::ps_run`]).
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PsOutput {
    pub lines: Vec<String>,
    pub errors: Vec<String>,
}

/// Schritt mit möglicher Rückfrage des Geräts (Teiltext der Rückfrage und Antwort).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DialogStep {
    pub command: String,
    pub prompt: Option<String>,
    pub answer: Option<String>,
    /// Weitere Rückfragen desselben Befehls (Teiltext → Antwort), z. B. „Konfiguration speichern?“ und „Fortfahren?“.
    /// Jede Rückfrage wird beantwortet, sooft sie erscheint. Ab 0.1.80.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<(String, String)>,
    /// Die Antwort auf `prompt` ist das Kennwort des Tickets mit dieser Nummer (z. B. Kennwortabfrage eines
    /// Dateiservers durch das Gerät); `answer` bleibt leer, das Kennwort erscheint nirgends im Protokoll. Ab 0.1.80.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ticket: Option<u64>,
    /// Rückfragen, deren Antwort vom Text des Geräts abhängt. Eigenes Feld: Ein älterer Kern beantwortet sie gar nicht,
    /// statt ungeprüft zuzustimmen. Ab 0.1.90.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<CheckedAnswer>,
}

/// Bedingte Antwort auf eine Rückfrage: Kommt einer der Texte in `expected` als ganzes Wort in der Ausgabe seit der letzten
/// Eingabe vor, lautet die Antwort `answer`, sonst `otherwise` (auch bei leerer Liste). Groß- und Kleinschreibung zählt;
/// Zeilenumbrüche innerhalb des Textes (Breite der Sitzung) stören nicht.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CheckedAnswer {
    pub prompt: String,
    pub expected: Vec<String>,
    pub answer: String,
    pub otherwise: String,
}

impl DialogStep {
    pub fn cmd(c: &str) -> Self {
        DialogStep { command: c.to_string(), prompt: None, answer: None, answers: Vec::new(), secret_ticket: None, checked: Vec::new() }
    }
    pub fn ask(c: &str, prompt: &str, answer: &str) -> Self {
        DialogStep { command: c.to_string(), prompt: Some(prompt.to_string()), answer: Some(answer.to_string()), answers: Vec::new(), secret_ticket: None, checked: Vec::new() }
    }
    /// Rückfrage, deren Antwort das Kennwort des Tickets `ticket` ist.
    pub fn ask_secret(c: &str, prompt: &str, ticket: CliTicket) -> Self {
        DialogStep { command: c.to_string(), prompt: Some(prompt.to_string()), answer: None, answers: Vec::new(), secret_ticket: Some(ticket.0), checked: Vec::new() }
    }
    /// Weitere Rückfrage mit Antwort anhängen.
    pub fn also(mut self, prompt: &str, answer: &str) -> Self {
        self.answers.push((prompt.to_string(), answer.to_string()));
        self
    }
}

/// Zugangsschein für Befehlszeilen-Sitzungen: der Kern hat die Zugangsdaten eines Ziels aufgelöst und verwahrt sie
/// unter dieser Nummer bis zum Sperren; die Erweiterung reicht nur die Nummer weiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CliTicket(pub u64);

/// Wie die Sitzung aufgebaut wird.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CliOptions {
    /// Bei abgelehntem Schlüsseltausch mit älteren SSH-Verfahren erneut versuchen.
    pub legacy_retry: bool,
    /// Bei abgelehnter SSH-Verbindung Telnet (Port 23) versuchen.
    pub telnet: bool,
    /// Wechsel des Verfahrens im Protokoll vermerken.
    pub marks: bool,
    /// Breite des Terminals (Spalten).
    pub cols: u32,
    /// Gesamtfrist in Sekunden.
    pub limit_secs: u64,
    /// Schnittstelle mit Begrüßung und Seitenumbruch (Switch-CLI) statt einfacher Eingabeaufforderung.
    pub switch_cli: bool,
    /// Offene Verbindung des Kerns vorher neu aufbauen (Geräte, die nach einem Befehl den Kanal schließen).
    pub fresh: bool,
    /// Andere Adresse als die im Schein (gleiche Zugangsdaten), z. B. APs eines Controllers oder eine Suche im Netz.
    pub host: Option<String>,
    /// Nur Telnet (Port 23), kein SSH.
    pub telnet_only: bool,
    /// Einfache Shell: auch eine Zeile, die auf `>` endet, als Eingabeaufforderung werten (Vorgabe: nur `#`). Ab 0.1.72.
    pub prompt_gt: bool,
    /// Einfache Shell: Befehle mit Wagenrücklauf (CR) statt Zeilenvorschub abschließen. Ab 0.1.72.
    pub newline_cr: bool,
    /// Einfache Shell: Höhe des Terminals in Zeilen (0 = Vorgabe 50); groß wählen, wenn das Gerät sonst blättert.
    /// Ab 0.1.72.
    pub rows: u32,
    /// Einfache Shell: Text, mit dem das Gerät beim Blättern wartet (z. B. eine „weiter“-Zeile); darauf antwortet
    /// der Kern mit der Leertaste, die Zeile entfällt in der Ausgabe. Leer = aus. Ab 0.1.72.
    pub pager: String,
    /// Einfache Shell: auch eine Zeile, die auf `$` endet (ohne Leerzeichen, z. B. `nutzer@host:~$`), als
    /// Eingabeaufforderung werten – für Zugänge ohne root. Ältere Kerne kennen das Feld nicht und erkennen nur `#`.
    /// Ab 0.1.85.
    pub prompt_dollar: bool,
    /// Einfache Shell: Wird nach dem Anmelden keine Eingabeaufforderung erkannt, setzt der Kern einmal eine eigene
    /// (`PS1`) und arbeitet mit ihr weiter – für Shells mit Leerzeichen oder Farben in der Eingabeaufforderung oder
    /// nur `# `. Ältere Kerne kennen das Feld nicht. Ab 0.1.85.
    pub set_prompt: bool,
    /// Auftrag (`job_begin`), zu dem der Lauf gehört: Wird er abgebrochen (z. B. in der Statusleiste), endet auch der
    /// laufende Dialog und die Verbindung wird getrennt. 0 = keiner. Ältere Kerne kennen das Feld nicht. Ab 0.1.88.
    pub job: u64,
}

impl Default for CliOptions {
    fn default() -> Self {
        CliOptions { legacy_retry: true, telnet: false, marks: false, cols: 200, limit_secs: 30, switch_cli: true, fresh: false, host: None, telnet_only: false, prompt_gt: false, newline_cr: false, rows: 0, pager: String::new(), prompt_dollar: false, set_prompt: false, job: 0 }
    }
}

/// Zugang des Kerns, nur im Faden der Oberfläche (die Operationen sehen den Zustand des Programms).
pub trait Host {
    /// Operation des Kerns. Jede Bearbeitungsoperation des Kerns (wie sie die Oberfläche schickt) und die
    /// Host-Operationen (siehe `HostExt`).
    fn call(&mut self, op: &str, args: Value) -> Result<Value, String>;
    /// Nebenläufig nutzbarer Zugang (Fäden der Erweiterung).
    fn shared(&self) -> Arc<dyn HostShared>;
    /// Der Index (lesend, ohne Kopie). Entfällt mit dem Laden aus Bibliotheken zugunsten von `index` mit Stand.
    fn index_ref(&self) -> &Index;
    /// Übergang: Zugriff auf das Programm selbst, solange eine Erweiterung noch nicht vollständig über den Host
    /// spricht. Entfällt mit dem Laden aus Bibliotheken.
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn as_any(&self) -> &dyn Any;
    /// Fertig serialisierter Index (JSON) mit Stand: Der Kern hält ihn bereit und baut ihn nur neu, wenn sich der
    /// Index geändert hat. Gleicher Stand = gleicher Index. `None`: nicht verfügbar (dann wie bisher über „index“).
    fn index_cached(&mut self) -> Option<(u64, Arc<String>)> {
        None
    }
}

/// Zugang des Kerns aus beliebigen Fäden: Ereignisse an die Oberfläche, Aufträge in der Auftragsliste,
/// Befehlszeilen-Sitzungen mit den Zugangsdaten des Kerns, SNMP, externe Programme mit Zugangsdaten.
pub trait HostShared: Send + Sync {
    fn call(&self, op: &str, args: Value) -> Result<Value, String>;
}

/// Vor dem Start im UI-Faden anmelden, im letzten ausführenden Faden fallen lassen.
/// Unabhängig von der Anzeige und von einer bloßen Abbruchanforderung.
/// Der JSON-Kanal erhält die binäre Schnittstelle zu älteren Hosts.
#[must_use]
pub struct Maintenance {
    shared: Arc<dyn HostShared>,
    id: Option<u64>,
}

impl Maintenance {
    pub fn begin(shared: &Arc<dyn HostShared>) -> Self {
        // Ältere Hosts kennen die Operation nicht.
        let id = shared.call("maintenance_begin", Value::Null).ok().and_then(|v| v.as_u64());
        Self { shared: shared.clone(), id }
    }
}

impl Drop for Maintenance {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            let _ = self.shared.call("maintenance_end", json!(id));
        }
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Typisierte Hilfen über den JSON-Operationen des Hosts.
pub trait HostExt {
    fn call_json(&mut self, op: &str, args: Value) -> Result<Value, String>;

    /// Der ganze Index (Kopie).
    fn index(&mut self) -> Index {
        self.index_owned()
    }
    fn index_owned(&self) -> Index;
    /// Der Index lesend (bei Bibliotheken der Zwischenspeicher, neu geholt nur bei geändertem Stand).
    fn index_borrow(&self) -> &Index;
    /// Zeile ins Diagnoseprotokoll des Kerns (nur wenn es eingeschaltet ist; ab 0.1.76, ältere Kerne übergehen
    /// den Aufruf). Für Zeitmessungen innerhalb einer Erweiterung.
    fn diag(&mut self, text: &str) {
        let _ = self.call_json("diag", json!({ "text": text }));
    }
    /// Dauer seit `t0` ins Diagnoseprotokoll, wenn sie `min_ms` erreicht.
    fn diag_since(&mut self, t0: std::time::Instant, min_ms: u128, what: &str) {
        let ms = t0.elapsed().as_millis();
        if ms >= min_ms {
            self.diag(&format!("{what} {ms} ms"));
        }
    }
    /// Laufende Abfrage eines Ziels merken bzw. beenden (keine doppelten Starts; die Übersicht zeigt „läuft“).
    fn busy_set(&mut self, key: &str, job: u64) {
        let _ = self.call_json("busy_set", json!({ "key": key, "job": job }));
    }
    fn busy_clear(&mut self, key: &str) {
        let _ = self.call_json("busy_clear", json!({ "key": key }));
    }
    /// Läuft für das Ziel schon eine Abfrage? Dann ihre Auftragsnummer.
    fn busy(&mut self, key: &str) -> Option<u64> {
        self.call_json("busy", json!({ "key": key })).ok().and_then(|v| v.as_u64())
    }
    /// Geänderten Index übernehmen (Rückgängig-Eintrag `label`, Ablage im Tresor, Baum neu laden). Die Erweiterung
    /// nennt dabei die Datenbankversion, mit der sie gebaut ist (`datenmodell`); kennt sie nicht die aktuelle, lehnt
    /// der Kern das Zurückschreiben ab, damit keine Felder verloren gehen.
    fn index_apply(&mut self, index: &Index, label: &str) -> Result<(), String> {
        self.call_json("index_apply", json!({ "index": index, "label": label, "datenmodell": rj_core::model::SCHEMA_VERSION })).map(|_| ())
    }
    /// Geänderten Index einsetzen, ohne Rückgängig-Eintrag: innerhalb einer Operation des Kerns, die danach selbst
    /// übernimmt (z. B. Eigenschaften eines Ordners speichern). Mit Datenbankversion wie [`Host::index_apply`].
    fn index_set(&mut self, index: &Index) -> Result<(), String> {
        self.call_json("index_set", json!({ "index": index, "datenmodell": rj_core::model::SCHEMA_VERSION })).map(|_| ())
    }
    /// Bearbeitungsbefehl des Kerns (wie aus der Oberfläche).
    fn edit(&mut self, cmd: Value) -> Result<Value, String> {
        self.call_json("edit", cmd)
    }
    /// Ziel aus dem Index (Kopie). Seit 0.1.76 aus dem Index-Zwischenspeicher statt je Aufruf über die Grenze
    /// (gleicher Stand wie der Kern; nach einer Änderung über den Host wird der Index neu geholt).
    fn target(&mut self, id: Uuid) -> Option<Target> {
        match self.index_borrow().path_to(id)?.last()? {
            rj_core::Node::Target(t) => Some(t.clone()),
            _ => None,
        }
    }
    /// Ordner aus dem Index (Kopie; auch die Wurzel), siehe [`HostExt::target`].
    fn folder(&mut self, id: Uuid) -> Option<Folder> {
        let idx = self.index_borrow();
        if id == idx.root.id {
            return Some(idx.root.clone());
        }
        rj_core::edit::folder(idx, id).cloned()
    }
    /// Einstellungsabschnitt der Erweiterung (Zusatzschlüssel in `[features]`).
    fn settings_section<T: DeserializeOwned + Default>(&mut self) -> T {
        self.call_json("settings_extra", Value::Null).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    fn set_settings_section<T: Serialize>(&mut self, v: &T) {
        let _ = self.call_json("set_settings_extra", serde_json::to_value(v).unwrap_or(Value::Null));
    }
    /// Einstellungen des Kerns als JSON (`mcp_hide_addresses`, …).
    fn core_settings(&mut self) -> Value {
        self.call_json("settings_core", Value::Null).unwrap_or(Value::Null)
    }
    fn data_dir(&mut self) -> std::path::PathBuf {
        std::path::PathBuf::from(self.call_json("data_dir", Value::Null).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default())
    }
    fn text(&mut self, key: &str) -> String {
        self.call_json("text", json!({ "key": key })).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| key.to_string())
    }
    fn demo(&mut self) -> bool {
        self.call_json("demo", Value::Null).ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }
    /// Schlüsseldatenbank geöffnet (nicht gesperrt)?
    fn vault_open(&mut self) -> bool {
        self.call_json("vault_open", Value::Null).ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }
    fn read_only(&mut self) -> bool {
        self.call_json("read_only", Value::Null).ok().and_then(|v| v.as_bool()).unwrap_or(true)
    }
    /// Geräteart je Ziel (aus dem Inventar).
    /// Schlüssel aller bekannten Gerätearten in einem Aufruf (Ziel-ID → `DeviceInfo::key`). Ab 0.1.76; ältere Kerne
    /// kennen die Operation nicht (`None`).
    fn device_keys(&mut self) -> Option<std::collections::HashMap<Uuid, String>> {
        let v = self.call_json("device_keys", Value::Null).ok()?;
        Some(v.as_object()?.iter().filter_map(|(k, v)| Some((Uuid::parse_str(k).ok()?, v.as_str()?.to_string()))).collect())
    }
    fn device(&mut self, id: Uuid) -> Option<DeviceInfo> {
        self.call_json("device", json!({ "id": id })).ok().and_then(|v| serde_json::from_value(v).ok())
    }
    fn set_device(&mut self, id: Uuid, d: Option<&DeviceInfo>) {
        let _ = self.call_json("set_device", json!({ "id": id, "device": d }));
    }
    /// Gespeichertes Inventar eines Ziels bzw. Gasts (`key`): `{ fields: [...], web_way }` (Felder wie die Übersicht).
    fn inventory(&mut self, key: &str) -> Option<Value> {
        self.call_json("inventory", json!({ "key": key })).ok().filter(|v| !v.is_null())
    }
    /// Wert anbieten (wie eine Quelle des Kerns): `source` nennt die Herkunft.
    fn inventory_offer(&mut self, key: &str, field: &str, value: &str, source: &str) -> Result<(), String> {
        self.call_json("inventory_offer", json!({ "key": key, "field": field, "value": value, "source": source })).map(|_| ())
    }
    /// Zuletzt geprüfte Adresse eines Ziels (Dienstprüfung), falls sie von der eingetragenen abweicht.
    fn services_ip(&mut self, key: &str) -> Option<String> {
        self.call_json("services_ip", json!({ "key": key })).ok().and_then(|v| v.as_str().map(str::to_string))
    }
    /// Zugangsschein für Befehlszeilen-Sitzungen zu einem Ziel (SSH mit den Zugangsdaten des Ziels bzw. Wegs).
    fn cli_ticket(&mut self, target: Uuid) -> Result<CliTicket, String> {
        self.call_json("cli_ticket", json!({ "target": target })).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein Ticket".to_string()))
    }
    /// Zugangsschein mit den Zugangsdaten eines Ziels, aber für eine andere Adresse (z. B. AP des Controllers).
    fn cli_ticket_at(&mut self, target: Uuid, host: &str, port: u16) -> Result<CliTicket, String> {
        self.call_json("cli_ticket", json!({ "target": target, "host": host, "port": port })).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein Ticket".to_string()))
    }
    /// Ampel eines Ziels (wie im Baum), falls bekannt.
    fn light(&mut self, id: Uuid) -> Value {
        self.call_json("light", json!({ "id": id })).unwrap_or(Value::Null)
    }
    /// Zugangsschein für eine Adresse mit einem Anmeldeobjekt (`login`) oder dem Anmeldeobjekt eines Ordners für einen
    /// Zugangsdaten-Slot (`folder` + `slot`).
    fn cli_ticket_for(&mut self, host: &str, port: u16, how: Value) -> Result<CliTicket, String> {
        let mut a = how;
        a["host"] = json!(host);
        a["port"] = json!(port);
        self.call_json("cli_ticket", a).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein Ticket".to_string()))
    }
    /// Hat der Ordner (oder einer darüber) den benannten Zugangsdatensatz `slot`?
    fn folder_has_slot(&mut self, folder: Uuid, slot: &str) -> bool {
        self.call_json("folder_has_slot", json!({ "folder": folder, "slot": slot })).ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }
    /// Ticket für PowerShell-Remoting zu einem Windows-Ziel (RDP oder PowerShell-Remoting; Transport und
    /// Zugangsdaten wie beim Inventar des Kerns). Skripte damit über [`HostSharedExt::ps_run`]. Ab 0.1.85; ältere
    /// Kerne antworten mit einem Fehler.
    fn ps_ticket(&mut self, target: Uuid) -> Result<CliTicket, String> {
        self.call_json("ps_ticket", json!({ "target": target })).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein PowerShell-Ticket".to_string()))
    }
    /// HTTPS-Ticket: Der Kern ruft HTTPS mit Zugangsdaten auf, die die Erweiterung nie sieht. `how`: `target`
    /// (Kennung) mit optionalem `secret` (benanntes Geheimnis des Ziels) oder `way` (Name oder Kennung eines
    /// Zugangswegs) und `port`; die Adresse kommt immer aus dem
    /// Ziel bzw. Weg. `auth`: `{"kind":"header","name":"X-API-KEY"}`, `{"kind":"bearer"}`, `{"kind":"basic"}` oder
    /// `{"kind":"none"}`. Anfragen mit [`HostShared::http_request`].
    fn http_ticket(&mut self, how: Value) -> Result<CliTicket, String> {
        self.call_json("http_ticket", how).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein HTTPS-Ticket".to_string()))
    }
    /// Ist am Ziel das benannte Geheimnis (z. B. „API-Schlüssel“) hinterlegt? Der Wert selbst ist nie lesbar; gesetzt
    /// wird er über die Eigenschaften (Feld `secrets` beim Speichern) und genutzt über ein HTTPS-Ticket
    /// (`{"target", "secret"}`).
    fn secret_state(&mut self, target: Uuid, name: &str) -> bool {
        self.call_json("secret_state", json!({ "target": target, "name": name })).ok().and_then(|v| v["set"].as_bool()).unwrap_or(false)
    }
    /// Eigene Zugangsdaten des Zugangswegs `way` als Geheimnis `name` des Ziels übernehmen und den Weg entfernen
    /// (Umstellung älterer Einrichtungen; der Wert verlässt den Kern nicht). `true`, wenn umgestellt.
    fn secret_from_way(&mut self, target: Uuid, way: &str, name: &str) -> Result<bool, String> {
        self.call_json("secret_from_way", json!({ "target": target, "way": way, "name": name })).map(|v| v["moved"].as_bool().unwrap_or(false))
    }
    /// Zertifikat (`host:port`, SHA-256-Fingerabdruck) für HTTPS-Tickets annehmen – nur nach Bestätigung durch den
    /// Anwender (Rückfrage der Erweiterung bei einer Antwort `{"certificate":{…}}`) und nur den Abdruck, den der Server
    /// zuletzt vorgelegt hat.
    fn https_accept_certificate(&mut self, host_port: &str, fingerprint: &str) -> Result<(), String> {
        self.call_json("https_accept_certificate", json!({ "host": host_port, "fingerprint": fingerprint })).map(|_| ())
    }
    /// Liste erlaubter Host keys (Server, die ein Gerät selbst anspricht) aus der Schlüsseldatenbank; gesperrt: leer.
    /// Ab 0.1.92.
    fn allowed_host_keys(&mut self) -> Vec<rj_core::TrustEntry> {
        self.call_json("allowed_host_keys", Value::Null).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    /// Diese Liste ganz ersetzen (Fehler, wenn die Schlüsseldatenbank gesperrt oder nur lesbar ist). Ab 0.1.92.
    fn set_allowed_host_keys(&mut self, keys: &[rj_core::TrustEntry]) -> Result<(), String> {
        self.call_json("set_allowed_host_keys", json!({ "keys": keys })).map(|_| ())
    }
    /// Früheren eigenen Bestand solcher Host keys anbieten: Der Kern übernimmt ihn nach dem Entsperren einmal je
    /// Schlüsseldatenbank, zusammen mit den Dateien dieses Arbeitsplatzes und nach Rückfrage. `source`: fester Schlüssel für
    /// den Merker; `origin`: Herkunft, wie die Rückfrage sie nennt. Ab 0.1.92.
    fn offer_allowed_host_keys(&mut self, source: &str, origin: &str, keys: &[rj_core::TrustEntry]) {
        let _ = self.call_json("offer_allowed_host_keys", json!({ "source": source, "origin": origin, "keys": keys }));
    }
    /// Zugangsdaten eines Ziels bzw. Ordners für SNMP als Schein.
    fn snmp_ticket(&mut self, folder: Uuid) -> Result<CliTicket, String> {
        self.call_json("snmp_ticket", json!({ "folder": folder })).and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein SNMP-Zugang".to_string()))
    }
    /// SNMPv3-Schein aus einem Anmeldeobjekt (Benutzer, Kennwort zur Authentisierung, geschütztes Feld zur
    /// Verschlüsselung) für eine Adresse; `auth`: `sha256` oder `sha1`, `priv`: `aes128` oder `none`; `lenient`:
    /// eine angegebene Höchstgröße der Gegenstelle über der eigenen Puffergröße begrenzen statt ablehnen. Ab 0.1.72.
    fn snmp_ticket_login(&mut self, login: Uuid, host: &str, auth: &str, privacy: &str, lenient: bool) -> Result<CliTicket, String> {
        self.call_json("snmp_ticket", json!({ "login": login, "host": host, "auth": auth, "priv": privacy, "lenient": lenient }))
            .and_then(|v| v.get("ticket").and_then(Value::as_u64).map(CliTicket).ok_or_else(|| "Kein SNMP-Zugang".to_string()))
    }
    /// Konfigablage eines Ordners: Stand (`path`, `exists`, `needs_entry`).
    fn cfgstore_state(&mut self, folder: Uuid, name: &str) -> Result<Value, String> {
        self.call_json("cfgstore_state", json!({ "folder": folder, "name": name }))
    }
    /// Eintrag „Configuration Backup“ in der Haupt-KDBX anlegen (nach Rückfrage in der Oberfläche).
    fn cfgstore_ensure_entry(&mut self) -> Result<(), String> {
        self.call_json("cfgstore_ensure_entry", Value::Null).map(|_| ())
    }
    /// Konfigablage öffnen (`create`: auch anlegen); Griff für die nebenläufigen Operationen, `None` = keine Datei.
    fn cfgstore_open(&mut self, folder: Uuid, name: &str, create: bool) -> Result<Option<u64>, String> {
        self.call_json("cfgstore_open", json!({ "folder": folder, "name": name, "create": create })).map(|v| v["handle"].as_u64())
    }
    /// Anmeldeobjekt anlegen (Zugangsdaten aus der Vorlage `template`, sonst leer); liefert `id`, `entry`,
    /// `missing_template`.
    fn login_create(&mut self, folder: Uuid, name: &str, title: &str, template: Option<&str>) -> Result<Value, String> {
        self.call_json("login_create", json!({ "folder": folder, "name": name, "title": title, "template": template }))
    }
    /// Operation einer anderen Erweiterung (`to` = Kennung) über den Kern als Vermittler; Fehler, wenn sie nicht
    /// geladen und freigeschaltet ist oder die Operation nicht kennt.
    fn plugin_call(&mut self, to: &str, op: &str, args: Value) -> Result<Value, String> {
        self.call_json("plugin_call", json!({ "to": to, "op": op, "args": args }))
    }
    /// Kennungen der freigeschalteten Erweiterungen, die die Anschlussstelle `anschluss` anbieten (Manifest
    /// `stellt_bereit`), in Ladereihenfolge.
    fn providers(&mut self, anschluss: &str) -> Vec<String> {
        self.call_json("providers", json!({ "anschluss": anschluss })).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    /// Arten der Standard-Anmeldeobjekte (Kennung, Vorlagenname, Netzwerkordner?) – Kern plus Erweiterungen.
    fn login_kinds(&mut self) -> Vec<(String, String, bool)> {
        self.call_json("login_kinds", Value::Null).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    /// Name des Programms mit Fassung (Über, Berichte).
    fn edition(&mut self) -> String {
        self.call_json("edition", Value::Null).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "remotejoe".into())
    }
    /// Fassung des laufenden Programms (z. B. „0.1.69“), nicht die der Erweiterung. Ein älterer Kern ohne diese Abfrage
    /// liefert die Fassung des Kerns, gegen den die Erweiterung gebaut wurde.
    fn program_version(&mut self) -> String {
        self.call_json("program_version", Value::Null).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| rj_core::schema::PROGRAM_VERSION.into())
    }
    /// Baum neu laden lassen (nach Änderungen am Index durch die Erweiterung).
    fn tree_changed(&mut self) {
        let _ = self.call_json("tree_changed", Value::Null);
    }
    /// Nur Darstellung im Baum: Ziele unter einem anderen Ziel desselben Ordners zeigen (`parents`: Kind → Eltern);
    /// ersetzt die frühere Meldung derselben Quelle (`source`, Kennung der Erweiterung), leer = keine. Der Bestand
    /// bleibt unverändert. Ab 0.1.75; ältere Kerne kennen die Operation nicht (Fehler, wird ignoriert).
    fn tree_display_parents(&mut self, source: &str, parents: &std::collections::HashMap<Uuid, Uuid>) {
        let map: Map<String, Value> = parents.iter().map(|(c, p)| (c.to_string(), Value::from(p.to_string()))).collect();
        let _ = self.call_json("tree_display_parents", json!({ "source": source, "parents": map }));
    }
    /// Nur Darstellung im Baum: Ordner, die als gruppiert gelten (eigenes Symbol, auf Wunsch vor den übrigen);
    /// ersetzt die frühere Meldung derselben Quelle (`source`), leer = keine. Ab 0.1.76; ältere Kerne kennen die
    /// Operation nicht (Fehler, wird ignoriert).
    fn tree_grouped_folders(&mut self, source: &str, ids: &std::collections::HashSet<Uuid>) {
        let list: Vec<Value> = ids.iter().map(|i| Value::from(i.to_string())).collect();
        let _ = self.call_json("tree_grouped_folders", json!({ "source": source, "ids": list }));
    }
    /// Kurzform: Name und Pfad eines Knotens.
    fn node_path(&mut self, id: Uuid) -> String {
        self.call_json("node_path", json!({ "id": id })).ok().map(|v| s(&v, "path")).unwrap_or_default()
    }
}

impl HostExt for dyn Host + '_ {
    fn call_json(&mut self, op: &str, args: Value) -> Result<Value, String> {
        self.call(op, args)
    }
    fn index_owned(&self) -> Index {
        self.index_ref().clone()
    }
    fn index_borrow(&self) -> &Index {
        self.index_ref()
    }
}

/// Gespeichertes Inventar eines Ziels (Sicht der Erweiterung): Felder mit Wert und Quelle.
#[derive(Debug, Clone, Default)]
pub struct InvView {
    pub fields: Vec<Value>,
    /// Geräteart erkannt und ein Zugangsweg von einer Erweiterung geprüft bzw. angelegt (einmalig).
    pub web_way: bool,
}

impl InvView {
    pub fn load(host: &mut dyn Host, key: &str) -> InvView {
        let v = host.inventory(key).unwrap_or(Value::Null);
        InvView::from_json(&v)
    }
    pub fn from_json(v: &Value) -> InvView {
        InvView { fields: v["fields"].as_array().or(v.as_array()).cloned().unwrap_or_default(), web_way: v["web_way"].as_bool().unwrap_or(false) }
    }
    /// Gültiger Wert eines Felds (wie die Übersicht ihn zeigt).
    pub fn value(&self, key: &str) -> Option<String> {
        self.fields.iter().find(|f| f["key"] == key).and_then(|f| f["value"].as_str()).filter(|s| !s.is_empty()).map(str::to_string)
    }
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// Stammt ein Fehlertext von einem unbekannten oder geänderten Host-Schlüssel? Dann wurde nicht verbunden und kein Kennwort gesendet; die
/// Oberfläche zeigt dazu die Warnkarte aus `rjhostkey.h`.
pub fn host_key_changed(error: &str) -> bool {
    error.contains("Host-Schlüssel von ") && (error.contains("hat sich geändert") || error.contains("ist unbekannt"))
}

/// Typisierte Hilfen über dem nebenläufigen Zugang.
pub trait HostSharedExt {
    fn call_json(&self, op: &str, args: Value) -> Result<Value, String>;

    /// Ereignis an die Oberfläche: Ergebnis eines Auftrags (`kind`, Ziel, JSON).
    fn job_result(&self, job: u64, kind: &str, target: &str, json: &Value) {
        let _ = self.call_json("event", json!({ "job": job, "kind": kind, "target": target, "json": json.to_string() }));
    }
    fn tree_changed(&self) {
        let _ = self.call_json("tree_changed", Value::Null);
    }
    /// Host-Operation im Faden der Oberfläche nachholen (Inventar anbieten, Geräteart setzen, Index übernehmen, …).
    fn defer(&self, op: &str, args: Value) {
        let _ = self.call_json("defer", json!({ "op": op, "args": args }));
    }
    /// Eigene Operation der Erweiterung im Faden der Oberfläche nachholen (mit Host).
    fn defer_plugin_op(&self, op: &str, args: Value) {
        self.defer("plugin_op", json!({ "op": op, "args": args }));
    }
    /// Auftrag in der Auftragsliste anmelden (die Erweiterung führt ihn in einem eigenen Faden aus).
    fn job_begin(&self, label: &str) -> u64 {
        self.call_json("job_begin", json!({ "label": label })).ok().and_then(|v| v.get("id").and_then(Value::as_u64)).unwrap_or(0)
    }
    fn job_end(&self, id: u64) {
        let _ = self.call_json("job_end", json!({ "id": id }));
    }
    /// Text eines laufenden Auftrags nachführen (Fortschritt in der Statuszeile).
    fn job_label(&self, id: u64, label: &str) {
        let _ = self.call_json("job_label", json!({ "id": id, "label": label }));
    }
    /// Laufenden Dialog über diesen Schein abbrechen (die Verbindung wird getrennt, `cli_run` kehrt mit einem Fehler
    /// zurück). Ohne Wirkung, wenn gerade nichts läuft; ältere Kerne kennen den Aufruf nicht. Ab 0.1.88.
    fn cli_abort(&self, ticket: CliTicket) {
        let _ = self.call_json("cli_abort", json!({ "ticket": ticket.0 }));
    }
    fn job_cancelled(&self, id: u64) -> bool {
        self.call_json("job_cancelled", json!({ "id": id })).ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }
    /// Befehlszeilen-Sitzung mit einem Zugangsschein: je Aufruf eine Verbindung, die Befehle, dann trennen.
    fn cli_run(&self, ticket: CliTicket, cmds: &[&str], opts: &CliOptions) -> Result<CliOutput, String> {
        let steps: Vec<DialogStep> = cmds.iter().map(|c| DialogStep::cmd(c)).collect();
        self.cli_run_steps(ticket, &steps, opts)
    }
    fn cli_run_steps(&self, ticket: CliTicket, steps: &[DialogStep], opts: &CliOptions) -> Result<CliOutput, String> {
        let v = self.call_json("cli_run", json!({ "ticket": ticket.0, "steps": steps, "options": opts }))?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    /// PowerShell-Skript über ein Ticket aus [`HostExt::ps_ticket`]: Ausgabezeilen und Fehlerzeilen. Ab 0.1.85.
    fn ps_run(&self, ticket: CliTicket, script: &str) -> Result<PsOutput, String> {
        let v = self.call_json("ps_run", json!({ "ticket": ticket.0, "script": script }))?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    /// HTTPS-Anfrage über ein HTTPS-Ticket. `req`: `method`, `path` (mit Abfrage), `body` (JSON) oder `body_text`,
    /// `headers`, `timeout_secs`. Antwort: `status`, `headers`, `json` bzw. `body`/`body_b64`. Bei unbekanntem oder
    /// geändertem Zertifikat ist der Fehler JSON `{"certificate":{"host","fingerprint","old"}}`.
    fn http_request(&self, ticket: CliTicket, req: Value) -> Result<Value, String> {
        let mut a = req;
        a["ticket"] = json!(ticket.0);
        self.call_json("http_request", a)
    }
    /// Verzeichnis über ein Ticket lesen. `protocol`: `sftp` (SFTP-Subsystem der SSH-Verbindung,
    /// keine Shell), `ftp` oder `ftps` (explizit; unbekanntes Zertifikat wie bei `http_request` als Fehler
    /// `{"certificate":…}`). `path` auf dem Server, Unterverzeichnisse bis `depth` Ebenen (höchstens 8). Je Eintrag
    /// `{ path, name, dir, size, mtime }` (`path` relativ zu `path`, `mtime` Sekunden seit 1970). Ab 0.1.80.
    fn file_list(&self, ticket: CliTicket, protocol: &str, path: &str, depth: u32) -> Result<Vec<Value>, String> {
        self.call_json("file_list", json!({ "ticket": ticket.0, "protocol": protocol, "path": path, "depth": depth })).map(|v| v.as_array().cloned().unwrap_or_default())
    }
    /// Datei über einen Schein holen (`remote` auf dem Server nach `local`, wird überschrieben); Bytes. Ab 0.1.80.
    fn file_get(&self, ticket: CliTicket, protocol: &str, remote: &str, local: &std::path::Path) -> Result<u64, String> {
        self.call_json("file_get", json!({ "ticket": ticket.0, "protocol": protocol, "remote": remote, "local": local })).map(|v| v["bytes"].as_u64().unwrap_or(0))
    }
    /// Datei über einen Schein ablegen (`local` nach `remote` auf dem Server, wird überschrieben); Bytes. Ab 0.1.80.
    fn file_put(&self, ticket: CliTicket, protocol: &str, local: &std::path::Path, remote: &str) -> Result<u64, String> {
        self.call_json("file_put", json!({ "ticket": ticket.0, "protocol": protocol, "local": local, "remote": remote })).map(|v| v["bytes"].as_u64().unwrap_or(0))
    }
    /// Verzeichnis über einen Schein anlegen (eine Ebene, `path` auf dem Server). Ab 0.1.90.
    fn file_mkdir(&self, ticket: CliTicket, protocol: &str, path: &str) -> Result<(), String> {
        self.call_json("file_mkdir", json!({ "ticket": ticket.0, "protocol": protocol, "path": path })).map(|_| ())
    }
    /// Host-Schlüssel eines SSH-Servers lesen, ohne Anmeldung; `known_hosts` bleibt unverändert. Je Schlüsselart ein Eintrag
    /// `{ algorithm, sha256, md5 }` (`sha256` als `SHA256:…`, `md5` als 16 Bytes mit Doppelpunkten). Blockiert, nur in
    /// einem Hintergrundfaden aufrufen. Ab 0.1.90.
    fn ssh_host_keys(&self, host: &str, port: u16) -> Result<Vec<Value>, String> {
        self.call_json("ssh_host_keys", json!({ "host": host, "port": port })).map(|v| v.as_array().cloned().unwrap_or_default())
    }
    /// Adresse und Port hinter einem Schein (ohne Zugangsdaten), z. B. für Protokolle.
    fn cli_ticket_info(&self, ticket: CliTicket) -> Value {
        self.call_json("cli_ticket_info", json!({ "ticket": ticket.0 })).unwrap_or(Value::Null)
    }
    /// SNMP: Werte lesen (`oids`) über den Schein eines Ordners.
    fn snmp_get(&self, ticket: CliTicket, host: &str, oids: &[&str]) -> Result<Value, String> {
        self.call_json("snmp_get", json!({ "ticket": ticket.0, "host": host, "oids": oids }))
    }
    /// SNMP: Teilbaum lesen (`prefix`, höchstens `max` Werte) über einen Schein. Ab 0.1.72.
    fn snmp_walk(&self, ticket: CliTicket, host: &str, prefix: &str, max: usize) -> Result<Value, String> {
        self.call_json("snmp_walk", json!({ "ticket": ticket.0, "host": host, "prefix": prefix, "max": max }))
    }
    /// Externes Programm mit den Zugangsdaten eines Scheins starten: `{{user}}`/`{{password}}` in Argumenten,
    /// Umgebungsvariablen und der ersten Eingabezeile (`stdin`) werden vom Kern ersetzt. Liefert die Prozessnummer;
    /// Ausgabe und Fehlerausgabe landen in `log_path`.
    fn run_external(&self, ticket: CliTicket, program: &str, args: &[String], env: &Map<String, Value>, cwd: &str, log_path: &str, stdin: Option<&str>) -> Result<u32, String> {
        self.call_json("run_external", json!({ "ticket": ticket.0, "program": program, "args": args, "env": env, "cwd": cwd, "log": log_path, "stdin": stdin })).and_then(|v| v.get("pid").and_then(Value::as_u64).map(|p| p as u32).ok_or_else(|| "Kein Prozess".into()))
    }
    fn external_stop(&self, pid: u32) {
        let _ = self.call_json("external_stop", json!({ "pid": pid }));
    }
    /// `{ running, code, known }` eines gestarteten Programms.
    fn external_state(&self, pid: u32) -> Value {
        self.call_json("external_state", json!({ "pid": pid })).unwrap_or(Value::Null)
    }
    fn text(&self, key: &str) -> String {
        self.call_json("text", json!({ "key": key })).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| key.to_string())
    }
    /// Konfigablage: Stand ablegen (`changed`, `stands`), speichern (`size`), lesen, schließen.
    fn cfgstore_add(&self, handle: u64, device: Uuid, group: &str, title: &str, url: &str, series: &str, stamp: &str, reason: &str, text: &str, keep: usize) -> Result<(bool, usize), String> {
        self.call_json("cfgstore_add", json!({ "handle": handle, "device": device, "group": group, "title": title, "url": url, "series": series, "stamp": stamp, "reason": reason, "text": text, "keep": keep }))
            .map(|v| (v["changed"].as_bool().unwrap_or(false), v["stands"].as_u64().unwrap_or(0) as usize))
    }
    fn cfgstore_save(&self, handle: u64) -> Result<u64, String> {
        self.call_json("cfgstore_save", json!({ "handle": handle })).map(|v| v["size"].as_u64().unwrap_or(0))
    }
    fn cfgstore_close(&self, handle: u64) {
        let _ = self.call_json("cfgstore_close", json!({ "handle": handle }));
    }
    fn cfgstore_devices(&self, handle: u64) -> Vec<Uuid> {
        self.call_json("cfgstore_devices", json!({ "handle": handle })).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }
    /// Stände eines Geräts: `[{ name, size, reason }]`, neueste zuerst.
    fn cfgstore_stands(&self, handle: u64, device: Uuid) -> Vec<Value> {
        self.call_json("cfgstore_stands", json!({ "handle": handle, "device": device })).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
    }
    fn cfgstore_checked(&self, handle: u64, device: Uuid) -> Option<String> {
        self.call_json("cfgstore_checked", json!({ "handle": handle, "device": device })).ok().and_then(|v| v.as_str().map(str::to_string))
    }
    fn cfgstore_text(&self, handle: u64, device: Uuid, name: &str) -> Option<String> {
        self.call_json("cfgstore_text", json!({ "handle": handle, "device": device, "name": name })).ok().and_then(|v| v.as_str().map(str::to_string))
    }
}

impl HostSharedExt for dyn HostShared + '_ {
    fn call_json(&self, op: &str, args: Value) -> Result<Value, String> {
        self.call(op, args)
    }
}

impl HostSharedExt for Arc<dyn HostShared> {
    fn call_json(&self, op: &str, args: Value) -> Result<Value, String> {
        self.as_ref().call(op, args)
    }
}

/// Angaben einer Erweiterung beim Anmelden.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginInfo {
    /// Kennung der Bibliothek, z. B. „netz“.
    pub id: String,
    /// Module darin (Lizenzkennungen).
    pub modules: Vec<ModuleInfo>,
    /// Fassung der Schnittstelle, gegen die sie gebaut wurde.
    pub api: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleInfo {
    pub id: String,
    /// Anzeigename (Lizenzseite, Über).
    pub name: String,
}

/// Fassung dieser Schnittstelle (Kern und Erweiterung müssen übereinstimmen).
/// Geschichte: 1 erste Fassung; 2 Beitrag zur Objektübersicht mit einer Stelle direkt nach dem Kopf.
pub const API_VERSION: u32 = 2;

/// Datei mit dem Manifest im Ordner einer Erweiterung (im Paket, von den signierten Prüfsummen erfasst).
pub const MANIFEST_FILE: &str = "manifest.json";

/// Manifest einer Erweiterungs-Bibliothek: was sie ist, was sie braucht, was sie anbietet. Dieselbe Datei liegt
/// im Paket (`manifest.json`, für Lader und Quelle) und ist in die Bibliothek eingebaut (`rj_plugin_manifest`).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    /// Kennung, zugleich Lizenzmodul und Ordnername (Kleinbuchstaben, Ziffern, Unterstrich).
    pub id: String,
    /// Anzeigename.
    pub name: String,
    /// Eigene Version der Erweiterung (SemVer), unabhängig von remotejoe.
    pub version: String,
    /// Fassung der Schnittstelle, gegen die sie gebaut ist (muss `API_VERSION` des Kerns gleichen).
    pub api: u32,
    /// Älteste Version von remotejoe, mit der sie läuft.
    pub min_remotejoe: String,
    /// Erweiterungen, die geladen und lizenziert sein müssen, z. B. eine Hersteller-Erweiterung ihre Oberfunktion:
    /// Kennung, wahlweise mit Mindestversion („beispiel>=1.2.0“), siehe [`dependency`].
    #[serde(default)]
    pub braucht: Vec<String>,
    /// Anschlussstellen, die sie anderen Erweiterungen anbietet, mit Fassung („adapter@3“; ohne Angabe Fassung 1),
    /// siehe [`interface`].
    #[serde(default)]
    pub stellt_bereit: Vec<String>,
    /// Anschlussstellen anderer Erweiterungen, die sie nutzt, mit der Fassung, gegen die sie gebaut ist
    /// („adapter@3“; ohne Angabe Fassung 1). Der Kern lädt sie nur, wenn der Anbieter genau diese Fassung anbietet.
    #[serde(default)]
    pub nutzt: Vec<String>,
}

/// Angabe aus `braucht` zerlegen: Kennung und Mindestversion („beispiel“ → ("beispiel", None),
/// „beispiel>=1.2.0“ → ("beispiel", Some("1.2.0"))).
pub fn dependency(entry: &str) -> (&str, Option<&str>) {
    match entry.split_once(">=") {
        Some((id, min)) => (id.trim(), Some(min.trim())),
        None => (entry.trim(), None),
    }
}

/// Anschlussstelle zerlegen: Name und Fassung („adapter“ → ("adapter", 1), „adapter@3“ → ("adapter", 3)). Eine
/// unlesbare Fassung zählt als 0 (passt zu nichts; [`Manifest::parse`] lehnt sie ab).
pub fn interface(entry: &str) -> (&str, u32) {
    match entry.split_once('@') {
        Some((name, v)) => (name.trim(), v.trim().parse().unwrap_or(0)),
        None => (entry.trim(), 1),
    }
}

impl Manifest {
    /// Kennungen aus `braucht` (ohne Mindestversion).
    pub fn braucht_ids(&self) -> Vec<String> {
        self.braucht.iter().map(|b| dependency(b).0.to_string()).collect()
    }

    /// Manifest aus JSON lesen und auf Vollständigkeit prüfen (Kennung, Name, Versionen).
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest = serde_json::from_str(text).map_err(|e| format!("Manifest unlesbar: {e}"))?;
        if m.id.is_empty() || !m.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
            return Err(format!("Manifest: Kennung „{}“ ungültig (Kleinbuchstaben, Ziffern, Unterstrich)", m.id));
        }
        if m.name.is_empty() || m.version.is_empty() || m.min_remotejoe.is_empty() {
            return Err(format!("Manifest der Erweiterung „{}“: Name, Version oder min_remotejoe fehlt", m.id));
        }
        if m.braucht_ids().iter().any(|b| b == &m.id) {
            return Err(format!("Manifest der Erweiterung „{}“ braucht sich selbst", m.id));
        }
        if let Some(b) = m.braucht.iter().find(|b| dependency(b).0.is_empty() || dependency(b).1.is_some_and(str::is_empty)) {
            return Err(format!("Manifest der Erweiterung „{}“: Angabe „{b}“ in braucht unlesbar", m.id));
        }
        if let Some(a) = m.stellt_bereit.iter().chain(&m.nutzt).find(|a| interface(a).0.is_empty() || interface(a).1 == 0) {
            return Err(format!("Manifest der Erweiterung „{}“: Anschlussstelle „{a}“ unlesbar (Name oder Name@Fassung)", m.id));
        }
        Ok(m)
    }
}

/// Eine Erweiterung. Alles, was der Kern von ihr wissen kann, läuft über diese Methoden. Jede Methode mit `host`
/// läuft im Faden der Oberfläche.
pub trait Plugin: Sync + Send {
    fn info(&self) -> PluginInfo;
    /// Freischaltung durch den Kern (Lizenz, Vorführung): `modules` = freigeschaltete Modulkennungen.
    fn configure(&self, active: &[String], demo: bool);
    /// Freigeschaltete Module (nach `configure`).
    fn active_modules(&self) -> Vec<String>;
    /// Nach dem Laden und Freischalten aller Erweiterungen (Faden der Oberfläche, in Ladereihenfolge): hier holt
    /// sich eine Hersteller-Erweiterung den Griff ihrer Oberfunktion und meldet sich dort an. Ein Fehler erscheint
    /// auf der Lizenzseite; die Erweiterung bleibt geladen.
    fn attach(&self, _host: &mut dyn Host) -> Result<(), String> {
        Ok(())
    }
    /// Operation ausführen; `None`, wenn die Erweiterung sie nicht kennt.
    ///
    /// Vom Kern gestellte Sammel-Operationen (freiwillig): `serial_presets` (ab 0.1.77) liefert Vorlagen für
    /// serielle Konsolen als Liste `[{ "name", "baud", "data_bits", "parity", "stop_bits", "flow", "line_end" }]`;
    /// der Kern zeigt sie im Zielobjekt als „Vorlage“ an und kennt selbst keine Gerätefamilien.
    fn handle(&self, host: &mut dyn Host, op: &str, c: &Value) -> Option<Result<Value, String>>;
    /// Oberflächentexte (JSON Schlüssel → Text) je Modul.
    fn texts(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn settings_json(&self, _host: &mut dyn Host, _m: &mut Map<String, Value>) {}
    fn set_settings(&self, _host: &mut dyn Host, _c: &Value) {}
    /// Alle Angaben für den Baum in einem Aufruf (siehe [`TreeMarks`]); Vorgabe: aus den Methoden je Ordner über
    /// den Index des Hosts. `None` liefert nur eine ältere Bibliothek, die die Methode nicht kennt – der Kern fragt
    /// dann wie früher je Ordner.
    fn tree_marks(&self, host: &mut dyn Host) -> Option<TreeMarks> {
        Some(TreeMarks::collect(self, host.index_ref()))
    }
    /// Trägt der Ordner Angaben der Erweiterung (eigenes Symbol, eigene Karte)?
    fn folder_marked(&self, _f: &Folder) -> bool {
        false
    }
    fn folder_virtual_children(&self, _f: &Folder) -> Vec<VirtualChild> {
        Vec::new()
    }
    /// Gerätearten von Zielen, die die Erweiterung an diesem Ordner führt (Ziel-ID → Klasse wie in [`DeviceInfo`]),
    /// für das Symbol im Baum. Aufgerufen nur für Ordner mit Angaben von Erweiterungen.
    fn folder_devices(&self, _f: &Folder) -> Vec<(Uuid, String)> {
        Vec::new()
    }
    /// Zeigt die Erweiterung diesen Ordner als einzelnen Eintrag? Dann das Symbol (`fa:<Name>`, siehe
    /// [`TreeMarks::folder_symbols`]). Aufgerufen nur für Ordner mit Angaben von Erweiterungen.
    fn folder_symbol(&self, _f: &Folder) -> Option<String> {
        None
    }
    /// Angaben für die Eigenschaften eines Ordners ergänzen.
    fn folder_editor_json(&self, _host: &mut dyn Host, _f: &Folder, _v: &mut Value) {}
    /// Formular der Eigenschaften eines Ordners übernehmen.
    fn folder_update(&self, _host: &mut dyn Host, _id: Uuid, _form: &Value) -> Result<(), String> {
        Ok(())
    }
    /// Ziel vor dem Speichern ergänzen (z. B. Adresse eines Zugangswegs).
    fn target_saving(&self, _t: &mut Target) {}
    /// Anteile an der Übersicht eines Ziels (`key`).
    fn overview_extra(&self, _host: &mut dyn Host, _key: &str) -> Map<String, Value> {
        Map::new()
    }
    /// Arten von Standard-Anmeldeobjekten (Kennung, Vorlagenname, Netzwerkordner?).
    fn login_kinds(&self) -> Vec<(&'static str, &'static str, bool)> {
        Vec::new()
    }
    /// Ordner, die die Erweiterung im Vorlagenordner braucht: je ein Pfad aus Ordnernamen unterhalb des Vorlagenordners
    /// (z. B. ein Ordner je Art von Vorlagen). „Vorlagenordner erstellen“ legt sie mit an; vorhandene Ordner gleichen
    /// Namens bleiben, wie sie sind.
    fn template_folders(&self) -> Vec<Vec<String>> {
        Vec::new()
    }
    /// Geräteart aus dem System-Feld des Inventars.
    fn device_info(&self, _system: &str) -> Option<DeviceInfo> {
        None
    }
    /// Zusätzliche Werkzeuge der Claude-Anbindung (Name, Beschreibung, Eingabe) und Aktionen mit Freigabe
    /// (Name, Beschreibung „Claude möchte … „Ziel““).
    fn mcp_tools(&self) -> Vec<Value> {
        Vec::new()
    }
    fn mcp_actions(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
    fn mcp_call(&self, _host: &mut dyn Host, _tool: &str, _args: &Value) -> Option<Result<Value, String>> {
        None
    }
    /// Eigene Arten beim Hinzufügen (`kind` von „add“).
    fn add_kinds(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn add_target(&self, _host: &mut dyn Host, _kind: &str, _parent: Uuid, _c: &Value) -> Option<Result<Value, String>> {
        None
    }
    /// Nach einer Inventur eines Ziels (z. B. Zugangsweg anlegen); `true` = etwas geändert.
    fn after_inventory(&self, _host: &mut dyn Host, _id: Uuid) -> bool {
        false
    }
    /// Inventar eines Ziels über eine offene SSH-Sitzung des Kerns (`ticket` läuft Befehle darauf), wenn Linux und
    /// Windows nicht geantwortet haben. `ip`: geprüfte Adresse. Liefert Felder, Quelle und Hinweis.
    fn ssh_inventory(&self, _shared: &Arc<dyn HostShared>, _ticket: CliTicket, _ip: Option<&str>) -> Option<Result<(Found, &'static str, Option<String>), String>> {
        None
    }
    /// Inventar eines Switches über seine Befehlszeile (Sammelinventur): Zugangsschein des Ziels.
    fn switch_inventory(&self, _shared: &Arc<dyn HostShared>, _ticket: CliTicket) -> Option<Result<Found, String>> {
        None
    }
    /// „Inventar abfragen“ eines Ziels selbst übernehmen (Hintergrund); `None` = Kernweg.
    fn inventory_query(&self, _host: &mut dyn Host, _target: &Target, _key: &str) -> Option<Result<Value, String>> {
        None
    }
    /// Bezeichnung eines Ports in der Dienstprüfung (z. B. 4343).
    fn port_label(&self, _port: u16) -> Option<&'static str> {
        None
    }
    /// Beim Sperren: Geheimnisse und laufende Stände verwerfen.
    fn wipe(&self) {}
}

#[cfg(test)]
mod tree_marks_tests {
    use super::*;

    struct Probe;
    impl Plugin for Probe {
        fn info(&self) -> PluginInfo {
            PluginInfo { id: "probe".into(), modules: Vec::new(), api: 0 }
        }
        fn configure(&self, _active: &[String], _demo: bool) {}
        fn active_modules(&self) -> Vec<String> {
            Vec::new()
        }
        fn handle(&self, _host: &mut dyn Host, _op: &str, _c: &Value) -> Option<Result<Value, String>> {
            None
        }
        fn folder_symbol(&self, f: &Folder) -> Option<String> {
            f.extra.get("probe").and_then(Value::as_str).map(str::to_string)
        }
    }

    /// Ordnersymbole: nur Ordner mit Angaben von Erweiterungen, nur eingebaute Symbole (`fa:`); beim Zusammenführen
    /// gilt die erste Meldung; die Form ohne das Feld bleibt lesbar.
    #[test]
    fn folder_symbols_collected_and_merged() {
        let mut idx = Index::default();
        let mut a = Folder::new("a");
        a.extra.insert("probe".into(), Value::from("fa:wifi"));
        let mut b = Folder::new("b");
        b.extra.insert("probe".into(), Value::from("eigen:x.svg"));
        let mut c = Folder::new("c");
        c.extra.insert("probe".into(), Value::from("fa:../x"));
        let d = Folder::new("d");
        let (ia, ib, ic, id) = (a.id, b.id, c.id, d.id);
        let mut top = Folder::new("oben");
        top.children.extend([rj_core::Node::Folder(a), rj_core::Node::Folder(b), rj_core::Node::Folder(c), rj_core::Node::Folder(d)]);
        idx.root.children.push(rj_core::Node::Folder(top));
        let m = TreeMarks::collect(&Probe, &idx);
        assert_eq!(m.folder_symbols.get(&ia).map(String::as_str), Some("fa:wifi"));
        assert!(!m.folder_symbols.contains_key(&ib) && !m.folder_symbols.contains_key(&ic) && !m.folder_symbols.contains_key(&id));
        let mut all = TreeMarks::default();
        all.merge(m.clone());
        let mut later = TreeMarks::default();
        later.folder_symbols.insert(ia, "fa:server".into());
        all.merge(later);
        assert_eq!(all.folder_symbols[&ia], "fa:wifi", "erste Meldung gilt");
        assert!(!all.is_empty());
        let old: TreeMarks = serde_json::from_str(r#"{"marked":[],"virtual_children":{},"devices":[]}"#).unwrap();
        assert!(old.folder_symbols.is_empty());
        assert!(!serde_json::to_string(&TreeMarks::default()).unwrap().contains("folder_symbols"));
        // Nur Symbol: beim Zusammenführen nur eingebaute Symbole, erste Meldung gilt.
        let mut icons = TreeMarks::default();
        icons.folder_icons.insert(ia, "fa:layer-group".into());
        icons.folder_icons.insert(ib, "eigen:x.svg".into());
        let mut zweite = TreeMarks::default();
        zweite.folder_icons.insert(ia, "fa:server".into());
        let mut alle = TreeMarks::default();
        alle.merge(icons);
        alle.merge(zweite);
        assert_eq!(alle.folder_icons.get(&ia).map(String::as_str), Some("fa:layer-group"));
        assert!(!alle.folder_icons.contains_key(&ib));
        assert!(old.folder_icons.is_empty());
    }

    /// Symbolfarbe und Zusatztext: nur bekannte Farben, kurzer Text ohne Umbruch, erste Meldung gilt.
    #[test]
    fn folder_colors_and_notes_merged() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut eins = TreeMarks::default();
        eins.folder_colors.extend([(a, "red".to_string()), (b, "#ff0000".to_string())]);
        eins.folder_notes.extend([(a, "Muster\n Text ".to_string()), (b, "  ".to_string())]);
        let mut zwei = TreeMarks::default();
        zwei.folder_colors.insert(a, "blue".into());
        zwei.folder_notes.insert(a, "spaeter".into());
        assert!(!zwei.is_empty());
        let mut alle = TreeMarks::default();
        alle.merge(eins);
        alle.merge(zwei);
        assert_eq!((alle.folder_colors.len(), alle.folder_colors[&a].as_str()), (1, "red"));
        assert_eq!((alle.folder_notes.len(), alle.folder_notes[&a].as_str()), (1, "Muster Text"));
        assert!(!serde_json::to_string(&TreeMarks::default()).unwrap().contains("folder_notes"));
    }
}

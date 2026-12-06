//! Eigene Symbole des Anwenders für Ziele und Ordner: Dateien (SVG, PNG) im Ordner `symbole/` des Datenordners.
//! remotejoe liefert sie nie aus und überträgt sie nicht; am Objekt steht nur der Dateiname (`eigen:<Datei>`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Ordner der eigenen Symbole (`<Datenordner>/symbole`).
pub fn dir() -> Option<PathBuf> {
    rj_core::config::data_dir().map(|d| d.join("symbole"))
}

/// Dateinamen der eigenen Symbole (SVG, PNG; gültige Namen), sortiert. Ein fehlender Ordner ergibt eine leere Liste.
pub fn files() -> Vec<String> {
    let Some(d) = dir() else { return Vec::new() };
    let mut out: Vec<String> = std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| rj_core::icon_valid(&format!("eigen:{n}")))
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Endungen vor der Dateiendung, die heruntergeladene Symboldateien aus Sammlungen tragen („name-solid-full.svg“).
/// Beim Zuordnen der von Erweiterungen vorgeschlagenen Namen zählen sie nicht; ein genau passender Name geht vor.
const SAMMLUNGS_ENDUNGEN: [&str; 6] = ["-brands-solid-full", "-solid-full", "-regular-full", "-brands", "-solid", "-regular"];

/// Name in Kleinschreibung ohne Sammlungsendung: „System-A-Brands-Solid-Full.svg“ → „system-a.svg“.
fn normalized(name: &str) -> String {
    let lower = name.to_lowercase();
    let Some((stem, ext)) = lower.rsplit_once('.') else { return lower };
    for s in SAMMLUNGS_ENDUNGEN {
        if let Some(base) = stem.strip_suffix(s) {
            if !base.is_empty() {
                return format!("{base}.{ext}");
            }
        }
    }
    lower
}

/// Zuordnung vorgeschlagener Dateinamen zu den Dateien im Symbolordner: erst genau (Groß-/Kleinschreibung egal), sonst
/// gleich bis auf eine Sammlungsendung.
pub struct Lookup {
    exact: HashMap<String, String>,
    loose: HashMap<String, String>,
}

impl Lookup {
    pub fn new(files: impl IntoIterator<Item = String>) -> Self {
        let mut exact = HashMap::new();
        let mut loose = HashMap::new();
        for f in files {
            loose.entry(normalized(&f)).or_insert_with(|| f.clone());
            exact.insert(f.to_lowercase(), f);
        }
        Self { exact, loose }
    }

    pub fn from_dir() -> Self {
        Self::new(files())
    }

    /// Vorhandene Datei zu einem vorgeschlagenen Namen.
    pub fn find(&self, wanted: &str) -> Option<String> {
        self.exact.get(&wanted.to_lowercase()).or_else(|| self.loose.get(&normalized(wanted))).cloned()
    }
}

/// Von Erweiterungen vorgeschlagene Dateinamen, zu denen beim letzten Aufbau des Baums keine Datei im Ordner lag
/// (Einstellungen → Darstellung → Symbole).
static MISSING: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

pub fn set_missing(names: impl IntoIterator<Item = String>) {
    let set: BTreeSet<String> = names.into_iter().filter(|n| rj_core::icon_valid(&format!("eigen:{n}"))).collect();
    *MISSING.lock().unwrap_or_else(|e| e.into_inner()) = set;
}

pub fn missing() -> Vec<String> {
    MISSING.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_names() {
        assert!(rj_core::icon_valid("eigen:server-a.svg"));
        assert!(!rj_core::icon_valid("eigen:script.sh"));
    }

    #[test]
    fn lookup_ignores_collection_suffixes_but_prefers_exact() {
        let l = Lookup::new(["System-A-brands-solid-full.svg".to_string(), "system-b-solid.svg".into(), "system-c.svg".into(), "system-c-regular-full.svg".into(), "system-d.png".into()]);
        assert_eq!(l.find("system-a.svg").as_deref(), Some("System-A-brands-solid-full.svg"));
        assert_eq!(l.find("system-b.svg").as_deref(), Some("system-b-solid.svg"));
        assert_eq!(l.find("system-c.svg").as_deref(), Some("system-c.svg"), "genauer Name geht vor");
        assert_eq!(l.find("SYSTEM-C-REGULAR-FULL.SVG").as_deref(), Some("system-c-regular-full.svg"));
        assert_eq!(l.find("system-d.svg"), None, "andere Dateiendung passt nicht");
        assert_eq!(l.find("system-e.svg"), None);
        assert_eq!(l.find("system-a-solid.svg").as_deref(), Some("System-A-brands-solid-full.svg"), "Endung auf beiden Seiten egal");
    }

    #[test]
    fn normalized_keeps_names_without_suffix() {
        assert_eq!(normalized("Ohne.svg"), "ohne.svg");
        assert_eq!(normalized("-solid.svg"), "-solid.svg", "leerer Rest bleibt unverändert");
        assert_eq!(normalized("x-regular.png"), "x.png");
    }

    #[test]
    fn missing_keeps_only_valid_sorted_names() {
        set_missing(["b.svg".to_string(), "../x".into(), "a.png".into(), "b.svg".into()]);
        assert_eq!(missing(), vec!["a.png".to_string(), "b.svg".into()]);
        set_missing(Vec::new());
        assert!(missing().is_empty());
    }
}

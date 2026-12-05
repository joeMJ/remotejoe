//! Eigene Symbole des Anwenders für Ziele und Ordner: Dateien (SVG, PNG) im Ordner `symbole/` des Datenordners.
//! remotejoe liefert sie nie aus und überträgt sie nicht; am Objekt steht nur der Dateiname (`eigen:<Datei>`).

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

#[cfg(test)]
mod tests {
    #[test]
    fn only_valid_names() {
        assert!(rj_core::icon_valid("eigen:server-a.svg"));
        assert!(!rj_core::icon_valid("eigen:script.sh"));
    }
}

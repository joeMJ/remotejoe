//! Oberflächentexte aus Ressourcendateien: `res/texte.de.json` (Kern) und je Modul `res/texte.<modul>.de.json`,
//! eingebunden nur mit dem Modul (die Fassung ohne Module enthält ihre Texte nicht).

use std::collections::HashMap;
use std::sync::OnceLock;

static TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Textdateien dieser Fassung.
fn sources() -> Vec<&'static str> {
    let mut v = vec![include_str!("../res/texte.de.json")];
    v.extend(crate::plugins::texts());
    v
}

fn table() -> &'static HashMap<String, String> {
    TEXTS.get_or_init(|| {
        let mut t = HashMap::new();
        for s in sources() {
            let part: HashMap<String, String> = serde_json::from_str(s).expect("Textdatei ist gültig");
            t.extend(part);
        }
        // macOS: Qt legt Strg-Kürzel auf die Befehlstaste; Texte nach Mac-Gewohnheit (⌥⇧⌘). Bausteine, die eine
        // Tastenfolge an das Ziel schicken (Steuerzeichen wie Strg+C), bleiben wörtlich; ebenso die Erklärung und die
        // Beispiele der Tastenfolge nach dem Verbinden (dort ist „Ctrl+Alt+T“ Schreibweise des Skripts).
        #[cfg(target_os = "macos")]
        for (k, v) in t.iter_mut() {
            if !k.starts_with("macro.send.") && !k.starts_with("edit.autokeys.") {
                *v = mac_keys(v);
            }
        }
        // Name der Fassung in Fenstertitel und Titelleiste.
        t.insert("app.title".into(), crate::plugins::APP_NAME.into());
        t
    })
}

/// Text zu einem Schlüssel; fehlt er, erscheint der Schlüssel selbst.
pub fn text(key: &str) -> &str {
    table().get(key).map(String::as_str).unwrap_or(key)
}

#[cfg(test)]
mod tests {

    #[test]
    fn known_and_unknown() {
        assert_eq!(super::text("state.connected"), "Verbunden");
        assert_eq!(super::text("gibt.es.nicht"), "gibt.es.nicht");
        assert_eq!(super::text("app.title"), crate::plugins::APP_NAME);
    }
}

/// „Strg+Umschalt+W“ → „⇧⌘W“, „Alt+↑“ → „⌥↑“, „Strg+F“ → „⌘F“ (Reihenfolge wie unter macOS: ⌥ ⇧ ⌘).
#[cfg(target_os = "macos")]
fn mac_keys(s: &str) -> String {
    const MODS: [(&str, char); 3] = [("Strg+", '⌘'), ("Umschalt+", '⇧'), ("Alt+", '⌥')];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        let starts_word = out.chars().last().is_none_or(|c| !c.is_alphanumeric());
        let mut chain: Vec<char> = Vec::new();
        let mut tail = rest;
        while starts_word {
            match MODS.iter().find(|(w, _)| tail.starts_with(w)) {
                Some((w, sym)) => {
                    chain.push(*sym);
                    tail = &tail[w.len()..];
                }
                None => break,
            }
        }
        if chain.is_empty() {
            let c = rest.chars().next().expect("nicht leer");
            out.push(c);
            rest = &rest[c.len_utf8()..];
        } else {
            for sym in ['⌃', '⌥', '⇧', '⌘'] {
                if chain.contains(&sym) {
                    out.push(sym);
                }
            }
            rest = tail;
        }
    }
    out
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::mac_keys;

    #[test]
    fn mac_shortcut_texts() {
        assert_eq!(mac_keys("Ziele suchen (Strg+F)"), "Ziele suchen (⌘F)");
        assert_eq!(mac_keys("Strg+Umschalt+W schließt den Tab"), "⇧⌘W schließt den Tab");
        assert_eq!(mac_keys("Vorgabe (Strg+Umschalt+Bild↑/↓)"), "Vorgabe (⇧⌘Bild↑/↓)");
        assert_eq!(mac_keys("Alt+Tab und Strg-Taste"), "⌥Tab und Strg-Taste");
        assert_eq!(mac_keys("&Anlegen (Strg+Eingabe)"), "&Anlegen (⌘Eingabe)");
        assert_eq!(mac_keys("ÜberStrg+F"), "ÜberStrg+F", "nur am Wortanfang");
        assert_eq!(super::text("macro.send.ins.ctrlc"), "Strg+C", "an das Ziel bleibt wörtlich");
        assert_eq!(super::text("search.placeholder"), "Ziele suchen (⌘F)");
    }
}

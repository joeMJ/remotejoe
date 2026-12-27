//! Ordner eines Moduls anlegen (mit Unterordnern für Netzwerk- und Serverkomponenten und Standard-Anmeldeobjekten) und der
//! Vorlagenordner `Templates` im Root, darin `Loginobjects` mit je einer Vorlage je Art (Server-Arten des Kerns und
//! die Zugangsdaten-Slots der Adapter).
//! Aus einer Vorlage übernimmt ein neues Anmeldeobjekt Benutzername und Kennwort.

use rj_core::edit;
use rj_core::{CredentialRef, Folder, FolderRole, Index, Login, Node};

/// Arten der Standard-Anmeldeobjekte (Kern plus die der Erweiterungen).
pub(crate) fn login_kinds() -> Vec<(&'static str, &'static str, bool)> {
    let mut v: Vec<(&'static str, &'static str, bool)> = rj_core::SITE_LOGIN_KINDS.to_vec();
    v.extend(crate::plugins::login_kinds());
    v
}
use rj_kdbx::CredentialData;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::app::App;

pub const TEMPLATES_NAME: &str = "Templates";
pub const LOGIN_TEMPLATES_NAME: &str = "Loginobjects";
pub const NETWORK_NAME: &str = "Netzwerkkomponenten";
pub const SERVERS_NAME: &str = "Serverkomponenten";

/// Vorlagenordner im Root immer ganz oben (nach jeder Änderung aufgerufen).
pub fn pin_templates(index: &mut Index) {
    let c = &mut index.root.children;
    let first = c.iter().position(|n| matches!(n, Node::Folder(f) if f.role == Some(FolderRole::Templates)));
    if let Some(i) = first.filter(|i| *i > 0) {
        let n = c.remove(i);
        c.insert(0, n);
    }
}

/// Ist der Ordner der Vorlagenordner oder liegt er darin?
pub(crate) fn in_templates(index: &Index, folder: Uuid) -> bool {
    let is = |n: &Node| matches!(n, Node::Folder(f) if f.role == Some(FolderRole::Templates));
    index.path_to(folder).is_some_and(|p| p.iter().copied().any(is))
}

/// Ordner der Anmelde-Vorlagen (`Templates/Loginobjects`), falls vorhanden.
pub(crate) fn login_templates_folder(index: &Index) -> Option<Uuid> {
    fn find_role(f: &Folder, role: FolderRole) -> Option<&Folder> {
        if f.role == Some(role) {
            return Some(f);
        }
        f.children.iter().find_map(|n| match n {
            Node::Folder(sub) => find_role(sub, role),
            Node::Target(_) => None,
        })
    }
    let root = &index.root;
    root.children
        .iter()
        .find_map(|n| match n {
            Node::Folder(t) if t.role == Some(FolderRole::Templates) => child_with_role(t, FolderRole::LoginTemplates),
            _ => None,
        })
        .or_else(|| find_role(root, FolderRole::LoginTemplates).map(|f| f.id))
}

pub(crate) fn child_with_role(f: &Folder, role: FolderRole) -> Option<Uuid> {
    f.children.iter().find_map(|n| match n {
        Node::Folder(sub) if sub.role == Some(role) => Some(sub.id),
        _ => None,
    })
}

impl App {



    /// Vorlagenordner anlegen bzw. ergänzen: `Templates` (Root, oben), darin `Loginobjects` mit je einem leeren
    /// Anmeldeobjekt je Art und die Ordner der Erweiterungen ([`crate::plugins::template_folders`]). Vorhandenes bleibt
    /// unverändert.
    pub fn templates_folder_create(&mut self) -> Result<Value, String> {
        self.templates_folder_create_with(&crate::plugins::template_folders())
    }

    /// Gibt es den Vorlagenordner, ist er vollständig, und was legt „Vorlagenordner erstellen“ an? Für die Frage beim Start:
    /// `exists` (Ordner `Templates` im Root), `complete` (nichts fehlt), `logins` und `folders` (alles, was „Erstellen“
    /// anlegt; Ebenen mit „ › “ verbunden) sowie `missing_logins_folder`, `missing_logins` und `missing_folders` (nur das
    /// Fehlende).
    pub fn templates_folder_info(&self) -> Value {
        self.templates_folder_info_with(&crate::plugins::template_folders())
    }

    /// Wie [`Self::templates_folder_info`], mit den Ordnern `paths` der Erweiterungen.
    pub(crate) fn templates_folder_info_with(&self, paths: &[Vec<String>]) -> Value {
        let tpl = self.index.root.children.iter().find_map(|n| match n {
            Node::Folder(f) if f.role == Some(FolderRole::Templates) => Some(f),
            _ => None,
        });
        let lid = tpl.and_then(|t| child_with_role(t, FolderRole::LoginTemplates));
        let labels: Vec<&str> = login_kinds().iter().map(|(_, label, _)| *label).collect();
        let missing_logins: Vec<&str> = labels.iter().copied().filter(|l| !lid.is_some_and(|lid| self.index.logins.iter().any(|x| x.folder == lid && x.name == *l))).collect();
        // Ein Pfad gilt als vorhanden, wenn jede Ebene als Ordner gleichen Namens unter der vorigen liegt.
        let has_path = |path: &Vec<String>| {
            let mut cur = match tpl {
                Some(t) => t,
                None => return false,
            };
            for name in path.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
                match cur.children.iter().find_map(|n| match n {
                    Node::Folder(s) if s.name == name => Some(s),
                    _ => None,
                }) {
                    Some(s) => cur = s,
                    None => return false,
                }
            }
            true
        };
        let missing_folders: Vec<String> = paths.iter().filter(|p| !has_path(p)).map(|p| p.join(" › ")).collect();
        let complete = tpl.is_some() && lid.is_some() && missing_logins.is_empty() && missing_folders.is_empty();
        json!({
            "exists": tpl.is_some(),
            "complete": complete,
            "name": TEMPLATES_NAME,
            "logins_folder": LOGIN_TEMPLATES_NAME,
            "logins": labels,
            "folders": paths.iter().map(|p| p.join(" › ")).collect::<Vec<_>>(),
            "missing_logins_folder": lid.is_none(),
            "missing_logins": missing_logins,
            "missing_folders": missing_folders,
        })
    }

    /// Wie [`Self::templates_folder_create`], mit den Ordnern `paths` (je ein Pfad unterhalb des Vorlagenordners).
    pub(crate) fn templates_folder_create_with(&mut self, paths: &[Vec<String>]) -> Result<Value, String> {
        if self.vault.is_none() {
            return Err("Die Schlüsseldatenbank ist gesperrt".into());
        }
        let before = self.index.clone();
        let root = self.index.root.id;
        let existing = self.index.root.children.iter().find_map(|n| match n {
            Node::Folder(f) if f.role == Some(FolderRole::Templates) => Some(f.id),
            _ => None,
        });
        let tid = match existing {
            Some(id) => id,
            None => {
                let mut f = Folder::new(TEMPLATES_NAME);
                f.role = Some(FolderRole::Templates);
                edit::insert(&mut self.index, root, Node::Folder(f), Some(0)).map_err(|e| e.to_string())?
            }
        };
        let lid = match edit::folder(&self.index, tid).and_then(|t| child_with_role(t, FolderRole::LoginTemplates)) {
            Some(id) => id,
            None => {
                let mut f = Folder::new(LOGIN_TEMPLATES_NAME);
                f.role = Some(FolderRole::LoginTemplates);
                edit::insert(&mut self.index, tid, Node::Folder(f), Some(0)).map_err(|e| e.to_string())?
            }
        };
        let mut created = 0;
        for (_, label, _) in login_kinds() {
            if self.index.logins.iter().any(|l| l.folder == lid && l.name == label) {
                continue;
            }
            let title = format!("Anmeldung: {label}");
            let vault = self.vault.as_mut().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
            match vault.add_credential(CredentialData { title: title.clone(), ..Default::default() }) {
                Ok(entry) => {
                    self.index.logins.push(Login { id: Uuid::new_v4(), name: label.to_string(), folder: lid, entry: CredentialRef { entry, last_title: Some(title) }, kind: None });
                    created += 1;
                }
                Err(e) => {
                    self.index = before;
                    return Err(e.to_string());
                }
            }
        }
        // Ordner der Erweiterungen: Ebene für Ebene; ein vorhandener Ordner gleichen Namens wird weiterverwendet. Ein neuer
        // Ordner kommt hinter den letzten vorhandenen, der in der Reihenfolge der Erweiterung vor ihm steht (sonst ans
        // Ende) – ein ergänzter Ordner steht so an seiner Stelle, nicht hinten.
        let clean = |p: &Vec<String>| p.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect::<Vec<_>>();
        let mut order: std::collections::HashMap<Vec<String>, Vec<String>> = std::collections::HashMap::new();
        for p in paths.iter().map(clean) {
            for i in 0..p.len() {
                let names = order.entry(p[..i].to_vec()).or_default();
                if !names.contains(&p[i]) {
                    names.push(p[i].clone());
                }
            }
        }
        let mut folders = 0;
        for path in paths.iter().map(clean) {
            let mut parent = tid;
            for (depth, name) in path.iter().map(String::as_str).enumerate() {
                let found = edit::folder(&self.index, parent).and_then(|f| {
                    f.children.iter().find_map(|n| match n {
                        Node::Folder(sub) if sub.name == name => Some(sub.id),
                        _ => None,
                    })
                });
                parent = match found {
                    Some(id) => id,
                    None => {
                        let before: &[String] = order.get(&path[..depth]).map(|o| &o[..o.iter().position(|n| n == name).unwrap_or(0)]).unwrap_or(&[]);
                        let pos = edit::folder(&self.index, parent).and_then(|f| f.children.iter().rposition(|n| matches!(n, Node::Folder(s) if before.contains(&s.name)))).map(|i| i + 1);
                        folders += 1;
                        edit::insert(&mut self.index, parent, Node::Folder(Folder::new(name)), pos).map_err(|e| e.to_string())?
                    }
                };
            }
        }
        pin_templates(&mut self.index);
        self.commit("Vorlagenordner anlegen", before);
        Ok(json!({ "id": tid, "logins_folder": lid, "created": created, "folders": folders }))
    }

}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rj_kdbx::{KdfChoice, MasterKey, Vault};

    pub(crate) fn app(dir: &std::path::Path) -> App {
        let path = dir.join("t.kdbx");
        let mut v = Vault::create(&path, MasterKey::password("Prüf"), KdfChoice::Weak, rj_core::config::IndexStorage::KdbxCustomData);
        v.save(None).unwrap();
        let mut app = App::new(false);
        app.config_path = None;
        app.index = v.index().index.clone();
        app.vault = Some(v);
        app
    }

    pub(crate) fn cmd(app: &mut App, v: Value) -> Value {
        serde_json::from_str(&app.edit(&v.to_string())).unwrap()
    }

    #[test]
    fn templates_folder_is_created_on_top_once_with_one_login_per_kind() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        cmd(&mut app, json!({ "op": "add", "kind": "folder", "name": "A" }));
        let r = cmd(&mut app, json!({ "op": "templates_folder_create" }));
        // Je Anmeldeart ein Objekt: Kern RDP und SSH, mit Adaptern dazu deren Anmeldesätze.
        let kinds = login_kinds();
        assert_eq!(r["created"], kinds.len(), "{r}");
        let Node::Folder(t) = &app.index.root.children[0] else { panic!("kein Ordner") };
        assert_eq!((t.name.as_str(), t.role), (TEMPLATES_NAME, Some(FolderRole::Templates)));
        let lid = r["logins_folder"].as_str().unwrap();
        let names: Vec<_> = app.index.logins.iter().filter(|l| l.folder.to_string() == lid).map(|l| l.name.as_str()).collect();
        assert_eq!(names, kinds.iter().map(|(_, t, _)| *t).collect::<Vec<_>>());
        // Zweiter Aufruf ergänzt nichts; ein neuer Ordner im Root bleibt unter Templates.
        assert_eq!(cmd(&mut app, json!({ "op": "templates_folder_create" }))["created"], 0);
        let b = cmd(&mut app, json!({ "op": "add", "kind": "folder", "name": "B" }))["id"].as_str().unwrap().to_string();
        let root = app.index.root.id;
        cmd(&mut app, json!({ "op": "move", "id": b, "parent": root, "pos": 0 }));
        assert!(matches!(&app.index.root.children[0], Node::Folder(f) if f.role == Some(FolderRole::Templates)));
    }

    /// Ordner, die Erweiterungen im Vorlagenordner brauchen, legt „Vorlagenordner erstellen“ mit an – Ebene für Ebene,
    /// nach `Loginobjects`. Ein zweiter Aufruf legt nichts doppelt an; ein Ordner gleichen Namens, den es schon gibt,
    /// wird weiterverwendet (auch einer, den eine Erweiterung vorher selbst angelegt hat).
    #[test]
    fn template_folders_of_extensions_are_created_once_below_loginobjects() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let info = cmd(&mut app, json!({ "op": "templates_folder_info" }));
        assert_eq!(info["exists"], false, "{info}");
        let paths = |v: &[&[&str]]| v.iter().map(|p| p.iter().map(|s| s.to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
        let r = app.templates_folder_create_with(&paths(&[&["Erw", "Geräte", "Art A"], &["Erw", "Geräte", "Art B"], &["Zweite"]])).unwrap();
        assert_eq!(r["folders"], 5, "{r}");
        assert_eq!(cmd(&mut app, json!({ "op": "templates_folder_info" }))["exists"], true);
        let names = |f: &Folder| f.children.iter().filter_map(|n| if let Node::Folder(s) = n { Some(s.name.clone()) } else { None }).collect::<Vec<_>>();
        let sub = |f: &Folder, name: &str| f.children.iter().find_map(|n| match n { Node::Folder(s) if s.name == name => Some(s.clone()), _ => None }).unwrap();
        let Node::Folder(t) = &app.index.root.children[0] else { panic!("kein Ordner") };
        assert_eq!(names(t), [LOGIN_TEMPLATES_NAME, "Erw", "Zweite"]);
        assert_eq!(names(&sub(&sub(t, "Erw"), "Geräte")), ["Art A", "Art B"]);
        // Nochmals, mit einer zusätzlichen Art: nur diese kommt dazu, hinter ihren Vorgänger in der Reihenfolge der
        // Erweiterung (hier „Art A“), nicht ans Ende.
        let r = app.templates_folder_create_with(&paths(&[&["Erw", "Geräte", "Art A"], &["Erw", "Geräte", "Art C"]])).unwrap();
        assert_eq!(r["folders"], 1, "{r}");
        let Node::Folder(t) = &app.index.root.children[0] else { panic!("kein Ordner") };
        assert_eq!(names(&sub(&sub(t, "Erw"), "Geräte")), ["Art A", "Art C", "Art B"]);
    }

    /// Unvollständiger Vorlagenordner (es gibt „Templates“, aber nicht alles darin): Die Abfrage nennt genau das Fehlende –
    /// Ordner der Erweiterungen und Anmelde-Vorlagen –, „Erstellen“ ergänzt es, danach ist der Ordner vollständig.
    #[test]
    fn incomplete_templates_folder_lists_exactly_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let paths = |v: &[&[&str]]| v.iter().map(|p| p.iter().map(|s| s.to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
        let alle = paths(&[&["Erw", "Geräte", "Art A"], &["Erw", "Geräte", "Art B"]]);
        // Ganz ohne Vorlagenordner: alles fehlt.
        let i = app.templates_folder_info_with(&alle);
        assert_eq!((i["exists"].as_bool(), i["complete"].as_bool(), i["missing_logins_folder"].as_bool()), (Some(false), Some(false), Some(true)), "{i}");
        assert_eq!(i["missing_folders"], json!(["Erw › Geräte › Art A", "Erw › Geräte › Art B"]));
        // Teilweise: Vorlagenordner mit nur einem Ordner der Erweiterung; eine Anmelde-Vorlage danach gelöscht.
        app.templates_folder_create_with(&paths(&[&["Erw", "Geräte", "Art A"]])).unwrap();
        let lid = login_templates_folder(&app.index).unwrap();
        let weg = login_kinds()[0].1;
        app.index.logins.retain(|l| !(l.folder == lid && l.name == weg));
        let i = app.templates_folder_info_with(&alle);
        assert_eq!((i["exists"].as_bool(), i["complete"].as_bool(), i["missing_logins_folder"].as_bool()), (Some(true), Some(false), Some(false)), "{i}");
        assert_eq!(i["missing_folders"], json!(["Erw › Geräte › Art B"]));
        assert_eq!(i["missing_logins"], json!([weg]));
        // „Erstellen“ ergänzt genau das, danach vollständig.
        let r = app.templates_folder_create_with(&alle).unwrap();
        assert_eq!((r["folders"].as_u64(), r["created"].as_u64()), (Some(1), Some(1)), "{r}");
        // Ein ergänzter Ordner steht an seiner Stelle: zwischen „Art A“ und „Art C“ (die vorher da waren).
        let mut dritte = alle.clone();
        dritte.push(vec!["Erw".into(), "Geräte".into(), "Art C".into()]);
        dritte.swap(1, 2); // Reihenfolge der Erweiterung: A, C, B
        app.templates_folder_create_with(&dritte).unwrap();
        let geraete = |app: &App| {
            let Node::Folder(t) = &app.index.root.children[0] else { panic!() };
            let erw = t.children.iter().find_map(|n| match n { Node::Folder(s) if s.name == "Erw" => Some(s.clone()), _ => None }).unwrap();
            let g = erw.children.iter().find_map(|n| match n { Node::Folder(s) if s.name == "Geräte" => Some(s.clone()), _ => None }).unwrap();
            g.children.iter().filter_map(|n| if let Node::Folder(s) = n { Some(s.name.clone()) } else { None }).collect::<Vec<_>>()
        };
        assert_eq!(geraete(&app), ["Art A", "Art C", "Art B"]);
        let i = app.templates_folder_info_with(&alle);
        assert_eq!(i["complete"], true, "{i}");
        assert_eq!((i["missing_folders"].as_array().map(Vec::len), i["missing_logins"].as_array().map(Vec::len)), (Some(0), Some(0)));
    }
}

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

/// Ist das Anmeldeobjekt die Vorlage dieser Art? `label` ist der Anzeigename der Art.
pub(crate) fn is_kind(l: &Login, label: &str) -> bool {
    match &l.kind {
        Some(k) => login_kinds().iter().any(|(key, name, _)| key == k && *name == label),
        None => l.name == label,
    }
}

/// Kennzeichen eines Vorlagenordners: Pfad der ursprünglichen Namen.
fn template_key(path: &[String]) -> String {
    path.join("/")
}

/// Unterordner für die letzte Ebene von `path`: am Kennzeichen erkannt, ohne Kennzeichen am Namen.
fn template_child<'a>(parent: &'a Folder, path: &[String]) -> Option<&'a Folder> {
    let key = template_key(path);
    let subs = || parent.children.iter().filter_map(|n| if let Node::Folder(f) = n { Some(f) } else { None });
    subs().find(|f| f.template.as_deref() == Some(key.as_str())).or_else(|| subs().find(|f| f.template.is_none() && Some(&f.name) == path.last()))
}

fn clean_path(p: &[String]) -> Vec<String> {
    p.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect()
}

/// Vorlagen ohne Kennzeichen über ihren heutigen Namen einordnen. Liefert, ob sich etwas geändert hat.
pub(crate) fn classify(index: &mut Index, kinds: &[(&str, &str, bool)], paths: &[Vec<String>]) -> bool {
    let mut changed = false;
    if let Some(lid) = login_templates_folder(index) {
        for (key, label, _) in kinds {
            let here = |l: &&mut Login| l.folder == lid;
            if index.logins.iter().any(|l| l.folder == lid && l.kind.as_deref() == Some(key)) {
                continue;
            }
            if let Some(l) = index.logins.iter_mut().filter(here).find(|l| l.kind.is_none() && l.name == *label) {
                l.kind = Some(key.to_string());
                changed = true;
            }
        }
    }
    let Some(tid) = index.root.children.iter().find_map(|n| matches!(n, Node::Folder(f) if f.role == Some(FolderRole::Templates)).then(|| n.id())) else { return changed };
    for path in paths.iter().map(|p| clean_path(p)) {
        let mut parent = tid;
        for i in 1..=path.len() {
            let Some(f) = edit::folder(index, parent).and_then(|p| template_child(p, &path[..i])).map(|f| (f.id, f.template.is_none())) else { break };
            if f.1 {
                if let Some(Node::Folder(x)) = rj_core::inherit::find_node_mut(&mut index.root, f.0) {
                    x.template = Some(template_key(&path[..i]));
                    changed = true;
                }
            }
            parent = f.0;
        }
    }
    changed
}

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
    /// Umbenannte Vorlage einer Art zuordnen (Antwort im Popup „Vorlagenordner unvollständig“): `assign` = Art → Kennung
    /// des Anmeldeobjekts.
    pub fn templates_assign(&mut self, c: &Value) -> Result<Value, String> {
        let lid = login_templates_folder(&self.index).ok_or("Der Vorlagenordner fehlt")?;
        let mut next = self.index.clone();
        let kinds = login_kinds();
        let assignments = c["assign"].as_object().ok_or("Zuordnung fehlt")?;
        for (kind, id) in assignments {
            let id = id.as_str().and_then(|s| Uuid::parse_str(s).ok()).ok_or("Anmeldung fehlt")?;
            let (_, label, _) = kinds.iter().find(|(k, _, _)| k == kind).ok_or("Unbekannte Vorlagenart")?;
            if next.logins.iter().any(|l| l.folder == lid && is_kind(l, label)) {
                return Err("Diese Vorlagenart ist bereits zugeordnet".into());
            }
            let login = next.logins.iter_mut().find(|l| l.id == id && l.folder == lid && l.kind.is_none())
                .ok_or("Anmeldung nicht gefunden oder bereits zugeordnet")?;
            login.kind = Some(kind.clone());
        }
        let before = std::mem::replace(&mut self.index, next);
        self.commit("Vorlagen zuordnen", before);
        match self.save_now(std::time::Instant::now()) {
            Some(e) => Err(e),
            None => Ok(json!({ "ok": true })),
        }
    }


    /// Vorlagenordner anlegen bzw. ergänzen: `Templates` (Root, oben), darin `Loginobjects` mit je einem leeren
    /// Anmeldeobjekt je Art und die Ordner der Erweiterungen ([`crate::plugins::template_folders`]). Vorhandenes bleibt
    /// unverändert.
    pub fn templates_folder_create(&mut self) -> Result<Value, String> {
        self.create_and_save_templates(&crate::plugins::template_folders())
    }

    fn create_and_save_templates(&mut self, paths: &[Vec<String>]) -> Result<Value, String> {
        let mut r = self.templates_folder_create_with(paths)?;
        if r["created"].as_u64().unwrap_or(0) > 0 || r["folders"].as_u64().unwrap_or(0) > 0 {
            match self.save_now(std::time::Instant::now()) {
                Some(e) => r["save_error"] = json!(e),
                None => r["saved"] = json!(!self.has_unsaved_changes()),
            }
        }
        Ok(r)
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
        let kinds = login_kinds();
        let labels: Vec<&str> = kinds.iter().map(|(_, label, _)| *label).collect();
        let missing: Vec<_> = kinds.iter().filter(|(_, l, _)| !lid.is_some_and(|lid| self.index.logins.iter().any(|x| x.folder == lid && is_kind(x, l)))).collect();
        let missing_logins: Vec<&str> = missing.iter().map(|k| k.1).collect();
        // Anmeldungen im Vorlagenordner, deren Art nicht erkennbar ist: vielleicht umbenannte Vorlagen.
        let unassigned: Vec<Value> = self.index.logins.iter().filter(|l| Some(l.folder) == lid && l.kind.is_none()).map(|l| json!({ "id": l.id, "name": l.name })).collect();
        // Ein Pfad gilt als vorhanden, wenn jede Ebene als Ordner gleichen Namens unter der vorigen liegt.
        let has_path = |path: &Vec<String>| {
            let mut cur = match tpl {
                Some(t) => t,
                None => return false,
            };
            let path = clean_path(path);
            for i in 1..=path.len() {
                match template_child(cur, &path[..i]) {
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
            "missing_kinds": missing.iter().map(|k| json!({ "key": k.0, "label": k.1 })).collect::<Vec<_>>(),
            "unassigned": unassigned,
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
        for (key, label, _) in login_kinds() {
            if self.index.logins.iter().any(|l| l.folder == lid && is_kind(l, label)) {
                continue;
            }
            let title = format!("Anmeldung: {label}");
            let vault = self.vault.as_mut().ok_or("Die Schlüsseldatenbank ist gesperrt")?;
            match vault.add_credential(CredentialData { title: title.clone(), ..Default::default() }) {
                Ok(entry) => {
                    self.index.logins.push(Login { id: Uuid::new_v4(), name: label.to_string(), folder: lid, entry: CredentialRef { entry, last_title: Some(title) }, kind: Some(key.to_string()) });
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
        let clean = |p: &Vec<String>| clean_path(p);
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
                let found = edit::folder(&self.index, parent).and_then(|f| template_child(f, &path[..=depth])).map(|f| f.id);
                parent = match found {
                    Some(id) => id,
                    None => {
                        let before: &[String] = order.get(&path[..depth]).map(|o| &o[..o.iter().position(|n| n == name).unwrap_or(0)]).unwrap_or(&[]);
                        let pos = edit::folder(&self.index, parent).and_then(|f| f.children.iter().rposition(|n| matches!(n, Node::Folder(s) if before.iter().any(|b| s.name == *b || s.template.as_deref().and_then(|t| t.rsplit('/').next()) == Some(b.as_str()))))).map(|i| i + 1);
                        folders += 1;
                        {
                            let mut f = Folder::new(name);
                            f.template = Some(template_key(&path[..=depth]));
                            edit::insert(&mut self.index, parent, Node::Folder(f), pos)
                        }.map_err(|e| e.to_string())?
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
    fn only_missing_folder_is_saved_without_new_login() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(dir.path());
        a.create_and_save_templates(&[]).unwrap();
        let paths = vec![vec!["Zusatz".to_string()]];
        let r = a.create_and_save_templates(&paths).unwrap();
        assert_eq!(r["created"], 0);
        assert_eq!(r["folders"], 1);
        assert_eq!(r["saved"], true, "{r}");
        let expected = a.index.clone();
        drop(a);
        let v = Vault::open(&dir.path().join("t.kdbx"), MasterKey::password("Prüf"), rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        assert!(v.index().index == expected);
    }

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

    #[test]
    fn template_role_outlives_rename() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.templates_folder_create_with(&[]).unwrap();
        let id = app.index.logins.iter().find(|l| l.name == "RDP").unwrap().id;
        let renamed = cmd(&mut app, json!({"op":"rename","id":id,"name":"Eigener Zugang"}));
        assert!(renamed["error"].is_null(), "{renamed}");
        app.vault.as_mut().unwrap().save(None).unwrap();
        let reopened = Vault::open(&dir.path().join("t.kdbx"), MasterKey::password("Prüf"), rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        app.index = reopened.index().index.clone();
        let login = app.index.login(id).unwrap();
        assert_eq!((login.name.as_str(), login.kind.as_deref()), ("Eigener Zugang", Some("rdp")));
        assert_eq!(app.templates_folder_info_with(&[])["complete"], true);
    }

    #[test]
    fn template_view_order_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.templates_folder_create_with(&[]).unwrap();
        cmd(&mut app, json!({"op":"add","kind":"folder","name":"A"}));
        let before = app.index.clone();
        let nodes: Value = serde_json::from_str(&app.tree_json("")).unwrap();
        assert_eq!(nodes.as_array().unwrap().last().unwrap()["role"], "templates");
        assert!(app.index == before);
        let a = nodes[0]["id"].clone();
        let b = cmd(&mut app, json!({"op":"add","kind":"folder","name":"B"}))["id"].clone();
        let c = cmd(&mut app, json!({"op":"add","kind":"folder","name":"C"}))["id"].clone();
        let r = cmd(&mut app, json!({"op":"move","id":c,"anchor":b,"after":false,"pos":1}));
        assert_eq!(r["ok"], true);
        let nodes: Value = serde_json::from_str(&app.tree_json("")).unwrap();
        assert_eq!((&nodes[0]["id"], &nodes[1]["id"], &nodes[2]["id"]), (&a, &c, &b));
        assert_eq!(nodes[3]["role"], "templates");
        let anchor = &nodes[3]["id"];
        for (id, after) in [(&a, true), (&c, false)] {
            let r = cmd(&mut app, json!({"op":"move","id":id,"anchor":anchor,"after":after,"pos":3}));
            assert_eq!(r["ok"], true);
            let tree: Value = serde_json::from_str(&app.tree_json("")).unwrap();
            assert_eq!(&tree[2]["id"], id);
            assert_eq!(tree[3]["role"], "templates");
        }
        assert!(app.save_now(std::time::Instant::now()).is_none());
        drop(app);
        let v = Vault::open(&dir.path().join("t.kdbx"), MasterKey::password("Prüf"), rj_core::config::IndexStorage::KdbxCustomData).unwrap();
        let ids: Vec<_> = v.index().index.root.children.iter().map(|n| json!(n.id())).collect();
        assert_eq!(ids, vec![anchor.clone(), b, a, c]);
    }

    /// Umbenannte Vorlagen und Vorlagenordner gelten weiter als vorhanden (#88). Ein Bestand ohne Kennzeichen wird über
    /// die Namen eingeordnet; was sich nicht zuordnen lässt, nennt die Abfrage, und der Anwender ordnet es zu.
    #[test]
    fn renamed_templates_are_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let alle = vec![vec!["Erw".to_string(), "Art A".into()], vec!["Erw".into(), "Art B".into()]];
        app.templates_folder_create_with(&alle).unwrap();
        let lid = login_templates_folder(&app.index).unwrap();
        let rename = |app: &mut App, from: &str, to: &str| {
            let id = app.index.logins.iter().find(|l| l.name == from).map(|l| l.id.to_string()).unwrap_or_else(|| {
                fn find(f: &Folder, n: &str) -> Option<Uuid> {
                    if f.name == n { Some(f.id) } else { f.children.iter().find_map(|c| if let Node::Folder(s) = c { find(s, n) } else { None }) }
                }
                find(&app.index.root, from).unwrap().to_string()
            });
            let r = cmd(app, json!({ "op": "rename", "id": id, "name": to }));
            assert!(r["error"].is_null(), "{r}");
        };
        rename(&mut app, "RDP", "Windows-Zugang");
        rename(&mut app, "Erw", "Umbenannt");
        rename(&mut app, "Art B", "Zweite Art");
        let i = app.templates_folder_info_with(&alle);
        assert_eq!((i["complete"].as_bool(), i["unassigned"].as_array().unwrap().len()), (Some(true), 0), "{i}");
        let r = app.templates_folder_create_with(&alle).unwrap();
        assert_eq!((r["created"].as_u64(), r["folders"].as_u64()), (Some(0), Some(0)), "nichts doppelt: {r}");
        // Bestand ohne Kennzeichen: „SSH“ heißt noch so, „Windows-Zugang“ ist nicht erkennbar.
        app.index.logins.iter_mut().for_each(|l| l.kind = None);
        assert!(classify(&mut app.index, &login_kinds(), &alle));
        assert!(!classify(&mut app.index, &login_kinds(), &alle), "zweimal ändert nichts");
        let i = app.templates_folder_info_with(&alle);
        assert_eq!((i["missing_logins"].clone(), i["unassigned"][0]["name"].clone()), (json!(["RDP"]), json!("Windows-Zugang")), "{i}");
        let id = i["unassigned"][0]["id"].clone();
        assert!(cmd(&mut app, json!({ "op": "templates_assign", "assign": { "unbekannt": id } }))["error"].is_string());
        assert_eq!(cmd(&mut app, json!({ "op": "templates_assign", "assign": { "rdp": id } }))["ok"], true);
        assert!(!app.has_unsaved_changes(), "sofort gespeichert");
        assert_eq!(app.templates_folder_info_with(&alle)["complete"], true);
        assert_eq!(app.index.logins.iter().filter(|l| l.folder == lid).count(), login_kinds().len());
    }
}

//! Baumdarstellung des Index für die Oberfläche: Reihenfolge bleibt
//! erhalten, Namen werden mit sichtbar markierten Sonderzeichen gezeigt,
//! die Suche behält die Elternordner der Treffer.

use rj_core::charset::mark_visible;
use rj_core::{Folder, Index, Login, Node, Protocol};
pub use rj_plugin_api::TreeMarks;
use serde::Serialize;
use uuid::Uuid;

/// Ampel für SNMP-Zustand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Light {
    Grey,
    Green,
    Yellow,
    Red,
}

/// Knoten für die Oberfläche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UiNode {
    pub id: Uuid,
    /// Anzeigename mit Markierung auffälliger Zeichen (`⟦U+200B⟧`).
    pub name: String,
    /// Name enthält auffällige Zeichen.
    pub suspicious: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<Light>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiNode>,
    pub folder: bool,
    /// Geräteart aus dem Inventar (eigenes Symbol).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<&'static str>,
    /// Ziel mit weiteren Zugangswegen (eigenes Symbol).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multi: bool,
    /// Doppelklick öffnet einen anderen Weg als den Hauptweg (Hypervisor: dann lädt der Doppelklick keine Gäste).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other_way: bool,
    /// Hypervisor: Gäste beim Aufklappen live abfragen (`None` = wie in den Einstellungen).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_guests: Option<bool>,
    /// Anmeldeobjekt (keine Verbindung, öffnet die Bearbeitung).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub login: bool,
    /// Einfachklick öffnet keine Übersichtsseite (Einstellung des Ziels).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_overview: bool,
    /// Ordner eines Moduls (eigenes Symbol, eigene Karte).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub site: bool,
    /// Ordner, den eine Erweiterung als gruppiert meldet (eigenes Symbol; auf Wunsch vor den übrigen).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub grouped: bool,
    /// Virtueller Switch (kein Ziel; öffnet den Tab „Virtueller Switch“).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vswitch: bool,
    /// Ordner, den eine Erweiterung als einzelnen Eintrag zeigt (Symbol der Erweiterung, nimmt nichts per Ablegen auf).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub single: bool,
    /// Symbol einer Erweiterung (Einzeleintrag oder nur Symbol): in der Farbe der Vorlagenordner gezeichnet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ext_icon: bool,
    /// Rolle eines Ordners (eigenes Symbol): templates, login_templates, network, servers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    /// Treffer einer Suche (nicht die Inhalte eines gefundenen Ordners): Die Oberfläche klappt nur die Ordner auf dem
    /// Weg zu Treffern auf; ein gefundener Ordner bleibt zu.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hit: bool,
    /// Anzahl der Ziele, die nur in der Anzeige unter diesem Ziel stehen (siehe [`nest`]); die Oberfläche zeigt sie
    /// neben dem Namen.
    #[serde(skip_serializing_if = "is_zero")]
    pub nested: usize,
    /// Eigenes Symbol (`fa:<Name>` bzw. `eigen:<Datei>`), am Ziel selbst oder von einem Ordner weitergegeben.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Farbe des Symbols (Name, Ton je Design).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<String>,
    /// Zusatztext einer Erweiterung hinter dem Namen des Ordners.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Von Ordnern weitergegebenes Symbol und Farbe.
type Inherited = (Option<String>, Option<String>);

/// Symbol und Farbe eines Ziels bzw. Ordners: eigene Angaben vor den weitergegebenen; eine eigene Farbe ohne eigenes
/// Symbol färbt das weitergegebene bzw. das Standardsymbol.
fn own_icon(s: &rj_core::Settings, inh: &Inherited) -> Inherited {
    let icon = s.icon.clone().filter(|i| rj_core::icon_valid(i));
    let color = s.icon_color.clone().filter(|c| rj_core::ICON_COLORS.contains(&c.as_str()));
    match icon {
        Some(i) => (Some(i), color),
        None => (inh.0.clone(), color.or_else(|| inh.1.clone())),
    }
}

/// Was ein Ordner an seinen Inhalt weitergibt.
fn pass_down(f: &Folder, inh: &Inherited) -> Inherited {
    if f.settings.icon_inherit {
        let (i, c) = (f.settings.icon.clone().filter(|i| rj_core::icon_valid(i)), f.settings.icon_color.clone().filter(|c| rj_core::ICON_COLORS.contains(&c.as_str())));
        if i.is_some() || c.is_some() {
            return (i.or_else(|| inh.0.clone()), c.or_else(|| inh.1.clone()));
        }
    }
    inh.clone()
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Nur Darstellung: gemeldete gruppierte Ordner kennzeichnen. Die Reihenfolge bleibt die gespeicherte; „Gruppierte
/// Ordner zuerst“ sortiert die Oberfläche selbst um (ohne den Baum neu aufzubauen).
pub fn mark_grouped(nodes: &mut [UiNode], grouped: &std::collections::HashSet<Uuid>) {
    for n in nodes.iter_mut() {
        n.grouped = n.folder && grouped.contains(&n.id);
        mark_grouped(&mut n.children, grouped);
    }
}

/// Nur Darstellung: Ziele unter einem anderen Ziel desselben Ordners zeigen (`parents`: Kind → Eltern). Der Bestand
/// bleibt unverändert. Eine Stufe: Ein Eltern-Ziel, das selbst als Kind eingetragen ist, nimmt keine Kinder auf;
/// Ziele mit eigenen Kindern (Hypervisor-Gäste) werden nicht umgehängt.
pub fn nest(nodes: &mut Vec<UiNode>, parents: &std::collections::HashMap<Uuid, Uuid>) {
    for n in nodes.iter_mut().filter(|n| n.folder) {
        nest(&mut n.children, parents);
    }
    if parents.is_empty() {
        return;
    }
    let here: std::collections::HashSet<Uuid> = nodes.iter().filter(|n| !n.folder).map(|n| n.id).collect();
    let movable = |n: &UiNode| !n.folder && n.children.is_empty() && parents.get(&n.id).is_some_and(|p| *p != n.id && here.contains(p) && parents.get(p).is_none_or(|pp| pp == p));
    if !nodes.iter().any(movable) {
        return;
    }
    let (moved, kept): (Vec<UiNode>, Vec<UiNode>) = std::mem::take(nodes).into_iter().partition(|n| movable(n));
    *nodes = kept;
    for m in moved {
        let p = parents[&m.id];
        if let Some(parent) = nodes.iter_mut().find(|x| x.id == p) {
            parent.nested += 1;
            parent.children.push(m);
        }
    }
}

fn matches(name: &str, host: Option<&str>, q: &[String]) -> bool {
    let hay = format!("{} {}", name.to_lowercase(), host.unwrap_or("").to_lowercase());
    q.iter().all(|w| hay.contains(w.as_str()))
}

fn build(f: &Folder, q: &[String], lights: &dyn Fn(Uuid) -> Option<Light>, logins: &[Login], marks: &TreeMarks, inh: &Inherited) -> Vec<UiNode> {
    let mut out = Vec::new();
    for n in &f.children {
        match n {
            Node::Folder(sub) => {
                let down = pass_down(sub, inh);
                let children = build(sub, q, lights, logins, marks, &down);
                let hit = matches(&sub.name, None, q);
                if q.is_empty() || hit || !children.is_empty() {
                    // Bei einem Ordnertreffer alle Kinder liefern (aufklappbar), aber nicht als Treffer markiert.
                    let children = if hit && !q.is_empty() { build(sub, &[], lights, logins, marks, &down) } else { children };
                    // Ordner zeigen nur ihr eigenes Symbol (weitergegeben wird nur an Ziele); eigene Farbe färbt den Ordner.
                    let (mut fi, fc) = own_icon(&sub.settings, &(None, None));
                    // Einzelner Eintrag einer Erweiterung: deren Symbol, solange der Anwender kein eigenes gesetzt hat.
                    let single = marks.folder_symbols.get(&sub.id).filter(|s| rj_core::icon_valid(s));
                    // Sonst nur ein Symbol der Erweiterung; der Ordner bleibt gewöhnlich.
                    let ext = single.or_else(|| marks.folder_icons.get(&sub.id).filter(|s| rj_core::icon_valid(s)));
                    let ext_icon = fi.is_none() && ext.is_some();
                    if fi.is_none() {
                        fi = ext.cloned();
                    }
                    out.push(UiNode {
                        id: sub.id,
                        name: mark_visible(&sub.name, false).into_owned(),
                        suspicious: mark_visible(&sub.name, false) != sub.name,
                        protocol: None,
                        host: None,
                        light: lights(sub.id),
                        children,
                        folder: true,
                        device: None,
                        multi: false,
                        other_way: false,
                        live_guests: None,
                        login: false,
                        no_overview: false,
                        // Eigenes Symbol nur mit einer aktiven Erweiterung (Sammelabfrage vor dem Aufbau).
                        site: marks.marked.contains(&sub.id),
                        grouped: false,
                        vswitch: false,
                        single: single.is_some(),
                        ext_icon,
                        role: sub.role.map(|r| r.as_str()),
                        hit: hit && !q.is_empty(),
                        nested: 0,
                        icon: fi,
                        // Meldet eine Erweiterung eine Farbe, gilt sie nur in der Anzeige vor der eigenen.
                        icon_color: marks.folder_colors.get(&sub.id).filter(|c| rj_core::ICON_COLORS.contains(&c.as_str())).cloned().or(fc),
                        note: marks.folder_notes.get(&sub.id).map(|t| mark_visible(t, false).into_owned()),
                    });
                }
            }
            Node::Target(t) => {
                if q.is_empty() || matches(&t.name, Some(&t.host), q) {
                    let display = mark_visible(&t.name, false);
                    let (mut ti, tc) = own_icon(&t.settings, inh);
                    // Ohne eigenes Symbol: Vorschlag einer Erweiterung (Datei im Ordner der eigenen Symbole).
                    if ti.is_none() {
                        ti = marks.symbols.get(&t.id).and_then(|l| l.first()).map(|f| format!("eigen:{f}")).filter(|i| rj_core::icon_valid(i));
                    }
                    out.push(UiNode {
                        id: t.id,
                        suspicious: display != t.name,
                        name: display.into_owned(),
                        protocol: Some(t.protocol),
                        host: Some(mark_visible(&t.host, false).into_owned()),
                        light: lights(t.id),
                        children: Vec::new(),
                        folder: false,
                        device: None,
                        multi: !t.ways.is_empty(),
                        other_way: t.open_with.is_some_and(|w| t.ways.iter().any(|x| x.id == w)),
                        live_guests: t.settings.live_guests,
                        login: false,
                        no_overview: t.settings.no_overview,
                        site: false,
                        grouped: false,
                        vswitch: false,
                        single: false,
                        ext_icon: false,
                        role: None,
                        hit: !q.is_empty(),
                        nested: 0,
                        icon: ti,
                        icon_color: tc,
                        note: None,
                    });
                }
            }
        }
    }
    // Virtuelle Einträge einer Erweiterung nach den Einträgen des Ordners.
    // Ohne die Erweiterung bleiben sie verborgen (die Daten in der KDBX bleiben unverändert).
    for v in marks.virtual_children.get(&f.id).into_iter().flatten() {
        if q.is_empty() || matches(&v.name, None, q) {
            let display = mark_visible(&v.name, false);
            out.push(UiNode {
                id: v.id,
                suspicious: display != v.name,
                name: display.into_owned(),
                protocol: None,
                host: None,
                light: None,
                children: Vec::new(),
                folder: false,
                device: None,
                multi: false,
                other_way: false,
                live_guests: None,
                login: false,
                no_overview: false,
                site: false,
                grouped: false,
                vswitch: true,
                single: false,
                ext_icon: false,
                role: None,
                hit: !q.is_empty(),
                nested: 0,
                icon: None,
                icon_color: None,
                note: None,
            });
        }
    }
    // Anmeldeobjekte dieses Ordners nach seinen Einträgen.
    for l in logins.iter().filter(|l| l.folder == f.id) {
        if q.is_empty() || matches(&l.name, None, q) {
            let display = mark_visible(&l.name, false);
            out.push(UiNode {
                id: l.id,
                suspicious: display != l.name,
                name: display.into_owned(),
                protocol: None,
                host: None,
                light: None,
                children: Vec::new(),
                folder: false,
                device: None,
                        multi: false,
                        other_way: false,
                        live_guests: None,
                login: true,
                no_overview: false,
                site: false,
                grouped: false,
                vswitch: false,
                single: false,
                ext_icon: false,
                role: None,
                hit: !q.is_empty(),
                nested: 0,
                icon: None,
                icon_color: None,
                note: None,
            });
        }
    }
    out
}

/// Baum mit Filter (Leerzeichen-getrennte Begriffe, alle müssen passen). `marks`: Angaben der Erweiterungen
/// (einmal vor dem Aufbau gesammelt, siehe `plugins::tree_marks`).
pub fn tree(index: &Index, filter: &str, lights: &dyn Fn(Uuid) -> Option<Light>, marks: &TreeMarks) -> Vec<UiNode> {
    let q: Vec<String> = filter.split_whitespace().map(|w| w.to_lowercase()).collect();
    build(&index.root, &q, lights, &index.logins, marks, &(None, None))
}

/// Weitergegebenes Symbol der Ordner über `id` (für Listen wie die Favoriten).
fn inherited_for(index: &Index, id: Uuid) -> Inherited {
    let mut inh: Inherited = (None, None);
    for n in index.path_to(id).unwrap_or_default().iter().rev().skip(1).rev() {
        if let Node::Folder(f) = n {
            inh = pass_down(f, &inh);
        }
    }
    inh
}

/// Flache Liste für eine Ansicht oder die Favoriten (Reihenfolge der Liste;
/// Ordner mit ihrem Inhalt).
pub fn listed(index: &Index, ids: &[Uuid], filter: &str, lights: &dyn Fn(Uuid) -> Option<Light>, marks: &TreeMarks) -> Vec<UiNode> {
    let q: Vec<String> = filter.split_whitespace().map(|w| w.to_lowercase()).collect();
    let mut out = Vec::new();
    for id in ids {
        let Some(node) = index.path_to(*id).and_then(|p| p.last().copied()) else { continue };
        let mut tmp = Folder::new("");
        tmp.children.push(node.clone());
        out.extend(build(&tmp, &q, lights, &index.logins, marks, &inherited_for(index, *id)));
    }
    out
}

pub fn count(nodes: &[UiNode]) -> usize {
    nodes.iter().map(|n| 1 + count(&n.children)).sum()
}

/// Erfundener Index für Vorführung und Tests (keine echten Namen).
pub fn demo_index(targets: usize) -> Index {
    let mut idx = Index::default();
    let sites = ["Standort Nord", "Standort Süd", "Rechenzentrum", "Büro Ost 🏢", "Labor"];
    let protos = [Protocol::Rdp, Protocol::Ssh, Protocol::Vnc, Protocol::Web, Protocol::Psrp, Protocol::Proxmox, Protocol::Hyperv];
    let per = targets.div_ceil(sites.len() * 4).max(1);
    let mut n = 0;
    'outer: for (si, s) in sites.iter().enumerate() {
        let mut site = Folder::new(*s);
        for g in 0..4 {
            let mut group = Folder::new(["Server", "Clients", "Netz", "Speicher"][g]);
            for i in 0..per {
                if n >= targets {
                    site.children.push(Node::Folder(group));
                    idx.root.children.push(Node::Folder(site));
                    break 'outer;
                }
                let p = protos[n % protos.len()];
                let name = if n == 7 { "versteckt\u{200B}name".to_string() } else { format!("{}-{:03}", p.as_str(), i) };
                // Ordner Nord → Netz: drei Ziele (verschiedene Protokolle) unter einer Adresse, für
                // „Gleiche Adressen zusammenfassen“.
                let host_nr = if si == 0 && g == 2 && (1..3).contains(&i) { n - i } else { n };
                let mut t = rj_core::Target::new(name, p, format!("h{host_nr}.site{si}.example.test"));
                // Erstes Ziel: zwei weitere Zugangswege (Web-Oberfläche und SSH) für die Bildschirmfotos.
                if n == 0 {
                    for (proto, label, host) in [(Protocol::Web, "Web-Oberfläche", format!("https://h0.site{si}.example.test")), (Protocol::Ssh, "", String::new())] {
                        t.ways.push(rj_core::AccessWay {
                            id: Uuid::new_v4(),
                            name: label.into(),
                            protocol: proto,
                            host,
                            port: None,
                            options: Default::default(),
                            credential: Default::default(),
                            own: None,
                        });
                    }
                }
                group.children.push(Node::Target(t));
                n += 1;
            }
            site.children.push(Node::Folder(group));
        }
        idx.root.children.push(Node::Folder(site));
    }
    // Zwei Favoriten (Ordner „Favoriten“ oben im Baum).
    fn first_targets(f: &Folder, out: &mut Vec<Uuid>) {
        for c in &f.children {
            match c {
                Node::Target(t) if out.len() < 2 => out.push(t.id),
                Node::Folder(sub) => first_targets(sub, out),
                _ => {}
            }
        }
    }
    let mut favs = Vec::new();
    first_targets(&idx.root, &mut favs);
    idx.favorites = favs;
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Suche: Nur echte Treffer tragen `hit`; der Inhalt eines gefundenen Ordners wird geliefert, ist aber kein
    /// Treffer (die Oberfläche klappt den Ordner deshalb nicht auf).
    #[test]
    fn search_marks_only_real_hits() {
        let idx = demo_index(40);
        let t = tree(&idx, "Standort Nord", &|_| None, &Default::default());
        assert_eq!(t.len(), 1);
        assert!(t[0].hit, "gefundener Ordner");
        assert!(!t[0].children.is_empty() && t[0].children.iter().all(|c| !c.hit), "Inhalt geliefert, aber keine Treffer");
        let t = tree(&idx, "ssh-001", &|_| None, &Default::default());
        assert!(!t[0].hit, "übergeordneter Ordner ist kein Treffer");
        fn hits(n: &[UiNode], out: &mut Vec<String>) {
            for x in n {
                if x.hit {
                    out.push(x.name.clone());
                }
                hits(&x.children, out);
            }
        }
        let mut h = Vec::new();
        hits(&t, &mut h);
        assert!(!h.is_empty() && h.iter().all(|n| !n.starts_with("Standort")), "nur Ziele als Treffer: {h:?}");
        assert!(!tree(&idx, "", &|_| None, &Default::default()).iter().any(|n| n.hit), "ohne Suche keine Treffer");
    }

    #[test]
    fn order_and_marking() {
        let idx = demo_index(40);
        let t = tree(&idx, "", &|_| None, &Default::default());
        assert_eq!(t[0].name, "Standort Nord");
        assert_eq!(t[3].name, "Büro Ost 🏢");
        let all = serde_json::to_string(&t).unwrap();
        assert!(all.contains("versteckt⟦U+200B⟧name"));
        assert_eq!(count(&t), 40 + 20 + 5, "40 Ziele, 20 Gruppen, 5 Ortsknoten");
    }

    /// Nur Darstellung: APs stehen unter ihrem Controller (gleicher Ordner), zugeklappt mit Anzahl; Ziele in anderen
    /// Ordnern, Ketten und Selbstverweise bleiben, wo sie sind.
    /// Eigenes Symbol: Ordner zeigen nur ihr eigenes; mit „weitergeben“ erben Ziele (auch in Unterordnern) Symbol und
    /// Farbe; ein eigenes Symbol bzw. eine eigene Farbe am Ziel geht vor; ungültige Angaben gelten nicht.
    #[test]
    fn icons_inherit_from_folders() {
        let mut idx = Index::default();
        let mut f = Folder::new("Server");
        f.settings.icon = Some("fa:server".into());
        f.settings.icon_color = Some("teal".into());
        f.settings.icon_inherit = true;
        let mut sub = Folder::new("Unter");
        let plain = rj_core::Target::new("a", Protocol::Ssh, "192.0.2.1");
        let mut own = rj_core::Target::new("b", Protocol::Ssh, "192.0.2.2");
        own.settings.icon = Some("eigen:pve.svg".into());
        let mut colored = rj_core::Target::new("c", Protocol::Ssh, "192.0.2.3");
        colored.settings.icon_color = Some("red".into());
        let mut bad = rj_core::Target::new("d", Protocol::Ssh, "192.0.2.4");
        bad.settings.icon = Some("../x".into());
        let (pa, pb, pc, pd) = (plain.id, own.id, colored.id, bad.id);
        sub.children.push(Node::Target(plain));
        f.children.extend([Node::Folder(sub), Node::Target(own), Node::Target(colored), Node::Target(bad)]);
        idx.root.children.push(Node::Folder(f));
        let t = tree(&idx, "", &|_| None, &TreeMarks::default());
        let find = |id: Uuid| -> UiNode {
            fn walk(n: &[UiNode], id: Uuid) -> Option<UiNode> {
                n.iter().find_map(|x| if x.id == id { Some(x.clone()) } else { walk(&x.children, id) })
            }
            walk(&t, id).unwrap()
        };
        assert_eq!((t[0].icon.as_deref(), t[0].icon_color.as_deref()), (Some("fa:server"), Some("teal")));
        assert_eq!(t[0].children[0].icon, None, "Unterordner zeigt kein geerbtes Symbol");
        assert_eq!((find(pa).icon.as_deref(), find(pa).icon_color.as_deref()), (Some("fa:server"), Some("teal")));
        assert_eq!((find(pb).icon.as_deref(), find(pb).icon_color.as_deref()), (Some("eigen:pve.svg"), None));
        assert_eq!((find(pc).icon.as_deref(), find(pc).icon_color.as_deref()), (Some("fa:server"), Some("red")));
        assert_eq!(find(pd).icon.as_deref(), Some("fa:server"), "ungültige eigene Angabe gilt nicht");
        // Favoriten: Weitergabe der Ordner auch in der flachen Liste.
        let l = listed(&idx, &[pa], "", &|_| None, &TreeMarks::default());
        assert_eq!(l[0].icon.as_deref(), Some("fa:server"));
    }

    /// Farbe und Zusatztext einer Erweiterung: nur Anzeige. Die eigene Farbe des Anwenders bleibt gespeichert und gilt
    /// wieder, sobald die Meldung entfällt.
    #[test]
    fn reported_color_and_note_leave_the_stored_color_alone() {
        let mut idx = Index::default();
        let mut f = Folder::new("Ordner");
        f.settings.icon_color = Some("teal".into());
        let id = f.id;
        idx.root.children.push(Node::Folder(f));
        let mut marks = TreeMarks::default();
        marks.folder_colors.insert(id, "red".into());
        marks.folder_notes.insert(id, "Zusatz".into());
        let t = tree(&idx, "", &|_| None, &marks);
        assert_eq!((t[0].icon_color.as_deref(), t[0].note.as_deref(), t[0].name.as_str()), (Some("red"), Some("Zusatz"), "Ordner"));
        assert_eq!(listed(&idx, &[id], "", &|_| None, &marks)[0].note.as_deref(), Some("Zusatz"), "auch in der flachen Liste");
        let t = tree(&idx, "", &|_| None, &TreeMarks::default());
        assert_eq!((t[0].icon_color.as_deref(), t[0].note.as_deref()), (Some("teal"), None));
        marks.folder_colors.insert(id, "ungueltig".into());
        assert_eq!(tree(&idx, "", &|_| None, &marks)[0].icon_color.as_deref(), Some("teal"));
    }

    /// Symbolvorschlag einer Erweiterung: gilt nur ohne eigenes bzw. weitergegebenes Symbol; ungültige Namen nicht.
    #[test]
    fn suggested_symbols_apply_only_without_own_icon() {
        let mut idx = Index::default();
        let mut f = Folder::new("Server");
        let plain = rj_core::Target::new("a", Protocol::Ssh, "192.0.2.1");
        let mut own = rj_core::Target::new("b", Protocol::Ssh, "192.0.2.2");
        own.settings.icon = Some("fa:server".into());
        let bad = rj_core::Target::new("c", Protocol::Ssh, "192.0.2.3");
        let (pa, pb, pc) = (plain.id, own.id, bad.id);
        f.children.extend([Node::Target(plain), Node::Target(own), Node::Target(bad)]);
        idx.root.children.push(Node::Folder(f));
        let mut marks = TreeMarks::default();
        marks.symbols.insert(pa, vec!["system-a.svg".into()]);
        marks.symbols.insert(pb, vec!["system-b.svg".into()]);
        marks.symbols.insert(pc, vec!["../x".into()]);
        let t = tree(&idx, "", &|_| None, &marks);
        let icon = |id: Uuid| t[0].children.iter().find(|x| x.id == id).and_then(|x| x.icon.clone());
        assert_eq!(icon(pa).as_deref(), Some("eigen:system-a.svg"));
        assert_eq!(icon(pb).as_deref(), Some("fa:server"), "eigenes Symbol geht vor");
        assert_eq!(icon(pc), None, "ungültiger Name gilt nicht");
    }

    /// Ordner als einzelner Eintrag einer Erweiterung: Symbol der Erweiterung ohne eigenes Symbol des Anwenders,
    /// sonst das eigene; ungültige Angaben gelten nicht; gewöhnliche Ordner bleiben unverändert.
    #[test]
    fn folder_symbols_mark_single_entries() {
        let mut idx = Index::default();
        let mut top = Folder::new("Oben");
        let plain = Folder::new("a");
        let mut own = Folder::new("b");
        own.settings.icon = Some("fa:server".into());
        let bad = Folder::new("c");
        let other = Folder::new("d");
        let (pa, pb, pc, pd) = (plain.id, own.id, bad.id, other.id);
        top.children.extend([Node::Folder(plain), Node::Folder(own), Node::Folder(bad), Node::Folder(other)]);
        idx.root.children.push(Node::Folder(top));
        let mut marks = TreeMarks::default();
        marks.folder_symbols.insert(pa, "fa:wifi".into());
        marks.folder_symbols.insert(pb, "fa:wifi".into());
        marks.folder_symbols.insert(pc, "../x".into());
        let t = tree(&idx, "", &|_| None, &marks);
        let node = |id: Uuid| t[0].children.iter().find(|x| x.id == id).cloned().unwrap();
        assert_eq!((node(pa).icon.as_deref(), node(pa).single, node(pa).folder), (Some("fa:wifi"), true, true));
        assert_eq!((node(pb).icon.as_deref(), node(pb).single), (Some("fa:server"), true), "eigenes Symbol geht vor");
        assert_eq!((node(pc).icon.as_deref(), node(pc).single), (None, false), "ungültige Angabe gilt nicht");
        assert_eq!((node(pd).icon.as_deref(), node(pd).single), (None, false));
        assert!(!serde_json::to_string(&node(pd)).unwrap().contains("single"), "gewöhnlicher Ordner ohne Feld");
        assert!(node(pa).ext_icon && !node(pb).ext_icon, "Farbe der Vorlagenordner nur für das Symbol der Erweiterung");
        // Nur Symbol: der Ordner bleibt gewöhnlich (kein Einzeleintrag), trägt aber das Symbol der Erweiterung.
        let mut marks = TreeMarks::default();
        marks.folder_icons.insert(pd, "fa:layer-group".into());
        marks.folder_icons.insert(pb, "fa:layer-group".into());
        let t = tree(&idx, "", &|_| None, &marks);
        let node = |id: Uuid| t[0].children.iter().find(|x| x.id == id).cloned().unwrap();
        assert_eq!((node(pd).icon.as_deref(), node(pd).single, node(pd).ext_icon), (Some("fa:layer-group"), false, true));
        assert_eq!((node(pb).icon.as_deref(), node(pb).ext_icon), (Some("fa:server"), false), "eigenes Symbol geht vor");
    }

    #[test]
    fn display_parents_nest_targets_of_the_same_folder() {
        let mut idx = Index::default();
        let mut f = Folder::new("Gruppe");
        let ctl = rj_core::Target::new("ctl", Protocol::Ssh, "192.0.2.10");
        let ap1 = rj_core::Target::new("ap1", Protocol::Ssh, "192.0.2.11");
        let ap2 = rj_core::Target::new("ap2", Protocol::Ssh, "192.0.2.12");
        let other = rj_core::Target::new("anders", Protocol::Ssh, "192.0.2.20");
        let (ctlid, ap1id, ap2id, otherid) = (ctl.id, ap1.id, ap2.id, other.id);
        for t in [ctl, ap1, ap2] {
            f.children.push(Node::Target(t));
        }
        idx.root.children.push(Node::Folder(f));
        idx.root.children.push(Node::Target(other));
        let mut nodes = tree(&idx, "", &|_| None, &Default::default());
        let parents: std::collections::HashMap<Uuid, Uuid> = [(ap1id, ctlid), (ap2id, ctlid), (otherid, ctlid), (ctlid, ctlid)].into();
        nest(&mut nodes, &parents);
        let site = nodes.iter().find(|n| n.folder).unwrap();
        assert_eq!(site.children.len(), 1, "nur noch der Controller auf der Ebene");
        assert_eq!(site.children[0].id, ctlid);
        assert_eq!(site.children[0].nested, 2);
        assert_eq!(site.children[0].children.iter().map(|n| n.id).collect::<Vec<_>>(), [ap1id, ap2id]);
        assert!(nodes.iter().any(|n| n.id == otherid), "anderer Ordner bleibt");
        // Kette: Eltern, das selbst Kind ist, nimmt nichts auf.
        let mut nodes = tree(&idx, "", &|_| None, &Default::default());
        nest(&mut nodes, &[(ap1id, ap2id), (ap2id, ctlid)].into());
        let site = nodes.iter().find(|n| n.folder).unwrap();
        assert_eq!(site.children.len(), 2);
    }

    #[test]
    fn filter_keeps_parents() {
        let idx = demo_index(100);
        let t = tree(&idx, "ssh-000", &|_| None, &Default::default());
        assert!(!t.is_empty());
        fn leaves(n: &[UiNode], out: &mut Vec<String>) {
            for x in n {
                if x.folder {
                    leaves(&x.children, out)
                } else {
                    out.push(x.name.clone())
                }
            }
        }
        let mut l = Vec::new();
        leaves(&t, &mut l);
        assert!(l.iter().all(|n| n == "ssh-000"), "{l:?}");
        // Suche nach Host und mehreren Begriffen.
        let t = tree(&idx, "site1 rdp", &|_| None, &Default::default());
        let mut l = Vec::new();
        leaves(&t, &mut l);
        assert!(!l.is_empty() && l.iter().all(|n| n.starts_with("rdp")));
        // Ordnertreffer zeigt alle Kinder.
        let t = tree(&idx, "labor", &|_| None, &Default::default());
        assert_eq!(t.len(), 1);
        assert!(count(&t) > 4);
    }

    #[test]
    fn five_hundred_entries_are_fast() {
        let idx = demo_index(500);
        let start = std::time::Instant::now();
        let t = tree(&idx, "", &|_| Some(Light::Green), &Default::default());
        let json = serde_json::to_string(&t).unwrap();
        let el = start.elapsed();
        let mut targets = 0;
        idx.for_each_target(|_| targets += 1);
        assert_eq!(targets, 500);
        assert!(el.as_millis() < 200, "Baum für 500 Einträge in {el:?}");
        assert!(json.len() > 10_000);
    }
}

/// Geräteart in die Knoten eintragen (nach dem Aufbau, aus der Merkliste des Inventars).
pub fn mark_devices(nodes: &mut [UiNode], device: &dyn Fn(Uuid) -> Option<&'static str>) {
    for n in nodes {
        if n.folder {
            mark_devices(&mut n.children, device);
        } else if n.protocol.is_some() {
            n.device = device(n.id);
        }
    }
}

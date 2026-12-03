//! Warteschlange einer Dateitransfer-Karte: Einträge (reine Daten: Richtung, Pfade, Größe, Priorität), Abarbeitung
//! über bis zu n Verbindungen, Rückfrage bei vorhandener Zieldatei (mit Fortsetzen), Abbruch je Block,
//! Zeitstempel und Prüfung der Dateinamen vom Server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rj_files::session::LogKind;
use rj_ssh::known_hosts::KnownHosts;
use serde_json::{json, Value};

use super::conn::{Conn, ConnError, Endpoint};
use super::{join, lock, note, with_conn, Question, Shared};

/// Vorgehen bei vorhandener Zieldatei.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Overwrite,
    OverwriteIfNewer,
    OverwriteIfSize,
    Resume,
    Rename,
    Skip,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        Some(match s {
            "overwrite" => Policy::Overwrite,
            "newer" => Policy::OverwriteIfNewer,
            "size" => Policy::OverwriteIfSize,
            "resume" => Policy::Resume,
            "rename" => Policy::Rename,
            "skip" => Policy::Skip,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Policy::Overwrite => "overwrite",
            Policy::OverwriteIfNewer => "newer",
            Policy::OverwriteIfSize => "size",
            Policy::Resume => "resume",
            Policy::Rename => "rename",
            Policy::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Running,
    Done,
    Failed,
    Skipped,
}

/// Eintrag der Warteschlange.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: u64,
    /// Hochladen (sonst Herunterladen).
    pub up: bool,
    pub local: PathBuf,
    pub remote: String,
    pub is_dir: bool,
    pub size: u64,
    /// Änderungszeit der Quelle, soweit bekannt (Sekunden seit 1970).
    pub mtime: u64,
    /// 0 = Höchste … 4 = Niedrigste.
    pub priority: u8,
    pub status: Status,
    pub done: u64,
    pub error: String,
    pub policy: Option<Policy>,
    cancel: Arc<AtomicBool>,
    started: Option<Instant>,
}

impl Item {
    pub fn new(up: bool, local: PathBuf, remote: String, is_dir: bool, size: u64) -> Item {
        Item { id: 0, up, local, remote, is_dir, size, mtime: 0, priority: 2, status: Status::Waiting, done: 0, error: String::new(), policy: None, cancel: Arc::new(AtomicBool::new(false)), started: None }
    }
}

#[derive(Debug, Default)]
pub struct Queue {
    items: Vec<Item>,
    next_id: u64,
    pub rev: u64,
    pub running: bool,
    pub connections: u32,
    always_up: Option<Policy>,
    always_down: Option<Policy>,
}

impl Queue {
    pub fn bump(&mut self) {
        self.rev += 1;
    }

    pub fn push(&mut self, mut it: Item) -> u64 {
        self.next_id += 1;
        it.id = self.next_id;
        self.items.push(it);
        self.bump();
        self.next_id
    }

    /// Einträge direkt hinter `after` einfügen (Inhalt eines Ordners), gleiche Priorität.
    fn insert_after(&mut self, after: u64, items: Vec<Item>) {
        let prio = self.items.iter().find(|i| i.id == after).map(|i| i.priority).unwrap_or(2);
        let mut pos = self.items.iter().position(|i| i.id == after).map(|p| p + 1).unwrap_or(self.items.len());
        for mut it in items {
            self.next_id += 1;
            it.id = self.next_id;
            it.priority = prio;
            self.items.insert(pos, it);
            pos += 1;
        }
        self.bump();
    }

    pub fn has_work(&self) -> bool {
        self.running && self.items.iter().any(|i| i.status == Status::Waiting)
    }

    /// Wartende und laufende Einträge.
    pub fn pending(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.status, Status::Waiting | Status::Running)).count()
    }

    /// Nächsten wartenden Eintrag nehmen (höchste Priorität zuerst, sonst Reihenfolge).
    fn take_next(&mut self) -> Option<Item> {
        let idx = self.items.iter().enumerate().filter(|(_, i)| i.status == Status::Waiting).min_by_key(|(n, i)| (i.priority, *n)).map(|(n, _)| n)?;
        let it = &mut self.items[idx];
        it.status = Status::Running;
        it.started = Some(Instant::now());
        it.done = 0;
        it.error.clear();
        let c = it.clone();
        self.bump();
        Some(c)
    }

    fn progress(&mut self, id: u64, done: u64) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.done = done;
            self.rev += 1;
        }
    }

    fn finish(&mut self, id: u64, status: Status, error: &str) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.status = status;
            i.error = error.to_string();
            if status == Status::Done {
                i.done = i.size;
            }
        }
        // Erledigte Ordner (aufgelöst) verschwinden; erledigte Dateien stehen unter „Erfolgreiche Übertragungen“
        // (die ältesten fallen nach 1000 weg), Fehler bleiben zum erneuten Anstoßen.
        self.items.retain(|i| !(i.status == Status::Done && i.is_dir));
        let done = self.items.iter().filter(|i| i.status == Status::Done).count();
        if done > 1000 {
            let mut drop = done - 1000;
            self.items.retain(|i| {
                if drop > 0 && i.status == Status::Done {
                    drop -= 1;
                    false
                } else {
                    true
                }
            });
        }
        self.bump();
    }

    pub fn clear(&mut self) {
        for i in &self.items {
            i.cancel.store(true, Ordering::Relaxed);
        }
        self.items.retain(|i| i.status == Status::Running);
        self.always_up = None;
        self.always_down = None;
    }

    pub fn clear_done(&mut self) {
        self.items.retain(|i| !matches!(i.status, Status::Done | Status::Failed | Status::Skipped));
    }

    /// „Fehlgeschlagene Übertragungen“ bzw. „Erfolgreiche Übertragungen“ leeren.
    pub fn clear_status(&mut self, failed: bool) {
        self.items.retain(|i| if failed { !matches!(i.status, Status::Failed | Status::Skipped) } else { i.status != Status::Done });
    }

    pub fn remove(&mut self, ids: &[u64]) {
        for i in self.items.iter().filter(|i| ids.contains(&i.id)) {
            i.cancel.store(true, Ordering::Relaxed);
        }
        self.items.retain(|i| !ids.contains(&i.id) || i.status == Status::Running);
    }

    pub fn retry(&mut self, ids: &[u64]) {
        for i in self.items.iter_mut().filter(|i| (ids.is_empty() || ids.contains(&i.id)) && matches!(i.status, Status::Failed | Status::Skipped)) {
            i.status = Status::Waiting;
            i.error.clear();
            i.done = 0;
            i.cancel = Arc::new(AtomicBool::new(false));
        }
    }

    pub fn cancel(&mut self, ids: &[u64]) {
        for i in self.items.iter().filter(|i| ids.contains(&i.id)) {
            i.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_all(&mut self) {
        for i in &self.items {
            i.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn set_priority(&mut self, ids: &[u64], p: u8) {
        for i in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            i.priority = p.min(4);
        }
    }

    pub fn to_json(&self) -> Value {
        json!(self
            .items
            .iter()
            .map(|i| {
                let speed = i.started.filter(|_| i.status == Status::Running).map(|s| s.elapsed().as_secs_f64()).filter(|s| *s > 0.5).map(|s| (i.done as f64 / s) as u64).unwrap_or(0);
                json!({
                    "id": i.id, "up": i.up, "local": i.local.display().to_string(), "remote": i.remote, "is_dir": i.is_dir,
                    "size": i.size, "done": i.done, "priority": i.priority, "speed": speed,
                    "status": match i.status { Status::Waiting => "waiting", Status::Running => "running", Status::Done => "done", Status::Failed => "failed", Status::Skipped => "skipped" },
                    "error": i.error,
                })
            })
            .collect::<Vec<_>>())
    }

    /// Nicht erledigte Einträge zum Speichern (beim Schließen der Karte).
    pub fn export(&self) -> Value {
        json!(self
            .items
            .iter()
            .filter(|i| i.status != Status::Done)
            .map(|i| json!({ "dir": if i.up { "up" } else { "down" }, "local": i.local.display().to_string(), "remote": i.remote, "is_dir": i.is_dir, "size": i.size, "mtime": i.mtime, "priority": i.priority, "policy": i.policy.map(Policy::as_str) }))
            .collect::<Vec<_>>())
    }

    pub fn import(&mut self, v: &Value) -> usize {
        let mut n = 0;
        for it in v.as_array().into_iter().flatten() {
            let (Some(local), Some(remote)) = (it["local"].as_str(), it["remote"].as_str()) else { continue };
            let mut item = Item::new(it["dir"].as_str() == Some("up"), PathBuf::from(local), remote.to_string(), it["is_dir"].as_bool().unwrap_or(false), it["size"].as_u64().unwrap_or(0));
            item.mtime = it["mtime"].as_u64().unwrap_or(0);
            item.priority = it["priority"].as_u64().unwrap_or(2).min(4) as u8;
            item.policy = it["policy"].as_str().and_then(Policy::parse);
            self.push(item);
            n += 1;
        }
        n
    }
}

/// Zusätzliche Übertragungsfäden: ohne Begrenzung zwei; begrenzt auf n Verbindungen n−1 (die Karte hält eine);
/// bei einer einzigen Verbindung überträgt der Kartenfaden selbst.
pub fn extra_workers(opts: &rj_core::FilesOptions) -> usize {
    if !opts.limit_connections {
        rj_core::FilesOptions::UNLIMITED as usize
    } else {
        opts.max_connections.clamp(1, 10) as usize - 1
    }
}

/// Dateiname vom Server prüfen: `..`, Pfadtrenner und Steuerzeichen werden abgelehnt; unter Windows ungültige
/// Zeichen ersetzt. `None` = unbrauchbar.
pub fn safe_name(name: &str) -> Option<String> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') || name.chars().any(char::is_control) {
        return None;
    }
    let mut out = name.to_string();
    if cfg!(windows) {
        out = out.chars().map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
        out = out.trim_end_matches(['.', ' ']).to_string();
        let stem = out.split('.').next().unwrap_or_default().to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9") {
            out = format!("_{out}");
        }
        if out.is_empty() {
            return None;
        }
    } else if name.contains('\\') {
        // Unter Linux erlaubt; nichts zu tun.
    }
    Some(out)
}

fn local_mtime(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

fn set_local_mtime(p: &Path, secs: u64) {
    if secs == 0 {
        return;
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(p) {
        let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs));
    }
}

fn human(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < U.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[u]).replace('.', ",")
    }
}

/// Faden für zusätzliche Verbindungen: arbeitet Einträge ab, endet nach einer Minute ohne Arbeit.
pub fn transfer_thread(sh: Arc<Shared>, ep: Endpoint, known: KnownHosts, _shared_thread: bool, _unused: Option<()>) {
    let mut conn: Option<Conn> = None;
    let mut idle = Instant::now();
    while !sh.closing.load(Ordering::Relaxed) {
        let work = lock(&sh.queue).has_work();
        if work {
            transfer_step(&sh, &ep, &known, &mut conn, false);
            idle = Instant::now();
            continue;
        }
        if idle.elapsed() > Duration::from_secs(60) {
            break;
        }
        let g = lock(&sh.queue);
        let _ = sh.queue_wake.wait_timeout(g, Duration::from_millis(500));
    }
    if let Some(c) = conn.take() {
        c.close();
    }
}

/// Einen Eintrag abarbeiten.
pub fn transfer_step(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, _card: bool) {
    let Some(item) = lock(&sh.queue).take_next() else { return };
    let r = if item.is_dir { expand(sh, ep, known, conn, &item) } else { transfer_file(sh, ep, known, conn, &item) };
    let mut q = lock(&sh.queue);
    match r {
        Ok(Status::Skipped) => q.finish(item.id, Status::Skipped, "Übersprungen"),
        Ok(s) => q.finish(item.id, s, ""),
        Err(e) if e.cancelled || item.cancel.load(Ordering::Relaxed) => q.finish(item.id, Status::Failed, "Abgebrochen"),
        Err(e) => {
            sh.log(LogKind::Fehler, &format!("{}: {}", if item.up { item.local.display().to_string() } else { item.remote.clone() }, e.text));
            q.finish(item.id, Status::Failed, &e.text)
        }
    }
    drop(q);
    sh.queue_wake.notify_all();
}

fn cerr(t: impl Into<String>) -> ConnError {
    ConnError { text: t.into(), lost: false, cancelled: false }
}

/// Ordner auflösen: Zielordner anlegen, Inhalt als Einträge direkt dahinter einreihen.
fn expand(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, item: &Item) -> Result<Status, ConnError> {
    let mut children = Vec::new();
    if item.up {
        // Lokaler Ordner → Server.
        note(sh, ep, &format!("mkdir {}", item.remote));
        let exists = with_conn(sh, ep, known, conn, |c| c.stat(&item.remote))?;
        match exists {
            Some(e) if e.dir => {}
            Some(_) => return Err(cerr(format!("{}: Datei mit diesem Namen vorhanden", item.remote))),
            None => with_conn(sh, ep, known, conn, |c| c.mkdir(&item.remote))?,
        }
        let rd = std::fs::read_dir(&item.local).map_err(|e| cerr(format!("{}: {e}", item.local.display())))?;
        let mut list: Vec<_> = rd.flatten().collect();
        list.sort_by_key(|e| e.file_name());
        for e in list {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                sh.log(LogKind::Status, &format!("Verknüpfung übersprungen: {}", e.path().display()));
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            let mut it = Item::new(true, e.path(), join(&item.remote, &name), ft.is_dir(), if ft.is_dir() { 0 } else { size });
            it.mtime = local_mtime(&e.path());
            it.policy = item.policy;
            children.push(it);
        }
    } else {
        // Ordner auf dem Server → lokal.
        std::fs::create_dir_all(&item.local).map_err(|e| cerr(format!("{}: {e}", item.local.display())))?;
        note(sh, ep, &format!("ls {}", item.remote));
        let list = with_conn(sh, ep, known, conn, |c| c.list(&item.remote))?;
        for e in list {
            let Some(name) = safe_name(&e.name) else {
                sh.log(LogKind::Fehler, &format!("Ungültiger Dateiname vom Server abgelehnt: „{}“", e.name.escape_debug()));
                continue;
            };
            if name != e.name {
                sh.log(LogKind::Status, &format!("Dateiname angepasst: „{}“ → „{name}“", e.name));
            }
            if e.link && e.dir {
                // Verknüpfte Ordner nicht verfolgen (Schleifen).
                sh.log(LogKind::Status, &format!("Verknüpfter Ordner übersprungen: {}", join(&item.remote, &e.name)));
                continue;
            }
            let mut it = Item::new(false, item.local.join(&name), join(&item.remote, &e.name), e.dir, e.size);
            it.mtime = e.mtime;
            it.policy = item.policy;
            children.push(it);
        }
    }
    let n = children.len();
    lock(&sh.queue).insert_after(item.id, children);
    sh.log(LogKind::Status, &format!("Ordner „{}“: {} eingereiht", if item.up { item.local.display().to_string() } else { item.remote.clone() }, rj_files::session::entries_text(n)));
    Ok(Status::Done)
}

/// Rückfrage bei vorhandener Zieldatei; `None` = Eintrag überspringen.
#[allow(clippy::too_many_arguments)]
fn decide(sh: &Arc<Shared>, item: &Item, src_size: u64, src_mtime: u64, dst_size: u64, dst_mtime: u64, target: &str) -> (Policy, String) {
    let always = {
        let q = lock(&sh.queue);
        if item.up { q.always_up } else { q.always_down }
    };
    if let Some(p) = item.policy.or(always) {
        return (p, String::new());
    }
    let q = Question {
        id: 0,
        kind: "overwrite".into(),
        data: json!({
            "up": item.up, "target": target, "source": if item.up { item.local.display().to_string() } else { item.remote.clone() },
            "src_size": src_size, "src_mtime": src_mtime, "dst_size": dst_size, "dst_mtime": dst_mtime,
        }),
    };
    match sh.ask(q) {
        Some(a) => {
            let p = a.policy.unwrap_or(Policy::Skip);
            if a.always && p != Policy::Rename {
                let mut q = lock(&sh.queue);
                if item.up {
                    q.always_up = Some(p);
                } else {
                    q.always_down = Some(p);
                }
            }
            (p, a.name)
        }
        None => (Policy::Skip, String::new()),
    }
}

fn transfer_file(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, item: &Item) -> Result<Status, ConnError> {
    let cancel = item.cancel.clone();
    let id = item.id;
    let mut local = item.local.clone();
    let mut remote = item.remote.clone();
    let mut offset = 0u64;
    let (src_size, src_mtime);
    if item.up {
        let m = std::fs::metadata(&local).map_err(|e| cerr(format!("{}: {e}", local.display())))?;
        src_size = m.len();
        src_mtime = local_mtime(&local);
        note(sh, ep, &format!("stat {remote}"));
        if let Some(dst) = with_conn(sh, ep, known, conn, |c| c.stat(&remote))? {
            if dst.dir {
                return Err(cerr(format!("{remote}: Ordner mit diesem Namen vorhanden")));
            }
            let dst_mtime = with_conn(sh, ep, known, conn, |c| Ok(c.mtime(&remote, dst.mtime)))?;
            let (p, name) = decide(sh, item, src_size, src_mtime, dst.size, dst_mtime, &remote);
            match p {
                Policy::Skip => return Ok(Status::Skipped),
                Policy::OverwriteIfNewer if src_mtime <= dst_mtime => return Ok(Status::Skipped),
                Policy::OverwriteIfSize if src_size == dst.size => return Ok(Status::Skipped),
                Policy::Resume if dst.size >= src_size => return Ok(Status::Skipped),
                Policy::Resume => offset = dst.size,
                Policy::Rename => {
                    let name = safe_name(name.trim()).ok_or_else(|| cerr("Kein gültiger neuer Name"))?;
                    remote = join(&rj_files::session::split(&remote).0, &name);
                }
                _ => {}
            }
        }
    } else {
        let st = if item.size == 0 && item.mtime == 0 { with_conn(sh, ep, known, conn, |c| c.stat(&remote))? } else { None };
        src_size = st.as_ref().map(|s| s.size).unwrap_or(item.size);
        src_mtime = with_conn(sh, ep, known, conn, |c| Ok(c.mtime(&remote, st.as_ref().map(|s| s.mtime).unwrap_or(item.mtime))))?;
        if let Ok(m) = std::fs::metadata(&local) {
            if m.is_dir() {
                return Err(cerr(format!("{}: Ordner mit diesem Namen vorhanden", local.display())));
            }
            let (p, name) = decide(sh, item, src_size, src_mtime, m.len(), local_mtime(&local), &local.display().to_string());
            match p {
                Policy::Skip => return Ok(Status::Skipped),
                Policy::OverwriteIfNewer if src_mtime <= local_mtime(&local) => return Ok(Status::Skipped),
                Policy::OverwriteIfSize if src_size == m.len() => return Ok(Status::Skipped),
                Policy::Resume if m.len() >= src_size => return Ok(Status::Skipped),
                Policy::Resume => offset = m.len(),
                Policy::Rename => {
                    let name = safe_name(name.trim()).ok_or_else(|| cerr("Kein gültiger neuer Name"))?;
                    local = local.with_file_name(name);
                }
                _ => {}
            }
        }
        if let Some(parent) = local.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    {
        let mut q = lock(&sh.queue);
        if let Some(i) = q.items.iter_mut().find(|i| i.id == id) {
            i.size = src_size;
        }
        q.progress(id, offset);
    }
    let sh2 = sh.clone();
    let mut last = Instant::now();
    let mut progress = move |n: u64| -> bool {
        if last.elapsed() >= Duration::from_millis(200) {
            lock(&sh2.queue).progress(id, offset + n);
            last = Instant::now();
        }
        !cancel.load(Ordering::Relaxed) && !sh2.closing.load(Ordering::Relaxed)
    };
    let what = if item.up { format!("put {} {remote}", local.display()) } else { format!("get {remote} {}", local.display()) };
    note(sh, ep, &if offset > 0 { format!("{what} (fortsetzen ab {offset})") } else { what });
    let started = Instant::now();
    let r = if item.up {
        with_conn(sh, ep, known, conn, |c| c.put(&local, &remote, offset, &mut progress))
    } else {
        with_conn(sh, ep, known, conn, |c| c.get(&remote, &local, offset, &mut progress))
    };
    match r {
        Ok(n) => {
            let secs = started.elapsed().as_secs_f64().max(0.001);
            if item.up {
                if src_mtime > 0 && !with_conn(sh, ep, known, conn, |c| Ok(c.set_mtime(&remote, src_mtime)))? {
                    sh.log(LogKind::Status, "Server kann die Änderungszeit nicht setzen");
                }
            } else {
                set_local_mtime(&local, src_mtime);
            }
            sh.log(LogKind::Status, &format!("Dateiübertragung erfolgreich, {} in {:.1} Sekunden übertragen", human(offset + n), secs).replace('.', ","));
            Ok(Status::Done)
        }
        Err(e) if e.cancelled => {
            // Abgebrochen: Teildatei entfernen, außer der Eintrag hat fortgesetzt (die vorherigen Bytes gehören dem Anwender).
            if offset == 0 {
                if item.up {
                    let _ = with_conn(sh, ep, known, conn, |c| c.remove(&remote));
                } else {
                    let _ = std::fs::remove_file(&local);
                }
            }
            sh.log(LogKind::Status, "Übertragung abgebrochen");
            Err(e)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_server_are_checked() {
        assert_eq!(safe_name(".."), None);
        assert_eq!(safe_name("a/b"), None);
        assert_eq!(safe_name("a\nb"), None);
        assert_eq!(safe_name("gut.txt").as_deref(), Some("gut.txt"));
        if cfg!(windows) {
            assert_eq!(safe_name("a:b?.txt").as_deref(), Some("a_b_.txt"));
            assert_eq!(safe_name("CON.txt").as_deref(), Some("_CON.txt"));
        }
    }

    #[test]
    fn queue_orders_by_priority_and_expands_after_parent() {
        let mut q = Queue { running: true, ..Default::default() };
        let a = q.push(Item::new(false, "a".into(), "/a".into(), false, 1));
        let b = q.push(Item::new(false, "b".into(), "/b".into(), true, 0));
        q.set_priority(&[b], 0);
        let first = q.take_next().unwrap();
        assert_eq!(first.id, b);
        q.insert_after(b, vec![Item::new(false, "b/x".into(), "/b/x".into(), false, 5)]);
        q.finish(b, Status::Done, "");
        let next = q.take_next().unwrap();
        assert_eq!((next.remote.as_str(), next.priority), ("/b/x", 0));
        q.finish(next.id, Status::Failed, "kaputt");
        assert_eq!(q.take_next().unwrap().id, a);
        q.finish(a, Status::Done, "");
        assert_eq!(q.pending(), 0);
        assert_eq!(q.to_json().as_array().unwrap().iter().filter(|i| i["status"] == "done").count(), 1, "erledigte Datei bleibt sichtbar");
        q.clear_status(false);
        q.retry(&[]);
        assert!(q.has_work());
        let saved = q.export();
        let mut r = Queue::default();
        assert_eq!(r.import(&saved), 1);
    }

    #[test]
    fn worker_count_follows_the_limit() {
        let mut o = rj_core::FilesOptions::default();
        assert_eq!(extra_workers(&o), 2);
        o.limit_connections = true;
        o.max_connections = 1;
        assert_eq!(extra_workers(&o), 0);
        o.max_connections = 4;
        assert_eq!(extra_workers(&o), 3);
    }
}

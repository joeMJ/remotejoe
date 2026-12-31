//! Dateitransfer-Karten (Zieltyp bzw. Zugangsweg „Dateitransfer“): je Karte eine Verbindung zum Blättern und
//! Bearbeiten, eine Warteschlange mit bis zu n Verbindungen, Protokoll und Rückfragen. Die Oberfläche fragt den
//! Zustand über `ft_poll` ab (Befehle `ft_*` in [`App::files_op`](crate::app::App)); Zugangsdaten bleiben hier.

pub mod conn;
pub mod queue;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rj_files::session::LogKind;
use rj_ssh::known_hosts::KnownHosts;
use serde_json::{json, Value};
use uuid::Uuid;

use conn::{Conn, ConnError, Endpoint};
use queue::{Item, Policy, Queue};

/// Höchstzahl gemerkter Protokollzeilen je Karte.
const LOG_MAX: usize = 3000;
/// Frist für Rückfragen (Server-Schlüssel, Zertifikat, Überschreiben).
const ASK_TIMEOUT: Duration = Duration::from_secs(600);
/// Leerlauf, nach dem die Verbindung wach gehalten wird.
const KEEPALIVE: Duration = Duration::from_secs(30);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Zeile im Protokoll der Karte.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub t: u64,
    pub k: LogKind,
    pub m: String,
}

/// Offene Rückfrage an die Oberfläche.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Question {
    pub id: u64,
    pub kind: String,
    #[serde(flatten)]
    pub data: Value,
}

impl Question {
    #[allow(clippy::too_many_arguments)]
    pub fn security(kind: &str, text: &str, detail: &str, host: &str, port: u16, key_type: &str, fingerprint: &str, previous: Option<&str>, changed: bool) -> Question {
        Question {
            id: 0,
            kind: kind.into(),
            data: json!({ "text": text, "detail": detail, "host": host, "port": port, "key_type": key_type, "fingerprint": fingerprint, "previous": previous, "changed": changed }),
        }
    }
}

/// Antwort der Oberfläche.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub accept: bool,
    /// Überschreiben-Rückfrage: gewählte Vorgehensweise und neuer Name.
    pub policy: Option<Policy>,
    pub name: String,
    pub always: bool,
}

/// Zustand, den Oberfläche und Fäden teilen.
pub struct Shared {
    log: Mutex<VecDeque<LogLine>>,
    seq: AtomicU64,
    results: Mutex<Vec<Value>>,
    notices: Mutex<Vec<String>>,
    questions: Mutex<Vec<Question>>,
    answers: Mutex<HashMap<u64, Answer>>,
    answered: Condvar,
    next_q: AtomicU64,
    pub queue: Mutex<Queue>,
    pub queue_wake: Condvar,
    state: Mutex<(String, String)>,
    home: Mutex<Option<String>>,
    /// Verbunden seit (Sekunden seit 1970).
    since: Mutex<Option<u64>>,
    pub closing: AtomicBool,
}

impl Shared {
    fn new() -> Arc<Shared> {
        Arc::new(Shared {
            log: Mutex::new(VecDeque::new()),
            seq: AtomicU64::new(0),
            results: Mutex::new(Vec::new()),
            notices: Mutex::new(Vec::new()),
            questions: Mutex::new(Vec::new()),
            answers: Mutex::new(HashMap::new()),
            answered: Condvar::new(),
            next_q: AtomicU64::new(0),
            queue: Mutex::new(Queue::default()),
            queue_wake: Condvar::new(),
            state: Mutex::new(("getrennt".into(), String::new())),
            home: Mutex::new(None),
            since: Mutex::new(None),
            closing: AtomicBool::new(false),
        })
    }

    pub fn log(&self, k: LogKind, m: &str) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let t = now_secs();
        let mut l = lock(&self.log);
        // Mehrzeilige Antworten (Begrüßung) zeilenweise.
        for line in m.lines().filter(|x| !x.trim().is_empty()) {
            l.push_back(LogLine { seq, t, k, m: line.to_string() });
        }
        while l.len() > LOG_MAX {
            l.pop_front();
        }
    }

    pub fn log_sink(self: &Arc<Self>) -> rj_files::session::LogSink {
        let me = self.clone();
        Arc::new(move |k, m| me.log(k, m))
    }

    fn result(&self, v: Value) {
        lock(&self.results).push(v);
    }

    pub fn push_notice(&self, m: &str) {
        lock(&self.notices).push(m.to_string());
    }

    fn set_state(&self, s: &str, detail: &str) {
        *lock(&self.state) = (s.into(), detail.into());
        let mut since = lock(&self.since);
        if s == "verbunden" {
            since.get_or_insert_with(now_secs);
        } else if s != "verbinde" {
            *since = None;
        }
    }

    /// Rückfrage stellen und auf die Antwort warten (`None` bei Ablauf der Frist oder beim Schließen).
    pub fn ask(&self, mut q: Question) -> Option<Answer> {
        let id = self.next_q.fetch_add(1, Ordering::Relaxed) + 1;
        q.id = id;
        lock(&self.questions).push(q);
        let deadline = Instant::now() + ASK_TIMEOUT;
        let mut a = lock(&self.answers);
        loop {
            if let Some(x) = a.remove(&id) {
                return Some(x);
            }
            if self.closing.load(Ordering::Relaxed) || Instant::now() >= deadline {
                drop(a);
                lock(&self.questions).retain(|x| x.id != id);
                return None;
            }
            a = self.answered.wait_timeout(a, Duration::from_millis(250)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
    }

    fn answer(&self, id: u64, a: Answer) {
        lock(&self.questions).retain(|x| x.id != id);
        lock(&self.answers).insert(id, a);
        self.answered.notify_all();
    }
}

/// Zeitpunkt für das Protokoll (Sekunden seit 1970; die Oberfläche zeigt Ortszeit).
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Befehle an den Faden der Karte.
enum Cmd {
    Connect,
    Disconnect,
    List { req: u64, path: String },
    Mkdir { req: u64, path: String, enter: bool },
    MkFile { req: u64, path: String },
    Rename { req: u64, from: String, to: String },
    Delete { req: u64, paths: Vec<(String, bool)> },
    Chmod { req: u64, paths: Vec<(String, bool)>, mode: u32, recurse: bool, apply: String },
    View { req: u64, remote: String },
}

/// Eine Karte.
pub struct Card {
    pub target: Uuid,
    /// Schlüssel für Gemerktes (`<Ziel>` bzw. `<Ziel>#<Weg>`).
    pub key: String,
    pub title: String,
    pub ep: Endpoint,
    pub shared: Arc<Shared>,
    tx: mpsc::Sender<Cmd>,
    next_req: u64,
    workers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
    known: KnownHosts,
}

#[derive(Default)]
pub struct FilesCards {
    cards: HashMap<u64, Card>,
    next: u64,
}

impl FilesCards {
    /// Neue Karte; die Verbindung wird sofort im Hintergrund aufgebaut.
    pub fn open(&mut self, target: Uuid, key: String, title: String, ep: Endpoint, known: KnownHosts) -> u64 {
        self.next += 1;
        let id = self.next;
        let shared = Shared::new();
        lock(&shared.queue).connections = ep.opts.connections();
        let (tx, rx) = mpsc::channel();
        let workers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>> = Default::default();
        {
            let (sh, ep2, known2, w2) = (shared.clone(), ep.clone(), known.clone(), workers.clone());
            let h = std::thread::Builder::new().name(format!("dateien-{id}")).spawn(move || card_thread(sh, ep2, known2, rx, w2));
            if let Ok(h) = h {
                lock(&workers).push(h);
            }
        }
        let _ = tx.send(Cmd::Connect);
        self.cards.insert(id, Card { target, key, title, ep, shared, tx, next_req: 0, workers, known });
        id
    }

    pub fn get(&self, id: u64) -> Option<&Card> {
        self.cards.get(&id)
    }

    /// Karte schließen: Fäden beenden, Verbindungen trennen.
    pub fn close(&mut self, id: u64) {
        if let Some(c) = self.cards.remove(&id) {
            c.shared.closing.store(true, Ordering::Relaxed);
            {
                let mut q = lock(&c.shared.queue);
                q.running = false;
                q.cancel_all();
            }
            c.shared.queue_wake.notify_all();
            c.shared.answered.notify_all();
            let _ = c.tx.send(Cmd::Disconnect);
        }
    }

    /// Beim Sperren: alle Karten schließen (Zugangsdaten verwerfen).
    pub fn close_all(&mut self) -> Vec<u64> {
        let ids: Vec<u64> = self.cards.keys().copied().collect();
        for id in &ids {
            self.close(*id);
        }
        ids
    }

    pub fn ids(&self) -> Vec<u64> {
        self.cards.keys().copied().collect()
    }

    /// Laufende oder wartende Übertragungen einer Karte (für die Rückfrage beim Schließen).
    pub fn busy(&self, id: u64) -> usize {
        self.cards.get(&id).map(|c| lock(&c.shared.queue).pending()).unwrap_or(0)
    }

    /// Befehl `ft_*` der Oberfläche.
    pub fn op(&mut self, c: &Value) -> Result<Value, String> {
        let op = c["op"].as_str().unwrap_or_default();
        let id = c["card"].as_u64().ok_or("Karte fehlt")?;
        if op == "ft_close" {
            self.close(id);
            return Ok(json!({ "ok": true }));
        }
        let card = self.cards.get_mut(&id).ok_or("Karte nicht (mehr) offen")?;
        let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
        let paths = |c: &Value| -> Vec<(String, bool)> {
            c["paths"].as_array().map(|a| a.iter().filter_map(|p| Some((p["path"].as_str()?.to_string(), p["dir"].as_bool().unwrap_or(false)))).collect()).unwrap_or_default()
        };
        let mut req = || {
            card.next_req += 1;
            card.next_req
        };
        let cmd = match op {
            "ft_poll" => return Ok(card.poll(c["log_seq"].as_u64().unwrap_or(0), c["queue_rev"].as_u64().unwrap_or(u64::MAX))),
            "ft_answer" => {
                let policy = c["policy"].as_str().and_then(Policy::parse);
                card.shared.answer(c["question"].as_u64().unwrap_or(0), Answer { accept: c["accept"].as_bool().unwrap_or(false), policy, name: s("name"), always: c["always"].as_bool().unwrap_or(false) });
                return Ok(json!({ "ok": true }));
            }
            "ft_connect" => Cmd::Connect,
            "ft_disconnect" => Cmd::Disconnect,
            "ft_list" => Cmd::List { req: req(), path: s("path") },
            "ft_mkdir" => Cmd::Mkdir { req: req(), path: s("path"), enter: c["enter"].as_bool().unwrap_or(false) },
            "ft_mkfile" => Cmd::MkFile { req: req(), path: s("path") },
            "ft_rename" => Cmd::Rename { req: req(), from: s("from"), to: s("to") },
            "ft_delete" => Cmd::Delete { req: req(), paths: paths(c) },
            "ft_chmod" => {
                let mode = c["mode"].as_u64().ok_or("Rechte fehlen")? as u32;
                Cmd::Chmod { req: req(), paths: paths(c), mode: mode & 0o7777, recurse: c["recurse"].as_bool().unwrap_or(false), apply: s("apply") }
            }
            "ft_view" => Cmd::View { req: req(), remote: s("remote") },
            "ft_enqueue" => return card.enqueue(c),
            "ft_queue" => return card.queue_action(c),
            "ft_info" => return Ok(json!({ "title": card.title, "label": card.ep.label(), "scheme": card.ep.opts.scheme_label(), "host": card.ep.host, "port": card.ep.port,
                "user": if card.ep.opts.anonymous { "anonymous".to_string() } else { card.ep.user.clone() }, "url_scheme": match (card.ep.opts.scheme, card.ep.opts.encryption) { (rj_core::FilesScheme::Sftp, _) => "sftp", (_, rj_core::FtpEncryption::TlsRequired) => "ftps", _ => "ftp" }, "local_dir": card.ep.opts.local_dir, "remote_dir": card.ep.opts.remote_dir, "key": card.key, "target": card.target, "active_mode": card.ep.opts.transfer_mode == rj_core::TransferMode::Active, "connections": card.ep.opts.connections() })),
            _ => return Err(format!("Unbekannter Befehl „{op}“")),
        };
        let r = match &cmd {
            Cmd::List { req, .. } | Cmd::Mkdir { req, .. } | Cmd::MkFile { req, .. } | Cmd::Rename { req, .. } | Cmd::Delete { req, .. } | Cmd::Chmod { req, .. } | Cmd::View { req, .. } => json!({ "req": req }),
            _ => json!({ "ok": true }),
        };
        card.tx.send(cmd).map_err(|_| "Die Verbindung der Karte ist beendet".to_string())?;
        Ok(r)
    }
}

impl Card {
    fn poll(&self, log_seq: u64, queue_rev: u64) -> Value {
        let log: Vec<LogLine> = lock(&self.shared.log).iter().filter(|l| l.seq > log_seq).cloned().collect();
        let results = std::mem::take(&mut *lock(&self.shared.results));
        let notices = std::mem::take(&mut *lock(&self.shared.notices));
        let questions = lock(&self.shared.questions).clone();
        let (state, detail) = lock(&self.shared.state).clone();
        let home = lock(&self.shared.home).clone();
        let since = *lock(&self.shared.since);
        let q = lock(&self.shared.queue);
        let mut v = json!({
            "state": state, "detail": detail, "home": home, "since": since, "log": log, "results": results, "notices": notices,
            "questions": questions, "queue_rev": q.rev, "queue_running": q.running, "queue_pending": q.pending(),
        });
        if q.rev != queue_rev {
            v["queue"] = q.to_json();
        }
        v
    }

    /// Einträge einreihen. `items`: `dir` (`down`/`up`), `local`, `remote`, `is_dir`, `size`, `mtime`; `start`: die
    /// Warteschlange gleich abarbeiten (Herunterladen/Hochladen) oder nur einreihen.
    fn enqueue(&mut self, c: &Value) -> Result<Value, String> {
        let items = c["items"].as_array().ok_or("Einträge fehlen")?;
        let mut q = lock(&self.shared.queue);
        let mut n = 0;
        for it in items {
            let up = it["dir"].as_str() == Some("up");
            let local = PathBuf::from(it["local"].as_str().unwrap_or_default());
            let remote = it["remote"].as_str().unwrap_or_default().to_string();
            if remote.is_empty() || local.as_os_str().is_empty() {
                continue;
            }
            let mut item = Item::new(up, local, remote, it["is_dir"].as_bool().unwrap_or(false), it["size"].as_u64().unwrap_or(0));
            item.mtime = it["mtime"].as_u64().unwrap_or(0);
            if let Some(p) = it["policy"].as_str().and_then(Policy::parse) {
                item.policy = Some(p);
            }
            q.push(item);
            n += 1;
        }
        if c["start"].as_bool().unwrap_or(true) {
            q.running = true;
        }
        drop(q);
        self.shared.queue_wake.notify_all();
        self.spawn_workers();
        Ok(json!({ "added": n }))
    }

    /// Warteschlange: `start`, `stop`, `clear`, `clear_done`, `remove`/`retry`/`priority` (`ids`, `priority`), `cancel`.
    fn queue_action(&mut self, c: &Value) -> Result<Value, String> {
        let ids: Vec<u64> = c["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
        let mut q = lock(&self.shared.queue);
        match c["action"].as_str().unwrap_or_default() {
            "start" => q.running = true,
            "stop" => q.running = false,
            "clear" => q.clear(),
            "clear_done" => q.clear_done(),
            "clear_failed" => q.clear_status(true),
            "clear_success" => q.clear_status(false),
            "remove" => q.remove(&ids),
            "retry" => q.retry(&ids),
            "cancel" => q.cancel(&ids),
            "priority" => q.set_priority(&ids, c["priority"].as_u64().unwrap_or(2) as u8),
            "export" => return Ok(json!({ "items": q.export() })),
            "import" => {
                let added = q.import(&c["items"]);
                q.bump();
                return Ok(json!({ "added": added }));
            }
            a => return Err(format!("Unbekannte Aktion „{a}“")),
        }
        q.bump();
        let start = q.running;
        drop(q);
        self.shared.queue_wake.notify_all();
        if start {
            self.spawn_workers();
        }
        Ok(json!({ "ok": true }))
    }

    /// Zusätzliche Übertragungsfäden starten (bis zur Verbindungszahl; bei 1 überträgt der Kartenfaden selbst).
    fn spawn_workers(&self) {
        let want = queue::extra_workers(&self.ep.opts);
        let mut w = lock(&self.workers);
        w.retain(|h| !h.is_finished());
        // Kartenfaden zählt mit (Eintrag 0).
        let running = w.len().saturating_sub(1);
        for n in running..want {
            let (sh, ep, known) = (self.shared.clone(), self.ep.clone(), self.known.clone());
            if let Ok(h) = std::thread::Builder::new().name(format!("dateien-ü{n}")).spawn(move || queue::transfer_thread(sh, ep, known, false, None)) {
                w.push(h);
            }
        }
    }
}

/// Verbindung herstellen (mit Protokoll und Zustand).
fn connect(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts) -> Option<Conn> {
    sh.set_state("verbinde", &ep.label());
    match Conn::open(ep, sh, known) {
        Ok(mut c) => {
            if lock(&sh.home).is_none() {
                match c.home() {
                    Ok(h) => *lock(&sh.home) = Some(h),
                    Err(e) => sh.log(LogKind::Fehler, &e.text),
                }
            }
            sh.set_state("verbunden", &ep.label());
            Some(c)
        }
        Err(e) => {
            sh.set_state("fehler", &e.text);
            None
        }
    }
}

/// Faden der Karte: Blättern und Bearbeiten; bei nur einer Verbindung auch die Warteschlange.
fn card_thread(sh: Arc<Shared>, ep: Endpoint, known: KnownHosts, rx: mpsc::Receiver<Cmd>, _workers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>) {
    let mut conn: Option<Conn> = None;
    let shares_queue = queue::extra_workers(&ep.opts) == 0;
    let mut last = Instant::now();
    loop {
        if sh.closing.load(Ordering::Relaxed) {
            break;
        }
        // Bei nur einer Verbindung: zwischen den Befehlen Einträge der Warteschlange übertragen.
        let wait = if shares_queue && lock(&sh.queue).has_work() { Duration::from_millis(10) } else { Duration::from_millis(500) };
        match rx.recv_timeout(wait) {
            Ok(cmd) => {
                last = Instant::now();
                match cmd {
                    Cmd::Connect => {
                        if let Some(c) = conn.take() {
                            c.close();
                        }
                        conn = connect(&sh, &ep, &known);
                    }
                    Cmd::Disconnect => {
                        if let Some(c) = conn.take() {
                            c.close();
                            sh.log(LogKind::Status, "Verbindung getrennt");
                        }
                        sh.set_state("getrennt", "");
                        if sh.closing.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                    other => run_cmd(&sh, &ep, &known, &mut conn, other),
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if shares_queue && lock(&sh.queue).has_work() {
                    queue::transfer_step(&sh, &ep, &known, &mut conn, true);
                    last = Instant::now();
                } else if last.elapsed() >= KEEPALIVE {
                    if let Some(c) = conn.as_mut() {
                        if let Err(e) = c.keepalive() {
                            if e.lost {
                                sh.log(LogKind::Status, "Verbindung vom Server getrennt; beim nächsten Befehl wird neu verbunden");
                                conn = None;
                                sh.set_state("getrennt", "Server hat die Verbindung getrennt");
                            }
                        }
                    }
                    last = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(c) = conn.take() {
        c.close();
    }
}

/// Befehl mit Verbindung ausführen; ist sie weg, einmal neu verbinden und wiederholen.
pub(crate) fn with_conn<T>(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, mut f: impl FnMut(&mut Conn) -> Result<T, ConnError>) -> Result<T, ConnError> {
    for attempt in 0..2 {
        if conn.is_none() {
            if attempt > 0 {
                sh.log(LogKind::Status, "Verbindung verloren; verbinde neu");
            }
            *conn = connect(sh, ep, known);
        }
        let Some(c) = conn.as_mut() else {
            return Err(ConnError { text: "Keine Verbindung zum Server".into(), lost: true, cancelled: false });
        };
        match f(c) {
            Err(e) if e.lost && attempt == 0 => {
                if let Some(c) = conn.take() {
                    drop(c);
                }
                continue;
            }
            r => return r,
        }
    }
    Err(ConnError { text: "Keine Verbindung zum Server".into(), lost: true, cancelled: false })
}

fn is_sftp(ep: &Endpoint) -> bool {
    ep.opts.scheme == rj_core::FilesScheme::Sftp
}

/// Bei SFTP den Befehl ins Protokoll schreiben (FTP schreibt seine Befehle selbst).
pub(crate) fn note(sh: &Shared, ep: &Endpoint, cmd: &str) {
    if is_sftp(ep) {
        sh.log(LogKind::Befehl, cmd);
    }
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Alle Einträge unter `dir` (Tiefe zuerst, Verzeichnisse nach ihrem Inhalt), ohne Verknüpfungen zu folgen.
fn walk(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, dir: &str, out: &mut Vec<(String, bool)>, depth: u32) -> Result<(), ConnError> {
    if depth > 64 {
        return Err(ConnError { text: format!("{dir}: zu tief verschachtelt"), lost: false, cancelled: false });
    }
    note(sh, ep, &format!("ls {dir}"));
    let list = with_conn(sh, ep, known, conn, |c| c.list(dir))?;
    for e in list {
        let p = join(dir, &e.name);
        if e.dir && !e.link {
            walk(sh, ep, known, conn, &p, out, depth + 1)?;
            out.push((p, true));
        } else {
            out.push((p, false));
        }
    }
    Ok(())
}

fn run_cmd(sh: &Arc<Shared>, ep: &Endpoint, known: &KnownHosts, conn: &mut Option<Conn>, cmd: Cmd) {
    let done = |req: u64, op: &str, r: Result<Value, ConnError>| {
        let mut v = match r {
            Ok(v) => v,
            Err(e) => {
                if !e.text.is_empty() {
                    sh.log(LogKind::Fehler, &e.text);
                }
                json!({ "error": e.text })
            }
        };
        v["req"] = json!(req);
        v["op"] = json!(op);
        sh.result(v);
    };
    match cmd {
        Cmd::List { req, path } => {
            let path = if path.is_empty() { lock(&sh.home).clone().unwrap_or_else(|| ".".into()) } else { path };
            note(sh, ep, &format!("ls {path}"));
            let r = with_conn(sh, ep, known, conn, |c| c.list(&path));
            if let Ok(l) = &r {
                if is_sftp(ep) {
                    sh.log(LogKind::Status, &format!("Verzeichnisinhalt von „{path}“ erfolgreich gelesen ({})", rj_files::session::entries_text(l.len())));
                }
            }
            done(req, "list", r.map(|l| json!({ "path": path, "entries": l })));
        }
        Cmd::Mkdir { req, path, enter } => {
            note(sh, ep, &format!("mkdir {path}"));
            done(req, "mkdir", with_conn(sh, ep, known, conn, |c| c.mkdir(&path)).map(|_| json!({ "path": path, "enter": enter })));
        }
        Cmd::MkFile { req, path } => {
            note(sh, ep, &format!("touch {path}"));
            done(req, "mkfile", with_conn(sh, ep, known, conn, |c| c.create_empty(&path)).map(|_| json!({ "path": path })));
        }
        Cmd::Rename { req, from, to } => {
            note(sh, ep, &format!("rename {from} {to}"));
            done(req, "rename", with_conn(sh, ep, known, conn, |c| c.rename(&from, &to)).map(|_| json!({ "from": from, "to": to })));
        }
        Cmd::Delete { req, paths } => {
            let mut failed = Vec::new();
            let mut count = 0;
            for (p, dir) in paths {
                let mut all = Vec::new();
                if dir {
                    if let Err(e) = walk(sh, ep, known, conn, &p, &mut all, 0) {
                        failed.push(e.text);
                        continue;
                    }
                    all.push((p.clone(), true));
                } else {
                    all.push((p.clone(), false));
                }
                for (q, d) in all {
                    note(sh, ep, &format!("{} {q}", if d { "rmdir" } else { "rm" }));
                    match with_conn(sh, ep, known, conn, |c| if d { c.rmdir(&q) } else { c.remove(&q) }) {
                        Ok(()) => count += 1,
                        Err(e) => failed.push(e.text),
                    }
                }
            }
            sh.log(LogKind::Status, &format!("{} gelöscht", rj_files::session::entries_text(count)));
            let r = if failed.is_empty() { Ok(json!({ "deleted": count })) } else { Err(ConnError { text: failed.join("\n"), lost: false, cancelled: false }) };
            done(req, "delete", r);
        }
        Cmd::Chmod { req, paths, mode, recurse, apply } => {
            let mut failed = Vec::new();
            let mut count = 0;
            for (p, dir) in paths {
                let mut all = vec![(p.clone(), dir)];
                if dir && recurse {
                    let mut sub = Vec::new();
                    if let Err(e) = walk(sh, ep, known, conn, &p, &mut sub, 0) {
                        failed.push(e.text);
                    }
                    all.extend(sub);
                }
                for (q, d) in all {
                    // Rekursion: nur auf Dateien bzw. nur auf Verzeichnisse anwenden (das gewählte Element selbst immer).
                    let skip = q != p && ((apply == "files" && d) || (apply == "dirs" && !d));
                    if skip {
                        continue;
                    }
                    note(sh, ep, &format!("chmod {mode:o} {q}"));
                    match with_conn(sh, ep, known, conn, |c| c.chmod(&q, mode)) {
                        Ok(()) => count += 1,
                        Err(e) => failed.push(e.text),
                    }
                }
            }
            sh.log(LogKind::Status, &format!("Rechte gesetzt ({mode:03o}): {}", rj_files::session::entries_text(count)));
            let r = if failed.is_empty() { Ok(json!({ "changed": count })) } else { Err(ConnError { text: failed.join("\n"), lost: false, cancelled: false }) };
            done(req, "chmod", r);
        }
        Cmd::View { req, remote } => {
            // Ansehen/Bearbeiten: in einen Arbeitsordner holen; die Oberfläche öffnet die Datei und überwacht sie.
            let r = (|| {
                let dir = view_dir().ok_or(ConnError { text: "Kein Arbeitsordner".into(), lost: false, cancelled: false })?;
                let (_, name) = rj_files::session::split(&remote);
                let name = queue::safe_name(&name).ok_or(ConnError { text: format!("Ungültiger Dateiname „{name}“"), lost: false, cancelled: false })?;
                let sub = dir.join(format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
                std::fs::create_dir_all(&sub).map_err(|e| ConnError { text: e.to_string(), lost: false, cancelled: false })?;
                let local = sub.join(name);
                note(sh, ep, &format!("get {remote}"));
                with_conn(sh, ep, known, conn, |c| c.get(&remote, &local, 0, &mut |_| true))?;
                Ok(json!({ "remote": remote, "local": local.display().to_string() }))
            })();
            done(req, "view", r);
        }
        Cmd::Connect | Cmd::Disconnect => {}
    }
}

/// Ablage des Gemerkten je Karte (Spaltenbreiten, Teiler, Sortierung, letzte Verzeichnisse, Schalter,
/// gespeicherte Warteschlange): `dateitransfer-karten.json` im Datenordner, je Schlüssel (`<Ziel>[#<Weg>]`).
fn state_path() -> Option<PathBuf> {
    Some(rj_core::config::data_dir()?.join("dateitransfer-karten.json"))
}

fn state_all() -> serde_json::Map<String, Value> {
    state_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn state_get(key: &str) -> Value {
    state_all().get(key).cloned().unwrap_or_else(|| json!({}))
}

pub fn state_set(key: &str, v: Value) -> Result<(), String> {
    if key.is_empty() || key.len() > 120 {
        return Err("Ungültiger Schlüssel".into());
    }
    let p = state_path().ok_or("Kein Datenordner")?;
    let mut all = state_all();
    if v.is_null() {
        all.remove(key);
    } else {
        all.insert(key.to_string(), v);
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    rj_core::fsutil::atomic_write_with_backup(&p, &serde_json::to_vec_pretty(&Value::Object(all)).unwrap_or_default()).map_err(|e| e.to_string())
}

/// Arbeitsordner für „Ansehen/Bearbeiten“ (im Datenordner, wird beim Start geleert).
pub fn view_dir() -> Option<PathBuf> {
    Some(rj_core::config::data_dir()?.join("dateitransfer-bearbeiten"))
}

/// Arbeitsordner leeren (beim Programmstart; offene Bearbeitungen gibt es dann nicht mehr).
pub fn clean_view_dir() {
    if let Some(d) = view_dir() {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Zugangsdaten-Prüfung („Ziele prüfen“): Anmeldung und das Startverzeichnis lesen.
pub fn check_login(spec: &crate::cli_service::JobSpec, opts: rj_core::FilesOptions, known: KnownHosts, cancel: &AtomicBool) -> (&'static str, String) {
    let ep = Endpoint {
        host: spec.host.clone(),
        port: spec.port,
        user: spec.credentials.username.clone(),
        password: Arc::new(zeroize::Zeroizing::new(spec.credentials.password.0.clone())),
        key: spec.credentials.private_key.as_ref().map(|k| Arc::new(zeroize::Zeroizing::new(k.0.clone()))),
        opts,
        legacy: spec.legacy,
        connect_timeout: Duration::from_secs(10),
        keepalive: Duration::from_secs(30),
    };
    let sh = Shared::new();
    // Prüfung ohne Rückfragen: unbekannte Schlüssel und Zertifikate werden nicht angenommen.
    sh.closing.store(true, Ordering::Relaxed);
    // Rückfragen unterdrücken und den tatsächlichen Abbruch getrennt behandeln.
    match Conn::open_until(&ep, &sh, &known, cancel) {
        Ok(mut c) => {
            let r = c.home().and_then(|h| c.list(&h).map(|l| (h, l.len())));
            c.close();
            match r {
                Ok((h, n)) => ("ok", format!("{} {h}: {}", ep.opts.scheme_label(), rj_files::session::entries_text(n))),
                Err(e) => ("fehler", e.text),
            }
        }
        Err(e) => {
            let t = e.text.to_lowercase();
            let state = if t.contains("anmeldung") || t.contains("auth") || t.contains("530") || t.contains("login") || t.contains("permission denied") {
                "abgelehnt"
            } else if t.contains("zertifikat") || t.contains("schlüssel") || t.contains("host key") {
                "zertifikat"
            } else if t.contains("verbindung") || t.contains("connect") || t.contains("timed out") || t.contains("refused") {
                "nicht erreichbar"
            } else {
                "fehler"
            };
            (state, e.text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_result(cards: &mut FilesCards, id: u64, req: u64, log_seq: &mut u64) -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let v = cards.op(&json!({ "op": "ft_poll", "card": id, "log_seq": *log_seq })).unwrap();
            for l in v["log"].as_array().into_iter().flatten() {
                *log_seq = l["seq"].as_u64().unwrap_or(*log_seq);
                eprintln!("{:>8} {}", l["k"].as_str().unwrap_or_default(), l["m"].as_str().unwrap_or_default());
            }
            for q in v["questions"].as_array().into_iter().flatten() {
                // Server-Schlüssel/Zertifikat annehmen; Überschreiben: „Fortsetzen“ für immer.
                let kind = q["kind"].as_str().unwrap_or_default();
                let mut a = json!({ "op": "ft_answer", "card": id, "question": q["id"], "accept": true });
                if kind == "overwrite" {
                    a["policy"] = json!("overwrite");
                    a["always"] = json!(true);
                }
                cards.op(&a).unwrap();
            }
            if let Some(r) = v["results"].as_array().and_then(|a| a.iter().find(|r| r["req"].as_u64() == Some(req))) {
                return r.clone();
            }
            assert!(Instant::now() < deadline, "keine Antwort auf {req}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_queue(cards: &mut FilesCards, id: u64, log_seq: &mut u64) -> Value {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let v = cards.op(&json!({ "op": "ft_poll", "card": id, "log_seq": *log_seq })).unwrap();
            for l in v["log"].as_array().into_iter().flatten() {
                *log_seq = l["seq"].as_u64().unwrap_or(*log_seq);
                eprintln!("{:>8} {}", l["k"].as_str().unwrap_or_default(), l["m"].as_str().unwrap_or_default());
            }
            for q in v["questions"].as_array().into_iter().flatten() {
                let mut a = json!({ "op": "ft_answer", "card": id, "question": q["id"], "accept": true });
                if q["kind"] == "overwrite" {
                    a["policy"] = json!("skip");
                    a["always"] = json!(true);
                }
                cards.op(&a).unwrap();
            }
            if v["queue_pending"].as_u64() == Some(0) {
                return v;
            }
            assert!(Instant::now() < deadline, "Warteschlange wird nicht fertig");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Ganze Karte gegen den Testserver (`RJ_FT_HOST`, `RJ_FT_USER`, `RJ_FT_PASSWORD`, `RJ_FT_SCHEME` = sftp/ftp/ftps,
    /// `RJ_FT_CONN` = Verbindungen): `cargo test -p remotejoe-ui files::tests::real_ -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_card_browse_queue_and_edit() {
        let (Ok(host), Ok(user), Ok(pass)) = (std::env::var("RJ_FT_HOST"), std::env::var("RJ_FT_USER"), std::env::var("RJ_FT_PASSWORD")) else {
            eprintln!("ÜBERSPRUNGEN: RJ_FT_HOST/USER/PASSWORD fehlen");
            return;
        };
        let mut opts = rj_core::FilesOptions::default();
        match std::env::var("RJ_FT_SCHEME").as_deref() {
            Ok("ftp") => {
                opts.scheme = rj_core::FilesScheme::Ftp;
                opts.encryption = rj_core::FtpEncryption::Plain;
            }
            Ok("ftps") => {
                opts.scheme = rj_core::FilesScheme::Ftp;
                opts.encryption = rj_core::FtpEncryption::TlsRequired;
            }
            _ => {}
        }
        if let Some(n) = std::env::var("RJ_FT_CONN").ok().and_then(|n| n.parse().ok()) {
            opts.limit_connections = true;
            opts.max_connections = n;
        }
        let tmp = tempfile::tempdir().unwrap();
        // Zertifikate landen im Datenordner: für den Test ein eigener.
        std::env::set_var("REMOTEJOE_HOME", tmp.path());
        let ep = Endpoint { host, port: opts.default_port(), user, password: Arc::new(zeroize::Zeroizing::new(pass.into_bytes())), key: None, opts, legacy: false, connect_timeout: Duration::from_secs(15), keepalive: Duration::from_secs(30) };
        let mut cards = FilesCards::default();
        let id = cards.open(Uuid::new_v4(), "test".into(), "Test".into(), ep, KnownHosts::new(tmp.path().join("known_hosts")));
        let mut seq = 0;
        let r = cards.op(&json!({ "op": "ft_list", "card": id, "path": "" })).unwrap();
        let l = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        assert!(l["error"].is_null(), "{l}");
        let home = l["path"].as_str().unwrap().to_string();
        assert!(l["entries"].as_array().unwrap().iter().any(|e| e["name"] == "ablage"), "{l}");
        let base = format!("{home}/rj-karte-{}", std::process::id());
        // Lokalen Ordner mit Unterordner hochladen (Ordner wird aufgelöst).
        let src = tmp.path().join("hoch");
        std::fs::create_dir_all(src.join("unter")).unwrap();
        std::fs::write(src.join("a.txt"), b"eins").unwrap();
        std::fs::write(src.join("unter/b.bin"), vec![5u8; 200_000]).unwrap();
        cards.op(&json!({ "op": "ft_enqueue", "card": id, "items": [{ "dir": "up", "local": src.display().to_string(), "remote": base, "is_dir": true }] })).unwrap();
        wait_queue(&mut cards, id, &mut seq);
        let r = cards.op(&json!({ "op": "ft_list", "card": id, "path": format!("{base}/unter") })).unwrap();
        let l = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        assert_eq!(l["entries"][0]["size"], 200_000, "{l}");
        // Wieder herunterladen; zweites Mal: Rückfrage → überspringen (für immer).
        let down = tmp.path().join("runter");
        cards.op(&json!({ "op": "ft_enqueue", "card": id, "items": [{ "dir": "down", "local": down.display().to_string(), "remote": base, "is_dir": true }] })).unwrap();
        let v = wait_queue(&mut cards, id, &mut seq);
        assert_eq!(std::fs::read(down.join("unter/b.bin")).unwrap().len(), 200_000);
        assert_eq!(std::fs::read(down.join("a.txt")).unwrap(), b"eins");
        // Erledigte Einträge bleiben unter „Erfolgreiche Übertragungen“; nichts wartet, nichts ist gescheitert.
        assert!(v["queue"].as_array().is_none_or(|a| a.iter().all(|i| i["status"] == "done")), "{v}");
        std::fs::write(down.join("a.txt"), b"lokal geaendert").unwrap();
        cards.op(&json!({ "op": "ft_enqueue", "card": id, "items": [{ "dir": "down", "local": down.join("a.txt").display().to_string(), "remote": format!("{base}/a.txt"), "is_dir": false }] })).unwrap();
        let v = wait_queue(&mut cards, id, &mut seq);
        assert_eq!(std::fs::read(down.join("a.txt")).unwrap(), b"lokal geaendert", "überspringen");
        assert!(v["queue"].as_array().unwrap().iter().any(|i| i["status"] == "skipped" && i["remote"].as_str().unwrap().ends_with("/a.txt")), "{v}");
        cards.op(&json!({ "op": "ft_queue", "card": id, "action": "clear_done" })).unwrap();
        // Rechte rekursiv nur auf Dateien.
        let r = cards.op(&json!({ "op": "ft_chmod", "card": id, "paths": [{ "path": base, "dir": true }], "mode": 0o700, "recurse": true, "apply": "files" })).unwrap();
        let c = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        assert!(c["error"].is_null(), "{c}");
        let r = cards.op(&json!({ "op": "ft_list", "card": id, "path": base })).unwrap();
        let l = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        let a = l["entries"].as_array().unwrap().iter().find(|e| e["name"] == "a.txt").unwrap().clone();
        assert_eq!(a["perms"], 0o700, "{l}");
        // Ansehen/Bearbeiten holt die Datei in den Arbeitsordner.
        let r = cards.op(&json!({ "op": "ft_view", "card": id, "remote": format!("{base}/a.txt") })).unwrap();
        let v = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        assert_eq!(std::fs::read(v["local"].as_str().unwrap()).unwrap(), b"eins");
        // Umbenennen, neue Datei, Verzeichnis, Löschen rekursiv.
        let r = cards.op(&json!({ "op": "ft_rename", "card": id, "from": format!("{base}/a.txt"), "to": format!("{base}/c.txt") })).unwrap();
        assert!(wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq)["error"].is_null());
        let r = cards.op(&json!({ "op": "ft_mkfile", "card": id, "path": format!("{base}/neu.txt") })).unwrap();
        assert!(wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq)["error"].is_null());
        let r = cards.op(&json!({ "op": "ft_mkdir", "card": id, "path": format!("{base}/neuordner") })).unwrap();
        assert!(wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq)["error"].is_null());
        let r = cards.op(&json!({ "op": "ft_delete", "card": id, "paths": [{ "path": base, "dir": true }] })).unwrap();
        let d = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        assert!(d["error"].is_null(), "{d}");
        let r = cards.op(&json!({ "op": "ft_list", "card": id, "path": home })).unwrap();
        let l = wait_result(&mut cards, id, r["req"].as_u64().unwrap(), &mut seq);
        let own = base.rsplit('/').next().unwrap().to_string();
        assert!(!l["entries"].as_array().unwrap().iter().any(|e| e["name"].as_str() == Some(own.as_str())), "{l}");
        cards.close(id);
    }
}

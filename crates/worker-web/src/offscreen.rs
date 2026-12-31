//! WebKitGTK in einem `GtkOffscreenWindow`: kein sichtbares Fenster, das
//! Bild geht über den versiegelten geteilten Speicher an das Hauptfenster.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use javascriptcore::ValueExt;
use rj_core::Secret;
use zeroize::Zeroizing;
use rj_ipc::shm::FrameBufferWriter;
use rj_ipc::worker::{Sender, WorkerLink};
use rj_ipc::*;
use rj_web::*;
use webkit2gtk::{
    CookieManagerExt, HardwareAccelerationPolicy, HitTestResultExt, LoadEvent, OptionMenu, SettingsExt,
    WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
};

/// Anmeldung: Suche nach dem Kennwortfeld wiederholen (Abstand und Anzahl; zusammen 10 Sekunden).
const LOGIN_RETRY_EVERY: Duration = Duration::from_millis(500);
const LOGIN_RETRIES: u32 = 20;

/// Takt, in dem geänderte Bereiche in den Bildspeicher kopiert werden (höchstens 60 Bilder/s).
const RENDER_TICK: Duration = Duration::from_millis(16);
/// Größenänderungen erst nach dieser Pause übernehmen.
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(120);
/// WebKit stellt Maus- und Tastenereignisse in getrennte Warteschlangen und
/// führt Skripte und Bearbeiten-Befehle sofort aus. Damit die Reihenfolge der
/// Eingaben erhalten bleibt, warten Tasten kurz nach einem Mausklick und
/// Bearbeiten-Befehle kurz nach der letzten Taste.
const KEY_AFTER_CLICK: Duration = Duration::from_millis(60);
const EDIT_AFTER_KEY: Duration = Duration::from_millis(120);
/// Höchstgröße des Textes, den die Oberfläche zum Einfügen anbietet.
const PASTE_LIMIT: usize = 16 * 1024 * 1024;

pub fn run() {
    let mut link = match WorkerLink::stdio("web", Duration::from_secs(2)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Kanal nicht verfügbar: {e}");
            std::process::exit(2);
        }
    };
    let out = link.sender.clone();
    let (tx, rx) = mpsc::channel::<ToWorker>();
    std::thread::spawn(move || loop {
        match link.recv() {
            Ok(m) => {
                if tx.send(m).is_err() {
                    break;
                }
            }
            Err(_) => {
                let _ = tx.send(ToWorker::Shutdown);
                break;
            }
        }
    });
    if let Err(e) = gtk::init() {
        let _ = out.send(&FromWorker::State(SessionState::Failed { reason: format!("Grafikumgebung nicht verfügbar: {e}") }));
        std::process::exit(3);
    }
    let w = Worker::new(out);
    let w2 = w.clone();
    glib::timeout_add_local(Duration::from_millis(4), move || {
        w2.drain();
        while let Ok(m) = rx.try_recv() {
            if !w2.handle(m) {
                gtk::main_quit();
                return glib::ControlFlow::Break;
            }
        }
        glib::ControlFlow::Continue
    });
    let w4 = w.clone();
    glib::timeout_add_local(Duration::from_secs(30), move || {
        w4.save_cookies();
        glib::ControlFlow::Continue
    });
    let w3 = w.clone();
    glib::timeout_add_local(RENDER_TICK, move || {
        w3.tick();
        glib::ControlFlow::Continue
    });
    gtk::main();
}

/// Sichtbarer Teil der Sitzung: Fenster ohne Bildschirm und WebView.
struct Page {
    window: gtk::OffscreenWindow,
    view: WebView,
    tls: tls::Pending,
}

#[derive(Default)]
struct Frame {
    fb: Option<FrameBufferWriter>,
    /// Zwischenbild, in das der geänderte Bereich gezeichnet wird.
    scratch: Option<cairo::ImageSurface>,
    serial: u64,
    damage: Damage,
    /// Erstes Bild gemeldet (Messung).
    first: bool,
}

struct Inner {
    out: Sender,
    page: RefCell<Option<Rc<Page>>>,
    frame: RefCell<Frame>,
    flow: RefCell<LoginFlow>,
    creds: RefCell<Option<CredentialPayload>>,
    inject_pending: Cell<bool>,
    ignore_cert: Cell<bool>,
    mods: Cell<Modifiers>,
    buttons: Cell<u32>,
    pointer: Cell<(f64, f64)>,
    pending_size: Cell<Option<(i32, i32, Instant)>>,
    /// Von der Oberfläche angebotener Text zum Einfügen.
    offered: RefCell<String>,
    menus: RefCell<HashMap<u32, OptionMenu>>,
    next_menu: Cell<u32>,
    last_error: RefCell<Option<String>>,
    started: Instant,
    /// Zeitprotokoll der Sitzung (Seitenwechsel, Skriptläufe; nie Eingaben oder Kennwörter).
    trace_path: RefCell<Option<std::path::PathBuf>>,
    load_started: Cell<Option<Instant>>,
    /// Ein Anmeldeskript läuft (oder wartet auf das Formular): kein zweiter Lauf, kein doppeltes Abschicken.
    login_busy: Cell<bool>,
    /// Zurückgestellte Eingaben (Zeitpunkt, frühestens ausführen).
    deferred: RefCell<VecDeque<(Instant, Deferred)>>,
    last_click: Cell<Option<Instant>>,
    last_key: Cell<Option<Instant>>,
    /// Profil und Startadresse der Sitzung (Cookies sichern).
    session: RefCell<Option<(std::path::PathBuf, String)>>,
    /// Beenden angefordert: nur noch Cookies sichern, dann Ende.
    closing: Cell<bool>,
}

enum Deferred {
    Input(InputEvent),
    Edit(EditAction),
}

#[derive(Clone)]
struct Worker(Rc<Inner>);

impl Worker {
    fn new(out: Sender) -> Worker {
        Worker(Rc::new(Inner {
            out,
            page: RefCell::new(None),
            frame: RefCell::new(Frame::default()),
            flow: RefCell::new(LoginFlow::new(None)),
            creds: RefCell::new(None),
            inject_pending: Cell::new(false),
            ignore_cert: Cell::new(false),
            mods: Cell::new(Modifiers::default()),
            buttons: Cell::new(0),
            pointer: Cell::new((0.0, 0.0)),
            pending_size: Cell::new(None),
            offered: RefCell::new(String::new()),
            menus: RefCell::new(HashMap::new()),
            next_menu: Cell::new(1),
            last_error: RefCell::new(None),
            started: Instant::now(),
            trace_path: RefCell::new(None),
            session: RefCell::new(None),
            closing: Cell::new(false),
            load_started: Cell::new(None),
            login_busy: Cell::new(false),
            deferred: RefCell::new(VecDeque::new()),
            last_click: Cell::new(None),
            last_key: Cell::new(None),
        }))
    }

    /// Zeile ins Zeitprotokoll `protokoll.log` im Profilordner (nur Adresse ohne Anfrageteil).
    fn trace(&self, text: &str) {
        use std::io::Write;
        let Some(path) = self.0.trace_path.borrow().clone() else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "[+{:>8.3} s] {text}", self.0.started.elapsed().as_secs_f64());
        }
    }

    fn send(&self, m: FromWorker) {
        let _ = self.0.out.send(&m);
    }

    fn page(&self) -> Option<Rc<Page>> {
        self.0.page.borrow().clone()
    }

    /// Verarbeitet eine Nachricht; `false` beendet den Worker.
    fn handle(&self, m: ToWorker) -> bool {
        match m {
            ToWorker::Shutdown => {
                // Erst die Cookies sichern (läuft über die Hauptschleife), dann beenden. Der Aufpasser im Kern wartet
                // eine halbe Sekunde; regelmäßig gesichert wird ohnehin (alle 30 s und nach jedem Laden).
                if !self.0.closing.replace(true) {
                    self.save_cookies();
                    glib::timeout_add_local_once(Duration::from_millis(300), gtk::main_quit);
                }
            }
            ToWorker::Ping => self.send(FromWorker::Pong),
            ToWorker::Credentials(c) => {
                *self.0.creds.borrow_mut() = Some(c);
                if self.0.inject_pending.get() {
                    self.inject();
                }
            }
            ToWorker::Connect(r) => {
                if let Err(e) = self.open(r) {
                    self.send(FromWorker::State(SessionState::Failed { reason: e }));
                }
            }
            ToWorker::Answer { question, accept } => {
                if let Some(p) = self.page() {
                    p.tls.answer(question, accept, true);
                }
            }
            ToWorker::AnswerOnce { question } => {
                if let Some(p) = self.page() {
                    p.tls.answer(question, true, false);
                }
            }
            ToWorker::Resize { width, height } => {
                let (w, h) = (width.clamp(64, 8192) as i32, height.clamp(64, 8192) as i32);
                self.0.pending_size.set(Some((w, h, Instant::now() + RESIZE_DEBOUNCE)));
            }
            ToWorker::Input(ev) => self.schedule_input(ev),
            ToWorker::Clipboard(ClipData::Text(t)) => {
                if t.len() <= PASTE_LIMIT {
                    *self.0.offered.borrow_mut() = t;
                }
            }
            ToWorker::Clipboard(ClipData::Files(_)) => {}
            // Terminal-Befehle gelten nur für den SSH-Worker.
            ToWorker::Term(_) => {}
            ToWorker::Custom(bytes) => match serde_json::from_slice::<WebCommand>(&bytes) {
                Ok(c) => self.command(c),
                Err(e) => self.send(FromWorker::Log(format!("Unbekannter Befehl an den Web-Worker: {e}"))),
            },
        }
        true
    }

    /// Dauerhafte Cookies der Sitzung sichern (Startadresse und aktuelle Seite; die Web-Engine kann Cookies nur je
    /// Adresse liefern). Ersetzt den gesicherten Stand, damit eine Abmeldung auch gesichert ist.
    fn save_cookies(&self) {
        let Some((profile, start)) = self.0.session.borrow().clone() else { return };
        let Some(view) = self.0.page.borrow().as_ref().map(|p| p.view.clone()) else { return };
        let Some(cm) = view.context().and_then(|c| c.website_data_manager()).and_then(|m| m.cookie_manager()) else { return };
        let mut uris = vec![start];
        if let Some(u) = view.uri().map(|u| u.to_string()).filter(|u| u.starts_with("http")) {
            if !uris.contains(&u) {
                uris.push(u);
            }
        }
        let all: Rc<RefCell<Vec<rj_web::cookies::StoredCookie>>> = Rc::new(RefCell::new(Vec::new()));
        let left = Rc::new(Cell::new(uris.len()));
        for u in uris {
            let (all, left, profile) = (all.clone(), left.clone(), profile.clone());
            cm.cookies(&u, None::<&gtk::gio::Cancellable>, move |r| {
                if let Ok(list) = r {
                    all.borrow_mut().extend(stored(list));
                }
                left.set(left.get() - 1);
                if left.get() == 0 {
                    let _ = rj_web::cookies::save(&profile, &all.borrow());
                }
            });
        }
    }

    fn open(&self, r: ConnectRequest) -> Result<(), String> {
        let opts: WebOptions = if r.options_json.trim().is_empty() { WebOptions::default() } else { serde_json::from_str(&r.options_json).map_err(|e| format!("Optionen: {e}"))? };
        let url = start_url(&opts, &r.host, r.port).map_err(|e| e.to_string())?;
        if !url.https && !opts.allow_http {
            self.send(FromWorker::Notice("Achtung: unverschlüsselte Verbindung (HTTP).".into()));
        }
        let base = rj_core::config::data_dir().ok_or("kein Datenverzeichnis")?;
        let key = opts.profile.clone().unwrap_or_else(|| format!("{}-{}", url.host, url.port));
        let profile = profile_dir(&base, &key);
        rj_web::AcceptedCerts::begin(&opts.trust);
        std::fs::create_dir_all(&profile).map_err(|e| format!("Profil: {e}"))?;
        // Zuletzt benutzt festhalten und den Zwischenspeicher auf die eingestellte Grenze bringen.
        rj_web::cache::touch(&profile);
        rj_web::cache::trim(&profile, rj_web::cache::settings().limit_mb);
        let trace = profile.join("protokoll.log");
        // Das Protokoll ist nur für die letzten Sitzungen gedacht.
        if std::fs::metadata(&trace).is_ok_and(|m| m.len() > 200_000) {
            let _ = std::fs::remove_file(&trace);
        }
        *self.0.trace_path.borrow_mut() = Some(trace);
        self.trace(&format!("—— Sitzung geöffnet: {} ——", url.host));
        *self.0.flow.borrow_mut() = LoginFlow::new(opts.login.clone());
        self.0.ignore_cert.set(opts.ignore_certificate);
        if let Some(old) = self.0.page.borrow_mut().take() {
            // SAFETY: das alte Fenster wird nicht mehr verwendet.
            unsafe { old.window.destroy() };
        }
        *self.0.frame.borrow_mut() = Frame::default();
        self.send(FromWorker::State(SessionState::Connecting));

        let view = new_view();
        let window = gtk::OffscreenWindow::new();
        let (w, h) = (r.width.clamp(64, 8192) as i32, r.height.clamp(64, 8192) as i32);
        view.set_size_request(w, h);
        window.set_default_size(w, h);
        window.add(&view);
        let mut tls = tls::Pending::default();
        tls.attach(&view, self.0.out.clone(), opts.ignore_certificate);
        self.connect_signals(&window, &view);
        window.show_all();
        view.set_can_focus(true);
        view.grab_focus();
        let page = Rc::new(Page { window, view: view.clone(), tls });
        *self.0.page.borrow_mut() = Some(page);
        self.focus(true);
        *self.0.session.borrow_mut() = Some((profile.clone(), url.url.clone()));
        // Gesicherte Cookies einspielen, erst danach laden (sonst ginge die erste Anfrage ohne Anmeldung hinaus).
        let start = url.url.clone();
        let v2 = view.clone();
        restore_cookies(&view, &profile, move || v2.load_uri(&start));
        self.send(FromWorker::State(SessionState::Connected));
        self.send(FromWorker::Log(format!("Web-Sitzung geöffnet: {}", url.host)));
        Ok(())
    }

    fn connect_signals(&self, window: &gtk::OffscreenWindow, view: &WebView) {
        let me = self.clone();
        window.connect_damage_event(move |_, ev| {
            let a = ev.area();
            me.0.frame.borrow_mut().damage.add(a.x(), a.y(), a.width(), a.height());
            false
        });
        let me = self.clone();
        view.connect_load_changed(move |v, ev| {
            // Beim Ladebeginn der lokalen Hinweisseite kann noch die vorige Adresse
            // sichtbar sein. Erst ein übernommenes Web-Dokument ersetzt das Ziel.
            if ev == LoadEvent::Committed && v.uri().is_some_and(|uri| uri.starts_with("http")) {
                if let Some(page) = me.page().filter(|page| page.view == *v) {
                    page.tls.rejected.clear();
                }
            }
            if ev == LoadEvent::Started {
                *me.0.last_error.borrow_mut() = None;
                me.0.load_started.set(Some(Instant::now()));
            }
            let shown = v.uri().map(|u| trace_uri(&u)).unwrap_or_default();
            let name = match ev {
                LoadEvent::Started => "Ladebeginn",
                LoadEvent::Redirected => "Weiterleitung",
                LoadEvent::Committed => "Antwort beginnt",
                _ => "Ladeende",
            };
            let dur = if ev == LoadEvent::Finished { me.0.load_started.get().map(|t| format!(" nach {} ms", t.elapsed().as_millis())).unwrap_or_default() } else { String::new() };
            me.trace(&format!("{name}{dur}: {shown}"));
            me.status(v);
            if ev == LoadEvent::Finished {
                me.save_cookies();
                let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
                let action = me.0.flow.borrow_mut().page_loaded(&uri);
                match action {
                    FlowAction::InjectLogin => me.inject(),
                    FlowAction::Notice(n) => me.send(FromWorker::Notice(n)),
                    FlowAction::CheckRejected => me.check_rejected(),
                    FlowAction::None => {}
                    other => me.drive(other),
                }
            }
        });
        let me = self.clone();
        view.connect_load_failed(move |v, _, uri, err| {
            // Abbruch durch eine neue Navigation ist kein Fehler.
            if !err.matches(webkit2gtk::NetworkError::Cancelled) {
                let host = check_url(uri).map(|u| u.host).unwrap_or_default();
                me.trace(&format!("Laden fehlgeschlagen: {host}: {}", err.message()));
                *me.0.last_error.borrow_mut() = Some(format!("{host}: {}", err.message()));
                me.status(v);
            }
            false
        });
        let me = self.clone();
        view.connect_title_notify(move |v| me.status(v));
        let me = self.clone();
        view.connect_estimated_load_progress_notify(move |v| me.status(v));
        // Neue Fenster (target=_blank, window.open) im selben Tab öffnen.
        view.connect_create(|v, action| {
            if let Some(u) = action.clone().request().and_then(|r| webkit2gtk::URIRequestExt::uri(&r)) {
                v.load_uri(&u);
            }
            None
        });
        view.connect_enter_fullscreen(|_| true);
        // Hinweisfenster (Tooltips) würden als eigene Fenster erscheinen.
        view.connect_query_tooltip(|v, _, _, _, _| {
            v.stop_signal_emission_by_name("query-tooltip");
            false
        });
        let me = self.clone();
        view.connect_context_menu(move |v, _menu, ev, hit| {
            let (x, y) = ev.coords().unwrap_or_default();
            let items = context_menu(v.can_go_back(), v.can_go_forward(), hit.context_is_editable(), hit.context_is_selection(), !me.0.offered.borrow().is_empty());
            me.send(FromWorker::Custom(WebEvent::Menu { id: 0, kind: "context".into(), x: x as i32, y: y as i32, items }.to_bytes()));
            true
        });
        let me = self.clone();
        view.connect_show_option_menu(move |_, menu, _, rect| {
            let id = me.0.next_menu.get();
            me.0.next_menu.set(id.wrapping_add(1).max(1));
            let mut items = Vec::new();
            for i in 0..webkit2gtk::OptionMenuExt::n_items(menu) {
                if let Some(mut it) = webkit2gtk::OptionMenuExt::item(menu, i) {
                    let label = it.label().map(|l| rj_core::charset::mark_visible(&l, false).into_owned()).unwrap_or_default();
                    items.push(MenuEntry { action: String::new(), label, enabled: it.is_enabled() && !it.is_group_label(), selected: it.is_selected() });
                }
            }
            me.0.menus.borrow_mut().insert(id, menu.clone());
            me.send(FromWorker::Custom(WebEvent::Menu { id, kind: "option".into(), x: rect.x(), y: rect.y() + rect.height(), items }.to_bytes()));
            true
        });
    }

    fn status(&self, v: &WebView) {
        let ev = WebEvent::Status {
            title: v.title().map(|t| rj_core::charset::mark_visible(&t, false).into_owned()).unwrap_or_default(),
            uri: v.uri().map(|u| u.to_string()).unwrap_or_default(),
            loading: v.is_loading(),
            progress: (v.estimated_load_progress() * 100.0).round().clamp(0.0, 100.0) as u8,
            error: self.0.last_error.borrow().clone(),
            back: v.can_go_back(),
            forward: v.can_go_forward(),
        };
        self.send(FromWorker::Custom(ev.to_bytes()));
    }

    /// Kopiert den geänderten Bereich in den geteilten Speicher.
    fn tick(&self) {
        let Some(page) = self.page() else { return };
        if let Some((w, h, at)) = self.0.pending_size.get() {
            if Instant::now() >= at {
                self.0.pending_size.set(None);
                page.view.set_size_request(w, h);
                page.window.set_default_size(w, h);
                page.window.resize(w, h);
                page.window.queue_resize();
            }
        }
        let (w, h) = (page.view.allocated_width(), page.view.allocated_height());
        if w < 1 || h < 1 {
            return;
        }
        let mut f = self.0.frame.borrow_mut();
        let size_changed = f.fb.as_ref().is_none_or(|b| b.width != w as u32 || b.height != h as u32);
        if size_changed {
            match FrameBufferWriter::create(w as u32, h as u32) {
                Ok(b) => match rj_ipc::fdpass::share(&b) {
                    Ok(handle) => {
                        self.send(FromWorker::SharedFrame { handle, width: w as u32, height: h as u32 });
                        f.fb = Some(b);
                        f.scratch = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok();
                        f.damage.add(0, 0, w, h);
                    }
                    Err(e) => {
                        self.send(FromWorker::Log(format!("Bildspeicher nicht übergebbar: {e}")));
                        return;
                    }
                },
                Err(e) => {
                    self.send(FromWorker::Log(format!("Bildspeicher nicht anlegbar: {e}")));
                    return;
                }
            }
        }
        let Some((x, y, dw, dh)) = f.damage.take(w, h) else { return };
        let Some(src) = page.window.surface() else { return };
        let Frame { fb, scratch, serial, first, .. } = &mut *f;
        let (Some(fb), Some(scratch)) = (fb.as_mut(), scratch.as_mut()) else { return };
        {
            let Ok(cr) = cairo::Context::new(&*scratch) else { return };
            cr.rectangle(x as f64, y as f64, dw as f64, dh as f64);
            cr.clip();
            // Deckender Hintergrund, dann die Seite darüber (Alpha immer 255).
            cr.set_source_rgb(1.0, 1.0, 1.0);
            let _ = cr.paint();
            if cr.set_source_surface(&src, 0.0, 0.0).is_ok() {
                let _ = cr.paint();
            }
        }
        scratch.flush();
        let stride = scratch.stride() as usize;
        let Ok(data) = scratch.data() else { return };
        let start = y as usize * stride + x as usize * 4;
        fb.blit(x as u32, y as u32, dw as u32, dh as u32, &data[start..], stride);
        *serial += 1;
        self.send(FromWorker::Frame(FrameUpdate { width: w as u32, height: h as u32, x: x as u32, y: y as u32, w: dw as u32, h: dh as u32, serial: *serial }));
        if !*first {
            *first = true;
            self.send(FromWorker::Log(format!("Erstes Bild nach {} ms", self.0.started.elapsed().as_millis())));
        }
    }

    fn command(&self, c: WebCommand) {
        let Some(page) = self.page() else { return };
        let v = &page.view;
        if let WebCommand::Nav { action } = &c {
            if let Some(uri) = page.tls.rejected.retry(*action) {
                return v.load_uri(&uri);
            }
        }
        match c {
            WebCommand::Nav { action } => match action {
                NavAction::Back => v.go_back(),
                NavAction::Forward => v.go_forward(),
                NavAction::Reload => v.reload(),
                NavAction::Stop => v.stop_loading(),
            },
            WebCommand::Detect => {
                let me = self.clone();
                v.evaluate_javascript(rj_web::DETECT_SCRIPT, None, None, None::<&gtk::gio::Cancellable>, move |r| {
                    let text = match r {
                        Ok(v) => v.to_str().to_string(),
                        Err(_) => String::new(),
                    };
                    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    let list = |k: &str| -> Vec<rj_web::FieldCandidate> { parsed.get(k).and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default() };
                    me.send(FromWorker::Custom(WebEvent::Fields { users: list("users"), passwords: list("passwords"), submits: list("submits") }.to_bytes()));
                });
            }
            WebCommand::Find { text, backwards, restart } => {
                let me = self.clone();
                v.evaluate_javascript(&rj_web::find_script(&text, backwards, restart), None, None, None::<&gtk::gio::Cancellable>, move |r| {
                    let found = r.map(|v| v.to_str().as_str() == "1").unwrap_or(false);
                    me.send(FromWorker::Custom(WebEvent::Found { found }.to_bytes()));
                });
            }
            WebCommand::Focus { on } => self.focus(on),
            // Einbetten, Bereich, Sichtbarkeit und Tastenliste gibt es nur unter Windows (WebView2 als Kindfenster).
            WebCommand::Embed { .. } | WebCommand::Bounds { .. } | WebCommand::Visible { .. } | WebCommand::Keys { .. } => {}
            WebCommand::Edit { action } => self.schedule_edit(action),
            WebCommand::Menu { id, index, action } => {
                if id == 0 {
                    let edit = match action.as_deref() {
                        Some("back") => return self.command(WebCommand::Nav { action: NavAction::Back }),
                        Some("forward") => return self.command(WebCommand::Nav { action: NavAction::Forward }),
                        Some("reload") => return self.command(WebCommand::Nav { action: NavAction::Reload }),
                        Some("copy") => EditAction::Copy,
                        Some("cut") => EditAction::Cut,
                        Some("paste") => EditAction::Paste,
                        Some("select_all") => EditAction::SelectAll,
                        _ => return,
                    };
                    self.schedule_edit(edit);
                } else if let Some(menu) = self.0.menus.borrow_mut().remove(&id) {
                    if let Some(i) = index {
                        webkit2gtk::OptionMenuExt::activate_item(&menu, i);
                    }
                    webkit2gtk::OptionMenuExt::close(&menu);
                }
            }
        }
    }

    /// Kopieren und Ausschneiden laufen über ein Skript in einer eigenen Welt
    /// und die Zwischenablage-Schicht des Hauptprogramms, Einfügen über den
    /// dort angebotenen Text; die Zwischenablage des Systems bleibt unberührt.
    fn edit(&self, action: EditAction) {
        let Some(page) = self.page() else { return };
        let v = page.view.clone();
        match action {
            EditAction::SelectAll => v.execute_editing_command("SelectAll"),
            EditAction::Paste => {
                let text = self.0.offered.borrow().clone();
                if !text.is_empty() {
                    v.execute_editing_command_with_argument("InsertText", &text);
                }
            }
            EditAction::Copy | EditAction::Cut => {
                let me = self.clone();
                let v2 = v.clone();
                v.evaluate_javascript(SELECTION_SCRIPT, Some("remotejoe"), None, None::<&gtk::gio::Cancellable>, move |r| {
                    let text = match r {
                        Ok(val) => val.to_str().to_string(),
                        Err(e) => {
                            me.send(FromWorker::Log(format!("Markierung nicht lesbar: {}", e.message())));
                            String::new()
                        }
                    };
                    if text.is_empty() {
                        return;
                    }
                    me.send(FromWorker::Clipboard(ClipData::Text(text)));
                    if action == EditAction::Cut {
                        v2.execute_editing_command("Delete");
                    }
                });
            }
        }
    }

    fn schedule_input(&self, ev: InputEvent) {
        let now = Instant::now();
        let at = match &ev {
            InputEvent::Key { .. } | InputEvent::Text(_) => {
                self.0.last_key.set(Some(now));
                self.0.last_click.get().map(|t| t + KEY_AFTER_CLICK).filter(|t| *t > now)
            }
            InputEvent::MouseButton { .. } => {
                self.0.last_click.set(Some(now));
                None
            }
            _ => None,
        };
        self.defer(at, Deferred::Input(ev));
    }

    fn schedule_edit(&self, a: EditAction) {
        let at = self.0.last_key.get().map(|t| t + EDIT_AFTER_KEY);
        self.defer(at, Deferred::Edit(a));
    }

    /// Reiht ein; ohne Wartezeit und leere Warteschlange: sofort ausführen.
    fn defer(&self, at: Option<Instant>, d: Deferred) {
        let now = Instant::now();
        let at = at.unwrap_or(now);
        if at <= now && self.0.deferred.borrow().is_empty() {
            return self.run_deferred(d);
        }
        let mut q = self.0.deferred.borrow_mut();
        // Die Reihenfolge bleibt erhalten: nie vor einem früher eingereihten Ereignis.
        let at = q.back().map(|(t, _)| (*t).max(at)).unwrap_or(at);
        q.push_back((at, d));
    }

    fn drain(&self) {
        loop {
            let next = {
                let mut q = self.0.deferred.borrow_mut();
                match q.front() {
                    Some((t, _)) if *t <= Instant::now() => q.pop_front().map(|(_, d)| d),
                    _ => None,
                }
            };
            match next {
                Some(d) => self.run_deferred(d),
                None => return,
            }
        }
    }

    fn run_deferred(&self, d: Deferred) {
        match d {
            Deferred::Input(ev) => self.input(ev),
            Deferred::Edit(a) => self.edit(a),
        }
    }

    fn input(&self, ev: InputEvent) {
        let Some(page) = self.page() else { return };
        match ev {
            InputEvent::MouseMove { x, y } => {
                self.0.pointer.set((x as f64, y as f64));
                events::motion(&page.view, x as f64, y as f64, self.state());
            }
            InputEvent::MouseButton { x, y, button, down } => {
                let (x, y) = (x as f64, y as f64);
                self.0.pointer.set((x, y));
                let n = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                    MouseButton::WheelUp => return events::scroll(&page.view, x, y, gdk::ScrollDirection::Up, self.state()),
                    MouseButton::WheelDown => return events::scroll(&page.view, x, y, gdk::ScrollDirection::Down, self.state()),
                };
                let mask = button_mask(n);
                let state = self.state();
                if down {
                    self.0.buttons.set(self.0.buttons.get() | mask);
                } else {
                    self.0.buttons.set(self.0.buttons.get() & !mask);
                }
                events::button(&page.view, x, y, n, down, state);
            }
            InputEvent::Key { keysym, down } => {
                let mut m = self.0.mods.get();
                let is_mod = m.update(keysym, down);
                if !is_mod && down {
                    if let Some(a) = m.shortcut(keysym) {
                        self.0.mods.set(m);
                        return self.schedule_edit(a);
                    }
                }
                let state = self.state();
                self.0.mods.set(m);
                events::key(&page.window, keysym, down, state, is_mod);
            }
            InputEvent::Text(t) => {
                let state = self.state();
                for c in t.chars() {
                    // SAFETY: reine Umrechnung ohne Zeiger.
                    let keyval = unsafe { gdk::ffi::gdk_unicode_to_keyval(c as u32) };
                    events::key(&page.window, keyval, true, state, false);
                    events::key(&page.window, keyval, false, state, false);
                }
            }
            InputEvent::Bytes(_) | InputEvent::Scancodes(_) => {}
        }
    }

    fn state(&self) -> gdk::ModifierType {
        let m = self.0.mods.get();
        let mut s = gdk::ModifierType::from_bits_truncate(self.0.buttons.get());
        if m.shift {
            s |= gdk::ModifierType::SHIFT_MASK;
        }
        if m.ctrl {
            s |= gdk::ModifierType::CONTROL_MASK;
        }
        if m.alt {
            s |= gdk::ModifierType::MOD1_MASK;
        }
        s
    }

    fn focus(&self, on: bool) {
        if let Some(p) = self.page() {
            if on {
                p.view.grab_focus();
            }
            events::focus(&p.window, on);
        }
    }

    fn inject(&self) {
        if self.page().is_none() {
            self.0.inject_pending.set(true);
            return;
        };
        let creds = self.0.creds.borrow().clone();
        let Some(c) = creds else {
            self.0.inject_pending.set(true);
            return;
        };
        self.0.inject_pending.set(false);
        // Ohne Zugangsdaten gibt es nichts einzutragen (z. B. beim Erkennen der Felder).
        if c.username.is_empty() && c.password.0.is_empty() {
            return;
        }
        let Some(login) = self.0.flow.borrow().login().cloned() else { return };
        if self.0.login_busy.replace(true) {
            self.trace("Anmeldeskript läuft bereits: zweiter Lauf übersprungen");
            return;
        }
        // Anmeldung wie von Hand (Schritte mit echter Eingabe); eigenes Skript: alter Weg.
        let first = self.0.flow.borrow_mut().begin();
        match first {
            FlowAction::InjectLogin => self.legacy_login(&login),
            other => {
                self.trace("Anmeldung in Schritten gestartet");
                self.drive(other);
            }
        }
    }

    /// Benutzername (mit Domäne) und Kennwort der Sitzung.
    fn login_strings(&self) -> Option<(String, Zeroizing<String>)> {
        let c = self.0.creds.borrow().clone()?;
        let user = match &c.domain {
            Some(d) if !d.is_empty() && !c.username.contains('@') && !c.username.contains('\\') => format!("{d}\\{}", c.username),
            _ => c.username.clone(),
        };
        let pw = Zeroizing::new(String::from_utf8_lossy(&c.password.0).to_string());
        Some((user, pw))
    }

    /// Nächste Aktion der Anmeldung ausführen.
    fn drive(&self, action: FlowAction) {
        match action {
            FlowAction::InjectLogin => {
                let Some(login) = self.0.flow.borrow().login().cloned() else { return self.0.login_busy.set(false) };
                self.send(FromWorker::Notice("Eingabe wie von Hand kam auf dieser Seite nicht an; es wird der bisherige Weg versucht.".into()));
                self.legacy_login(&login);
            }
            FlowAction::Script(step) => self.run_step(step, 0),
            FlowAction::Type(Field::User, _) => {
                let Some((user, _)) = self.login_strings() else { return self.0.login_busy.set(false) };
                self.type_text(&Zeroizing::new(user));
                self.after_input(&action);
            }
            FlowAction::Type(Field::Password, _) => {
                let Some(page) = self.page() else { return self.0.login_busy.set(false) };
                let Some(login) = self.0.flow.borrow().login().cloned() else { return self.0.login_busy.set(false) };
                let Some((_, pw)) = self.login_strings() else { return self.0.login_busy.set(false) };
                let args = glib::VariantDict::new(None);
                args.insert("secret", pw.as_str());
                let me = self.clone();
                page.view.call_async_javascript_function(
                    &password_insert_body(&login), Some(&args.end()), Some("remotejoe-login"), None, None::<&gtk::gio::Cancellable>,
                    move |result| {
                        if result.is_ok_and(|v| v.is_boolean() && v.to_boolean()) {
                            me.after_input(&action);
                        } else {
                            me.0.login_busy.set(false);
                            me.send(FromWorker::Notice("Automatische Anmeldung abgebrochen: Kennwortfeld nicht sicher erkannt.".into()));
                        }
                    },
                );
            }
            FlowAction::PressEnter => {
                if let Some(page) = self.page() {
                    self.focus(true);
                    let state = self.state();
                    events::key(&page.window, 0xff0d, true, state, false);
                    events::key(&page.window, 0xff0d, false, state, false);
                }
                let next = self.0.flow.borrow_mut().typed(&action);
                self.drive(next);
            }
            FlowAction::Notice(n) => {
                self.0.login_busy.set(false);
                self.send(FromWorker::Notice(n));
            }
            FlowAction::CheckRejected => {
                self.0.login_busy.set(false);
                self.check_rejected();
            }
            FlowAction::None => self.0.login_busy.set(false),
        }
    }

    fn after_input(&self, action: &FlowAction) {
        let next = self.0.flow.borrow_mut().typed(action);
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(150), move || me.drive(next));
    }

    /// Text als echte Tastenanschläge in das fokussierte Feld.
    fn type_text(&self, text: &str) {
        let Some(page) = self.page() else { return };
        // Tasten erreichen die Seite nur, wenn die Ansicht den Fokus hat (auch im Hintergrund-Tab).
        self.focus(true);
        let state = self.state();
        for c in text.chars() {
            // SAFETY: reine Umrechnung ohne Zeiger.
            let keyval = unsafe { gdk::ffi::gdk_unicode_to_keyval(c as u32) };
            events::key(&page.window, keyval, true, state, false);
            events::key(&page.window, keyval, false, state, false);
        }
    }

    /// Schritt-Skript ausführen; „noch nicht so weit“ wird wiederholt (`step_retry`).
    fn run_step(&self, step: Step, tries: u32) {
        let Some(page) = self.page() else { return self.0.login_busy.set(false) };
        let Some(login) = self.0.flow.borrow().login().cloned() else { return self.0.login_busy.set(false) };
        let (ulen, plen) = self.login_strings().map(|(u, p)| (u.chars().count(), p.chars().count())).unwrap_or((0, 0));
        let script = step_script(&login, step, ulen, plen);
        // Die Ansicht braucht den Tastaturfokus, bevor die Seite ein Feld fokussiert.
        if matches!(step, Step::FocusUser | Step::FocusPassword | Step::FocusForEnter) {
            self.focus(true);
        }
        let me = self.clone();
        page.view.evaluate_javascript(&script, None, None, None::<&gtk::gio::Cancellable>, move |r| {
            let text = match r {
                Ok(v) => v.to_str().to_string(),
                Err(e) => e.message().to_string(),
            };
            if let Some((every, max)) = step_retry(&text) {
                if tries < max {
                    glib::timeout_add_local_once(every, move || me.run_step(step, tries + 1));
                    return;
                }
            }
            me.trace(&format!("Schritt {step:?} nach {tries} Wiederholungen: {}", text.chars().take(80).collect::<String>()));
            let next = me.0.flow.borrow_mut().step_result(step, &text);
                if let Some(n) = me.0.flow.borrow_mut().take_note() {
                    me.send(FromWorker::Notice(n));
                }
            me.drive(next);
        });
    }

    /// Bisheriger Weg: Werte per Skript eintragen (eigene Skripte, Rückfall).
    fn legacy_login(&self, login: &FormLogin) {
        let Some((user, pw)) = self.login_strings() else { return self.0.login_busy.set(false) };
        let pw = Secret::from_bytes(pw.as_bytes().to_vec());
        match login_script(login, &user, &pw) {
            Ok(script) => {
                self.trace("Anmeldeskript gestartet");
                self.run_login(script, 0)
            }
            Err(e) => {
                self.0.login_busy.set(false);
                self.send(FromWorker::Notice(e.to_string()))
            }
        }
    }

    /// Zwei Sekunden nach dem Laden prüfen, ob nach dem Abschicken wieder ein Kennwortfeld da ist.
    fn check_rejected(&self) {
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            let Some(page) = me.page() else { return };
            let me2 = me.clone();
            page.view.evaluate_javascript(&presence_script(), None, None, None::<&gtk::gio::Cancellable>, move |r| {
                let text = r.map(|v| v.to_str().to_string()).unwrap_or_default();
                me2.trace(&format!("Prüfung nach dem Abschicken: {text}"));
                let action = me2.0.flow.borrow_mut().rejected_check(&text);
                match action {
                    FlowAction::Notice(n) => me2.send(FromWorker::Notice(n)),
                    // Hinweis steht noch: später erneut nachsehen (Anmeldung von Hand?).
                    FlowAction::CheckRejected => me2.check_rejected(),
                    _ => {}
                }
            });
        });
    }

    /// Führt das Anmeldeskript aus. Seiten, die ihr Formular erst nach dem Laden aufbauen, brauchen
    /// Zeit: Wird kein Kennwortfeld gefunden, wird alle 500 ms erneut gesucht, höchstens 10 Sekunden.
    fn run_login(&self, script: zeroize::Zeroizing<String>, tries: u32) {
        let Some(page) = self.page() else {
            self.0.login_busy.set(false);
            return;
        };
        let me = self.clone();
        let again = script.clone();
        page.view.evaluate_javascript(&script, None, None, None::<&gtk::gio::Cancellable>, move |r| {
            let text = match r {
                Ok(v) => v.to_str().to_string(),
                Err(e) => e.message().to_string(),
            };
            if text.trim_matches('"') == RESULT_NO_PASSWORD_FIELD && tries < LOGIN_RETRIES {
                glib::timeout_add_local_once(LOGIN_RETRY_EVERY, move || me.run_login(again, tries + 1));
                return;
            }
            me.0.login_busy.set(false);
            // Ergebnisse sind feste Kennungen (rj:…) oder Meldungen ohne Eingabewerte.
            me.trace(&format!("Anmeldeskript nach {} Wiederholungen: {}", tries, text.chars().take(80).collect::<String>()));
            let action = me.0.flow.borrow_mut().script_result(&text);
            if let FlowAction::Notice(n) = action {
                me.send(FromWorker::Notice(n));
            }
        });
    }
}

/// Adresse für das Protokoll: ohne Anfrageteil und Anker (können Kennungen enthalten).
fn trace_uri(u: &str) -> String {
    u.split(['?', '#']).next().unwrap_or("").to_string()
}

fn button_mask(n: u32) -> u32 {
    match n {
        1 => gdk::ModifierType::BUTTON1_MASK.bits(),
        2 => gdk::ModifierType::BUTTON2_MASK.bits(),
        _ => gdk::ModifierType::BUTTON3_MASK.bits(),
    }
}

/// Gesicherte Cookies des Profils in die Web-Engine einspielen, danach `then` aufrufen (spätestens nach 2 s).
fn restore_cookies(view: &WebView, profile: &Path, then: impl FnOnce() + 'static) {
    let stored = rj_web::cookies::load(profile);
    let then: Rc<RefCell<Option<Box<dyn FnOnce()>>>> = Rc::new(RefCell::new(Some(Box::new(then))));
    let fire = {
        let then = then.clone();
        move || {
            if let Some(f) = then.borrow_mut().take() {
                f();
            }
        }
    };
    let cm = view.context().and_then(|c| c.website_data_manager()).and_then(|m| m.cookie_manager());
    let Some(cm) = cm.filter(|_| !stored.is_empty()) else {
        fire();
        return;
    };
    let left = Rc::new(Cell::new(stored.len()));
    for c in stored {
        let mut ck = soup::Cookie::new(&c.name, &c.value, &c.domain, &c.path, -1);
        if let Ok(t) = glib::DateTime::from_unix_utc(c.expires) {
            ck.set_expires(&t);
        }
        ck.set_secure(c.secure);
        ck.set_http_only(c.http_only);
        ck.set_same_site_policy(match c.same_site.as_str() {
            "strict" => soup::SameSitePolicy::Strict,
            "none" => soup::SameSitePolicy::None,
            _ => soup::SameSitePolicy::Lax,
        });
        let (left, fire) = (left.clone(), fire.clone());
        cm.add_cookie(&mut ck, None::<&gtk::gio::Cancellable>, move |_| {
            left.set(left.get() - 1);
            if left.get() == 0 {
                fire();
            }
        });
    }
    glib::timeout_add_local_once(Duration::from_secs(2), fire);
}

/// Dauerhafte Cookies einer Liste der Web-Engine in das Format von remotejoe.
fn stored(list: Vec<soup::Cookie>) -> Vec<rj_web::cookies::StoredCookie> {
    list.into_iter()
        .filter_map(|mut c| {
            let expires = c.expires()?.to_unix();
            Some(rj_web::cookies::StoredCookie {
                name: c.name()?.to_string(),
                value: c.value().map(|v| v.to_string()).unwrap_or_default(),
                domain: c.domain()?.to_string(),
                path: c.path().map(|v| v.to_string()).unwrap_or_else(|| "/".into()),
                expires,
                secure: c.is_secure(),
                http_only: c.is_http_only(),
                same_site: match c.same_site_policy() {
                    soup::SameSitePolicy::Strict => "strict",
                    soup::SameSitePolicy::None => "none",
                    _ => "lax",
                }
                .into(),
            })
        })
        .collect()
}

/// Neue WebView mit flüchtigem Profil der Web-Engine: Lokaler Speicher, Datenbanken und Zwischenspeicher der Seite
/// liegen nur im Arbeitsspeicher. WebKitGTK leert sonst das Schreibprotokoll seines lokalen Speichers nie, und eine
/// Seite, die ständig schreibt, füllt die Platte (gemessen: über 1 GB pro Stunde). Cookies sichert remotejoe selbst
/// ([`rj_web::cookies`]), angenommene Zertifikate kommen aus der Schlüsseldatenbank.
fn new_view() -> WebView {
    let manager = WebsiteDataManager::new_ephemeral();
    let ctx = WebContext::with_website_data_manager(&manager);
    ctx.set_automation_allowed(false);
    let view = WebView::with_context(&ctx);
    if let Some(s) = WebViewExt::settings(&view) {
        // Ohne Compositing zeichnet WebKit in das Fenster ohne Bildschirm.
        s.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        s.set_enable_developer_extras(false);
        s.set_javascript_can_open_windows_automatically(false);
    }
    view
}

/// Synthetische GDK-Ereignisse für die WebView im Fenster ohne Bildschirm.
mod events {
    use std::sync::OnceLock;
    use std::time::Instant;

    use gtk::gdk;
    use gtk::glib::translate::{IntoGlib, ToGlibPtr};
    use gtk::prelude::*;

    fn now() -> u32 {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u32 + 1
    }

    fn device(w: &impl IsA<gtk::Widget>, pointer: bool) -> Option<gdk::Device> {
        let seat = w.display().default_seat()?;
        if pointer {
            seat.pointer()
        } else {
            seat.keyboard()
        }
    }

    /// Übergibt das Ereignis an GTK und gibt es frei.
    ///
    /// # Safety
    /// `ev` muss ein mit `gdk_event_new` angelegtes, vollständig gefülltes Ereignis sein.
    unsafe fn dispatch(ev: *mut gdk::ffi::GdkEvent, dev: Option<gdk::Device>) {
        if let Some(d) = dev {
            gdk::ffi::gdk_event_set_device(ev, d.to_glib_none().0);
            gdk::ffi::gdk_event_set_source_device(ev, d.to_glib_none().0);
        }
        // Das Fenster ohne Bildschirm hat kein X-Fenster; Abfragen von GTK, die
        // sich darauf beziehen, dürfen den Worker nicht beenden.
        gdk::ffi::gdk_error_trap_push();
        gtk::ffi::gtk_main_do_event(ev);
        gdk::ffi::gdk_error_trap_pop_ignored();
        gdk::ffi::gdk_event_free(ev);
    }

    pub fn motion(view: &webkit2gtk::WebView, x: f64, y: f64, state: gdk::ModifierType) {
        let Some(win) = view.window() else { return };
        // SAFETY: Felder eines frisch angelegten Bewegungsereignisses; das Fenster
        // erhält eine eigene Referenz, die gdk_event_free wieder abgibt.
        unsafe {
            let ev = gdk::ffi::gdk_event_new(gdk::ffi::GDK_MOTION_NOTIFY);
            let m = &mut *(ev as *mut gdk::ffi::GdkEventMotion);
            m.window = win.to_glib_full();
            m.time = now();
            m.x = x;
            m.y = y;
            m.x_root = x;
            m.y_root = y;
            m.state = state.into_glib();
            dispatch(ev, device(view, true));
        }
    }

    pub fn button(view: &webkit2gtk::WebView, x: f64, y: f64, n: u32, down: bool, state: gdk::ModifierType) {
        let Some(win) = view.window() else { return };
        // SAFETY: wie bei `motion`.
        unsafe {
            let ev = gdk::ffi::gdk_event_new(if down { gdk::ffi::GDK_BUTTON_PRESS } else { gdk::ffi::GDK_BUTTON_RELEASE });
            let b = &mut *(ev as *mut gdk::ffi::GdkEventButton);
            b.window = win.to_glib_full();
            b.time = now();
            b.x = x;
            b.y = y;
            b.x_root = x;
            b.y_root = y;
            b.button = n;
            b.state = state.into_glib();
            dispatch(ev, device(view, true));
        }
    }

    pub fn scroll(view: &webkit2gtk::WebView, x: f64, y: f64, dir: gdk::ScrollDirection, state: gdk::ModifierType) {
        let Some(win) = view.window() else { return };
        // SAFETY: wie bei `motion`.
        unsafe {
            let ev = gdk::ffi::gdk_event_new(gdk::ffi::GDK_SCROLL);
            let s = &mut *(ev as *mut gdk::ffi::GdkEventScroll);
            s.window = win.to_glib_full();
            s.time = now();
            s.x = x;
            s.y = y;
            s.x_root = x;
            s.y_root = y;
            s.direction = dir.into_glib();
            s.state = state.into_glib();
            dispatch(ev, device(view, true));
        }
    }

    pub fn key(window: &gtk::OffscreenWindow, keyval: u32, down: bool, state: gdk::ModifierType, is_modifier: bool) {
        let Some(win) = window.window() else { return };
        let (mut keycode, mut group) = (0u16, 0u8);
        if let Some(km) = gdk::Keymap::for_display(&window.display()) {
            if let Some(k) = km.entries_for_keyval(keyval).first() {
                keycode = k.keycode() as u16;
                group = k.group() as u8;
            }
        }
        // SAFETY: wie bei `motion`; `string` bleibt leer (NULL).
        unsafe {
            let ev = gdk::ffi::gdk_event_new(if down { gdk::ffi::GDK_KEY_PRESS } else { gdk::ffi::GDK_KEY_RELEASE });
            let k = &mut *(ev as *mut gdk::ffi::GdkEventKey);
            k.window = win.to_glib_full();
            k.time = now();
            k.state = state.into_glib();
            k.keyval = keyval;
            k.hardware_keycode = keycode;
            k.group = group;
            k.is_modifier = is_modifier as u32;
            dispatch(ev, device(window, false));
        }
    }

    pub fn focus(window: &gtk::OffscreenWindow, on: bool) {
        let Some(win) = window.window() else { return };
        // SAFETY: wie bei `motion`.
        unsafe {
            let ev = gdk::ffi::gdk_event_new(gdk::ffi::GDK_FOCUS_CHANGE);
            let f = &mut *(ev as *mut gdk::ffi::GdkEventFocus);
            f.window = win.to_glib_full();
            f.send_event = 1;
            f.in_ = on as i16;
            dispatch(ev, device(window, false));
        }
    }
}

mod tls {
    //! Zertifikatsfehler unter WebKitGTK: Rückfrage mit Warnung, angenommene
    //! Fingerabdrücke je Profil.
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use gtk::gio::prelude::*;
    use gtk::{gio, glib};
    use rj_ipc::worker::Sender;
    use rj_ipc::FromWorker;
    use rj_web::{AcceptedCerts, CertDecision};
    use webkit2gtk::{WebContextExt, WebViewExt};

    struct Ask {
        view: webkit2gtk::WebView,
        cert: gio::TlsCertificate,
        host: String,
        /// Schlüssel des Dienstes (Rechner, ggf. mit Port) für die angenommenen Zertifikate.
        key: String,
        uri: String,
    }

    #[derive(Default)]
    pub struct Pending {
        asks: Rc<RefCell<HashMap<u32, Ask>>>,
        pub(super) rejected: crate::RejectedNavigation,
        next: Rc<RefCell<u32>>,
        out: RefCell<Option<Sender>>,
    }

    fn problems(f: gio::TlsCertificateFlags) -> Vec<String> {
        let mut v = Vec::new();
        for (flag, text) in [
            (gio::TlsCertificateFlags::UNKNOWN_CA, "unbekannte Zertifizierungsstelle"),
            (gio::TlsCertificateFlags::BAD_IDENTITY, "Name passt nicht"),
            (gio::TlsCertificateFlags::NOT_ACTIVATED, "noch nicht gültig"),
            (gio::TlsCertificateFlags::EXPIRED, "abgelaufen"),
            (gio::TlsCertificateFlags::REVOKED, "widerrufen"),
            (gio::TlsCertificateFlags::INSECURE, "unsicherer Algorithmus"),
            (gio::TlsCertificateFlags::GENERIC_ERROR, "allgemeiner Fehler"),
        ] {
            if f.contains(flag) {
                v.push(text.to_string());
            }
        }
        if v.is_empty() {
            v.push("ungültig".into());
        }
        v
    }

    fn allow(view: &webkit2gtk::WebView, cert: &gio::TlsCertificate, host: &str, uri: &str) {
        if let Some(ctx) = view.context() {
            ctx.allow_tls_certificate_for_host(cert, host);
        }
        view.load_uri(uri);
    }

    impl Pending {
        pub fn attach(&mut self, wk: &webkit2gtk::WebView, out: Sender, ignore: bool) {
            let asks = self.asks.clone();
            let next = self.next.clone();
            *self.out.borrow_mut() = Some(out.clone());
            wk.connect_load_failed_with_tls_errors(move |view, uri, cert, flags| {
                let host = glib::Uri::parse(uri, glib::UriFlags::NONE).ok().and_then(|u| u.host()).map(|h| h.to_string()).unwrap_or_default();
                // „Zertifikatsprüfung abschalten“ (Option des Ziels): ohne Rückfrage durchlassen.
                if ignore {
                    allow(view, cert, &host, uri);
                    return true;
                }
                let der = cert.certificate().map(|b| b.to_vec()).unwrap_or_default();
                let known = AcceptedCerts::session();
                let key = AcceptedCerts::key_of_url(uri).unwrap_or_else(|| host.clone());
                match known.decide(&key, &der, &problems(flags)) {
                    CertDecision::Valid | CertDecision::Accepted => allow(view, cert, &host, uri),
                    CertDecision::Ask { text, detail, fingerprint, previous } => {
                        let id = {
                            let mut n = next.borrow_mut();
                            *n += 1;
                            *n
                        };
                        asks.borrow_mut().insert(id, Ask { view: view.clone(), cert: cert.clone(), host: host.clone(), key: key.clone(), uri: uri.to_string() });
                        let port = rj_web::check_url(uri).map(|u| u.port).unwrap_or(0);
                        let info = rj_ipc::msg::SecurityInfo { kind: "certificate".into(), host: host.clone(), port, key_type: "X.509".into(), fingerprint, previous };
                        let _ = out.send(&FromWorker::Question { id, text, detail, info });
                        view.load_html("<html><body style='font-family:sans-serif'><h2>Zertifikat nicht vertrauenswürdig</h2><p>Bitte die Rückfrage in remotejoe beantworten.</p></body></html>", None);
                    }
                }
                true
            });
        }

        /// Antwort auf eine Zertifikatsfrage; `remember`: angenommenes Zertifikat merken und dem Hauptprogramm melden
        /// (sonst gilt es nur für diese Verbindung).
        pub fn answer(&self, id: u32, accept: bool, remember: bool) {
            let Some(a) = self.asks.borrow_mut().remove(&id) else { return };
            if !accept {
                self.rejected.reject(a.uri);
                a.view.load_html("<html><body style='font-family:sans-serif'><h2>Verbindung abgelehnt</h2><p>Das Zertifikat wurde nicht angenommen.</p></body></html>", None);
                return;
            }
            if remember {
                let der = a.cert.certificate().map(|b| b.to_vec()).unwrap_or_default();
                let _ = self.out.borrow().as_ref().map(|o| o.send(&FromWorker::Trust(AcceptedCerts::remember(&a.key, &der))));
            }
            allow(&a.view, &a.cert, &a.host, &a.uri);
        }
    }
}

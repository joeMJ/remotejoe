//! macOS: WKWebView in einem randlosen Fenster ohne Bildschirmplatz. Das Bild
//! geht wie unter Linux über den geteilten Speicher an das Hauptfenster
//! (macOS bettet Ansichten fremder Prozesse nicht in eigene Fenster ein).
//! Eingaben aus dem Hauptfenster werden als synthetische `NSEvent` an die
//! WebView gegeben; Auswahllisten und Kontextmenü zeigt das Hauptfenster.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBitmapImageRep, NSColor, NSEvent, NSEventModifierFlags, NSEventType,
    NSGraphicsContext, NSImage, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSDate, NSDictionary, NSError, NSHTTPCookie, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer,
    NSURLAuthenticationChallenge, NSURLCredential, NSURLRequest, NSURLSessionAuthChallengeDisposition, NSURL,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationDelegate, WKSnapshotConfiguration, WKUIDelegate, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
};
use rj_core::Secret;
use rj_ipc::shm::FrameBufferWriter;
use rj_ipc::worker::{Sender, WorkerLink};
use rj_ipc::*;
use rj_web::*;
use zeroize::Zeroizing;

/// Anmeldung: Suche nach dem Kennwortfeld wiederholen (Abstand und Anzahl; zusammen 10 Sekunden).
const LOGIN_RETRY_EVERY: Duration = Duration::from_millis(500);
const LOGIN_RETRIES: u32 = 20;
/// Takt der Bildabzüge (WKWebView meldet keine geänderten Bereiche; verglichen wird das ganze Bild).
const RENDER_TICK: Duration = Duration::from_millis(33);
/// Größenänderungen erst nach dieser Pause übernehmen.
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(120);
/// Reihenfolge der Eingaben wie unter Linux (siehe offscreen.rs).
const KEY_AFTER_CLICK: Duration = Duration::from_millis(60);
const EDIT_AFTER_KEY: Duration = Duration::from_millis(120);
const PASTE_LIMIT: usize = 16 * 1024 * 1024;
/// Doppelklick: höchstens so lange und so weit auseinander.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

fn with_worker(f: impl FnOnce(&Worker)) {
    let w = WORKER.with(|w| w.borrow().clone());
    if let Some(w) = w {
        f(&w);
    }
}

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
    let Some(mtm) = MainThreadMarker::new() else {
        let _ = out.send(&FromWorker::State(SessionState::Failed { reason: "Web-Worker nicht im Hauptfaden gestartet".into() }));
        std::process::exit(3);
    };
    no_substitutions();
    let app = NSApplication::sharedApplication(mtm);
    // Kein Symbol im Dock, keine Menüleiste; Fenster bleiben möglich.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let w = Worker::new(out, mtm);
    WORKER.with(|slot| *slot.borrow_mut() = Some(w.clone()));
    let rx = RefCell::new(rx);
    let poll = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        with_worker(|w| {
            w.drain();
            while let Ok(m) = rx.borrow().try_recv() {
                if !w.handle(m) {
                    std::process::exit(0);
                }
            }
        });
    });
    // SAFETY: Zeitgeber im Hauptfaden; der Block lebt so lange wie der Zeitgeber.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.004, true, &poll) };
    let render = RcBlock::new(|_: std::ptr::NonNull<NSTimer>| with_worker(|w| w.tick()));
    // SAFETY: wie oben.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(RENDER_TICK.as_secs_f64(), true, &render) };
    let cookies = RcBlock::new(|_: std::ptr::NonNull<NSTimer>| with_worker(|w| w.save_cookies()));
    // SAFETY: wie oben.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(30.0, true, &cookies) };
    app.run();
}

/// Fenster ohne Bildschirmplatz und WebView.
struct Page {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    /// Delegierte müssen leben, solange die WebView sie nutzt (sie hält sie nur schwach).
    _delegate: Retained<Delegate>,
}

#[derive(Default)]
struct Frame {
    fb: Option<FrameBufferWriter>,
    /// Letztes übertragenes Bild (BGRA), zum Ermitteln des geänderten Bereichs.
    last: Vec<u8>,
    serial: u64,
    first: bool,
    /// Ein Bildabzug läuft gerade.
    busy: bool,
}

#[derive(Default, Clone, PartialEq)]
struct Status {
    title: String,
    uri: String,
    loading: bool,
    progress: u8,
    back: bool,
    forward: bool,
}

/// Offene Zertifikatsfrage.
struct Ask {
    key: String,
    der: Vec<u8>,
    uri: String,
}

struct Inner {
    mtm: MainThreadMarker,
    out: Sender,
    page: RefCell<Option<Rc<Page>>>,
    frame: RefCell<Frame>,
    size: Cell<(u32, u32)>,
    flow: RefCell<LoginFlow>,
    creds: RefCell<Option<CredentialPayload>>,
    inject_pending: Cell<bool>,
    ignore_cert: Cell<bool>,
    mods: Cell<Modifiers>,
    pending_size: Cell<Option<(u32, u32, Instant)>>,
    offered: RefCell<String>,
    last_error: RefCell<Option<String>>,
    last_status: RefCell<Status>,
    started: Instant,
    trace_path: RefCell<Option<PathBuf>>,
    load_started: Cell<Option<Instant>>,
    login_busy: Cell<bool>,
    deferred: RefCell<VecDeque<(Instant, Deferred)>>,
    last_click: Cell<Option<Instant>>,
    last_key: Cell<Option<Instant>>,
    /// Letzter Mausklick (Zeit, Ort, Anzahl) für Doppelklicks.
    clicks: Cell<Option<(Instant, i32, i32, isize)>>,
    /// Gedrückte Maustaste, deren Ereignisse an die Seite gehen (links).
    pressed: Cell<bool>,
    /// Trefferprüfung vor einem Klick läuft: folgende Eingaben warten.
    hit_pending: Cell<bool>,
    held: RefCell<VecDeque<Deferred>>,
    /// Wie die gedrückte Pos1-/Ende-Taste abgebildet wurde (für das Loslassen).
    home_end_as: Cell<Option<(String, u16, NSEventModifierFlags)>>,
    /// Offene Auswahllisten der Seite (Kennung → Pfad im Dokument).
    menus: RefCell<HashMap<u32, String>>,
    next_menu: Cell<u32>,
    session: RefCell<Option<(PathBuf, String)>>,
    closing: Cell<bool>,
    /// Zertifikatsfragen und für diese Verbindung angenommene Zertifikate (Schlüssel, Fingerabdruck).
    asks: RefCell<HashMap<u32, Ask>>,
    rejected: crate::RejectedNavigation,
    next_ask: Cell<u32>,
    allowed_once: RefCell<HashSet<(String, String)>>,
    profile: RefCell<Option<PathBuf>>,
}

enum Deferred {
    Input(InputEvent),
    Edit(EditAction),
}

#[derive(Clone)]
struct Worker(Rc<Inner>);

define_class!(
    // SAFETY: NSObject hat keine besonderen Anforderungen an Unterklassen; keine Drop-Logik.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RjWebDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, _view: &WKWebView, _nav: Option<&WKNavigation>) {
            with_worker(|w| w.load_event("Ladebeginn"));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, _view: &WKWebView, _nav: Option<&WKNavigation>) {
            with_worker(|w| {
                if w.current_uri().starts_with("http") {
                    w.0.rejected.clear();
                }
                w.load_event("Antwort beginnt");
            });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _view: &WKWebView, _nav: Option<&WKNavigation>) {
            with_worker(|w| w.load_finished());
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, _view: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            with_worker(|w| w.load_failed(error));
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _view: &WKWebView, _nav: Option<&WKNavigation>, error: &NSError) {
            with_worker(|w| w.load_failed(error));
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenge(
            &self,
            _view: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            done: &block2::DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
        ) {
            let mut answer = Some((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, None));
            with_worker(|w| answer = Some(w.tls_challenge(challenge)));
            let (disp, cred) = answer.unwrap_or((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, None));
            let ptr = cred.as_ref().map(|c| Retained::as_ptr(c) as *mut NSURLCredential).unwrap_or(std::ptr::null_mut());
            done.call((disp, ptr));
        }
    }

    unsafe impl WKUIDelegate for Delegate {
        /// Neue Fenster (target=_blank, window.open) im selben Tab öffnen.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(&self, view: &WKWebView, _config: &WKWebViewConfiguration, action: &WKNavigationAction, _f: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            // SAFETY: Anfrage der Navigation; sie gehört der Aktion und wird nur kopiert.
            let req = unsafe { action.request() };
            // SAFETY: Laden einer gültigen Anfrage in die eigene WebView.
            unsafe { view.loadRequest(&req) };
            None
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: init von NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// Ergebnis eines Skripts als Text (Zeichenkette direkt, sonst Beschreibung wie `String(x)` in JavaScript).
fn js_text(obj: *mut AnyObject) -> String {
    if obj.is_null() {
        return String::new();
    }
    // SAFETY: WebKit liefert ein gültiges Objekt (NSString, NSNumber, …), das für den Aufruf lebt.
    let obj = unsafe { &*obj };
    if let Some(s) = obj.downcast_ref::<NSString>() {
        return s.to_string();
    }
    if let Some(n) = obj.downcast_ref::<NSNumber>() {
        return n.stringValue().to_string();
    }
    // SAFETY: description gibt es an jedem Objekt.
    let d: Retained<NSString> = unsafe { msg_send![obj, description] };
    d.to_string()
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

impl Worker {
    fn new(out: Sender, mtm: MainThreadMarker) -> Worker {
        Worker(Rc::new(Inner {
            mtm,
            out,
            page: RefCell::new(None),
            frame: RefCell::new(Frame::default()),
            size: Cell::new((0, 0)),
            flow: RefCell::new(LoginFlow::new(None)),
            creds: RefCell::new(None),
            inject_pending: Cell::new(false),
            ignore_cert: Cell::new(false),
            mods: Cell::new(Modifiers::default()),
            pending_size: Cell::new(None),
            offered: RefCell::new(String::new()),
            last_error: RefCell::new(None),
            last_status: RefCell::new(Status::default()),
            started: Instant::now(),
            trace_path: RefCell::new(None),
            load_started: Cell::new(None),
            login_busy: Cell::new(false),
            deferred: RefCell::new(VecDeque::new()),
            last_click: Cell::new(None),
            last_key: Cell::new(None),
            clicks: Cell::new(None),
            pressed: Cell::new(false),
            hit_pending: Cell::new(false),
            held: RefCell::new(VecDeque::new()),
            home_end_as: Cell::new(None),
            menus: RefCell::new(HashMap::new()),
            next_menu: Cell::new(1),
            session: RefCell::new(None),
            closing: Cell::new(false),
            asks: RefCell::new(HashMap::new()),
            rejected: Default::default(),
            next_ask: Cell::new(1),
            allowed_once: RefCell::new(HashSet::new()),
            profile: RefCell::new(None),
        }))
    }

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

    /// Führt ein Skript aus; `then` erhält das Ergebnis als Text (Fehler: Beschreibung).
    fn eval(&self, script: &str, then: impl Fn(&Worker, String) + 'static) {
        let Some(page) = self.page() else { return };
        let me = self.clone();
        let block = RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
            let text = if !err.is_null() {
                // SAFETY: gültiger Fehler für die Dauer des Aufrufs.
                unsafe { &*err }.localizedDescription().to_string()
            } else {
                js_text(res)
            };
            then(&me, text);
        });
        // SAFETY: Skript als NSString, Block lebt bis zum Aufruf (WebKit kopiert ihn).
        unsafe { page.view.evaluateJavaScript_completionHandler(&ns(script), Some(&block)) };
    }

    fn handle(&self, m: ToWorker) -> bool {
        match m {
            ToWorker::Shutdown => {
                if !self.0.closing.replace(true) {
                    self.save_cookies();
                    let done = RcBlock::new(|_: std::ptr::NonNull<NSTimer>| std::process::exit(0));
                    // SAFETY: einmaliger Zeitgeber im Hauptfaden.
                    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.3, false, &done) };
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
            ToWorker::Answer { question, accept } => self.answer(question, accept, true),
            ToWorker::AnswerOnce { question } => self.answer(question, true, false),
            ToWorker::Resize { width, height } => {
                self.0.pending_size.set(Some((width.clamp(64, 8192), height.clamp(64, 8192), Instant::now() + RESIZE_DEBOUNCE)));
            }
            ToWorker::Input(ev) => self.schedule_input(ev),
            ToWorker::Clipboard(ClipData::Text(t)) => {
                if t.len() <= PASTE_LIMIT {
                    *self.0.offered.borrow_mut() = t;
                }
            }
            ToWorker::Clipboard(ClipData::Files(_)) => {}
            ToWorker::Term(_) => {}
            ToWorker::Custom(bytes) => match serde_json::from_slice::<WebCommand>(&bytes) {
                Ok(c) => self.command(c),
                Err(e) => self.send(FromWorker::Log(format!("Unbekannter Befehl an den Web-Worker: {e}"))),
            },
        }
        true
    }

    fn open(&self, r: ConnectRequest) -> Result<(), String> {
        self.0.rejected.clear();
        let mtm = self.0.mtm;
        let opts: WebOptions = if r.options_json.trim().is_empty() { WebOptions::default() } else { serde_json::from_str(&r.options_json).map_err(|e| format!("Optionen: {e}"))? };
        let url = start_url(&opts, &r.host, r.port).map_err(|e| e.to_string())?;
        if !url.https && !opts.allow_http {
            self.send(FromWorker::Notice("Achtung: unverschlüsselte Verbindung (HTTP).".into()));
        }
        let base = rj_core::config::data_dir().ok_or("kein Datenverzeichnis")?;
        let key = opts.profile.clone().unwrap_or_else(|| format!("{}-{}", url.host, url.port));
        let profile = profile_dir(&base, &key);
        AcceptedCerts::begin(&opts.trust);
        std::fs::create_dir_all(&profile).map_err(|e| format!("Profil: {e}"))?;
        rj_web::cache::touch(&profile);
        rj_web::cache::trim(&profile, rj_web::cache::settings().limit_mb);
        let trace = profile.join("protokoll.log");
        if std::fs::metadata(&trace).is_ok_and(|m| m.len() > 200_000) {
            let _ = std::fs::remove_file(&trace);
        }
        *self.0.trace_path.borrow_mut() = Some(trace);
        self.trace(&format!("—— Sitzung geöffnet: {} ——", url.host));
        *self.0.flow.borrow_mut() = LoginFlow::new(opts.login.clone());
        self.0.ignore_cert.set(opts.ignore_certificate);
        *self.0.profile.borrow_mut() = Some(profile.clone());
        if let Some(old) = self.0.page.borrow_mut().take() {
            old.window.orderOut(None);
            old.window.close();
        }
        *self.0.frame.borrow_mut() = Frame::default();
        self.send(FromWorker::State(SessionState::Connecting));

        let (w, h) = (r.width.clamp(64, 8192), r.height.clamp(64, 8192));
        self.0.size.set((w, h));
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64));
        // SAFETY: Konfiguration und Ansicht im Hauptfaden; flüchtiger Datenspeicher (Cookies sichert remotejoe
        // selbst im Profil, wie unter Linux), damit nichts außerhalb des Profilordners liegen bleibt.
        let view = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            let prefs = config.preferences();
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), rect, &config)
        };
        // Fenster ohne Rahmen weit außerhalb des sichtbaren Bereichs; nie aktiviert.
        let frame = NSRect::new(NSPoint::new(-20000.0, -20000.0), NSSize::new(w as f64, h as f64));
        // SAFETY: Fenster im Hauptfaden anlegen.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false)
        };
        // SAFETY: Fenster gehört diesem Prozess; nicht beim Schließen freigeben (Retained hält es).
        unsafe { window.setReleasedWhenClosed(false) };
        window.setContentView(Some(&view));
        window.setBackgroundColor(Some(&NSColor::whiteColor()));
        window.setIgnoresMouseEvents(true);
        window.orderBack(None);
        window.makeFirstResponder(Some(&view));
        // Das Fenster ist absichtlich nie sichtbar; ohne das hielte WebKit die Seite für verdeckt und drosselte
        // Zeitgeber und Zeichnen (Seiten, die ständig nachladen oder animieren, blieben stehen). Nur wenn WebKit die
        // Einstellung anbietet.
        let occl = objc2::sel!(_setWindowOcclusionDetectionEnabled:);
        // SAFETY: Abfrage, ob die Methode existiert; Aufruf mit einem BOOL.
        unsafe {
            let responds: bool = msg_send![&*view, respondsToSelector: occl];
            if responds {
                let _: () = msg_send![&*view, _setWindowOcclusionDetectionEnabled: false];
            }
        }
        let delegate = Delegate::new(mtm);
        // SAFETY: Delegierte im Hauptfaden setzen; `Page` hält sie am Leben.
        unsafe {
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        let page = Rc::new(Page { window, view: view.clone(), _delegate: delegate });
        *self.0.page.borrow_mut() = Some(page);
        *self.0.session.borrow_mut() = Some((profile.clone(), url.url.clone()));
        // Gesicherte Cookies einspielen, erst danach laden.
        let start = url.url.clone();
        self.restore_cookies(&profile, move |w| w.load(&start));
        self.send(FromWorker::State(SessionState::Connected));
        self.send(FromWorker::Log(format!("Web-Sitzung geöffnet: {}", url.host)));
        Ok(())
    }

    fn load(&self, uri: &str) {
        let Some(page) = self.page() else { return };
        let Some(u) = NSURL::URLWithString(&ns(uri)) else { return };
        let req = NSURLRequest::requestWithURL(&u);
        // SAFETY: gültige Anfrage.
        unsafe { page.view.loadRequest(&req) };
    }

    fn load_html(&self, html: &str) {
        if let Some(page) = self.page() {
            // SAFETY: HTML als NSString ohne Basisadresse.
            unsafe { page.view.loadHTMLString_baseURL(&ns(html), None) };
        }
    }

    fn current_uri(&self) -> String {
        // SAFETY: Abfrage im Hauptfaden.
        self.page().and_then(|p| unsafe { p.view.URL() }).and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default()
    }

    fn load_event(&self, name: &str) {
        if name == "Ladebeginn" {
            *self.0.last_error.borrow_mut() = None;
            self.0.load_started.set(Some(Instant::now()));
        }
        self.trace(&format!("{name}: {}", trace_uri(&self.current_uri())));
        self.status(true);
    }

    fn load_finished(&self) {
        let dur = self.0.load_started.get().map(|t| format!(" nach {} ms", t.elapsed().as_millis())).unwrap_or_default();
        let uri = self.current_uri();
        self.trace(&format!("Ladeende{dur}: {}", trace_uri(&uri)));
        self.status(true);
        self.save_cookies();
        let action = self.0.flow.borrow_mut().page_loaded(&uri);
        match action {
            FlowAction::InjectLogin => self.inject(),
            FlowAction::Notice(n) => self.send(FromWorker::Notice(n)),
            FlowAction::CheckRejected => self.check_rejected(),
            FlowAction::None => {}
            other => self.drive(other),
        }
    }

    fn load_failed(&self, error: &NSError) {
        // Abbruch durch eine neue Navigation (NSURLErrorCancelled) ist kein Fehler.
        if error.code() == -999 {
            return;
        }
        let host = check_url(&self.current_uri()).map(|u| u.host).unwrap_or_default();
        let msg = error.localizedDescription().to_string();
        self.trace(&format!("Laden fehlgeschlagen: {host}: {msg}"));
        *self.0.last_error.borrow_mut() = Some(if host.is_empty() { msg } else { format!("{host}: {msg}") });
        self.status(true);
    }

    /// Meldet Titel, Adresse und Ladezustand (nur bei Änderung, außer `force`).
    fn status(&self, force: bool) {
        let Some(page) = self.page() else { return };
        let v = &page.view;
        // SAFETY: Abfragen im Hauptfaden.
        let s = unsafe {
            Status {
                title: v.title().map(|t| rj_core::charset::mark_visible(&t.to_string(), false).into_owned()).unwrap_or_default(),
                uri: v.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default(),
                loading: v.isLoading(),
                progress: (v.estimatedProgress() * 100.0).round().clamp(0.0, 100.0) as u8,
                back: v.canGoBack(),
                forward: v.canGoForward(),
            }
        };
        if !force && *self.0.last_status.borrow() == s {
            return;
        }
        *self.0.last_status.borrow_mut() = s.clone();
        let ev = WebEvent::Status { title: s.title, uri: s.uri, loading: s.loading, progress: s.progress, error: self.0.last_error.borrow().clone(), back: s.back, forward: s.forward };
        self.send(FromWorker::Custom(ev.to_bytes()));
    }

    /// Größe übernehmen, Bildabzug anstoßen.
    fn tick(&self) {
        let Some(page) = self.page() else { return };
        if let Some((w, h, at)) = self.0.pending_size.get() {
            if Instant::now() >= at {
                self.0.pending_size.set(None);
                self.0.size.set((w, h));
                let frame = NSRect::new(NSPoint::new(-20000.0, -20000.0), NSSize::new(w as f64, h as f64));
                page.window.setFrame_display(frame, false);
                page.view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64)));
            }
        }
        self.status(false);
        if self.0.frame.borrow().busy {
            return;
        }
        self.0.frame.borrow_mut().busy = true;
        let (w, h) = self.0.size.get();
        let me = self.clone();
        let block = RcBlock::new(move |img: *mut NSImage, _err: *mut NSError| {
            me.0.frame.borrow_mut().busy = false;
            if img.is_null() {
                return;
            }
            // SAFETY: gültiges Bild für die Dauer des Aufrufs.
            me.deliver(unsafe { &*img }, w, h);
        });
        // SAFETY: Abzug im Hauptfaden; Breite in Punkten = Bildbreite in Bildpunkten (kein Retina-Faktor).
        unsafe {
            let cfg = WKSnapshotConfiguration::new(self.0.mtm);
            cfg.setSnapshotWidth(Some(&NSNumber::new_f64(w as f64)));
            cfg.setAfterScreenUpdates(false);
            page.view.takeSnapshotWithConfiguration_completionHandler(Some(&cfg), &block);
        }
    }

    /// Zeichnet den Abzug auf weißen Grund, vergleicht mit dem letzten Bild und schreibt den geänderten Bereich.
    fn deliver(&self, img: &NSImage, w: u32, h: u32) {
        if (w, h) != self.0.size.get() {
            return;
        }
        let Some(px) = render_bgra(img, w, h) else { return };
        let mut f = self.0.frame.borrow_mut();
        let size_changed = f.fb.as_ref().is_none_or(|b| b.width != w || b.height != h);
        if size_changed {
            match FrameBufferWriter::create(w, h) {
                Ok(b) => match rj_ipc::fdpass::share(&b) {
                    Ok(handle) => {
                        self.send(FromWorker::SharedFrame { handle, width: w, height: h });
                        f.fb = Some(b);
                        f.last.clear();
                    }
                    Err(e) => return self.send(FromWorker::Log(format!("Bildspeicher nicht übergebbar: {e}"))),
                },
                Err(e) => return self.send(FromWorker::Log(format!("Bildspeicher nicht anlegbar: {e}"))),
            }
        }
        let stride = w as usize * 4;
        let Some((x, y, dw, dh)) = changed(&f.last, &px, w as usize, h as usize) else { return };
        let Frame { fb, last, serial, first, .. } = &mut *f;
        let Some(fb) = fb.as_mut() else { return };
        let start = y * stride + x * 4;
        fb.blit(x as u32, y as u32, dw as u32, dh as u32, &px[start..], stride);
        *last = px;
        *serial += 1;
        self.send(FromWorker::Frame(FrameUpdate { width: w, height: h, x: x as u32, y: y as u32, w: dw as u32, h: dh as u32, serial: *serial }));
        if !*first {
            *first = true;
            self.send(FromWorker::Log(format!("Erstes Bild nach {} ms", self.0.started.elapsed().as_millis())));
        }
    }

    fn command(&self, c: WebCommand) {
        if let WebCommand::Nav { action } = &c {
            if let Some(uri) = self.0.rejected.retry(*action) {
                return self.load(&uri);
            }
        }
        let Some(page) = self.page() else { return };
        let v = &page.view;
        match c {
            // SAFETY (alle Aufrufe an `v`): Hauptfaden, gültige WebView.
            WebCommand::Nav { action } => unsafe {
                match action {
                    NavAction::Back => drop(v.goBack()),
                    NavAction::Forward => drop(v.goForward()),
                    NavAction::Reload => drop(v.reload()),
                    NavAction::Stop => v.stopLoading(),
                }
            },
            WebCommand::Detect => self.eval(rj_web::DETECT_SCRIPT, |me, text| {
                let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let list = |k: &str| -> Vec<rj_web::FieldCandidate> { parsed.get(k).and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default() };
                me.send(FromWorker::Custom(WebEvent::Fields { users: list("users"), passwords: list("passwords"), submits: list("submits") }.to_bytes()));
            }),
            WebCommand::Find { text, backwards, restart } => self.eval(&rj_web::find_script(&text, backwards, restart), |me, text| {
                me.send(FromWorker::Custom(WebEvent::Found { found: text == "1" || text == "true" }.to_bytes()));
            }),
            WebCommand::Focus { on } => self.focus(on),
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
                } else if let Some(path) = self.0.menus.borrow_mut().remove(&id) {
                    if let Some(i) = index {
                        self.eval(&select_script(&path, i), |_, _| {});
                    }
                }
            }
        }
    }

    /// Kopieren, Ausschneiden, Einfügen und Alles auswählen ohne die Zwischenablage des Systems (wie unter Linux).
    fn edit(&self, action: EditAction) {
        match action {
            EditAction::SelectAll => self.eval("document.execCommand('selectAll')", |_, _| {}),
            EditAction::Paste => {
                let text = self.0.offered.borrow().clone();
                if !text.is_empty() {
                    let arg = serde_json::to_string(&text).unwrap_or_default();
                    self.eval(&format!("document.execCommand('insertText',false,{arg})"), |_, _| {});
                }
            }
            EditAction::Copy | EditAction::Cut => self.eval(SELECTION_SCRIPT, move |me, text| {
                if text.is_empty() {
                    return;
                }
                me.send(FromWorker::Clipboard(ClipData::Text(text)));
                if action == EditAction::Cut {
                    me.eval("document.execCommand('delete')", |_, _| {});
                }
            }),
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

    fn defer(&self, at: Option<Instant>, d: Deferred) {
        let now = Instant::now();
        let at = at.unwrap_or(now);
        if at <= now && self.0.deferred.borrow().is_empty() {
            return self.run_deferred(d);
        }
        let mut q = self.0.deferred.borrow_mut();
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
        // Während einer Trefferprüfung oder Wartezeit warten alle folgenden Eingaben und Befehle (Reihenfolge).
        if self.0.hit_pending.get() {
            self.0.held.borrow_mut().push_back(d);
            return;
        }
        match d {
            Deferred::Input(ev) => self.input(ev),
            Deferred::Edit(a) => self.edit(a),
        }
    }

    fn input(&self, ev: InputEvent) {
        if self.page().is_none() {
            return;
        }
        if self.0.hit_pending.get() {
            self.0.held.borrow_mut().push_back(Deferred::Input(ev));
            return;
        }
        match ev {
            InputEvent::MouseMove { x, y } => self.mouse(if self.0.pressed.get() { NSEventType::LeftMouseDragged } else { NSEventType::MouseMoved }, x, y, 0),
            InputEvent::MouseButton { x, y, button, down } => match button {
                MouseButton::WheelUp => self.scroll(x, y, -120),
                MouseButton::WheelDown => self.scroll(x, y, 120),
                MouseButton::Middle => {}
                MouseButton::Left if !down => {
                    if self.0.pressed.replace(false) {
                        let n = self.0.clicks.get().map(|c| c.3).unwrap_or(1);
                        self.mouse(NSEventType::LeftMouseUp, x, y, n);
                    }
                }
                MouseButton::Right if !down => {}
                // Druck links oder rechts: erst nachsehen, was unter dem Zeiger liegt. Auswahllisten und
                // Kontextmenü zeigt das Hauptfenster (macOS würde ein echtes Menü auf dem Bildschirm öffnen).
                MouseButton::Left | MouseButton::Right => self.hit_test(x, y, button == MouseButton::Right),
            },
            InputEvent::Key { keysym, down } => {
                let mut m = self.0.mods.get();
                let is_mod = m.update(keysym, down);
                if !is_mod && down {
                    // Strg+A dazu: Das Fenster wird nie zum Tastaturfenster, Kürzel mit der Befehlstaste kämen nicht an.
                    let all = (m.ctrl && !m.alt && (keysym == 0x61 || keysym == 0x41)).then_some(EditAction::SelectAll);
                    if let Some(a) = m.shortcut(keysym).or(all) {
                        self.0.mods.set(m);
                        // Die Taste wird gerade in ihrer Reihenfolge abgearbeitet. Kurz warten, bis die Seite die
                        // vorherigen Tasten verarbeitet hat, und solange alles Folgende zurückhalten (erneutes
                        // Einreihen stellte den Befehl hinter später angekommene Bearbeiten-Befehle).
                        self.0.hit_pending.set(true);
                        return self.later(EDIT_AFTER_KEY, move |me| {
                            me.edit(a);
                            me.release_held();
                        });
                    }
                }
                self.0.mods.set(m);
                if is_mod || (m.ctrl && (keysym == 0x61 || keysym == 0x41)) {
                    return;
                }
                if keysym == 0xff50 || keysym == 0xff57 {
                    return self.home_end(keysym, down);
                }
                self.key(keysym, down);
            }
            InputEvent::Text(t) => {
                for c in t.chars() {
                    self.key_char(c, true);
                    self.key_char(c, false);
                }
            }
            InputEvent::Bytes(_) | InputEvent::Scancodes(_) => {}
        }
    }

    fn release_held(&self) {
        self.0.hit_pending.set(false);
        loop {
            let next = self.0.held.borrow_mut().pop_front();
            match next {
                Some(d) => {
                    self.run_deferred(d);
                    if self.0.hit_pending.get() {
                        return;
                    }
                }
                None => return,
            }
        }
    }

    fn hit_test(&self, x: i32, y: i32, right: bool) {
        self.0.hit_pending.set(true);
        let offered = !self.0.offered.borrow().is_empty();
        self.eval(&hit_script(x, y), move |me, text| {
            let hit: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            let select = hit.get("select").and_then(|v| v.as_str()).map(str::to_string);
            if right {
                let Some(page) = me.page() else { return me.release_held() };
                // SAFETY: Abfragen im Hauptfaden.
                let (back, fwd) = unsafe { (page.view.canGoBack(), page.view.canGoForward()) };
                let editable = hit.get("editable").and_then(|v| v.as_bool()).unwrap_or(false);
                let selection = hit.get("selection").and_then(|v| v.as_bool()).unwrap_or(false);
                let items = context_menu(back, fwd, editable, selection, offered);
                me.send(FromWorker::Custom(WebEvent::Menu { id: 0, kind: "context".into(), x, y, items }.to_bytes()));
            } else if let (Some(path), Some(opts)) = (select, hit.get("options").and_then(|v| v.as_array())) {
                let id = me.0.next_menu.get();
                me.0.next_menu.set(id.wrapping_add(1).max(1));
                let items = opts
                    .iter()
                    .map(|o| MenuEntry {
                        action: String::new(),
                        label: rj_core::charset::mark_visible(o.get("label").and_then(|v| v.as_str()).unwrap_or(""), false).into_owned(),
                        enabled: !o.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false),
                        selected: o.get("selected").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                    .collect();
                me.0.menus.borrow_mut().insert(id, path);
                let bottom = hit.get("bottom").and_then(|v| v.as_f64()).unwrap_or(y as f64) as i32;
                let left = hit.get("left").and_then(|v| v.as_f64()).unwrap_or(x as f64) as i32;
                me.send(FromWorker::Custom(WebEvent::Menu { id, kind: "option".into(), x: left, y: bottom, items }.to_bytes()));
            } else {
                let now = Instant::now();
                let n = match me.0.clicks.get() {
                    Some((t, cx, cy, n)) if now.duration_since(t) < DOUBLE_CLICK && (cx - x).abs() < 5 && (cy - y).abs() < 5 => n + 1,
                    _ => 1,
                };
                me.0.clicks.set(Some((now, x, y, n)));
                me.0.pressed.set(true);
                me.mouse(NSEventType::LeftMouseDown, x, y, n);
            }
            me.release_held();
        });
    }

    fn flags(&self) -> NSEventModifierFlags {
        let m = self.0.mods.get();
        let mut f = NSEventModifierFlags::empty();
        if m.shift {
            f |= NSEventModifierFlags::Shift;
        }
        // Qt meldet unter macOS die Befehlstaste als Strg; Seiten erwarten dort die Befehlstaste.
        if m.ctrl {
            f |= NSEventModifierFlags::Command;
        }
        if m.alt {
            f |= NSEventModifierFlags::Option;
        }
        f
    }

    fn mouse(&self, kind: NSEventType, x: i32, y: i32, clicks: isize) {
        let Some(page) = self.page() else { return };
        let (_, h) = self.0.size.get();
        let p = NSPoint::new(x as f64 + 0.5, h as f64 - y as f64 - 0.5);
        let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            p,
            self.flags(),
            now_ts(),
            page.window.windowNumber(),
            None,
            0,
            clicks,
            if matches!(kind, NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged) { 1.0 } else { 0.0 },
        );
        if let Some(ev) = ev {
            page.window.sendEvent(&ev);
        }
    }

    /// Rad: die nächste rollbare Fläche unter dem Zeiger (oder die Seite) um `dy` Bildpunkte rollen.
    fn scroll(&self, x: i32, y: i32, dy: i32) {
        self.eval(&format!("(function(x,y,dy){{var e=document.elementFromPoint(x,y);while(e&&e!==document.body&&e!==document.documentElement){{var s=getComputedStyle(e);if((s.overflowY=='auto'||s.overflowY=='scroll')&&e.scrollHeight>e.clientHeight){{e.scrollBy(0,dy);return 1;}}e=e.parentElement;}}window.scrollBy(0,dy);return 0;}})({x},{y},{dy})"), |_, _| {});
    }

    /// Pos1/Ende: In einem Eingabefeld wie unter Linux und Windows an Zeilenanfang bzw. -ende (unter macOS
    /// Befehlstaste+Pfeil); sonst wie unter macOS üblich an Anfang bzw. Ende der Seite.
    fn home_end(&self, keysym: u32, down: bool) {
        if !down {
            let (text, code, extra) = self.0.home_end_as.take().unwrap_or_else(|| {
                let (t, c) = mac_key(keysym).unwrap_or_default();
                (t, c, NSEventModifierFlags::empty())
            });
            return self.key_event_with(&text, code, false, extra);
        }
        self.0.hit_pending.set(true);
        self.eval("(function(){var e=document.activeElement;return !!(e&&(e.isContentEditable||/^(INPUT|TEXTAREA)$/.test(e.tagName)));})()", move |me, text| {
            let field = text == "1" || text == "true";
            let as_key = if field {
                let (t, c) = if keysym == 0xff50 { mac_key(0xff51) } else { mac_key(0xff53) }.unwrap_or_default();
                (t, c, NSEventModifierFlags::Command)
            } else {
                let (t, c) = mac_key(keysym).unwrap_or_default();
                (t, c, NSEventModifierFlags::empty())
            };
            me.key_event_with(&as_key.0, as_key.1, true, as_key.2);
            me.0.home_end_as.set(Some(as_key));
            me.release_held();
        });
    }

    fn key(&self, keysym: u32, down: bool) {
        let Some((text, code)) = mac_key(keysym) else { return };
        self.key_event(&text, code, down);
    }

    fn key_char(&self, c: char, down: bool) {
        self.key_event(&c.to_string(), 0, down);
    }

    fn key_event(&self, text: &str, code: u16, down: bool) {
        self.key_event_with(text, code, down, NSEventModifierFlags::empty());
    }

    fn key_event_with(&self, text: &str, code: u16, down: bool, extra: NSEventModifierFlags) {
        let Some(page) = self.page() else { return };
        let flags = self.flags() | extra;
        let plain = if flags.contains(NSEventModifierFlags::Shift) { text.to_string() } else { text.to_lowercase() };
        let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            if down { NSEventType::KeyDown } else { NSEventType::KeyUp },
            NSPoint::new(0.0, 0.0),
            flags,
            now_ts(),
            page.window.windowNumber(),
            None,
            &ns(text),
            &ns(&plain),
            false,
            code,
        );
        if let Some(ev) = ev {
            // Kürzel mit der Befehlstaste (Alles auswählen, Rückgängig, …) laufen über performKeyEquivalent.
            if down && flags.contains(NSEventModifierFlags::Command) && page.view.performKeyEquivalent(&ev) {
                return;
            }
            page.window.sendEvent(&ev);
        }
    }

    fn focus(&self, on: bool) {
        if let Some(p) = self.page() {
            if on {
                p.window.makeFirstResponder(Some(&p.view));
            }
        }
    }

    // ---- Zertifikate ----

    /// Prüft die Serverkette; unbekannt oder geändert: Rückfrage im Hauptfenster (Laden wird abgebrochen und nach
    /// der Antwort wiederholt).
    fn tls_challenge(&self, ch: &NSURLAuthenticationChallenge) -> (NSURLSessionAuthChallengeDisposition, Option<Retained<NSURLCredential>>) {
        let default = (NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, None);
        // WebKit reicht einen Stellvertreter (WKNSURLAuthenticationChallenge), der `protectionSpace` nur weiterleitet;
        // die Laufzeitprüfung von objc2 hält das für eine fehlende Methode. Darum direkt über objc_msgSend.
        // SAFETY: `protectionSpace` liefert ein NSURLProtectionSpace, das die Anfrage hält (+0); hier nur gelesen.
        let space = unsafe { raw_id(ch as *const _ as *const AnyObject, objc2::sel!(protectionSpace)) };
        if space.is_null() {
            return default;
        }
        // SAFETY: Abfragen am Schutzbereich; serverTrust ist ein CF-Objekt, das der Schutzbereich hält.
        let (method, host, port, trust) = unsafe {
            let space = &*space;
            let method: Retained<NSString> = msg_send![space, authenticationMethod];
            let host: Retained<NSString> = msg_send![space, host];
            let port: isize = msg_send![space, port];
            // SecTrustRef (CF-Typ): Rückgabetyp, den die Laufzeitprüfung nicht kennt; direkt gelesen.
            let trust = raw_id(space, objc2::sel!(serverTrust)) as *mut std::ffi::c_void;
            (method.to_string(), host.to_string(), port, trust)
        };
        if method != "NSURLAuthenticationMethodServerTrust" || trust.is_null() {
            return default;
        }
        let cred = || -> Option<Retained<NSURLCredential>> {
            // SAFETY: Anmeldedaten für die geprüfte Kette.
            unsafe { msg_send![objc2::class!(NSURLCredential), credentialForTrust: trust as *mut SecTrust] }
        };
        let (valid, problem) = sec::evaluate(trust);
        if valid {
            return default;
        }
        let der = sec::leaf_der(trust).unwrap_or_default();
        let port = if port > 0 { port as u16 } else { 443 };
        let key = AcceptedCerts::key(&host, port);
        if self.0.ignore_cert.get() || self.0.allowed_once.borrow().contains(&(key.clone(), AcceptedCerts::fingerprint(&der))) {
            return (NSURLSessionAuthChallengeDisposition::UseCredential, cred());
        }
        let known = AcceptedCerts::session();
        let problems = vec![problem.unwrap_or_else(|| "nicht vertrauenswürdig".into())];
        match known.decide(&key, &der, &problems) {
            CertDecision::Valid | CertDecision::Accepted => (NSURLSessionAuthChallengeDisposition::UseCredential, cred()),
            CertDecision::Ask { text, detail, fingerprint, previous } => {
                let id = self.0.next_ask.get();
                self.0.next_ask.set(id + 1);
                let uri = format!("https://{host}:{port}/");
                let uri = self.current_uri_or(uri);
                self.0.asks.borrow_mut().insert(id, Ask { key, der, uri });
                let info = rj_ipc::msg::SecurityInfo { kind: "certificate".into(), host: host.clone(), port, key_type: "X.509".into(), fingerprint, previous };
                self.send(FromWorker::Question { id, text, detail, info });
                self.load_html("<html><body style='font-family:sans-serif'><h2>Zertifikat nicht vertrauenswürdig</h2><p>Bitte die Rückfrage in remotejoe beantworten.</p></body></html>");
                (NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge, None)
            }
        }
    }

    /// Adresse, die nach einer Zertifikatsantwort neu geladen wird (die gewünschte Seite, sonst `fallback`).
    fn current_uri_or(&self, fallback: String) -> String {
        let u = self.current_uri();
        if u.starts_with("http") {
            u
        } else {
            self.0.session.borrow().as_ref().map(|s| s.1.clone()).unwrap_or(fallback)
        }
    }

    fn answer(&self, id: u32, accept: bool, remember: bool) {
        let Some(a) = self.0.asks.borrow_mut().remove(&id) else { return };
        if !accept {
            self.0.rejected.reject(a.uri);
            self.load_html("<html><body style='font-family:sans-serif'><h2>Verbindung abgelehnt</h2><p>Das Zertifikat wurde nicht angenommen.</p></body></html>");
            return;
        }
        if remember {
            self.send(FromWorker::Trust(AcceptedCerts::remember(&a.key, &a.der)));
        }
        self.0.allowed_once.borrow_mut().insert((a.key, AcceptedCerts::fingerprint(&a.der)));
        self.load(&a.uri);
    }

    // ---- Cookies ----

    /// Dauerhafte Cookies der Sitzung im Profil sichern (ersetzt den gesicherten Stand).
    fn save_cookies(&self) {
        let Some((profile, _)) = self.0.session.borrow().clone() else { return };
        let Some(page) = self.page() else { return };
        let block = RcBlock::new(move |list: std::ptr::NonNull<NSArray<NSHTTPCookie>>| {
            // SAFETY: gültige Liste für die Dauer des Aufrufs.
            let list = unsafe { list.as_ref() };
            let stored: Vec<_> = list.iter().filter_map(|c| stored_cookie(&c)).collect();
            let _ = rj_web::cookies::save(&profile, &stored);
        });
        // SAFETY: Abfrage des Cookie-Speichers der WebView im Hauptfaden.
        unsafe { page.view.configuration().websiteDataStore().httpCookieStore().getAllCookies(&block) };
    }

    /// Gesicherte Cookies einspielen, danach `then` (spätestens nach 2 s).
    fn restore_cookies(&self, profile: &Path, then: impl FnOnce(&Worker) + 'static) {
        let then: Rc<RefCell<Option<Box<dyn FnOnce(&Worker)>>>> = Rc::new(RefCell::new(Some(Box::new(then))));
        let fire = {
            let then = then.clone();
            move |w: &Worker| {
                if let Some(f) = then.borrow_mut().take() {
                    f(w);
                }
            }
        };
        let stored = rj_web::cookies::load(profile);
        let Some(page) = self.page().filter(|_| !stored.is_empty()) else {
            return fire(self);
        };
        // SAFETY: Cookie-Speicher der WebView im Hauptfaden.
        let store = unsafe { page.view.configuration().websiteDataStore().httpCookieStore() };
        let left = Rc::new(Cell::new(stored.len()));
        for c in stored {
            let Some(ck) = ns_cookie(&c) else {
                left.set(left.get() - 1);
                continue;
            };
            let (left, fire, me) = (left.clone(), fire.clone(), self.clone());
            let block = RcBlock::new(move || {
                left.set(left.get() - 1);
                if left.get() == 0 {
                    fire(&me);
                }
            });
            // SAFETY: gültiges Cookie, Block lebt bis zum Aufruf.
            unsafe { store.setCookie_completionHandler(&ck, Some(&block)) };
        }
        if left.get() == 0 {
            fire(self);
        }
        let me = self.clone();
        let timeout = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| fire(&me));
        // SAFETY: einmaliger Zeitgeber im Hauptfaden.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(2.0, false, &timeout) };
    }

    // ---- Formular-Anmeldung (wie unter Linux) ----

    fn inject(&self) {
        if self.page().is_none() {
            self.0.inject_pending.set(true);
            return;
        }
        let creds = self.0.creds.borrow().clone();
        let Some(c) = creds else {
            self.0.inject_pending.set(true);
            return;
        };
        self.0.inject_pending.set(false);
        if c.username.is_empty() && c.password.0.is_empty() {
            return;
        }
        let Some(login) = self.0.flow.borrow().login().cloned() else { return };
        if self.0.login_busy.replace(true) {
            self.trace("Anmeldeskript läuft bereits: zweiter Lauf übersprungen");
            return;
        }
        let first = self.0.flow.borrow_mut().begin();
        match first {
            FlowAction::InjectLogin => self.legacy_login(&login),
            other => {
                self.trace("Anmeldung in Schritten gestartet");
                self.drive(other);
            }
        }
    }

    fn login_strings(&self) -> Option<(String, Zeroizing<String>)> {
        let c = self.0.creds.borrow().clone()?;
        let user = match &c.domain {
            Some(d) if !d.is_empty() && !c.username.contains('@') && !c.username.contains('\\') => format!("{d}\\{}", c.username),
            _ => c.username.clone(),
        };
        let pw = Zeroizing::new(String::from_utf8_lossy(&c.password.0).to_string());
        Some((user, pw))
    }

    fn later(&self, after: Duration, f: impl Fn(&Worker) + 'static) {
        let me = self.clone();
        let block = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| f(&me));
        // SAFETY: einmaliger Zeitgeber im Hauptfaden.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(after.as_secs_f64(), false, &block) };
    }

    fn drive(&self, action: FlowAction) {
        match action {
            FlowAction::InjectLogin => {
                let Some(login) = self.0.flow.borrow().login().cloned() else { return self.0.login_busy.set(false) };
                self.send(FromWorker::Notice("Eingabe wie von Hand kam auf dieser Seite nicht an; es wird der bisherige Weg versucht.".into()));
                self.legacy_login(&login);
            }
            FlowAction::Script(step) => self.run_step(step, 0),
            FlowAction::Type(field, _) => {
                let Some((user, pw)) = self.login_strings() else { return self.0.login_busy.set(false) };
                let text: Zeroizing<String> = match field {
                    Field::User => Zeroizing::new(user),
                    Field::Password => pw,
                };
                self.focus(true);
                for c in text.chars() {
                    self.key_char(c, true);
                    self.key_char(c, false);
                }
                let next = self.0.flow.borrow_mut().typed(&action);
                let next = RefCell::new(Some(next));
                self.later(Duration::from_millis(150), move |me| {
                    if let Some(n) = next.borrow_mut().take() {
                        me.drive(n);
                    }
                });
            }
            FlowAction::PressEnter => {
                self.focus(true);
                self.key(0xff0d, true);
                self.key(0xff0d, false);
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

    fn run_step(&self, step: Step, tries: u32) {
        let Some(login) = self.0.flow.borrow().login().cloned() else { return self.0.login_busy.set(false) };
        let (ulen, plen) = self.login_strings().map(|(u, p)| (u.chars().count(), p.chars().count())).unwrap_or((0, 0));
        let script = step_script(&login, step, ulen, plen);
        if matches!(step, Step::FocusUser | Step::FocusPassword | Step::FocusForEnter) {
            self.focus(true);
        }
        self.eval(&script, move |me, text| {
            if let Some((every, max)) = step_retry(&text) {
                if tries < max {
                    me.later(every, move |me| me.run_step(step, tries + 1));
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

    fn legacy_login(&self, login: &FormLogin) {
        let Some((user, pw)) = self.login_strings() else { return self.0.login_busy.set(false) };
        let pw = Secret::from_bytes(pw.as_bytes().to_vec());
        match login_script(login, &user, &pw) {
            Ok(script) => {
                self.trace("Anmeldeskript gestartet");
                self.run_login(Rc::new(script), 0)
            }
            Err(e) => {
                self.0.login_busy.set(false);
                self.send(FromWorker::Notice(e.to_string()))
            }
        }
    }

    fn check_rejected(&self) {
        self.later(Duration::from_secs(2), |me| {
            me.eval(&presence_script(), |me, text| {
                me.trace(&format!("Prüfung nach dem Abschicken: {text}"));
                let action = me.0.flow.borrow_mut().rejected_check(&text);
                match action {
                    FlowAction::Notice(n) => me.send(FromWorker::Notice(n)),
                    FlowAction::CheckRejected => me.check_rejected(),
                    _ => {}
                }
            });
        });
    }

    fn run_login(&self, script: Rc<Zeroizing<String>>, tries: u32) {
        let again = script.clone();
        self.eval(&script, move |me, text| {
            if text.trim_matches('"') == RESULT_NO_PASSWORD_FIELD && tries < LOGIN_RETRIES {
                let again = again.clone();
                me.later(LOGIN_RETRY_EVERY, move |me| me.run_login(again.clone(), tries + 1));
                return;
            }
            me.0.login_busy.set(false);
            me.trace(&format!("Anmeldeskript nach {} Wiederholungen: {}", tries, text.chars().take(80).collect::<String>()));
            let action = me.0.flow.borrow_mut().script_result(&text);
            if let FlowAction::Notice(n) = action {
                me.send(FromWorker::Notice(n));
            }
        });
    }
}

/// Automatische Ersetzungen von macOS (typografische Anführungszeichen, Gedankenstriche, Textersetzung,
/// Rechtschreibkorrektur) gelten sonst auch in der WebView: Aus `"` würde `„`, in Konfigurationsseiten falsch.
/// Nur für diesen Prozess abgeschaltet (flüchtiger Argument-Bereich, nichts wird gespeichert).
fn no_substitutions() {
    let keys = [
        "NSAutomaticQuoteSubstitutionEnabled",
        "NSAutomaticDashSubstitutionEnabled",
        "NSAutomaticTextReplacementEnabled",
        "NSAutomaticSpellingCorrectionEnabled",
        "NSAutomaticCapitalizationEnabled",
        "NSAutomaticPeriodSubstitutionEnabled",
        "WebAutomaticQuoteSubstitutionEnabled",
        "WebAutomaticDashSubstitutionEnabled",
        "WebAutomaticTextReplacementEnabled",
        "WebAutomaticSpellingCorrectionEnabled",
        "WebContinuousSpellCheckingEnabled",
        "WebGrammarCheckingEnabled",
    ];
    let names: Vec<Retained<NSString>> = keys.iter().map(|k| ns(k)).collect();
    let refs: Vec<&NSString> = names.iter().map(|k| &**k).collect();
    let no: Vec<Retained<AnyObject>> = keys.iter().map(|_| Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_bool(false))))).collect();
    let dict = NSDictionary::from_retained_objects(&refs, &no);
    let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
    // SAFETY: Wörterbuch mit Zeichenketten als Schlüsseln; NSArgumentDomain ist eine Konstante von Foundation.
    unsafe { defaults.setVolatileDomain_forName(&*(Retained::as_ptr(&dict) as *const NSDictionary<NSString, AnyObject>), objc2_foundation::NSArgumentDomain) };
}

/// SecTrustRef mit der Typkennung, die die Objective-C-Laufzeit erwartet.
#[repr(C)]
struct SecTrust {
    _p: [u8; 0],
}

// SAFETY: undurchsichtiger CF-Typ; Kennung wie in den Systemköpfen (`^{__SecTrust=}`).
unsafe impl objc2::encode::RefEncode for SecTrust {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__SecTrust", &[]));
}

/// Nachricht ohne Argumente mit Objekt als Ergebnis, ohne Laufzeitprüfung (für Stellvertreter-Objekte).
///
/// # Safety
/// `obj` muss ein gültiges Objekt sein, das auf `sel` mit einem Objekt (oder nil) antwortet.
unsafe fn raw_id(obj: *const AnyObject, sel: objc2::runtime::Sel) -> *mut AnyObject {
    // SAFETY: objc_msgSend mit der Signatur (id, SEL) -> id.
    let f: unsafe extern "C" fn(*const AnyObject, objc2::runtime::Sel) -> *mut AnyObject = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
    f(obj, sel)
}

fn trace_uri(u: &str) -> String {
    u.split(['?', '#']).next().unwrap_or("").to_string()
}

fn now_ts() -> f64 {
    // Zeit seit dem Systemstart wie bei echten Ereignissen.
    NSDate::now().timeIntervalSinceReferenceDate()
}

/// Kleinster Bereich, in dem sich `new` von `old` unterscheidet (alles, wenn `old` leer ist).
fn changed(old: &[u8], new: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    if old.len() != new.len() {
        return Some((0, 0, w, h));
    }
    let stride = w * 4;
    let rows: Vec<usize> = (0..h).filter(|&r| old[r * stride..(r + 1) * stride] != new[r * stride..(r + 1) * stride]).collect();
    let (top, bottom) = (*rows.first()?, *rows.last()?);
    let (mut left, mut right) = (w, 0);
    for r in top..=bottom {
        let (a, b) = (&old[r * stride..(r + 1) * stride], &new[r * stride..(r + 1) * stride]);
        if let Some(i) = (0..w).find(|&c| a[c * 4..c * 4 + 4] != b[c * 4..c * 4 + 4]) {
            left = left.min(i);
        }
        if let Some(i) = (0..w).rev().find(|&c| a[c * 4..c * 4 + 4] != b[c * 4..c * 4 + 4]) {
            right = right.max(i);
        }
    }
    (right >= left).then_some((left, top, right - left + 1, bottom - top + 1))
}

/// Zeichnet `img` auf weißen Grund in ein Bild mit `w`×`h` Bildpunkten und liefert BGRA (Alpha 255).
fn render_bgra(img: &NSImage, w: u32, h: u32) -> Option<Vec<u8>> {
    let (wi, hi) = (w as isize, h as isize);
    // SAFETY: eigenes Bild mit von AppKit verwaltetem Speicher; Zeichnen im Hauptfaden.
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            wi,
            hi,
            8,
            4,
            true,
            false,
            objc2_app_kit::NSDeviceRGBColorSpace,
            objc2_app_kit::NSBitmapFormat::empty(),
            wi * 4,
            32,
        )?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64));
        NSColor::whiteColor().setFill();
        objc2_app_kit::NSRectFill(rect);
        img.drawInRect(rect);
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        let data = rep.bitmapData();
        if data.is_null() {
            return None;
        }
        let stride = rep.bytesPerRow() as usize;
        let mut out = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h as usize {
            let row = std::slice::from_raw_parts(data.add(y * stride), w as usize * 4);
            for x in 0..w as usize {
                let (r, g, b) = (row[x * 4], row[x * 4 + 1], row[x * 4 + 2]);
                let o = (y * w as usize + x) * 4;
                out[o] = b;
                out[o + 1] = g;
                out[o + 2] = r;
                out[o + 3] = 255;
            }
        }
        Some(out)
    }
}

/// X11-Tastenkennung → (Zeichen für NSEvent, virtueller Tastencode).
fn mac_key(keysym: u32) -> Option<(String, u16)> {
    let fk = |c: u32, code: u16| Some((char::from_u32(c).unwrap_or(' ').to_string(), code));
    match keysym {
        0xff0d | 0xff8d => fk(0x0d, 36),
        0xff08 => fk(0x7f, 51),
        0xff09 => fk(0x09, 48),
        0xff1b => fk(0x1b, 53),
        0xff51 => fk(0xf702, 123),
        0xff53 => fk(0xf703, 124),
        0xff52 => fk(0xf700, 126),
        0xff54 => fk(0xf701, 125),
        0xffff => fk(0xf728, 117),
        0xff50 => fk(0xf729, 115),
        0xff57 => fk(0xf72b, 119),
        0xff55 => fk(0xf72c, 116),
        0xff56 => fk(0xf72d, 121),
        0xffbe..=0xffc9 => {
            const CODES: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
            let i = (keysym - 0xffbe) as usize;
            fk(0xf704 + i as u32, CODES[i])
        }
        0x20..=0x7e | 0xa0..=0xff => Some((char::from_u32(keysym)?.to_string(), 0)),
        k if k & 0xff00_0000 == 0x0100_0000 => Some((char::from_u32(k & 0x00ff_ffff)?.to_string(), 0)),
        _ => None,
    }
}

/// Skript: Was liegt bei (x, y)? Auswahlliste (Pfad, Einträge, Lage), bearbeitbar, Markierung.
fn hit_script(x: i32, y: i32) -> String {
    format!(
        "(function(x,y){{var e=document.elementFromPoint(x,y),r={{}};var t=e;while(t&&t.tagName!='SELECT')t=t.parentElement;\
if(t&&!t.disabled&&!t.multiple&&t.size<=1){{var p=[],n=t;while(n&&n!==document.documentElement){{var i=0,s=n;while((s=s.previousElementSibling))i++;p.unshift(i);n=n.parentElement;}}\
var b=t.getBoundingClientRect();r.select=p.join('/');r.left=b.left;r.bottom=b.bottom;r.options=[];for(var k=0;k<t.options.length;k++){{var o=t.options[k];\
r.options.push({{label:o.label||o.text,disabled:o.disabled,selected:o.selected}});}}}}\
r.editable=!!(e&&(e.isContentEditable||/^(INPUT|TEXTAREA)$/.test(e.tagName)));var sel=window.getSelection();r.selection=!!(sel&&String(sel).length);\
return JSON.stringify(r);}})({x},{y})"
    )
}

/// Skript: Eintrag `index` der Auswahlliste unter `path` wählen und die Seite benachrichtigen.
fn select_script(path: &str, index: u32) -> String {
    let path = serde_json::to_string(path).unwrap_or_default();
    format!(
        "(function(p,i){{var n=document.documentElement;p.split('/').forEach(function(k){{if(n)n=n.children[+k];}});if(!n||n.tagName!='SELECT')return 0;\
if(n.selectedIndex!==i){{n.selectedIndex=i;n.dispatchEvent(new Event('input',{{bubbles:true}}));n.dispatchEvent(new Event('change',{{bubbles:true}}));}}return 1;}})({path},{index})"
    )
}

fn stored_cookie(c: &NSHTTPCookie) -> Option<rj_web::cookies::StoredCookie> {
    let expires = c.expiresDate()?.timeIntervalSince1970() as i64;
    Some(rj_web::cookies::StoredCookie {
        name: c.name().to_string(),
        value: c.value().to_string(),
        domain: c.domain().to_string(),
        path: c.path().to_string(),
        expires,
        secure: c.isSecure(),
        http_only: c.isHTTPOnly(),
        same_site: c.sameSitePolicy().map(|s| s.to_string().to_lowercase()).filter(|s| s == "strict" || s == "none").unwrap_or_else(|| "lax".into()),
    })
}

fn ns_cookie(c: &rj_web::cookies::StoredCookie) -> Option<Retained<NSHTTPCookie>> {
    let mut keys: Vec<Retained<NSString>> = Vec::new();
    let mut vals: Vec<Retained<AnyObject>> = Vec::new();
    let mut put = |k: &str, v: Retained<AnyObject>| {
        keys.push(ns(k));
        vals.push(v);
    };
    put("Name", ns(&c.name).into());
    put("Value", ns(&c.value).into());
    put("Domain", ns(&c.domain).into());
    put("Path", ns(&c.path).into());
    put("Expires", NSDate::dateWithTimeIntervalSince1970(c.expires as f64).into());
    if c.secure {
        put("Secure", ns("TRUE").into());
    }
    if c.http_only {
        put("HttpOnly", ns("TRUE").into());
    }
    put("SameSite", ns(&c.same_site).into());
    let krefs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let dict = NSDictionary::from_retained_objects(&krefs, &vals);
    // SAFETY: Wörterbuch mit Schlüsseln aus NSHTTPCookie (Name, Value, Domain, …).
    unsafe { NSHTTPCookie::cookieWithProperties(&*(Retained::as_ptr(&dict) as *const NSDictionary<objc2_foundation::NSHTTPCookiePropertyKey, AnyObject>)) }
}

/// Security.framework: Kette prüfen und Zertifikat des Servers holen.
mod sec {
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecTrustEvaluateWithError(trust: *mut c_void, error: *mut CFTypeRef) -> bool;
        fn SecTrustCopyCertificateChain(trust: *mut c_void) -> CFTypeRef;
        fn SecCertificateCopyData(cert: CFTypeRef) -> CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFArrayGetCount(a: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(a: CFTypeRef, i: isize) -> CFTypeRef;
        fn CFDataGetLength(d: CFTypeRef) -> isize;
        fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
        fn CFErrorCopyDescription(e: CFTypeRef) -> CFTypeRef;
        fn CFStringGetCString(s: CFTypeRef, buf: *mut i8, len: isize, encoding: u32) -> bool;
    }

    /// Ist die Kette gültig? Sonst die Beschreibung des Fehlers.
    pub fn evaluate(trust: *mut c_void) -> (bool, Option<String>) {
        let mut err: CFTypeRef = std::ptr::null();
        // SAFETY: gültiges SecTrust; der Fehler gehört danach uns.
        let ok = unsafe { SecTrustEvaluateWithError(trust, &mut err) };
        if err.is_null() {
            return (ok, None);
        }
        // SAFETY: Beschreibung des Fehlers als CFString, in einen Puffer kopiert (UTF-8).
        let text = unsafe {
            let d = CFErrorCopyDescription(err);
            let mut buf = vec![0i8; 1024];
            let got = !d.is_null() && CFStringGetCString(d, buf.as_mut_ptr(), buf.len() as isize, 0x0800_0100);
            if !d.is_null() {
                CFRelease(d);
            }
            CFRelease(err);
            got.then(|| std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        };
        (ok, text)
    }

    /// DER des Serverzertifikats (erstes der Kette).
    pub fn leaf_der(trust: *mut c_void) -> Option<Vec<u8>> {
        // SAFETY: Kette und Daten werden kopiert und wieder freigegeben.
        unsafe {
            let chain = SecTrustCopyCertificateChain(trust);
            if chain.is_null() {
                return None;
            }
            let out = (CFArrayGetCount(chain) > 0).then(|| {
                let data = SecCertificateCopyData(CFArrayGetValueAtIndex(chain, 0));
                let v = std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize).to_vec();
                CFRelease(data);
                v
            });
            CFRelease(chain);
            out
        }
    }
}

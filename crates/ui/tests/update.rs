//! Update über das Hauptprogramm gegen eine Attrappe: Prüfen und Installieren als
//! Hintergrundaufgabe, Rückfrage bei offenen Sitzungen. Die Quelle ist im Programm fest
//! GitHub; der Test setzt sie über `source_override` auf die Attrappe.

use std::time::{Duration, Instant};

use rj_testkit::gitea::GiteaMock;
use rj_ui::app::App;
use rj_ui::sessions::UiEvent;
use rj_update::release::{Source, SourceKind};
use rj_update::install;
use rj_update::sign::{self, SIG, SUMS};
#[cfg(not(any(windows, target_os = "macos")))]
use rj_update::{archive, asset_name};
use serde_json::{json, Value};

fn wait_result(app: &mut App, kind: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        for e in app.poll() {
            if let UiEvent::JobResult { kind: k, json, .. } = e {
                if k == kind {
                    return serde_json::from_str(&json).unwrap();
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("kein Ergebnis {kind}");
}

fn edit(app: &mut App, v: Value) -> Value {
    serde_json::from_str(&app.edit(&v.to_string())).unwrap()
}

/// Windows: Die Prüfung nennt die neue Version ohne Windows-Paket in der Veröffentlichung,
/// „Installieren“ liefert nur die Release-Seite; nichts wird ersetzt.
#[cfg(windows)]
#[test]
fn windows_shows_version_and_release_page() {
    let mock = GiteaMock::start("team/remotejoe");
    mock.set_release("v9.0.0", "Änderungen\n- MSI", &[]);
    let mut app = App::new(false);
    app.config_path = None;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(install::main_program()), b"alt").unwrap();
    app.update.dir_override = Some(dir.path().to_path_buf());
    assert_eq!(rj_ui::update::github_source().releases_page().unwrap(), "https://github.com/joeMJ/remotejoe/releases/latest");
    app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });
    let page = format!("{}/team/remotejoe/releases/latest", mock.base);

    assert_eq!(app.update_status()["page_only"], true);
    edit(&mut app, json!({"op": "update_check"}));
    let r = wait_result(&mut app, "update_check");
    assert_eq!(r["state"], "newer", "{r}");
    assert_eq!(r["found"]["version"], "9.0.0");
    assert_eq!(r["found"]["notes"], "Änderungen\n- MSI");
    assert_eq!(r["page"], page);
    assert_eq!(app.update_status()["found"]["version"], "9.0.0");

    let r = edit(&mut app, json!({"op": "update_install", "confirm": true}));
    assert_eq!(r, json!({"state": "page", "url": page}));
    assert_eq!(std::fs::read(dir.path().join(install::main_program())).unwrap(), b"alt");
}

/// Windows, als MSI installiert: Die Prüfung wählt die MSI; geladen wird nur, was die signierte `SHA256SUMS`
/// bestätigt und was mit dem Zertifikat des Herausgebers signiert ist. Jede fehlgeschlagene Prüfung lässt keine
/// MSI liegen und nichts bereit zur Installation. Eine Veröffentlichung ohne MSI führt zur Release-Seite.
/// Mit `RJ_TEST_SIGNED_MSI` (eine signierte MSI, z. B. aus `scripts/build-msi.ps1`) wird auch der gute Weg geprüft.
#[cfg(windows)]
#[test]
fn windows_msi_update_is_verified_before_it_is_offered() {
    let key = sign::generate().unwrap();
    let mock = GiteaMock::start("team/remotejoe");
    let msi = rj_update::msi::msi_name("9.0.0");
    let set = |data: &[u8], listed: &[u8]| {
        let sums = sign::sums_text(&[(msi.clone(), sign::sha256_hex(listed))]);
        let mut st = mock.state.lock().unwrap();
        st.files.insert(msi.clone(), data.to_vec());
        st.files.insert(SUMS.into(), sums.clone().into_bytes());
        st.files.insert(SIG.into(), sign::sign(&key, sums.as_bytes()).into_bytes());
    };
    let mut app = App::new(false);
    app.config_path = None;
    app.update.msi_override = Some(true);
    app.update.key_override = Some(sign::public_key_text(&key.verifying_key()));
    app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });
    assert_eq!(app.update_status()["msi"], true);
    assert!(edit(&mut app, json!({"op": "update_apply", "confirm": true}))["error"].is_string(), "ohne geprüfte MSI nichts zu installieren");
    let path = rj_update::msi::download_dir().join(&msi);
    let check = |app: &mut App| {
        edit(app, json!({"op": "update_check"}));
        wait_result(app, "update_check")
    };
    let download = |app: &mut App| {
        assert_eq!(edit(app, json!({"op": "update_install"}))["state"], "downloading");
        wait_result(app, "update_install")
    };

    // Unsigniert, aber in der Liste: Authenticode lehnt ab.
    set(b"keine echte MSI", b"keine echte MSI");
    mock.set_release("v9.0.0", "Neu", &[&msi, SUMS, SIG]);
    let r = check(&mut app);
    assert_eq!((r["state"].as_str(), r["msi"].as_bool()), (Some("newer"), Some(true)), "{r}");
    assert_eq!(r["found"]["archive"], msi);
    let r = download(&mut app);
    assert_eq!(r["state"], "error", "{r}");
    assert!(r["error"].as_str().unwrap().contains("Authenticode"), "{r}");
    assert!(!path.exists() && app.update_status()["ready"].is_null());

    // Prüfsumme passt nicht zur Liste.
    set(b"veraendert", b"keine echte MSI");
    let r = download(&mut app);
    assert!(r["error"].as_str().unwrap().contains("Prüfsumme"), "{r}");
    assert!(!path.exists());

    // Veröffentlichung ohne MSI: Release-Seite.
    mock.set_release("v9.0.0", "Neu", &[SUMS, SIG]);
    let r = check(&mut app);
    assert!(r["no_msi"].is_string() && r["page"].is_string(), "{r}");
    assert_eq!(edit(&mut app, json!({"op": "update_install"}))["state"], "page");

    // Guter Weg mit einer echten, signierten MSI (optional).
    let Some(signed) = std::env::var_os("RJ_TEST_SIGNED_MSI").filter(|p| std::path::Path::new(p).is_file()) else {
        eprintln!("ÜBERSPRUNGEN (guter Weg): RJ_TEST_SIGNED_MSI nicht gesetzt");
        return;
    };
    let data = std::fs::read(signed).unwrap();
    set(&data, &data);
    mock.set_release("v9.0.0", "Neu", &[&msi, SUMS, SIG]);
    check(&mut app);
    let r = download(&mut app);
    assert_eq!(r["state"], "ready", "{r}");
    assert_eq!(app.update_status()["ready"], "9.0.0");
    assert_eq!(app.update_status()["progress"].as_u64(), Some(data.len() as u64));
    assert_eq!(std::fs::read(&path).unwrap(), data);
    // Offene Sitzung: erst Rückfrage; installiert wird hier nicht (das beendet remotejoe).
    app.sessions.open_demo_frame("rdp-001", 8, 8, 1);
    assert_eq!(edit(&mut app, json!({"op": "update_apply"}))["state"], "confirm");
    let _ = std::fs::remove_file(&path);
}

// Unter Windows und macOS ersetzt sich das Programm nicht selbst (nur Release-Seite, siehe `PAGE_ONLY`).
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn check_and_install_from_the_fixed_source() {
    let (dir, mock, mut app, target, _) = install_fixture();

    // Die Quelle ist fest GitHub; im Status steht keine Quelle zur Auswahl mehr.
    let st = app.update_status();
    assert!(st.get("source").is_none() && st.get("repo").is_none() && st.get("token_entry").is_none(), "{st}");
    assert_eq!(rj_ui::update::github_source().repo, "joeMJ/remotejoe");
    assert_eq!(rj_ui::update::github_source().kind, SourceKind::Github);
    // Nur die Prüfung beim Start ist einstellbar.
    let r = edit(&mut app, json!({"op": "update_settings", "check_on_start": true, "source": "gitea", "repo": "fremd/repo"}));
    assert_eq!(r["check_on_start"], true, "{r}");
    assert!(app.config.update.check_on_start);
    // Proxy: Rechner:Port wird geprüft; „auto“ wird als leer (Vorgabe) gespeichert.
    assert!(edit(&mut app, json!({"op": "update_settings", "proxy": "proxy:keinport"}))["error"].is_string());
    assert_eq!(edit(&mut app, json!({"op": "update_settings", "proxy": "proxy.example:3128"}))["proxy"], "proxy.example:3128");
    assert_eq!(edit(&mut app, json!({"op": "update_settings", "proxy": "none"}))["proxy"], "none");
    assert_eq!(edit(&mut app, json!({"op": "update_settings", "proxy": "auto"}))["proxy"], "");
    // Die Vorführquelle gibt es nur im Vorführbetrieb.
    assert!(edit(&mut app, json!({"op": "update_demo_source", "base_url": mock.base}))["error"].is_string());
    app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });

    edit(&mut app, json!({"op": "update_check"}));
    let r = wait_result(&mut app, "update_check");
    assert_eq!(r["state"], "newer", "{r}");
    assert_eq!(r["found"]["version"], "9.0.0");
    assert_eq!(r["found"]["notes"], "Änderungen\n- Update-Tab");
    assert!(mock.state.lock().unwrap().requests.iter().any(|(p, h)| p.ends_with("/releases/latest") && !h.iter().any(|(k, _)| k == "authorization")), "keine Zugangsdaten an die Quelle");

    // Offene Sitzung: erst Bestätigung.
    app.sessions.open_demo_frame("rdp-001", 8, 8, 1);
    let r = edit(&mut app, json!({"op": "update_install"}));
    assert_eq!(r["state"], "confirm", "{r}");
    assert_eq!(std::fs::read(target.join(install::main_program())).unwrap(), b"alt");
    edit(&mut app, json!({"op": "update_install", "confirm": true}));
    let r = wait_result(&mut app, "update_install");
    assert_eq!(r["state"], "installed", "{r}");
    assert_eq!(std::fs::read(target.join(install::main_program())).unwrap(), b"neu");
    assert_eq!(std::fs::read(dir.path().join("remotejoe.alt").join(install::main_program())).unwrap(), b"alt");
}

#[cfg(not(any(windows, target_os = "macos")))]
fn install_fixture() -> (tempfile::TempDir, GiteaMock, App, std::path::PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    // Paket 9.0.0 mit eigenem Testschlüssel.
    let key = sign::generate().unwrap();
    let prog = tempfile::tempdir().unwrap();
    std::fs::write(prog.path().join(install::main_program()), b"neu").unwrap();
    let data = archive::pack_tar_zst(prog.path()).unwrap();
    let name = asset_name("9.0.0", &rj_update::platform());
    let sums = sign::sums_text(&[(name.clone(), sign::sha256_hex(&data))]);
    let mock = GiteaMock::start("team/remotejoe");
    {
        let mut st = mock.state.lock().unwrap();
        st.files.insert(name.clone(), data);
        st.files.insert(SUMS.into(), sums.clone().into_bytes());
        st.files.insert(SIG.into(), sign::sign(&key, sums.as_bytes()).into_bytes());
    }
    mock.set_release("v9.0.0", "Änderungen\n- Update-Tab", &[&name, SUMS, SIG]);

    let (mut app, _, _) = rj_ui::testing::app_with_vault(dir.path());
    app.config_path = None;
    let target = dir.path().join("remotejoe");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join(install::main_program()), b"alt").unwrap();
    app.update.dir_override = Some(target.clone());
    app.update.key_override = Some(sign::public_key_text(&key.verifying_key()));

    (dir, mock, app, target, name)
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn maintenance_install_idle_success_error_and_cancel() {
    use std::time::SystemTime;
    for outcome in ["installed", "error", "cancel"] {
        let (_dir, mock, mut app, target, name) = install_fixture();
        app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });
        app.update_check().unwrap();
        assert!(!app.maintenance_active());
        assert_eq!(wait_result(&mut app, "update_check")["state"], "newer");
        let session = app.sessions.open_demo_frame("demo", 8, 8, 1);
        // Die lokale Quelle hält den Abruf bis nach der Fälligkeit an.
        let mut source = mock.state.lock().unwrap();
        if outcome == "error" {
            source.files.get_mut(&name).unwrap()[0] ^= 1;
        }
        let minute = Duration::from_secs(60);
        let real_time = outcome == "installed" && std::env::var_os("RJ_TEST_IDLE_REAL").is_some();
        let start = Instant::now();
        if real_time {
            app.idle = rj_ui::idle::IdleWatch::new(1, start, SystemTime::now());
            // Erst kurz vor der Frist installieren, damit die Quelle nicht in einen Netzwerk-Timeout läuft.
            std::thread::sleep(Duration::from_secs(58));
            app.poll();
            assert!(!app.locked);
        }
        app.update_install(true).unwrap();
        eprintln!("{outcome}: Start {:?}", start.elapsed());
        assert!(app.maintenance_active());
        assert!(app.lock(true).is_err());
        if real_time {
            std::thread::sleep(minute.saturating_sub(start.elapsed()));
        } else {
            app.idle = rj_ui::idle::IdleWatch::new(1, Instant::now() - minute, SystemTime::now() - minute);
        }
        app.poll();
        eprintln!("{outcome}: Leerlauf fällig {:?}", start.elapsed());
        assert!(!app.locked && app.vault.is_some());
        assert!(!app.sessions.stopped_on_lock(session));
        app.activity();
        if outcome == "cancel" {
            assert_eq!(app.update_cancel()["cancelled"], true);
        }
        let released = Instant::now();
        drop(source);
        let mut locks = 0;
        let mut result = None;
        while result.is_none() || !app.locked {
            assert!(released.elapsed() < Duration::from_secs(20));
            for event in app.poll() {
                match event {
                    UiEvent::Locked { .. } => {
                        assert!(!app.maintenance_active());
                        eprintln!("{outcome}: gesperrt {:?}", start.elapsed());
                        locks += 1;
                    }
                    UiEvent::JobResult { kind, json, .. } if kind == "update_install" => {
                        result = Some(serde_json::from_str::<Value>(&json).unwrap());
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(locks, 1);
        assert!(app.vault.is_none() && app.sessions.stopped_on_lock(session));
        assert_eq!(result.unwrap()["state"], if outcome == "installed" { "installed" } else { "error" });
        let expected = if outcome == "installed" { b"neu" } else { b"alt" };
        assert_eq!(std::fs::read(target.join(install::main_program())).unwrap(), expected);
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn maintenance_parallel_install_and_configuration() {
    use rj_plugin_api::{Host, HostSharedExt, Maintenance};
    use std::sync::mpsc;
    use std::time::SystemTime;
    for config_first in [true, false] {
        let (dir, mock, mut app, target, _) = install_fixture();
        app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });
        app.update_check().unwrap();
        assert_eq!(wait_result(&mut app, "update_check")["state"], "newer");
        let source = mock.state.lock().unwrap();
        let start = Instant::now();
        app.update_install(true).unwrap();
        let shared = app.shared();
        let job = shared.job_begin("Konfiguration");
        let config = Maintenance::begin(&shared);
        let path = dir.path().join("setup.toml");
        let file = path.clone();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _guard = config;
            let mut cfg = rj_core::config::Config::default();
            cfg.security.lock_after_idle_mins = 7;
            cfg.save(&file).unwrap();
            rx.recv_timeout(Duration::from_secs(25)).unwrap();
            assert!(shared.job_cancelled(job));
            shared.job_end(job);
        });
        eprintln!("Start beider Aufgaben {:?}", start.elapsed());
        let minute = Duration::from_secs(60);
        app.idle = rj_ui::idle::IdleWatch::new(1, Instant::now() - minute, SystemTime::now() - minute);
        app.poll();
        assert!(!app.locked);
        eprintln!("Leerlauf fällig {:?}", start.elapsed());
        assert!(app.jobs.cancel(job));
        let finish_config = move || {
            tx.send(()).unwrap();
            worker.join().unwrap();
            assert_eq!(rj_core::config::Config::load(&path).unwrap().security.lock_after_idle_mins, 7);
            eprintln!("Konfiguration beendet {:?}", start.elapsed());
        };
        let finish_install = move |app: &mut App| {
            drop(source);
            let mut locks = 0;
            loop {
                assert!(start.elapsed() < Duration::from_secs(20));
                let mut done = false;
                for e in app.poll() {
                    match e {
                        UiEvent::Locked { .. } => locks += 1,
                        UiEvent::JobResult { kind, json, .. } if kind == "update_install" => {
                            assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["state"], "installed");
                            done = true;
                        }
                        _ => {}
                    }
                }
                if done { break; }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(std::fs::read(target.join(install::main_program())).unwrap(), b"neu");
            eprintln!("Installation beendet {:?}", start.elapsed());
            locks
        };
        let still_active = |app: &mut App| {
            app.activity();
            app.poll();
            assert!(app.maintenance_active() && !app.locked && app.lock(true).is_err());
        };
        let locks = if config_first {
            finish_config();
            still_active(&mut app);
            finish_install(&mut app)
        } else {
            assert_eq!(finish_install(&mut app), 0);
            still_active(&mut app);
            finish_config();
            app.poll().iter().filter(|e| matches!(e, UiEvent::Locked { .. })).count()
        };
        assert_eq!(locks, 1);
        eprintln!("Gesperrt {:?}", start.elapsed());
        assert!(app.locked && app.vault.is_none());
        assert!(!app.poll().iter().any(|e| matches!(e, UiEvent::Locked { .. })));
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn maintenance_search_allows_manual_and_idle_lock() {
    for auto in [false, true] {
        let (_dir, mock, mut app, _, _) = install_fixture();
        app.update.source_override = Some(Source { kind: SourceKind::Gitea, base_url: mock.base.clone(), repo: "team/remotejoe".into() });
        let source = mock.state.lock().unwrap();
        app.update_check().unwrap();
        assert!(!app.maintenance_active());
        if auto {
            let minute = Duration::from_secs(60);
            app.idle = rj_ui::idle::IdleWatch::new(1, Instant::now() - minute, std::time::SystemTime::now() - minute);
            assert!(app.poll().iter().any(|e| matches!(e, UiEvent::Locked { .. })));
        } else {
            app.lock(true).unwrap();
        }
        assert!(app.locked && app.vault.is_none());
        drop(source);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !app.jobs.is_empty() {
            assert!(Instant::now() < deadline);
            app.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

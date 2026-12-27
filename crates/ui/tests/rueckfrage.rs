//! Host-Schlüssel-Rückfrage: ohne Antwort wird nach Ablauf der Frist
//! abgelehnt, beim Schließen der Sitzung ebenfalls. Gegen einen lokalen sshd
//! (OpenSSH, ohne Root-Rechte) mit leerer Liste bekannter Host-Schlüssel.

use std::time::{Duration, Instant};

use rj_core::{CredentialRef, Folder, Index, Node, Protocol, Secret, Target};
use rj_kdbx::{CredentialData, KdfChoice, MasterKey, Vault};
use rj_ui::app::App;
use rj_ui::sessions::{Manager, Reconnect, UiEvent};

fn wait(app: &mut App, what: &str, mut f: impl FnMut(&UiEvent) -> bool) -> UiEvent {
    let start = Instant::now();
    loop {
        for e in app.poll() {
            if f(&e) {
                return e;
            }
        }
        assert!(start.elapsed() < Duration::from_secs(30), "Zeitüberschreitung: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn host_key_question_rejects_on_timeout_and_on_close() {
    let sshd = match rj_testkit::sshd::Sshd::start_without_login() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ÜBERSPRUNGEN: {}", e.0);
            return;
        }
    };
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    let mut vault = Vault::create(&dir.path().join("t.kdbx"), MasterKey::password("pw"), KdfChoice::Weak, rj_core::config::IndexStorage::KdbxCustomData);
    let entry = vault
        .add_credential(CredentialData {
            title: "Testkonto".into(),
            username: rj_testkit::sshd::USER.into(),
            password: Secret::from_str_exact(rj_testkit::sshd::PASSWORD),
            ..Default::default()
        })
        .unwrap();
    let mut idx = Index::default();
    let mut f = Folder::new("Rückfrage");
    f.settings.credentials.insert("default".into(), CredentialRef { entry, last_title: Some("Testkonto".into()) });
    let mut t = Target::new("ziel", Protocol::Ssh, "127.0.0.1");
    t.port = Some(sshd.port);
    let tid = t.id;
    f.children.push(Node::Target(t));
    idx.root.children.push(Node::Folder(f));
    let mut app = App::new(false);
    app.index = idx;
    app.vault = Some(vault);
    let workers = rj_testkit::worker_dir();
    app.sessions = Manager::new(workers, Reconnect { auto: false, max: Duration::from_secs(60) });
    app.sessions.question_timeout = Duration::from_secs(2);

    // 1. Keine Antwort: nach der Frist abgelehnt, Verbindung scheitert.
    let r = app.connect(tid, None, false, 80, 24);
    assert!(r.contains("session"), "{r}");
    let q = wait(&mut app, "Rückfrage", |e| matches!(e, UiEvent::Question { .. }));
    let UiEvent::Question { s, info, timeout_secs, .. } = q else { unreachable!() };
    assert_eq!(timeout_secs, 2);
    assert_eq!(info.kind, "hostkey");
    assert!(info.fingerprint.starts_with("SHA256:") && info.fingerprint.len() > 40, "{info:?}");
    assert!(!info.key_type.is_empty() && info.previous.is_none());
    let asked = Instant::now();
    let closed = wait(&mut app, "Frist", |e| matches!(e, UiEvent::QuestionClosed { .. }));
    assert!(matches!(&closed, UiEvent::QuestionClosed { s: cs, reason, .. } if *cs == s && reason == "timeout"), "{closed:?}");
    assert!(asked.elapsed() >= Duration::from_millis(1900));
    wait(&mut app, "Abbruch", |e| matches!(e, UiEvent::State { s: es, state, .. } if *es == s && state == "failed"));
    // Eine späte Zustimmung wirkt nicht mehr.
    app.sessions.answer(s, 1, true);
    assert_eq!(app.sessions.open_questions(), 0);
    assert!(app.index.trusted.is_empty(), "nichts gespeichert");
    app.close_session(s);

    // 2. Sitzung (Tab) schließen während der Rückfrage: abgelehnt.
    app.sessions.question_timeout = Duration::from_secs(60);
    let r = app.connect(tid, None, false, 80, 24);
    assert!(r.contains("session"), "{r}");
    let UiEvent::Question { s, .. } = wait(&mut app, "zweite Rückfrage", |e| matches!(e, UiEvent::Question { .. })) else { unreachable!() };
    app.close_session(s);
    let closed = wait(&mut app, "Schließen", |e| matches!(e, UiEvent::QuestionClosed { .. }));
    assert!(matches!(&closed, UiEvent::QuestionClosed { reason, .. } if reason == "closed"), "{closed:?}");
    assert_eq!(app.sessions.open_questions(), 0);
    assert!(app.index.trusted.is_empty(), "nichts gespeichert");
    app.close_session(s);

    // 3. Annehmen: Der Eintrag liegt in der Schlüsseldatenbank, das nächste Verbinden fragt nicht mehr.
    // (Der Testserver lehnt jede Anmeldung ab; geprüft wird nur der Schlüssel davor.)
    let connected = |app: &mut App, what: &str, s| {
        let e = wait(app, what, |e| matches!(e, UiEvent::Question { .. }) || matches!(e, UiEvent::State { s: es, state, .. } if *es == s && state == "failed"));
        assert!(matches!(&e, UiEvent::State { detail, .. } if detail.contains("Anmeldung")), "{what}: {e:?}");
    };
    app.connect(tid, None, false, 80, 24);
    let UiEvent::Question { s, q, info, .. } = wait(&mut app, "dritte Rückfrage", |e| matches!(e, UiEvent::Question { .. })) else { unreachable!() };
    app.sessions.answer(s, q, true);
    connected(&mut app, "Verbindung", s);
    app.poll();
    assert_eq!(app.index.trusted.len(), 1);
    let e = &app.index.trusted[0];
    assert_eq!((e.host.as_str(), e.port, &e.fingerprint, &e.algorithm), ("127.0.0.1", sshd.port, &info.fingerprint, &info.key_type));
    assert!(!e.accepted.is_empty());
    assert_eq!(app.vault.as_ref().unwrap().index().index.trusted, app.index.trusted);
    app.close_session(s);
    let r: serde_json::Value = serde_json::from_str(&app.connect(tid, None, false, 80, 24)).unwrap();
    connected(&mut app, "ohne Rückfrage", r["session"].as_u64().unwrap() as _);
    app.close_session(r["session"].as_u64().unwrap() as _);

    // 4. Gesperrt, während die Rückfrage offen ist: Die Zustimmung gilt nur für diese Verbindung, mit Hinweis.
    app.index.trusted.clear();
    app.connect(tid, None, false, 80, 24);
    let UiEvent::Question { s, q, .. } = wait(&mut app, "vierte Rückfrage", |e| matches!(e, UiEvent::Question { .. })) else { unreachable!() };
    app.trust.clear();
    app.sessions.answer(s, q, true);
    let mut hint = false;
    wait(&mut app, "Verbindung ohne Speichern", |e| {
        hint |= matches!(e, UiEvent::TrustOnce {});
        matches!(e, UiEvent::State { s: es, state, detail } if *es == s && state == "failed" && detail.contains("Anmeldung"))
    });
    assert!(hint && app.index.trusted.is_empty());
}

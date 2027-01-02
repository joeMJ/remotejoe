//! Web-Worker: WebView ohne eigenes sichtbares Fenster. Unter Linux rendert
//! WebKitGTK in ein `GtkOffscreenWindow`; nach jeder Änderung („damage“)
//! wird der geänderte Bereich in den versiegelten Bildspeicher kopiert, den
//! das Hauptfenster wie bei RDP und VNC im Tab der Sitzung anzeigt. Eingaben
//! aus dem Hauptfenster werden als GDK-Ereignisse an die WebView gegeben.
//! Eigenes Profil je Ziel, Formular-Anmeldung per Skript.

/// Pro Web-Sitzung nur das abgelehnte Ziel merken, niemals eine Vertrauensentscheidung.
/// Die Ablehnungsseite selbst hat keine nutzbare Adresse für „Neu laden“.
#[derive(Default)]
struct RejectedNavigation(std::cell::RefCell<Option<String>>);

impl RejectedNavigation {
    fn reject(&self, uri: String) {
        self.0.replace(rj_web::check_url(&uri).is_ok_and(|url| url.https).then_some(uri));
    }

    fn clear(&self) {
        self.0.replace(None);
    }

    // WebView2 kann nach dem Abbruch noch einen generischen Fehler oder eine
    // leere Source melden. Nur den Dienst anzeigen, nie Pfad oder Query.
    #[cfg(any(windows, test))]
    fn notice(&self) -> Option<String> {
        let uri = self.0.borrow();
        let host = rj_web::AcceptedCerts::key_of_url(uri.as_deref()?)?;
        Some(format!("{host}: Zertifikat abgelehnt"))
    }

    #[cfg(any(windows, test))]
    fn status_error(&self, error: &Option<String>) -> Option<String> {
        self.notice().or_else(|| error.clone())
    }

    fn retry(&self, action: rj_web::NavAction) -> Option<String> {
        self.0.take().filter(|_| action == rj_web::NavAction::Reload)
    }
}

#[cfg(test)]
#[test]
fn rejected_navigation_is_only_retried_once_and_only_on_reload() {
    use rj_web::NavAction::*;
    let retry = RejectedNavigation::default();
    let uri = "https://example.test:4343/login?q=1";
    retry.reject(uri.into());
    let late = Some("Verbindung abgebrochen".to_string());
    for error in [&None, &late] {
        assert_eq!(retry.status_error(error).as_deref(), Some("example.test:4343: Zertifikat abgelehnt"));
    }
    assert_eq!(retry.retry(Reload).as_deref(), Some(uri));
    assert_eq!(retry.status_error(&None), None);
    assert_eq!(retry.status_error(&late), late);
    assert_eq!(retry.retry(Reload), None);
    for action in [Back, Forward, Stop] {
        retry.reject(uri.into());
        assert_eq!(retry.retry(action), None);
        assert_eq!(retry.retry(Reload), None);
    }
    retry.reject(uri.into());
    retry.clear();
    assert_eq!(retry.retry(Reload), None);
    retry.reject("about:blank".into());
    assert_eq!(retry.retry(Reload), None);
}

#[cfg(target_os = "linux")]
mod offscreen;
#[cfg(windows)]
mod webview2;

#[cfg(target_os = "linux")]
fn main() {
    offscreen::run();
}

/// Windows: WebView2 als Kindfenster im Tab-Bereich des Hauptfensters (siehe `webview2.rs`).
#[cfg(windows)]
fn main() {
    webview2::run();
}

/// macOS: WKWebView in einem Fenster ohne Bildschirmplatz, Bild im geteilten Speicher (siehe `macos.rs`).
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

/// Andere Systeme: noch nicht umgesetzt; der Worker meldet das, statt ein eigenes Fenster zu öffnen.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn main() {
    use std::time::Duration;

    use rj_ipc::worker::WorkerLink;
    use rj_ipc::*;

    let mut link = match WorkerLink::stdio("web", Duration::from_secs(2)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Kanal nicht verfügbar: {e}");
            std::process::exit(2);
        }
    };
    loop {
        match link.recv() {
            Ok(ToWorker::Connect(_)) => {
                let _ = link.sender.send(&FromWorker::State(SessionState::Failed {
                    reason: "Web-Ziele werden auf diesem System noch nicht im Tab angezeigt.".into(),
                }));
            }
            Ok(ToWorker::Ping) => {
                let _ = link.sender.send(&FromWorker::Pong);
            }
            Ok(ToWorker::Shutdown) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

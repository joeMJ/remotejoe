//! SSH-Worker: ein Prozess je Sitzung. Kanal zum Hauptprozess über die
//! Standardkanäle (siehe `rj_ipc`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rj_core::Secret;
use rj_ipc::worker::WorkerLink;
use rj_ipc::{ConnectRequest, CredentialPayload, FromWorker, InputEvent, SessionState, ToWorker};
use rj_ssh::client::{Auth, Shell, ShellEvent, SshConnection, SshParams};
use rj_ssh::host::{watchdog_limit, HostOut, TermHost};
use rj_ssh::known_hosts::KnownHosts;
use rj_ssh::terminal::osc52_policy;
use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};

/// Optionen aus dem Index (JSON).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Options {
    term: Option<String>,
    known_hosts: Option<String>,
    /// Angenommene Host keys aus der Schlüsseldatenbank; neue meldet der Hilfsprozess zurück.
    trust: Vec<rj_core::TrustEntry>,
    /// Ziel hinter einem Tunnel: Host-Schlüssel wird unter diesem Namen (`host:port`) geprüft.
    host_key_alias: Option<String>,
    /// Ältere, unsichere Verfahren zusätzlich anbieten (Option am Ziel).
    legacy_algorithms: bool,
    /// Zugelassene Stufe älterer Verfahren laut Einstellungen (0 keine, 1 ältere, 2 auch sehr alte); Vorgabe 0.
    legacy_allowed: u8,
    /// Telnet statt SSH (Zieltyp Telnet, unverschlüsselt).
    telnet: bool,
    /// Serielle Konsole statt SSH: `host` ist der Name der Schnittstelle, die Parameter stehen in denselben Optionen.
    serial: bool,
}

fn main() {
    // Für Tests: meldet, ob die Testschalter eingebaut sind (nie im Auslieferungsbau).
    if std::env::args().any(|a| a == "--build-info") {
        println!("test-hooks={}", cfg!(feature = "test-hooks"));
        return;
    }
    let mut link = match WorkerLink::stdio("ssh", Duration::from_secs(2)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Kanal nicht verfügbar: {e}");
            std::process::exit(2);
        }
    };
    let sender = link.sender.clone();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("Laufzeit");
    let (tx, rx) = mpsc::unbounded_channel::<ToWorker>();
    // Lesefaden: Nachrichten des Hauptprozesses in die Laufzeit geben.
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
    rt.block_on(run(rx, sender));
}

async fn run(mut rx: mpsc::UnboundedReceiver<ToWorker>, out: rj_ipc::worker::Sender) {
    let send = |m: FromWorker| {
        let _ = out.send(&m);
    };
    let mut request: Option<ConnectRequest> = None;
    let mut creds: Option<CredentialPayload> = None;
    let mut conn: Option<SshConnection> = None;
    let mut shell: Option<Shell> = None;
    let (ask_tx, mut ask_rx) = mpsc::unbounded_channel();
    let mut pending: HashMap<u32, oneshot::Sender<rj_ssh::client::HostKeyAnswer>> = HashMap::new();
    let mut next_q = 1u32;
    let mut connecting: Option<tokio::task::JoinHandle<Result<(Option<SshConnection>, Shell, bool), String>>> = None;
    let mut host = TermHost::default();
    // Hängt der Emulator, endet der Worker; der Supervisor meldet die Sitzung als abgestürzt.
    host.watchdog().spawn(watchdog_limit(), || {
        eprintln!("Terminal reagiert nicht mehr; Worker wird beendet");
        std::process::abort()
    });

    // Nachrichten des Terminals an die Oberfläche, Antworten und eingefügten Text ans Ziel.
    async fn deliver(out: HostOut, shell: &Option<Shell>, send: &impl Fn(FromWorker)) {
        for m in out.msgs {
            send(FromWorker::Term(m));
        }
        if !out.to_target.is_empty() {
            if let Some(s) = shell {
                let _ = s.write(&out.to_target).await;
            }
        }
    }

    loop {
        let snapshot_wait = host.wait(Instant::now());
        tokio::select! {
            _ = async { tokio::time::sleep(snapshot_wait.unwrap_or_default()).await }, if snapshot_wait.is_some() => {
                if let Some(m) = host.poll(Instant::now()) {
                    send(FromWorker::Term(m));
                }
            }
            msg = rx.recv() => {
                let Some(msg) = msg else { break };
                match msg {
                    ToWorker::Connect(r) => {
                        host.reset(r.width as usize, r.height as usize, osc52_policy(&r.options_json));
                        request = Some(r);
                        shell = None;
                        conn = None;
                    }
                    ToWorker::Credentials(c) => creds = Some(c),
                    ToWorker::Answer { question, accept } => {
                        if let Some(tx) = pending.remove(&question) {
                            let _ = tx.send(accept.into());
                        }
                    }
                    ToWorker::AnswerOnce { question } => {
                        if let Some(tx) = pending.remove(&question) {
                            let _ = tx.send(rj_ssh::client::HostKeyAnswer::AcceptOnce);
                        }
                    }
                    ToWorker::Input(InputEvent::Bytes(b)) => {
                        if let Some(s) = &shell { let _ = s.write(&b).await; }
                    }
                    ToWorker::Input(InputEvent::Text(t)) => {
                        if let Some(s) = &shell { let _ = s.write(t.as_bytes()).await; }
                    }
                    ToWorker::Input(_) => {}
                    ToWorker::Resize { width, height } => {
                        let out = host.resize(width as usize, height as usize, Instant::now());
                        deliver(out, &shell, &send).await;
                        if let Some(s) = &shell { let _ = s.resize(width, height).await; }
                    }
                    ToWorker::Term(cmd) => {
                        let out = host.command(cmd, Instant::now());
                        deliver(out, &shell, &send).await;
                    }
                    ToWorker::Ping => send(FromWorker::Pong),
                    ToWorker::Shutdown => {
                        if let Some(s) = &shell { s.close().await; }
                        if let Some(c) = &conn { c.disconnect().await; }
                        break;
                    }
                    ToWorker::Clipboard(_) | ToWorker::Custom(_) => {}
                }
                // Verbindungsaufbau starten, sobald Auftrag und Zugangsdaten da sind.
                if connecting.is_none() && shell.is_none() && request.is_some() && creds.is_some() {
                    if let (Some(r), Some(c)) = (request.take(), creds.take()) {
                        send(FromWorker::State(SessionState::Connecting));
                        let (ask, report) = (ask_tx.clone(), out.clone());
                        connecting = Some(tokio::spawn(async move { establish(r, c, ask, report).await }));
                    }
                }
            }
            q = ask_rx.recv() => {
                if let Some((q, reply)) = q {
                    let id = next_q;
                    next_q += 1;
                    pending.insert(id, reply);
                    send(FromWorker::Question { id, text: q.text(), detail: q.detail(), info: q.info() });
                }
            }
            res = async { connecting.as_mut().unwrap().await }, if connecting.is_some() => {
                connecting = None;
                match res {
                    Ok(Ok((c, s, legacy_retry))) => {
                        if legacy_retry {
                            send(FromWorker::Log("Ältere SSH-Verfahren verwendet: der Schlüsselaustausch mit den üblichen ist gescheitert".into()));
                        }
                        conn = c;
                        shell = Some(s);
                        send(FromWorker::State(SessionState::Connected));
                    }
                    Ok(Err(e)) => send(FromWorker::State(SessionState::Failed { reason: e })),
                    Err(e) => send(FromWorker::State(SessionState::Failed { reason: e.to_string() })),
                }
            }
            ev = async { shell.as_mut().unwrap().events.recv().await }, if shell.is_some() => {
                match ev {
                    Some(ShellEvent::Data(d)) => {
                        let out = host.feed(&d);
                        deliver(out, &shell, &send).await;
                        // Bei dauernder Ausgabe kommt der Zeitgeber nicht zum Zug: fälligen Schnappschuss hier senden.
                        if let Some(m) = host.poll(Instant::now()) {
                            send(FromWorker::Term(m));
                        }
                        // Rohbytes nur, solange ein Makro mitliest.
                        if host.tap() {
                            send(FromWorker::Output(d));
                        }
                    }
                    Some(ShellEvent::Exit(code)) => send(FromWorker::Log(format!("Shell beendet mit Code {code}"))),
                    Some(ShellEvent::Ended) => {
                        shell = None;
                        conn = None;
                        send(FromWorker::State(SessionState::Ended { reason: "Sitzung am Ziel beendet".into() }));
                    }
                    Some(ShellEvent::Closed) | None => {
                        shell = None;
                        conn = None;
                        send(FromWorker::State(SessionState::Disconnected { reason: "Verbindung beendet".into() }));
                    }
                }
            }
        }
    }
}

async fn establish(
    r: ConnectRequest,
    c: CredentialPayload,
    ask: rj_ssh::client::HostKeyAsk,
    report: rj_ipc::worker::Sender,
) -> Result<(Option<SshConnection>, Shell, bool), String> {
    let opts: Options = serde_json::from_str(&r.options_json).unwrap_or_default();
    if opts.serial {
        let params: rj_ssh::serial::SerialParams = serde_json::from_str(&r.options_json).unwrap_or_default();
        let name = r.host.clone();
        // Blockierendes Öffnen außerhalb der Laufzeit.
        let shell = tokio::task::spawn_blocking(move || rj_ssh::serial::open(&name, &params)).await.map_err(|e| e.to_string())??;
        return Ok((None, shell, false));
    }
    if opts.telnet {
        let term = opts.term.clone().unwrap_or_else(|| "xterm".into());
        let timeout = Duration::from_secs(r.connect_timeout_secs.max(1) as u64);
        let shell = rj_ssh::telnet::open(&r.host, r.port, timeout, c.username.clone(), Secret::from_bytes(c.password.0.clone()), &term, r.width, r.height).await?;
        return Ok((None, shell, false));
    }
    let known = match opts.known_hosts {
        Some(p) => KnownHosts::new(p),
        None => KnownHosts::from_store(rj_core::trust::TrustStore::with(opts.trust).on_add(move |e| {
            let _ = report.send(&FromWorker::Trust(serde_json::to_string(e).unwrap_or_default()));
        })),
    };
    let mut auth = Vec::new();
    if let Some(k) = &c.private_key {
        auth.push(Auth::Key { pem: Secret::from_bytes(k.0.clone()), passphrase: None });
    }
    if !c.password.0.is_empty() {
        let pw = Secret::from_bytes(c.password.0.clone());
        auth.push(Auth::Password(pw.clone()));
        auth.push(Auth::KeyboardInteractive(pw));
    }
    let params = SshParams {
        host: r.host,
        port: r.port,
        user: c.username.clone(),
        auth,
        connect_timeout: Duration::from_secs(r.connect_timeout_secs.max(1) as u64),
        keepalive: Duration::from_secs(r.keepalive_secs.max(1) as u64),
        legacy: opts.legacy_algorithms,
    };
    rj_ssh::client::set_legacy_allowed(opts.legacy_allowed);
    let alias = opts.host_key_alias.as_deref().and_then(|a| a.rsplit_once(':')).and_then(|(h, p)| Some((h.to_string(), p.parse::<u16>().ok()?)));
    let attempt = |params: SshParams, known: KnownHosts, ask: rj_ssh::client::HostKeyAsk, alias: Option<(String, u16)>| async move {
        match alias {
            Some((alias_host, alias_port)) => {
                let stream = tokio::time::timeout(params.connect_timeout, tokio::net::TcpStream::connect((params.host.as_str(), params.port)))
                    .await
                    .map_err(|_| "Zeitüberschreitung beim Verbindungsaufbau".to_string())?
                    .map_err(|e| e.to_string())?;
                let alias = SshParams { host: alias_host, port: alias_port, ..params.clone() };
                SshConnection::connect_stream(&alias, stream, known, ask).await.map_err(|e| e.to_string())
            }
            None => SshConnection::connect(&params, known, ask).await.map_err(|e| e.to_string()),
        }
    };
    // Scheitert schon der Schlüsselaustausch (alte Geräte), einmal mit älteren Verfahren – nur für diese Verbindung.
    let mut legacy_retry = false;
    let conn = match attempt(params.clone(), known.clone(), ask.clone(), alias.clone()).await {
        Ok(c) => c,
        // Ältere Verfahren nur, wenn die Einstellungen sie zulassen (Cipher-Suites); sonst der Hinweis dorthin.
        Err(e) if !params.legacy && rj_ssh::client::is_kex_failure(&e) && opts.legacy_allowed > 0 => {
            legacy_retry = true;
            attempt(SshParams { legacy: true, ..params.clone() }, known, ask, alias).await.map_err(|e2| {
                if opts.legacy_allowed < 2 && rj_ssh::client::is_kex_failure(&e2) { format!("{e2} (auch mit älteren Verfahren) – {}", rj_ssh::client::LEGACY_HINT) } else { format!("{e2} (auch mit älteren Verfahren)") }
            })?
        }
        Err(e) if rj_ssh::client::is_kex_failure(&e) && opts.legacy_allowed < 2 => return Err(format!("{e} – {}", rj_ssh::client::LEGACY_HINT)),
        Err(e) => return Err(e),
    };
    let term = opts.term.unwrap_or_else(|| "xterm-256color".into());
    let shell = conn.open_shell(&term, r.width, r.height).await.map_err(|e| e.to_string())?;
    Ok((Some(conn), shell, legacy_retry))
}

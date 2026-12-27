//! Abbruch blockierender Prüfungen. Nur während einer synchronen Prüfung
//! auf dem aufrufenden Thread aktiv. Reguläre Sitzungen bleiben unabhängig.
use std::cell::RefCell;
use std::io;
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

#[derive(Default)]
struct Sockets {
    closed: AtomicBool,
    active: Mutex<Vec<TcpStream>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Sockets>>> = const { RefCell::new(None) };
}

/// Beim Verlassen auch im Panikfall den vorigen Kontext wiederherstellen.
struct Restore(Option<Arc<Sockets>>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.replace(self.0.take());
    }
}

/// Der Wächter endet vor der Rückgabe. Dadurch kann er weder einen späteren
/// Auftrag noch einen wiederverwendeten Prozess treffen.
pub fn watch<T>(cancel: &AtomicBool, stop: impl FnOnce() + Send, work: impl FnOnce() -> T) -> T {
    std::thread::scope(|scope| {
        let (done, rx) = std::sync::mpsc::channel::<()>();
        scope.spawn(move || {
            while !cancel.load(Ordering::Acquire) {
                if rx.recv_timeout(Duration::from_millis(50))
                    != Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                {
                    return;
                }
            }
            stop();
        });
        let result = work();
        drop(done);
        result
    })
}

pub fn with_sockets<T>(cancel: &AtomicBool, work: impl FnOnce() -> T) -> T {
    let sockets = Arc::new(Sockets::default());
    let _restore = Restore(CURRENT.replace(Some(sockets.clone())));
    let close = || {
        sockets.closed.store(true, Ordering::Release);
        for stream in sockets
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
    };
    if cancel.load(Ordering::Acquire) {
        close();
        return work();
    }
    watch(cancel, close, work)
}

pub fn in_check() -> bool {
    CURRENT.with_borrow(Option::is_some)
}

pub fn connect_timeout(addr: &SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    let Some(sockets) = CURRENT.with_borrow(Clone::clone) else {
        return TcpStream::connect_timeout(addr, timeout);
    };
    let check = || {
        if sockets.closed.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "Prüfung abgebrochen",
            ));
        }
        Ok(())
    };
    let socket = socket2::Socket::new(
        socket2::Domain::for_address(*addr),
        socket2::Type::STREAM,
        None,
    )?;
    // Ein vor connect duplizierter Socket kann beim späteren
    // shutdown noch als unverbunden gelten. Bis zum Verbindungsaufbau
    // bleibt der Socket deshalb im Besitz dieses Threads.
    #[cfg(windows)]
    {
        check()?;
        socket.set_nonblocking(true)?;
        let start = std::time::Instant::now();
        match socket.connect(&(*addr).into()) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => loop {
                check()?;
                if let Some(error) = socket.take_error()? {
                    return Err(error);
                }
                match socket.peer_addr() {
                    Ok(_) => break,
                    Err(e) if e.kind() == io::ErrorKind::NotConnected => {}
                    Err(e) => return Err(e),
                }
                let remaining = timeout.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(remaining.min(Duration::from_millis(10)));
            },
            Err(e) => return Err(e),
        }
        socket.set_nonblocking(false)?;
    }
    {
        // Prüfung und Registrierung unter demselben Mutex wie beim Sperren.
        // Bei Abbruch vor der Registrierung schließt Drop den Originalsocket.
        let mut active = sockets.active.lock().unwrap_or_else(|e| e.into_inner());
        check()?;
        active.push(socket.try_clone()?.into());
    }
    #[cfg(not(windows))]
    socket.connect_timeout(&(*addr).into(), timeout)?;
    check()?;
    Ok(socket.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_closes_connected_socket_while_original_is_alive() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let cancel = AtomicBool::new(false);
        with_sockets(&cancel, || {
            let timeout = Duration::from_secs(2);
            let _original = connect_timeout(&listener.local_addr().unwrap(), timeout).unwrap();
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(timeout)).unwrap();
            cancel.store(true, Ordering::Release);
            match peer.read(&mut [0]) {
                Ok(0) => {}
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                other => panic!("Verbindung nach Sperre noch offen: {other:?}"),
            }
        });
    }

    #[test]
    fn cancelled_check_does_not_affect_following_connection() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let open = || connect_timeout(&addr, Duration::from_secs(2));
        let result = with_sockets(&AtomicBool::new(true), open);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        let _stream = open().unwrap();
        let _peer = listener.accept().unwrap();
    }

    #[test]
    fn cancellation_ends_only_the_watched_child() {
        use std::io::Read;
        use std::process::{Command, Stdio};
        const MARK: &str = "RJ_TEST_WAITING_CHILD";
        if std::env::var_os(MARK).is_some() {
            std::thread::sleep(Duration::from_secs(8));
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "check_io::tests::cancellation_ends_only_the_watched_child",
            ])
            .env(MARK, "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = child.stdout.take().unwrap();
        let cancel = AtomicBool::new(false);
        let start = std::time::Instant::now();
        watch(
            &cancel,
            || child.kill().unwrap(),
            || {
                cancel.store(true, Ordering::Release);
                out.read_to_end(&mut Vec::new()).unwrap();
            },
        );
        assert!(!child.wait().unwrap().success());
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}

//! Angebotene Dienste: Namensauflösung und TCP-Prüfung bekannter Ports (ohne Anmeldung).

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Geprüfte Ports mit Anzeigenamen.
pub const PORTS: [(u16, &str); 11] = [
    (22, "SSH"),
    (23, "Telnet"),
    (53, "DNS"),
    (80, "HTTP"),
    (443, "HTTPS"),
    (3389, "RDP"),
    (4343, "HTTPS"),
    (5900, "VNC"),
    (5985, "WinRM"),
    (5986, "WinRM (TLS)"),
    (8006, "Proxmox"),
];

/// Ergebnis für einen Port.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Service {
    pub port: u16,
    pub name: String,
    pub open: bool,
}

/// Host ohne eckige Klammern (IPv6).
pub fn bare_host(host: &str) -> &str {
    host.trim().trim_start_matches('[').trim_end_matches(']')
}

/// Adresse des Ziels; IPv4 bevorzugt, sonst die erste gelieferte.
pub fn resolve(host: &str) -> Result<IpAddr, String> {
    let h = bare_host(host);
    if h.is_empty() {
        return Err("Keine Adresse am Ziel".into());
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return Ok(ip);
    }
    let all: Vec<SocketAddr> = (h, 0).to_socket_addrs().map_err(|e| format!("Name „{h}“ nicht auflösbar: {e}"))?.collect();
    all.iter().find(|a| a.is_ipv4()).or(all.first()).map(|a| a.ip()).ok_or_else(|| format!("Name „{h}“ nicht auflösbar"))
}

/// Liste der zu prüfenden Ports: die bekannten und – falls abweichend – der Port des Ziels.
pub fn port_list(extra: Option<(u16, &str)>) -> Vec<(u16, String)> {
    // Bezeichnung einer Erweiterung, wenn sie den Port kennt.
    let mut v: Vec<(u16, String)> = PORTS.iter().map(|(p, n)| (*p, crate::plugins::port_label(*p).unwrap_or(n).to_string())).collect();
    if let Some((p, n)) = extra {
        if !v.iter().any(|(q, _)| *q == p) {
            v.push((p, n.to_string()));
        }
    }
    v
}

/// Zweite Zeitgrenze für Ports, die beim ersten Versuch schweigen: Manche Geräte beantworten das erste SYN nach
/// einer Pause nicht; das System wiederholt es erst nach etwa 1 s (Befund an einem Netzgerät, 0.1.90).
pub const RETRY: Duration = Duration::from_millis(2500);

/// Verbindungsversuch. `quick`: Eine Ablehnung sofort melden. Windows wiederholt das SYN nach einer Ablehnung sonst mehrmals und
/// meldet einen geschlossenen Port erst nach rund 2 s; er sähe dann aus wie ein stummer.
#[cfg(not(windows))]
fn connect(addr: &SocketAddr, limit: Duration, _quick: bool) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(addr, limit)
}

#[cfg(windows)]
fn connect(addr: &SocketAddr, limit: Duration, quick: bool) -> std::io::Result<TcpStream> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        WSAIoctl, SIO_TCP_INITIAL_RTO, TCP_INITIAL_RTO_PARAMETERS, TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
    };
    let s = socket2::Socket::new(socket2::Domain::for_address(*addr), socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    if quick {
        let p = TCP_INITIAL_RTO_PARAMETERS {
            Rtt: u16::MAX,
            MaxSynRetransmissions: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS as u8,
        };
        let mut n = 0u32;
        // Kennt das System die Einstellung nicht, bleibt es beim üblichen Verhalten; darum ohne Auswertung.
        // SAFETY: gültiger Socket, `p` und `n` leben während des Aufrufs, keine Ausgabe, nicht überlappend.
        unsafe { WSAIoctl(s.as_raw_socket() as usize, SIO_TCP_INITIAL_RTO, std::ptr::from_ref(&p).cast(), std::mem::size_of_val(&p) as u32, std::ptr::null_mut(), 0, &mut n, std::ptr::null_mut(), None) };
    }
    s.connect_timeout(&(*addr).into(), limit)?;
    Ok(s.into())
}

/// Alle Ports gleichzeitig prüfen (je ein Faden, kurze Zeitgrenze). Ports, die in die Zeitgrenze laufen (nicht
/// abgelehnt), werden einmal mit [`RETRY`] nachgeprüft.
pub fn scan(ip: IpAddr, ports: &[(u16, String)], timeout: Duration) -> Vec<Service> {
    let try_all = |list: Vec<(u16, String)>, limit: Duration, quick: bool| -> Vec<(Service, bool)> {
        let handles: Vec<_> = list
            .into_iter()
            .map(|(port, name)| {
                std::thread::spawn(move || {
                    let r = connect(&SocketAddr::new(ip, port), limit, quick);
                    let silent = matches!(&r, Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock);
                    (Service { port, name, open: r.is_ok() }, silent)
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    };
    let first = try_all(ports.to_vec(), timeout, true);
    let again: Vec<(u16, String)> = first.iter().filter(|(_, silent)| *silent).map(|(s, _)| (s.port, s.name.clone())).collect();
    let mut out: Vec<Service> = first.into_iter().map(|(s, _)| s).collect();
    if !again.is_empty() {
        for (s, _) in try_all(again, RETRY.max(timeout), false) {
            if let Some(o) = out.iter_mut().find(|o| o.port == s.port) {
                o.open = s.open;
            }
        }
    }
    out
}

/// Einen Port an vielen Adressen prüfen, höchstens `parallel` gleichzeitig. Liefert die Adressen, die antworten,
/// mit der Zeit bis zur Antwort (ms), in der Reihenfolge von `hosts`. `stop` bricht zwischen zwei Runden ab.
pub fn sweep(hosts: &[IpAddr], port: u16, timeout: Duration, parallel: usize, stop: &dyn Fn() -> bool) -> Vec<(IpAddr, u64)> {
    let mut out = Vec::new();
    for chunk in hosts.chunks(parallel.max(1)) {
        if stop() {
            break;
        }
        let handles: Vec<_> = chunk
            .iter()
            .map(|&ip| {
                std::thread::spawn(move || {
                    let t0 = std::time::Instant::now();
                    TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout).ok().map(|_| (ip, t0.elapsed().as_millis() as u64))
                })
            })
            .collect();
        out.extend(handles.into_iter().filter_map(|h| h.join().ok().flatten()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_and_closed_ports_are_told_apart() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let open = l.local_addr().unwrap().port();
        // Ein gerade freigegebener Port ist mit hoher Wahrscheinlichkeit zu.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let ip = resolve("127.0.0.1").unwrap();
        let t0 = std::time::Instant::now();
        let r = scan(ip, &[(open, "eigen".into()), (closed, "zu".into())], Duration::from_millis(500));
        // Abgelehnte Ports werden nicht nachgeprüft: kein Warten auf die zweite Zeitgrenze.
        assert!(t0.elapsed() < RETRY, "{:?}", t0.elapsed());
        assert_eq!(r.iter().find(|s| s.port == open).map(|s| s.open), Some(true));
        assert_eq!(r.iter().find(|s| s.port == closed).map(|s| s.open), Some(false));
    }

    #[test]
    fn sweep_finds_listening_hosts_only() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        // 127.0.0.1 lauscht; 127.0.0.2 und .3 erreichen denselben Rechner, aber dort lauscht niemand.
        let hosts: Vec<IpAddr> = ["127.0.0.2", "127.0.0.1", "127.0.0.3"].iter().map(|h| h.parse().unwrap()).collect();
        let r = sweep(&hosts, port, Duration::from_millis(500), 2, &|| false);
        assert_eq!(r.iter().map(|(ip, _)| ip.to_string()).collect::<Vec<_>>(), ["127.0.0.1"]);
        assert!(sweep(&hosts, port, Duration::from_millis(500), 2, &|| true).is_empty());
    }

    #[test]
    fn names_and_lists() {
        assert_eq!(resolve("[::1]").unwrap(), "::1".parse::<IpAddr>().unwrap());
        assert!(resolve("localhost").is_ok());
        assert!(resolve(" ").is_err());
        assert_eq!(port_list(Some((22, "SSH"))).len(), PORTS.len());
        let l = port_list(Some((2222, "SSH")));
        assert_eq!(l.last(), Some(&(2222, "SSH".to_string())));
        assert!(l.iter().any(|(p, _)| *p == 4343));
    }
}

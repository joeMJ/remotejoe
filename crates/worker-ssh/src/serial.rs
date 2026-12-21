//! Serielle Konsole: Terminal über eine serielle Schnittstelle (Konsolenkabel), als Datenstrom für dieselbe
//! Terminal-Zustandsmaschine wie SSH und Telnet. Der Port wird exklusiv geöffnet (ein zweiter Zugriff scheitert mit
//! einer verständlichen Meldung).

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::mpsc;

use crate::client::{Shell, ShellEvent, StreamCmd};

/// Parameter der Schnittstelle (aus den Zieloptionen, Vorgaben wie `rj_core::SerialOptions`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SerialParams {
    pub baud: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: u8,
    pub flow: String,
    pub line_end: String,
}

impl Default for SerialParams {
    fn default() -> Self {
        SerialParams { baud: 115200, data_bits: 8, parity: "none".into(), stop_bits: 1, flow: "none".into(), line_end: "cr".into() }
    }
}

/// Zeilenende beim Senden: Enter kommt vom Terminal als `\r`; je nach Gerät muss daraus `\n` oder `\r\n` werden.
pub fn map_line_end(data: &[u8], line_end: &str) -> Vec<u8> {
    match line_end {
        "lf" => data.iter().map(|&b| if b == b'\r' { b'\n' } else { b }).collect(),
        "crlf" => {
            let mut out = Vec::with_capacity(data.len() + 4);
            for &b in data {
                out.push(b);
                if b == b'\r' {
                    out.push(b'\n');
                }
            }
            out
        }
        _ => data.to_vec(),
    }
}

/// Fehlermeldung beim Öffnen in verständlicher Form (belegt, fehlt, keine Rechte).
fn open_error(name: &str, e: &serialport::Error) -> String {
    let d = e.description.to_lowercase();
    if d.contains("busy") || d.contains("belegt") || d.contains("in use") {
        return format!("Schnittstelle {name} ist belegt (ein anderes Programm oder eine andere Sitzung nutzt sie).");
    }
    if e.kind == serialport::ErrorKind::NoDevice || d.contains("no such file") || d.contains("nicht gefunden") || d.contains("cannot find") || d.contains("kann die datei nicht finden") {
        return format!("Schnittstelle {name} gibt es nicht (Kabel oder Adapter angeschlossen?).");
    }
    if d.contains("permission") || d.contains("zugriff verweigert") || d.contains("access is denied") {
        let hint = if cfg!(unix) { " Unter Linux braucht der Benutzer die Gruppe dialout: sudo usermod -aG dialout $USER, danach neu anmelden." } else { " Die Schnittstelle wird von einem anderen Programm gehalten oder der Treiber verweigert den Zugriff." };
        return format!("Kein Zugriff auf Schnittstelle {name}: {}.{hint}", e.description);
    }
    format!("Schnittstelle {name}: {}", e.description)
}

fn build(name: &str, p: &SerialParams) -> Result<Box<dyn serialport::SerialPort>, String> {
    use serialport::{DataBits, FlowControl, Parity, StopBits};
    let data_bits = match p.data_bits {
        5 => DataBits::Five,
        6 => DataBits::Six,
        7 => DataBits::Seven,
        _ => DataBits::Eight,
    };
    let parity = match p.parity.as_str() {
        "even" => Parity::Even,
        "odd" => Parity::Odd,
        _ => Parity::None,
    };
    let stop_bits = if p.stop_bits == 2 { StopBits::Two } else { StopBits::One };
    let flow = match p.flow.as_str() {
        "hardware" => FlowControl::Hardware,
        "software" => FlowControl::Software,
        _ => FlowControl::None,
    };
    let mut port = serialport::new(name, p.baud)
        .data_bits(data_bits)
        .parity(parity)
        .stop_bits(stop_bits)
        .flow_control(flow)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| open_error(name, &e))?;
    // Exklusiv: eine zweite Sitzung auf derselben Schnittstelle scheitert (unter Windows durch das System, unter
    // Linux öffnet die Bibliothek mit TIOCEXCL).
    let _ = port.write_data_terminal_ready(true);
    Ok(port)
}

/// Serielle Sitzung öffnen. Lesen und Schreiben laufen in eigenen Fäden (die Bibliothek ist blockierend);
/// Ereignisse und Befehle gehen über dieselben Kanäle wie bei Telnet.
pub fn open(name: &str, p: &SerialParams) -> Result<Shell, String> {
    let port = build(name, p)?;
    let mut reader = port.try_clone().map_err(|e| format!("Schnittstelle {name}: {}", e.description))?;
    let mut writer = port;
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<StreamCmd>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<ShellEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    let line_end = p.line_end.clone();
    let stop_w = stop.clone();
    std::thread::Builder::new()
        .name("seriell-schreiben".into())
        .spawn(move || {
            while let Some(c) = cmd_rx.blocking_recv() {
                match c {
                    StreamCmd::Data(d) => {
                        if writer.write_all(&map_line_end(&d, &line_end)).is_err() {
                            break;
                        }
                        let _ = writer.flush();
                    }
                    // Eine serielle Leitung kennt keine Fenstergröße.
                    StreamCmd::Resize(_, _) => {}
                    StreamCmd::Close => break,
                }
            }
            stop_w.store(true, Ordering::Relaxed);
        })
        .map_err(|e| e.to_string())?;
    let stop_r = stop;
    std::thread::Builder::new()
        .name("seriell-lesen".into())
        .spawn(move || {
            let mut buf = vec![0u8; 4096];
            loop {
                if stop_r.load(Ordering::Relaxed) {
                    break;
                }
                match reader.read(&mut buf) {
                    Ok(0) => {}
                    Ok(n) => {
                        if ev_tx.send(ShellEvent::Data(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = ev_tx.send(ShellEvent::Closed);
        })
        .map_err(|e| e.to_string())?;
    Ok(Shell::from_stream(cmd_tx, ev_rx))
}

/// Vorhandene Schnittstellen als `(Name, Beschreibung)`; Beschreibung z. B. „USB: FTDI FT232R USB UART“.
pub fn ports() -> Vec<(String, String)> {
    let Ok(list) = serialport::available_ports() else { return Vec::new() };
    let mut out: Vec<(String, String)> = list
        .into_iter()
        .map(|p| {
            let info = match p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let name = [u.manufacturer.as_deref(), u.product.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
                    if name.is_empty() { format!("USB {:04x}:{:04x}", u.vid, u.pid) } else { format!("USB: {name}") }
                }
                serialport::SerialPortType::BluetoothPort => "Bluetooth".into(),
                serialport::SerialPortType::PciPort => "eingebaut".into(),
                serialport::SerialPortType::Unknown => String::new(),
            };
            (p.port_name, info)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_are_mapped_when_sending() {
        assert_eq!(map_line_end(b"ab\rc", "cr"), b"ab\rc");
        assert_eq!(map_line_end(b"ab\rc", "lf"), b"ab\nc");
        assert_eq!(map_line_end(b"ab\rc\r", "crlf"), b"ab\r\nc\r\n");
    }


    #[test]
    fn missing_port_gives_a_readable_error() {
        let name = if cfg!(windows) { "COM250" } else { "/dev/ttyRJTEST0" };
        let e = open(name, &SerialParams::default()).err().expect("darf nicht öffnen");
        assert!(e.contains(name), "{e}");
    }

    /// Mit socat (nur Linux, wenn vorhanden): ein virtuelles Portpaar, Echo-Gegenstelle.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn session_against_a_virtual_port_pair() {
        if std::process::Command::new("socat").arg("-V").output().is_err() {
            eprintln!("socat fehlt – Test übersprungen");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("ttyA");
        let b = dir.path().join("ttyB");
        let mut socat = std::process::Command::new("socat")
            .arg(format!("pty,raw,echo=0,link={}", a.display()))
            .arg(format!("pty,raw,echo=0,link={}", b.display()))
            .spawn()
            .unwrap();
        for _ in 0..50 {
            if a.exists() && b.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let params = SerialParams { baud: 9600, line_end: "crlf".into(), ..Default::default() };
        let mut shell = open(a.to_str().unwrap(), &params).unwrap();
        // Gegenstelle: liest an B und antwortet mit Prompt.
        let mut peer = serialport::new(b.to_str().unwrap(), 9600).timeout(Duration::from_millis(200)).open().unwrap();
        peer.write_all(b"\r\nSwitch# ").unwrap();
        let mut seen = Vec::new();
        while !String::from_utf8_lossy(&seen).contains("Switch# ") {
            match tokio::time::timeout(Duration::from_secs(5), shell.events.recv()).await.expect("Zeitgrenze") {
                Some(ShellEvent::Data(d)) => seen.extend_from_slice(&d),
                other => panic!("unerwartet: {other:?}"),
            }
        }
        shell.write(b"show ver\r").await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 64];
        for _ in 0..20 {
            if let Ok(n) = peer.read(&mut buf) {
                got.extend_from_slice(&buf[..n]);
            }
            if got.ends_with(b"\r\n") {
                break;
            }
        }
        assert_eq!(got, b"show ver\r\n", "Zeilenende crlf");
        shell.close().await;
        drop(shell);
        let _ = socat.kill();
    }
}

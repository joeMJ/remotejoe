//! Geänderter Host-Schlüssel bei Hintergrundabfragen gegen einen echten `sshd` (ohne Root-Rechte, eine Anmeldung gelingt dort
//! nicht und wird nicht gebraucht): ablehnen, nur dieses Mal, übernehmen.

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rj_ipc::msg::{CredentialPayload, SecretBytes};
use rj_plugin_api::{CliOptions, DialogStep};
use rj_ssh::known_hosts::KnownHosts;
use rj_ui::cli_service::CliService;
use rj_ui::hostkeys;
use rj_ui::cli_service::JobSpec;

struct Dienst(Child);

impl Drop for Dienst {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn schluessel(dir: &std::path::Path, name: &str) -> String {
    let p = dir.join(name);
    assert!(Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&p).status().unwrap().success());
    std::fs::read_to_string(p.with_extension("pub")).unwrap()
}

fn sshd(dir: &std::path::Path, port: u16) -> Option<Dienst> {
    let conf = dir.join("sshd_config");
    std::fs::write(&conf, format!("ListenAddress 127.0.0.1\nPort {port}\nHostKey {}\nPidFile none\nUsePAM no\nStrictModes no\n", dir.join("host").display())).unwrap();
    let c = Command::new("/usr/sbin/sshd").args(["-D", "-e", "-f"]).arg(&conf).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    let d = Dienst(c);
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some(d);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    None
}

#[test]
fn geaenderter_schluessel_nur_mit_zustimmung() {
    if !std::path::Path::new("/usr/sbin/sshd").exists() {
        eprintln!("übersprungen: /usr/sbin/sshd fehlt");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    schluessel(dir.path(), "host");
    let alt = schluessel(dir.path(), "alt");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let Some(_dienst) = sshd(dir.path(), port) else {
        eprintln!("übersprungen: sshd startet hier nicht");
        return;
    };
    let known = KnownHosts::new(dir.path().join("known_hosts"));
    known.remember_openssh("127.0.0.1", port, &alt).unwrap();
    let vorher = std::fs::read_to_string(known.path()).unwrap();
    let spec = || JobSpec {
        protocol: rj_core::Protocol::Ssh,
        host: "127.0.0.1".into(),
        port,
        credentials: CredentialPayload { username: "niemand".into(), domain: None, password: SecretBytes(b"falsch".to_vec()), private_key: None },
        transport: None,
        legacy: false,
    };
    let cli = CliService::default();
    let abfrage = |t| cli.run(t, &[DialogStep::cmd("show version")], &CliOptions { limit_secs: 10, switch_cli: false, ..Default::default() }).unwrap_err();

    // #11: Auch beim Erstkontakt dürfen weder CLI noch SFTP einen Schlüssel eintragen.
    let leer = KnownHosts::new(dir.path().join("unbekannt"));
    for sftp in [false, true] {
        let ticket = cli.issue(spec(), leer.clone(), None);
        let error = if sftp { cli.file_op(ticket, "sftp", "list", &serde_json::json!({})).unwrap_err() } else { abfrage(ticket) };
        let info = hostkeys::frage(&error).expect("Rückfrage beim Erstkontakt");
        assert_eq!(info["unknown"], true);
        assert_eq!(info["previous"], "");
        assert!(info["fingerprint"].as_str().unwrap().starts_with("SHA256:"));
        assert!(!leer.path().exists(), "ohne Zustimmung nichts speichern");
    }

    // Ohne Zustimmung: abgelehnt, nichts gespeichert; die Angaben stehen bereit.
    let e = abfrage(cli.issue(spec(), known.clone(), None));
    assert!(rj_plugin_api::host_key_changed(&e), "{e}");
    let q = hostkeys::frage(&e).unwrap();
    let fp = q["fingerprint"].as_str().unwrap().to_string();
    assert!(q["previous"].as_str().unwrap().starts_with("SHA256:") && q["previous"] != q["fingerprint"]);
    assert_eq!(std::fs::read_to_string(known.path()).unwrap(), vorher);

    // Nur dieses Mal: Das Ticket kommt bis zur Anmeldung, gespeichert wird nichts, ein anderes Ticket wird abgelehnt.
    let einmal = hostkeys::einmal(Some(&fp), || cli.issue(spec(), known.clone(), None));
    for _ in 0..2 {
        let e = abfrage(einmal);
        assert!(!rj_plugin_api::host_key_changed(&e) && e.contains("nmeldung"), "{e}");
    }
    assert_eq!(std::fs::read_to_string(known.path()).unwrap(), vorher);
    assert!(rj_plugin_api::host_key_changed(&abfrage(cli.issue(spec(), known.clone(), None))));
    // Zustimmung zu einem anderen Schlüssel zählt nicht.
    let falsch = hostkeys::einmal(Some("SHA256:anderer"), || cli.issue(spec(), known.clone(), None));
    assert!(rj_plugin_api::host_key_changed(&abfrage(falsch)));

    // Übernehmen: danach geht jedes Ticket.
    hostkeys::uebernehmen(&known, "127.0.0.1", port, &fp).unwrap();
    let e = abfrage(cli.issue(spec(), known.clone(), None));
    assert!(!rj_plugin_api::host_key_changed(&e), "{e}");
}

/// Host-Schlüssel je Schlüsselart ohne Anmeldung lesen: Arten und Fingerabdrücke wie bei `ssh-keygen -l`; `known_hosts` spielt
/// keine Rolle, ein nicht erreichbarer Server ist ein Fehler.
#[test]
fn host_schluessel_je_art_lesen() {
    if !std::path::Path::new("/usr/sbin/sshd").exists() {
        eprintln!("übersprungen: /usr/sbin/sshd fehlt");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    schluessel(dir.path(), "host");
    let rsa = dir.path().join("rsa");
    assert!(Command::new("ssh-keygen").args(["-q", "-t", "rsa", "-b", "2048", "-N", "", "-f"]).arg(&rsa).status().unwrap().success());
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let conf = dir.path().join("sshd_config");
    std::fs::write(&conf, format!("ListenAddress 127.0.0.1\nPort {port}\nHostKey {}\nHostKey {}\nPidFile none\nUsePAM no\nStrictModes no\n", dir.path().join("host").display(), rsa.display())).unwrap();
    let _dienst = Dienst(Command::new("/usr/sbin/sshd").args(["-D", "-e", "-f"]).arg(&conf).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    if !(0..100).any(|_| std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() || { std::thread::sleep(Duration::from_millis(30)); false }) {
        eprintln!("übersprungen: sshd startet hier nicht");
        return;
    }
    let abdruck = |name: &str, art: &str| {
        let o = Command::new("ssh-keygen").args(["-l", "-E", art, "-f"]).arg(dir.path().join(format!("{name}.pub"))).output().unwrap();
        String::from_utf8(o.stdout).unwrap().split_whitespace().nth(1).unwrap().to_string()
    };
    let v = hostkeys::read("127.0.0.1", port).unwrap();
    let l = v.as_array().unwrap();
    assert_eq!(l.len(), 2, "{v}");
    for (e, name, art) in [(&l[0], "host", "ssh-ed25519"), (&l[1], "rsa", "ssh-rsa")] {
        assert_eq!(e["algorithm"], art, "{v}");
        assert_eq!(e["sha256"].as_str().unwrap(), abdruck(name, "sha256"));
        assert_eq!(format!("MD5:{}", e["md5"].as_str().unwrap()), abdruck(name, "md5"));
    }
    drop(_dienst);
    assert!(hostkeys::read("127.0.0.1", port).is_err(), "nicht erreichbar");
    assert!(hostkeys::read("", port).is_err());
}

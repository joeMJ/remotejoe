//! SFTP-Dateioperationen gegen einen echten Server (Testserver), nur mit `RJ_FT_HOST`, `RJ_FT_USER`,
//! `RJ_FT_PASSWORD`: `cargo test -p remotejoe-worker-ssh --test sftp_files -- --ignored --nocapture`.

use std::time::Duration;

use rj_ssh::client::{Auth, HostKeyAnswer, SshConnection, SshParams};
use rj_ssh::known_hosts::KnownHosts;
use rj_ssh::sftp::CANCELLED;
use rj_core::Secret;
use tokio::sync::mpsc;

#[test]
#[ignore]
fn sftp_files_full_cycle() {
    let (Ok(host), Ok(user), Ok(pass)) = (std::env::var("RJ_FT_HOST"), std::env::var("RJ_FT_USER"), std::env::var("RJ_FT_PASSWORD")) else {
        eprintln!("ÜBERSPRUNGEN: RJ_FT_HOST/USER/PASSWORD fehlen");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let known = KnownHosts::new(dir.path().join("known_hosts"));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel::<(rj_ssh::known_hosts::HostKeyQuestion, tokio::sync::oneshot::Sender<HostKeyAnswer>)>();
    rt.spawn(async move {
        while let Some((_, reply)) = rx.recv().await {
            let _ = reply.send(HostKeyAnswer::Accept);
        }
    });
    let params = SshParams { host, port: 22, user, auth: vec![Auth::Password(Secret::from_str_exact(&pass))], connect_timeout: Duration::from_secs(15), keepalive: Duration::from_secs(30), legacy: false };
    let conn = rt.block_on(SshConnection::connect(&params, known, tx)).expect("Verbindung");
    let f = rt.block_on(conn.sftp_files()).expect("SFTP");
    let home = rt.block_on(f.home()).unwrap();
    assert!(home.starts_with('/'), "{home}");
    let base = format!("{home}/rj-sftp-{}", std::process::id());
    rt.block_on(f.mkdir(&base)).unwrap();
    let src = dir.path().join("quelle.bin");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    std::fs::write(&src, &data).unwrap();
    let remote = format!("{base}/datei.bin");
    // Hochladen abbrechen und fortsetzen.
    let r = rt.block_on(f.put(&src, &remote, 0, &mut |n| n < 100_000));
    assert!(r.as_ref().is_err_and(|e| e.to_string().contains(CANCELLED)), "{r:?}");
    let have = rt.block_on(f.stat(&remote)).unwrap().unwrap().size;
    assert!(have > 0 && have < 300_000, "{have}");
    rt.block_on(f.put(&src, &remote, have, &mut |_| true)).unwrap();
    assert_eq!(rt.block_on(f.stat(&remote)).unwrap().unwrap().size, 300_000);
    // Holen abbrechen und fortsetzen.
    let back = dir.path().join("zurueck.bin");
    let r = rt.block_on(f.get(&remote, &back, 0, &mut |n| n < 120_000));
    assert!(r.is_err());
    let part = std::fs::metadata(&back).unwrap().len();
    rt.block_on(f.get(&remote, &back, part, &mut |_| true)).unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), data);
    rt.block_on(f.chmod(&remote, 0o640)).unwrap();
    rt.block_on(f.set_mtime(&remote, 1_700_000_000)).unwrap();
    let st = rt.block_on(f.stat(&remote)).unwrap().unwrap();
    assert_eq!((st.perms, st.mtime), (Some(0o640), 1_700_000_000), "{st:?}");
    assert!(!st.owner.is_empty());
    rt.block_on(f.rename(&remote, &format!("{base}/umbenannt.bin"))).unwrap();
    rt.block_on(f.create_empty(&format!("{base}/leer.txt"))).unwrap();
    rt.block_on(f.mkdir(&format!("{base}/unter"))).unwrap();
    let names: Vec<(String, bool)> = rt.block_on(f.list(&base)).unwrap().into_iter().map(|e| (e.name, e.dir)).collect();
    assert_eq!(names, vec![("unter".to_string(), true), ("leer.txt".to_string(), false), ("umbenannt.bin".to_string(), false)]);
    assert!(rt.block_on(f.stat(&format!("{base}/fehlt"))).unwrap().is_none());
    rt.block_on(f.rmdir(&format!("{base}/unter"))).unwrap();
    rt.block_on(f.remove(&format!("{base}/umbenannt.bin"))).unwrap();
    rt.block_on(f.remove(&format!("{base}/leer.txt"))).unwrap();
    rt.block_on(f.rmdir(&base)).unwrap();
    rt.block_on(f.keepalive()).unwrap();
    rt.block_on(f.close());
    rt.block_on(conn.disconnect());
}

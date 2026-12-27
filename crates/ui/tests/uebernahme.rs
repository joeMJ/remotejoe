//! Einmalige Übernahme der Host keys und Zertifikate dieses Arbeitsplatzes: blockweise, sofort gespeichert, als erledigt
//! vermerkt erst danach. Eigener Datenordner über REMOTEJOE_HOME, deshalb ein einziger Test je Prozess.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use rj_ui::app::App;
use rj_ui::testing::{app_with_vault, cmd};
use serde_json::{json, Value};

fn trust(app: &mut App, what: &str) -> Value {
    cmd(app, json!({ "op": "trust", "do": what }))
}

fn steps(app: &mut App) -> (u64, usize) {
    let (mut n, mut last) = (0, json!(null));
    while last["done"] != last["total"] || n == 0 {
        last = trust(app, "import_step");
        assert!(last.get("error").is_none(), "{last}");
        n += 1;
    }
    (last["total"].as_u64().unwrap(), n)
}

#[test]
fn import_is_done_only_after_saving() {
    cxx_qt::init_crate!(remotejoe_ui);
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("REMOTEJOE_HOME", home.path());
    let data = rj_core::config::data_dir().unwrap();
    assert!(data.starts_with(home.path()));
    std::fs::create_dir_all(&data).unwrap();
    let fp = |n: usize| (0..32).map(|i| format!("{:02x}", (n * 7 + i) % 256)).collect::<Vec<_>>().join(":");
    let certs: serde_json::Map<String, Value> = (0..1200).map(|n| (format!("srv-{n}.example.test:443"), json!(fp(n)))).collect();
    let file = data.join("https-zertifikate.json");
    std::fs::write(&file, serde_json::to_vec(&certs).unwrap()).unwrap();
    let old = std::fs::read(&file).unwrap();
    let marker = data.join("vertrauen-uebernommen.json");

    let kdbx = tempfile::tempdir().unwrap();
    let (mut app, path, key) = app_with_vault(kdbx.path());
    let stored = |path: &std::path::Path| rj_kdbx::Vault::open(path, key.clone(), rj_core::config::IndexStorage::KdbxCustomData).unwrap().index().index.trusted.len();
    assert_eq!(trust(&mut app, "import_info")["counts"][0]["count"], 1200);

    // Speichern scheitert: nichts übernommen, kein Vermerk, die Frage kommt wieder.
    assert_eq!(trust(&mut app, "import_begin")["total"], 1200);
    let (total, n) = steps(&mut app);
    assert!(total == 1200 && n > 10, "Fortschritt in vielen Schritten: {n}");
    std::fs::set_permissions(kdbx.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let r = trust(&mut app, "import_save");
    std::fs::set_permissions(kdbx.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r["error"].is_string(), "{r}");
    assert!(app.index.trusted.is_empty() && !marker.exists() && stored(&path) == 0);
    assert_eq!(trust(&mut app, "import_info")["counts"][0]["count"], 1200);

    // Abgebrochen (z. B. gesperrt) oder unvollständig: ebenfalls nichts.
    trust(&mut app, "import_begin");
    trust(&mut app, "import_step");
    assert!(trust(&mut app, "import_save")["error"].is_string());
    assert!(app.index.trusted.is_empty() && !marker.exists());
    assert!(trust(&mut app, "import_step")["error"].is_string());

    // Gelingt: sofort in der Datei, danach der Vermerk; keine weitere Frage, die alte Datei ist unverändert.
    trust(&mut app, "import_info");
    trust(&mut app, "import_begin");
    steps(&mut app);
    assert_eq!(trust(&mut app, "import_save")["added"], 1200);
    let list = trust(&mut app, "list");
    assert_eq!(list["open"], true);
    assert_eq!(list["rows"].as_array().unwrap().len(), 1200);
    assert!(stored(&path) == 1200 && marker.exists());
    assert_eq!(trust(&mut app, "import_info"), json!({}));
    assert_eq!(std::fs::read(&file).unwrap(), old);
}

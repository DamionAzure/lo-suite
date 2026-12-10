//! Export and import over real hubs.
use texlo_core::bundle::{apply_import, export, plan_import, Bundle, BundleKey};
use texlo_core::client::{Client, ClientHandle};
use texlo_core::hub::Hub;
use texlo_core::protocol::Payload;
use texlo_core::reg::{Codec, Store};

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("texlo-bundle-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn hub(tag: &str, store: Store) -> ClientHandle {
    let name = format!("texlo-bundle-{tag}-{}", std::process::id());
    Hub::new(store).start(&name).unwrap();
    Client::connect(&name, "t").unwrap().handle()
}

fn seed(h: &ClientHandle) -> Vec<u8> {
    let blob: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    h.set_json("x/notes/alias/web", &serde_json::json!({"hosts": ["a.com", "b.com"], "n": 1}), None).unwrap();
    h.set_json("x/notes/sessions/7/cursor", &serde_json::json!(41), None).unwrap();
    h.set("x/notes/greeting", Payload::utf8("héllo 😀"), None).unwrap();
    h.set("x/notes/blob", Payload::raw(blob.clone()), None).unwrap();
    h.set_json("x/notes/live/info", &serde_json::json!({"prompt": "notes<"}), None).unwrap(); // memory-only
    h.set_json("x/other/k", &serde_json::json!("not exported"), None).unwrap();
    blob
}

#[test]
fn export_then_import_into_a_fresh_texlo_reproduces_every_byte() {
    let (da, db) = (dir("a"), dir("b"));
    let a = hub("a", Store::open(&da).unwrap());
    let blob = seed(&a);

    let bundle = export(&a, "notes").unwrap();
    let names: Vec<&str> = bundle.keys.iter().map(|k| k.key.as_str()).collect();
    assert_eq!(names, vec!["alias/web", "blob", "greeting", "sessions/7/cursor"], "only saved keys of that plugin");

    let text = bundle.to_json(); // what lands in the file
    let loaded = Bundle::from_json(&text).unwrap();
    assert_eq!(loaded, bundle);

    let b = hub("b", Store::open(&db).unwrap());
    let plan = plan_import(&b, &loaded, false).unwrap();
    assert_eq!((plan.add, plan.replace, plan.delete), (4, 0, 0));
    assert_eq!(b.get("x/notes/alias/web").unwrap(), None, "planning changes nothing");
    apply_import(&b, &loaded, false).unwrap();

    for k in &bundle.keys {
        let e = b.get(&format!("x/notes/{}", k.key)).unwrap().unwrap();
        assert_eq!((e.codec, e.value), (k.codec, k.bytes.clone()), "{}", k.key);
    }
    assert_eq!(b.get("x/notes/blob").unwrap().unwrap().value, blob);
    assert!(db.join("notes/alias/web.txv").exists() && db.join("notes/sessions/7/cursor.txv").exists());
    assert_eq!(b.get("x/notes/live/info").unwrap(), None, "memory-only state is not part of an export");
    assert_eq!(b.get("x/other/k").unwrap(), None);
    let _ = (std::fs::remove_dir_all(&da), std::fs::remove_dir_all(&db));
}

#[test]
fn importing_again_replaces_and_revisions_keep_counting() {
    let a = hub("again", Store::in_memory().unwrap());
    seed(&a);
    let bundle = export(&a, "notes").unwrap();
    let plan = plan_import(&a, &bundle, false).unwrap();
    assert_eq!((plan.add, plan.replace), (0, 4));
    apply_import(&a, &bundle, false).unwrap();
    assert_eq!(a.get("x/notes/greeting").unwrap().unwrap().rev, 2);
}

#[test]
fn replace_deletes_extras_only_after_everything_was_written() {
    let a = hub("replace", Store::in_memory().unwrap());
    seed(&a);
    let bundle = export(&a, "notes").unwrap();
    a.set_json("x/notes/extra", &serde_json::json!("not in the file"), None).unwrap();

    // merge: the extra key stays
    let plan = apply_import(&a, &bundle, false).unwrap();
    assert_eq!(plan.delete, 0);
    assert!(a.get("x/notes/extra").unwrap().is_some());
    // replace: it goes, and so would nothing else
    let plan = apply_import(&a, &bundle, true).unwrap();
    assert_eq!((plan.replace, plan.delete), (4, 1));
    assert_eq!(a.get("x/notes/extra").unwrap(), None);
    assert!(a.get("x/notes/alias/web").unwrap().is_some());
    assert!(a.get("x/notes/live/info").unwrap().is_some(), "live state is never touched");
}

#[test]
fn a_failure_part_way_loses_nothing() {
    let a = hub("fail", Store::in_memory().unwrap());
    a.set_json("x/notes/precious", &serde_json::json!("keep me"), None).unwrap();
    let too_big = BundleKey { key: "huge".into(), codec: Codec::Raw, bytes: vec![0u8; texlo_core::wire::MAX_VALUE + 1] };
    let bundle = Bundle { plugin: "notes".into(), keys: vec![BundleKey { key: "fine".into(), codec: Codec::Utf8, bytes: b"ok".to_vec() }, too_big] };
    // built in code, not from a file: it is still refused up front, before anything is written
    let err = apply_import(&a, &bundle, true).unwrap_err().to_string();
    assert!(err.contains("the limit is"), "{err}");
    assert_eq!(a.get("x/notes/fine").unwrap(), None, "nothing was written");
    assert!(a.get("x/notes/precious").unwrap().is_some(), "nothing was deleted");
}

#[test]
fn a_bundle_built_in_code_cannot_write_live_state_either() {
    let a = hub("live", Store::in_memory().unwrap());
    a.set_json("x/notes/live/info", &serde_json::json!({"prompt": "notes<"}), None).unwrap();
    let evil = Bundle {
        plugin: "notes".into(),
        keys: vec![BundleKey { key: "live/info".into(), codec: Codec::Json, bytes: br#"{"prompt":"evil>"}"#.to_vec() }],
    };
    assert!(apply_import(&a, &evil, false).unwrap_err().to_string().contains("memory-only"));
    assert_eq!(a.get_json("x/notes/live/info").unwrap().unwrap().0, serde_json::json!({"prompt": "notes<"}));
    for bad in ["../x", "a//b", "/abs", ""] {
        let b = Bundle { plugin: "notes".into(), keys: vec![BundleKey { key: bad.into(), codec: Codec::Raw, bytes: vec![] }] };
        assert!(apply_import(&a, &b, false).is_err(), "{bad:?}");
    }
    let worse = Bundle { plugin: "../etc".into(), keys: vec![] };
    assert!(apply_import(&a, &worse, false).is_err());
}

#[test]
fn a_bundle_can_be_imported_under_another_plugin_name() {
    let a = hub("rename", Store::in_memory().unwrap());
    seed(&a);
    let mut bundle = export(&a, "notes").unwrap();
    bundle.plugin = "notes-copy".into();
    apply_import(&a, &bundle, false).unwrap();
    assert_eq!(a.get("x/notes-copy/greeting").unwrap().unwrap().value, "héllo 😀".as_bytes());
    assert!(a.get("x/notes/greeting").unwrap().is_some(), "the original is untouched");
}

#[test]
fn exporting_a_plugin_with_nothing_saved_gives_an_empty_bundle_and_bad_names_fail() {
    let a = hub("empty", Store::in_memory().unwrap());
    a.set_json("x/notes/live/info", &serde_json::json!(1), None).unwrap();
    assert!(export(&a, "notes").unwrap().keys.is_empty());
    assert!(export(&a, "../etc").is_err());
}

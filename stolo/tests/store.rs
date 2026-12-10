use stolo::{Area, Error, Stolo};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("stolo-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn set_get_remove_keep_insertion_order() {
    let a = Area::memory();
    a.set("b", "1").unwrap();
    a.set("a", "2").unwrap();
    a.set("c", "3").unwrap();
    a.set("b", "one").unwrap(); // replacing keeps the position
    assert_eq!(a.keys(), ["b", "a", "c"]);
    assert_eq!(a.get("b").as_deref(), Some("one"));
    assert!(a.remove("a"));
    assert!(!a.remove("a"));
    assert_eq!(a.keys(), ["b", "c"]);
    assert_eq!(a.key(1).as_deref(), Some("c"));
    assert_eq!(a.get("c").as_deref(), Some("3"), "indexes are fixed up after a removal");
    assert_eq!(a.len(), 2);
    a.clear();
    assert!(a.is_empty());
}

#[test]
fn survives_reopening() {
    let d = dir("reopen");
    {
        let s = Stolo::open(&d);
        let a = s.area("game");
        a.set("slot", "héllo \u{1F600} \n\0 world").unwrap();
        a.set("empty", "").unwrap();
    }
    let a = Stolo::open(&d).area("game");
    assert_eq!(a.get("slot").as_deref(), Some("héllo \u{1F600} \n\0 world"));
    assert_eq!(a.get("empty").as_deref(), Some(""));
    assert_eq!(a.keys(), ["slot", "empty"]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn areas_are_separate_and_clones_share() {
    let d = dir("areas");
    let s = Stolo::open(&d);
    let (a, b) = (s.area("a"), s.area("b"));
    a.set("k", "from a").unwrap();
    assert_eq!(b.get("k"), None);
    assert_eq!(s.area("a").get("k").as_deref(), Some("from a"));
    // odd names are file-safe and don't collide
    s.area("x/y").set("k", "1").unwrap();
    s.area("x_y").set("k", "2").unwrap();
    assert_eq!(s.area("x/y").get("k").as_deref(), Some("1"));
    assert_eq!(Stolo::open(&d).area("x_y").get("k").as_deref(), Some("2"));
    assert_eq!(s.saved_areas().len(), 3, "only areas that were written have a file");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_damaged_file_is_set_aside() {
    let d = dir("bad");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("g.stolo"), b"not a stolo file").unwrap();
    let a = Stolo::open(&d).area("g");
    assert!(a.is_empty());
    assert!(d.join("g.stolo.bad").exists());
    a.set("k", "v").unwrap();
    assert_eq!(Stolo::open(&d).area("g").get("k").as_deref(), Some("v"));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn truncated_file_is_rejected_not_half_read() {
    let d = dir("trunc");
    let s = Stolo::open(&d);
    let a = s.area("g");
    a.set("k", "a long enough value").unwrap();
    let p = a.path().unwrap();
    let mut b = std::fs::read(&p).unwrap();
    b.truncate(b.len() - 3);
    std::fs::write(&p, b).unwrap();
    assert!(Stolo::open(&d).area("g").is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn quota_is_enforced_and_leaves_data_alone() {
    let s = Stolo::memory().with_quota(10);
    let a = s.area("q");
    a.set("k", "12345").unwrap(); // 6 bytes
    let e = a.set("big", "123456").unwrap_err();
    assert!(matches!(e, Error::Quota { .. }));
    assert_eq!(a.keys(), ["k"]);
    a.set("k", "123456789").unwrap(); // replacing counts the difference only
    assert_eq!(a.size(), 10);
}

#[test]
fn failed_write_rolls_back() {
    let d = dir("ro");
    std::fs::create_dir_all(&d).unwrap();
    let s = Stolo::open(d.join("blocked").join("deeper"));
    // a *file* where the folder should be makes every write fail
    std::fs::write(d.join("blocked"), b"x").unwrap();
    let a = s.area("g");
    assert!(matches!(a.set("k", "v"), Err(Error::Io(_))));
    assert_eq!(a.get("k"), None);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn json_round_trips_including_escapes_and_astral_characters() {
    let a = Area::memory();
    a.set("plain", "v").unwrap();
    a.set("q\"uote", "line\nbreak\ttab \\ \u{1F600} é \u{1}").unwrap();
    let json = a.to_json();
    let b = Area::memory();
    b.replace_from_json(&json).unwrap();
    assert_eq!(b.keys(), a.keys());
    assert_eq!(b.get("q\"uote"), a.get("q\"uote"));
    // a surrogate pair as another writer (JSON.stringify of astral text) might write it
    b.replace_from_json(r#"{ "e" : "\ud83d\ude00 \u00e9" , "n":"1" }"#).unwrap();
    assert_eq!(b.get("e").as_deref(), Some("\u{1F600} é"));
    b.replace_from_json("{}").unwrap();
    assert!(b.is_empty());
}

#[test]
fn bad_json_changes_nothing() {
    let a = Area::memory();
    a.set("k", "v").unwrap();
    for bad in ["", "[]", "{\"a\":1}", "{\"a\":\"b\"", "{\"a\":\"\\ud83d\"}", "{\"a\":\"b\"} x", "{,}"] {
        assert!(a.replace_from_json(bad).is_err(), "{bad:?}");
        assert_eq!(a.get("k").as_deref(), Some("v"));
    }
}

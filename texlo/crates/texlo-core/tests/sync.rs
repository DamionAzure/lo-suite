use std::time::Duration;
use texlo_core::{client::Client, hub::Hub, protocol::*, reg::Store};

fn start_hub(tag: &str) -> String {
    let name = format!("texlo-{tag}-{}", std::process::id());
    Hub::new(Store::in_memory().unwrap()).start(&name).unwrap(); // bound when this returns
    name
}

/// Subscribe and wait until the hub has applied it: a request on the same connection is
/// handled after the subscription, so its reply proves the subscription is in force.
fn subscribe(c: &Client, prefix: &str) {
    c.send(ClientMsg::Subscribe { prefix: prefix.into() }).unwrap();
    c.handle().get("barrier/none").unwrap();
}

fn next_changed(c: &Client) -> (String, Payload, u64) {
    loop {
        match c.events.recv_timeout(Duration::from_secs(3)).expect("push from hub") {
            ServerMsg::Changed { key, value, rev, .. } => return (key, value, rev),
            _ => continue,
        }
    }
}

#[test]
fn two_instances_share_state_and_cas_conflicts() {
    let name = start_hub("sync");
    let a = Client::connect(&name, "a").unwrap();
    let b = Client::connect(&name, "b").unwrap();
    subscribe(&b, "k/");

    a.send(ClientMsg::Set {
        key: "k/x".into(),
        value: Payload::json(&serde_json::json!(42)),
        expected_rev: None,
        req: 0,
    })
    .unwrap();
    let (key, value, rev) = next_changed(&b);
    assert_eq!((key.as_str(), value.as_json(), rev), ("k/x", Some(serde_json::json!(42)), 1));

    // blocking compare-and-swap through the handle
    let h = a.handle();
    use texlo_core::reg::SetOutcome;
    assert_eq!(h.set_json("k/x", &serde_json::json!(1), Some(99)).unwrap(), SetOutcome::Conflict { current_rev: 1 });
    assert_eq!(h.set_json("k/x", &serde_json::json!(2), Some(1)).unwrap(), SetOutcome::Ok { rev: 2 });
    assert_eq!(h.get_json("k/x").unwrap(), Some((serde_json::json!(2), 2)));
    assert_eq!(h.get("k/missing").unwrap(), None);
}

#[test]
fn binary_blobs_round_trip_without_encoding() {
    let name = start_hub("blob");
    let a = Client::connect(&name, "a").unwrap();
    let b = Client::connect(&name, "b").unwrap();
    subscribe(&b, "img/");

    // 1 MiB of every byte value, including invalid UTF-8 and zeros.
    let blob: Vec<u8> = (0..1024 * 1024).map(|i| (i % 256) as u8).collect();
    a.handle().set("img/frame", Payload::raw(blob.clone()), None).unwrap();

    let (_, value, rev) = next_changed(&b);
    assert_eq!((value.codec, rev), (texlo_core::reg::Codec::Raw, 1));
    assert_eq!(value.bytes, blob, "pushed bytes must be identical");

    let got = b.handle().get("img/frame").unwrap().unwrap();
    assert_eq!(got.value, blob, "stored bytes must be identical");
}

#[test]
fn oversized_values_are_rejected_up_front() {
    let name = start_hub("big");
    let a = Client::connect(&name, "a").unwrap();
    let too_big = Payload::raw(vec![0u8; texlo_core::wire::MAX_VALUE + 1]);
    assert!(a.handle().set("k/big", too_big, None).is_err());
    // connection is still healthy afterwards
    assert!(a.handle().set_json("k/ok", &serde_json::json!(true), None).is_ok());
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("texlo-core-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn saved_state_survives_a_hub_restart_but_live_state_does_not() {
    let dir = temp_dir("restart");
    let first = format!("texlo-persist-a-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&first).unwrap();
    {
        let a = Client::connect(&first, "a").unwrap().handle();
        a.set_json("x/notes/alias/web", &serde_json::json!(["a.com"]), None).unwrap();
        a.set_json("x/notes/sessions/7/cursor", &serde_json::json!(41), None).unwrap();
        a.set_json("x/notes/live/info", &serde_json::json!("running now"), None).unwrap();
        a.set_json("planner/session", &serde_json::json!("not owned by a plugin"), None).unwrap();
    }
    // a new hub over the same folder = Texlo restarted
    let second = format!("texlo-persist-b-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&second).unwrap();
    let b = Client::connect(&second, "b").unwrap().handle();
    assert_eq!(b.get_json("x/notes/alias/web").unwrap(), Some((serde_json::json!(["a.com"]), 1)));
    assert_eq!(b.get_json("x/notes/sessions/7/cursor").unwrap(), Some((serde_json::json!(41), 1)));
    assert_eq!(b.get("x/notes/live/info").unwrap(), None, "live keys are never saved");
    assert_eq!(b.get("planner/session").unwrap(), None, "keys outside x/<plugin>/ are never saved");
    // and the files are where the layout says
    assert!(dir.join("notes/alias/web.txv").exists() && dir.join("notes/sessions/7/cursor.txv").exists());
    assert!(!dir.join("notes/live").exists() && !dir.join("planner").exists());
    // revisions continue, they do not restart
    assert_eq!(b.set_json("x/notes/alias/web", &serde_json::json!([]), Some(1)).unwrap(), texlo_core::reg::SetOutcome::Ok { rev: 2 });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_never_reads_cannot_stall_the_hub_or_other_clients() {
    use interprocess::local_socket::{prelude::*, Stream};
    use std::io::Write;
    let name = start_hub("stall");

    // a "client" that subscribes and then never reads a single byte
    let mut dead = Stream::connect(texlo_core::endpoint::endpoint(&name).unwrap()).unwrap();
    let sub = texlo_core::wire::encode_client(&ClientMsg::Subscribe { prefix: "k/".into() }).unwrap();
    dead.write_all(&sub).unwrap();

    let writer = Client::connect(&name, "writer").unwrap().handle();
    let healthy = Client::connect(&name, "healthy").unwrap();
    subscribe(&healthy, "k/");
    std::thread::sleep(Duration::from_millis(100)); // the raw peer has no reply to wait on

    // ~10 MB of pushes: far more than a stalled peer's outbox plus its socket buffer can hold
    let blob = vec![7u8; 4096];
    let t = std::time::Instant::now();
    for i in 0..2500 {
        writer.set(&format!("k/{i}"), Payload::raw(blob.clone()), None).unwrap();
    }
    assert!(t.elapsed() < Duration::from_secs(20), "writes were held up by the stalled peer: {:?}", t.elapsed());

    let mut seen = 0;
    while let Ok(m) = healthy.events.recv_timeout(Duration::from_secs(5)) {
        if matches!(m, ServerMsg::Changed { .. }) {
            seen += 1;
            if seen == 2500 {
                break;
            }
        }
    }
    assert_eq!(seen, 2500, "the healthy subscriber must receive every push");
}

#[test]
fn listing_and_deleting_saved_data_over_the_hub() {
    let dir = temp_dir("data");
    let name = format!("texlo-data-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&name).unwrap();
    let a = Client::connect(&name, "a").unwrap().handle();
    let b = Client::connect(&name, "b").unwrap().handle(); // another terminal

    a.set_json("x/notes/alias/web", &serde_json::json!(["a.com"]), None).unwrap();
    a.set_json("x/notes/alias/mail", &serde_json::json!(["m.com"]), None).unwrap();
    a.set_json("x/notes/sessions/7/state", &serde_json::json!(1), None).unwrap();
    a.set_json("x/notes/live/info", &serde_json::json!("up"), None).unwrap();
    a.set_json("x/other/k", &serde_json::json!(true), None).unwrap();

    // any client sees the same listing, with sizes and the saved/memory-only distinction
    let list = b.list("x/notes/").unwrap();
    let keys: Vec<(&str, bool)> = list.iter().map(|k| (k.key.as_str(), k.saved)).collect();
    assert_eq!(
        keys,
        vec![("x/notes/alias/mail", true), ("x/notes/alias/web", true), ("x/notes/live/info", false), ("x/notes/sessions/7/state", true)]
    );
    assert_eq!(list[1].size, br#"["a.com"]"#.len() as u64);
    assert!(b.list("x/nothing/").unwrap().is_empty());

    // delete one key, from the other terminal
    assert!(b.delete("x/notes/alias/web").unwrap());
    assert!(!b.delete("x/notes/alias/web").unwrap(), "already gone");
    assert_eq!(a.get("x/notes/alias/web").unwrap(), None);
    assert!(!dir.join("notes/alias/web.txv").exists() && dir.join("notes/alias/mail.txv").exists());

    // clear a plugin: saved data goes, live state and other plugins stay
    assert_eq!(b.delete_prefix("x/notes/").unwrap(), 2);
    assert!(!dir.join("notes").exists(), "folders left empty are removed");
    assert!(a.get("x/notes/live/info").unwrap().is_some(), "live keys survive a clear");
    assert!(a.get("x/other/k").unwrap().is_some());
    assert_eq!(b.delete_prefix("x/notes/").unwrap(), 0);
    // a hostile prefix finds nothing and removes nothing
    assert_eq!(b.delete_prefix("../../").unwrap(), 0);
    assert!(dir.join("other/k.txv").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_over_the_hub_reflects_what_is_saved_and_deleted() {
    let dir = temp_dir("usage");
    let name = format!("texlo-usage-{}", std::process::id());
    Hub::new(Store::open(&dir).unwrap()).start(&name).unwrap();
    let a = Client::connect(&name, "a").unwrap().handle();
    let b = Client::connect(&name, "b").unwrap().handle();

    let empty = b.usage().unwrap();
    assert!(empty.plugins.is_empty() && empty.folder.as_deref().is_some_and(|f| f.ends_with(&dir.file_name().unwrap().to_string_lossy().to_string())));
    a.set("x/big/blob", Payload::raw(vec![1u8; 20_000]), None).unwrap();
    for i in 0..30 {
        a.set_json(&format!("x/chatty/sessions/{i}/state"), &serde_json::json!(i), None).unwrap();
    }
    a.set_json("x/chatty/live/info", &serde_json::json!("not on disk"), None).unwrap();

    let u = b.usage().unwrap();
    let get = |n: &str| u.plugins.iter().find(|p| p.name == n).unwrap().clone();
    assert_eq!((get("big").keys, get("big").bytes), (1, 13 + 20_000));
    assert_eq!(get("chatty").keys, 30, "memory-only keys are not on disk");
    assert_eq!(get("chatty").bytes, (0..30).map(|i| 13 + i.to_string().len() as u64).sum::<u64>());
    assert_eq!(u.total_keys(), 31);
    assert_eq!(u.total_bytes(), get("big").bytes + get("chatty").bytes);
    assert!(u.disk_is_estimate == !cfg!(unix));

    b.delete_prefix("x/chatty/").unwrap();
    let u = a.usage().unwrap();
    assert!(u.plugins.iter().all(|p| p.name != "chatty"), "a cleared plugin's folder is gone: {u:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

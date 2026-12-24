//! Against the real ADS library. Set ADS_LIB to its path; without it these tests say so and do nothing.
use ratatui::{Terminal, backend::TestBackend};
use std::rc::Rc;
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};
use wakebouy_vexlo::{
    Wakebouy,
    ads::{Ads, AdsFeed, discover_regions},
    config,
    model::{Feed, FeedError, Kind, Model, Status},
};

fn lib() -> Option<Rc<Ads>> {
    if std::env::var("ADS_LIB").is_err() {
        eprintln!("skipped: ADS_LIB is not set");
        return None;
    }
    Some(Ads::load().expect("the ADS library loads and matches Wakebouy's ADSEvent layout"))
}
fn id(n: i64) -> i64 {
    780_000 + (std::process::id() as i64 % 10_000) * 10 + n
}
/// Release every attachment this process holds on the region.
fn cleanup(ads: &Ads, id: i64) {
    for _ in 0..8 {
        if ads.destroy(id) != 0 {
            break;
        }
    }
}

#[test]
fn real_send_and_receive_show_up_as_paired_events_with_a_latency() {
    let Some(ads) = lib() else { return };
    let rid = id(1);
    assert_eq!(ads.create(rid), 0);
    let mut feed = AdsFeed::new(ads.clone(), rid, 0);
    let mut m = Model::new("t");
    m.poll(&mut feed); // attaches the observer; nothing has happened yet
    assert_eq!(m.status, Status::Observing);
    for (k, v) in [("temperature", "23.75"), ("status", "hello"), ("counter", "42")] {
        assert!(ads.send(rid, 2, 1, "SET", "string", k, format!("{v}\0").as_bytes()) >= 0);
    }
    for _ in 0..3 {
        assert!(ads.receive_to(rid, 2));
    }
    m.poll(&mut feed);
    assert_eq!(m.totals, [3, 3, 0]);
    assert_eq!(m.dropped, 0);
    let sends: Vec<&str> = m.log.iter().filter(|e| e.kind == Kind::Send).map(|e| e.key.as_str()).collect();
    assert_eq!(sends, ["temperature", "status", "counter"]);
    let first = &m.log[0];
    assert_eq!((first.verb.as_str(), first.type_.as_str(), first.to, first.from, first.value_text().as_str()), ("SET", "string", 2, 1, "23.75"));
    let consumed: Vec<_> = m.log.iter().filter(|e| e.kind == Kind::Consumed).collect();
    assert_eq!(consumed.len(), 3);
    assert!(consumed.iter().all(|e| e.latency_ns.is_some()), "every consume pairs with its send");
    assert!(m.latency().is_some() && m.in_flight() == 0);
    drop(feed);
    cleanup(&ads, rid);
}

#[test]
fn a_tiny_ring_that_overflows_reports_the_loss_and_the_numbers_add_up() {
    let Some(ads) = lib() else { return };
    let rid = id(2);
    assert_eq!(ads.create(rid), 0);
    let mut feed = AdsFeed::new(ads.clone(), rid, 16);
    let mut m = Model::new("t");
    m.poll(&mut feed);
    for i in 0..100 {
        assert!(ads.send(rid, 2, 1, "SET", "string", &format!("k{i}"), b"v\0") >= 0);
        assert!(ads.receive_to(rid, 2));
    }
    m.poll(&mut feed);
    assert!(m.dropped > 0, "a 16-slot ring cannot hold 200 events");
    assert_eq!(m.totals.iter().sum::<u64>() + m.dropped, 200, "seen + dropped is everything that happened");
    drop(feed);
    cleanup(&ads, rid);
}

#[test]
fn a_missing_region_waits_and_is_picked_up_when_it_appears() {
    let Some(ads) = lib() else { return };
    let rid = id(3);
    let mut feed = AdsFeed::new(ads.clone(), rid, 0);
    assert_eq!(feed.read(0, 8).unwrap_err(), FeedError::Gone);
    assert_eq!(ads.create(rid), 0);
    assert!(feed.read(0, 8).is_ok());
    drop(feed);
    cleanup(&ads, rid);
}

/// Not a test: the child process the next test starts. It creates the region, says READY, and holds it until stdin closes.
#[test]
fn helper_process_holds_a_region() {
    let (Some(ads), Ok(rid)) = (lib(), std::env::var("WB_HELPER_ID")) else { return };
    let rid: i64 = rid.parse().unwrap();
    assert_eq!(ads.create(rid), 0);
    println!("READY");
    let mut sink = String::new();
    while std::io::stdin().read_line(&mut sink).map(|n| n > 0).unwrap_or(false) {}
    cleanup(&ads, rid);
}

#[test]
fn another_process_keeps_its_region_when_the_observer_leaves_and_discovery_follows_it() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let Some(ads) = lib() else { return };
    let rid = id(4);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["helper_process_holds_a_region", "--exact", "--nocapture", "--test-threads=1"])
        .env("WB_HELPER_ID", rid.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while out.read_line(&mut line).unwrap() > 0 && !line.contains("READY") {
        line.clear();
    }
    assert!(line.contains("READY"), "the helper process did not create the region");
    assert!(discover_regions().contains(&rid), "{:?}", discover_regions());
    let mut feed = AdsFeed::new(ads.clone(), rid, 0);
    feed.read(0, 8).unwrap();
    drop(feed); // the observer leaves: ObserverDetach + release of our own attachment
    assert!(discover_regions().contains(&rid), "the creator still holds it, so it must still exist");
    assert!(AdsFeed::new(ads.clone(), rid, 0).read(0, 8).is_ok(), "and it can be observed again");
    drop(child.stdin.take()); // the creator exits
    let t = Instant::now();
    while discover_regions().contains(&rid) && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait().unwrap();
    assert!(!discover_regions().contains(&rid), "the last holder leaving removes the region");
}

#[test]
fn the_whole_window_shows_real_traffic() {
    let Some(ads) = lib() else { return };
    let rid = id(5);
    assert_eq!(ads.create(rid), 0);
    let l = ads.clone();
    let mut app = Wakebouy::new(Some(rid), Box::new(move |i| Box::new(AdsFeed::new(l.clone(), i, 0))), Box::new(discover_regions));
    assert!(ads.send(rid, 2, 1, "SET", "string", "live_key", b"live_value\0") >= 0);
    assert!(ads.receive_to(rid, 2));
    app.tick(0.2);
    let mut term = Terminal::new(TestBackend::new(140, 36)).unwrap();
    render_frame(&mut app, &mut term, &Shared::new(), config().cell_size(), REGULAR, 0.0).unwrap();
    let buf = term.backend().buffer();
    let text: String = (0..buf.area.height).flat_map(|y| (0..buf.area.width).map(move |x| (x, y))).map(|(x, y)| buf[(x, y)].symbol().to_string()).collect();
    assert!(text.contains(&rid.to_string()) && text.contains("observing") && text.contains("live_key") && text.contains("live_value") && text.contains("CONSUMED"), "{text}");
    assert!(app.title().unwrap().starts_with("Wakebouy"));
    drop(app);
    cleanup(&ads, rid);
}

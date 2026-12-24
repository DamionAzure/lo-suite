//! The window, drawn headlessly onto a TestBackend with a scripted feed (no ADS library needed).
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};
use wakebouy_vexlo::{
    Wakebouy, config,
    model::{Event, Feed, FeedError, Kind},
};

type Queue = Rc<RefCell<VecDeque<Result<(Vec<Event>, u64), FeedError>>>>;
struct Scripted(Queue);
impl Feed for Scripted {
    fn label(&self) -> String {
        "scripted".into()
    }
    fn read(&mut self, _after: u64, _max: usize) -> Result<(Vec<Event>, u64), FeedError> {
        self.0.borrow_mut().pop_front().unwrap_or(Ok((vec![], 0)))
    }
}
fn ev(seq: u64, kind: Kind, ts_ns: i64, send_seq: u64, key: &str, value: &[u8]) -> Event {
    Event { seq, ts_ns, kind, to: 2, from: 1, dbid: 0, drid: 0, verb: "SET".into(), func: "evt".into(), type_: "string".into(), key: key.into(), value_len: value.len() as u32, captured_len: value.len() as u32, send_seq, value: value.to_vec(), latency_ns: None }
}
fn queue(batches: Vec<Vec<Event>>) -> Queue {
    Rc::new(RefCell::new(batches.into_iter().map(|b| Ok((b, 0))).collect()))
}
fn app(q: &Queue) -> Wakebouy {
    Wakebouy::with_feed("770101", Box::new(Scripted(q.clone())))
}
fn draw(app: &mut Wakebouy, shared: &Shared) -> String {
    let mut term = Terminal::new(TestBackend::new(140, 36)).unwrap();
    render_frame(app, &mut term, shared, config().cell_size(), REGULAR, 0.0).expect("render");
    let buf = term.backend().buffer();
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}
fn key(a: &mut Wakebouy, c: KeyCode) {
    a.key(KeyEvent::new(c, KeyModifiers::NONE));
}
fn traffic() -> Vec<Event> {
    vec![ev(0, Kind::Send, 1_000_000, 0, "temperature", b"23.75\0"), ev(1, Kind::Consumed, 1_250_000, 0, "temperature", b"23.75\0"), ev(2, Kind::Send, 2_000_000, 2, "status", b"hello\0"), ev(3, Kind::Reclaimed, 9_000_000, 2, "status", b"hello\0")]
}

#[test]
fn counters_latency_and_every_event_are_on_screen() {
    let q = queue(vec![traffic()]);
    let mut a = app(&q);
    let t = draw(&mut a, &Shared::new());
    for want in ["Wakebouy", "region 770101", "observing", "SEND 2", "CONSUMED 1", "RECLAIMED 1", "p50 250.0µs", "SEND", "CONSUMED", "RECLAIMED", "temperature", "23.75", "status", "hello", "2←1", "age 7.00ms", "250.0µs"] {
        assert!(t.contains(want), "missing {want:?} in:\n{t}");
    }
}

#[test]
fn the_rate_graph_is_drawn_in_pixels_and_grows_with_traffic() {
    let q = queue(vec![traffic()]);
    let mut a = app(&q);
    a.tick(1.0);
    let shared = Shared::new();
    draw(&mut a, &shared);
    let bars = |s: &Shared| s.sprites().iter().filter(|p| p.tint[2] > 0.9 && p.tint[0] < 0.6 && p.tint[3] > 0.5).count();
    assert_eq!(bars(&shared), 1, "one second with events is one bar");
    for _ in 0..3 {
        q.borrow_mut().push_back(Ok((vec![ev(10 + a.model.log.len() as u64, Kind::Send, 3_000_000, 99, "k", b"v")], 0)));
        a.tick(0.06);
        a.tick(1.0);
    }
    let shared = Shared::new();
    draw(&mut a, &shared);
    assert!(bars(&shared) >= 3);
}

#[test]
fn dropped_events_are_announced_not_hidden() {
    let q = queue(vec![]);
    q.borrow_mut().push_back(Ok((vec![ev(100, Kind::Send, 0, 100, "k", b"v")], 42)));
    let mut a = app(&q);
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("42 events dropped") && t.contains("gaps"), "{t}");
}

#[test]
fn kind_toggles_and_the_text_filter_narrow_the_log_and_say_so() {
    let q = queue(vec![traffic()]);
    let mut a = app(&q);
    key(&mut a, KeyCode::Char('2'));
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("3 of 4 shown") && t.contains("×consumed") && t.contains("✓send"), "{t}");
    key(&mut a, KeyCode::Char('2'));
    key(&mut a, KeyCode::Char('/'));
    for c in "STAT".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("2 of 4 shown") && !t.contains("temperature   "), "{t}");
    assert!(a.cursor().is_some());
    key(&mut a, KeyCode::Esc);
    assert!(!a.should_quit() && a.model.filter.is_empty());
    key(&mut a, KeyCode::Char('q'));
    assert!(a.should_quit());
}

#[test]
fn pause_stops_reading_and_clear_empties_the_view() {
    let q = queue(vec![traffic()]);
    let mut a = app(&q);
    key(&mut a, KeyCode::Char('p'));
    q.borrow_mut().push_back(Ok((vec![ev(50, Kind::Send, 5_000_000, 50, "later", b"x")], 0)));
    a.tick(1.0);
    assert!(draw(&mut a, &Shared::new()).contains("paused") && a.model.log.len() == 4);
    key(&mut a, KeyCode::Char('p'));
    a.tick(1.0);
    assert_eq!(a.model.log.len(), 5);
    key(&mut a, KeyCode::Char('c'));
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("SEND 0") && !t.contains("temperature"), "{t}");
}

#[test]
fn a_region_that_vanishes_is_marked_lost_and_keeps_its_log() {
    let q = queue(vec![traffic()]);
    let mut a = app(&q);
    q.borrow_mut().push_back(Err(FeedError::Gone));
    a.tick(1.0);
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("lost") && t.contains("not found") && t.contains("temperature"), "{t}");
    let q2 = queue(vec![]);
    q2.borrow_mut().push_back(Err(FeedError::Gone));
    let t = draw(&mut app(&q2), &Shared::new());
    assert!(t.contains("waiting"), "{t}");
}

#[test]
fn scrolling_shows_older_lines_and_end_comes_back_to_the_tail() {
    let evs: Vec<Event> = (0..100u64).map(|i| ev(i, Kind::Send, i as i64 * 1000, i, &format!("key{i:03}"), b"v")).collect();
    let q = queue(vec![evs]);
    let mut a = app(&q);
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("key099") && !t.contains("key000"));
    for _ in 0..3 {
        key(&mut a, KeyCode::PageUp);
        draw(&mut a, &Shared::new());
    }
    let t = draw(&mut a, &Shared::new());
    assert!(!t.contains("key099") && t.contains("scrolled up"), "{t}");
    key(&mut a, KeyCode::End);
    assert!(draw(&mut a, &Shared::new()).contains("key099"));
}

#[test]
fn region_tabs_switch_to_another_feed_and_start_fresh() {
    let (qa, qb) = (queue(vec![vec![ev(0, Kind::Send, 0, 0, "from_a", b"1")]]), queue(vec![vec![ev(0, Kind::Send, 0, 0, "from_b", b"2")]]));
    let (ca, cb) = (qa.clone(), qb.clone());
    let connect = Box::new(move |id: i64| -> Box<dyn Feed> { Box::new(Scripted(if id == 1 { ca.clone() } else { cb.clone() })) });
    let mut a = Wakebouy::new(None, connect, Box::new(|| vec![1, 2]));
    assert!(draw(&mut a, &Shared::new()).contains("from_a"));
    key(&mut a, KeyCode::Char(']'));
    let t = draw(&mut a, &Shared::new());
    assert!(t.contains("from_b") && !t.contains("from_a") && t.contains("region 2"), "{t}");
    key(&mut a, KeyCode::Char('['));
    assert_eq!(a.region_idx, 0);
}

#[test]
fn a_hostile_value_is_shown_escaped() {
    let q = queue(vec![vec![ev(0, Kind::Send, 0, 0, "evil", b"a\x1b[31mred\n")]]);
    let t = draw(&mut app(&q), &Shared::new());
    assert!(t.contains("a\\x1b[31mred\\n") && !t.contains('\u{1b}'), "{t}");
}

#[test]
fn a_region_that_appears_after_start_is_picked_up() {
    let ids: Rc<RefCell<Vec<i64>>> = Rc::default();
    let found = ids.clone();
    let q = queue(vec![traffic()]);
    let mut a = Wakebouy::new(None, Box::new(move |_| Box::new(Scripted(q.clone()))), Box::new(move || found.borrow().clone()));
    ids.borrow_mut().push(770101);
    a.tick(2.5);
    let shown = draw(&mut a, &Shared::new());
    assert!(shown.contains("770101") && shown.contains("temperature"), "{shown}");
}

//! What Wakebouy knows about a region's traffic, with no windowing and no library in it: a [`Feed`] hands over
//! observer events, the [`Model`] keeps a bounded log, counters, a per-second rate history, and send-to-consume latency
//! (paired by `send_seq`, never by guessing from the key or address).
use std::collections::{HashMap, VecDeque};

pub const LOG_CAP: usize = 5000;
pub const RATE_SECONDS: usize = 60;
const LATENCY_CAP: usize = 2000;
const PENDING_CAP: usize = 65536;
pub const SEND_SEQ_UNKNOWN: u64 = u64::MAX;
const BATCH: usize = 512;
const BATCHES_PER_POLL: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Send,
    Consumed,
    Reclaimed,
    Other(u8),
}
impl Kind {
    pub fn from_u8(k: u8) -> Kind {
        match k {
            1 => Kind::Send,
            2 => Kind::Consumed,
            3 => Kind::Reclaimed,
            o => Kind::Other(o),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Send => "SEND",
            Kind::Consumed => "CONSUMED",
            Kind::Reclaimed => "RECLAIMED",
            Kind::Other(_) => "?",
        }
    }
    fn slot(self) -> Option<usize> {
        match self {
            Kind::Send => Some(0),
            Kind::Consumed => Some(1),
            Kind::Reclaimed => Some(2),
            Kind::Other(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Event {
    pub seq: u64,
    pub ts_ns: i64,
    pub kind: Kind,
    pub to: u8,
    pub from: u8,
    pub dbid: u8,
    pub drid: u8,
    pub verb: String,
    pub func: String,
    pub type_: String,
    pub key: String,
    pub value_len: u32,
    pub captured_len: u32,
    pub send_seq: u64,
    pub value: Vec<u8>,
    /// For CONSUMED: time since its SEND. For RECLAIMED: how long it sat unread. Only when the SEND was observed.
    pub latency_ns: Option<i64>,
}

impl Event {
    pub fn truncated(&self) -> bool {
        self.captured_len < self.value_len
    }
    /// The captured value as one printable line: text if it is text, otherwise hex. Control characters are escaped.
    pub fn value_text(&self) -> String {
        let body: &[u8] = match self.value.split_last() {
            Some((0, rest)) => rest, // a trailing NUL is a C string terminator
            _ => &self.value,
        };
        let mut out = String::new();
        match std::str::from_utf8(body) {
            Ok(s) if !s.is_empty() => {
                for c in s.chars() {
                    match c {
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
                        c => out.push(c),
                    }
                }
            }
            _ => {
                if self.value.is_empty() {
                    out.push_str("(empty)");
                } else {
                    let hex: Vec<String> = self.value.iter().take(24).map(|b| format!("{b:02x}")).collect();
                    out.push_str(&hex.join(" "));
                    if self.value.len() > 24 {
                        out.push_str(" …");
                    }
                }
            }
        }
        if self.truncated() {
            out.push_str(&format!(" …[{} of {} bytes]", self.captured_len, self.value_len));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FeedError {
    /// No such region (yet).
    Gone,
    Other(i32),
}

pub trait Feed {
    fn label(&self) -> String;
    /// Events with `seq > after`, at most `max`, and how many were lost to the ring being overwritten.
    fn read(&mut self, after: u64, max: usize) -> Result<(Vec<Event>, u64), FeedError>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Waiting(String),
    Observing,
    Lost(String),
}

pub struct Model {
    pub label: String,
    pub status: Status,
    pub log: VecDeque<Event>,
    /// SEND, CONSUMED, RECLAIMED totals since we started watching.
    pub totals: [u64; 3],
    pub dropped: u64,
    pub last_seq: Option<u64>,
    pub t0_ns: Option<i64>,
    /// Completed one-second buckets, oldest first, newest last.
    pub rates: VecDeque<u32>,
    bucket: u32,
    bucket_time: f32,
    pending: HashMap<u64, i64>,
    pending_order: VecDeque<u64>,
    latencies: VecDeque<i64>,
    pub show: [bool; 3],
    pub filter: String,
    /// How many lines the view is scrolled up from the newest (0 follows the tail).
    pub scroll: usize,
}

impl Model {
    pub fn new(label: &str) -> Model {
        Model {
            label: label.to_string(),
            status: Status::Waiting("connecting".into()),
            log: VecDeque::new(),
            totals: [0; 3],
            dropped: 0,
            last_seq: None,
            t0_ns: None,
            rates: VecDeque::from(vec![0; RATE_SECONDS]),
            bucket: 0,
            bucket_time: 0.0,
            pending: HashMap::new(),
            pending_order: VecDeque::new(),
            latencies: VecDeque::new(),
            show: [true; 3],
            filter: String::new(),
            scroll: 0,
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.bucket_time += dt;
        while self.bucket_time >= 1.0 {
            self.bucket_time -= 1.0;
            self.rates.pop_front();
            self.rates.push_back(self.bucket);
            self.bucket = 0;
        }
    }

    /// Events per second over the last full second (or the running second if nothing completed yet).
    pub fn rate(&self) -> u32 {
        *self.rates.back().unwrap_or(&0)
    }
    /// The newest bucket plus the one in progress, for the graph's last bar.
    pub fn rates_with_current(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.rates.iter().skip(1).copied().collect();
        v.push(self.bucket);
        v
    }

    pub fn poll(&mut self, feed: &mut dyn Feed) {
        for _ in 0..BATCHES_PER_POLL {
            match feed.read(self.last_seq.unwrap_or(0), BATCH) {
                Ok((events, dropped)) => {
                    self.status = Status::Observing;
                    self.dropped += dropped;
                    let n = events.len();
                    for e in events {
                        self.add(e);
                    }
                    if n < BATCH {
                        break;
                    }
                }
                Err(e) => {
                    let why = match e {
                        FeedError::Gone => "region not found (waiting for it)".to_string(),
                        FeedError::Other(c) => format!("observer failed (error {c})"),
                    };
                    self.status = if self.last_seq.is_some() || self.totals.iter().any(|&t| t > 0) { Status::Lost(why) } else { Status::Waiting(why) };
                    break;
                }
            }
        }
    }

    fn add(&mut self, mut e: Event) {
        self.last_seq = Some(self.last_seq.map_or(e.seq, |s| s.max(e.seq)));
        self.t0_ns.get_or_insert(e.ts_ns);
        if let Some(s) = e.kind.slot() {
            self.totals[s] += 1;
        }
        self.bucket += 1;
        match e.kind {
            Kind::Send => {
                if self.pending.len() >= PENDING_CAP {
                    while let Some(old) = self.pending_order.pop_front() {
                        if self.pending.remove(&old).is_some() {
                            break;
                        }
                    }
                }
                self.pending.insert(e.seq, e.ts_ns);
                self.pending_order.push_back(e.seq);
            }
            Kind::Consumed | Kind::Reclaimed => {
                if e.send_seq != SEND_SEQ_UNKNOWN
                    && let Some(sent) = self.pending.remove(&e.send_seq) {
                        let lat = (e.ts_ns - sent).max(0);
                        e.latency_ns = Some(lat);
                        if e.kind == Kind::Consumed {
                            if self.latencies.len() == LATENCY_CAP {
                                self.latencies.pop_front();
                            }
                            self.latencies.push_back(lat);
                        }
                    }
            }
            Kind::Other(_) => {}
        }
        if self.log.len() == LOG_CAP {
            self.log.pop_front();
            self.scroll = self.scroll.min(self.log.len());
        }
        if self.scroll > 0 {
            self.scroll += 1; // keep the lines under the cursor still while new ones arrive below
        }
        self.log.push_back(e);
    }

    /// (p50, p99, samples) of send-to-consume latency in nanoseconds over the last [`LATENCY_CAP`] consumed messages.
    pub fn latency(&self) -> Option<(i64, i64, usize)> {
        if self.latencies.is_empty() {
            return None;
        }
        let mut v: Vec<i64> = self.latencies.iter().copied().collect();
        v.sort_unstable();
        let at = |p: f64| v[(((v.len() - 1) as f64) * p).round() as usize];
        Some((at(0.50), at(0.99), v.len()))
    }

    /// Messages sent whose consume or reclaim we have not seen (and whose SEND we did).
    pub fn in_flight(&self) -> usize {
        self.pending.len()
    }

    pub fn passes(&self, e: &Event) -> bool {
        if let Some(s) = e.kind.slot()
            && !self.show[s] {
                return false;
            }
        if self.filter.is_empty() {
            return true;
        }
        let f = self.filter.to_lowercase();
        [&e.key, &e.func, &e.verb, &e.type_].iter().any(|s| s.to_lowercase().contains(&f))
    }

    pub fn visible_count(&self) -> usize {
        self.log.iter().filter(|e| self.passes(e)).count()
    }

    /// The `height` lines to draw, oldest first, honouring the filters and the scroll position.
    pub fn window(&self, height: usize) -> Vec<&Event> {
        let all: Vec<&Event> = self.log.iter().filter(|e| self.passes(e)).collect();
        let end = all.len().saturating_sub(self.scroll.min(all.len().saturating_sub(1)));
        let start = end.saturating_sub(height);
        all[start..end].to_vec()
    }

    pub fn scroll_by(&mut self, delta: i32) {
        let max = self.visible_count().saturating_sub(1);
        self.scroll = (self.scroll as i64 + delta as i64).clamp(0, max as i64) as usize;
    }

    pub fn clear(&mut self) {
        let keep = (self.last_seq, self.status.clone());
        let label = self.label.clone();
        let (show, filter) = (self.show, std::mem::take(&mut self.filter));
        *self = Model::new(&label);
        self.last_seq = keep.0; // keep reading from where we were; a cleared view does not replay old events
        self.status = keep.1;
        self.show = show;
        self.filter = filter;
    }

    pub fn rel_secs(&self, e: &Event) -> f64 {
        (e.ts_ns - self.t0_ns.unwrap_or(e.ts_ns)) as f64 / 1e9
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn ev(seq: u64, kind: Kind, ts_ns: i64, send_seq: u64) -> Event {
        Event { seq, ts_ns, kind, to: 2, from: 1, dbid: 0, drid: 0, verb: "SET".into(), func: "f".into(), type_: "string".into(), key: format!("k{seq}"), value_len: 3, captured_len: 3, send_seq, value: b"abc".to_vec(), latency_ns: None }
    }
    struct Fake(VecDeque<Result<(Vec<Event>, u64), FeedError>>);
    impl Feed for Fake {
        fn label(&self) -> String {
            "fake".into()
        }
        fn read(&mut self, _after: u64, _max: usize) -> Result<(Vec<Event>, u64), FeedError> {
            self.0.pop_front().unwrap_or(Ok((vec![], 0)))
        }
    }
    fn feed(batches: Vec<Vec<Event>>) -> Fake {
        Fake(batches.into_iter().map(|b| Ok((b, 0))).collect())
    }

    #[test]
    fn consumed_is_paired_with_its_send_by_send_seq_even_when_key_and_address_repeat() {
        let mut m = Model::new("1");
        // two sends with the SAME key; the second consume belongs to the second send
        let mut a = ev(0, Kind::Send, 1_000, 0);
        let mut b = ev(1, Kind::Send, 2_000, 1);
        a.key = "ping".into();
        b.key = "ping".into();
        let mut ca = ev(2, Kind::Consumed, 1_500, 0);
        let mut cb = ev(3, Kind::Consumed, 9_000, 1);
        ca.key = "ping".into();
        cb.key = "ping".into();
        m.poll(&mut feed(vec![vec![a, b, ca, cb]]));
        let lat: Vec<Option<i64>> = m.log.iter().map(|e| e.latency_ns).collect();
        assert_eq!(lat, vec![None, None, Some(500), Some(7_000)]);
        assert_eq!(m.totals, [2, 2, 0]);
        assert_eq!(m.in_flight(), 0);
    }

    #[test]
    fn an_unobserved_send_gives_no_latency_and_no_invented_number() {
        let mut m = Model::new("1");
        m.poll(&mut feed(vec![vec![ev(5, Kind::Consumed, 100, SEND_SEQ_UNKNOWN), ev(6, Kind::Consumed, 200, 3)]]));
        assert!(m.log.iter().all(|e| e.latency_ns.is_none()));
        assert_eq!(m.latency(), None);
    }

    #[test]
    fn reclaimed_reports_its_age_but_stays_out_of_the_latency_stats() {
        let mut m = Model::new("1");
        m.poll(&mut feed(vec![vec![ev(0, Kind::Send, 0, 0), ev(1, Kind::Reclaimed, 5_000_000, 0)]]));
        assert_eq!(m.log[1].latency_ns, Some(5_000_000));
        assert_eq!(m.totals, [1, 0, 1]);
        assert_eq!(m.latency(), None);
    }

    #[test]
    fn percentiles_come_from_the_consumed_latencies() {
        let mut m = Model::new("1");
        let mut evs = vec![];
        for i in 0..100u64 {
            evs.push(ev(2 * i, Kind::Send, 0, 2 * i));
            evs.push(ev(2 * i + 1, Kind::Consumed, (i as i64 + 1) * 1000, 2 * i));
        }
        m.poll(&mut feed(vec![evs]));
        let (p50, p99, n) = m.latency().unwrap();
        assert_eq!(n, 100);
        assert!((p50 - 50_000).abs() <= 1000 && p99 >= 99_000, "{p50} {p99}");
    }

    #[test]
    fn dropped_events_are_counted_and_never_hidden() {
        let mut m = Model::new("1");
        let mut f = Fake(VecDeque::from(vec![Ok((vec![ev(10, Kind::Send, 0, 10)], 7)), Ok((vec![ev(11, Kind::Send, 0, 11)], 3))]));
        m.poll(&mut f);
        m.poll(&mut f);
        assert_eq!(m.dropped, 10);
        assert_eq!(m.last_seq, Some(11));
    }

    #[test]
    fn the_log_is_bounded_and_the_rate_history_follows_the_clock() {
        let mut m = Model::new("1");
        let evs: Vec<Event> = (0..(LOG_CAP as u64 + 10)).map(|i| ev(i, Kind::Send, i as i64, i)).collect();
        for chunk in evs.chunks(BATCH) {
            m.poll(&mut feed(vec![chunk.to_vec()]));
        }
        assert_eq!(m.log.len(), LOG_CAP);
        assert_eq!(m.log.front().unwrap().seq, 10);
        assert_eq!(m.totals[0], LOG_CAP as u64 + 10);
        let mut m = Model::new("1");
        m.poll(&mut feed(vec![vec![ev(0, Kind::Send, 0, 0), ev(1, Kind::Send, 0, 1), ev(2, Kind::Send, 0, 2)]]));
        assert_eq!(m.rates_with_current().last(), Some(&3));
        m.tick(1.0);
        assert_eq!(m.rate(), 3);
        m.poll(&mut feed(vec![vec![ev(3, Kind::Send, 0, 3)]]));
        m.tick(1.0);
        assert_eq!((m.rate(), m.rates.len()), (1, RATE_SECONDS));
        m.tick(5.0);
        assert_eq!(m.rate(), 0);
    }

    #[test]
    fn filters_by_kind_and_by_text_and_scrolls_without_losing_its_place() {
        let mut m = Model::new("1");
        let mut evs = vec![];
        for i in 0..30u64 {
            let mut e = ev(i, if i % 3 == 0 { Kind::Consumed } else { Kind::Send }, i as i64, i);
            e.key = if i % 2 == 0 { "even".into() } else { "odd".into() };
            evs.push(e);
        }
        m.poll(&mut feed(vec![evs]));
        m.show[0] = false;
        assert!(m.log.iter().filter(|e| m.passes(e)).all(|e| e.kind == Kind::Consumed));
        m.show[0] = true;
        m.filter = "EVEN".into();
        assert!(m.log.iter().filter(|e| m.passes(e)).all(|e| e.key == "even"));
        m.filter.clear();
        assert_eq!(m.window(5).last().unwrap().seq, 29);
        m.scroll_by(10);
        assert_eq!(m.window(5).last().unwrap().seq, 19);
        m.poll(&mut feed(vec![vec![ev(30, Kind::Send, 30, 30)]]));
        assert_eq!(m.window(5).last().unwrap().seq, 19, "new events arrive below while scrolled up");
        m.scroll_by(-1000);
        assert_eq!(m.window(5).last().unwrap().seq, 30);
        m.scroll_by(1000);
        assert_eq!(m.window(5).last().unwrap().seq, 0, "cannot scroll past the oldest line");
    }

    #[test]
    fn value_text_shows_text_escapes_controls_hexes_binary_and_flags_truncation() {
        let mut e = ev(0, Kind::Send, 0, 0);
        e.value = b"hello\0".to_vec();
        assert_eq!(e.value_text(), "hello");
        e.value = b"a\nb\x1b[0m".to_vec();
        assert_eq!(e.value_text(), "a\\nb\\x1b[0m");
        e.value = vec![0xff, 0x00, 0x10];
        assert_eq!(e.value_text(), "ff 00 10");
        e.value = b"abc".to_vec();
        e.value_len = 5000;
        e.captured_len = 3;
        assert!(e.value_text().ends_with("…[3 of 5000 bytes]"));
        e.value.clear();
        e.value_len = 0;
        e.captured_len = 0;
        assert_eq!(e.value_text(), "(empty)");
    }

    #[test]
    fn a_region_that_is_not_there_waits_and_one_that_disappears_is_marked_lost() {
        let mut m = Model::new("1");
        m.poll(&mut Fake(VecDeque::from(vec![Err(FeedError::Gone)])));
        assert!(matches!(&m.status, Status::Waiting(w) if w.contains("not found")));
        m.poll(&mut feed(vec![vec![ev(0, Kind::Send, 0, 0)]]));
        assert_eq!(m.status, Status::Observing);
        m.poll(&mut Fake(VecDeque::from(vec![Err(FeedError::Gone)])));
        assert!(matches!(&m.status, Status::Lost(_)));
        assert_eq!(m.log.len(), 1, "what we saw stays on screen");
    }

    #[test]
    fn clear_empties_the_view_but_does_not_replay_old_events() {
        let mut m = Model::new("1");
        m.poll(&mut feed(vec![vec![ev(0, Kind::Send, 0, 0), ev(1, Kind::Send, 0, 1)]]));
        m.show[1] = false;
        m.clear();
        assert!(m.log.is_empty() && m.totals == [0; 3] && m.last_seq == Some(1) && !m.show[1]);
    }
}

//! What Countant knows about a region, with no windowing and no library in it: a [`Source`] hands over raw rows,
//! the [`Model`] turns them into display rows, notices what changed, and keeps a short history of numbers.
use std::collections::VecDeque;

pub const HISTORY: usize = 120;
/// How long a changed value stays marked as "just changed", in model-clock seconds.
pub const FLASH_SECS: f32 = 1.5;
const TEXT_LIMIT: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    /// The variable was being written at that instant; try again next poll.
    Busy,
    TooLarge(u64),
    Error(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawRow {
    pub addr: u16,
    pub name: String,
    pub ty: u8,
    pub value: Raw,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SourceError {
    /// No such region (yet).
    Gone,
    /// The region has an access key and ours was wrong or missing.
    Denied,
    Other(i32),
}

pub trait Source {
    fn label(&self) -> String;
    fn read(&mut self) -> Result<Vec<RawRow>, SourceError>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Nothing read yet; the reason says what we are waiting for.
    Waiting(String),
    Live,
    /// Showing the last values we saw; the reason says why they are old.
    Stale(String),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub addr: u16,
    pub name: String,
    pub ty: u8,
    pub text: String,
    pub raw: Raw,
    pub changes: u32,
    /// Model-clock time of the last change, if it ever changed while we watched.
    pub changed_at: Option<f32>,
    pub history: VecDeque<f64>,
}

impl Row {
    pub fn type_name(&self) -> &'static str {
        type_name(self.ty)
    }
    /// 1.0 right after a change, fading to 0.0 over [`FLASH_SECS`].
    pub fn flash(&self, now: f32) -> f32 {
        self.changed_at.map(|t| (1.0 - (now - t) / FLASH_SECS).clamp(0.0, 1.0)).unwrap_or(0.0)
    }
    pub fn is_numeric(&self) -> bool {
        matches!(self.raw, Raw::Int(_) | Raw::Float(_))
    }
}

pub fn type_name(ty: u8) -> &'static str {
    match ty {
        1 => "i64",
        2 => "f64",
        3 => "bytes",
        4 => "string",
        _ => "?",
    }
}

/// A value as one line of printable text: control characters become `\n`, `\t`, `\xNN` so a hostile value cannot
/// draw or move anything it should not. Very long values are cut.
pub fn escape(s: &str) -> String {
    let mut out = String::new();
    for (n, c) in s.chars().enumerate() {
        if n >= TEXT_LIMIT {
            out.push('…');
            break;
        }
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn render_raw(raw: &Raw) -> String {
    match raw {
        Raw::Int(i) => i.to_string(),
        Raw::Float(f) => format!("{f}"),
        Raw::Text(s) => escape(s),
        Raw::Bytes(b) if b.is_empty() => "(empty)".into(),
        Raw::Bytes(b) => {
            let shown: Vec<String> = b.iter().take(32).map(|x| format!("{x:02x}")).collect();
            format!("{}{} ({} bytes)", shown.join(" "), if b.len() > 32 { " …" } else { "" }, b.len())
        }
        Raw::Busy => "(being written)".into(),
        Raw::TooLarge(n) => format!("({n} bytes, too large to show)"),
        Raw::Error(e) => format!("(error {e})"),
    }
}

pub struct Model {
    pub label: String,
    pub status: Status,
    pub rows: Vec<Row>,
    pub clock: f32,
    pub polls: u64,
    pub filter: String,
    /// Address of the selected variable (stays on the same variable when rows are added or removed).
    pub selected: Option<u16>,
}

impl Model {
    pub fn new(label: &str) -> Model {
        Model { label: label.to_string(), status: Status::Waiting("connecting".into()), rows: Vec::new(), clock: 0.0, polls: 0, filter: String::new(), selected: None }
    }

    pub fn tick(&mut self, dt: f32) {
        self.clock += dt;
    }

    /// Read the source once and fold the result in. The first read of a variable never counts as a change.
    pub fn refresh(&mut self, src: &mut dyn Source) {
        self.polls += 1;
        match src.read() {
            Ok(raws) => {
                self.status = Status::Live;
                let mut next: Vec<Row> = Vec::with_capacity(raws.len());
                for r in raws {
                    let old = self.rows.iter().position(|o| o.addr == r.addr && o.name == r.name && o.ty == r.ty);
                    let mut row = match old {
                        Some(i) => self.rows.swap_remove(i),
                        None => Row { addr: r.addr, name: r.name.clone(), ty: r.ty, text: String::new(), raw: r.value.clone(), changes: 0, changed_at: None, history: VecDeque::new() },
                    };
                    let first = row.text.is_empty() && row.changes == 0 && row.changed_at.is_none() && row.history.is_empty();
                    if matches!(r.value, Raw::Busy) {
                        next.push(row); // keep what we showed; the writer is mid-update
                        continue;
                    }
                    let text = render_raw(&r.value);
                    if !first && text != row.text {
                        row.changes += 1;
                        row.changed_at = Some(self.clock);
                    }
                    row.text = text;
                    if let Some(x) = match r.value {
                        Raw::Int(i) => Some(i as f64),
                        Raw::Float(f) => Some(f),
                        _ => None,
                    } {
                        if row.history.len() == HISTORY {
                            row.history.pop_front();
                        }
                        row.history.push_back(x);
                    }
                    row.raw = r.value;
                    next.push(row);
                }
                next.sort_by_key(|r| r.addr);
                self.rows = next;
                if let Some(a) = self.selected
                    && !self.rows.iter().any(|r| r.addr == a) {
                        self.selected = None;
                    }
                if self.selected.is_none() {
                    self.selected = self.rows.first().map(|r| r.addr);
                }
            }
            Err(e) => {
                let why = match e {
                    SourceError::Gone => "region not found (waiting for it)".to_string(),
                    SourceError::Denied => "wrong or missing access key (start with --key)".to_string(),
                    SourceError::Other(c) => format!("read failed (error {c})"),
                };
                self.status = if self.rows.is_empty() { Status::Waiting(why) } else { Status::Stale(why) };
            }
        }
    }

    /// Rows that pass the name filter (case-insensitive substring).
    pub fn visible(&self) -> Vec<&Row> {
        let f = self.filter.to_lowercase();
        self.rows.iter().filter(|r| f.is_empty() || r.name.to_lowercase().contains(&f)).collect()
    }

    /// Change the name filter. The selection always stays on a variable the table is showing.
    pub fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        let shown = self.selected.is_some_and(|a| self.visible().iter().any(|r| r.addr == a));
        if !shown {
            self.selected = self.visible().first().map(|r| r.addr);
        }
    }

    pub fn selected_row(&self) -> Option<&Row> {
        let a = self.selected?;
        self.rows.iter().find(|r| r.addr == a)
    }

    /// Move the selection by `delta` rows within the visible list (clamped).
    pub fn select_by(&mut self, delta: i32) {
        let vis: Vec<u16> = self.visible().iter().map(|r| r.addr).collect();
        if vis.is_empty() {
            return;
        }
        let cur = self.selected.and_then(|a| vis.iter().position(|&v| v == a)).unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, vis.len() as i32 - 1) as usize;
        self.selected = Some(vis[next]);
    }

    pub fn select_addr(&mut self, addr: u16) {
        if self.rows.iter().any(|r| r.addr == addr) {
            self.selected = Some(addr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Vec<Result<Vec<RawRow>, SourceError>>);
    impl Source for Fake {
        fn label(&self) -> String {
            "fake".into()
        }
        fn read(&mut self) -> Result<Vec<RawRow>, SourceError> {
            if self.0.len() > 1 { self.0.remove(0) } else { self.0[0].clone() }
        }
    }
    fn row(addr: u16, name: &str, ty: u8, v: Raw) -> RawRow {
        RawRow { addr, name: name.into(), ty, value: v }
    }

    #[test]
    fn first_read_is_not_a_change_and_a_later_difference_is() {
        let mut m = Model::new("r");
        let mut s = Fake(vec![Ok(vec![row(0, "n", 1, Raw::Int(1))]), Ok(vec![row(0, "n", 1, Raw::Int(1))]), Ok(vec![row(0, "n", 1, Raw::Int(2))])]);
        m.refresh(&mut s);
        assert_eq!((m.rows[0].changes, m.rows[0].changed_at), (0, None));
        m.refresh(&mut s);
        assert_eq!(m.rows[0].changes, 0, "same value again is not a change");
        m.tick(3.0);
        m.refresh(&mut s);
        assert_eq!((m.rows[0].changes, m.rows[0].text.as_str(), m.rows[0].changed_at), (1, "2", Some(3.0)));
        assert!(m.rows[0].flash(3.0) > 0.99 && m.rows[0].flash(3.0 + FLASH_SECS) == 0.0);
    }

    #[test]
    fn numeric_history_is_kept_and_capped() {
        let mut m = Model::new("r");
        for i in 0..(HISTORY + 30) {
            m.refresh(&mut Fake(vec![Ok(vec![row(0, "x", 2, Raw::Float(i as f64))])]));
        }
        assert_eq!(m.rows[0].history.len(), HISTORY);
        assert_eq!(*m.rows[0].history.back().unwrap(), (HISTORY + 29) as f64);
        assert_eq!(*m.rows[0].history.front().unwrap(), 30.0);
    }

    #[test]
    fn a_busy_variable_keeps_its_last_text_and_is_not_a_change() {
        let mut m = Model::new("r");
        let mut s = Fake(vec![Ok(vec![row(0, "s", 4, Raw::Text("a".into()))]), Ok(vec![row(0, "s", 4, Raw::Busy)])]);
        m.refresh(&mut s);
        m.refresh(&mut s);
        assert_eq!((m.rows[0].text.as_str(), m.rows[0].changes), ("a", 0));
    }

    #[test]
    fn control_characters_never_reach_the_screen() {
        assert_eq!(escape("a\nb\x1b[31m\u{7f}"), "a\\nb\\x1b[31m\\x7f");
        assert!(escape(&"x".repeat(5000)).chars().count() <= TEXT_LIMIT + 1);
        assert_eq!(render_raw(&Raw::Bytes(vec![1, 0xff, 0x10])), "01 ff 10 (3 bytes)");
        assert!(render_raw(&Raw::Bytes(vec![0; 100])).contains('…'));
    }

    #[test]
    fn region_going_away_keeps_the_last_values_and_says_why() {
        let mut m = Model::new("r");
        let mut s = Fake(vec![Ok(vec![row(0, "n", 1, Raw::Int(5))]), Err(SourceError::Gone)]);
        m.refresh(&mut s);
        m.refresh(&mut s);
        assert_eq!(m.rows.len(), 1);
        assert!(matches!(&m.status, Status::Stale(w) if w.contains("not found")));
        let mut m2 = Model::new("r");
        m2.refresh(&mut Fake(vec![Err(SourceError::Denied)]));
        assert!(matches!(&m2.status, Status::Waiting(w) if w.contains("key")));
    }

    #[test]
    fn selection_survives_rows_changing_and_moves_within_the_filter() {
        let mut m = Model::new("r");
        let mut s = Fake(vec![Ok(vec![row(0, "alpha", 1, Raw::Int(1)), row(1, "beta", 1, Raw::Int(1)), row(2, "alpine", 1, Raw::Int(1))])]);
        m.refresh(&mut s);
        assert_eq!(m.selected, Some(0));
        m.select_by(5);
        assert_eq!(m.selected, Some(2));
        m.set_filter("AL".into());
        assert_eq!(m.visible().iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["alpha", "alpine"]);
        assert_eq!(m.selected, Some(2), "the selected variable is still shown, so it stays selected");
        m.select_by(-5);
        assert_eq!(m.selected, Some(0));
        m.set_filter("beta".into());
        assert_eq!(m.selected, Some(1), "a filter that hides the selection moves it to the first shown row");
        m.set_filter("nomatch".into());
        assert_eq!(m.selected, None);
        m.refresh(&mut Fake(vec![Ok(vec![row(0, "alpha", 1, Raw::Int(1))])]));
        assert_eq!(m.selected, Some(0), "a selection whose variable vanished falls back to the first row");
    }
}

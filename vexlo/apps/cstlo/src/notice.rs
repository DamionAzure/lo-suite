//! Remarks about the computer itself: a pet says something when the processor has been busy for a while or memory
//! is nearly full. It reads only the total figures in `/proc` (Linux); elsewhere it stays quiet.

/// How long between remarks.
const QUIET: f32 = 600.0;

#[derive(Default)]
pub struct Notice {
    since: f32,
    wait: f32,
    prev: Option<(u64, u64)>,
    busy: u32,
}

/// (total, idle) ticks from the first line of `/proc/stat`.
fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
    let n: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).map(|v| v.parse().ok()).collect::<Option<_>>()?;
    (n.len() >= 4).then(|| (n.iter().sum(), n[3] + n.get(4).copied().unwrap_or(0)))
}

/// Share of memory still available, 0..1.
fn memory_free(info: &str) -> Option<f32> {
    let find = |key: &str| -> Option<f32> { info.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok()) };
    Some(find("MemAvailable:")? / find("MemTotal:").filter(|t| *t > 0.0)?)
}

impl Notice {
    /// Call often; looks every five seconds. `stat` and `meminfo` give the file contents.
    pub fn step(&mut self, dt: f32, stat: impl FnOnce() -> Option<String>, meminfo: impl FnOnce() -> Option<String>) -> Option<&'static str> {
        self.wait = (self.wait - dt).max(0.0);
        self.since += dt;
        if self.since < 5.0 {
            return None;
        }
        self.since = 0.0;
        let now = stat().and_then(|t| cpu_ticks(&t));
        if let (Some((t0, i0)), Some((t1, i1))) = (self.prev, now) {
            let (total, idle) = (t1.saturating_sub(t0), i1.saturating_sub(i0));
            let high = total > 0 && idle.min(total) * 100 < total * 15;
            self.busy = if high { self.busy + 1 } else { 0 };
        }
        self.prev = now;
        if self.wait > 0.0 {
            return None;
        }
        let line = if self.busy >= 4 {
            "Phew, your computer is working hard."
        } else if meminfo().and_then(|t| memory_free(&t)).is_some_and(|f| f < 0.07) {
            "Memory is nearly full!"
        } else {
            return None;
        };
        self.wait = QUIET;
        Some(line)
    }

    pub fn system(&mut self, dt: f32) -> Option<&'static str> {
        let read = |p: &str| std::fs::read_to_string(p).ok();
        self.step(dt, || read("/proc/stat"), || read("/proc/meminfo"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speaks_after_twenty_busy_seconds_or_full_memory_and_then_holds_its_tongue() {
        let mut n = Notice::default();
        let stat = |i: u64| Some(format!("cpu  {} 0 0 {} 0 0 0 0\ncpu0 1 2 3 4\n", i * 95, i * 5));
        let fine = || Some("MemTotal: 100 kB\nMemAvailable: 50 kB\n".to_string());
        let said: Vec<_> = (1..=200).filter_map(|i| n.step(5.0, || stat(i), fine).map(|l| (i, l))).collect();
        assert_eq!(said, [(5, "Phew, your computer is working hard."), (125, "Phew, your computer is working hard.")]);
        let mut m = Notice::default();
        assert_eq!(m.step(5.0, || None, || Some("MemTotal: 100 kB\nMemAvailable: 3 kB\n".into())), Some("Memory is nearly full!"));
        assert_eq!(m.step(5.0, || None, || None), None);
        let mut q = Notice::default();
        assert!((1..100).all(|_| q.step(5.0, || None, || None).is_none()), "nothing to read, nothing said");
    }
}

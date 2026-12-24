//! System meters: CPU use with a short history, memory, load and uptime. Linux only for now (read from `/proc`);
//! elsewhere the widget says so instead of showing made-up numbers.
use crate::frame::{ACCENT, Body, DIM, GOOD, Io, Painter, TEXT, WARM, with_alpha};

/// Cumulative CPU time counters from the first line of `/proc/stat` (in clock ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    pub idle: u64,
}

pub fn parse_cpu(stat: &str) -> Option<CpuTimes> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let n: Vec<u64> = line.split_whitespace().skip(1).map(|v| v.parse().ok()).collect::<Option<_>>()?;
    if n.len() < 4 {
        return None;
    }
    // user nice system idle iowait irq softirq steal (guest time is already inside user)
    let total: u64 = n.iter().take(8).sum();
    let idle = n[3] + n.get(4).copied().unwrap_or(0);
    Some(CpuTimes { total, idle })
}

/// Busy share between two readings, 0..1; `None` if no time passed or the counters went backwards.
pub fn cpu_fraction(before: CpuTimes, after: CpuTimes) -> Option<f32> {
    let total = after.total.checked_sub(before.total)?;
    let idle = after.idle.checked_sub(before.idle)?;
    (total > 0).then(|| (1.0 - idle as f32 / total as f32).clamp(0.0, 1.0))
}

/// The per-core lines (`cpu0`, `cpu1`, ...) of `/proc/stat`.
pub fn parse_cores(stat: &str) -> Vec<CpuTimes> {
    stat.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(' ')?;
            let n = name.strip_prefix("cpu")?;
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| parse_cpu(&format!("cpu  {rest}")))?
        })
        .collect()
}

/// Bytes (received, sent) from `/proc/net/dev`, skipping loopback and virtual interfaces that would count the same
/// traffic twice.
pub fn parse_net(dev: &str) -> Option<(u64, u64)> {
    let mut sum = None;
    for line in dev.lines() {
        let Some((name, rest)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name == "lo" || ["veth", "docker", "br-", "virbr", "tun", "tap", "wg"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let n: Vec<u64> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        if n.len() >= 9 {
            let s = sum.get_or_insert((0u64, 0u64));
            s.0 = s.0.saturating_add(n[0]);
            s.1 = s.1.saturating_add(n[8]);
        }
    }
    sum
}

/// "3.1 MB/s", "12 KB/s".
pub fn rate_text(bytes_per_second: f32) -> String {
    let k = bytes_per_second.max(0.0) / 1024.0;
    if k >= 1024.0 { format!("{:.1} MB/s", k / 1024.0) } else { format!("{k:.0} KB/s") }
}

#[cfg(unix)]
fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c` is a valid C string and `s` is a writable statvfs that is only read after success.
    if unsafe { libc::statvfs(c.as_ptr(), s.as_mut_ptr()) } != 0 {
        return None;
    }
    let s = unsafe { s.assume_init() };
    #[allow(clippy::unnecessary_cast)] // the field types differ between systems
    let (block, total, free) = (s.f_frsize as u64, s.f_blocks as u64, s.f_bavail as u64);
    (total > 0).then_some((total * block, free.min(total) * block))
}

#[cfg(not(unix))]
fn disk_space(_path: &std::path::Path) -> Option<(u64, u64)> {
    None
}

/// The first battery under `/sys/class/power_supply`.
fn battery() -> Option<(u8, bool)> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for e in dir.flatten() {
        let path = e.path();
        let read = |f: &str| std::fs::read_to_string(path.join(f)).ok();
        if read("type").is_some_and(|t| t.trim() == "Battery") && read("scope").is_none_or(|s| s.trim() != "Device") {
            let percent: u8 = read("capacity")?.trim().parse().ok()?;
            return Some((percent.min(100), read("status").is_some_and(|s| s.trim() == "Charging")));
        }
    }
    None
}

/// (total, available) memory in kilobytes from `/proc/meminfo`.
pub fn parse_mem(meminfo: &str) -> Option<(u64, u64)> {
    let find = |key: &str| -> Option<u64> { meminfo.lines().find_map(|l| l.strip_prefix(key)?.trim().trim_end_matches("kB").trim().parse().ok()) };
    let total = find("MemTotal:")?;
    let avail = find("MemAvailable:").or_else(|| Some(find("MemFree:")? + find("Buffers:").unwrap_or(0) + find("Cached:").unwrap_or(0)))?;
    (total > 0).then_some((total, avail.min(total)))
}

pub fn parse_load(loadavg: &str) -> Option<[f32; 3]> {
    let mut it = loadavg.split_whitespace().map(|v| v.parse::<f32>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

pub fn parse_uptime(uptime: &str) -> Option<f32> {
    uptime.split_whitespace().next()?.parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0)
}

/// "3d 04h", "5h 12m" or "7m".
pub fn uptime_text(seconds: f32) -> String {
    let m = (seconds / 60.0) as u64;
    let (d, h, mi) = (m / 1440, m / 60 % 24, m % 60);
    if d > 0 {
        format!("{d}d {h:02}h")
    } else if h > 0 {
        format!("{h}h {mi:02}m")
    } else {
        format!("{mi}m")
    }
}

/// "6.2 GB" or "812 MB" from kilobytes.
pub fn size_text(kb: u64) -> String {
    let mb = kb as f32 / 1024.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

/// One look at the machine. Anything that could not be read is `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub cpu: Option<CpuTimes>,
    pub mem_kb: Option<(u64, u64)>,
    pub load: Option<[f32; 3]>,
    pub uptime: Option<f32>,
    /// One entry per processor core.
    pub cores: Vec<CpuTimes>,
    /// Bytes received and sent since the machine started, over the real network interfaces.
    pub net: Option<(u64, u64)>,
    /// (total, free to this user) bytes of the disk the home folder is on.
    pub disk: Option<(u64, u64)>,
    /// Percent charged and whether it is charging; `None` on a machine without a battery.
    pub battery: Option<(u8, bool)>,
}

impl Reading {
    pub fn is_empty(&self) -> bool {
        self.cpu.is_none() && self.mem_kb.is_none() && self.load.is_none() && self.uptime.is_none()
    }
}

pub trait Source {
    fn read(&mut self) -> Reading;
}

/// Reads `/proc` (Linux); gives empty readings anywhere else.
pub struct ProcSource;

impl Source for ProcSource {
    fn read(&mut self) -> Reading {
        let file = |p: &str| std::fs::read_to_string(p).ok();
        let stat = file("/proc/stat");
        let proc_here = stat.is_some();
        Reading {
            cpu: stat.as_deref().and_then(parse_cpu),
            cores: stat.as_deref().map(parse_cores).unwrap_or_default(),
            net: file("/proc/net/dev").and_then(|t| parse_net(&t)),
            disk: proc_here.then(|| std::env::var_os("HOME").and_then(|h| disk_space(std::path::Path::new(&h)))).flatten(),
            battery: battery().filter(|_| proc_here),
            mem_kb: file("/proc/meminfo").and_then(|t| parse_mem(&t)),
            load: file("/proc/loadavg").and_then(|t| parse_load(&t)),
            uptime: file("/proc/uptime").and_then(|t| parse_uptime(&t)),
        }
    }
}

pub struct MetersBody {
    source: Box<dyn Source>,
    every: f32,
    since: f32,
    last: Reading,
    prev_cpu: Option<CpuTimes>,
    /// CPU history, one value (0..1) a sample, at most 60.
    pub history: Vec<f32>,
    pub cpu: Option<f32>,
    ever_read: bool,
    sampled: bool,
    /// How busy each core is, 0..1.
    pub cores: Vec<f32>,
    /// Bytes a second (down, up).
    pub rates: Option<(f32, f32)>,
    elapsed: f32,
}

impl MetersBody {
    pub fn new(source: Box<dyn Source>) -> MetersBody {
        // `since` starts full so the first tick samples at once
        MetersBody { source, every: 1.0, since: 1.0, last: Reading::default(), prev_cpu: None, history: vec![], cpu: None, ever_read: false, sampled: false, cores: vec![], rates: None, elapsed: 0.0 }
    }

    pub fn system() -> MetersBody {
        MetersBody::new(Box::new(ProcSource))
    }

    fn sample(&mut self) {
        let r = self.source.read();
        self.sampled = true;
        if !r.is_empty() {
            self.ever_read = true;
        }
        if let (Some(before), Some(after)) = (self.prev_cpu, r.cpu) {
            if let Some(f) = cpu_fraction(before, after) {
                self.cpu = Some(f);
                self.history.push(f);
                if self.history.len() > 60 {
                    self.history.remove(0);
                }
            }
        }
        self.cores = self.last.cores.iter().zip(&r.cores).map(|(a, b)| cpu_fraction(*a, *b).unwrap_or(0.0)).collect();
        self.rates = match (self.last.net, r.net) {
            // counters that went backwards (an interface was removed) give nothing rather than a wild number
            (Some(a), Some(b)) if self.elapsed > 0.0 => b.0.checked_sub(a.0).zip(b.1.checked_sub(a.1)).map(|(d, u)| (d as f32 / self.elapsed, u as f32 / self.elapsed)),
            _ => None,
        };
        self.elapsed = 0.0;
        self.prev_cpu = r.cpu.or(self.prev_cpu);
        self.last = r;
    }
}

const W: f32 = 250.0;

impl Body for MetersBody {
    fn name(&self) -> &'static str {
        "meters"
    }

    fn size(&self) -> (u32, u32) {
        (W as u32, 256)
    }

    fn default_pos(&self) -> (i32, i32) {
        (60, 430)
    }

    fn tick(&mut self, dt: f32, _io: &mut Io) {
        self.since += dt;
        self.elapsed += dt;
        if self.since >= self.every {
            self.since = 0.0;
            self.sample();
        }
    }

    fn draw(&mut self, p: &mut Painter) {
        if self.sampled && !self.ever_read {
            // nothing could be read (not Linux, or /proc is hidden): say so
            p.text(18.0, 22.0, "System meters", 16.0, TEXT);
            p.text(18.0, 54.0, "Not available here yet:", 14.0, DIM);
            p.text(18.0, 76.0, "they read /proc, so they", 14.0, DIM);
            p.text(18.0, 96.0, "work on Linux only.", 14.0, DIM);
            return;
        }
        p.text(18.0, 12.0, "CPU", 14.0, DIM);
        let cpu = self.cpu.unwrap_or(0.0);
        let colour = if cpu > 0.85 { WARM } else { ACCENT };
        let label = match self.cpu {
            Some(c) => format!("{:.0}%", c * 100.0),
            None => "--".to_string(),
        };
        let w = p.dyn_width(&label, 20.0);
        p.dyn_text(W - 34.0 - w, 8.0, &label, 20.0, TEXT);
        p.rect(18.0, 36.0, W - 36.0, 40.0, 6.0, [1.0, 1.0, 1.0, 0.06]);
        p.spark(20.0, 38.0, W - 40.0, 36.0, &self.history, with_alpha(colour, 0.9));
        // one little column per core
        if self.cores.len() > 1 {
            let n = self.cores.len().min(32);
            let slot = (W - 36.0) / n as f32;
            for (i, v) in self.cores.iter().take(n).enumerate() {
                let x = 18.0 + slot * i as f32;
                let h = (v * 18.0).max(1.5);
                p.rect(x, 80.0, (slot - 2.0).max(1.0), 18.0, 2.0, [1.0, 1.0, 1.0, 0.06]);
                p.rect(x, 98.0 - h, (slot - 2.0).max(1.0), h, 2.0, if *v > 0.85 { WARM } else { ACCENT });
            }
        }
        let row = |p: &mut Painter, y: f32, name: &str, used: u64, total: u64| {
            p.text(18.0, y, name, 14.0, DIM);
            let label = format!("{} / {}", size_text(used), size_text(total));
            let w = p.dyn_width(&label, 14.0);
            p.dyn_text(W - 18.0 - w, y, &label, 14.0, TEXT);
            let frac = used as f32 / total as f32;
            p.bar(18.0, y + 22.0, W - 36.0, 7.0, frac, if frac > 0.9 { WARM } else { GOOD });
        };
        if let Some((total, avail)) = self.last.mem_kb {
            row(p, 104.0, "Memory", total - avail, total);
        }
        if let Some((total, free)) = self.last.disk {
            row(p, 140.0, "Disk", (total - free) / 1024, total / 1024);
        }
        if let Some((down, up)) = self.rates {
            p.dyn_text(18.0, 179.0, &format!("down {}", rate_text(down)), 13.0, TEXT);
            let s = format!("up {}", rate_text(up));
            let w = p.dyn_width(&s, 13.0);
            p.dyn_text(W - 18.0 - w, 179.0, &s, 13.0, TEXT);
        }
        if let Some((percent, charging)) = self.last.battery {
            p.text(18.0, 200.0, "Battery", 14.0, DIM);
            let s = format!("{percent}%{}", if charging { " charging" } else { "" });
            let w = p.dyn_width(&s, 13.0);
            p.dyn_text(W - 18.0 - w, 201.0, &s, 13.0, if percent <= 15 && !charging { WARM } else { TEXT });
        }
        if let Some(l) = self.last.load {
            let s = format!("load {:.2} {:.2}", l[0], l[1]);
            p.dyn_text(18.0, 222.0, &s, 13.0, DIM);
        }
        if let Some(u) = self.last.uptime {
            let s = format!("up {}", uptime_text(u));
            let w = p.dyn_width(&s, 13.0);
            p.dyn_text(W - 18.0 - w, 222.0, &s, 13.0, DIM);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clock::Now, frame::{WidgetApp, test_support::*}};
    use vexlo::settings::Settings;

    const STAT: &str = "cpu  4705 150 1120 16250 520 0 30 0 0 0\ncpu0 2000 70 600 8000 200 0 20 0 0 0\nintr 1 2 3\n";
    const MEM: &str = "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\nBuffers:          100000 kB\nCached:          3000000 kB\n";

    #[test]
    fn the_stat_line_gives_busy_and_idle_time_and_a_bad_one_gives_nothing() {
        let t = parse_cpu(STAT).unwrap();
        assert_eq!(t.total, 4705 + 150 + 1120 + 16250 + 520 + 0 + 30);
        assert_eq!(t.idle, 16250 + 520, "idle includes waiting for I/O");
        assert_eq!(parse_cpu("cpu0 1 2 3 4\n"), None, "per-core lines are not the total");
        assert_eq!(parse_cpu("cpu  1 2\n"), None);
        assert_eq!(parse_cpu("cpu  a b c d\n"), None);
        assert_eq!(parse_cpu(""), None);
    }

    #[test]
    fn busy_share_comes_from_the_difference_of_two_readings() {
        let a = CpuTimes { total: 1000, idle: 800 };
        let b = CpuTimes { total: 1100, idle: 850 };
        assert!((cpu_fraction(a, b).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(cpu_fraction(a, a), None, "no time passed");
        assert_eq!(cpu_fraction(b, a), None, "counters went backwards (a reboot or a bad read)");
        assert_eq!(cpu_fraction(a, CpuTimes { total: 1100, idle: 700 }), None);
        let full = CpuTimes { total: 1100, idle: 800 };
        assert!((cpu_fraction(a, full).unwrap() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn memory_load_and_uptime_are_parsed_and_shown_in_plain_units() {
        assert_eq!(parse_mem(MEM), Some((16_384_000, 8_192_000)));
        assert_eq!(parse_mem("MemTotal: 100 kB\nMemFree: 10 kB\nBuffers: 5 kB\nCached: 5 kB\n"), Some((100, 20)), "old kernels have no MemAvailable");
        assert_eq!(parse_mem("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
        assert_eq!(parse_mem("nothing"), None);
        assert_eq!(parse_load("0.52 0.40 0.31 1/389 12345\n"), Some([0.52, 0.40, 0.31]));
        assert_eq!(parse_load("x"), None);
        assert_eq!(parse_uptime("12345.67 54321.0\n"), Some(12345.67));
        assert_eq!(parse_uptime("-1 2"), None);
        assert_eq!(uptime_text(59.0), "0m");
        assert_eq!(uptime_text(3.0 * 3600.0 + 125.0), "3h 02m");
        assert_eq!(uptime_text(3.0 * 86400.0 + 4.0 * 3600.0), "3d 04h");
        assert_eq!(size_text(8_192_000), "7.8 GB");
        assert_eq!(size_text(500 * 1024), "500 MB");
    }

    struct Fake(Vec<Reading>);
    impl Source for Fake {
        fn read(&mut self) -> Reading {
            if self.0.is_empty() { Reading::default() } else { self.0.remove(0) }
        }
    }

    fn reading(total: u64, idle: u64) -> Reading {
        Reading { cpu: Some(CpuTimes { total, idle }), mem_kb: Some((1000, 400)), load: Some([1.0, 0.5, 0.25]), uptime: Some(7200.0), ..Reading::default() }
    }

    #[test]
    fn it_samples_once_a_second_keeps_sixty_and_draws_what_it_read() {
        let mut readings = vec![reading(100, 90)];
        for i in 1..80u64 {
            readings.push(reading(100 + i * 100, 90 + i * 40));
        }
        let mut b = MetersBody::new(Box::new(Fake(readings)));
        let mut io = Io { now: Now { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, out: vec![] };
        b.tick(0.1, &mut io); // first sample at once: no history yet, there is nothing to compare with
        assert!(b.cpu.is_none() && b.history.is_empty());
        b.tick(0.4, &mut io);
        b.tick(0.4, &mut io);
        assert!(b.history.is_empty(), "not a second yet");
        b.tick(0.3, &mut io);
        assert_eq!(b.history.len(), 1);
        assert!((b.cpu.unwrap() - 0.6).abs() < 1e-5, "60 of every 100 ticks busy");
        for _ in 0..78 {
            b.tick(1.0, &mut io);
        }
        assert_eq!(b.history.len(), 60, "only the last minute is kept");
        let mut app = WidgetApp::new(Box::new(b), 1.0, Settings::in_memory(), None);
        let (sprites, _) = frame_of(&mut app);
        assert!(sprites.len() > 100, "history bars and numbers: {}", sprites.len());
    }

    #[test]
    fn where_nothing_can_be_read_it_says_so_and_shows_no_numbers() {
        let mut b = MetersBody::new(Box::new(Fake(vec![])));
        let mut io = Io { now: Now { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, out: vec![] };
        b.tick(1.0, &mut io);
        b.tick(0.1, &mut io);
        assert!(!b.ever_read && b.cpu.is_none());
        let mut app = WidgetApp::new(Box::new(b), 1.0, Settings::in_memory(), None);
        let (sprites, _) = frame_of(&mut app);
        assert!(sprites.len() < 20, "just the message: {}", sprites.len());
    }

    #[test]
    fn on_this_machine_the_real_source_reads_something_when_it_can() {
        let r = ProcSource.read();
        if cfg!(target_os = "linux") && std::path::Path::new("/proc/stat").exists() {
            assert!(r.cpu.is_some() && r.mem_kb.is_some(), "{r:?}");
        } else {
            assert!(r.is_empty());
        }
    }

    #[test]
    fn cores_network_and_rates_are_read_and_virtual_interfaces_are_left_out() {
        let c = parse_cores(STAT);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].idle, 8200);
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  eth0: 1000 1 0 0 0 0 0 0 500 1 0 0 0 0 0 0\n wlan0: 24 1 0 0 0 0 0 0 12 1 0 0 0 0 0 0\nvethab: 7 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n";
        assert_eq!(parse_net(dev), Some((1024, 512)));
        assert_eq!(parse_net("nothing"), None);
        assert_eq!(rate_text(2048.0), "2 KB/s");
        assert_eq!(rate_text(3.0 * 1024.0 * 1024.0), "3.0 MB/s");
        let r = |net| Reading { net: Some(net), ..Reading::default() };
        let mut b = MetersBody::new(Box::new(Fake(vec![r((1000, 500)), r((3048, 1524)), r((0, 0))])));
        let mut io = Io { now: Now { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, out: vec![] };
        b.tick(0.1, &mut io);
        assert_eq!(b.rates, None, "one reading is not a rate");
        b.tick(2.0, &mut io);
        assert_eq!(b.rates, Some((1024.0, 512.0)));
        b.tick(1.0, &mut io);
        assert_eq!(b.rates, None, "counters went backwards");
    }
}

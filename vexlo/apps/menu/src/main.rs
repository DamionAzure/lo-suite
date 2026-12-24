//! `menu-vexlo [--key KEY] [--capacity N] [--check]`: Countant and Wakebouy in one window.
use menu_vexlo::{Menu, config, real::Real, report};

const USAGE: &str = "usage: menu-vexlo [--key KEY] [--capacity N] [--check]
  --check   print which libraries and regions are found, then exit (no window)
environment: VARLED_LIB, ADS_LIB (only needed if the libraries are not found by themselves), VARLED_KEY";

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut key, mut capacity, mut check) = (std::env::var("VARLED_KEY").ok().filter(|k| !k.is_empty()), 0u64, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--key" => key = args.next(),
            "--capacity" => capacity = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--capacity needs a number")),
            "--check" => check = true,
            "-h" | "--help" => return println!("{USAGE}"),
            other => usage(&format!("unknown option {other}")),
        }
    }
    let mut real = Real::new(key, capacity);
    if check {
        return print!("{}", report(&mut real));
    }
    vexlo::shell::run(config(), Menu::new(Box::new(real)));
}

fn usage(msg: &str) -> ! {
    eprintln!("menu: {msg}\n{USAGE}");
    std::process::exit(2)
}

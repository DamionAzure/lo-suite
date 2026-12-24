//! `wakebouy-vexlo [region_id] [--capacity N]`. With no id it opens the first ADS region it can list. The library is
//! found by itself; ADS_LIB overrides it.
use wakebouy_vexlo::{Wakebouy, ads, config};

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut region, mut capacity) = (None::<i64>, 0u64);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--capacity" => capacity = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--capacity needs a number")),
            "-h" | "--help" => {
                println!("usage: wakebouy-vexlo [region_id] [--capacity N]\nenvironment: ADS_LIB (path to the ADS library)");
                return;
            }
            r if !r.starts_with('-') => region = Some(r.parse().unwrap_or_else(|_| usage("the region id must be a number"))),
            other => usage(&format!("unknown option {other}")),
        }
    }
    let lib = ads::Ads::load().unwrap_or_else(|e| {
        eprintln!("wakebouy: {e}");
        std::process::exit(1)
    });
    let connect = Box::new(move |id: i64| -> Box<dyn wakebouy_vexlo::model::Feed> { Box::new(ads::AdsFeed::new(lib.clone(), id, capacity)) });
    vexlo::shell::run(config(), Wakebouy::new(region, connect, Box::new(ads::discover_regions)));
}

fn usage(msg: &str) -> ! {
    eprintln!("wakebouy: {msg}");
    std::process::exit(2)
}

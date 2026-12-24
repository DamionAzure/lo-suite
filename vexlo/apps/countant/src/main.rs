//! `countant-vexlo [region] [--key KEY]` (or set VARLED_KEY). With no region it opens the first one it finds.
use countant_vexlo::{Countant, config, varled};

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut region, mut key) = (None, std::env::var("VARLED_KEY").ok().filter(|k| !k.is_empty()));
    while let Some(a) = args.next() {
        match a.as_str() {
            "--key" => key = args.next(),
            "-h" | "--help" => {
                println!("usage: countant-vexlo [region] [--key KEY]\nenvironment: VARLED_LIB (path to the VarLed library), VARLED_KEY");
                return;
            }
            r if !r.starts_with('-') => region = Some(r.to_string()),
            other => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
        }
    }
    let lib = varled::VarLedLib::load().unwrap_or_else(|e| {
        eprintln!("countant: {e}");
        std::process::exit(1)
    });
    let connect = Box::new(move |name: &str| -> Box<dyn countant_vexlo::model::Source> { Box::new(varled::RegionSource::new(lib.clone(), name, key.clone())) });
    vexlo::shell::run(config(), Countant::new(region, connect, Box::new(varled::discover_regions)));
}

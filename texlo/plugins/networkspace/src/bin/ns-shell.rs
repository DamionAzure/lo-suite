//! Interactive prompt for the networkspace plugin.
use anyhow::Result;
use std::io::{self, BufRead, Write};
use std::time::Duration;
use texlo_networkspace::Shell;

fn main() -> Result<()> {
    let hub = std::env::var("TEXLO_HUB").unwrap_or_else(|_| "texlo".into());
    let mut shell = Shell::connect(&hub)?;
    let stdin = io::stdin();
    loop {
        print!("networkspace< ");
        io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim();
        if matches!(line, "exit" | "quit") {
            break;
        }
        match shell.run(line, Duration::from_secs(15)) {
            Ok(out) if !out.is_empty() => println!("{out}"),
            Ok(_) => {}
            Err(e) => println!("error: {e}"),
        }
    }
    Ok(())
}

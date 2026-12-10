//! The demo app on the desktop shell. The app itself lives in the library
//! (`vexlo::demo`), so other shells (Android, web) can run it unchanged.

use vexlo::{
    demo::{Demo, config},
    shell,
};

fn main() {
    shell::run(config(), Demo::new());
}

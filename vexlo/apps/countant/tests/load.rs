//! Loading decisions that need no real VarLed library.
use countant_vexlo::varled::VarLedLib;
use lo_finder::LoadError;
use std::path::Path;

#[test]
fn a_file_that_is_not_a_library_cannot_be_opened() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(matches!(VarLedLib::load_from(&p), Err(LoadError::CannotOpen(_))));
}

#[cfg(target_os = "linux")]
#[test]
fn a_library_that_is_not_varled_is_rejected_as_incompatible() {
    assert!(matches!(VarLedLib::load_from(Path::new("libc.so.6")), Err(LoadError::Incompatible(_))));
}

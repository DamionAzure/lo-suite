//! Loading decisions that need no real ADS library.
use lo_finder::LoadError;
use std::path::Path;
use wakebouy_vexlo::ads::{Ads, id_from_object_name};

#[test]
fn region_ids_are_read_from_object_names_only() {
    assert_eq!(id_from_object_name("ADS_770101_hdr"), Some(770101)); // Windows mapping
    assert_eq!(id_from_object_name("ads_9_hdr"), Some(9)); // POSIX shm file
    assert_eq!(id_from_object_name("ADS_-5_hdr"), Some(-5));
    for other in ["ADS_7_arena", "ADSX_1_hdr", "ADS__hdr", "ADS_x_hdr", "hdr", ""] {
        assert_eq!(id_from_object_name(other), None, "{other:?}");
    }
}

#[test]
fn a_file_that_is_not_a_library_cannot_be_opened() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(matches!(Ads::load_from(&p), Err(LoadError::CannotOpen(_))));
}

#[cfg(target_os = "linux")]
#[test]
fn a_library_that_is_not_ads_is_rejected_as_incompatible() {
    assert!(matches!(Ads::load_from(Path::new("libc.so.6")), Err(LoadError::Incompatible(_))));
}

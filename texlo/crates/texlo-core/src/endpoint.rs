//! Cross-platform local transport name.
//! Windows: named pipe `\\.\pipe\<name>.sock`. Linux: abstract socket.
//! Other Unix (e.g. macOS): socket file in the temp dir.
use anyhow::Result;
use interprocess::local_socket::{prelude::*, GenericFilePath, GenericNamespaced, Name};

pub fn endpoint(name: &str) -> Result<Name<'static>> {
    let sock = format!("{name}.sock");
    if GenericNamespaced::is_supported() {
        Ok(sock.to_ns_name::<GenericNamespaced>()?)
    } else {
        let path = std::env::temp_dir().join(sock);
        Ok(path.to_string_lossy().into_owned().to_fs_name::<GenericFilePath>()?)
    }
}

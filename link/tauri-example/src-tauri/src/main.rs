// no console window on Windows
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod lo_suite;

fn main() {
    tauri::Builder::default()
        // 1: the commands the page may call
        .invoke_handler(tauri::generate_handler![lo_suite::lo_say, lo_suite::lo_at, lo_suite::lo_hello])
        // 2: start listening
        .setup(|app| {
            lo_suite::listen(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start");
}

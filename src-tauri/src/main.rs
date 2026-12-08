#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> tauri::Result<()> {
    #[cfg(windows)]
    poro_update::dispatch_helper();
    porol_lib::run()
}

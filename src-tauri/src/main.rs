#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
compile_error!("Database Contatti supports only Windows and macOS");

fn main() {
    if std::env::args().skip(1).any(|arg| arg == "--mcp") {
        if let Err(error) = database_contatti_lib::run_mcp() {
            eprintln!("[mcp] {error}");
            std::process::exit(1);
        }
        return;
    }
    database_contatti_lib::run()
}

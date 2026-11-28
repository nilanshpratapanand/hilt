// Hide the console window on release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == "--import-source")
    {
        let path = std::env::args_os()
            .nth(2)
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        match hilt_lib::import_source_file(&path) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == "--overlay-only")
    {
        if let Err(e) = hilt_lib::run_overlay() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    hilt_lib::run()
}

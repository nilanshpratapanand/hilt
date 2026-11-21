// Hide the console window on release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--cheats-host") {
        let parent = args.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
        return hilt_lib::host_main(parent);
    }
    hilt_lib::run()
}

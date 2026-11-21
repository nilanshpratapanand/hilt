mod app;
mod cheats;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().data_dir()?.join("Hilt");
            app.manage(app::AppState::load(data_dir)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::overview,
            app::select_game,
            app::detect_games,
            app::add_game,
            app::remove_game,
            app::game_view,
            app::game_art,
            app::import_mods,
            app::set_mod_option,
            app::check_install,
            app::set_mod_enabled,
            app::delete_mod,
            app::set_ref_option,
            app::launch_game,
            app::open_game_folder,
            app::open_mod_folder,
            app::fluffy_archives,
            app::cheat_state,
            app::install_cheats,
            app::remove_cheats,
            app::set_cheat,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hilt");
}

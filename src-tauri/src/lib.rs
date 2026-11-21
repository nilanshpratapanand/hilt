mod app;
mod assist_library;
mod art;
mod cheats;
mod framework_dl;
pub mod host;
mod identity;
mod rpg_party;
mod sources;
mod trainers;

use tauri::Manager;

/// `hilt.exe --cheats-host <hilt pid>`: the admin cheats host, no window.
pub fn host_main(parent: u32) {
    host::run(parent)
}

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
            assist_library::read_assist_library,
            assist_library::reveal_assist_archive,
            assist_library::open_assist_source,
            app::select_game,
            app::detect_games,
            app::cancel_detect,
            app::add_game,
            app::remove_game,
            app::game_view,
            app::reshade_state,
            app::reshade_import,
            app::reshade_use,
            app::reshade_install,
            app::reshade_remove,
            app::open_nexus,
            app::framework_install,
            app::framework_remove,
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
            app::set_cheat_value,
            app::trainer_state,
            app::trainer_download,
            app::trainer_launch,
            app::trainer_folder,
            app::open_trainer_page,
            app::trainer_search,
            app::trainer_pick,
            app::trainer_press,
            app::trainer_toggle,
            app::trainer_stop,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hilt");
}

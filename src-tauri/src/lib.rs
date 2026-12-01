mod app;
mod mod_feed;
mod assist_library;
mod art;
mod cheat_reports;
mod catch;
mod controllers;
mod padinput;
mod cheats;
mod dl_sources;
mod hosters;
mod host_browser;
mod download_speed;
mod install_status;
mod download_tools;
mod downloads;
mod transfer;
mod framework_dl;
mod identity;
mod looks_market;
mod memrun;
mod parts;
mod overlay;
mod rpg_party;
mod relocate;
mod sources;
mod cloud_saves;
mod fixes_cmd;
mod saves;
mod uninstall;
mod unlock;

use tauri::{Emitter, Manager};

pub use overlay::standalone as run_overlay;
pub fn import_source_file(path: &std::path::Path) -> Result<String,String> {
    dl_sources::import_local_cli(path)
}
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|a| a == "--big-picture") {
                let _ = app.emit("big-picture", ());
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            overlay::resume(app.handle().clone());
            host_browser::init(app.handle());
            unlock::init(app.handle());
            catch::init(app.handle());
            let data_dir = app.path().data_dir()?.join("Hilt");
            app.manage(downloads::Downloads::load(data_dir.join("downloads"))?);
            app.manage(dl_sources::Sources::new(data_dir.join("downloads").join("sources")));
            app.manage(app::AppState::load(data_dir)?);
            downloads::spawn(app.handle().clone());
            memrun::spawn(app.handle().clone());
            padinput::spawn(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            controllers::controllers_status,
            controllers::controllers_rescan,
            controllers::controllers_open_engine,
            controllers::launch_flags,
            overlay::overlay_action,
            overlay::overlay_status,
            overlay::desktop_preview,
            overlay::overlay_save,
            app::overview,
            app::recover_installs,
            saves::game_saves,
            cloud_saves::cloud_saves_folder,
            cloud_saves::cloud_saves_set_folder,
            cloud_saves::cloud_saves_status,
            cloud_saves::cloud_saves_detect,
            cloud_saves::cloud_saves_set_selection,
            cloud_saves::cloud_saves_record_start,
            cloud_saves::cloud_saves_record_stop,
            cloud_saves::cloud_saves_backup,
            cloud_saves::cloud_saves_restore,
            cloud_saves::cloud_saves_games,
            fixes_cmd::game_fixes,
            fixes_cmd::fix_set,
            fixes_cmd::fix_outcome,
            fixes_cmd::fix_sharing,
            fixes_cmd::fix_sync,
            dl_sources::download_sources,
            dl_sources::open_source_link,
            dl_sources::import_source_files,
            dl_sources::import_source_in_browser,
            dl_sources::add_download_sources,
            dl_sources::refresh_download_sources,
            dl_sources::remove_download_source,
            dl_sources::search_downloads,
            dl_sources::browse::browse_download_games,
            dl_sources::browse::download_game_banner,
            dl_sources::probe_mirrors,
            dl_sources::verify_download_host,
            catch::open_catcher,
            catch::open_guided_download,
            catch::read_page_files,
            dl_sources::open_source_directory,
            dl_sources::source_directory_entries,
            downloads::idm_available,
            uninstall::uninstall_info,
            uninstall::uninstall_game,
            downloads::list_downloads,
            downloads::queue_download,
            downloads::control_download,
            downloads::link_download,
            downloads::relocate_download,
            downloads::check_download_update,
            install_status::download_space,
            assist_library::read_assist_library,
            assist_library::reveal_assist_archive,
            assist_library::open_assist_source,
            app::select_game,
            app::detect_games,
            app::cancel_detect,
            app::add_game,
            app::identify_game,
            app::browse_mod_source,
            mod_feed::game_mod_feed,
            app::remove_game,
            app::game_view,
            app::reshade_state,
            app::reshade_import,
            app::reshade_use,
            app::reshade_install,
            app::reshade_remove,
            looks_market::looks_market,
            looks_market::looks_preview,
            looks_market::looks_apply,
            looks_market::looks_install_reshade,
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
            app::game_running,
            app::stop_game,
            app::open_game_folder,
            app::open_mod_folder,
            app::fluffy_archives,
            app::cheat_state,
            app::install_cheats,
            app::remove_cheats,
            app::set_cheat,
            app::set_cheat_value,
            cheat_reports::report_cheat,
        ])
        .build(tauri::generate_context!())
        .expect("error while running Hilt")
        .run(|_, event| {
            // Put memory-engine games back (cheats off, patches undone) before Hilt exits.
            if let tauri::RunEvent::Exit = event {
                memrun::shutdown();
            }
        });
}

mod account;
mod app;
mod mod_feed;
mod assist_library;
mod art;
mod cheat_reports;
mod catch;
mod controllers;
mod padinput;
mod hidhide;
mod mapper;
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
mod smooth;
mod uninstall;
mod unlock;

use tauri::{Emitter, Manager};

pub use overlay::standalone as run_overlay;
pub fn import_source_file(path: &std::path::Path) -> Result<String,String> {
    dl_sources::import_local_cli(path)
}
/// An administrator restart waits for the old Hilt to exit, so it doesn't hit the single-instance lock.
fn wait_for_previous() {
    let mut args = std::env::args().skip_while(|a| a != "--after-pid").skip(1);
    let Some(pid) = args.next().and_then(|a| a.parse::<u32>().ok()) else { return };
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", &format!("Wait-Process -Id {pid} -Timeout 20 -ErrorAction SilentlyContinue")]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let _ = cmd.status();
}

pub fn run() {
    wait_for_previous();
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
        // Helper windows (some hidden) would otherwise keep Hilt running after the main window
        // is closed, and the single-instance lock would then swallow every new launch.
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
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
            mapper::spawn(app.handle().clone());
            hidhide::sync();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            controllers::controllers_status,
            controllers::controllers_rescan,
            controllers::controllers_open_engine,
            controllers::launch_flags,
            mapper::mapper_get,
            mapper::mapper_live,
            mapper::mapper_save,
            mapper::mapper_reset,
            mapper::mapper_set_enabled,
            mapper::mapper_learn_start,
            mapper::mapper_learn_cancel,
            mapper::mapper_learn_poll,
            hidhide::hidhide_status,
            hidhide::hidhide_set,
            hidhide::hidhide_install,
            overlay::overlay_action,
            overlay::overlay_status,
            overlay::desktop_preview,
            overlay::overlay_save,
            smooth::smooth_cap,
            account::account_status,
            account::account_start,
            account::account_poll,
            account::account_refresh,
            account::account_buy,
            account::account_signout,
            account::account_set_auto_backup,
            cloud_saves::cloud_saves_auto_backup,
            app::overview,
            cheats::catalog_games,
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
            dl_sources::fitgirl_files,
            dl_sources::verify_download_host,
            catch::open_catcher,
            catch::open_guided_download,
            dl_sources::open_source_directory,
            downloads::idm_available,
            uninstall::uninstall_info,
            uninstall::uninstall_game,
            downloads::list_downloads,
            downloads::queue_download,
            downloads::control_download,
            downloads::link_download,
            downloads::relocate_download,
            downloads::relocate_unfinished,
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
            app::inspect_archives,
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
                hidhide::release();
            }
        });
}

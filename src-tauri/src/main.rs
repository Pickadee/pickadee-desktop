#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod animals;
mod cache;
mod cards;
mod commands;
mod config;
mod connections;
mod crops;
mod ebird;
mod engine;
mod export;
mod eyecrop;
mod fetch;
mod flow;
mod folders;
mod follow;
mod geo;
mod handoff;
mod hidden;
mod jobs;
mod lifelist;
mod mcp;
mod nas;
mod notes;
mod notices;
mod packs;
mod perf;
mod platform;
mod portrait;
mod problems;
mod protocol;
mod queue;
mod ranker;
mod relink;
mod rename;
mod report;
mod scenes;
mod search;
mod share;
mod shared;
mod shell;
mod sightings;
mod space;
mod stall;
mod state;
mod storage;
mod thumbs;
mod tone;
mod training;
mod unreadable;
mod update;
mod videos;
mod vserve;

use tauri::Manager;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--engine-worker") {
        // Where the app keeps its logs (engine.rs): the engine's crashes go there too.
        if let Some(data) = std::env::var_os(problems::DATA_VAR) {
            problems::watch_crashes(data.into());
        }
        if let Err(e) = pickadee_engine::worker::main() {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    // The read-only MCP server for agents (mcp.rs): no window, no config of its own.
    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(mcp::main(&args));
    }
    let var = |key: &str| std::env::var(key).ok();
    // No config file yet: maybe a first run (plan shell-a; decided once the catalog is open), on
    // the defaults until it ends. A file that can't be read: Pickadee runs on the defaults, as before.
    let loaded = config::Config::load_or_first(&config::config_file(var));
    let (saved, no_file) = match loaded {
        Ok((saved, no_file)) => (saved, Ok(no_file)),
        Err(e) => {
            eprintln!("{e:#}");
            (config::Config::default(), Err(e))
        }
    };
    // A developer run never opens the installed Pickadee's catalog by default (config::on_default_data).
    if config::on_default_data(&no_file, var) {
        eprintln!("{}", config::DEFAULT_DATA_REFUSED);
        std::process::exit(2);
    }
    let config = saved.with_overrides(var);
    // An installed Pickadee has no models folder beside its exe: point the engine at the configured
    // one. The engine worker is this exe again and inherits the variable.
    if let Some(models) = config.models_to_use(var) {
        // SAFETY: no other thread exists yet; the app's threads start below.
        unsafe { std::env::set_var("PICKADEE_MODELS", models) };
    }
    problems::watch_crashes(config.data.clone());
    let settings_locked = config::dev_overrides(var);
    // The installed app runs once, in the tray; a developer run runs next to it (see config::shell).
    let shell = config::shell(&config, var);
    if let Some(folder) = &shell.webview2 {
        // SAFETY: as above, no other thread exists yet.
        unsafe { std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", folder) };
    }
    let tray = shell.tray;
    // Developer switch: every command runs on the main thread, as they once did, to measure against.
    let commands_on_main = var("PICKADEE_DEV_ON_MAIN").is_some();
    // The installed Pickadee looks for updates; a developer run only when PICKADEE_UPDATE_URL says where.
    let updates = update::UpdateState::new(!settings_locked, var("PICKADEE_UPDATE_URL"));
    let data = config.data.clone();
    let state = state::AppState::open(config, settings_locked).unwrap_or_else(|e| {
        let message = format!("Pickadee could not open its catalog in {}.\n\n{e:#}", data.display());
        eprintln!("{message}");
        // An installed Pickadee has no console: without this, starting it would show nothing at all.
        if !settings_locked {
            platform::alert(&message);
        }
        std::process::exit(1)
    });
    // A first run when there is no config file and the catalog (just made, on a fresh install) has
    // no event yet (config::decide). Set before any thread starts.
    let has_events = state.library.lock().unwrap().has_events();
    state.first_run.store(config::decide(no_file, has_events, var), std::sync::atomic::Ordering::SeqCst);
    // Started by Training to open a photo: the page takes it once it is ready (training.rs).
    let args: Vec<String> = std::env::args().collect();
    *state.open_photo.lock().unwrap() = training::open_photo_arg(&args);
    let mut builder = tauri::Builder::default();
    if shell.single_instance {
        // Starting Pickadee again (the Start menu, the shortcut) brings this one to the front; started
        // by Training with a photo to open, this one opens it.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            shell::show(app);
            if let Some(photo) = training::open_photo_arg(&args) {
                training::open_photo_now(app, photo);
            }
        }));
    }
    let app = builder
        // The window has no Windows title bar: the page draws Pickadee's (TitleBar.svelte) and this
        // plugin its minimise, maximise and close buttons, with Snap Layouts on maximise. Close
        // still asks the window to close, so the tray rule below applies. The hover colour is set
        // for both Windows modes: Pickadee's bar is dark in either.
        .plugin(
            tauri_plugin_frame::FramePluginBuilder::new()
                .auto_titlebar(true)
                .titlebar_height(44)
                .button_width(46)
                .button_hover_bg("rgba(255,255,255,0.06)")
                .build(),
        )
        // Updates: the next signed installer from the release endpoint (update.rs).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .manage(updates)
        // Commands run on a thread of their own, in the order they arrive, so none holds the
        // window while it waits for the catalog (stall.rs).
        .invoke_handler(stall::dispatch(tauri::generate_handler![
            update::update_status,
            update::check_for_update,
            update::restart_to_update,
            commands::events,
            commands::photos,
            commands::prefetch,
            commands::mark_eye,
            commands::clear_eye,
            commands::analyse_again,
            search::scene_search,
            search::search_animals,
            search::search_files,
            search::search_ready,
            commands::home,
            commands::event_card_of,
            commands::event_count,
            commands::nas_last_read,
            commands::checkpoint,
            commands::share_jpeg,
            commands::save_share_jpeg,
            commands::unreadable_photos,
            commands::save_checkpoint,
            commands::open_tabs,
            commands::save_open_tabs,
            commands::settings,
            commands::save_settings,
            commands::first_run,
            commands::finish_first_run,
            nas::probe_library,
            commands::cards,
            commands::usb_cameras,
            commands::scan_card,
            commands::start_import,
            commands::cancel_import,
            commands::open_event_folder,
            commands::open_videos_folder,
            commands::show_photo_in_folder,
            commands::bursts,
            commands::event_scenes,
            commands::move_to_scene,
            commands::decide,
            commands::decide_photos,
            commands::undo,
            commands::redo,
            commands::cull_done,
            commands::confirm_rejects,
            commands::restore,
            commands::restore_group,
            videos::event_videos,
            videos::decide_video,
            videos::undo_video,
            videos::redo_video,
            videos::confirm_video_rejects,
            videos::restore_video,
            videos::show_video_in_folder,
            videos::open_video_in_player,
            videos::video_format,
            commands::engine_status,
            commands::storage_status,
            commands::local_copies,
            space::library_disk,
            space::library_sizes,
            commands::assessments,
            commands::accept,
            commands::accept_burst,
            training::left_event,
            training::take_open_photo,
            commands::set_species,
            commands::countries,
            commands::set_event_region,
            lifelist::life_list_summary,
            lifelist::life_list_page,
            lifelist::life_list_entry,
            lifelist::life_list_packs,
            lifelist::life_list_pack,
            notes::species_about,
            notes::open_wikipedia,
            commands::set_event_writes,
            nas::look_again,
            nas::nas_status,
            nas::open_event,
            nas::rescan_event,
            folders::library_folders,
            folders::add_folder_event,
            rename::rename_event,
            relink::locate_folders,
            relink::locate_check,
            relink::relink_to,
            relink::accept_offer,
            relink::refuse_offer,
            relink::undo_relink,
            relink::close_followed,
            relink::check_library,
            relink::relink_library,
            hidden::remove_event,
            hidden::bring_back_event,
            hidden::removed_events,
            handoff::handoff_lists,
            export::export_programs,
            export::export_to,
            export::export_choose,
            export::show_in_folder,
            report::problem_report,
            report::save_problem_report,
            connections::connections,
            sightings::threatened_species,
            sightings::photo_places,
            export::export_folder,
            ebird::export_ebird,
            crops::export_crops
        ], commands_on_main))
        .register_asynchronous_uri_scheme_protocol("pickadee", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let label = ctx.webview_label().to_string();
            std::thread::spawn(move || {
                // A panic is in the problems log already; the page still needs an answer.
                let answer = std::panic::AssertUnwindSafe(|| protocol::handle(&app, &label, &request));
                responder.respond(std::panic::catch_unwind(answer).unwrap_or_else(|_| {
                    let mut failed = tauri::http::Response::new(Vec::new());
                    *failed.status_mut() = tauri::http::StatusCode::INTERNAL_SERVER_ERROR;
                    failed
                }))
            });
        })
        .setup(move |app| {
            if tray {
                shell::tray(app.handle())?;
            }
            // First: what follows asks it whether the NAS answers.
            storage::run(app.handle().clone());
            cards::watch(app.handle().clone());
            jobs::sidecars(app.handle().clone());
            // The model and check lines that fit, before the engine and the page read them; then
            // Training is asked to retrain if they are missing or older than the last hand decision.
            follow::start(app.handle());
            // Where this program is, for Training's "Open in Pickadee".
            training::note_where(app.handle());
            training::start(app.handle());
            engine::run(app.handle().clone());
            packs::run(app.handle().clone());
            search::start(app.handle().clone());
            nas::run(app.handle().clone());
            notices::run(app.handle().clone());
            handoff::run(app.handle().clone());
            update::run(app.handle().clone());
            stall::watch(app.handle().clone());
            // Dev only: PICKADEE_START_QUERY=view=viewer&auto=1 opens a view on start. The URL is built
            // from the dev URL, because during setup the window is still on about:blank.
            if let (true, Ok(query)) = (tauri::is_dev(), std::env::var("PICKADEE_START_QUERY")) {
                if let (Some(window), Some(mut url)) =
                    (app.get_webview_window("main"), app.config().build.dev_url.clone())
                {
                    url.set_query(Some(&query));
                    window.navigate(url)?;
                }
            }
            Ok(())
        })
        // Closing the window (the cross, Alt+F4) leaves Pickadee in the tray; Quit there ends it.
        .on_window_event(move |window, event| {
            // Back from Explorer, maybe: a folder renamed there is looked for (spec 2026-12-14 §10).
            if let (tauri::WindowEvent::Focused(true), "main") = (event, window.label()) {
                window.state::<state::AppState>().nas.window_front(std::time::Instant::now());
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray && window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("Pickadee failed to start");
    app.run(|app, event| {
        // The engine worker stops with the app.
        if let tauri::RunEvent::Exit = event {
            engine::stop(app);
        }
    });
}

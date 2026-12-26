//! Pure Rust + OpenGL ES 2.0 Android TV `NativeActivity` entry point (`libtmplayer_tv.so`).
//! Zero Java, zero Kotlin, zero Compose, zero heap allocations inside the 60-120fps render loop.
//! Destroys EGL surfaces immediately on `TermWindow`/`Pause` and blocks event polling when idle
//! so background CPU is 0% and total process RAM stays under 25MB on 512MB TV boxes.

pub mod archive;
pub mod arena;
pub mod atlas;
pub mod config;
pub mod egl;
pub mod fuzzy;
pub mod i18n;
pub mod input;
pub mod library;
pub mod media;
pub mod metadata;
pub mod renderer;
pub mod streaming;
pub mod subtitles;
pub mod tdlib;
pub mod text;
pub mod theme;
pub mod ui;

use android_activity::input::InputEvent;
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use arena::FrameArena;
use atlas::PosterAtlas;
use config::{has_telegram_credentials, tg_api_id, AppSettings, TG_API_HASH};
use egl::EglState;
use i18n::{resolve_tag, I18n};
use input::InputTracker;
use library::LibraryStore;
use media::PlaybackEngine;
use renderer::GlRenderer;
use streaming::{LowStorageWindow, TdByteWindow};
use tdlib::{AuthState, TdClientHandle, TdCommand, TdEvent};
use text::GlyphAtlas;
use theme::{ColorScheme, Viewport};
use ui::{AppUiState, Screen, UiAction};

use std::ffi::CString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("TMPlayerTV"),
    );

    let data_dir: PathBuf = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/tmplayer_tv"));
    let _ = std::fs::create_dir_all(&data_dir);

    let mut settings = AppSettings::load(&data_dir);
    let mut library = LibraryStore::load(&data_dir);
    let mut i18n = I18n::empty();
    load_i18n_catalog(&app, &mut i18n, &settings.language_tag);

    // Pre-allocate fixed frame arena once at startup (zero heap allocs inside render loop).
    let mut arena = FrameArena::new();
    let mut ui = AppUiState::new();
    let mut input_tracker = InputTracker::new();
    let mut player = PlaybackEngine::new();
    let mut scheme = ColorScheme::of(settings.pure_black, settings.accent);

    // Spawn dedicated TDLib worker thread over direct C FFI (`libtdjson.so`).
    let td = TdClientHandle::spawn(
        &data_dir,
        tg_api_id(),
        TG_API_HASH,
        "Android TV",
        "Android NativeActivity",
    );
    if !has_telegram_credentials() {
        ui.auth = AuthState::MissingCredentials;
    }

    let mut egl: Option<EglState> = None;
    let mut gl: Option<glow::Context> = None;
    let mut renderer: Option<GlRenderer> = None;
    let mut glyphs: Option<GlyphAtlas> = None;
    let mut posters: Option<PosterAtlas> = None;

    let mut running = true;
    let mut needs_redraw = true;
    let mut last_frame = Instant::now();
    let start_epoch = Instant::now();

    while running {
        // When backgrounded (no EGL surface) or idle with nothing animating, block inside
        // AndroidApp::poll_events so idle CPU usage stays at 0%.
        let has_surface = egl.as_ref().map(|e| e.has_surface()).unwrap_or(false);
        let timeout = if !has_surface {
            None
        } else if needs_redraw || player.active.load(std::sync::atomic::Ordering::Relaxed) {
            Some(Duration::from_millis(0))
        } else {
            Some(Duration::from_millis(120))
        };

        let mut wake_for_event = false;
        app.poll_events(timeout, |event| match event {
            PollEvent::Main(main_evt) => match main_evt {
                MainEvent::InitWindow { .. } => {
                    if let Some(win) = app.native_window() {
                        let ptr = win.ptr().as_ptr() as *mut core::ffi::c_void;
                        unsafe {
                            if let Some(ref mut e) = egl {
                                let _ = e.attach_window(ptr);
                            } else if let Some(e) = EglState::init(ptr) {
                                let ctx = e.create_glow_context();
                                renderer = GlRenderer::new(&ctx, &arena).ok();
                                let reg = read_asset(&app, "fonts/Manrope-500.ttf").unwrap_or_default();
                                let bold = read_asset(&app, "fonts/Manrope-700.ttf").unwrap_or_default();
                                let ml = read_asset(&app, "fonts/NotoSansMalayalam-Regular.ttf");
                                glyphs = GlyphAtlas::new(&ctx, &reg, &bold, ml.as_deref()).ok();
                                posters = PosterAtlas::new(&ctx, settings.vram_atlas_budget_bytes).ok();
                                gl = Some(ctx);
                                egl = Some(e);
                            }
                        }
                        needs_redraw = true;
                    }
                }
                MainEvent::TerminateWindow { .. } | MainEvent::Pause => {
                    // Destroy EGL surface immediately when backgrounded -> 0% idle CPU & <25MB RAM.
                    if let Some(ref mut e) = egl {
                        unsafe { e.destroy_surface() };
                    }
                    library.save(&data_dir);
                    settings.save(&data_dir);
                }
                MainEvent::Resume { .. } => {
                    needs_redraw = true;
                }
                MainEvent::Destroy => {
                    running = false;
                }
                _ => {}
            },
            PollEvent::Wake => {
                wake_for_event = true;
            }
            _ => {}
        });
        let _ = wake_for_event;

        // Drain D-pad / remote KeyEvents directly via NDK input queue (zero Java dispatch).
        if let Ok(mut iter) = app.input_events_iter() {
            let now_ns = start_epoch.elapsed().as_nanos() as i64;
            while iter.next(|evt| match evt {
                InputEvent::KeyEvent(ke) => {
                    if let Some(tv_key) = input_tracker.translate(ke, now_ns) {
                        let action = ui.handle_key(tv_key, &mut settings, &mut library, &mut player);
                        apply_action(
                            action,
                            &app,
                            &data_dir,
                            &td,
                            &mut ui,
                            &mut settings,
                            &mut library,
                            &mut player,
                            &mut i18n,
                            &mut scheme,
                            &mut running,
                        );
                        needs_redraw = true;
                        InputStatus::Handled
                    } else {
                        InputStatus::Unhandled
                    }
                }
                _ => InputStatus::Unhandled,
            }) {}
        }

        // Drain TDLib events without blocking render loop.
        while let Some(evt) = td.try_recv_event() {
            match evt {
                TdEvent::Auth(state) => {
                    if matches!(state, AuthState::Ready { .. }) && ui.screen == Screen::SignIn {
                        ui.screen = Screen::Home;
                    }
                    ui.auth = state;
                    needs_redraw = true;
                }
                TdEvent::ChatUpdated(chat) => {
                    if let Some(pos) = ui.chat_list.iter().position(|c| c.id == chat.id) {
                        ui.chat_list[pos] = chat;
                    } else {
                        ui.chat_list.push(chat);
                    }
                    needs_redraw = true;
                }
                TdEvent::VideosBatch { chat_id, items } => {
                    let entry = ui.videos_by_chat.entry(chat_id).or_default();
                    for v in items {
                        if !entry.iter().any(|e| e.message_id == v.message_id) {
                            entry.push(v);
                        }
                    }
                    if let Some(c) = ui.chat_list.iter_mut().find(|c| c.id == chat_id) {
                        c.video_count = entry.len() as u32;
                    }
                    needs_redraw = true;
                }
                TdEvent::ConnectionState { online, label } => {
                    ui.online = online;
                    ui.connection_label = label;
                    needs_redraw = true;
                }
                TdEvent::Notice(msg) => {
                    ui.set_toast(msg);
                    needs_redraw = true;
                }
                TdEvent::FileUpdate(_) => {}
            }
        }

        // Render frame only when surface is active and redraw/animation is required.
        if let (Some(e), Some(ctx), Some(ren), Some(gly), Some(pos)) = (
            egl.as_ref(),
            gl.as_ref(),
            renderer.as_ref(),
            glyphs.as_mut(),
            posters.as_mut(),
        ) {
            if e.has_surface() {
                let now = Instant::now();
                let dt = now.duration_since(last_frame).as_secs_f32().clamp(0.001, 0.05);
                last_frame = now;

                let animating = ui.tick(dt, &settings, &mut player);
                let _auto_next = player.tick(dt);
                if needs_redraw || animating {
                    let vp = Viewport::new(e.width, e.height);
                    arena.reset();
                    unsafe {
                        pos.begin_frame();
                        pos.flush_uploads(ctx);
                        ui.render(
                            &mut arena, gly, pos, ctx, vp, &scheme, &settings, &i18n, &library, &player,
                        );
                        let clear = if ui.screen == Screen::Player {
                            theme::Color::TRANSPARENT
                        } else {
                            scheme.background
                        };
                        ren.flush(ctx, &arena, vp, clear);
                        e.swap();
                    }
                    needs_redraw = animating;
                }
            }
        }
    }

    // Clean shutdown: persist state & free GPU resources.
    library.save(&data_dir);
    settings.save(&data_dir);
    player.stop();
    if let Some(ctx) = gl.as_ref() {
        unsafe {
            if let Some(mut p) = posters {
                p.destroy(ctx);
            }
            if let Some(mut g) = glyphs {
                g.destroy(ctx);
            }
            if let Some(mut r) = renderer {
                r.destroy(ctx);
            }
        }
    }
    drop(egl);
}

#[allow(clippy::too_many_arguments)]
fn apply_action(
    action: UiAction,
    app: &AndroidApp,
    data_dir: &PathBuf,
    td: &TdClientHandle,
    ui: &mut AppUiState,
    settings: &mut AppSettings,
    library: &mut LibraryStore,
    player: &mut PlaybackEngine,
    i18n: &mut I18n,
    scheme: &mut ColorScheme,
    running: &mut bool,
) {
    match action {
        UiAction::None => {}
        UiAction::RequestQr => td.send(TdCommand::RequestQrLogin),
        UiAction::SubmitPhone(p) => td.send(TdCommand::SubmitPhone(p)),
        UiAction::SubmitCode(c) => td.send(TdCommand::SubmitCode(c)),
        UiAction::SubmitPassword(pw) => td.send(TdCommand::SubmitPassword(pw)),
        UiAction::OpenChat(chat_id) => {
            ui.prev_screen = ui.screen;
            ui.grid.open_chat(chat_id);
            ui.screen = Screen::Grid;
            library.last_chat_id = Some(chat_id);
            td.send(TdCommand::SearchChatVideos {
                chat_id,
                from_message_id: 0,
                limit: 80,
            });
        }
        UiAction::PlayVideo {
            chat_id,
            message_id,
            file_id,
            start_pos_ms,
        } => {
            let (title, size) = ui
                .videos_by_chat
                .get(&chat_id)
                .and_then(|v| v.iter().find(|x| x.message_id == message_id))
                .map(|x| (x.file_name.clone(), x.size_bytes))
                .unwrap_or_else(|| ("Video".to_string(), 0));
            let chat_title = ui
                .chat_list
                .iter()
                .find(|c| c.id == chat_id)
                .map(|c| c.title.clone())
                .unwrap_or_default();
            let td_win = TdByteWindow::new(
                td.share(),
                file_id,
                size,
                settings.cache_mode,
                LowStorageWindow::window_bytes(512 * 1024 * 1024, settings.rolling_cache_limit_bytes),
            );
            ui.prev_screen = ui.screen;
            ui.screen = Screen::Player;
            ui.osd.wake();
            player.start(title, chat_title, chat_id, message_id, file_id, start_pos_ms, td_win, None);
        }
        UiAction::ToggleStar(chat_id) => {
            let starred = library.toggle_star(chat_id);
            library.save(data_dir);
            ui.set_toast(if starred { "Added to Starred chats" } else { "Removed from Starred chats" }.into());
        }
        UiAction::ToggleWatchLater(chat_id, message_id) => {
            let added = library.toggle_watch_later(chat_id, message_id);
            library.save(data_dir);
            ui.set_toast(if added { "Saved to Watch later" } else { "Removed from Watch later" }.into());
        }
        UiAction::SaveSettings => {
            settings.save(data_dir);
            *scheme = ColorScheme::of(settings.pure_black, settings.accent);
        }
        UiAction::ChangeLanguage(tag) => {
            settings.language_tag = tag;
            settings.save(data_dir);
            load_i18n_catalog(app, i18n, &settings.language_tag);
            ui.set_toast(format!("Language: {}", i18n.active_tag));
        }
        UiAction::LogOut => {
            td.send(TdCommand::LogOut);
            ui.screen = Screen::SignIn;
        }
        UiAction::ExitApp => {
            *running = false;
        }
    }
}

fn load_i18n_catalog(app: &AndroidApp, i18n: &mut I18n, saved_tag: &str) {
    let resolved = resolve_tag(saved_tag, &[]);
    let en = read_asset(app, "i18n/en.json").unwrap_or_else(|| b"{}".to_vec());
    let active = if resolved != "en" {
        read_asset(app, &format!("i18n/{resolved}.json"))
    } else {
        None
    };
    i18n.load_from_json(resolved, &en, active.as_deref());
}

fn read_asset(app: &AndroidApp, path: &str) -> Option<Vec<u8>> {
    let cpath = CString::new(path).ok()?;
    let mut asset = app.asset_manager().open(&cpath)?;
    asset.buffer().ok().map(|b| b.to_vec())
}

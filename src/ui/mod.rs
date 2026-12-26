//! Zero-allocation TV UI state machine, top bar (`TvTopBar.kt` parity), and 7-screen router.

pub mod chats;
pub mod grid;
pub mod home;
pub mod player_osd;
pub mod search;
pub mod settings;
pub mod signin;

use crate::arena::FrameArena;
use crate::atlas::PosterAtlas;
use crate::config::AppSettings;
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::library::LibraryStore;
use crate::media::PlaybackEngine;
use crate::renderer::{draw_rounded_border, draw_rounded_rect, draw_text};
use crate::tdlib::{AuthState, ChatSummary, VideoMessage};
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, Color, ColorScheme, Viewport};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    SignIn,
    Home,
    Chats,
    Grid,
    Search,
    Player,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopBarTab {
    Home,
    Chats,
    Search,
    Downloads,
    Settings,
}

impl TopBarTab {
    pub const ALL: [TopBarTab; 5] = [
        TopBarTab::Home,
        TopBarTab::Chats,
        TopBarTab::Search,
        TopBarTab::Downloads,
        TopBarTab::Settings,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatFilter {
    All,
    Unread,
    Channels,
    Groups,
    Private,
    Archived,
}

pub enum UiAction {
    None,
    RequestQr,
    SubmitPhone(String),
    SubmitCode(String),
    SubmitPassword(String),
    OpenChat(i64),
    PlayVideo {
        chat_id: i64,
        message_id: i64,
        file_id: i32,
        start_pos_ms: u64,
    },
    ToggleStar(i64),
    ToggleWatchLater(i64, i64),
    SaveSettings,
    ChangeLanguage(String),
    LogOut,
    ExitApp,
}

pub struct AppUiState {
    pub screen: Screen,
    pub prev_screen: Screen,
    pub auth: AuthState,
    pub connection_label: String,
    pub online: bool,
    pub toast: Option<(String, f32)>,

    // Top bar
    pub bar_focused: bool,
    pub bar_index: usize,

    // Sign-in state
    pub signin: signin::SignInState,
    // Home state
    pub home: home::HomeState,
    // Chats state
    pub chats_ui: chats::ChatsState,
    // Grid / Series state
    pub grid: grid::GridState,
    // Search state
    pub search: search::SearchState,
    // Player OSD state
    pub osd: player_osd::PlayerOsdState,
    // Settings state
    pub settings_ui: settings::SettingsState,

    // Library data cache
    pub chat_list: Vec<ChatSummary>,
    pub videos_by_chat: HashMap<i64, Vec<VideoMessage>>,

    /// Animation state: smoothly interpolated focus progress slots (zero alloc per frame).
    pub anim_slots: [f32; 64],
}

impl AppUiState {
    pub fn new() -> Self {
        Self {
            screen: Screen::SignIn,
            prev_screen: Screen::Home,
            auth: AuthState::Initializing,
            connection_label: String::new(),
            online: true,
            toast: None,
            bar_focused: false,
            bar_index: 0,
            signin: signin::SignInState::default(),
            home: home::HomeState::default(),
            chats_ui: chats::ChatsState::default(),
            grid: grid::GridState::default(),
            search: search::SearchState::default(),
            osd: player_osd::PlayerOsdState::default(),
            settings_ui: settings::SettingsState::default(),
            chat_list: Vec::with_capacity(64),
            videos_by_chat: HashMap::with_capacity(32),
            anim_slots: [0.0; 64],
        }
    }

    pub fn set_toast(&mut self, msg: String) {
        self.toast = Some((msg, 3.0));
    }

    pub fn tick(&mut self, dt: f32, settings: &AppSettings, player: &mut PlaybackEngine) -> bool {
        let mut animating = false;
        if let Some((_, ref mut ttl)) = self.toast {
            *ttl -= dt;
            animating = true;
            if *ttl <= 0.0 {
                self.toast = None;
            }
        }
        if self.screen == Screen::Home {
            animating |= self.home.tick(dt, settings.effects);
        }
        if self.screen == Screen::Player {
            self.osd.tick(dt, player.playing.load(std::sync::atomic::Ordering::Relaxed));
            animating = true;
        }
        animating
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        settings: &mut AppSettings,
        library: &mut LibraryStore,
        player: &mut PlaybackEngine,
    ) -> UiAction {
        // Global Search key jumps straight to TV Search from browse screens (`tv-keys.md`).
        if key == TvKey::Search && !matches!(self.screen, Screen::SignIn | Screen::Player | Screen::Settings) {
            self.prev_screen = self.screen;
            self.screen = Screen::Search;
            self.bar_focused = false;
            return UiAction::None;
        }

        // Top bar navigation when bar holds focus.
        if self.bar_focused && matches!(self.screen, Screen::Home | Screen::Chats) {
            match key {
                TvKey::Left => {
                    if self.bar_index > 0 {
                        self.bar_index -= 1;
                    }
                    return UiAction::None;
                }
                TvKey::Right => {
                    if self.bar_index + 1 < TopBarTab::ALL.len() {
                        self.bar_index += 1;
                    }
                    return UiAction::None;
                }
                TvKey::Down => {
                    self.bar_focused = false;
                    return UiAction::None;
                }
                TvKey::Ok => {
                    self.bar_focused = false;
                    match TopBarTab::ALL[self.bar_index] {
                        TopBarTab::Home => self.screen = Screen::Home,
                        TopBarTab::Chats => self.screen = Screen::Chats,
                        TopBarTab::Search => {
                            self.prev_screen = self.screen;
                            self.screen = Screen::Search;
                        }
                        TopBarTab::Downloads => {
                            self.prev_screen = self.screen;
                            self.settings_ui.active_group = settings::SettingsGroup::Storage;
                            self.screen = Screen::Settings;
                        }
                        TopBarTab::Settings => {
                            self.prev_screen = self.screen;
                            self.screen = Screen::Settings;
                        }
                    }
                    return UiAction::None;
                }
                TvKey::Back => {
                    return UiAction::ExitApp;
                }
                _ => {}
            }
        }

        match self.screen {
            Screen::SignIn => self.signin.handle_key(key, &self.auth),
            Screen::Home => {
                let (act, focus_bar) =
                    self.home.handle_key(key, &self.chat_list, library, &self.videos_by_chat);
                if focus_bar {
                    self.bar_focused = true;
                    self.bar_index = 0;
                }
                act
            }
            Screen::Chats => {
                let (act, focus_bar) =
                    self.chats_ui.handle_key(key, &self.chat_list, library);
                if focus_bar {
                    self.bar_focused = true;
                    self.bar_index = 1;
                }
                act
            }
            Screen::Grid => {
                let (act, back) = self
                    .grid
                    .handle_key(key, &self.videos_by_chat, settings, library);
                if back {
                    self.screen = self.prev_screen;
                }
                act
            }
            Screen::Search => {
                let (act, back) =
                    self.search
                        .handle_key(key, &self.chat_list, &self.videos_by_chat, library);
                if back {
                    self.screen = Screen::Home;
                }
                act
            }
            Screen::Player => {
                let (act, exit) = self.osd.handle_key(key, player, settings);
                if exit {
                    player.stop();
                    self.screen = self.prev_screen;
                }
                act
            }
            Screen::Settings => {
                let (act, back) = self.settings_ui.handle_key(key, settings);
                if back {
                    self.screen = Screen::Home;
                }
                act
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub unsafe fn render(
        &mut self,
        arena: &mut FrameArena,
        glyphs: &mut GlyphAtlas,
        posters: &mut PosterAtlas,
        gl: &glow::Context,
        vp: Viewport,
        scheme: &ColorScheme,
        settings: &AppSettings,
        i18n: &I18n,
        library: &LibraryStore,
        player: &PlaybackEngine,
    ) {
        match self.screen {
            Screen::SignIn => {
                signin::render(
                    arena, glyphs, gl, vp, scheme, i18n, &self.auth, &self.signin,
                );
            }
            Screen::Home => {
                home::render(
                    arena, glyphs, posters, gl, vp, scheme, settings, i18n,
                    &self.chat_list, &self.videos_by_chat, library, &self.home,
                );
                render_top_bar(
                    arena, glyphs, gl, vp, scheme, settings, i18n,
                    self.screen, self.bar_focused, self.bar_index,
                    &self.connection_label, self.online,
                );
            }
            Screen::Chats => {
                chats::render(
                    arena, glyphs, posters, gl, vp, scheme, settings, i18n,
                    &self.chat_list, library, &self.chats_ui,
                );
                render_top_bar(
                    arena, glyphs, gl, vp, scheme, settings, i18n,
                    self.screen, self.bar_focused, self.bar_index,
                    &self.connection_label, self.online,
                );
            }
            Screen::Grid => {
                grid::render(
                    arena, glyphs, posters, gl, vp, scheme, settings, i18n,
                    &self.chat_list, &self.videos_by_chat, library, &self.grid,
                );
            }
            Screen::Search => {
                search::render(
                    arena, glyphs, posters, gl, vp, scheme, settings, i18n,
                    &self.chat_list, &self.videos_by_chat, library, &self.search,
                );
            }
            Screen::Player => {
                player_osd::render(
                    arena, glyphs, gl, vp, scheme, settings, i18n, player, &self.osd,
                );
            }
            Screen::Settings => {
                settings::render(
                    arena, glyphs, gl, vp, scheme, settings, i18n, &self.settings_ui,
                );
            }
        }

        // Transient bottom-center toast pill
        if let Some((ref msg, _)) = self.toast {
            let fs = vp.px(13.0);
            let tw = glyphs.measure_text(msg, fs, false);
            let pw = tw + vp.px(space::X6 * 2.0);
            let ph = vp.px(36.0);
            let px = (vp.width_px - pw) * 0.5;
            let py = vp.height_px - vp.px(tv::SAFE_V + 44.0);
            draw_rounded_rect(arena, px, py, pw, ph, ph * 0.5, scheme.surface_highest);
            draw_rounded_border(arena, px, py, pw, ph, ph * 0.5, vp.px(1.0), scheme.outline_variant);
            draw_text(arena, glyphs, gl, msg, px + vp.px(space::X6), py + ph * 0.64, fs, scheme.on_surface, false, Some(pw));
        }
    }
}

/// Exact `TvTopBar.kt` chrome: safe overscan inset, tab pills, status corner, app mark.
#[allow(clippy::too_many_arguments)]
unsafe fn render_top_bar(
    arena: &mut FrameArena,
    glyphs: &mut GlyphAtlas,
    gl: &glow::Context,
    vp: Viewport,
    scheme: &ColorScheme,
    settings: &AppSettings,
    i18n: &I18n,
    screen: Screen,
    bar_focused: bool,
    bar_index: usize,
    connection_label: &str,
    online: bool,
) {
    let x0 = vp.px(tv::SAFE_H);
    let y0 = vp.px(tv::SAFE_V);
    let pill_h = vp.px(tv::COMPACT_PILL_H);

    // Subtle top avatar circle
    draw_rounded_rect(arena, x0, y0, pill_h, pill_h, pill_h * 0.5, scheme.primary_container);
    draw_text(arena, glyphs, gl, "T", x0 + pill_h * 0.36, y0 + pill_h * 0.65, vp.px(16.0), scheme.on_primary_container, true, None);

    let labels = [
        i18n.tr("nav.home", "Home"),
        i18n.tr("nav.chats", "Chats"),
        i18n.tr("nav.search", "Search"),
        i18n.tr("nav.downloads", "Downloads"),
        i18n.tr("nav.settings", "Settings"),
    ];

    let mut cur_x = x0 + pill_h + vp.px(space::X4);
    let fs = vp.px(14.0);
    for (i, label) in labels.iter().enumerate() {
        let is_selected = (i == 0 && screen == Screen::Home) || (i == 1 && screen == Screen::Chats);
        let is_focused = bar_focused && bar_index == i;
        let tw = glyphs.measure_text(label, fs, is_selected || is_focused);
        let pw = tw + vp.px(space::X5 * 2.0);
        let bg = if is_focused {
            scheme.primary
        } else if is_selected {
            scheme.surface_high.with_alpha(0.92)
        } else {
            Color::TRANSPARENT
        };
        let fg = if is_focused {
            scheme.on_primary
        } else if is_selected {
            scheme.on_surface
        } else {
            scheme.on_surface_variant
        };
        if bg.a > 0.01 {
            draw_rounded_rect(arena, cur_x, y0, pw, pill_h, pill_h * 0.5, bg);
        }
        if is_focused && settings.high_contrast_focus {
            draw_rounded_border(arena, cur_x - vp.px(1.0), y0 - vp.px(1.0), pw + vp.px(2.0), pill_h + vp.px(2.0), pill_h * 0.5, vp.px(focus::TV_HC_RING_DP), Color::WHITE);
        }
        draw_text(arena, glyphs, gl, label, cur_x + vp.px(space::X5), y0 + pill_h * 0.63, fs, fg, is_selected || is_focused, None);
        cur_x += pw + vp.px(space::X2);
    }

    // Status corner & brand wordmark on the trailing edge (`GlobalStatusLine` parity).
    let brand = "TMPlayer";
    let bw = glyphs.measure_text(brand, vp.px(15.0), true);
    let bx = vp.width_px - vp.px(tv::SAFE_H) - bw;
    draw_text(arena, glyphs, gl, brand, bx, y0 + pill_h * 0.64, vp.px(15.0), scheme.on_surface.with_alpha(0.9), true, None);

    if !connection_label.is_empty() && !online {
        let cw = glyphs.measure_text(connection_label, vp.px(12.0), false);
        let cx = bx - cw - vp.px(space::X5);
        draw_text(arena, glyphs, gl, connection_label, cx, y0 + pill_h * 0.63, vp.px(12.0), Color::CAUTION, false, None);
    }
}

//! Screen 7: Settings & Storage Management (`TileHues.kt` + all 22 languages).
//! Rail + Pane D-pad layout: Appearance, Streaming/Storage, Playback, Metadata, Languages (22), Account.

use crate::arena::FrameArena;
use crate::config::{AccentId, AppSettings, CacheMode, DecoderPreference, MetadataProvider};
use crate::i18n::{I18n, ALL_LANGUAGES};
use crate::input::TvKey;
use crate::renderer::{draw_rounded_border, draw_rounded_rect, draw_text};
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, Color, ColorScheme, TileHue, Viewport};
use crate::ui::UiAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsGroup {
    Appearance,
    Storage,
    Playback,
    Metadata,
    Language,
    Account,
}

impl SettingsGroup {
    pub const ALL: [(SettingsGroup, &str, TileHue); 6] = [
        (SettingsGroup::Appearance, "Appearance", TileHue::Amber),
        (SettingsGroup::Storage, "Storage & Cache", TileHue::Green),
        (SettingsGroup::Playback, "Playback", TileHue::Pink),
        (SettingsGroup::Metadata, "Metadata & Subs", TileHue::Violet),
        (SettingsGroup::Language, "Language (22)", TileHue::Teal),
        (SettingsGroup::Account, "Account", TileHue::Blue),
    ];
}

#[derive(Debug)]
pub struct SettingsState {
    pub active_group: SettingsGroup,
    pub focus_pane: bool,
    pub rail_idx: usize,
    pub pane_idx: usize,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            active_group: SettingsGroup::Appearance,
            focus_pane: false,
            rail_idx: 0,
            pane_idx: 0,
        }
    }
}

impl SettingsState {
    pub fn handle_key(&mut self, key: TvKey, settings: &mut AppSettings) -> (UiAction, bool) {
        if !self.focus_pane {
            return match key {
                TvKey::Back => (UiAction::None, true),
                TvKey::Up => {
                    self.rail_idx = self.rail_idx.saturating_sub(1);
                    self.active_group = SettingsGroup::ALL[self.rail_idx].0;
                    self.pane_idx = 0;
                    (UiAction::None, false)
                }
                TvKey::Down => {
                    if self.rail_idx + 1 < SettingsGroup::ALL.len() {
                        self.rail_idx += 1;
                        self.active_group = SettingsGroup::ALL[self.rail_idx].0;
                        self.pane_idx = 0;
                    }
                    (UiAction::None, false)
                }
                TvKey::Right | TvKey::Ok => {
                    self.focus_pane = true;
                    (UiAction::None, false)
                }
                _ => (UiAction::None, false),
            };
        }

        let max_rows = match self.active_group {
            SettingsGroup::Appearance => 4,
            SettingsGroup::Storage => 4,
            SettingsGroup::Playback => 4,
            SettingsGroup::Metadata => 2,
            SettingsGroup::Language => ALL_LANGUAGES.len(),
            SettingsGroup::Account => 1,
        };

        match key {
            TvKey::Back | TvKey::Left => {
                self.focus_pane = false;
                (UiAction::None, false)
            }
            TvKey::Up => {
                self.pane_idx = self.pane_idx.saturating_sub(1);
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.pane_idx + 1 < max_rows {
                    self.pane_idx += 1;
                }
                (UiAction::None, false)
            }
            TvKey::Ok => self.activate_row(settings),
            _ => (UiAction::None, false),
        }
    }

    fn activate_row(&mut self, settings: &mut AppSettings) -> (UiAction, bool) {
        match self.active_group {
            SettingsGroup::Appearance => match self.pane_idx {
                0 => settings.pure_black = !settings.pure_black,
                1 => {
                    let i = AccentId::ALL.iter().position(|&a| a == settings.accent).unwrap_or(0);
                    settings.accent = AccentId::ALL[(i + 1) % AccentId::ALL.len()];
                }
                2 => settings.cover_size = settings.cover_size.step(1),
                3 => settings.high_contrast_focus = !settings.high_contrast_focus,
                _ => {}
            },
            SettingsGroup::Storage => match self.pane_idx {
                0 => {
                    settings.cache_mode = match settings.cache_mode {
                        CacheMode::RollingStream => CacheMode::DownloadWhilePlaying,
                        CacheMode::DownloadWhilePlaying => CacheMode::RollingStream,
                    };
                }
                1 => {
                    settings.rolling_cache_limit_bytes = match settings.rolling_cache_limit_bytes {
                        b if b < 100 * 1024 * 1024 => 200 * 1024 * 1024,
                        b if b < 300 * 1024 * 1024 => 512 * 1024 * 1024,
                        _ => 64 * 1024 * 1024,
                    };
                }
                2 => settings.download_whole_first = !settings.download_whole_first,
                3 => settings.remove_after_watching = !settings.remove_after_watching,
                _ => {}
            },
            SettingsGroup::Playback => match self.pane_idx {
                0 => {
                    settings.decoder_pref = match settings.decoder_pref {
                        DecoderPreference::Auto => DecoderPreference::Hardware,
                        DecoderPreference::Hardware => DecoderPreference::Software,
                        DecoderPreference::Software => DecoderPreference::Auto,
                    };
                }
                1 => settings.autoplay_next = !settings.autoplay_next,
                2 => settings.hide_small_clips = !settings.hide_small_clips,
                3 => {
                    settings.subtitle_scale = if settings.subtitle_scale >= 1.4 {
                        0.85
                    } else {
                        settings.subtitle_scale + 0.15
                    };
                }
                _ => {}
            },
            SettingsGroup::Metadata => match self.pane_idx {
                0 => {
                    settings.metadata_provider = match settings.metadata_provider {
                        MetadataProvider::Tmdb => MetadataProvider::Tvmaze,
                        MetadataProvider::Tvmaze => MetadataProvider::AniList,
                        MetadataProvider::AniList => MetadataProvider::None,
                        MetadataProvider::None => MetadataProvider::Tmdb,
                    };
                }
                1 => {
                    // Toggle VRAM budget between strict 512MB (12MB) and 4K TV (24MB).
                    settings.vram_atlas_budget_bytes = if settings.vram_atlas_budget_bytes <= 12 * 1024 * 1024 {
                        24 * 1024 * 1024
                    } else {
                        12 * 1024 * 1024
                    };
                }
                _ => {}
            },
            SettingsGroup::Language => {
                if let Some(lang) = ALL_LANGUAGES.get(self.pane_idx) {
                    return (UiAction::ChangeLanguage(lang.tag.to_string()), false);
                }
            }
            SettingsGroup::Account => {
                return (UiAction::LogOut, false);
            }
        }
        (UiAction::SaveSettings, false)
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn render(
    arena: &mut FrameArena,
    glyphs: &mut GlyphAtlas,
    gl: &glow::Context,
    vp: Viewport,
    scheme: &ColorScheme,
    settings: &AppSettings,
    i18n: &I18n,
    state: &SettingsState,
) {
    let x0 = vp.px(tv::SAFE_H);
    let y0 = vp.px(tv::SAFE_V);
    draw_text(arena, glyphs, gl, i18n.tr("settings.title", "Settings"), x0, y0 + vp.px(26.0), vp.px(26.0), scheme.on_surface, true, None);

    let rail_w = vp.px(236.0);
    let top_y = y0 + vp.px(48.0);
    let row_h = vp.px(48.0);

    // Left rail with exact 12 TileHue category badges
    for (i, (_, label, hue)) in SettingsGroup::ALL.iter().enumerate() {
        let is_sel = i == state.rail_idx;
        let is_f = !state.focus_pane && is_sel;
        let ry = top_y + i as f32 * (row_h + vp.px(space::X2));
        draw_rounded_rect(arena, x0, ry, rail_w, row_h, vp.px(corner::MD), if is_f { scheme.primary } else if is_sel { scheme.surface_high } else { scheme.surface_low });
        // Colored TileHue square badge
        let badge = vp.px(28.0);
        draw_rounded_rect(arena, x0 + vp.px(10.0), ry + vp.px(10.0), badge, badge, vp.px(corner::SM), hue.fill());
        draw_text(arena, glyphs, gl, label, x0 + vp.px(48.0), ry + vp.px(30.0), vp.px(14.0), if is_f { scheme.on_primary } else { scheme.on_surface }, is_sel, None);
    }

    // Right pane
    let px = x0 + rail_w + vp.px(space::X6);
    let pw = vp.width_px - x0 - px;

    let rows: Vec<(String, String)> = match state.active_group {
        SettingsGroup::Appearance => vec![
            ("Pure black (OLED)".into(), if settings.pure_black { "On" } else { "Off" }.into()),
            ("Accent colour".into(), format!("{:?}", settings.accent)),
            ("Cover size".into(), format!("{:?}", settings.cover_size)),
            ("High contrast focus".into(), if settings.high_contrast_focus { "On" } else { "Off" }.into()),
        ],
        SettingsGroup::Storage => vec![
            ("Playback mode".into(), match settings.cache_mode {
                CacheMode::RollingStream => "Rolling stream (512MB safe)".into(),
                CacheMode::DownloadWhilePlaying => "Download while playing".into(),
            }),
            ("Rolling cache limit".into(), format!("{} MB", settings.rolling_cache_limit_bytes / (1024 * 1024))),
            ("Download whole video first".into(), if settings.download_whole_first { "On" } else { "Off" }.into()),
            ("Remove after watching".into(), if settings.remove_after_watching { "On" } else { "Off" }.into()),
        ],
        SettingsGroup::Playback => vec![
            ("Default video decoder".into(), format!("{:?}", settings.decoder_pref)),
            ("Autoplay next episode".into(), if settings.autoplay_next { "On" } else { "Off" }.into()),
            ("Hide small clips".into(), if settings.hide_small_clips { "On" } else { "Off" }.into()),
            ("Subtitle scale".into(), format!("{:.0}%", settings.subtitle_scale * 100.0)),
        ],
        SettingsGroup::Metadata => vec![
            ("Metadata provider".into(), format!("{:?}", settings.metadata_provider)),
            ("Poster VRAM cap".into(), format!("{} MB", settings.vram_atlas_budget_bytes / (1024 * 1024))),
        ],
        SettingsGroup::Language => ALL_LANGUAGES
            .iter()
            .map(|l| {
                let mark = if i18n.active_tag == l.tag { "Active" } else { "" };
                (l.endonym.to_string(), mark.to_string())
            })
            .collect(),
        SettingsGroup::Account => vec![("Sign out".into(), "Clears local session & cache".into())],
    };

    let start = if state.active_group == SettingsGroup::Language && state.pane_idx > 6 {
        state.pane_idx - 6
    } else {
        0
    };
    for (slot, (title, value)) in rows.iter().skip(start).take(7).enumerate() {
        let idx = start + slot;
        let is_f = state.focus_pane && idx == state.pane_idx;
        let ry = top_y + slot as f32 * (row_h + vp.px(space::X2));
        draw_rounded_rect(arena, px, ry, pw, row_h, vp.px(corner::MD), if is_f { scheme.surface_high } else { scheme.surface_low });
        if is_f {
            draw_rounded_border(arena, px, ry, pw, row_h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
        }
        let fg = if state.active_group == SettingsGroup::Account { Color::DANGER } else { scheme.on_surface };
        draw_text(arena, glyphs, gl, title, px + vp.px(18.0), ry + vp.px(30.0), vp.px(14.0), fg, is_f, Some(pw * 0.6));
        let vw = glyphs.measure_text(value, vp.px(13.0), false);
        draw_text(arena, glyphs, gl, value, px + pw - vp.px(18.0) - vw, ry + vp.px(30.0), vp.px(13.0), scheme.on_surface_variant, false, None);
    }

    // Storage downloads folder readout at bottom of Storage pane
    if state.active_group == SettingsGroup::Storage {
        let fy = vp.height_px - vp.px(tv::SAFE_V + 24.0);
        let dir_txt = format!("Downloads folder: {}", settings.downloads_dir);
        draw_text(arena, glyphs, gl, &dir_txt, px, fy, vp.px(12.0), scheme.on_surface_variant, false, Some(pw));
    }
}

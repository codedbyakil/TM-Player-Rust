//! Screen 4: Chat / Channel Video Grid & Series/Show Page (`MediaGridScreen.kt` + `SeriesScreens.kt`).
//! Posters & Details layouts, 4K/1080p/720p/year/size tags, season tabs, grouped episode copies,
//! watch progress bars, and Resume action.

use crate::arena::FrameArena;
use crate::atlas::PosterAtlas;
use crate::config::{AppSettings, GridLayout};
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::library::{group_series, parse_media_name, LibraryStore};
use crate::renderer::{draw_rounded_border, draw_rounded_image, draw_rounded_rect, draw_text};
use crate::tdlib::{ChatSummary, VideoMessage};
use crate::text::GlyphAtlas;
use crate::theme::{card, corner, focus, space, tv, Color, ColorScheme, Viewport};
use crate::ui::UiAction;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Default)]
pub struct GridState {
    pub chat_id: i64,
    pub selected_idx: usize,
    pub scroll_row: usize,
    pub active_season: Option<u32>,
    pub series_mode: bool,
    pub copy_choice: usize,
}

impl GridState {
    pub fn open_chat(&mut self, chat_id: i64) {
        self.chat_id = chat_id;
        self.selected_idx = 0;
        self.scroll_row = 0;
        self.active_season = None;
        self.series_mode = false;
        self.copy_choice = 0;
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        videos_by_chat: &HashMap<i64, Vec<VideoMessage>>,
        settings: &mut AppSettings,
        library: &LibraryStore,
    ) -> (UiAction, bool) {
        let raw = videos_by_chat
            .get(&self.chat_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let items: Vec<&VideoMessage> = raw
            .iter()
            .filter(|v| !settings.hide_small_clips || v.size_bytes >= settings.min_video_size_bytes)
            .filter(|v| {
                if let Some(s) = self.active_season {
                    parse_media_name(&v.file_name, v.width, v.height).season == Some(s)
                } else {
                    true
                }
            })
            .collect();
        let cols = if settings.grid_layout == GridLayout::Details { 1 } else { 5 };

        match key {
            TvKey::Back => (UiAction::None, true),
            TvKey::Left => {
                self.selected_idx = self.selected_idx.saturating_sub(1);
                (UiAction::None, false)
            }
            TvKey::Right => {
                if self.selected_idx + 1 < items.len() {
                    self.selected_idx += 1;
                }
                (UiAction::None, false)
            }
            TvKey::Up => {
                if self.selected_idx >= cols {
                    self.selected_idx -= cols;
                }
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.selected_idx + cols < items.len() {
                    self.selected_idx += cols;
                }
                (UiAction::None, false)
            }
            TvKey::Menu => {
                settings.grid_layout = match settings.grid_layout {
                    GridLayout::Posters => GridLayout::Details,
                    GridLayout::Details => GridLayout::Posters,
                };
                (UiAction::SaveSettings, false)
            }
            TvKey::Info => {
                // Toggle series season-grouping view
                self.series_mode = !self.series_mode;
                self.active_season = None;
                self.selected_idx = 0;
                (UiAction::None, false)
            }
            TvKey::PageDown => {
                let seasons = collect_seasons(raw);
                if !seasons.is_empty() {
                    self.active_season = match self.active_season {
                        None => Some(seasons[0]),
                        Some(cur) => seasons.iter().copied().find(|&s| s > cur),
                    };
                    self.selected_idx = 0;
                }
                (UiAction::None, false)
            }
            TvKey::OkLong => {
                if let Some(v) = items.get(self.selected_idx) {
                    (UiAction::ToggleWatchLater(v.chat_id, v.message_id), false)
                } else {
                    (UiAction::None, false)
                }
            }
            TvKey::Ok => {
                if let Some(v) = items.get(self.selected_idx) {
                    let rkey = LibraryStore::resume_key(v.chat_id, v.message_id);
                    let start_pos_ms = library
                        .resume_map
                        .get(&rkey)
                        .map(|r| r.position_ms)
                        .unwrap_or(0);
                    (
                        UiAction::PlayVideo {
                            chat_id: v.chat_id,
                            message_id: v.message_id,
                            file_id: v.file_id,
                            start_pos_ms,
                        },
                        false,
                    )
                } else {
                    (UiAction::None, false)
                }
            }
            _ => (UiAction::None, false),
        }
    }
}

fn collect_seasons(videos: &[VideoMessage]) -> Vec<u32> {
    let mut set = BTreeSet::new();
    for v in videos {
        if let Some(s) = parse_media_name(&v.file_name, v.width, v.height).season {
            set.insert(s);
        }
    }
    set.into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn render(
    arena: &mut FrameArena,
    glyphs: &mut GlyphAtlas,
    posters: &mut PosterAtlas,
    gl: &glow::Context,
    vp: Viewport,
    scheme: &ColorScheme,
    settings: &AppSettings,
    i18n: &I18n,
    chats: &[ChatSummary],
    videos_by_chat: &HashMap<i64, Vec<VideoMessage>>,
    library: &LibraryStore,
    state: &GridState,
) {
    let x0 = vp.px(tv::SAFE_H);
    let y0 = vp.px(tv::SAFE_V);
    let chat_title = chats
        .iter()
        .find(|c| c.id == state.chat_id)
        .map(|c| c.title.as_str())
        .unwrap_or("Videos");
    let raw = videos_by_chat
        .get(&state.chat_id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let filtered: Vec<&VideoMessage> = raw
        .iter()
        .filter(|v| !settings.hide_small_clips || v.size_bytes >= settings.min_video_size_bytes)
        .filter(|v| {
            if let Some(s) = state.active_season {
                parse_media_name(&v.file_name, v.width, v.height).season == Some(s)
            } else {
                true
            }
        })
        .collect();

    // Header: Chat title + video count & total duration ("3,904 videos, 120h 05m")
    let total_secs: u64 = filtered.iter().map(|v| v.duration_sec as u64).sum();
    let total_h = total_secs / 3600;
    let total_m = (total_secs % 3600) / 60;
    let counts = if total_secs > 0 {
        format!("{} videos  ·  {}h {:02}m", filtered.len(), total_h, total_m)
    } else {
        format!("{} videos", filtered.len())
    };
    draw_text(arena, glyphs, gl, chat_title, x0, y0 + vp.px(24.0), vp.px(24.0), scheme.on_surface, true, Some(vp.px(520.0)));
    draw_text(arena, glyphs, gl, &counts, x0, y0 + vp.px(44.0), vp.px(13.0), scheme.on_surface_variant, false, None);

    // Hint pills (Menu: Layout, Info: Series view)
    let hint = i18n.tr("grid.hint", "MENU: Layout   INFO: Seasons   HOLD OK: Watch later");
    let hw = glyphs.measure_text(hint, vp.px(11.0), false);
    draw_text(arena, glyphs, gl, hint, vp.width_px - x0 - hw, y0 + vp.px(24.0), vp.px(11.0), scheme.on_surface_variant, false, None);

    // Season tab strip when episode filenames are detected
    let mut grid_y = y0 + vp.px(64.0);
    let seasons = collect_seasons(raw);
    if !seasons.is_empty() {
        let mut tx = x0;
        let tab_h = vp.px(28.0);
        let all_active = state.active_season.is_none();
        draw_rounded_rect(arena, tx, grid_y, vp.px(56.0), tab_h, tab_h * 0.5, if all_active { scheme.primary } else { scheme.surface_high });
        draw_text(arena, glyphs, gl, "All", tx + vp.px(18.0), grid_y + vp.px(18.0), vp.px(12.0), if all_active { scheme.on_primary } else { scheme.on_surface_variant }, true, None);
        tx += vp.px(64.0);
        for s in seasons.iter().take(8) {
            let active = state.active_season == Some(*s);
            let lbl = format!("S{s}");
            draw_rounded_rect(arena, tx, grid_y, vp.px(48.0), tab_h, tab_h * 0.5, if active { scheme.primary } else { scheme.surface_high });
            draw_text(arena, glyphs, gl, &lbl, tx + vp.px(14.0), grid_y + vp.px(18.0), vp.px(12.0), if active { scheme.on_primary } else { scheme.on_surface_variant }, true, None);
            tx += vp.px(56.0);
        }
        grid_y += tab_h + vp.px(space::X3);
    }

    if state.series_mode {
        let grouped = group_series(raw);
        let row_h = vp.px(56.0);
        let row_w = vp.width_px - x0 * 2.0;
        for (i, g) in grouped.iter().take(6).enumerate() {
            let is_f = i == state.selected_idx;
            let ry = grid_y + i as f32 * (row_h + vp.px(space::X2));
            draw_rounded_rect(arena, x0, ry, row_w, row_h, vp.px(corner::MD), if is_f { scheme.surface_high } else { scheme.surface_low });
            if is_f {
                draw_rounded_border(arena, x0, ry, row_w, row_h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
            }
            let label = format!("S{:02} E{:02}  ·  {} copies", g.season, g.episode, g.copies.len());
            draw_text(arena, glyphs, gl, &label, x0 + vp.px(16.0), ry + vp.px(34.0), vp.px(14.0), scheme.on_surface, true, None);
        }
        return;
    }

    let tex_id = posters.texture_id.0.get();
    if settings.grid_layout == GridLayout::Posters {
        let cols = 5usize;
        let gap = vp.px(space::X4);
        let avail_w = vp.width_px - x0 * 2.0 - gap * (cols as f32 - 1.0);
        let cw = (avail_w / cols as f32).min(vp.px(card::POSTER_W * settings.cover_size.factor() * 1.15));
        let ch = cw * card::POSTER_ASPECT;
        let start_row = state.selected_idx / cols;
        let vis_start = start_row.saturating_sub(0) * cols;

        for (slot, v) in filtered.iter().skip(vis_start).take(cols * 2).enumerate() {
            let idx = vis_start + slot;
            let r = slot / cols;
            let c = slot % cols;
            let is_f = idx == state.selected_idx;
            let scale = if is_f { focus::TV_SCALE } else { 1.0 };
            let w = cw * scale;
            let h = ch * scale;
            let cx = x0 + c as f32 * (cw + gap) - (w - cw) * 0.5;
            let cy = grid_y + r as f32 * (ch + vp.px(44.0)) - (h - ch) * 0.5;

            if let Some(uv) = v.thumbnail_file_id.and_then(|id| posters.lookup(id as u64)) {
                draw_rounded_image(arena, tex_id, cx, cy, w, h, vp.px(corner::MD), uv, Color::WHITE);
            } else {
                draw_rounded_rect(arena, cx, cy, w, h, vp.px(corner::MD), scheme.surface_high);
            }
            if is_f {
                draw_rounded_border(arena, cx, cy, w, h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
            }

            let parsed = parse_media_name(&v.file_name, v.width, v.height);
            // Resolution badge (4K / 1080p / 720p)
            let badge = parsed.resolution.label();
            if !badge.is_empty() {
                let bw = vp.px(44.0);
                let bh = vp.px(18.0);
                draw_rounded_rect(arena, cx + vp.px(6.0), cy + vp.px(6.0), bw, bh, vp.px(corner::XS), Color::BLACK.with_alpha(0.75));
                draw_text(arena, glyphs, gl, badge, cx + vp.px(12.0), cy + vp.px(19.0), vp.px(10.0), Color::WHITE, true, None);
            }

            // Watch progress bar
            let rkey = LibraryStore::resume_key(v.chat_id, v.message_id);
            if let Some(res) = library.resume_map.get(&rkey) {
                let by = cy + h - vp.px(7.0);
                draw_rounded_rect(arena, cx + vp.px(6.0), by, w - vp.px(12.0), vp.px(3.5), vp.px(2.0), Color::WHITE.with_alpha(0.3));
                draw_rounded_rect(arena, cx + vp.px(6.0), by, (w - vp.px(12.0)) * res.progress_ratio(), vp.px(3.5), vp.px(2.0), scheme.primary);
            }

            let size_gb = format!("{:.2} GB", v.size_bytes as f64 / 1_073_741_824.0);
            let meta = match parsed.year {
                Some(y) => format!("{y}  ·  {size_gb}"),
                None => size_gb,
            };
            draw_text(arena, glyphs, gl, &parsed.clean_title, cx, cy + h + vp.px(16.0), vp.px(13.0), if is_f { scheme.on_surface } else { scheme.on_surface_variant }, is_f, Some(cw));
            draw_text(arena, glyphs, gl, &meta, cx, cy + h + vp.px(30.0), vp.px(11.0), scheme.on_surface_variant, false, Some(cw));
        }

        // Full filename readout in bottom safe corner (exact TMPlayer TV behavior!)
        if let Some(v) = filtered.get(state.selected_idx) {
            draw_text(arena, glyphs, gl, &v.file_name, x0, vp.height_px - vp.px(tv::SAFE_V * 0.6), vp.px(11.0), scheme.on_surface_variant, false, Some(vp.width_px - x0 * 2.0));
        }
    } else {
        // Details layout (one rich row per video)
        let row_h = vp.px(72.0);
        let row_w = vp.width_px - x0 * 2.0;
        for (slot, v) in filtered.iter().skip(state.selected_idx.saturating_sub(2)).take(5).enumerate() {
            let idx = state.selected_idx.saturating_sub(2) + slot;
            let is_f = idx == state.selected_idx;
            let ry = grid_y + slot as f32 * (row_h + vp.px(space::X2));
            draw_rounded_rect(arena, x0, ry, row_w, row_h, vp.px(corner::MD), if is_f { scheme.surface_high } else { scheme.surface_low });
            if is_f {
                draw_rounded_border(arena, x0, ry, row_w, row_h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
            }
            let p = parse_media_name(&v.file_name, v.width, v.height);
            draw_text(arena, glyphs, gl, &p.clean_title, x0 + vp.px(16.0), ry + vp.px(28.0), vp.px(15.0), scheme.on_surface, true, Some(row_w - vp.px(160.0)));
            let meta = format!("{}  ·  {:.2} GB  ·  {}m", p.resolution.label(), v.size_bytes as f64 / 1_073_741_824.0, v.duration_sec / 60);
            draw_text(arena, glyphs, gl, &meta, x0 + vp.px(16.0), ry + vp.px(50.0), vp.px(12.0), scheme.on_surface_variant, false, None);
            draw_rounded_rect(arena, x0 + row_w - vp.px(100.0), ry + vp.px(18.0), vp.px(84.0), vp.px(36.0), vp.px(18.0), if is_f { scheme.primary } else { scheme.surface_bright });
            draw_text(arena, glyphs, gl, "Play", x0 + row_w - vp.px(72.0), ry + vp.px(41.0), vp.px(13.0), if is_f { scheme.on_primary } else { scheme.on_surface }, true, None);
        }
    }
}

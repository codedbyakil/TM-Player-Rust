//! Screen 5: TV Search Screen (`TvSearch.kt` parity).
//! On-screen D-pad keyboard + typo-tolerant fuzzy search across all chats & videos + recent searches.

use crate::arena::FrameArena;
use crate::atlas::PosterAtlas;
use crate::config::AppSettings;
use crate::fuzzy;
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::library::{parse_media_name, LibraryStore};
use crate::renderer::{draw_rounded_border, draw_rounded_rect, draw_text};
use crate::tdlib::{ChatSummary, VideoMessage};
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, ColorScheme, Viewport};
use crate::ui::UiAction;
use std::collections::HashMap;

const KEYBOARD_ROWS: [&[&str]; 5] = [
    &["A", "B", "C", "D", "E", "F", "G"],
    &["H", "I", "J", "K", "L", "M", "N"],
    &["O", "P", "Q", "R", "S", "T", "U"],
    &["V", "W", "X", "Y", "Z", "0", "1"],
    &["SPACE", "DEL", "CLR", "DONE"],
];

#[derive(Debug, Default)]
pub struct SearchState {
    pub query: String,
    pub kb_row: usize,
    pub kb_col: usize,
    pub focus_results: bool,
    pub result_idx: usize,
}

impl SearchState {
    pub fn matched_videos<'a>(
        &self,
        videos_by_chat: &'a HashMap<i64, Vec<VideoMessage>>,
    ) -> Vec<(i32, &'a VideoMessage)> {
        let mut scored: Vec<(i32, &VideoMessage)> = Vec::new();
        if self.query.trim().is_empty() {
            return scored;
        }
        for list in videos_by_chat.values() {
            for v in list {
                let s = fuzzy::score(&v.file_name, &self.query)
                    .max(fuzzy::score(&v.caption, &self.query));
                if s > 0 {
                    scored.push((s, v));
                }
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.truncate(12);
        scored
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        _chats: &[ChatSummary],
        videos_by_chat: &HashMap<i64, Vec<VideoMessage>>,
        library: &mut LibraryStore,
    ) -> (UiAction, bool) {
        if let TvKey::Char(c) = key {
            if self.query.len() < 48 {
                self.query.push(c);
                self.result_idx = 0;
            }
            return (UiAction::None, false);
        }

        let results = self.matched_videos(videos_by_chat);
        if self.focus_results {
            return match key {
                TvKey::Back => {
                    self.focus_results = false;
                    (UiAction::None, false)
                }
                TvKey::Left => {
                    self.focus_results = false;
                    (UiAction::None, false)
                }
                TvKey::Up => {
                    self.result_idx = self.result_idx.saturating_sub(1);
                    (UiAction::None, false)
                }
                TvKey::Down => {
                    if self.result_idx + 1 < results.len() {
                        self.result_idx += 1;
                    }
                    (UiAction::None, false)
                }
                TvKey::Ok => {
                    if let Some((_, v)) = results.get(self.result_idx) {
                        library.push_recent_search(&self.query);
                        (
                            UiAction::PlayVideo {
                                chat_id: v.chat_id,
                                message_id: v.message_id,
                                file_id: v.file_id,
                                start_pos_ms: 0,
                            },
                            false,
                        )
                    } else {
                        (UiAction::None, false)
                    }
                }
                _ => (UiAction::None, false),
            };
        }

        match key {
            TvKey::Back => (UiAction::None, true),
            TvKey::Up => {
                self.kb_row = self.kb_row.saturating_sub(1);
                self.kb_col = self.kb_col.min(KEYBOARD_ROWS[self.kb_row].len() - 1);
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.kb_row + 1 < KEYBOARD_ROWS.len() {
                    self.kb_row += 1;
                    self.kb_col = self.kb_col.min(KEYBOARD_ROWS[self.kb_row].len() - 1);
                }
                (UiAction::None, false)
            }
            TvKey::Left => {
                self.kb_col = self.kb_col.saturating_sub(1);
                (UiAction::None, false)
            }
            TvKey::Right => {
                let row_len = KEYBOARD_ROWS[self.kb_row].len();
                if self.kb_col + 1 < row_len {
                    self.kb_col += 1;
                } else if !results.is_empty() {
                    self.focus_results = true;
                }
                (UiAction::None, false)
            }
            TvKey::Ok => {
                let token = KEYBOARD_ROWS[self.kb_row][self.kb_col];
                match token {
                    "SPACE" => self.query.push(' '),
                    "DEL" => {
                        self.query.pop();
                    }
                    "CLR" => self.query.clear(),
                    "DONE" => {
                        library.push_recent_search(&self.query);
                        if !results.is_empty() {
                            self.focus_results = true;
                        }
                    }
                    ch => {
                        if self.query.len() < 48 {
                            self.query.push_str(&ch.to_ascii_lowercase());
                        }
                    }
                }
                self.result_idx = 0;
                (UiAction::None, false)
            }
            _ => (UiAction::None, false),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn render(
    arena: &mut FrameArena,
    glyphs: &mut GlyphAtlas,
    _posters: &mut PosterAtlas,
    gl: &glow::Context,
    vp: Viewport,
    scheme: &ColorScheme,
    _settings: &AppSettings,
    i18n: &I18n,
    _chats: &[ChatSummary],
    videos_by_chat: &HashMap<i64, Vec<VideoMessage>>,
    library: &LibraryStore,
    state: &SearchState,
) {
    let x0 = vp.px(tv::SAFE_H);
    let y0 = vp.px(tv::SAFE_V);

    // Search query box
    let box_w = vp.width_px - x0 * 2.0;
    let box_h = vp.px(50.0);
    draw_rounded_rect(arena, x0, y0, box_w, box_h, vp.px(corner::MD), scheme.surface_high);
    draw_rounded_border(arena, x0, y0, box_w, box_h, vp.px(corner::MD), vp.px(focus::TV_RING_DP), scheme.primary);
    let shown = if state.query.is_empty() {
        i18n.tr("search.placeholder", "Search videos, shows, or episodes across all chats...")
    } else {
        state.query.as_str()
    };
    let q_color = if state.query.is_empty() { scheme.on_surface_variant } else { scheme.on_surface };
    draw_text(arena, glyphs, gl, shown, x0 + vp.px(18.0), y0 + vp.px(32.0), vp.px(16.0), q_color, false, Some(box_w - vp.px(36.0)));

    // Left panel: D-pad on-screen keyboard
    let kb_y = y0 + box_h + vp.px(space::X5);
    let key_sz = vp.px(44.0);
    let key_gap = vp.px(space::X2);
    for (r, row) in KEYBOARD_ROWS.iter().enumerate() {
        let mut kx = x0;
        let ky = kb_y + r as f32 * (key_sz + key_gap);
        for (c, label) in row.iter().enumerate() {
            let kw = if label.len() > 1 { vp.px(82.0) } else { key_sz };
            let is_f = !state.focus_results && state.kb_row == r && state.kb_col == c;
            draw_rounded_rect(arena, kx, ky, kw, key_sz, vp.px(corner::SM), if is_f { scheme.primary } else { scheme.surface_low });
            let tw = glyphs.measure_text(label, vp.px(13.0), true);
            draw_text(arena, glyphs, gl, label, kx + (kw - tw) * 0.5, ky + vp.px(27.0), vp.px(13.0), if is_f { scheme.on_primary } else { scheme.on_surface }, true, None);
            kx += kw + key_gap;
        }
    }

    // Right panel: Fuzzy results (or recent searches when empty)
    let rx = x0 + vp.px(396.0);
    let rw = vp.width_px - x0 - rx;
    if state.query.trim().is_empty() {
        draw_text(arena, glyphs, gl, "Recent searches", rx, kb_y + vp.px(16.0), vp.px(15.0), scheme.on_surface, true, None);
        for (i, rec) in library.recent_searches.iter().take(6).enumerate() {
            let ry = kb_y + vp.px(32.0) + i as f32 * vp.px(38.0);
            draw_rounded_rect(arena, rx, ry, rw, vp.px(32.0), vp.px(corner::SM), scheme.surface_low);
            draw_text(arena, glyphs, gl, rec, rx + vp.px(12.0), ry + vp.px(21.0), vp.px(13.0), scheme.on_surface_variant, false, Some(rw - vp.px(24.0)));
        }
    } else {
        let hits = state.matched_videos(videos_by_chat);
        let head = format!("{} fuzzy matches", hits.len());
        draw_text(arena, glyphs, gl, &head, rx, kb_y + vp.px(16.0), vp.px(15.0), scheme.on_surface, true, None);
        for (i, (_score, v)) in hits.iter().take(6).enumerate() {
            let is_f = state.focus_results && state.result_idx == i;
            let ry = kb_y + vp.px(32.0) + i as f32 * vp.px(56.0);
            draw_rounded_rect(arena, rx, ry, rw, vp.px(50.0), vp.px(corner::MD), if is_f { scheme.surface_high } else { scheme.surface_low });
            if is_f {
                draw_rounded_border(arena, rx, ry, rw, vp.px(50.0), vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
            }
            let p = parse_media_name(&v.file_name, v.width, v.height);
            draw_text(arena, glyphs, gl, &p.clean_title, rx + vp.px(14.0), ry + vp.px(22.0), vp.px(14.0), scheme.on_surface, true, Some(rw - vp.px(28.0)));
            let sub = format!("{}  ·  {:.2} GB", p.resolution.label(), v.size_bytes as f64 / 1_073_741_824.0);
            draw_text(arena, glyphs, gl, &sub, rx + vp.px(14.0), ry + vp.px(39.0), vp.px(11.0), scheme.on_surface_variant, false, None);
        }
    }
}

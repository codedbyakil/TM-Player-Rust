//! Screen 2: TV Home Screen (`HomePane.kt` + `TvHomeCarousel.kt` parity).
//! Featured hero banner from starred chats (Play/Details pills + pager dots + smooth scrims),
//! Continue watching row with watch progress bars & time left, and Starred chats row.

use crate::arena::FrameArena;
use crate::atlas::PosterAtlas;
use crate::config::{AppSettings, EffectsLevel};
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::library::{parse_media_name, LibraryStore};
use crate::renderer::{
    draw_rounded_border, draw_rounded_image, draw_rounded_rect, draw_text, draw_vertical_scrim,
};
use crate::tdlib::{ChatSummary, VideoMessage};
use crate::text::GlyphAtlas;
use crate::theme::{card, corner, focus, motion, space, step_focus, tv, Color, ColorScheme, Viewport};
use crate::ui::UiAction;
use std::collections::HashMap;

#[derive(Debug)]
pub struct HomeState {
    pub hero_index: usize,
    pub hero_timer: f32,
    /// Row 0 = Hero (0=Play, 1=Details), Row 1 = Continue watching, Row 2 = Starred chats.
    pub row: usize,
    pub col: usize,
    pub focus_anim: f32,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            hero_index: 0,
            hero_timer: 0.0,
            row: 0,
            col: 0,
            focus_anim: 1.0,
        }
    }
}

impl HomeState {
    pub fn tick(&mut self, dt: f32, effects: EffectsLevel) -> bool {
        self.focus_anim = step_focus(self.focus_anim, true, dt, effects);
        if self.row == 0 && self.col == 0 && effects != EffectsLevel::Off {
            self.hero_timer += dt;
            if self.hero_timer >= motion::HERO_ADVANCE_S {
                self.hero_timer = 0.0;
                self.hero_index = (self.hero_index + 1) % 5;
            }
            return true;
        }
        false
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        chats: &[ChatSummary],
        library: &LibraryStore,
        videos: &HashMap<i64, Vec<VideoMessage>>,
    ) -> (UiAction, bool) {
        let cont = library.continue_watching_sorted();
        let starred: Vec<&ChatSummary> = chats
            .iter()
            .filter(|c| library.starred_chat_ids.contains(&c.id))
            .collect();

        match key {
            TvKey::Up => {
                if self.row == 0 {
                    return (UiAction::None, true);
                }
                self.row -= 1;
                self.col = 0;
                self.focus_anim = 0.0;
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.row < 2 {
                    self.row += 1;
                    self.col = 0;
                    self.focus_anim = 0.0;
                }
                (UiAction::None, false)
            }
            TvKey::Left => {
                if self.col > 0 {
                    self.col -= 1;
                    self.focus_anim = 0.0;
                } else if self.row == 0 {
                    self.hero_index = (self.hero_index + 4) % 5;
                    self.hero_timer = 0.0;
                }
                (UiAction::None, false)
            }
            TvKey::Right => {
                let max_col = match self.row {
                    0 => 1,
                    1 => cont.len().saturating_sub(1),
                    _ => starred.len().saturating_sub(1).max(chats.len().saturating_sub(1)),
                };
                if self.col < max_col {
                    self.col += 1;
                    self.focus_anim = 0.0;
                } else if self.row == 0 {
                    self.hero_index = (self.hero_index + 1) % 5;
                    self.hero_timer = 0.0;
                }
                (UiAction::None, false)
            }
            TvKey::Ok => match self.row {
                0 => {
                    // Play or Details on featured hero item from starred chats.
                    if let Some(vid) = featured_video(&starred, chats, videos, self.hero_index) {
                        if self.col == 0 {
                            (
                                UiAction::PlayVideo {
                                    chat_id: vid.chat_id,
                                    message_id: vid.message_id,
                                    file_id: vid.file_id,
                                    start_pos_ms: 0,
                                },
                                false,
                            )
                        } else {
                            (UiAction::OpenChat(vid.chat_id), false)
                        }
                    } else {
                        (UiAction::None, false)
                    }
                }
                1 => {
                    if let Some(r) = cont.get(self.col) {
                        (
                            UiAction::PlayVideo {
                                chat_id: r.chat_id,
                                message_id: r.message_id,
                                file_id: r.file_id,
                                start_pos_ms: r.position_ms,
                            },
                            false,
                        )
                    } else {
                        (UiAction::None, false)
                    }
                }
                _ => {
                    let list: Vec<&ChatSummary> = if !starred.is_empty() {
                        starred
                    } else {
                        chats.iter().collect()
                    };
                    if let Some(c) = list.get(self.col) {
                        (UiAction::OpenChat(c.id), false)
                    } else {
                        (UiAction::None, false)
                    }
                }
            },
            _ => (UiAction::None, false),
        }
    }
}

fn featured_video<'a>(
    starred: &[&ChatSummary],
    chats: &[ChatSummary],
    videos: &'a HashMap<i64, Vec<VideoMessage>>,
    idx: usize,
) -> Option<&'a VideoMessage> {
    let mut pool = Vec::new();
    let src: Vec<i64> = if !starred.is_empty() {
        starred.iter().map(|c| c.id).collect()
    } else {
        chats.iter().map(|c| c.id).collect()
    };
    for cid in src {
        if let Some(vlist) = videos.get(&cid) {
            for v in vlist.iter().take(5) {
                pool.push(v);
            }
        }
    }
    if pool.is_empty() {
        None
    } else {
        Some(pool[idx % pool.len()])
    }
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
    videos: &HashMap<i64, Vec<VideoMessage>>,
    library: &LibraryStore,
    state: &HomeState,
) {
    let x0 = vp.px(tv::SAFE_H);
    let hero_h = vp.height_px * 0.48;

    // 1. Hero Banner from starred chats (`TvHomeCarousel.kt`)
    draw_rounded_rect(arena, 0.0, 0.0, vp.width_px, hero_h, 0.0, scheme.surface_container);
    // Top fade under TvTopBar capped at HERO_TOP_CAP (0.45)
    draw_rounded_rect(arena, 0.0, 0.0, vp.width_px, vp.px(92.0), 0.0, Color::BLACK.with_alpha(motion::HERO_TOP_CAP));
    // Soft monotone cubic foot scrim (`Scrims.heroFoot`)
    draw_vertical_scrim(arena, 0.0, hero_h * 0.40, vp.width_px, hero_h * 0.65, scheme.background, true);

    let starred: Vec<&ChatSummary> = chats
        .iter()
        .filter(|c| library.starred_chat_ids.contains(&c.id))
        .collect();
    let feat = featured_video(&starred, chats, videos, state.hero_index);

    let (hero_title, hero_meta) = if let Some(v) = feat {
        let p = parse_media_name(&v.file_name, v.width, v.height);
        let meta = match (p.resolution.label(), p.year) {
            ("", Some(y)) => format!("{y}"),
            (r, Some(y)) => format!("{r}  ·  {y}"),
            (r, None) if !r.is_empty() => r.to_string(),
            _ => format!("{:.1} GB", v.size_bytes as f64 / 1_073_741_824.0),
        };
        (p.clean_title, meta)
    } else {
        (
            "Your Telegram videos, ready to play".to_string(),
            "Star a chat to feature its newest videos here".to_string(),
        )
    };

    let title_y = hero_h - vp.px(96.0);
    draw_text(arena, glyphs, gl, &hero_title, x0, title_y, vp.px(32.0), scheme.on_surface, true, Some(vp.px(620.0)));
    draw_text(arena, glyphs, gl, &hero_meta, x0, title_y + vp.px(24.0), vp.px(14.0), scheme.on_surface_variant, false, Some(vp.px(520.0)));

    // Play & Details pills (calm when unfocused so focus stays unmistakable)
    let pill_y = title_y + vp.px(42.0);
    let pill_h = vp.px(tv::COMPACT_PILL_H);
    let play_focused = state.row == 0 && state.col == 0;
    let det_focused = state.row == 0 && state.col == 1;
    let play_bg = if play_focused { scheme.primary } else { scheme.surface_high.with_alpha(0.85) };
    let play_fg = if play_focused { scheme.on_primary } else { scheme.on_surface };
    draw_rounded_rect(arena, x0, pill_y, vp.px(124.0), pill_h, pill_h * 0.5, play_bg);
    draw_text(arena, glyphs, gl, i18n.tr("action.play", "Play"), x0 + vp.px(42.0), pill_y + pill_h * 0.63, vp.px(14.0), play_fg, true, None);

    let det_x = x0 + vp.px(136.0);
    let det_bg = if det_focused { scheme.primary } else { scheme.surface_high.with_alpha(0.75) };
    let det_fg = if det_focused { scheme.on_primary } else { scheme.on_surface };
    draw_rounded_rect(arena, det_x, pill_y, vp.px(132.0), pill_h, pill_h * 0.5, det_bg);
    draw_text(arena, glyphs, gl, i18n.tr("action.details", "Details"), det_x + vp.px(38.0), pill_y + pill_h * 0.63, vp.px(14.0), det_fg, true, None);

    // Carousel pager dots on trailing edge
    let dots_x = vp.width_px - x0 - vp.px(64.0);
    for i in 0..5 {
        let active = i == state.hero_index % 5;
        let dw = if active { vp.px(18.0) } else { vp.px(6.0) };
        let col = if active { scheme.primary } else { scheme.outline.with_alpha(0.55) };
        draw_rounded_rect(arena, dots_x + i as f32 * vp.px(12.0), pill_y + pill_h * 0.45, dw, vp.px(5.0), vp.px(2.5), col);
    }

    // 2. Continue watching row (`CardSize.ContinueTv = 208dp`, scaled by `CoverSize`)
    let cw_y = hero_h + vp.px(space::X3);
    draw_text(arena, glyphs, gl, i18n.tr("home.continue_watching", "Continue watching"), x0, cw_y + vp.px(16.0), vp.px(17.0), scheme.on_surface, true, None);

    let cw_w = vp.px(card::CONTINUE_TV_W * settings.cover_size.factor());
    let cw_h = cw_w / card::WIDE_ASPECT;
    let cw_cards_y = cw_y + vp.px(space::X6);
    let cont = library.continue_watching_sorted();
    let tex_id = posters.texture_id.0.get();

    for (i, item) in cont.iter().take(4).enumerate() {
        let is_f = state.row == 1 && state.col == i;
        let scale = if is_f { 1.0 + (focus::TV_SCALE - 1.0) * state.focus_anim } else { 1.0 };
        let w = cw_w * scale;
        let h = cw_h * scale;
        let cx = x0 + i as f32 * (cw_w + vp.px(space::X4)) - (w - cw_w) * 0.5;
        let cy = cw_cards_y - (h - cw_h) * 0.5;

        if let Some(uv) = item.thumbnail_file_id.and_then(|id| posters.lookup(id as u64)) {
            draw_rounded_image(arena, tex_id, cx, cy, w, h, vp.px(corner::MD), uv, Color::WHITE);
        } else {
            draw_rounded_rect(arena, cx, cy, w, h, vp.px(corner::MD), scheme.surface_high);
        }
        draw_vertical_scrim(arena, cx, cy + h * 0.45, w, h * 0.55, Color::BLACK, false);

        // Progress bar + time left
        let bar_h = vp.px(4.0);
        let bar_y = cy + h - bar_h - vp.px(6.0);
        let bar_x = cx + vp.px(8.0);
        let bar_w = w - vp.px(16.0);
        draw_rounded_rect(arena, bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, Color::WHITE.with_alpha(0.28));
        draw_rounded_rect(arena, bar_x, bar_y, bar_w * item.progress_ratio(), bar_h, bar_h * 0.5, scheme.primary);

        let mins_left = (item.remaining_sec() / 60).max(1);
        let left_str = format!("{mins_left}m left");
        draw_text(arena, glyphs, gl, &left_str, cx + vp.px(10.0), bar_y - vp.px(5.0), vp.px(11.0), Color::WHITE, true, None);
        if is_f {
            draw_rounded_border(arena, cx, cy, w, h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
        }
        draw_text(arena, glyphs, gl, &item.title, cx, cy + h + vp.px(16.0), vp.px(13.0), if is_f { scheme.on_surface } else { scheme.on_surface_variant }, is_f, Some(cw_w));
    }

    // 3. Starred chats row (`Avatar.Card = 64dp`, zero message text)
    let st_y = cw_cards_y + cw_h + vp.px(32.0);
    let row_title = if !starred.is_empty() {
        i18n.tr("home.starred_chats", "Starred chats")
    } else {
        i18n.tr("home.chats", "Your chats")
    };
    draw_text(arena, glyphs, gl, row_title, x0, st_y + vp.px(16.0), vp.px(17.0), scheme.on_surface, true, None);

    let list: Vec<&ChatSummary> = if !starred.is_empty() { starred } else { chats.iter().collect() };
    let chip_w = vp.px(196.0);
    let chip_h = vp.px(64.0);
    let st_cards_y = st_y + vp.px(space::X6);
    for (i, chat) in list.iter().take(4).enumerate() {
        let is_f = state.row == 2 && state.col == i;
        let cx = x0 + i as f32 * (chip_w + vp.px(space::X4));
        let bg = if is_f { scheme.surface_bright } else { scheme.surface_high };
        draw_rounded_rect(arena, cx, st_cards_y, chip_w, chip_h, vp.px(corner::MD), bg);
        if is_f {
            draw_rounded_border(arena, cx, st_cards_y, chip_w, chip_h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
        }
        let av = vp.px(40.0);
        draw_rounded_rect(arena, cx + vp.px(12.0), st_cards_y + vp.px(12.0), av, av, av * 0.5, scheme.primary_container);
        let init = chat.title.chars().next().unwrap_or('C').to_uppercase().to_string();
        draw_text(arena, glyphs, gl, &init, cx + vp.px(25.0), st_cards_y + vp.px(38.0), vp.px(16.0), scheme.on_primary_container, true, None);
        draw_text(arena, glyphs, gl, &chat.title, cx + vp.px(62.0), st_cards_y + vp.px(31.0), vp.px(14.0), scheme.on_surface, true, Some(chip_w - vp.px(74.0)));
        let sub = format!("{} videos", chat.video_count);
        draw_text(arena, glyphs, gl, &sub, cx + vp.px(62.0), st_cards_y + vp.px(48.0), vp.px(11.0), scheme.on_surface_variant, false, None);
    }
}

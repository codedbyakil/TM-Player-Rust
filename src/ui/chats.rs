//! Screen 3: Chats Screen (`BrowseScreen.kt` + `FolderRail.kt` parity).
//! Filter pills (All, Unread, Channels, Groups, People, Archived), starred chats pinned first,
//! zero message text displayed anywhere.

use crate::arena::FrameArena;
use crate::atlas::PosterAtlas;
use crate::config::AppSettings;
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::library::LibraryStore;
use crate::renderer::{draw_rounded_border, draw_rounded_rect, draw_text};
use crate::tdlib::{ChatKind, ChatSummary};
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, ColorScheme, Viewport};
use crate::ui::{ChatFilter, UiAction};

#[derive(Debug)]
pub struct ChatsState {
    pub filter: ChatFilter,
    pub focus_filters: bool,
    pub filter_idx: usize,
    pub selected_idx: usize,
    pub scroll_offset: usize,
}

impl Default for ChatsState {
    fn default() -> Self {
        Self {
            filter: ChatFilter::All,
            focus_filters: false,
            filter_idx: 0,
            selected_idx: 0,
            scroll_offset: 0,
        }
    }
}

const FILTERS: [(ChatFilter, &str); 6] = [
    (ChatFilter::All, "All"),
    (ChatFilter::Unread, "Unread"),
    (ChatFilter::Channels, "Channels"),
    (ChatFilter::Groups, "Groups"),
    (ChatFilter::Private, "People"),
    (ChatFilter::Archived, "Archived"),
];

impl ChatsState {
    pub fn filtered<'a>(&self, chats: &'a [ChatSummary], library: &LibraryStore) -> Vec<&'a ChatSummary> {
        let mut out: Vec<&ChatSummary> = chats
            .iter()
            .filter(|c| match self.filter {
                ChatFilter::All => !c.is_archived,
                ChatFilter::Unread => c.unread_count > 0 && !c.is_archived,
                ChatFilter::Channels => c.chat_type == ChatKind::Channel,
                ChatFilter::Groups => matches!(c.chat_type, ChatKind::Group | ChatKind::Supergroup),
                ChatFilter::Private => c.chat_type == ChatKind::Private,
                ChatFilter::Archived => c.is_archived,
            })
            .collect();
        out.sort_by(|a, b| {
            let sa = library.starred_chat_ids.contains(&a.id);
            let sb = library.starred_chat_ids.contains(&b.id);
            sb.cmp(&sa)
                .then_with(|| b.is_pinned.cmp(&a.is_pinned))
                .then_with(|| b.last_activity_ts.cmp(&a.last_activity_ts))
        });
        out
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        chats: &[ChatSummary],
        library: &LibraryStore,
    ) -> (UiAction, bool) {
        let list = self.filtered(chats, library);
        if self.focus_filters {
            return match key {
                TvKey::Left => {
                    self.filter_idx = self.filter_idx.saturating_sub(1);
                    (UiAction::None, false)
                }
                TvKey::Right => {
                    self.filter_idx = (self.filter_idx + 1).min(FILTERS.len() - 1);
                    (UiAction::None, false)
                }
                TvKey::Ok => {
                    self.filter = FILTERS[self.filter_idx].0;
                    self.selected_idx = 0;
                    self.scroll_offset = 0;
                    (UiAction::None, false)
                }
                TvKey::Up => (UiAction::None, true),
                TvKey::Down => {
                    self.focus_filters = false;
                    (UiAction::None, false)
                }
                _ => (UiAction::None, false),
            };
        }

        match key {
            TvKey::Up => {
                if self.selected_idx == 0 {
                    self.focus_filters = true;
                } else {
                    self.selected_idx -= 1;
                    if self.selected_idx < self.scroll_offset {
                        self.scroll_offset = self.selected_idx;
                    }
                }
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.selected_idx + 1 < list.len() {
                    self.selected_idx += 1;
                    if self.selected_idx >= self.scroll_offset + 5 {
                        self.scroll_offset += 1;
                    }
                }
                (UiAction::None, false)
            }
            TvKey::Ok => {
                if let Some(c) = list.get(self.selected_idx) {
                    (UiAction::OpenChat(c.id), false)
                } else {
                    (UiAction::None, false)
                }
            }
            TvKey::Menu | TvKey::OkLong => {
                if let Some(c) = list.get(self.selected_idx) {
                    (UiAction::ToggleStar(c.id), false)
                } else {
                    (UiAction::None, false)
                }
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
    chats: &[ChatSummary],
    library: &LibraryStore,
    state: &ChatsState,
) {
    let x0 = vp.px(tv::SAFE_H);
    let y_filters = vp.px(tv::BAR_TOTAL_H + space::X2);

    // Filter pill strip
    let mut fx = x0;
    let ph = vp.px(34.0);
    for (i, (kind, label)) in FILTERS.iter().enumerate() {
        let active = state.filter == *kind;
        let focused = state.focus_filters && state.filter_idx == i;
        let tw = glyphs.measure_text(label, vp.px(13.0), active || focused);
        let pw = tw + vp.px(space::X4 * 2.0);
        let bg = if focused {
            scheme.primary
        } else if active {
            scheme.primary_container
        } else {
            scheme.surface_high
        };
        let fg = if focused {
            scheme.on_primary
        } else if active {
            scheme.on_primary_container
        } else {
            scheme.on_surface_variant
        };
        draw_rounded_rect(arena, fx, y_filters, pw, ph, ph * 0.5, bg);
        draw_text(arena, glyphs, gl, label, fx + vp.px(space::X4), y_filters + ph * 0.65, vp.px(13.0), fg, active || focused, None);
        fx += pw + vp.px(space::X2);
    }

    let list = state.filtered(chats, library);
    let row_h = vp.px(66.0);
    let row_w = vp.width_px - x0 * 2.0;
    let list_y = y_filters + ph + vp.px(space::X4);

    if list.is_empty() {
        let empty = i18n.tr("chats.empty", "No video chats match this filter");
        draw_text(arena, glyphs, gl, empty, x0, list_y + vp.px(40.0), vp.px(16.0), scheme.on_surface_variant, false, None);
        return;
    }

    for (vis, chat) in list.iter().skip(state.scroll_offset).take(5).enumerate() {
        let idx = state.scroll_offset + vis;
        let is_f = !state.focus_filters && idx == state.selected_idx;
        let is_star = library.starred_chat_ids.contains(&chat.id);
        let ry = list_y + vis as f32 * (row_h + vp.px(space::X2));
        draw_rounded_rect(arena, x0, ry, row_w, row_h, vp.px(corner::MD), if is_f { scheme.surface_high } else { scheme.surface_low });
        if is_f {
            draw_rounded_border(arena, x0, ry, row_w, row_h, vp.px(corner::MD), vp.px(focus::TV_EDGE_DP), scheme.primary);
        }

        // Avatar (56dp standard list avatar scaled for TV)
        let av = vp.px(46.0);
        draw_rounded_rect(arena, x0 + vp.px(12.0), ry + vp.px(10.0), av, av, av * 0.5, scheme.primary_container);
        let initial = chat.title.chars().next().unwrap_or('C').to_uppercase().to_string();
        draw_text(arena, glyphs, gl, &initial, x0 + vp.px(28.0), ry + vp.px(39.0), vp.px(18.0), scheme.on_primary_container, true, None);

        // Chat title + type/video-count ONLY (zero message text shown!)
        draw_text(arena, glyphs, gl, &chat.title, x0 + vp.px(74.0), ry + vp.px(29.0), vp.px(16.0), scheme.on_surface, true, Some(row_w - vp.px(210.0)));
        let kind_label = match chat.chat_type {
            ChatKind::Channel => "Channel",
            ChatKind::Supergroup => "Supergroup",
            ChatKind::Group => "Group",
            ChatKind::Private => "Chat",
        };
        let meta = if is_star {
            format!("Starred  ·  {kind_label}  ·  {} videos", chat.video_count)
        } else {
            format!("{kind_label}  ·  {} videos", chat.video_count)
        };
        draw_text(arena, glyphs, gl, &meta, x0 + vp.px(74.0), ry + vp.px(49.0), vp.px(12.0), scheme.on_surface_variant, false, None);

        if is_star {
            draw_text(arena, glyphs, gl, "STAR", x0 + row_w - vp.px(66.0), ry + vp.px(39.0), vp.px(11.0), scheme.primary, true, None);
        }
    }
}

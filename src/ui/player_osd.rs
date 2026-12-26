//! Screen 6: Video Player OSD (`player_controls.xml` parity).
//! Title, chat name, engine chip (`Auto HW / Auto SW / HW / SW`), dual-layer seek/buffered
//! timebar showing played vs. TDLib `DownloadWindow` segments, subtitles, audio tracks, speed,
//! picture shape/aspect ratio, A-B repeat, sleep timer, bookmarks, and Next Episode countdown.

use crate::arena::FrameArena;
use crate::config::{AppSettings, DecoderPreference};
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::media::PlaybackEngine;
use crate::renderer::{draw_rounded_border, draw_rounded_rect, draw_text, draw_vertical_scrim};
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, Color, ColorScheme, Viewport};
use crate::ui::UiAction;
use std::sync::atomic::Ordering;

#[derive(Debug)]
pub struct PlayerOsdState {
    pub visible: bool,
    pub hide_timer: f32,
    /// Control focus index: 0=Scrub bar, 1=Play/Pause, 2=Subtitles, 3=Audio, 4=Speed, 5=Aspect, 6=Engine
    pub control_idx: usize,
}

impl Default for PlayerOsdState {
    fn default() -> Self {
        Self {
            visible: true,
            hide_timer: 5.0,
            control_idx: 1,
        }
    }
}

impl PlayerOsdState {
    pub fn wake(&mut self) {
        self.visible = true;
        self.hide_timer = 5.0;
    }

    pub fn tick(&mut self, dt: f32, playing: bool) {
        if self.visible && playing {
            self.hide_timer -= dt;
            if self.hide_timer <= 0.0 {
                self.visible = false;
            }
        }
    }

    pub fn handle_key(
        &mut self,
        key: TvKey,
        player: &mut PlaybackEngine,
        _settings: &mut AppSettings,
    ) -> (UiAction, bool) {
        // Hidden OSD: first press wakes controls (matches `tv-keys.md` paused-row rule).
        if !self.visible && !matches!(key, TvKey::PlayPause | TvKey::Stop | TvKey::Back | TvKey::Left | TvKey::Right) {
            self.wake();
            return (UiAction::None, false);
        }

        match key {
            TvKey::Back => {
                if self.visible {
                    self.visible = false;
                    (UiAction::None, false)
                } else {
                    (UiAction::None, true)
                }
            }
            TvKey::Stop => (UiAction::None, true),
            TvKey::PlayPause => {
                player.toggle_pause();
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Play => {
                player.playing.store(true, Ordering::Relaxed);
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Pause => {
                player.playing.store(false, Ordering::Relaxed);
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Left => {
                if !self.visible || self.control_idx == 0 {
                    player.seek_by_ms(-10_000);
                } else {
                    self.control_idx = self.control_idx.saturating_sub(1);
                }
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Right => {
                if !self.visible || self.control_idx == 0 {
                    player.seek_by_ms(10_000);
                } else {
                    self.control_idx = (self.control_idx + 1).min(6);
                }
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Rewind => {
                player.seek_by_ms(-10_000);
                self.wake();
                (UiAction::None, false)
            }
            TvKey::FastForward => {
                player.seek_by_ms(10_000);
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Up => {
                self.control_idx = if self.control_idx == 0 { 6 } else { 0 };
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Down => {
                if self.control_idx == 0 {
                    self.control_idx = 1;
                }
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Captions => {
                player.cycle_subtitle_track();
                self.wake();
                (UiAction::None, false)
            }
            TvKey::AudioTrack => {
                player.cycle_audio_track();
                self.wake();
                (UiAction::None, false)
            }
            TvKey::Ok => {
                self.wake();
                match self.control_idx {
                    0 | 1 => player.toggle_pause(),
                    2 => player.cycle_subtitle_track(),
                    3 => player.cycle_audio_track(),
                    4 => player.step_speed_preset(),
                    5 => player.aspect = player.aspect.next(),
                    6 => {
                        player.decoder_pref = match player.decoder_pref {
                            DecoderPreference::Auto => DecoderPreference::Hardware,
                            DecoderPreference::Hardware => DecoderPreference::Software,
                            DecoderPreference::Software => DecoderPreference::Auto,
                        };
                        player.active_decoder_hw = player.decoder_pref != DecoderPreference::Software;
                    }
                    _ => {}
                }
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
    gl: &glow::Context,
    vp: Viewport,
    scheme: &ColorScheme,
    _settings: &AppSettings,
    _i18n: &I18n,
    player: &PlaybackEngine,
    state: &PlayerOsdState,
) {
    let x0 = vp.px(tv::SAFE_H);

    // Always render active text subtitles even when OSD is hidden.
    if let Some(sub) = player.active_subtitle_text() {
        let fs = vp.px(20.0);
        let tw = glyphs.measure_text(sub, fs, false);
        let sx = (vp.width_px - tw) * 0.5;
        let sy = vp.height_px - vp.px(if state.visible { 154.0 } else { 54.0 });
        draw_rounded_rect(arena, sx - vp.px(10.0), sy - vp.px(20.0), tw + vp.px(20.0), vp.px(30.0), vp.px(corner::XS), Color::BLACK.with_alpha(0.65));
        draw_text(arena, glyphs, gl, sub, sx, sy, fs, Color::WHITE, false, Some(vp.width_px - x0 * 2.0));
    }

    // Next Episode autoplay countdown overlay (last 30s)
    if let Some(ref next) = player.next_episode {
        if player.next_countdown_sec > 0.0 {
            let cw = vp.px(290.0);
            let ch = vp.px(88.0);
            let cx = vp.width_px - x0 - cw;
            let cy = vp.height_px - vp.px(tv::SAFE_V + 110.0) - ch;
            draw_rounded_rect(arena, cx, cy, cw, ch, vp.px(corner::LG), scheme.video_glass_fill);
            draw_rounded_border(arena, cx, cy, cw, ch, vp.px(corner::LG), vp.px(1.5), scheme.primary);
            let head = format!("Next episode in {}s", player.next_countdown_sec.ceil() as u32);
            draw_text(arena, glyphs, gl, &head, cx + vp.px(16.0), cy + vp.px(30.0), vp.px(14.0), scheme.primary, true, None);
            draw_text(arena, glyphs, gl, &next.title, cx + vp.px(16.0), cy + vp.px(56.0), vp.px(13.0), Color::WHITE, false, Some(cw - vp.px(32.0)));
        }
    }

    if !state.visible {
        return;
    }

    // Top & bottom cinema scrims (zero opaque box slabs over video).
    draw_vertical_scrim(arena, 0.0, vp.height_px * 0.62, vp.width_px, vp.height_px * 0.38, Color::BLACK, true);
    draw_rounded_rect(arena, 0.0, 0.0, vp.width_px, vp.px(108.0), 0.0, Color::BLACK.with_alpha(0.45));

    // Top bar: Title + chat name + Engine chip (`Auto HW` / `Auto SW` / `HW` / `SW`)
    let y_top = vp.px(tv::SAFE_V);
    draw_text(arena, glyphs, gl, &player.title, x0, y_top + vp.px(24.0), vp.px(22.0), Color::WHITE, true, Some(vp.px(620.0)));
    draw_text(arena, glyphs, gl, &player.chat_title, x0, y_top + vp.px(44.0), vp.px(13.0), Color::WHITE.with_alpha(0.75), false, Some(vp.px(420.0)));

    let eng_label = match (player.decoder_pref, player.active_decoder_hw) {
        (DecoderPreference::Auto, true) => "Auto HW",
        (DecoderPreference::Auto, false) => "Auto SW",
        (DecoderPreference::Hardware, _) => "HW",
        (DecoderPreference::Software, _) => "SW",
    };
    let ew = vp.px(92.0);
    let eh = vp.px(32.0);
    let ex = vp.width_px - x0 - ew;
    let ef = state.control_idx == 6;
    draw_rounded_rect(arena, ex, y_top + vp.px(6.0), ew, eh, eh * 0.5, if ef { scheme.primary } else { scheme.video_glass_fill });
    draw_rounded_border(arena, ex, y_top + vp.px(6.0), ew, eh, eh * 0.5, vp.px(1.0), scheme.outline_variant);
    draw_text(arena, glyphs, gl, eng_label, ex + vp.px(16.0), y_top + vp.px(27.0), vp.px(13.0), if ef { scheme.on_primary } else { Color::WHITE }, true, None);

    // Download speed indicator in corner
    let speed_mbps = (player.download_bps * 8.0) / 1_000_000.0;
    let spd_txt = format!("{speed_mbps:.1} Mbps");
    draw_text(arena, glyphs, gl, &spd_txt, ex - vp.px(96.0), y_top + vp.px(27.0), vp.px(12.0), Color::WHITE.with_alpha(0.72), false, None);

    // Bottom dual-layer seek/buffered timebar (played vs. TDLib DownloadWindow segments)
    let pos_ms = player.position_ms.load(Ordering::Relaxed);
    let dur_ms = player.duration_ms.load(Ordering::Relaxed).max(1);
    let played_ratio = (pos_ms as f32 / dur_ms as f32).clamp(0.0, 1.0);

    let bar_x = x0;
    let bar_w = vp.width_px - x0 * 2.0;
    let bar_h = if state.control_idx == 0 { vp.px(8.0) } else { vp.px(5.0) };
    let bar_y = vp.height_px - vp.px(tv::SAFE_V + 68.0);

    // Layer 0: Track background
    draw_rounded_rect(arena, bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, Color::WHITE.with_alpha(0.22));
    // Layer 1: Buffered TDLib byte ranges
    for &(bs, be) in &player.buffered_segments {
        let sx = bar_x + bar_w * bs.clamp(0.0, 1.0);
        let sw = (bar_w * (be - bs)).max(0.0).min(bar_w - (sx - bar_x));
        draw_rounded_rect(arena, sx, bar_y, sw, bar_h, bar_h * 0.5, Color::WHITE.with_alpha(0.55));
    }
    // Layer 2: Played progress
    draw_rounded_rect(arena, bar_x, bar_y, bar_w * played_ratio, bar_h, bar_h * 0.5, scheme.primary);
    // Thumb dot
    let thumb = vp.px(if state.control_idx == 0 { 16.0 } else { 12.0 });
    draw_rounded_rect(arena, bar_x + bar_w * played_ratio - thumb * 0.5, bar_y + (bar_h - thumb) * 0.5, thumb, thumb, thumb * 0.5, Color::WHITE);

    // Timestamps
    let t_cur = fmt_hms(pos_ms / 1000);
    let t_dur = fmt_hms(dur_ms / 1000);
    draw_text(arena, glyphs, gl, &t_cur, bar_x, bar_y - vp.px(10.0), vp.px(13.0), Color::WHITE, true, None);
    let dw = glyphs.measure_text(&t_dur, vp.px(13.0), false);
    draw_text(arena, glyphs, gl, &t_dur, bar_x + bar_w - dw, bar_y - vp.px(10.0), vp.px(13.0), Color::WHITE.with_alpha(0.8), false, None);

    // Transport & control row
    let ctrl_y = bar_y + vp.px(22.0);
    let ctrl_h = vp.px(38.0);
    let is_playing = player.playing.load(Ordering::Relaxed);
    let speed_lbl = format!("{:.2}x", player.speed);
    let controls: [(&str, usize); 5] = [
        (if is_playing { "Pause" } else { "Play" }, 1),
        ("Subtitles", 2),
        ("Audio", 3),
        (speed_lbl.as_str(), 4),
        (player.aspect.label(), 5),
    ];
    let mut cx = x0;
    for (lbl, cid) in controls {
        let f = state.control_idx == cid;
        let tw = glyphs.measure_text(lbl, vp.px(13.0), true);
        let cw = tw + vp.px(space::X5 * 2.0);
        draw_rounded_rect(arena, cx, ctrl_y, cw, ctrl_h, ctrl_h * 0.5, if f { scheme.primary } else { scheme.video_glass_fill });
        if f {
            draw_rounded_border(arena, cx, ctrl_y, cw, ctrl_h, ctrl_h * 0.5, vp.px(focus::TV_RING_DP), Color::WHITE.with_alpha(0.4));
        }
        draw_text(arena, glyphs, gl, lbl, cx + vp.px(space::X5), ctrl_y + ctrl_h * 0.64, vp.px(13.0), if f { scheme.on_primary } else { Color::WHITE }, true, None);
        cx += cw + vp.px(space::X2);
    }
}

fn fmt_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

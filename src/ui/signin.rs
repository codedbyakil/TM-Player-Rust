//! Screen 1: Sign-In Screen (`LoginScreen.kt` + `QrEnlarged.kt` parity).
//! Native crisp OpenGL quad QR code + phone number / SMS code / 2FA password fallback.

use crate::arena::FrameArena;
use crate::i18n::I18n;
use crate::input::TvKey;
use crate::renderer::{draw_qr_code, draw_rounded_border, draw_rounded_rect, draw_text};
use crate::tdlib::AuthState;
use crate::text::GlyphAtlas;
use crate::theme::{corner, focus, space, tv, Color, ColorScheme, Viewport};
use crate::ui::UiAction;

#[derive(Debug, Default)]
pub struct SignInState {
    pub phone_mode: bool,
    pub input_buf: String,
    pub focus_index: usize, // 0 = mode switch, 1 = submit
}

impl SignInState {
    pub fn handle_key(&mut self, key: TvKey, auth: &AuthState) -> UiAction {
        match key {
            TvKey::Left | TvKey::Up => {
                self.focus_index = self.focus_index.saturating_sub(1);
                UiAction::None
            }
            TvKey::Right | TvKey::Down => {
                self.focus_index = (self.focus_index + 1).min(1);
                UiAction::None
            }
            TvKey::Char(c) if self.phone_mode || matches!(auth, AuthState::WaitCode { .. } | AuthState::WaitPassword { .. }) => {
                if self.input_buf.len() < 64 {
                    self.input_buf.push(c);
                }
                UiAction::None
            }
            TvKey::Back => {
                if !self.input_buf.is_empty() {
                    self.input_buf.pop();
                    UiAction::None
                } else if self.phone_mode {
                    self.phone_mode = false;
                    UiAction::RequestQr
                } else {
                    UiAction::ExitApp
                }
            }
            TvKey::Ok => match auth {
                AuthState::WaitCode { .. } => {
                    let code = std::mem::take(&mut self.input_buf);
                    UiAction::SubmitCode(code)
                }
                AuthState::WaitPassword { .. } => {
                    let pw = std::mem::take(&mut self.input_buf);
                    UiAction::SubmitPassword(pw)
                }
                _ => {
                    if self.focus_index == 0 {
                        self.phone_mode = !self.phone_mode;
                        if !self.phone_mode {
                            UiAction::RequestQr
                        } else {
                            UiAction::None
                        }
                    } else if self.phone_mode {
                        let ph = std::mem::take(&mut self.input_buf);
                        UiAction::SubmitPhone(ph)
                    } else {
                        UiAction::RequestQr
                    }
                }
            },
            _ => UiAction::None,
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
    i18n: &I18n,
    auth: &AuthState,
    state: &SignInState,
) {
    let sx = vp.px(tv::SAFE_H);
    let sy = vp.px(tv::SAFE_V);
    let card_w = vp.width_px - sx * 2.0;
    let card_h = vp.height_px - sy * 2.0;

    draw_rounded_rect(arena, sx, sy, card_w, card_h, vp.px(corner::XL), scheme.surface_low);
    draw_rounded_border(arena, sx, sy, card_w, card_h, vp.px(corner::XL), vp.px(1.0), scheme.outline_variant);

    // Left column: Branding & instructions
    let lx = sx + vp.px(space::X12);
    let ly = sy + vp.px(space::X12);
    draw_text(arena, glyphs, gl, "TMPlayer", lx, ly + vp.px(32.0), vp.px(32.0), scheme.on_surface, true, None);
    let subtitle = i18n.tr(
        "auth.tv_subtitle",
        "Play videos already in your Telegram chats on Android TV",
    );
    draw_text(arena, glyphs, gl, subtitle, lx, ly + vp.px(66.0), vp.px(15.0), scheme.on_surface_variant, false, Some(vp.px(420.0)));

    let step_y = ly + vp.px(120.0);
    if matches!(auth, AuthState::MissingCredentials) {
        draw_rounded_rect(arena, lx, step_y, vp.px(420.0), vp.px(88.0), vp.px(corner::MD), Color::DANGER.with_alpha(0.16));
        draw_rounded_border(arena, lx, step_y, vp.px(420.0), vp.px(88.0), vp.px(corner::MD), vp.px(1.5), Color::DANGER);
        draw_text(arena, glyphs, gl, "Telegram API keys not configured", lx + vp.px(16.0), step_y + vp.px(32.0), vp.px(15.0), scheme.on_surface, true, None);
        draw_text(arena, glyphs, gl, "Set TG_API_ID and TG_API_HASH in local.properties", lx + vp.px(16.0), step_y + vp.px(58.0), vp.px(13.0), scheme.on_surface_variant, false, Some(vp.px(388.0)));
    } else if !state.phone_mode && !matches!(auth, AuthState::WaitCode { .. } | AuthState::WaitPassword { .. }) {
        draw_text(arena, glyphs, gl, "1. Open Telegram on your phone", lx, step_y + vp.px(20.0), vp.px(15.0), scheme.on_surface, false, None);
        draw_text(arena, glyphs, gl, "2. Go to Settings > Devices > Link Desktop Device", lx, step_y + vp.px(50.0), vp.px(15.0), scheme.on_surface, false, None);
        draw_text(arena, glyphs, gl, "3. Point your camera at the QR code", lx, step_y + vp.px(80.0), vp.px(15.0), scheme.on_surface, false, None);
    } else {
        let prompt = match auth {
            AuthState::WaitCode { phone } => format!("Enter code sent to {phone}:"),
            AuthState::WaitPassword { hint } => {
                if hint.is_empty() {
                    "Enter your 2FA password:".to_string()
                } else {
                    format!("2FA password (hint: {hint}):")
                }
            }
            _ => "Enter phone number (+country code):".to_string(),
        };
        draw_text(arena, glyphs, gl, &prompt, lx, step_y + vp.px(20.0), vp.px(15.0), scheme.on_surface, true, None);
        let fy = step_y + vp.px(36.0);
        draw_rounded_rect(arena, lx, fy, vp.px(360.0), vp.px(46.0), vp.px(corner::MD), scheme.surface_high);
        draw_rounded_border(arena, lx, fy, vp.px(360.0), vp.px(46.0), vp.px(corner::MD), vp.px(focus::TV_RING_DP), scheme.primary);
        let shown = if matches!(auth, AuthState::WaitPassword { .. }) {
            "•".repeat(state.input_buf.len())
        } else {
            state.input_buf.clone()
        };
        draw_text(arena, glyphs, gl, &shown, lx + vp.px(14.0), fy + vp.px(29.0), vp.px(16.0), scheme.on_surface, false, Some(vp.px(332.0)));
    }

    // Mode switch & action pills
    let by = sy + card_h - vp.px(space::X12 + tv::COMPACT_PILL_H);
    let btn_w = vp.px(188.0);
    let btn_h = vp.px(tv::COMPACT_PILL_H);
    let toggle_label = if state.phone_mode { "Use QR code" } else { "Sign in with phone" };
    let b0_bg = if state.focus_index == 0 { scheme.primary } else { scheme.surface_high };
    let b0_fg = if state.focus_index == 0 { scheme.on_primary } else { scheme.on_surface };
    draw_rounded_rect(arena, lx, by, btn_w, btn_h, btn_h * 0.5, b0_bg);
    draw_text(arena, glyphs, gl, toggle_label, lx + vp.px(20.0), by + btn_h * 0.63, vp.px(14.0), b0_fg, true, None);

    let act_x = lx + btn_w + vp.px(space::X3);
    let act_label = if state.phone_mode { "Continue" } else { "Refresh QR" };
    let b1_bg = if state.focus_index == 1 { scheme.primary } else { scheme.surface_high };
    let b1_fg = if state.focus_index == 1 { scheme.on_primary } else { scheme.on_surface };
    draw_rounded_rect(arena, act_x, by, vp.px(140.0), btn_h, btn_h * 0.5, b1_bg);
    draw_text(arena, glyphs, gl, act_label, act_x + vp.px(24.0), by + btn_h * 0.63, vp.px(14.0), b1_fg, true, None);

    // Right column: Crisp native OpenGL quad QR code
    let qr_size = vp.px(268.0);
    let qr_x = sx + card_w - vp.px(space::X12) - qr_size;
    let qr_y = sy + (card_h - qr_size) * 0.5;
    let qr_payload = match auth {
        AuthState::WaitQrCode(link) if !link.is_empty() => link.as_str(),
        _ => "https://tmplayer.org/login",
    };
    draw_qr_code(arena, qr_payload, qr_x, qr_y, qr_size, vp.px(corner::LG));
}

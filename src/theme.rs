//! Exact TMPlayer TV design tokens ported from `:ui/src/shared/kotlin/com/tmplayer/ui/theme/`:
//! `Palette.kt`, `Tokens.kt`, `FocusStyle.kt`, `Motion.kt`, `Surfaces.kt`, `Scrims.kt`, `TileHues.kt`.

use crate::config::{AccentId, EffectsLevel};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn hex(argb: u32) -> Self {
        Self {
            a: ((argb >> 24) & 0xFF) as f32 / 255.0,
            r: ((argb >> 16) & 0xFF) as f32 / 255.0,
            g: ((argb >> 8) & 0xFF) as f32 / 255.0,
            b: (argb & 0xFF) as f32 / 255.0,
        }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub const BLACK: Color = Color::hex(0xFF000000);
    pub const WHITE: Color = Color::hex(0xFFFFFFFF);
    pub const TRANSPARENT: Color = Color::hex(0x00000000);

    // Status colors from Palette.kt
    pub const CAUTION: Color = Color::hex(0xFFF5A524);
    pub const SUCCESS: Color = Color::hex(0xFF3DD68C);
    pub const DANGER: Color = Color::hex(0xFFE5484D);
}

#[derive(Debug, Clone, Copy)]
pub struct ColorScheme {
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub background: Color,
    pub on_background: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub surface_lowest: Color,
    pub surface_low: Color,
    pub surface_container: Color,
    pub surface_high: Color,
    pub surface_highest: Color,
    pub surface_bright: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub scrim: Color,
    pub error: Color,
    pub on_error: Color,
    /// Video glass fill (TmSchemes.Dark.surfaceContainerLow at Frost::FILL_ALPHA = 0.86)
    pub video_glass_fill: Color,
}

impl ColorScheme {
    /// Exact `TmSchemes.Dark` from `Palette.kt`.
    pub const DARK: Self = Self {
        primary: Color::hex(0xFF79D0F5),
        on_primary: Color::hex(0xFF003546),
        primary_container: Color::hex(0xFF004D64),
        on_primary_container: Color::hex(0xFFBEE9FF),
        secondary: Color::hex(0xFFB4CAD6),
        on_secondary: Color::hex(0xFF1F333C),
        secondary_container: Color::hex(0xFF354A53),
        on_secondary_container: Color::hex(0xFFD0E6F2),
        tertiary: Color::hex(0xFFC6C2EA),
        on_tertiary: Color::hex(0xFF2F2D4D),
        background: Color::hex(0xFF0C0E10),
        on_background: Color::hex(0xFFF2F4F5),
        surface: Color::hex(0xFF0C0E10),
        on_surface: Color::hex(0xFFF2F4F5),
        on_surface_variant: Color::hex(0xFFAEB5BB),
        surface_lowest: Color::hex(0xFF08090A),
        surface_low: Color::hex(0xFF15181B),
        surface_container: Color::hex(0xFF1A1D20),
        surface_high: Color::hex(0xFF23272A),
        surface_highest: Color::hex(0xFF2D3134),
        surface_bright: Color::hex(0xFF33373A),
        outline: Color::hex(0xFF8A9297),
        outline_variant: Color::hex(0xFF2E3337),
        scrim: Color::hex(0xFF000000),
        error: Color::hex(0xFFFFB4AB),
        on_error: Color::hex(0xFF690005),
        video_glass_fill: Color::hex(0xDB15181B),
    };

    /// Exact `TmSchemes.Black` (OLED Pure black) from `Palette.kt`.
    pub const BLACK: Self = Self {
        background: Color::BLACK,
        surface: Color::BLACK,
        surface_lowest: Color::BLACK,
        surface_low: Color::hex(0xFF0B0C0D),
        surface_container: Color::hex(0xFF111315),
        surface_high: Color::hex(0xFF1A1D1F),
        surface_highest: Color::hex(0xFF23272A),
        surface_bright: Color::hex(0xFF2B2F32),
        outline_variant: Color::hex(0xFF26292C),
        ..Self::DARK
    };

    pub fn of(pure_black: bool, accent: AccentId) -> Self {
        let mut s = if pure_black { Self::BLACK } else { Self::DARK };
        let (p, on_p, pc, on_pc, sec, sc, on_sc, ter) = match accent {
            AccentId::Telegram => return s,
            AccentId::Red => (
                0xFFE50914, 0xFFFFFFFF, 0xFF8C1D18, 0xFFFFDAD5,
                0xFFE1BFB7, 0xFF5C403A, 0xFFFEDBD3, 0xFFD2C79A,
            ),
            AccentId::Orange => (
                0xFFFFB68D, 0xFF532200, 0xFF783100, 0xFFFFDBC9,
                0xFFDEC1B1, 0xFF594235, 0xFFFBDDCD, 0xFFC3CB9E,
            ),
            AccentId::Amber => (
                0xFFF0BF5E, 0xFF402D00, 0xFF5C4300, 0xFFFFDEA8,
                0xFFD4C4AD, 0xFF514531, 0xFFF1E0C8, 0xFFACD0AB,
            ),
            AccentId::Emerald => (
                0xFF65DCA8, 0xFF003824, 0xFF005236, 0xFF82F9C3,
                0xFFAFCDBE, 0xFF324C3F, 0xFFCBEAD9, 0xFF89D1E3,
            ),
            AccentId::Teal => (
                0xFF59DBC8, 0xFF003731, 0xFF005048, 0xFF78F7E4,
                0xFFA8CEC7, 0xFF2B4D47, 0xFFC4EAE3, 0xFF94CEED,
            ),
            AccentId::Violet => (
                0xFFD6BAFF, 0xFF351D78, 0xFF513492, 0xFFEBDCFF,
                0xFFCDC2DB, 0xFF4C4358, 0xFFE9DEF8, 0xFFF4B6C2,
            ),
            AccentId::Pink => (
                0xFFFFB0CF, 0xFF640039, 0xFF8D0053, 0xFFFFD8E6,
                0xFFDFBECA, 0xFF5B3F4A, 0xFFFCDAE6, 0xFFEDBCA3,
            ),
            AccentId::Monochrome => (
                0xFFE4E4E4, 0xFF1A1A1A, 0xFF474747, 0xFFF0F0F0,
                0xFFC6C6C6, 0xFF3D3D3D, 0xFFE2E2E2, 0xFFBDBDBD,
            ),
        };
        s.primary = Color::hex(p);
        s.on_primary = Color::hex(on_p);
        s.primary_container = Color::hex(pc);
        s.on_primary_container = Color::hex(on_pc);
        s.secondary = Color::hex(sec);
        s.secondary_container = Color::hex(sc);
        s.on_secondary_container = Color::hex(on_sc);
        s.tertiary = Color::hex(ter);
        s
    }
}

/// Exact 12 `TileHue` fills from `TileHues.kt` for Settings rows & storage breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileHue {
    Blue,
    Sky,
    Cyan,
    Teal,
    Green,
    Amber,
    Orange,
    Red,
    Pink,
    Violet,
    Indigo,
    Slate,
}

impl TileHue {
    pub const fn fill(self) -> Color {
        match self {
            TileHue::Blue => Color::hex(0xFF1A72E8),
            TileHue::Sky => Color::hex(0xFF1D7EAD),
            TileHue::Cyan => Color::hex(0xFF1E8192),
            TileHue::Teal => Color::hex(0xFF1E847A),
            TileHue::Green => Color::hex(0xFF23891A),
            TileHue::Amber => Color::hex(0xFFA26A1B),
            TileHue::Orange => Color::hex(0xFFBD5A1B),
            TileHue::Red => Color::hex(0xFFE42628),
            TileHue::Pink => Color::hex(0xFFD33490),
            TileHue::Violet => Color::hex(0xFF9550EC),
            TileHue::Indigo => Color::hex(0xFF6566EC),
            TileHue::Slate => Color::hex(0xFF6A7888),
        }
    }
}

/// Reference TV logical viewport: Android TV 960 x 540 dp (scales cleanly to 720p, 1080p, 4K).
pub const TV_REF_WIDTH_DP: f32 = 960.0;
pub const TV_REF_HEIGHT_DP: f32 = 540.0;

/// TV overscan margins & pill sizes (`Palette.kt` `Tv` object).
pub mod tv {
    pub const SAFE_H: f32 = 48.0;
    pub const SAFE_V: f32 = 27.0;
    pub const FOCUS_CLEARANCE: f32 = 8.0;
    pub const COMPACT_PILL_H: f32 = 40.0;
    pub const BAR_ROW_H: f32 = 48.0;
    pub const BAR_GAP: f32 = 12.0;
    pub const BAR_TOTAL_H: f32 = SAFE_V + BAR_ROW_H + BAR_GAP;
}

/// Exact spacing grid (`Tokens.kt` `Space` object).
pub mod space {
    pub const X1: f32 = 4.0;
    pub const X2: f32 = 8.0;
    pub const X3: f32 = 12.0;
    pub const X4: f32 = 16.0;
    pub const X5: f32 = 20.0;
    pub const X6: f32 = 24.0;
    pub const X8: f32 = 32.0;
    pub const X10: f32 = 40.0;
    pub const X12: f32 = 48.0;
}

/// Exact corner radius scale (`Palette.kt` `Corner` object).
pub mod corner {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 28.0;
}

/// Exact card sizes (`Tokens.kt` `CardSize` object).
pub mod card {
    pub const POSTER_W: f32 = 126.0;
    pub const POSTER_ASPECT: f32 = 1.5; // 2:3 -> 126 x 189 dp
    pub const WIDE_TV_W: f32 = 176.0;
    pub const WIDE_ASPECT: f32 = 16.0 / 9.0;
    pub const CONTINUE_TV_W: f32 = 208.0;
    pub const CAPTION_GAP_TV: f32 = 10.0;
    pub const CAPTION_LINE_GAP: f32 = 2.0;
}

/// Exact TV focus metrics (`FocusStyle.kt`).
pub mod focus {
    pub const TV_RING_DP: f32 = 2.0;
    pub const TV_EDGE_DP: f32 = 2.0;
    pub const TV_SCALE: f32 = 1.04;
    pub const TV_HC_RING_DP: f32 = 3.0;
    pub const TV_HC_OUTER_DP: f32 = 1.0;
    pub const TV_HC_INNER_DP: f32 = 1.0;
    pub const TILE_GROW: f32 = 1.08;
    pub const BUTTON_PRESS_SCALE: f32 = 0.98;
}

/// Exact motion durations & easing (`Motion.kt`).
pub mod motion {
    pub const QUICK_S: f32 = 0.100;
    pub const SHORT_S: f32 = 0.160;
    pub const MEDIUM_S: f32 = 0.220;
    pub const LONG_S: f32 = 0.300;
    pub const FOCUS_IN_S: f32 = 0.120;
    pub const FOCUS_OUT_S: f32 = 0.080;
    pub const HERO_ADVANCE_S: f32 = 7.0;
    pub const FLOATING_SCRIM_ALPHA: f32 = 0.60;
    pub const HERO_TOP_CAP: f32 = 0.45;
}

/// Smoothly advances `current` toward `target` using frame-rate-independent dt interpolation
/// matching TMPlayer's `Motion` timings (120ms in, 80ms out, instant when Effects::Off).
#[inline]
pub fn step_focus(current: f32, focused: bool, dt: f32, effects: EffectsLevel) -> f32 {
    let target = if focused { 1.0 } else { 0.0 };
    if effects == EffectsLevel::Off || (current - target).abs() < 0.001 {
        return target;
    }
    let dur = if focused { motion::FOCUS_IN_S } else { motion::FOCUS_OUT_S };
    let rate = 4.6 / dur; // reaches ~99% within dur
    let alpha = 1.0 - (-rate * dt.clamp(0.0, 0.05)).exp();
    current + (target - current) * alpha
}

/// Evaluates `Motion.Settle`: cubic-bezier(0.24, 0.18, 0.16, 0.95) approximation.
#[inline]
pub fn ease_settle(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let inv = 1.0 - x;
    1.0 - inv * inv * inv * (1.0 - 0.18 * x)
}

/// Computes dynamic dp-to-px scale from physical `ANativeWindow` dimensions.
/// 720p -> 1.333px/dp, 1080p -> 2.0px/dp, 4K -> 4.0px/dp.
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub width_px: f32,
    pub height_px: f32,
    pub dp_scale: f32,
    pub width_dp: f32,
    pub height_dp: f32,
}

impl Viewport {
    pub fn new(width_px: u32, height_px: u32) -> Self {
        let w = (width_px.max(1)) as f32;
        let h = (height_px.max(1)) as f32;
        let scale = (w / TV_REF_WIDTH_DP).min(h / TV_REF_HEIGHT_DP).max(0.5);
        Self {
            width_px: w,
            height_px: h,
            dp_scale: scale,
            width_dp: w / scale,
            height_dp: h / scale,
        }
    }

    #[inline]
    pub fn px(&self, dp: f32) -> f32 {
        dp * self.dp_scale
    }
}

/// Monotone cubic foot scrim anchors from `Scrims.kt` (`SoftFootCurve`).
pub const SOFT_FOOT_STOPS: [(f32, f32); 8] = [
    (0.00, 0.00),
    (0.20, 0.10),
    (0.38, 0.30),
    (0.52, 0.52),
    (0.66, 0.72),
    (0.78, 0.86),
    (0.90, 0.95),
    (1.00, 1.00),
];

/// Monotone cubic progress-card foot scrim from `Scrims.kt` (`ProgressFootCurve`).
pub const PROGRESS_FOOT_STOPS: [(f32, f32); 4] = [
    (0.00, 0.00),
    (0.45, 0.00),
    (0.75, 0.14),
    (1.00, 0.50),
];

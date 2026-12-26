//! `fontdue` glyph atlas rasterizer supporting all 22 TMPlayer languages.
//! Loads bundled `Manrope` + `NotoSansMalayalam` assets and lazily falls back to
//! `/system/fonts/` on Android TV for CJK, Arabic, Persian, Cyrillic, Devanagari, and Bengali.

use fontdue::{Font, FontSettings};
use glow::HasContext;
use std::collections::HashMap;
use std::fs;

pub const GLYPH_ATLAS_SIZE: i32 = 1024;

#[derive(Debug, Clone, Copy)]
pub struct CachedGlyph {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub xmin: i32,
    pub ymin: i32,
    pub width: usize,
    pub height: usize,
    pub advance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    ch: char,
    px_size_x10: u16,
    bold: bool,
}

pub struct GlyphAtlas {
    pub texture_id: glow::Texture,
    primary_regular: Option<Font>,
    primary_bold: Option<Font>,
    fallback_fonts: Vec<Font>,
    cache: HashMap<GlyphKey, CachedGlyph>,
    cursor_x: i32,
    cursor_y: i32,
    row_h: i32,
}

impl GlyphAtlas {
    pub unsafe fn new(
        gl: &glow::Context,
        regular_bytes: &[u8],
        bold_bytes: &[u8],
        malayalam_bytes: Option<&[u8]>,
    ) -> Result<Self, String> {
        let texture_id = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture_id));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::ALPHA as i32,
            GLYPH_ATLAS_SIZE,
            GLYPH_ATLAS_SIZE,
            0,
            glow::ALPHA,
            glow::UNSIGNED_BYTE,
            None,
        );

        let primary_regular = Font::from_bytes(regular_bytes, FontSettings::default()).ok();
        let primary_bold = Font::from_bytes(bold_bytes, FontSettings::default()).ok();
        let mut fallback_fonts = Vec::with_capacity(6);
        if let Some(mb) = malayalam_bytes {
            if let Ok(f) = Font::from_bytes(mb, FontSettings::default()) {
                fallback_fonts.push(f);
            }
        }
        // System script fallbacks for Arabic, Persian, Hindi, Bengali, CJK (all 22 languages).
        for sys_path in [
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/NotoNaskhArabic-Regular.ttf",
            "/system/fonts/NotoSansDevanagari-Regular.ttf",
            "/system/fonts/NotoSansBengali-Regular.ttf",
            "/system/fonts/NotoSansCJK-Regular.ttc",
        ] {
            if let Ok(bytes) = fs::read(sys_path) {
                if let Ok(f) = Font::from_bytes(bytes, FontSettings::default()) {
                    fallback_fonts.push(f);
                }
            }
        }

        Ok(Self {
            texture_id,
            primary_regular,
            primary_bold,
            fallback_fonts,
            cache: HashMap::with_capacity(512),
            cursor_x: 1,
            cursor_y: 1,
            row_h: 0,
        })
    }

    pub unsafe fn glyph_or_rasterize(
        &mut self,
        gl: &glow::Context,
        ch: char,
        px_size: f32,
        bold: bool,
    ) -> Option<CachedGlyph> {
        let clamped_px = px_size.clamp(8.0, 96.0);
        let key = GlyphKey {
            ch,
            px_size_x10: (clamped_px * 10.0) as u16,
            bold,
        };
        if let Some(&g) = self.cache.get(&key) {
            return Some(g);
        }

        let font = self.pick_font(ch, bold)?;
        let (metrics, bitmap) = font.rasterize(ch, clamped_px);
        let w = metrics.width as i32;
        let h = metrics.height as i32;

        if w > 0 && h > 0 {
            if self.cursor_x + w + 2 >= GLYPH_ATLAS_SIZE {
                self.cursor_x = 1;
                self.cursor_y += self.row_h + 2;
                self.row_h = 0;
            }
            if self.cursor_y + h + 2 >= GLYPH_ATLAS_SIZE {
                // Full atlas: reset cursor and cache (rare; avoids unbounded VRAM growth).
                self.cache.clear();
                self.cursor_x = 1;
                self.cursor_y = 1;
                self.row_h = 0;
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_id));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                self.cursor_x,
                self.cursor_y,
                w,
                h,
                glow::ALPHA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(&bitmap),
            );
        }

        let inv = 1.0 / GLYPH_ATLAS_SIZE as f32;
        let entry = CachedGlyph {
            u0: self.cursor_x as f32 * inv,
            v0: self.cursor_y as f32 * inv,
            u1: (self.cursor_x + w) as f32 * inv,
            v1: (self.cursor_y + h) as f32 * inv,
            xmin: metrics.xmin,
            ymin: metrics.ymin,
            width: metrics.width,
            height: metrics.height,
            advance: metrics.advance_width,
        };
        if w > 0 && h > 0 {
            self.cursor_x += w + 2;
            self.row_h = self.row_h.max(h);
        }
        self.cache.insert(key, entry);
        Some(entry)
    }

    fn pick_font(&self, ch: char, bold: bool) -> Option<&Font> {
        let primary = if bold {
            self.primary_bold.as_ref().or(self.primary_regular.as_ref())
        } else {
            self.primary_regular.as_ref()
        };
        if let Some(p) = primary {
            if p.lookup_glyph_index(ch) != 0 {
                return Some(p);
            }
        }
        for f in &self.fallback_fonts {
            if f.lookup_glyph_index(ch) != 0 {
                return Some(f);
            }
        }
        primary
    }

    pub fn measure_text(&self, text: &str, px_size: f32, bold: bool) -> f32 {
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(f) = self.pick_font(ch, bold) {
                width += f.metrics(ch, px_size).advance_width;
            }
        }
        width
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        gl.delete_texture(self.texture_id);
        self.cache.clear();
    }
}

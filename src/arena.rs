//! Fixed-capacity pre-allocated memory arenas for the 60-120fps render & input loop.
//!
//! Guarantees ZERO heap allocations (`Vec::push`, `String::from`, `Box::new`) inside
//! frame submission or D-pad event dispatch on 512MB RAM Android TV boxes.

/// Maximum batched quads per frame (UI cards, badges, glyphs, QR modules, scrim slices).
pub const MAX_QUADS: usize = 8192;
pub const MAX_VERTICES: usize = MAX_QUADS * 4;
pub const MAX_INDICES: usize = MAX_QUADS * 6;
/// Fixed scratch UTF-8 byte buffer for dynamic text labels formatted per frame.
pub const TEXT_SCRATCH_BYTES: usize = 16 * 1024;
/// Fixed max focusable rects tracked per frame for D-pad navigation hit-testing.
pub const MAX_FOCUS_SLOTS: usize = 256;

/// Packed vertex for our batched OpenGL ES 2.0 SDF/textured UI shader.
/// Size: 48 bytes/vertex (192 bytes/quad).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct UiVertex {
    /// Position in screen pixels (origin top-left).
    pub pos: [f32; 2],
    /// Texture coordinates (0..1) or local quad coords (-1..1) for SDF modes.
    pub uv: [f32; 2],
    /// Straight RGBA tint color.
    pub color: [f32; 4],
    /// Mode flags:
    /// `0.0` = solid / SDF rounded rect (`extra` = [half_w, half_h, radius, stroke_px])
    /// `1.0` = textured RGBA poster/image quad
    /// `2.0` = single-channel alpha glyph quad (`fontdue` atlas)
    /// `3.0` = rounded textured quad (`extra` = [half_w, half_h, radius, 0])
    pub mode: f32,
    pub _pad: f32,
    /// Local pixel offset from rect center for analytical rounded-corner SDF.
    pub local: [f32; 2],
    /// Shape params: `[half_w, half_h, radius, stroke_width]`.
    pub extra: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct DrawBatch {
    pub texture_id: u32,
    pub index_offset: u32,
    pub index_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct FocusRect {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Pre-allocated once at startup. Every frame simply resets counters to 0.
pub struct FrameArena {
    pub vertices: Box<[UiVertex]>,
    pub indices: Box<[u16]>,
    pub batches: Box<[DrawBatch]>,
    pub focus_rects: Box<[FocusRect]>,
    pub text_scratch: Box<[u8]>,

    pub vertex_len: usize,
    pub index_len: usize,
    pub batch_len: usize,
    pub focus_len: usize,
    pub text_len: usize,
}

impl FrameArena {
    pub fn new() -> Self {
        let mut indices = vec![0u16; MAX_INDICES].into_boxed_slice();
        // Pre-populate quad triangle topology once (0,1,2, 2,3,0) for all MAX_QUADS.
        // Every draw batch indexes up to 16384 vertices cleanly using u16 indices.
        for q in 0..MAX_QUADS {
            let v_base = ((q * 4) % 65536) as u16;
            let i_base = q * 6;
            indices[i_base] = v_base;
            indices[i_base + 1] = v_base + 1;
            indices[i_base + 2] = v_base + 2;
            indices[i_base + 3] = v_base + 2;
            indices[i_base + 4] = v_base + 3;
            indices[i_base + 5] = v_base;
        }

        Self {
            vertices: vec![UiVertex::default(); MAX_VERTICES].into_boxed_slice(),
            indices,
            batches: vec![
                DrawBatch {
                    texture_id: 0,
                    index_offset: 0,
                    index_count: 0,
                };
                1024
            ]
            .into_boxed_slice(),
            focus_rects: vec![
                FocusRect {
                    id: 0,
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                };
                MAX_FOCUS_SLOTS
            ]
            .into_boxed_slice(),
            text_scratch: vec![0u8; TEXT_SCRATCH_BYTES].into_boxed_slice(),
            vertex_len: 0,
            index_len: 0,
            batch_len: 0,
            focus_len: 0,
            text_len: 0,
        }
    }

    /// Reset all frame cursors in O(1) with zero deallocation or allocation.
    #[inline]
    pub fn reset(&mut self) {
        self.vertex_len = 0;
        self.index_len = 0;
        self.batch_len = 0;
        self.focus_len = 0;
        self.text_len = 0;
    }

    #[inline]
    pub fn push_quad(&mut self, texture_id: u32, verts: [UiVertex; 4]) -> bool {
        if self.vertex_len + 4 > MAX_VERTICES || self.index_len + 6 > MAX_INDICES {
            return false;
        }
        // Keep u16 indices safe per-batch by restarting only if batch texture differs
        // or starting a new batch when vertex count nears 65536 (MAX_QUADS=8192 -> 32768 max).
        let need_new_batch = self.batch_len == 0
            || self.batches[self.batch_len - 1].texture_id != texture_id;
        if need_new_batch {
            if self.batch_len >= self.batches.len() {
                return false;
            }
            self.batches[self.batch_len] = DrawBatch {
                texture_id,
                index_offset: self.index_len as u32,
                index_count: 6,
            };
            self.batch_len += 1;
        } else {
            self.batches[self.batch_len - 1].index_count += 6;
        }

        let v0 = self.vertex_len;
        self.vertices[v0] = verts[0];
        self.vertices[v0 + 1] = verts[1];
        self.vertices[v0 + 2] = verts[2];
        self.vertices[v0 + 3] = verts[3];
        self.vertex_len += 4;
        self.index_len += 6;
        true
    }

    #[inline]
    pub fn push_focus_rect(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32) {
        if self.focus_len < MAX_FOCUS_SLOTS {
            self.focus_rects[self.focus_len] = FocusRect { id, x, y, w, h };
            self.focus_len += 1;
        }
    }

    /// Formats a temporary string inside the fixed scratch buffer without allocating.
    #[inline]
    pub fn fmt_str<'a>(&'a mut self, args: core::fmt::Arguments<'_>) -> &'a str {
        let start = self.text_len;
        let rem = &mut self.text_scratch[start..];
        let mut writer = SliceWriter { buf: rem, pos: 0 };
        let _ = core::fmt::Write::write_fmt(&mut writer, args);
        let written = writer.pos;
        self.text_len = start + written;
        core::str::from_utf8(&self.text_scratch[start..start + written]).unwrap_or("")
    }

    /// Approximate static arena footprint in bytes (~1.8 MB total).
    pub fn byte_size(&self) -> usize {
        core::mem::size_of_val(&*self.vertices)
            + core::mem::size_of_val(&*self.indices)
            + core::mem::size_of_val(&*self.batches)
            + core::mem::size_of_val(&*self.focus_rects)
            + core::mem::size_of_val(&*self.text_scratch)
    }
}

struct SliceWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl core::fmt::Write for SliceWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.pos);
        let n = bytes.len().min(avail);
        // Ensure we don't split a UTF-8 codepoint.
        let mut end = n;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        self.buf[self.pos..self.pos + end].copy_from_slice(&bytes[..end]);
        self.pos += end;
        Ok(())
    }
}

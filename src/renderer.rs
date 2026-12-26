//! Batched OpenGL ES 2.0 SDF + textured UI renderer (`glow`).
//! Renders rounded rectangles, analytical focus borders, scrim gradients, textured posters,
//! native QR matrices, dual-layer progress timebars, and `fontdue` glyphs in minimal draw calls.

use crate::arena::{FrameArena, UiVertex, MAX_INDICES, MAX_VERTICES};
use crate::atlas::AtlasUv;
use crate::text::GlyphAtlas;
use crate::theme::{Color, Viewport, PROGRESS_FOOT_STOPS, SOFT_FOOT_STOPS};
use glow::HasContext;
use qrcode::QrCode;

const VERT_SRC: &str = r#"
#version 100
precision mediump float;
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec4 a_color;
attribute float a_mode;
attribute vec2 a_local;
attribute vec4 a_extra;

uniform vec2 u_viewport;

varying vec2 v_uv;
varying vec4 v_color;
varying float v_mode;
varying vec2 v_local;
varying vec4 v_extra;

void main() {
    vec2 ndc = (a_pos / u_viewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color;
    v_mode = a_mode;
    v_local = a_local;
    v_extra = a_extra;
}
"#;

const FRAG_SRC: &str = r#"
#version 100
precision mediump float;
uniform sampler2D u_tex;

varying vec2 v_uv;
varying vec4 v_color;
varying float v_mode;
varying vec2 v_local;
varying vec4 v_extra;

float rounded_box_sdf(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    if (v_mode < 0.5) {
        // Mode 0: Solid / SDF rounded rect or stroked focus ring
        float d = rounded_box_sdf(v_local, v_extra.xy, v_extra.z);
        float stroke = v_extra.w;
        float alpha = 1.0;
        if (stroke > 0.0) {
            float inner = abs(d + stroke * 0.5) - stroke * 0.5;
            alpha = 1.0 - smoothstep(-0.75, 0.75, inner);
        } else {
            alpha = 1.0 - smoothstep(-0.75, 0.75, d);
        }
        if (alpha <= 0.002) discard;
        gl_FragColor = vec4(v_color.rgb, v_color.a * alpha);
    } else if (v_mode < 1.5) {
        // Mode 1: Plain textured RGBA quad
        gl_FragColor = texture2D(u_tex, v_uv) * v_color;
    } else if (v_mode < 2.5) {
        // Mode 2: Single-channel alpha glyph from fontdue atlas
        float a = texture2D(u_tex, v_uv).a;
        if (a <= 0.004) discard;
        gl_FragColor = vec4(v_color.rgb, v_color.a * a);
    } else {
        // Mode 3: Rounded-corner textured poster/card quad
        float d = rounded_box_sdf(v_local, v_extra.xy, v_extra.z);
        float mask = 1.0 - smoothstep(-0.75, 0.75, d);
        if (mask <= 0.002) discard;
        vec4 texel = texture2D(u_tex, v_uv);
        gl_FragColor = vec4(texel.rgb * v_color.rgb, texel.a * v_color.a * mask);
    }
}
"#;

pub struct GlRenderer {
    program: glow::Program,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    u_viewport: glow::UniformLocation,
    u_tex: glow::UniformLocation,
    white_tex: glow::Texture,
}

impl GlRenderer {
    pub unsafe fn new(gl: &glow::Context, arena: &FrameArena) -> Result<Self, String> {
        let program = compile_program(gl, VERT_SRC, FRAG_SRC)?;
        let u_viewport = gl.get_uniform_location(program, "u_viewport").ok_or("missing u_viewport")?;
        let u_tex = gl.get_uniform_location(program, "u_tex").ok_or("missing u_tex")?;

        let vbo = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_size(
            glow::ARRAY_BUFFER,
            (MAX_VERTICES * core::mem::size_of::<UiVertex>()) as i32,
            glow::STREAM_DRAW,
        );

        let ebo = gl.create_buffer()?;
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
        let idx_bytes = core::slice::from_raw_parts(
            arena.indices.as_ptr() as *const u8,
            MAX_INDICES * core::mem::size_of::<u16>(),
        );
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, idx_bytes, glow::STATIC_DRAW);

        let white_tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(white_tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            1,
            1,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            Some(&[255, 255, 255, 255]),
        );

        Ok(Self {
            program,
            vbo,
            ebo,
            u_viewport,
            u_tex,
            white_tex,
        })
    }

    pub unsafe fn flush(&self, gl: &glow::Context, arena: &FrameArena, vp: Viewport, clear: Color) {
        gl.viewport(0, 0, vp.width_px as i32, vp.height_px as i32);
        gl.clear_color(clear.r, clear.g, clear.b, clear.a);
        gl.clear(glow::COLOR_BUFFER_BIT);

        gl.enable(glow::BLEND);
        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
        gl.use_program(Some(self.program));
        gl.uniform_2_f32(Some(&self.u_viewport), vp.width_px, vp.height_px);
        gl.active_texture(glow::TEXTURE0);
        gl.uniform_1_i32(Some(&self.u_tex), 0);

        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
        let v_bytes = core::slice::from_raw_parts(
            arena.vertices.as_ptr() as *const u8,
            arena.vertex_len * core::mem::size_of::<UiVertex>(),
        );
        gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, v_bytes);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ebo));

        let stride = core::mem::size_of::<UiVertex>() as i32;
        enable_attrib(gl, self.program, "a_pos", 2, stride, 0);
        enable_attrib(gl, self.program, "a_uv", 2, stride, 8);
        enable_attrib(gl, self.program, "a_color", 4, stride, 16);
        enable_attrib(gl, self.program, "a_mode", 1, stride, 32);
        enable_attrib(gl, self.program, "a_local", 2, stride, 40);
        enable_attrib(gl, self.program, "a_extra", 4, stride, 48);

        for i in 0..arena.batch_len {
            let b = arena.batches[i];
            let tex = if b.texture_id == 0 {
                self.white_tex
            } else {
                glow::NativeTexture(core::num::NonZeroU32::new_unchecked(b.texture_id))
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.draw_elements(
                glow::TRIANGLES,
                b.index_count as i32,
                glow::UNSIGNED_SHORT,
                (b.index_offset as usize * 2) as i32,
            );
        }
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        gl.delete_texture(self.white_tex);
        gl.delete_buffer(self.ebo);
        gl.delete_buffer(self.vbo);
        gl.delete_program(self.program);
    }
}

/// Draw rounded solid rectangle directly into `FrameArena` (zero heap allocations).
#[inline]
pub fn draw_rounded_rect(
    arena: &mut FrameArena,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Color,
) {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let r = radius.min(hw).min(hh).max(0.0);
    let c = color.to_array();
    let ex = [hw, hh, r, 0.0];
    arena.push_quad(
        0,
        [
            UiVertex { pos: [x, y], uv: [0.0, 0.0], color: c, mode: 0.0, _pad: 0.0, local: [-hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y], uv: [1.0, 0.0], color: c, mode: 0.0, _pad: 0.0, local: [hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y + h], uv: [1.0, 1.0], color: c, mode: 0.0, _pad: 0.0, local: [hw, hh], extra: ex },
            UiVertex { pos: [x, y + h], uv: [0.0, 1.0], color: c, mode: 0.0, _pad: 0.0, local: [-hw, hh], extra: ex },
        ],
    );
}

/// Draw analytical rounded-rect border stroke (e.g. TMPlayer's 2dp TV focus ring).
#[inline]
pub fn draw_rounded_border(
    arena: &mut FrameArena,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    stroke: f32,
    color: Color,
) {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let r = radius.min(hw).min(hh).max(0.0);
    let c = color.to_array();
    let ex = [hw, hh, r, stroke];
    arena.push_quad(
        0,
        [
            UiVertex { pos: [x, y], uv: [0.0, 0.0], color: c, mode: 0.0, _pad: 0.0, local: [-hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y], uv: [1.0, 0.0], color: c, mode: 0.0, _pad: 0.0, local: [hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y + h], uv: [1.0, 1.0], color: c, mode: 0.0, _pad: 0.0, local: [hw, hh], extra: ex },
            UiVertex { pos: [x, y + h], uv: [0.0, 1.0], color: c, mode: 0.0, _pad: 0.0, local: [-hw, hh], extra: ex },
        ],
    );
}

/// Draw rounded textured poster/card quad from the 12MB LRU texture atlas.
#[inline]
pub fn draw_rounded_image(
    arena: &mut FrameArena,
    tex_id: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    uv: AtlasUv,
    tint: Color,
) {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let r = radius.min(hw).min(hh).max(0.0);
    let c = tint.to_array();
    let ex = [hw, hh, r, 0.0];
    arena.push_quad(
        tex_id,
        [
            UiVertex { pos: [x, y], uv: [uv.u0, uv.v0], color: c, mode: 3.0, _pad: 0.0, local: [-hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y], uv: [uv.u1, uv.v0], color: c, mode: 3.0, _pad: 0.0, local: [hw, -hh], extra: ex },
            UiVertex { pos: [x + w, y + h], uv: [uv.u1, uv.v1], color: c, mode: 3.0, _pad: 0.0, local: [hw, hh], extra: ex },
            UiVertex { pos: [x, y + h], uv: [uv.u0, uv.v1], color: c, mode: 3.0, _pad: 0.0, local: [-hw, hh], extra: ex },
        ],
    );
}

/// Multi-stop monotone cubic scrim gradient matching `Scrims.kt` (`SoftFootCurve` / `ProgressFootCurve`).
pub fn draw_vertical_scrim(arena: &mut FrameArena, x: f32, y: f32, w: f32, h: f32, color: Color, soft_foot: bool) {
    let stops: &[(f32, f32)] = if soft_foot { &SOFT_FOOT_STOPS } else { &PROGRESS_FOOT_STOPS };
    for pair in stops.windows(2) {
        let (p0, a0) = pair[0];
        let (p1, a1) = pair[1];
        let y0 = y + h * p0;
        let y1 = y + h * p1;
        let c0 = color.with_alpha(color.a * a0).to_array();
        let c1 = color.with_alpha(color.a * a1).to_array();
        let hw = w * 0.5;
        let hh = (y1 - y0).max(1.0) * 0.5;
        let ex = [hw + 2.0, hh + 2.0, 0.0, 0.0];
        arena.push_quad(
            0,
            [
                UiVertex { pos: [x, y0], uv: [0.0, 0.0], color: c0, mode: 0.0, _pad: 0.0, local: [-hw, -hh], extra: ex },
                UiVertex { pos: [x + w, y0], uv: [1.0, 0.0], color: c0, mode: 0.0, _pad: 0.0, local: [hw, -hh], extra: ex },
                UiVertex { pos: [x + w, y1], uv: [1.0, 1.0], color: c1, mode: 0.0, _pad: 0.0, local: [hw, hh], extra: ex },
                UiVertex { pos: [x, y1], uv: [0.0, 1.0], color: c1, mode: 0.0, _pad: 0.0, local: [-hw, hh], extra: ex },
            ],
        );
    }
}

/// Renders a Telegram QR code matrix natively as crisp OpenGL quads (no bitmap blur at 4K!).
pub fn draw_qr_code(arena: &mut FrameArena, data: &str, x: f32, y: f32, size: f32, radius: f32) {
    draw_rounded_rect(arena, x, y, size, size, radius, Color::WHITE);
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        return;
    };
    let n = code.width();
    let pad = size * 0.09;
    let module = (size - pad * 2.0) / n as f32;
    let colors = code.to_colors();
    for row in 0..n {
        for col in 0..n {
            if colors[row * n + col] == qrcode::Color::Dark {
                let mx = x + pad + col as f32 * module;
                let my = y + pad + row as f32 * module;
                draw_rounded_rect(arena, mx, my, module + 0.35, module + 0.35, 0.0, Color::BLACK);
            }
        }
    }
}

/// Draws text using `fontdue` glyph atlas; supports optional truncation width.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_text(
    arena: &mut FrameArena,
    atlas: &mut GlyphAtlas,
    gl: &glow::Context,
    text: &str,
    x: f32,
    baseline_y: f32,
    px_size: f32,
    color: Color,
    bold: bool,
    max_width: Option<f32>,
) -> f32 {
    let tex_id = atlas.texture_id.0.get();
    let mut pen_x = x;
    let c = color.to_array();
    for ch in text.chars() {
        if let Some(mw) = max_width {
            if pen_x - x + px_size * 0.5 > mw {
                break;
            }
        }
        let Some(g) = atlas.glyph_or_rasterize(gl, ch, px_size, bold) else {
            continue;
        };
        if g.width > 0 && g.height > 0 {
            let gx = pen_x + g.xmin as f32;
            let gy = baseline_y - g.ymin as f32 - g.height as f32;
            let gw = g.width as f32;
            let gh = g.height as f32;
            arena.push_quad(
                tex_id,
                [
                    UiVertex { pos: [gx, gy], uv: [g.u0, g.v0], color: c, mode: 2.0, _pad: 0.0, local: [0.0, 0.0], extra: [0.0; 4] },
                    UiVertex { pos: [gx + gw, gy], uv: [g.u1, g.v0], color: c, mode: 2.0, _pad: 0.0, local: [0.0, 0.0], extra: [0.0; 4] },
                    UiVertex { pos: [gx + gw, gy + gh], uv: [g.u1, g.v1], color: c, mode: 2.0, _pad: 0.0, local: [0.0, 0.0], extra: [0.0; 4] },
                    UiVertex { pos: [gx, gy + gh], uv: [g.u0, g.v1], color: c, mode: 2.0, _pad: 0.0, local: [0.0, 0.0], extra: [0.0; 4] },
                ],
            );
        }
        pen_x += g.advance;
    }
    pen_x - x
}

unsafe fn enable_attrib(
    gl: &glow::Context,
    prog: glow::Program,
    name: &str,
    size: i32,
    stride: i32,
    offset: i32,
) {
    if let Some(loc) = gl.get_attrib_location(prog, name) {
        gl.enable_vertex_attrib_array(loc);
        gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, stride, offset);
    }
}

unsafe fn compile_program(gl: &glow::Context, vert: &str, frag: &str) -> Result<glow::Program, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(vs, vert);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        return Err(gl.get_shader_info_log(vs));
    }
    let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(fs, frag);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        return Err(gl.get_shader_info_log(fs));
    }
    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    if !gl.get_program_link_status(prog) {
        return Err(gl.get_program_info_log(prog));
    }
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    Ok(prog)
}

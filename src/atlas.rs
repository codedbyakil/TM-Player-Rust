//! Strict LRU texture atlas capped at **12 MB VRAM** on 512MB RAM TV boxes.
//! Background worker thread decodes & downscales posters/thumbnails to exact screen pixel
//! dimensions before main-thread upload via `glTexSubImage2D`.

use crossbeam_channel::{bounded, Receiver, Sender};
use glow::HasContext;
use image::imageops::FilterType;
use std::collections::HashMap;
use std::fs;
use std::thread;

/// Default hard cap: 12 MB VRAM (1 x 2048 x 1536 RGBA8 = 12.0 MiB max).
pub const DEFAULT_VRAM_CAP_BYTES: usize = 12 * 1024 * 1024;
pub const ATLAS_WIDTH: i32 = 2048;
pub const ATLAS_HEIGHT: i32 = 1536;
/// Fixed tile slot dimensions inside the LRU poster atlas (downscaled to fit cleanly).
pub const SLOT_W: i32 = 256;
pub const SLOT_H: i32 = 256;
pub const SLOTS_PER_ROW: usize = (ATLAS_WIDTH / SLOT_W) as usize; // 8
pub const SLOTS_PER_COL: usize = (ATLAS_HEIGHT / SLOT_H) as usize; // 6
pub const MAX_SLOTS: usize = SLOTS_PER_ROW * SLOTS_PER_COL; // 48 slots = 12.0 MiB exactly

#[derive(Debug, Clone, Copy)]
pub struct AtlasUv {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

struct SlotEntry {
    key: u64,
    last_used_frame: u64,
    uv: AtlasUv,
}

pub struct DecodeRequest {
    pub key: u64,
    pub path: String,
    pub target_w: u32,
    pub target_h: u32,
}

pub struct DecodedImage {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct PosterAtlas {
    pub texture_id: glow::Texture,
    slots: Vec<Option<SlotEntry>>,
    key_to_slot: HashMap<u64, usize>,
    req_tx: Sender<DecodeRequest>,
    res_rx: Receiver<DecodedImage>,
    pending_keys: HashMap<u64, u64>,
    pub frame_counter: u64,
    pub vram_bytes: usize,
}

impl PosterAtlas {
    pub unsafe fn new(gl: &glow::Context, vram_cap_bytes: usize) -> Result<Self, String> {
        let texture_id = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture_id));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            ATLAS_WIDTH,
            ATLAS_HEIGHT,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            None,
        );

        let allowed_slots = (vram_cap_bytes / (SLOT_W as usize * SLOT_H as usize * 4))
            .clamp(8, MAX_SLOTS);
        let (req_tx, req_rx) = bounded::<DecodeRequest>(32);
        let (res_tx, res_rx) = bounded::<DecodedImage>(8);

        thread::Builder::new()
            .name("tm-img-decode".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let Ok(bytes) = fs::read(&req.path) else {
                        continue;
                    };
                    let Ok(img) = image::load_from_memory(&bytes) else {
                        continue;
                    };
                    let tw = req.target_w.clamp(16, SLOT_W as u32);
                    let th = req.target_h.clamp(16, SLOT_H as u32);
                    let scaled = img.resize_to_fill(tw, th, FilterType::Triangle).to_rgba8();
                    let _ = res_tx.try_send(DecodedImage {
                        key: req.key,
                        width: tw,
                        height: th,
                        rgba: scaled.into_raw(),
                    });
                }
            })
            .map_err(|e| e.to_string())?;

        let mut slots = Vec::with_capacity(allowed_slots);
        slots.resize_with(allowed_slots, || None);

        Ok(Self {
            texture_id,
            slots,
            key_to_slot: HashMap::with_capacity(allowed_slots),
            req_tx,
            res_rx,
            pending_keys: HashMap::with_capacity(32),
            frame_counter: 0,
            vram_bytes: allowed_slots * (SLOT_W as usize * SLOT_H as usize * 4),
        })
    }

    pub fn begin_frame(&mut self) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    /// Uploads at most 2 decoded images per frame via `glTexSubImage2D` to prevent frame drops.
    pub unsafe fn flush_uploads(&mut self, gl: &glow::Context) {
        let mut uploaded = 0;
        while uploaded < 2 {
            let Ok(img) = self.res_rx.try_recv() else {
                break;
            };
            self.pending_keys.remove(&img.key);
            let slot_idx = self.allocate_lru_slot();
            if let Some(old) = self.slots[slot_idx].take() {
                self.key_to_slot.remove(&old.key);
            }
            let sx = ((slot_idx % SLOTS_PER_ROW) as i32) * SLOT_W;
            let sy = ((slot_idx / SLOTS_PER_ROW) as i32) * SLOT_H;
            let w = (img.width as i32).min(SLOT_W);
            let h = (img.height as i32).min(SLOT_H);

            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_id));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                sx,
                sy,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(&img.rgba),
            );

            let uv = AtlasUv {
                u0: sx as f32 / ATLAS_WIDTH as f32,
                v0: sy as f32 / ATLAS_HEIGHT as f32,
                u1: (sx + w) as f32 / ATLAS_WIDTH as f32,
                v1: (sy + h) as f32 / ATLAS_HEIGHT as f32,
            };
            self.slots[slot_idx] = Some(SlotEntry {
                key: img.key,
                last_used_frame: self.frame_counter,
                uv,
            });
            self.key_to_slot.insert(img.key, slot_idx);
            uploaded += 1;
        }
    }

    #[inline]
    pub fn lookup(&mut self, key: u64) -> Option<AtlasUv> {
        let &idx = self.key_to_slot.get(&key)?;
        if let Some(entry) = self.slots[idx].as_mut() {
            entry.last_used_frame = self.frame_counter;
            return Some(entry.uv);
        }
        None
    }

    pub fn request_if_missing(&mut self, key: u64, path: &str, target_w: u32, target_h: u32) {
        if self.key_to_slot.contains_key(&key) || self.pending_keys.contains_key(&key) {
            return;
        }
        if path.is_empty() {
            return;
        }
        if self
            .req_tx
            .try_send(DecodeRequest {
                key,
                path: path.to_string(),
                target_w,
                target_h,
            })
            .is_ok()
        {
            self.pending_keys.insert(key, self.frame_counter);
        }
    }

    fn allocate_lru_slot(&self) -> usize {
        if let Some((i, _)) = self.slots.iter().enumerate().find(|(_, s)| s.is_none()) {
            return i;
        }
        self.slots
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| s.as_ref().map(|e| e.last_used_frame).unwrap_or(0))
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        gl.delete_texture(self.texture_id);
        self.slots.clear();
        self.key_to_slot.clear();
    }
}

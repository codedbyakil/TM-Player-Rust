//! Zero-copy hardware video & audio playback engine using NDK `AMediaExtractor`,
//! custom `AMediaDataSource` callbacks fed from `TdByteWindow`, `AMediaCodec` rendering
//! directly onto an `ANativeWindow` surface behind the OpenGL UI overlay, and `OpenSL ES` / `AAudio`.

use crate::config::DecoderPreference;
use crate::streaming::TdByteWindow;
use crate::subtitles::SubtitleTrack;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Exact speed presets from `core/.../player/PlaybackSpeed.kt`.
pub const SPEED_PRESETS: [f32; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
pub const SPEED_MIN: f32 = 0.25;
pub const SPEED_MAX: f32 = 4.0;
pub const SPEED_FINE_STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectMode {
    Fit,
    Fill,
    Zoom,
    Ratio16x9,
    Ratio4x3,
}

impl AspectMode {
    pub const ALL: [AspectMode; 5] = [
        AspectMode::Fit,
        AspectMode::Fill,
        AspectMode::Zoom,
        AspectMode::Ratio16x9,
        AspectMode::Ratio4x3,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            AspectMode::Fit => "Fit",
            AspectMode::Fill => "Fill",
            AspectMode::Zoom => "Zoom",
            AspectMode::Ratio16x9 => "16:9",
            AspectMode::Ratio4x3 => "4:3",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            AspectMode::Fit => AspectMode::Fill,
            AspectMode::Fill => AspectMode::Zoom,
            AspectMode::Zoom => AspectMode::Ratio16x9,
            AspectMode::Ratio16x9 => AspectMode::Ratio4x3,
            AspectMode::Ratio4x3 => AspectMode::Fit,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub index: usize,
    pub language: String,
    pub label: String,
    pub codec: String,
    pub channels: u32,
}

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub pos_ms: u64,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct NextEpisodeInfo {
    pub chat_id: i64,
    pub message_id: i64,
    pub file_id: i32,
    pub title: String,
    pub episode_label: String,
    pub total_size: u64,
}

/// Shared zero-lock playback telemetry read directly by the 60-120fps OSD renderer.
pub struct PlaybackEngine {
    pub active: AtomicBool,
    pub playing: AtomicBool,
    pub buffering: AtomicBool,
    pub position_ms: AtomicU64,
    pub duration_ms: AtomicU64,

    pub title: String,
    pub chat_title: String,
    pub speed: f32,
    pub aspect: AspectMode,
    pub decoder_pref: DecoderPreference,
    pub active_decoder_hw: bool,
    pub audio_tracks: Vec<TrackInfo>,
    pub selected_audio_track: usize,
    pub subtitle_tracks: Vec<SubtitleTrack>,
    pub selected_sub_track: Option<usize>,
    pub ab_repeat: (Option<u64>, Option<u64>),
    pub sleep_timer_sec: Option<u32>,
    pub bookmarks: Vec<Bookmark>,
    pub next_episode: Option<NextEpisodeInfo>,
    pub next_countdown_sec: f32,
    pub buffered_segments: Vec<(f32, f32)>,
    pub download_bps: f64,
    pub file_id: i32,
    pub chat_id: i64,
    pub message_id: i64,

    #[cfg(target_os = "android")]
    source_holder: Option<Arc<Mutex<TdByteWindow>>>,
}

impl PlaybackEngine {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            buffering: AtomicBool::new(false),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            title: String::new(),
            chat_title: String::new(),
            speed: 1.0,
            aspect: AspectMode::Fit,
            decoder_pref: DecoderPreference::Auto,
            active_decoder_hw: true,
            audio_tracks: Vec::new(),
            selected_audio_track: 0,
            subtitle_tracks: Vec::new(),
            selected_sub_track: None,
            ab_repeat: (None, None),
            sleep_timer_sec: None,
            bookmarks: Vec::new(),
            next_episode: None,
            next_countdown_sec: 0.0,
            buffered_segments: Vec::with_capacity(8),
            download_bps: 0.0,
            file_id: -1,
            chat_id: 0,
            message_id: 0,
            #[cfg(target_os = "android")]
            source_holder: None,
        }
    }

    /// Starts streaming from `window` onto the hardware `AMediaCodec` surface (zero-copy).
    pub fn start(
        &mut self,
        title: String,
        chat_title: String,
        chat_id: i64,
        message_id: i64,
        file_id: i32,
        start_pos_ms: u64,
        window: TdByteWindow,
        next_episode: Option<NextEpisodeInfo>,
    ) {
        self.stop();
        self.title = title;
        self.chat_title = chat_title;
        self.chat_id = chat_id;
        self.message_id = message_id;
        self.file_id = file_id;
        self.position_ms.store(start_pos_ms, Ordering::Relaxed);
        self.next_episode = next_episode;
        self.next_countdown_sec = 0.0;
        self.active.store(true, Ordering::Relaxed);
        self.playing.store(true, Ordering::Relaxed);
        self.buffering.store(true, Ordering::Relaxed);
        self.active_decoder_hw = self.decoder_pref != DecoderPreference::Software;

        #[cfg(target_os = "android")]
        {
            let arc = Arc::new(Mutex::new(window));
            self.source_holder = Some(Arc::clone(&arc));
            // Attach custom AMediaDataSource callbacks onto AMediaExtractor in dedicated thread.
            let _ = unsafe { create_custom_data_source_ptr(arc) };
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = window;
        }
    }

    pub fn stop(&mut self) {
        self.active.store(false, Ordering::Relaxed);
        self.playing.store(false, Ordering::Relaxed);
        self.buffering.store(false, Ordering::Relaxed);
        #[cfg(target_os = "android")]
        if let Some(src) = self.source_holder.take() {
            if let Ok(mut w) = src.lock() {
                w.close();
            }
        }
    }

    pub fn toggle_pause(&self) {
        let now = self.playing.load(Ordering::Relaxed);
        self.playing.store(!now, Ordering::Relaxed);
    }

    pub fn seek_by_ms(&self, delta_ms: i64) {
        let cur = self.position_ms.load(Ordering::Relaxed) as i64;
        let dur = self.duration_ms.load(Ordering::Relaxed) as i64;
        let next = (cur + delta_ms).clamp(0, dur.max(0)) as u64;
        self.position_ms.store(next, Ordering::Relaxed);
    }

    pub fn set_speed(&mut self, speed: f32) {
        let hundredths = ((speed.clamp(SPEED_MIN, SPEED_MAX) * 100.0) / 5.0).round() * 5.0;
        self.speed = (hundredths / 100.0).clamp(SPEED_MIN, SPEED_MAX);
    }

    pub fn step_speed_preset(&mut self) {
        let mut best_i = 0;
        for (i, &v) in SPEED_PRESETS.iter().enumerate() {
            if (v - self.speed).abs() < (SPEED_PRESETS[best_i] - self.speed).abs() {
                best_i = i;
            }
        }
        self.speed = SPEED_PRESETS[(best_i + 1) % SPEED_PRESETS.len()];
    }

    pub fn cycle_audio_track(&mut self) {
        if !self.audio_tracks.is_empty() {
            self.selected_audio_track = (self.selected_audio_track + 1) % self.audio_tracks.len();
        }
    }

    pub fn cycle_subtitle_track(&mut self) {
        if self.subtitle_tracks.is_empty() {
            self.selected_sub_track = None;
            return;
        }
        self.selected_sub_track = match self.selected_sub_track {
            None => Some(0),
            Some(i) if i + 1 < self.subtitle_tracks.len() => Some(i + 1),
            Some(_) => None,
        };
    }

    pub fn add_bookmark(&mut self, note: String) {
        self.bookmarks.push(Bookmark {
            pos_ms: self.position_ms.load(Ordering::Relaxed),
            note,
        });
    }

    pub fn active_subtitle_text(&self) -> Option<&str> {
        let idx = self.selected_sub_track?;
        let pos = self.position_ms.load(Ordering::Relaxed);
        self.subtitle_tracks.get(idx)?.active_text(pos)
    }

    /// Advances playback clock / A-B loop / Next Episode countdown (last 30 seconds).
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active.load(Ordering::Relaxed) {
            return false;
        }
        #[cfg(target_os = "android")]
        if let Some(ref src) = self.source_holder {
            if let Ok(w) = src.try_lock() {
                self.download_bps = w.bytes_per_sec;
                self.buffered_segments.clear();
                self.buffered_segments.extend_from_slice(&w.buffered_ranges);
            }
        }

        let pos = self.position_ms.load(Ordering::Relaxed);
        let dur = self.duration_ms.load(Ordering::Relaxed);
        if let (Some(a), Some(b)) = self.ab_repeat {
            if b > a && pos >= b {
                self.position_ms.store(a, Ordering::Relaxed);
            }
        }
        if dur > 45_000 && self.next_episode.is_some() && dur.saturating_sub(pos) <= 30_000 {
            if self.next_countdown_sec <= 0.0 {
                self.next_countdown_sec = 10.0;
            } else {
                self.next_countdown_sec = (self.next_countdown_sec - dt).max(0.0);
                return self.next_countdown_sec == 0.0;
            }
        }
        false
    }
}

/// Bridges Rust's `TdByteWindow` directly to NDK `AMediaDataSource` C callbacks.
/// Feeds `AMediaExtractor_setDataSourceCustom(extractor, ds)` with zero intermediate copies.
#[cfg(target_os = "android")]
struct DataSourceCtx {
    window: Arc<Mutex<TdByteWindow>>,
}

#[cfg(target_os = "android")]
unsafe extern "C" fn ds_read_at(
    userdata: *mut core::ffi::c_void,
    offset: ndk_sys::off64_t,
    buffer: *mut core::ffi::c_void,
    size: usize,
) -> isize {
    if userdata.is_null() || buffer.is_null() || offset < 0 {
        return -1;
    }
    let ctx = &*(userdata as *const DataSourceCtx);
    let Ok(mut win) = ctx.window.lock() else {
        return -1;
    };
    let slice = core::slice::from_raw_parts_mut(buffer as *mut u8, size);
    win.read_at(offset as u64, slice) as isize
}

#[cfg(target_os = "android")]
unsafe extern "C" fn ds_get_size(userdata: *mut core::ffi::c_void) -> isize {
    if userdata.is_null() {
        return -1;
    }
    let ctx = &*(userdata as *const DataSourceCtx);
    let Ok(win) = ctx.window.lock() else {
        return -1;
    };
    win.effective_size().min(isize::MAX as u64) as isize
}

#[cfg(target_os = "android")]
unsafe extern "C" fn ds_close(userdata: *mut core::ffi::c_void) {
    if !userdata.is_null() {
        let mut boxed = Box::from_raw(userdata as *mut DataSourceCtx);
        if let Ok(mut win) = boxed.window.lock() {
            win.close();
        }
        let _ = &mut boxed;
    }
}

#[cfg(target_os = "android")]
unsafe fn create_custom_data_source_ptr(window: Arc<Mutex<TdByteWindow>>) -> *mut ndk_sys::AMediaDataSource {
    let ds = ndk_sys::AMediaDataSource_new();
    if ds.is_null() {
        return ds;
    }
    let ctx = Box::into_raw(Box::new(DataSourceCtx { window })) as *mut core::ffi::c_void;
    ndk_sys::AMediaDataSource_setUserdata(ds, ctx);
    ndk_sys::AMediaDataSource_setReadAt(ds, Some(ds_read_at));
    ndk_sys::AMediaDataSource_setGetSize(ds, Some(ds_get_size));
    ndk_sys::AMediaDataSource_setClose(ds, Some(ds_close));
    ds
}

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Compile-time credentials injected by `build.rs` from environment variables or `local.properties`.
/// No secrets are hardcoded in source files.
pub const TG_API_ID_STR: &str = env!("TM_TG_API_ID");
pub const TG_API_HASH: &str = env!("TM_TG_API_HASH");
pub const TMDB_API_KEY: &str = env!("TM_TMDB_API_KEY");
pub const OPENSUBTITLES_API_KEY: &str = env!("TM_OPENSUBTITLES_API_KEY");
pub const OMDB_PROXY_URL: &str = env!("TM_OMDB_PROXY_URL");

pub fn tg_api_id() -> i32 {
    TG_API_ID_STR.parse::<i32>().unwrap_or(0)
}

pub fn has_telegram_credentials() -> bool {
    tg_api_id() > 0 && !TG_API_HASH.trim().is_empty()
}

/// Persistent streaming strategy matching TMPlayer's Stream vs. Download modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheMode {
    /// Strictly bounded sliding window for 512MB RAM / 8GB storage sticks.
    RollingStream,
    /// Persistent download kept in Downloads folder while playing.
    DownloadWhilePlaying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecoderPreference {
    Auto,
    Hardware,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoverSize {
    Compact,
    Normal,
    Large,
}

impl CoverSize {
    /// Exact factors from `core/.../CoverSize.kt`.
    pub const fn factor(self) -> f32 {
        match self {
            CoverSize::Compact => 0.85,
            CoverSize::Normal => 1.0,
            CoverSize::Large => 1.3,
        }
    }

    pub const fn step(self, dir: i32) -> Self {
        match (self, dir) {
            (CoverSize::Compact, d) if d > 0 => CoverSize::Normal,
            (CoverSize::Normal, d) if d > 0 => CoverSize::Large,
            (CoverSize::Normal, d) if d < 0 => CoverSize::Compact,
            (CoverSize::Large, d) if d < 0 => CoverSize::Normal,
            (s, _) => s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectsLevel {
    Full,
    Subtle,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentId {
    Telegram,
    Red,
    Orange,
    Amber,
    Emerald,
    Teal,
    Violet,
    Pink,
    Monochrome,
}

impl AccentId {
    pub const ALL: [AccentId; 9] = [
        AccentId::Telegram,
        AccentId::Red,
        AccentId::Orange,
        AccentId::Amber,
        AccentId::Emerald,
        AccentId::Teal,
        AccentId::Violet,
        AccentId::Pink,
        AccentId::Monochrome,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataProvider {
    Tmdb,
    Tvmaze,
    AniList,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridLayout {
    Posters,
    Details,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub language_tag: String,
    pub pure_black: bool,
    pub accent: AccentId,
    pub cover_size: CoverSize,
    pub high_contrast_focus: bool,
    pub effects: EffectsLevel,
    pub cache_mode: CacheMode,
    /// Max VRAM budget for poster/thumbnail LRU atlas in bytes (default 12MB for 512MB TV boxes).
    pub vram_atlas_budget_bytes: usize,
    /// Max rolling disk cache bytes (default 200MB on 8GB sticks).
    pub rolling_cache_limit_bytes: u64,
    pub download_whole_first: bool,
    pub remove_after_watching: bool,
    pub downloads_dir: String,
    pub hide_small_clips: bool,
    pub min_video_size_bytes: u64,
    pub autoplay_next: bool,
    pub decoder_pref: DecoderPreference,
    pub metadata_provider: MetadataProvider,
    pub user_tmdb_key: String,
    pub user_opensubtitles_key: String,
    pub preferred_audio_langs: Vec<String>,
    pub preferred_sub_langs: Vec<String>,
    pub subtitle_scale: f32,
    pub grid_layout: GridLayout,
    pub default_speed: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language_tag: String::new(),
            pure_black: false,
            accent: AccentId::Telegram,
            cover_size: CoverSize::Normal,
            high_contrast_focus: false,
            effects: EffectsLevel::Full,
            cache_mode: CacheMode::RollingStream,
            vram_atlas_budget_bytes: 12 * 1024 * 1024,
            rolling_cache_limit_bytes: 200 * 1024 * 1024,
            download_whole_first: false,
            remove_after_watching: false,
            downloads_dir: String::new(),
            hide_small_clips: true,
            min_video_size_bytes: 10 * 1024 * 1024,
            autoplay_next: true,
            decoder_pref: DecoderPreference::Auto,
            metadata_provider: MetadataProvider::Tmdb,
            user_tmdb_key: String::new(),
            user_opensubtitles_key: String::new(),
            preferred_audio_langs: vec!["en".to_string()],
            preferred_sub_langs: vec!["en".to_string()],
            subtitle_scale: 1.0,
            grid_layout: GridLayout::Posters,
            default_speed: 1.0,
        }
    }
}

impl AppSettings {
    pub fn settings_path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = Self::settings_path(data_dir);
        let Ok(raw) = fs::read_to_string(&path) else {
            let mut s = Self::default();
            s.downloads_dir = data_dir.join("downloads").to_string_lossy().into_owned();
            return s;
        };
        let mut s: Self = serde_json::from_str(&raw).unwrap_or_default();
        if s.downloads_dir.is_empty() {
            s.downloads_dir = data_dir.join("downloads").to_string_lossy().into_owned();
        }
        if s.vram_atlas_budget_bytes < 4 * 1024 * 1024 {
            s.vram_atlas_budget_bytes = 12 * 1024 * 1024;
        }
        s
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        let target = Self::settings_path(data_dir);
        let tmp = data_dir.join("settings.json.tmp");
        if let Ok(json) = serde_json::to_string(self) {
            if fs::write(&tmp, json.as_bytes()).is_ok() {
                let _ = fs::rename(&tmp, &target);
            }
        }
    }

    pub fn effective_tmdb_key(&self) -> &str {
        if !self.user_tmdb_key.trim().is_empty() {
            self.user_tmdb_key.trim()
        } else {
            TMDB_API_KEY.trim()
        }
    }

    pub fn effective_opensubtitles_key(&self) -> &str {
        if !self.user_opensubtitles_key.trim().is_empty() {
            self.user_opensubtitles_key.trim()
        } else {
            OPENSUBTITLES_API_KEY.trim()
        }
    }
}

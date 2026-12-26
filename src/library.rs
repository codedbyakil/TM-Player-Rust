//! Local library state, episode/season filename recognition, resolution/year tagging,
//! starred/favourite chats, Watch later, resume positions, and atomic disk persistence.

use crate::tdlib::{ChatSummary, VideoMessage};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionBadge {
    Uhd4k,
    Fhd1080p,
    Hd720p,
    Sd,
    Unknown,
}

impl ResolutionBadge {
    pub const fn label(self) -> &'static str {
        match self {
            ResolutionBadge::Uhd4k => "4K",
            ResolutionBadge::Fhd1080p => "1080p",
            ResolutionBadge::Hd720p => "720p",
            ResolutionBadge::Sd => "SD",
            ResolutionBadge::Unknown => "",
        }
    }

    pub fn from_dims_or_name(width: i32, height: i32, name: &str) -> Self {
        if width >= 3000 || height >= 1600 {
            return ResolutionBadge::Uhd4k;
        }
        if width >= 1800 || height >= 900 {
            return ResolutionBadge::Fhd1080p;
        }
        if width >= 1100 || height >= 600 {
            return ResolutionBadge::Hd720p;
        }
        let low = name.to_ascii_lowercase();
        if low.contains("2160p") || low.contains("4k") || low.contains("uhd") {
            ResolutionBadge::Uhd4k
        } else if low.contains("1080p") || low.contains("fhd") {
            ResolutionBadge::Fhd1080p
        } else if low.contains("720p") {
            ResolutionBadge::Hd720p
        } else if low.contains("480p") || low.contains("576p") {
            ResolutionBadge::Sd
        } else {
            ResolutionBadge::Unknown
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedMediaName {
    pub clean_title: String,
    pub year: Option<u16>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub last_episode: Option<u32>,
    pub resolution: ResolutionBadge,
}

/// Local episode/season filename parser supporting TMPlayer's documented forms:
/// `S02E04`, `2x04`, `Season 2 Episode 4`, `T1 E1`, `T01E02`, `Temporada 2 Episodio 5`,
/// `Episodio 1`, `Cap. 3`, `Capitulo 12`, `EP 7`, `S1.E3`, `1-03`.
/// Ignores years, `1080p`, `x264`, `Part 2`, and `Vol 3`.
pub fn parse_media_name(file_name: &str, width: i32, height: i32) -> ParsedMediaName {
    let resolution = ResolutionBadge::from_dims_or_name(width, height, file_name);
    let stem = strip_ext(file_name);
    let spaced = stem.replace(['.', '_', '-'], " ");
    let words: Vec<&str> = spaced.split_whitespace().collect();

    let mut year: Option<u16> = None;
    let mut season: Option<u32> = None;
    let mut episode: Option<u32> = None;
    let mut last_episode: Option<u32> = None;
    let mut cut_at: Option<usize> = None;

    for (idx, w) in words.iter().enumerate() {
        let low = w.to_ascii_lowercase();

        // Check S02E04 / T01E02 / S01E04-E06
        if season.is_none() {
            if let Some((s, e, last)) = parse_se_token(&low) {
                season = Some(s);
                episode = Some(e);
                last_episode = last;
                cut_at.get_or_insert(idx);
                continue;
            }
            // Check 2x04 (exclude e.g. x264)
            if let Some((s, e)) = parse_x_token(&low) {
                season = Some(s);
                episode = Some(e);
                cut_at.get_or_insert(idx);
                continue;
            }
            // Check "Season 2 Episode 4" / "Temporada 2 Episodio 5"
            if (low == "season" || low == "temporada") && idx + 3 < words.len() {
                let next_kw = words[idx + 2].to_ascii_lowercase();
                if next_kw == "episode" || next_kw == "episodio" || next_kw == "ep" {
                    if let (Ok(s), Ok(e)) = (words[idx + 1].parse::<u32>(), words[idx + 3].parse::<u32>()) {
                        if s <= 99 && e <= 999 {
                            season = Some(s);
                            episode = Some(e);
                            cut_at.get_or_insert(idx);
                            continue;
                        }
                    }
                }
            }
            // Check "T1 E1" / "S1 E5"
            if (low.starts_with('t') || low.starts_with('s')) && idx + 1 < words.len() {
                if let Ok(s) = low[1..].parse::<u32>() {
                    let nlow = words[idx + 1].to_ascii_lowercase();
                    if let Some(ep_str) = nlow.strip_prefix('e').or_else(|| nlow.strip_prefix("ep")) {
                        if let Ok(e) = ep_str.parse::<u32>() {
                            if s <= 99 && e <= 999 {
                                season = Some(s);
                                episode = Some(e);
                                cut_at.get_or_insert(idx);
                                continue;
                            }
                        }
                    }
                }
            }
            // Check "EP 7" / "Cap. 3" / "Capitulo 12" / "Episodio 1"
            if matches!(low.as_str(), "ep" | "cap" | "capitulo" | "episodio") && idx + 1 < words.len() {
                if let Ok(e) = words[idx + 1].parse::<u32>() {
                    if e > 0 && e <= 999 {
                        season = Some(1);
                        episode = Some(e);
                        cut_at.get_or_insert(idx);
                        continue;
                    }
                }
            }
        }

        // Year extraction (1900..2099), ignoring resolution tags like 1080/2160.
        let trimmed = low.trim_matches(|c: char| !c.is_ascii_digit());
        if trimmed.len() == 4 {
            if let Ok(y) = trimmed.parse::<u16>() {
                if (1920..=2099).contains(&y) && year.is_none() {
                    year = Some(y);
                    cut_at.get_or_insert(idx);
                    continue;
                }
            }
        }

        if matches!(
            low.as_str(),
            "2160p" | "1080p" | "720p" | "480p" | "bluray" | "webrip" | "web" | "hdrip" | "x264" | "x265" | "hevc" | "av1"
        ) {
            cut_at.get_or_insert(idx);
        }
    }

    let end = cut_at.unwrap_or(words.len()).max(1).min(words.len());
    let clean_title = if words.is_empty() {
        file_name.to_string()
    } else {
        words[..end].join(" ")
    };

    ParsedMediaName {
        clean_title,
        year,
        season,
        episode,
        last_episode,
        resolution,
    }
}

fn strip_ext(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 5 => stem,
        _ => name,
    }
}

fn parse_se_token(tok: &str) -> Option<(u32, u32, Option<u32>)> {
    let rest = tok.strip_prefix('s').or_else(|| tok.strip_prefix('t'))?;
    let (s_part, e_part) = rest.split_once('e')?;
    let s = s_part.parse::<u32>().ok()?;
    if s > 99 {
        return None;
    }
    if let Some((e1, e2)) = e_part.split_once('e') {
        let a = e1.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()?;
        let b = e2.parse::<u32>().ok()?;
        if a <= 999 && b > a && b - a <= 100 {
            return Some((s, a, Some(b)));
        }
    }
    let e = e_part.parse::<u32>().ok()?;
    if e <= 999 {
        Some((s, e, None))
    } else {
        None
    }
}

fn parse_x_token(tok: &str) -> Option<(u32, u32)> {
    let (a, b) = tok.split_once('x')?;
    if a.is_empty() || b.is_empty() || a.len() > 2 || b.len() > 3 {
        return None;
    }
    let s = a.parse::<u32>().ok()?;
    let e = b.parse::<u32>().ok()?;
    if s <= 99 && e <= 999 {
        Some((s, e))
    } else {
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeEntry {
    pub chat_id: i64,
    pub message_id: i64,
    pub file_id: i32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub updated_ts: u64,
    pub title: String,
    pub chat_title: String,
    pub thumbnail_file_id: Option<i32>,
}

impl ResumeEntry {
    pub fn progress_ratio(&self) -> f32 {
        if self.duration_ms == 0 {
            0.0
        } else {
            (self.position_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        }
    }

    pub fn remaining_sec(&self) -> u64 {
        self.duration_ms.saturating_sub(self.position_ms) / 1000
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryStore {
    pub starred_chat_ids: HashSet<i64>,
    pub watch_later_keys: HashSet<(i64, i64)>,
    pub watched_keys: HashSet<(i64, i64)>,
    pub resume_map: HashMap<String, ResumeEntry>,
    pub recent_searches: Vec<String>,
    pub last_chat_id: Option<i64>,
}

impl LibraryStore {
    pub fn load(data_dir: &Path) -> Self {
        let p = data_dir.join("library.json");
        let Ok(raw) = fs::read_to_string(p) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        let target = data_dir.join("library.json");
        let tmp = data_dir.join("library.json.tmp");
        if let Ok(json) = serde_json::to_string(self) {
            if fs::write(&tmp, json.as_bytes()).is_ok() {
                let _ = fs::rename(&tmp, &target);
            }
        }
    }

    pub fn resume_key(chat_id: i64, message_id: i64) -> String {
        format!("{chat_id}_{message_id}")
    }

    pub fn set_resume(&mut self, entry: ResumeEntry) {
        let key = Self::resume_key(entry.chat_id, entry.message_id);
        // Mark watched automatically past 92%.
        if entry.progress_ratio() >= 0.92 {
            self.watched_keys.insert((entry.chat_id, entry.message_id));
            self.resume_map.remove(&key);
        } else if entry.position_ms >= 5_000 {
            self.resume_map.insert(key, entry);
        }
    }

    pub fn toggle_star(&mut self, chat_id: i64) -> bool {
        if !self.starred_chat_ids.remove(&chat_id) {
            self.starred_chat_ids.insert(chat_id);
            true
        } else {
            false
        }
    }

    pub fn toggle_watch_later(&mut self, chat_id: i64, message_id: i64) -> bool {
        let k = (chat_id, message_id);
        if !self.watch_later_keys.remove(&k) {
            self.watch_later_keys.insert(k);
            true
        } else {
            false
        }
    }

    pub fn push_recent_search(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.recent_searches.retain(|s| !s.eq_ignore_ascii_case(q));
        self.recent_searches.insert(0, q.to_string());
        self.recent_searches.truncate(16);
    }

    pub fn continue_watching_sorted(&self) -> Vec<&ResumeEntry> {
        let mut items: Vec<&ResumeEntry> = self.resume_map.values().collect();
        items.sort_by(|a, b| b.updated_ts.cmp(&a.updated_ts));
        items
    }
}

/// Groups multiple copies of the same episode (e.g. 720p + 1080p + 4K) under one season/episode slot.
#[derive(Debug, Clone)]
pub struct GroupedEpisode {
    pub season: u32,
    pub episode: u32,
    pub copies: Vec<VideoMessage>,
}

pub fn group_series(videos: &[VideoMessage]) -> Vec<GroupedEpisode> {
    let mut map: HashMap<(u32, u32), Vec<VideoMessage>> = HashMap::new();
    for v in videos {
        let parsed = parse_media_name(&v.file_name, v.width, v.height);
        if let (Some(s), Some(e)) = (parsed.season, parsed.episode) {
            map.entry((s, e)).or_default().push(v.clone());
        }
    }
    let mut out: Vec<GroupedEpisode> = map
        .into_iter()
        .map(|((season, episode), mut copies)| {
            copies.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
            GroupedEpisode {
                season,
                episode,
                copies,
            }
        })
        .collect();
    out.sort_by_key(|g| (g.season, g.episode));
    out
}

pub fn sort_chats_starred_first(chats: &mut [ChatSummary], starred: &HashSet<i64>) {
    chats.sort_by(|a, b| {
        let sa = starred.contains(&a.id);
        let sb = starred.contains(&b.id);
        sb.cmp(&sa)
            .then_with(|| b.is_pinned.cmp(&a.is_pinned))
            .then_with(|| b.last_activity_ts.cmp(&a.last_activity_ts))
    });
}

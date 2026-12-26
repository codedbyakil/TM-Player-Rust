//! Optional lightweight metadata & online subtitle lookup via `ureq` + `rustls`.
//! Supports TMDB (with build-time or user-supplied API key), TVmaze (keyless),
//! AniList (keyless GraphQL), and OpenSubtitles.

use crate::config::{MetadataProvider, OMDB_PROXY_URL};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct MediaMetadata {
    pub title: String,
    pub overview: String,
    pub year: Option<u16>,
    pub rating: Option<f32>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub genres: Vec<String>,
    pub provider: MetadataProvider,
}

#[derive(Debug, Clone)]
pub struct OnlineSubtitleHit {
    pub file_id: String,
    pub language: String,
    pub release_name: String,
    pub download_url: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(8))
        .build()
}

pub fn fetch_metadata(
    provider: MetadataProvider,
    title: &str,
    year: Option<u16>,
    tmdb_key: &str,
) -> Option<MediaMetadata> {
    let q = title.trim();
    if q.is_empty() || provider == MetadataProvider::None {
        return None;
    }
    match provider {
        MetadataProvider::Tmdb if !tmdb_key.is_empty() => fetch_tmdb(q, year, tmdb_key),
        MetadataProvider::Tvmaze => fetch_tvmaze(q),
        MetadataProvider::AniList => fetch_anilist(q),
        MetadataProvider::Tmdb => fetch_tvmaze(q).or_else(|| fetch_anilist(q)),
        MetadataProvider::None => None,
    }
}

fn fetch_tmdb(query: &str, year: Option<u16>, api_key: &str) -> Option<MediaMetadata> {
    let enc = url_encode(query);
    let mut url = format!(
        "https://api.themoviedb.org/3/search/multi?api_key={api_key}&query={enc}&include_adult=false"
    );
    if let Some(y) = year {
        url.push_str(&format!("&year={y}"));
    }
    let val: Value = agent().get(&url).call().ok()?.into_json().ok()?;
    let item = val.get("results")?.as_array()?.first()?;
    let name = item
        .get("title")
        .or_else(|| item.get("name"))
        .and_then(Value::as_str)?
        .to_string();
    let overview = item
        .get("overview")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let date = item
        .get("release_date")
        .or_else(|| item.get("first_air_date"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let yr = date.get(..4).and_then(|s| s.parse::<u16>().ok());
    let rating = item
        .get("vote_average")
        .and_then(Value::as_f64)
        .map(|r| r as f32)
        .filter(|&r| r > 0.0);
    let poster_url = item
        .get("poster_path")
        .and_then(Value::as_str)
        .map(|p| format!("https://image.tmdb.org/t/p/w342{p}"));
    let backdrop_url = item
        .get("backdrop_path")
        .and_then(Value::as_str)
        .map(|p| format!("https://image.tmdb.org/t/p/w780{p}"));
    Some(MediaMetadata {
        title: name,
        overview,
        year: yr,
        rating,
        poster_url,
        backdrop_url,
        genres: Vec::new(),
        provider: MetadataProvider::Tmdb,
    })
}

fn fetch_tvmaze(query: &str) -> Option<MediaMetadata> {
    let url = format!("https://api.tvmaze.com/singlesearch/shows?q={}", url_encode(query));
    let val: Value = agent().get(&url).call().ok()?.into_json().ok()?;
    let title = val.get("name")?.as_str()?.to_string();
    let raw_summary = val.get("summary").and_then(Value::as_str).unwrap_or("");
    let overview = strip_html_tags(raw_summary);
    let year = val
        .get("premiered")
        .and_then(Value::as_str)
        .and_then(|s| s.get(..4))
        .and_then(|s| s.parse::<u16>().ok());
    let rating = val
        .pointer("/rating/average")
        .and_then(Value::as_f64)
        .map(|r| r as f32);
    let poster_url = val
        .pointer("/image/medium")
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let backdrop_url = val
        .pointer("/image/original")
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let genres = val
        .get("genres")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    Some(MediaMetadata {
        title,
        overview,
        year,
        rating,
        poster_url,
        backdrop_url,
        genres,
        provider: MetadataProvider::Tvmaze,
    })
}

fn fetch_anilist(query: &str) -> Option<MediaMetadata> {
    let gql = json!({
        "query": "query ($s: String) { Media(search: $s, type: ANIME) { title { romaji english } description(asHtml: false) seasonYear averageScore coverImage { large } bannerImage genres } }",
        "variables": { "s": query }
    });
    let val: Value = agent()
        .post("https://graphql.anilist.co")
        .set("Content-Type", "application/json")
        .send_json(gql)
        .ok()?
        .into_json()
        .ok()?;
    let m = val.pointer("/data/Media")?;
    let title = m
        .pointer("/title/english")
        .or_else(|| m.pointer("/title/romaji"))
        .and_then(Value::as_str)?
        .to_string();
    let overview = strip_html_tags(m.get("description").and_then(Value::as_str).unwrap_or(""));
    let year = m.get("seasonYear").and_then(Value::as_u64).map(|y| y as u16);
    let rating = m
        .get("averageScore")
        .and_then(Value::as_f64)
        .map(|s| (s / 10.0) as f32);
    let poster_url = m
        .pointer("/coverImage/large")
        .and_then(Value::as_str)
        .map(String::from);
    let backdrop_url = m.get("bannerImage").and_then(Value::as_str).map(String::from);
    let genres = m
        .get("genres")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    Some(MediaMetadata {
        title,
        overview,
        year,
        rating,
        poster_url,
        backdrop_url,
        genres,
        provider: MetadataProvider::AniList,
    })
}

pub fn search_opensubtitles(query: &str, lang: &str, api_key: &str) -> Vec<OnlineSubtitleHit> {
    if api_key.trim().is_empty() || query.trim().is_empty() {
        return Vec::new();
    }
    let url = format!(
        "https://api.opensubtitles.com/api/v1/subtitles?query={}&languages={}",
        url_encode(query),
        url_encode(lang)
    );
    let Ok(resp) = agent()
        .get(&url)
        .set("Api-Key", api_key)
        .set("User-Agent", "TMPlayerTV/1.29.12")
        .call()
    else {
        return Vec::new();
    };
    let Ok(val) = resp.into_json::<Value>() else {
        return Vec::new();
    };
    val.get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(12)
                .filter_map(|item| {
                    let attrs = item.get("attributes")?;
                    let file_id = attrs
                        .pointer("/files/0/file_id")?
                        .as_i64()?
                        .to_string();
                    let language = attrs.get("language").and_then(Value::as_str).unwrap_or("en").to_string();
                    let release = attrs.get("release").and_then(Value::as_str).unwrap_or("Subtitle").to_string();
                    Some(OnlineSubtitleHit {
                        file_id,
                        language,
                        release_name: release,
                        download_url: String::new(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn omdb_proxy_endpoint() -> &'static str {
    OMDB_PROXY_URL
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

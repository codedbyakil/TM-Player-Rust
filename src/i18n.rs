//! Full 22-language i18n catalog loader mirroring `core/.../i18n/Languages.kt`.
//! Loads flat JSON catalogs directly from APK assets (`assets/i18n/<tag>.json`).

use std::collections::HashMap;
use serde_json::Value;

#[derive(Debug, Clone, Copy)]
pub struct AppLanguage {
    pub tag: &'static str,
    pub endonym: &'static str,
    pub rtl: bool,
}

/// Exact 22 languages shipped by TMPlayer.
pub const ALL_LANGUAGES: [AppLanguage; 22] = [
    AppLanguage { tag: "en", endonym: "English", rtl: false },
    AppLanguage { tag: "es-419", endonym: "Español (Latinoamérica)", rtl: false },
    AppLanguage { tag: "pt-BR", endonym: "Português (Brasil)", rtl: false },
    AppLanguage { tag: "fr", endonym: "Français", rtl: false },
    AppLanguage { tag: "de", endonym: "Deutsch", rtl: false },
    AppLanguage { tag: "it", endonym: "Italiano", rtl: false },
    AppLanguage { tag: "pl", endonym: "Polski", rtl: false },
    AppLanguage { tag: "cs", endonym: "Čeština", rtl: false },
    AppLanguage { tag: "ru", endonym: "Русский", rtl: false },
    AppLanguage { tag: "uk", endonym: "Українська", rtl: false },
    AppLanguage { tag: "tr", endonym: "Türkçe", rtl: false },
    AppLanguage { tag: "id", endonym: "Bahasa Indonesia", rtl: false },
    AppLanguage { tag: "vi", endonym: "Tiếng Việt", rtl: false },
    AppLanguage { tag: "ar", endonym: "العربية", rtl: true },
    AppLanguage { tag: "fa", endonym: "فارسی", rtl: true },
    AppLanguage { tag: "zh-CN", endonym: "简体中文", rtl: false },
    AppLanguage { tag: "zh-TW", endonym: "繁體中文", rtl: false },
    AppLanguage { tag: "ja", endonym: "日本語", rtl: false },
    AppLanguage { tag: "ko", endonym: "한국어", rtl: false },
    AppLanguage { tag: "hi", endonym: "हिन्दी", rtl: false },
    AppLanguage { tag: "bn", endonym: "বাংলা", rtl: false },
    AppLanguage { tag: "ml", endonym: "മലയാളം", rtl: false },
];

pub fn find_language(tag: &str) -> Option<AppLanguage> {
    ALL_LANGUAGES
        .iter()
        .copied()
        .find(|l| l.tag.eq_ignore_ascii_case(tag))
}

/// Exact BCP-47 resolution from `Languages.kt`.
pub fn resolve_tag(saved: &str, system_tags: &[String]) -> &'static str {
    let s = saved.trim();
    if !s.is_empty() {
        if let Some(l) = find_language(s) {
            return l.tag;
        }
    }
    for sys in system_tags {
        if let Some(matched) = match_system_tag(sys) {
            return matched;
        }
    }
    "en"
}

pub fn match_system_tag(system_tag: &str) -> Option<&'static str> {
    let norm = system_tag.trim().replace('_', '-');
    let mut parts = norm.split('-').filter(|p| !p.is_empty());
    let first = parts.next()?.to_ascii_lowercase();
    let lang = match first.as_str() {
        "in" => "id",
        "iw" => "he",
        "ji" => "yi",
        other => other,
    };
    let rest: Vec<String> = parts.map(|p| p.to_string()).collect();
    let script = rest.iter().find(|p| p.len() == 4).map(|p| p.to_ascii_lowercase());
    let region = rest
        .iter()
        .find(|p| p.len() == 2 || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
        .map(|p| p.to_ascii_uppercase());

    match lang {
        "es" => Some("es-419"),
        "pt" => Some("pt-BR"),
        "zh" => match (script.as_deref(), region.as_deref()) {
            (Some("hans"), _) => Some("zh-CN"),
            (Some("hant"), _) => Some("zh-TW"),
            (_, None) | (_, Some("CN" | "SG" | "MY")) => Some("zh-CN"),
            (_, Some("TW" | "HK" | "MO")) => Some("zh-TW"),
            _ => None,
        },
        other => ALL_LANGUAGES.iter().find(|l| l.tag == other).map(|l| l.tag),
    }
}

pub struct I18n {
    pub active_tag: &'static str,
    pub rtl: bool,
    fallback: HashMap<String, String>,
    active: HashMap<String, String>,
}

impl I18n {
    pub fn empty() -> Self {
        Self {
            active_tag: "en",
            rtl: false,
            fallback: HashMap::new(),
            active: HashMap::new(),
        }
    }

    pub fn load_from_json(&mut self, tag: &'static str, en_json: &[u8], active_json: Option<&[u8]>) {
        self.fallback.clear();
        flatten_json_bytes(en_json, &mut self.fallback);
        self.active.clear();
        if tag != "en" {
            if let Some(bytes) = active_json {
                flatten_json_bytes(bytes, &mut self.active);
            }
        }
        self.active_tag = tag;
        self.rtl = find_language(tag).map(|l| l.rtl).unwrap_or(false);
    }

    /// Zero-allocation string lookup; falls back to English catalog, then `default`.
    #[inline]
    pub fn tr<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        if let Some(v) = self.active.get(key) {
            return v.as_str();
        }
        if let Some(v) = self.fallback.get(key) {
            return v.as_str();
        }
        default
    }

    /// Lookup for nested keys matching TMPlayer's `en.json` catalogs (e.g. `nav.home`).
    #[inline]
    pub fn get<'a>(&'a self, key: &str) -> Option<&'a str> {
        self.active
            .get(key)
            .or_else(|| self.fallback.get(key))
            .map(|s| s.as_str())
    }

    pub fn key_count(&self) -> usize {
        self.fallback.len()
    }
}

fn flatten_json_bytes(bytes: &[u8], out: &mut HashMap<String, String>) {
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };
    let mut prefix = String::with_capacity(64);
    flatten_value(&val, &mut prefix, out);
}

fn flatten_value(val: &Value, prefix: &mut String, out: &mut HashMap<String, String>) {
    match val {
        Value::Object(map) => {
            let saved_len = prefix.len();
            for (k, v) in map {
                if !prefix.is_empty() {
                    prefix.push('.');
                }
                prefix.push_str(k);
                flatten_value(v, prefix, out);
                prefix.truncate(saved_len);
            }
        }
        Value::String(s) => {
            out.insert(prefix.clone(), s.clone());
        }
        _ => {}
    }
}

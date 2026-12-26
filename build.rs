use std::env;
use std::fs;
use std::path::Path;

/// Reads Telegram API and optional metadata/subtitle keys at build time from
/// environment variables first, then `local.properties` at the workspace root.
/// Secrets are never hardcoded in source files.
fn main() {
    println!("cargo:rerun-if-changed=local.properties");
    for key in [
        "TG_API_ID",
        "TG_API_HASH",
        "TMDB_API_KEY",
        "OPENSUBTITLES_API_KEY",
        "OMDB_PROXY_URL",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }

    let props = read_local_properties(Path::new("local.properties"));

    let tg_api_id = lookup("TG_API_ID", &props).unwrap_or_else(|| "0".to_string());
    let tg_api_hash = lookup("TG_API_HASH", &props).unwrap_or_default();
    let tmdb_key = lookup("TMDB_API_KEY", &props).unwrap_or_default();
    let opensubs_key = lookup("OPENSUBTITLES_API_KEY", &props).unwrap_or_default();
    let omdb_proxy = lookup("OMDB_PROXY_URL", &props)
        .unwrap_or_else(|| "https://web.tmplayer.org/tmdb/omdb".to_string());

    println!("cargo:rustc-env=TM_TG_API_ID={tg_api_id}");
    println!("cargo:rustc-env=TM_TG_API_HASH={tg_api_hash}");
    println!("cargo:rustc-env=TM_TMDB_API_KEY={tmdb_key}");
    println!("cargo:rustc-env=TM_OPENSUBTITLES_API_KEY={opensubs_key}");
    println!("cargo:rustc-env=TM_OMDB_PROXY_URL={omdb_proxy}");

    // Link prebuilt libtdjson.so from app/src/main/jniLibs/<abi> when building for Android.
    let target = env::var("TARGET").unwrap_or_default();
    if let Some(abi) = match target.as_str() {
        "aarch64-linux-android" => Some("arm64-v8a"),
        "armv7-linux-androideabi" => Some("armeabi-v7a"),
        _ => None,
    } {
        let jni_dir = Path::new("app/src/main/jniLibs").join(abi);
        if jni_dir.join("libtdjson.so").is_file() {
            println!("cargo:rustc-link-search=native={}", jni_dir.display());
            println!("cargo:rustc-link-lib=dylib=tdjson");
        }
        // System NDK libraries required by EGL, GLESv2, ANativeWindow, AMediaCodec, and AAudio.
        println!("cargo:rustc-link-lib=EGL");
        println!("cargo:rustc-link-lib=GLESv2");
        println!("cargo:rustc-link-lib=android");
        println!("cargo:rustc-link-lib=log");
        println!("cargo:rustc-link-lib=mediandk");
        println!("cargo:rustc-link-lib=OpenSLES");
        if abi == "arm64-v8a" {
            // Link AAudio weakly via runtime dlopen fallback for API 23-25 compatibility;
            // OpenSL ES handles Android 6.0-7.1 TV boxes.
            println!("cargo:rustc-link-lib=dl");
        }
    }
}

fn lookup(key: &str, props: &[(String, String)]) -> Option<String> {
    if let Ok(val) = env::var(key) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    props
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn read_local_properties(path: &Path) -> Vec<(String, String)> {
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    contents
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return None;
            }
            let (k, v) = trimmed.split_once('=')?;
            let val = v.trim().trim_matches('"');
            Some((k.trim().to_string(), val.to_string()))
        })
        .collect()
}

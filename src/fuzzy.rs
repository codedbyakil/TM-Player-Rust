//! Forgiving typo-tolerant fuzzy matcher ported from `core/.../data/Fuzzy.kt`.
//! Handles accent folding, episode code normalization (`1x01`/`S1 E1` -> `s01e01`),
//! joined/split words, and bounded edit distance.

const EXACT_WORD: i32 = 100;
const PREFIX_WORD: i32 = 60;
const SUBSTRING_WORD: i32 = 30;
const TYPO_WORD: i32 = 20;
const WHOLE_QUERY_BONUS: i32 = 200;

pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = true;
    for ch in text.chars() {
        let folded = fold_char(ch);
        if folded.is_alphanumeric() {
            for lc in folded.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn match_tokens(text: &str) -> Vec<String> {
    let norm = normalize(text);
    let raw: Vec<&str> = norm.split(' ').filter(|s| !s.is_empty()).collect();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == "season" && i + 3 < raw.len() && raw[i + 2] == "episode" {
            if let Some(c) = fmt_ep(raw[i + 1], raw[i + 3]) {
                out.push(c);
                i += 4;
                continue;
            }
        }
        if i + 1 < raw.len() && raw[i].starts_with('s') && raw[i + 1].starts_with('e') {
            if let Some(c) = fmt_ep(&raw[i][1..], &raw[i + 1][1..]) {
                out.push(c);
                i += 2;
                continue;
            }
        }
        if let Some(c) = parse_single_ep_code(raw[i]) {
            out.push(c);
        } else {
            out.push(raw[i].to_string());
        }
        i += 1;
    }
    out
}

pub fn score(candidate: &str, query: &str) -> i32 {
    let q_words = match_tokens(query);
    if q_words.is_empty() {
        return 1;
    }
    let c_words = match_tokens(candidate);
    if c_words.is_empty() {
        return 0;
    }
    let c_joined = c_words.join(" ");
    let q_joined = q_words.join(" ");
    let c_compact: String = c_words.concat();

    let mut matched = 0usize;
    let mut total = 0i32;

    for qw in &q_words {
        let mut best = 0i32;
        for cw in &c_words {
            if cw == qw {
                best = EXACT_WORD;
                break;
            } else if cw.starts_with(qw.as_str()) {
                best = best.max(PREFIX_WORD);
            } else if cw.contains(qw.as_str()) {
                best = best.max(SUBSTRING_WORD);
            } else if qw.len() >= 4 && edit_distance_within(cw, qw, if qw.len() >= 7 { 2 } else { 1 }) {
                best = best.max(TYPO_WORD);
            }
        }
        if best == 0 && qw.len() >= 5 && c_compact.contains(qw.as_str()) {
            best = SUBSTRING_WORD;
        }
        if best > 0 {
            matched += 1;
            total += best;
        }
    }

    let required = (q_words.len() + 1) / 2;
    if matched < required {
        return 0;
    }
    if c_joined.contains(&q_joined) {
        total += WHOLE_QUERY_BONUS;
    }
    total
}

fn parse_single_ep_code(word: &str) -> Option<String> {
    if let Some((a, b)) = word.split_once('x') {
        return fmt_ep(a, b);
    }
    if let Some(rest) = word.strip_prefix('s') {
        if let Some((a, b)) = rest.split_once('e') {
            return fmt_ep(a, b);
        }
    }
    None
}

fn fmt_ep(s_str: &str, e_str: &str) -> Option<String> {
    if s_str.is_empty() || e_str.is_empty() || s_str.len() > 2 || e_str.len() > 3 {
        return None;
    }
    let s: u32 = s_str.parse().ok()?;
    let e: u32 = e_str.parse().ok()?;
    if s > 99 || e > 999 {
        return None;
    }
    Some(format!("s{s:02}e{e:02}"))
}

fn edit_distance_within(a: &str, b: &str, max_dist: usize) -> bool {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    if ab.len().abs_diff(bb.len()) > max_dist {
        return false;
    }
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut curr = vec![0usize; bb.len() + 1];
    for (i, &ac) in ab.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &bc) in bb.iter().enumerate() {
            let cost = if ac == bc { 0 } else { 1 };
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            row_min = row_min.min(curr[j + 1]);
        }
        if row_min > max_dist {
            return false;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bb.len()] <= max_dist
}

fn fold_char(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        'č' | 'ć' | 'Č' | 'Ć' => 'c',
        'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => 'z',
        'š' | 'ś' | 'Š' | 'Ś' => 's',
        'ł' | 'Ł' => 'l',
        'ř' | 'Ř' => 'r',
        other => other,
    }
}

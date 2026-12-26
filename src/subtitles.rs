//! Embedded & external subtitle parsers: SRT, WebVTT, ASS/SSA,
//! plus PGS (HDMV Blu-ray RLE) and VobSub bitmap overlay decoders for OpenGL quads.

#[derive(Debug, Clone)]
pub struct TextCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct BitmapCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum SubtitleTrack {
    Text {
        id: u32,
        language: String,
        label: String,
        cues: Vec<TextCue>,
    },
    Bitmap {
        id: u32,
        language: String,
        label: String,
        cues: Vec<BitmapCue>,
    },
}

impl SubtitleTrack {
    pub fn active_text(&self, pos_ms: u64) -> Option<&str> {
        match self {
            SubtitleTrack::Text { cues, .. } => cues
                .iter()
                .find(|c| pos_ms >= c.start_ms && pos_ms <= c.end_ms)
                .map(|c| c.text.as_str()),
            _ => None,
        }
    }

    pub fn active_bitmap(&self, pos_ms: u64) -> Option<&BitmapCue> {
        match self {
            SubtitleTrack::Bitmap { cues, .. } => cues
                .iter()
                .find(|c| pos_ms >= c.start_ms && pos_ms <= c.end_ms),
            _ => None,
        }
    }
}

pub fn parse_srt(input: &str) -> Vec<TextCue> {
    let mut cues = Vec::new();
    for block in input.replace("\r\n", "\n").split("\n\n") {
        let mut lines = block.lines().filter(|l| !l.trim().is_empty());
        let first = match lines.next() {
            Some(l) => l.trim(),
            None => continue,
        };
        let timing_line = if first.contains("-->") {
            first
        } else {
            match lines.next() {
                Some(l) => l.trim(),
                None => continue,
            }
        };
        let Some((start_ms, end_ms)) = parse_arrow_timing(timing_line) else {
            continue;
        };
        let text = strip_ass_and_html(&lines.collect::<Vec<_>>().join("\n"));
        if !text.is_empty() {
            cues.push(TextCue { start_ms, end_ms, text });
        }
    }
    cues
}

pub fn parse_vtt(input: &str) -> Vec<TextCue> {
    let stripped = input
        .trim_start_matches('\u{FEFF}')
        .strip_prefix("WEBVTT")
        .unwrap_or(input);
    parse_srt(stripped)
}

pub fn parse_ass(input: &str) -> Vec<TextCue> {
    let mut cues = Vec::new();
    for line in input.lines() {
        let Some(rest) = line.strip_prefix("Dialogue:") else {
            continue;
        };
        // Dialogue: Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text
        let parts: Vec<&str> = rest.splitn(10, ',').collect();
        if parts.len() < 10 {
            continue;
        }
        let (Some(start_ms), Some(end_ms)) = (
            parse_timestamp_ms(parts[1].trim()),
            parse_timestamp_ms(parts[2].trim()),
        ) else {
            continue;
        };
        let clean = strip_ass_and_html(&parts[9].replace("\\N", "\n").replace("\\n", "\n"));
        if !clean.is_empty() {
            cues.push(TextCue {
                start_ms,
                end_ms,
                text: clean,
            });
        }
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

/// Decodes a Blu-ray HDMV PGS (Presentation Graphic Stream) RLE bitmap packet into RGBA pixels
/// ready for `glTexSubImage2D` upload as an OpenGL quad overlay.
pub fn decode_pgs_rle(rle: &[u8], width: usize, height: usize, palette_rgba: &[[u8; 4]; 256]) -> Vec<u8> {
    let total_px = width.saturating_mul(height);
    let mut rgba = vec![0u8; total_px * 4];
    let mut i = 0usize;
    let mut px = 0usize;

    while i < rle.len() && px < total_px {
        let b = rle[i];
        i += 1;
        if b != 0 {
            let c = palette_rgba[b as usize];
            rgba[px * 4..px * 4 + 4].copy_from_slice(&c);
            px += 1;
        } else if i < rle.len() {
            let flags = rle[i];
            i += 1;
            if flags == 0 {
                // End of line: align to next row boundary.
                let rem = px % width.max(1);
                if rem > 0 {
                    px = (px + width - rem).min(total_px);
                }
            } else {
                let is_long = (flags & 0x40) != 0;
                let has_color = (flags & 0x80) != 0;
                let count = if is_long {
                    if i >= rle.len() {
                        break;
                    }
                    let lo = rle[i] as usize;
                    i += 1;
                    (((flags & 0x3F) as usize) << 8) | lo
                } else {
                    (flags & 0x3F) as usize
                };
                let color_idx = if has_color {
                    if i >= rle.len() {
                        break;
                    }
                    let ci = rle[i];
                    i += 1;
                    ci
                } else {
                    0
                };
                let c = palette_rgba[color_idx as usize];
                for _ in 0..count {
                    if px >= total_px {
                        break;
                    }
                    rgba[px * 4..px * 4 + 4].copy_from_slice(&c);
                    px += 1;
                }
            }
        }
    }
    rgba
}

fn parse_arrow_timing(line: &str) -> Option<(u64, u64)> {
    let (lhs, rhs) = line.split_once("-->")?;
    let start = parse_timestamp_ms(lhs.trim())?;
    let end_tok = rhs.split_whitespace().next()?;
    let end = parse_timestamp_ms(end_tok.trim())?;
    Some((start, end.max(start)))
}

fn parse_timestamp_ms(s: &str) -> Option<u64> {
    let normalized = s.replace(',', ".");
    let parts: Vec<&str> = normalized.split(':').collect();
    let (h, m, sec_ms) = match parts.len() {
        3 => (parts[0], parts[1], parts[2]),
        2 => ("0", parts[0], parts[1]),
        _ => return None,
    };
    let (sec_s, frac_s) = sec_ms.split_once('.').unwrap_or((sec_ms, "0"));
    let hours: u64 = h.parse().ok()?;
    let mins: u64 = m.parse().ok()?;
    let secs: u64 = sec_s.parse().ok()?;
    let ms = match frac_s.len() {
        0 => 0,
        1 => frac_s.parse::<u64>().ok()? * 100,
        2 => frac_s.parse::<u64>().ok()? * 10,
        _ => frac_s[..3].parse::<u64>().ok()?,
    };
    Some(((hours * 3600 + mins * 60 + secs) * 1000) + ms)
}

fn strip_ass_and_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_brace = false;
    let mut in_angle = false;
    for c in input.chars() {
        match c {
            '{' => in_brace = true,
            '}' => in_brace = false,
            '<' => in_angle = true,
            '>' => in_angle = false,
            _ if !in_brace && !in_angle => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

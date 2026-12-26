//! Uncompressed ZIP/ZIP64 and RAR v4/v5 byte-offset reader ported cleanly from
//! `core/.../data/ZipArchive.kt` and `RarArchive.kt`.
//! Reads headers only; never extracts to disk and never panics on untrusted input.

use crate::tdlib::is_video_extension;

pub trait ArchiveSource {
    fn size(&self) -> u64;
    fn read_at(&mut self, offset: u64, len: usize) -> Option<Vec<u8>>;
}

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub name: String,
    pub method: u16,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub header_offset: u64,
    pub data_start: Option<u64>,
    pub encrypted: bool,
    pub split_before: bool,
    pub split_after: bool,
}

impl ArchiveEntry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    pub fn streamable(&self) -> bool {
        self.method == 0
            && !self.encrypted
            && !self.is_dir()
            && self.compressed_size == self.uncompressed_size
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveSlice {
    pub start: u64,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveVerdict {
    Playable {
        entry_name: String,
        slices: Vec<ArchiveSlice>,
        rar: bool,
        videos_count: usize,
        missing_part: u32,
    },
    Compressed { rar: bool },
    Encrypted { rar: bool },
    TooLarge { rar: bool },
    NoVideo { rar: bool },
    Unreadable { rar: bool },
    FirstVolumeMissing,
    EndMissing,
}

pub const ZIP_MAX_ENTRIES: usize = 20_000;
pub const ZIP_MAX_DIRECTORY: u64 = 16 * 1024 * 1024;
pub const RAR_MAX_BLOCKS: usize = 200;
pub const RAR_MAX_HEADER: u64 = 1024 * 1024;

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_EOCD64: u32 = 0x0606_4b50;
const SIG_LOCATOR64: u32 = 0x0706_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_LOCAL: u32 = 0x0403_4b50;
const EOCD_MIN: usize = 22;
const MAX_COMMENT: usize = 65_535;

const RAR4_SIG: [u8; 7] = [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x00];
const RAR5_SIG: [u8; 8] = [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0x01, 0x00];

pub fn inspect_archive(src: &mut dyn ArchiveSource) -> ArchiveVerdict {
    let head = src.read_at(0, 8).unwrap_or_default();
    if head.starts_with(&RAR5_SIG) || head.starts_with(&RAR4_SIG) {
        return inspect_rar(src, &head);
    }
    inspect_zip(src)
}

fn inspect_zip(src: &mut dyn ArchiveSource) -> ArchiveVerdict {
    let total = src.size();
    if total < EOCD_MIN as u64 {
        return ArchiveVerdict::Unreadable { rar: false };
    }
    let tail_len = total.min((EOCD_MIN + MAX_COMMENT) as u64) as usize;
    let tail_start = total - tail_len as u64;
    let Some(tail) = src.read_at(tail_start, tail_len) else {
        return ArchiveVerdict::Unreadable { rar: false };
    };
    let Some(at) = find_eocd(&tail) else {
        let head = src.read_at(0, 4).unwrap_or_default();
        return if head.len() >= 4 && (u32_le(&head, 0) == SIG_LOCAL || u32_le(&head, 0) == SIG_EOCD) {
            ArchiveVerdict::EndMissing
        } else {
            ArchiveVerdict::Unreadable { rar: false }
        };
    };

    let mut entry_count = u16_le(&tail, at + 10) as u64;
    let mut dir_size = u32_le(&tail, at + 12) as u64;
    let mut dir_offset = u32_le(&tail, at + 16) as u64;

    if entry_count == 0xFFFF || dir_size == 0xFFFF_FFFF || dir_offset == 0xFFFF_FFFF {
        let loc_pos = tail_start.saturating_add(at as u64).saturating_sub(20);
        if let Some(loc) = src.read_at(loc_pos, 20) {
            if loc.len() == 20 && u32_le(&loc, 0) == SIG_LOCATOR64 {
                let eocd64_off = u64_le(&loc, 8);
                if let Some(e64) = src.read_at(eocd64_off, 56) {
                    if e64.len() >= 56 && u32_le(&e64, 0) == SIG_EOCD64 {
                        entry_count = u64_le(&e64, 32);
                        dir_size = u64_le(&e64, 40);
                        dir_offset = u64_le(&e64, 48);
                    }
                }
            }
        }
    }

    if entry_count as usize > ZIP_MAX_ENTRIES || dir_size > ZIP_MAX_DIRECTORY {
        return ArchiveVerdict::TooLarge { rar: false };
    }
    if dir_offset.saturating_add(dir_size) > total {
        return ArchiveVerdict::Unreadable { rar: false };
    }
    let Some(cd) = src.read_at(dir_offset, dir_size as usize) else {
        return ArchiveVerdict::Unreadable { rar: false };
    };

    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 46 <= cd.len() && entries.len() < ZIP_MAX_ENTRIES {
        if u32_le(&cd, pos) != SIG_CENTRAL {
            break;
        }
        let flags = u16_le(&cd, pos + 8);
        let method = u16_le(&cd, pos + 10);
        let mut comp = u32_le(&cd, pos + 20) as u64;
        let mut uncomp = u32_le(&cd, pos + 24) as u64;
        let name_len = u16_le(&cd, pos + 28) as usize;
        let extra_len = u16_le(&cd, pos + 30) as usize;
        let comment_len = u16_le(&cd, pos + 32) as usize;
        let mut hdr_off = u32_le(&cd, pos + 42) as u64;
        if pos + 46 + name_len + extra_len + comment_len > cd.len() {
            break;
        }
        let name = String::from_utf8_lossy(&cd[pos + 46..pos + 46 + name_len]).into_owned();
        let extra = &cd[pos + 46 + name_len..pos + 46 + name_len + extra_len];
        parse_zip64_extra(extra, &mut uncomp, &mut comp, &mut hdr_off);
        entries.push(ArchiveEntry {
            name,
            method,
            compressed_size: comp,
            uncompressed_size: uncomp,
            header_offset: hdr_off,
            data_start: None,
            encrypted: (flags & 1) != 0,
            split_before: false,
            split_after: false,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }

    pick_best_video(src, &entries, false)
}

fn inspect_rar(src: &mut dyn ArchiveSource, head: &[u8]) -> ArchiveVerdict {
    if head.starts_with(&RAR5_SIG) {
        inspect_rar5(src)
    } else {
        inspect_rar4(src)
    }
}

fn inspect_rar4(src: &mut dyn ArchiveSource) -> ArchiveVerdict {
    let total = src.size();
    let mut off = RAR4_SIG.len() as u64;
    let mut entries = Vec::new();
    for _ in 0..RAR_MAX_BLOCKS {
        if off + 7 > total {
            break;
        }
        let Some(hdr) = src.read_at(off, 7) else {
            return ArchiveVerdict::Unreadable { rar: true };
        };
        let btype = hdr[2];
        let flags = u16_le(&hdr, 3);
        let h_size = u16_le(&hdr, 5) as u64;
        if h_size < 7 || h_size > RAR_MAX_HEADER || off + h_size > total {
            return ArchiveVerdict::Unreadable { rar: true };
        }
        if btype == 0x73 && (flags & 0x0080) != 0 {
            return ArchiveVerdict::Encrypted { rar: true };
        }
        let mut add_size = 0u64;
        if btype == 0x74 {
            let Some(full) = src.read_at(off, h_size as usize) else {
                return ArchiveVerdict::Unreadable { rar: true };
            };
            if full.len() < 32 {
                return ArchiveVerdict::Unreadable { rar: true };
            }
            let mut pack = u32_le(&full, 7) as u64;
            let mut unp = u32_le(&full, 11) as u64;
            let name_size = u16_le(&full, 26) as usize;
            let method = full[25];
            let mut name_pos = 32usize;
            if (flags & 0x0100) != 0 && full.len() >= 40 {
                pack |= (u32_le(&full, 32) as u64) << 32;
                unp |= (u32_le(&full, 36) as u64) << 32;
                name_pos = 40;
            }
            add_size = pack;
            let name_end = (name_pos + name_size).min(full.len());
            let name = String::from_utf8_lossy(&full[name_pos..name_end]).into_owned();
            // RAR4 method 0x30 (48) == STORE (uncompressed).
            entries.push(ArchiveEntry {
                name,
                method: if method == 0x30 { 0 } else { method as u16 },
                compressed_size: pack,
                uncompressed_size: unp,
                header_offset: off,
                data_start: Some(off + h_size),
                encrypted: (flags & 0x04) != 0,
                split_before: (flags & 0x01) != 0,
                split_after: (flags & 0x02) != 0,
            });
        } else if (flags & 0x8000) != 0 && h_size >= 11 {
            if let Some(full) = src.read_at(off, 11) {
                add_size = u32_le(&full, 7) as u64;
            }
        }
        off = off.saturating_add(h_size).saturating_add(add_size);
        if btype == 0x7B {
            break;
        }
    }
    pick_best_video(src, &entries, true)
}

fn inspect_rar5(src: &mut dyn ArchiveSource) -> ArchiveVerdict {
    let total = src.size();
    let mut off = RAR5_SIG.len() as u64;
    let mut entries = Vec::new();
    for _ in 0..RAR_MAX_BLOCKS {
        if off + 7 > total {
            break;
        }
        let Some(probe) = src.read_at(off, 64.min((total - off) as usize)) else {
            return ArchiveVerdict::Unreadable { rar: true };
        };
        let mut cur = VintCursor::new(&probe, 4); // skip CRC32
        let Some(h_size) = cur.next() else { break };
        let h_start = off + 4 + (cur.pos - 4) as u64;
        if h_size > RAR_MAX_HEADER || h_start + h_size > total {
            return ArchiveVerdict::Unreadable { rar: true };
        }
        let Some(hbuf) = src.read_at(h_start, h_size as usize) else {
            return ArchiveVerdict::Unreadable { rar: true };
        };
        let mut hc = VintCursor::new(&hbuf, 0);
        let Some(htype) = hc.next() else { break };
        let Some(hflags) = hc.next() else { break };
        let _extra_size = if (hflags & 0x01) != 0 { hc.next().unwrap_or(0) } else { 0 };
        let data_size = if (hflags & 0x02) != 0 { hc.next().unwrap_or(0) } else { 0 };
        let data_start = h_start + h_size;

        if htype == 4 {
            return ArchiveVerdict::Encrypted { rar: true };
        }
        if htype == 2 {
            // File header
            let file_flags = hc.next().unwrap_or(0);
            let unp_size = hc.next().unwrap_or(0);
            let _attrs = hc.next().unwrap_or(0);
            if (file_flags & 0x02) != 0 {
                let _ = hc.next_bytes(4); // mtime
            }
            if (file_flags & 0x04) != 0 {
                let _ = hc.next_bytes(4); // data CRC32
            }
            let comp_info = hc.next().unwrap_or(0);
            let _host_os = hc.next().unwrap_or(0);
            let name_len = hc.next().unwrap_or(0) as usize;
            let name = hc
                .next_bytes(name_len)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            // RAR5 compression method bits 7..10; 0 == STORE.
            let method = ((comp_info >> 7) & 0x07) as u16;
            entries.push(ArchiveEntry {
                name,
                method,
                compressed_size: data_size,
                uncompressed_size: unp_size,
                header_offset: off,
                data_start: Some(data_start),
                encrypted: false,
                split_before: (hflags & 0x08) != 0,
                split_after: (hflags & 0x10) != 0,
            });
        }
        off = data_start.saturating_add(data_size);
        if htype == 5 {
            break;
        }
    }
    pick_best_video(src, &entries, true)
}

fn pick_best_video(src: &mut dyn ArchiveSource, entries: &[ArchiveEntry], rar: bool) -> ArchiveVerdict {
    let videos: Vec<&ArchiveEntry> = entries
        .iter()
        .filter(|e| !e.is_dir() && is_video_extension(&e.name))
        .collect();
    if videos.is_empty() {
        return ArchiveVerdict::NoVideo { rar };
    }
    if let Some(best) = videos
        .iter()
        .filter(|e| e.streamable())
        .max_by_key(|e| e.uncompressed_size)
    {
        if best.split_before {
            return ArchiveVerdict::FirstVolumeMissing;
        }
        let data_start = if let Some(ds) = best.data_start {
            ds
        } else {
            // Read ZIP local header to compute exact payload start offset.
            let Some(lh) = src.read_at(best.header_offset, 30) else {
                return ArchiveVerdict::Unreadable { rar };
            };
            if lh.len() < 30 || u32_le(&lh, 0) != SIG_LOCAL {
                return ArchiveVerdict::Unreadable { rar };
            }
            let nlen = u16_le(&lh, 26) as u64;
            let elen = u16_le(&lh, 28) as u64;
            best.header_offset + 30 + nlen + elen
        };
        return ArchiveVerdict::Playable {
            entry_name: best.name.clone(),
            slices: vec![ArchiveSlice {
                start: data_start,
                length: best.uncompressed_size,
            }],
            rar,
            videos_count: videos.len(),
            missing_part: if best.split_after { 2 } else { 0 },
        };
    }
    if videos.iter().any(|e| e.encrypted) {
        ArchiveVerdict::Encrypted { rar }
    } else {
        ArchiveVerdict::Compressed { rar }
    }
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < EOCD_MIN {
        return None;
    }
    let mut i = tail.len() - EOCD_MIN;
    loop {
        if u32_le(tail, i) == SIG_EOCD {
            let comment_len = u16_le(tail, i + 20) as usize;
            if i + EOCD_MIN + comment_len == tail.len() {
                return Some(i);
            }
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    None
}

fn parse_zip64_extra(extra: &[u8], uncomp: &mut u64, comp: &mut u64, hdr_off: &mut u64) {
    let mut p = 0usize;
    while p + 4 <= extra.len() {
        let id = u16_le(extra, p);
        let sz = u16_le(extra, p + 2) as usize;
        p += 4;
        if p + sz > extra.len() {
            break;
        }
        if id == 0x0001 {
            let mut ep = p;
            if *uncomp == 0xFFFF_FFFF && ep + 8 <= p + sz {
                *uncomp = u64_le(extra, ep);
                ep += 8;
            }
            if *comp == 0xFFFF_FFFF && ep + 8 <= p + sz {
                *comp = u64_le(extra, ep);
                ep += 8;
            }
            if *hdr_off == 0xFFFF_FFFF && ep + 8 <= p + sz {
                *hdr_off = u64_le(extra, ep);
            }
            break;
        }
        p += sz;
    }
}

struct VintCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> VintCursor<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    fn next(&mut self) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            out |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                return Some(out);
            }
        }
        None
    }

    fn next_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        if end > self.data.len() {
            return None;
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Some(s)
    }
}

#[inline]
fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
#[inline]
fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
#[inline]
fn u64_le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([
        b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7],
    ])
}

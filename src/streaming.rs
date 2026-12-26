//! Exact port of TMPlayer's `DownloadWindow`, `LowStorageWindow`, and `TdByteWindow`
//! streaming & seek-matrix arithmetic (`core/.../player/DownloadWindow.kt`).

use crate::config::CacheMode;
use crate::tdlib::{FileProgress, TdClientHandle, TdCommand};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

/// Pure window math matching `DownloadWindow.kt` byte-for-byte.
pub struct DownloadWindow;

impl DownloadWindow {
    pub const WAKE_AWAY_MS: u64 = 30_000;
    pub const NUDGE_IDLE_MS: u64 = 8_000;
    pub const MAX_IDLE_ASKS: u32 = 3;
    pub const FORWARD_SLACK_BYTES: u64 = 4 * 1024 * 1024;

    /// Readable contiguous bytes starting at `position`, or 0 when not yet on disk.
    pub fn available_at(
        position: u64,
        size: u64,
        download_offset: u64,
        downloaded_prefix_size: u64,
        completed: bool,
    ) -> u64 {
        if completed {
            return size.saturating_sub(position);
        }
        let window_end = download_offset.saturating_add(downloaded_prefix_size);
        if position < download_offset || position >= window_end {
            return 0;
        }
        window_end - position
    }

    /// Whether TDLib's active download must be restarted/moved to `position`.
    pub fn needs_restart(
        position: u64,
        download_offset: u64,
        downloaded_prefix_size: u64,
        active: bool,
        completed: bool,
    ) -> bool {
        if completed {
            return false;
        }
        if position < download_offset {
            return true;
        }
        let window_end = download_offset.saturating_add(downloaded_prefix_size);
        if position > window_end.saturating_add(Self::FORWARD_SLACK_BYTES) {
            return true;
        }
        !active && position >= window_end
    }

    pub fn probe_ready(start: u64, end: u64, target: u64, ready_bytes: u64) -> u64 {
        let at = target.clamp(start, end);
        end.min(at.saturating_add(ready_bytes)).saturating_sub(start)
    }

    pub fn should_reask(idle_ms: u64, asked: u32, link_changed: bool) -> bool {
        if link_changed {
            return true;
        }
        if asked >= Self::MAX_IDLE_ASKS {
            return false;
        }
        idle_ms >= Self::NUDGE_IDLE_MS * (asked as u64 + 1)
    }

    pub fn wake_needs_reconnect(away_ms: u64, since_last_wake_ms: u64, flowing: bool) -> bool {
        !flowing && away_ms > Self::WAKE_AWAY_MS && since_last_wake_ms > Self::WAKE_AWAY_MS
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

impl ByteRange {
    pub const fn len(self) -> u64 {
        self.end.saturating_sub(self.start)
    }
}

#[derive(Debug, Clone)]
pub struct WindowRequest {
    pub limit: u64,
    pub delete_first: bool,
    pub ranges: Vec<ByteRange>,
}

/// Strictly bounded sliding window for 512MB RAM / 8GB storage Android TV sticks.
pub struct LowStorageWindow;

impl LowStorageWindow {
    pub const WINDOW_BYTES: u64 = 64 * 1024 * 1024;
    pub const MIN_WINDOW_BYTES: u64 = 16 * 1024 * 1024;
    pub const BACK_BYTES: u64 = 2 * 1024 * 1024;
    pub const ALIGN_BYTES: u64 = 1024 * 1024;
    pub const ROLL_MARGIN_BYTES: u64 = 4 * 1024 * 1024;
    pub const SLACK_BYTES: u64 = 16 * 1024 * 1024;
    pub const INDEX_TAIL_BYTES: u64 = 8 * 1024 * 1024;
    pub const MAX_INDEX_BYTES: u64 = 32 * 1024 * 1024;
    pub const HEADROOM_BYTES: u64 = 128 * 1024 * 1024;

    pub fn window_bytes(free_bytes: u64, configured_limit: u64) -> u64 {
        let cap = configured_limit.clamp(Self::MIN_WINDOW_BYTES, 200 * 1024 * 1024);
        free_bytes
            .saturating_sub(Self::HEADROOM_BYTES)
            .saturating_sub(Self::BACK_BYTES)
            .clamp(Self::MIN_WINDOW_BYTES, cap)
    }

    pub fn roll_start(position: u64) -> u64 {
        let back = position.saturating_sub(Self::BACK_BYTES);
        back - (back % Self::ALIGN_BYTES)
    }

    pub fn near_the_end(position: u64, size: u64, index_start: Option<u64>) -> bool {
        if size == 0 || position >= size {
            return false;
        }
        if let Some(idx) = index_start {
            if idx < size && size - idx <= Self::MAX_INDEX_BYTES && position >= idx {
                return true;
            }
        }
        size - position <= Self::INDEX_TAIL_BYTES
    }

    pub fn merge_ranges(mut ranges: Vec<ByteRange>) -> Vec<ByteRange> {
        ranges.retain(|r| r.end > r.start);
        ranges.sort_by_key(|r| r.start);
        let mut out: Vec<ByteRange> = Vec::with_capacity(ranges.len());
        for r in ranges {
            if let Some(last) = out.last_mut() {
                if r.start <= last.end {
                    last.end = last.end.max(r.end);
                    continue;
                }
            }
            out.push(r);
        }
        out
    }

    pub fn bytes_covered(ranges: &[ByteRange]) -> u64 {
        Self::merge_ranges(ranges.to_vec()).iter().map(|r| r.len()).sum()
    }

    pub fn plan(
        ranges: &[ByteRange],
        offset: u64,
        size: u64,
        window: u64,
        roll: bool,
    ) -> WindowRequest {
        let end = if size > 0 {
            size.min(offset.saturating_add(window))
        } else {
            offset.saturating_add(window)
        };
        let limit = end.saturating_sub(offset).max(1);
        let wanted = ByteRange { start: offset, end };
        if roll {
            return WindowRequest {
                limit,
                delete_first: true,
                ranges: vec![wanted],
            };
        }
        let mut all = ranges.to_vec();
        all.push(wanted);
        let merged = Self::merge_ranges(all);
        let budget = window.saturating_add(Self::SLACK_BYTES);
        if merged.iter().map(|r| r.len()).sum::<u64>() <= budget {
            return WindowRequest {
                limit,
                delete_first: false,
                ranges: merged,
            };
        }
        WindowRequest {
            limit,
            delete_first: true,
            ranges: vec![wanted],
        }
    }

    pub fn should_roll(position: u64, ranges: &[ByteRange], size: u64) -> bool {
        let merged = Self::merge_ranges(ranges.to_vec());
        let Some(here) = merged.iter().find(|r| position >= r.start && position < r.end) else {
            return false;
        };
        if size > 0 && here.end >= size {
            return false;
        }
        position >= here.end.saturating_sub(Self::ROLL_MARGIN_BYTES)
    }
}

/// Active random-access byte window backing `AMediaDataSource` and archive streaming.
/// Optional slice offset/length allows transparent playback inside uncompressed ZIP/RAR archives.
pub struct TdByteWindow {
    td: TdClientHandle,
    pub file_id: i32,
    pub total_size: u64,
    pub slice_offset: u64,
    pub slice_size: Option<u64>,
    pub cache_mode: CacheMode,
    pub window_budget: u64,
    ranges: Vec<ByteRange>,
    cached_file: Option<(String, File)>,
    read_ahead_buf: Vec<u8>,
    read_ahead_start: u64,
    read_ahead_len: usize,
    last_speed_bytes: u64,
    last_speed_check: Instant,
    pub bytes_per_sec: f64,
    pub buffered_ranges: Vec<(f32, f32)>,
}

impl TdByteWindow {
    const READ_AHEAD_CAP: usize = 256 * 1024;

    pub fn new(
        td: TdClientHandle,
        file_id: i32,
        total_size: u64,
        cache_mode: CacheMode,
        window_budget: u64,
    ) -> Self {
        Self {
            td,
            file_id,
            total_size,
            slice_offset: 0,
            slice_size: None,
            cache_mode,
            window_budget: window_budget.max(LowStorageWindow::MIN_WINDOW_BYTES),
            ranges: Vec::new(),
            cached_file: None,
            read_ahead_buf: vec![0u8; Self::READ_AHEAD_CAP],
            read_ahead_start: 0,
            read_ahead_len: 0,
            last_speed_bytes: 0,
            last_speed_check: Instant::now(),
            bytes_per_sec: 0.0,
            buffered_ranges: Vec::new(),
        }
    }

    pub fn with_slice(mut self, offset: u64, len: u64) -> Self {
        self.slice_offset = offset;
        self.slice_size = Some(len);
        self
    }

    pub fn effective_size(&self) -> u64 {
        self.slice_size.unwrap_or(self.total_size)
    }

    /// Reads bytes at logical `offset` (blocking until TDLib delivers them or timeout).
    /// Used directly by `AMediaDataSource_setReadAt` and ZIP/RAR header readers.
    pub fn read_at(&mut self, logical_offset: u64, out: &mut [u8]) -> usize {
        if out.is_empty() {
            return 0;
        }
        let max_size = self.effective_size();
        if max_size > 0 && logical_offset >= max_size {
            return 0;
        }
        let abs_offset = self.slice_offset.saturating_add(logical_offset);
        let to_read = if max_size > 0 {
            out.len().min((max_size - logical_offset) as usize)
        } else {
            out.len()
        };

        // Fast path: serve small demuxer reads (Matroska EBML / MP4 boxes) from read-ahead buffer.
        if self.read_ahead_len > 0 {
            let ra_end = self.read_ahead_start + self.read_ahead_len as u64;
            if abs_offset >= self.read_ahead_start && abs_offset < ra_end {
                let start_in_buf = (abs_offset - self.read_ahead_start) as usize;
                let avail = self.read_ahead_len - start_in_buf;
                let n = avail.min(to_read);
                out[..n].copy_from_slice(&self.read_ahead_buf[start_in_buf..start_in_buf + n]);
                return n;
            }
        }

        let started = Instant::now();
        let mut last_progress_at = Instant::now();
        let mut asked_restarts: u32 = 0;

        loop {
            let prog = self.td.file_snapshot(self.file_id);
            if let Some(ref p) = prog {
                self.update_metrics(p);
                if p.size > 0 {
                    self.total_size = p.size;
                }
                let avail = DownloadWindow::available_at(
                    abs_offset,
                    self.total_size,
                    p.download_offset,
                    p.downloaded_prefix_size,
                    p.completed,
                );
                if avail > 0 && !p.local_path.is_empty() {
                    if let Some(n) = self.read_from_local(&p.local_path, abs_offset, &mut out[..to_read]) {
                        // In RollingStream mode, roll the window forward near its end.
                        if self.cache_mode == CacheMode::RollingStream
                            && LowStorageWindow::should_roll(abs_offset, &self.ranges, self.total_size)
                        {
                            self.request_range(LowStorageWindow::roll_start(abs_offset), true);
                        }
                        return n;
                    }
                }
                if DownloadWindow::needs_restart(
                    abs_offset,
                    p.download_offset,
                    p.downloaded_prefix_size,
                    p.downloading_active,
                    p.completed,
                ) {
                    self.request_range(abs_offset, false);
                    last_progress_at = Instant::now();
                } else {
                    let idle_ms = last_progress_at.elapsed().as_millis() as u64;
                    if DownloadWindow::should_reask(idle_ms, asked_restarts, false) {
                        asked_restarts += 1;
                        self.request_range(abs_offset, false);
                    }
                }
            } else {
                self.request_range(abs_offset, false);
            }

            if started.elapsed() > Duration::from_secs(20) {
                return 0;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    fn request_range(&mut self, offset: u64, roll: bool) {
        let aligned = offset - (offset % (64 * 1024));
        match self.cache_mode {
            CacheMode::RollingStream => {
                let req = LowStorageWindow::plan(
                    &self.ranges,
                    aligned,
                    self.total_size,
                    self.window_budget,
                    roll,
                );
                if req.delete_first {
                    self.cached_file = None;
                    self.td.send(TdCommand::DeleteFile { file_id: self.file_id });
                }
                self.ranges = req.ranges;
                self.td.send(TdCommand::DownloadFile {
                    file_id: self.file_id,
                    priority: 32,
                    offset: aligned,
                    limit: req.limit,
                    synchronous: false,
                });
            }
            CacheMode::DownloadWhilePlaying => {
                // Keep persistent download on disk; limit=0 fetches remainder from target offset.
                self.td.send(TdCommand::DownloadFile {
                    file_id: self.file_id,
                    priority: 32,
                    offset: aligned,
                    limit: 0,
                    synchronous: false,
                });
            }
        }
    }

    fn read_from_local(&mut self, path: &str, abs_offset: u64, out: &mut [u8]) -> Option<usize> {
        let need_open = self
            .cached_file
            .as_ref()
            .map(|(p, _)| p != path)
            .unwrap_or(true);
        if need_open {
            let f = File::open(path).ok()?;
            self.cached_file = Some((path.to_string(), f));
        }
        let (_, file) = self.cached_file.as_mut()?;
        file.seek(SeekFrom::Start(abs_offset)).ok()?;

        // Populate read-ahead buffer for small requests to eliminate syscall storms.
        if out.len() < Self::READ_AHEAD_CAP / 2 {
            let n = file.read(&mut self.read_ahead_buf).ok()?;
            if n == 0 {
                return None;
            }
            self.read_ahead_start = abs_offset;
            self.read_ahead_len = n;
            let copy_n = n.min(out.len());
            out[..copy_n].copy_from_slice(&self.read_ahead_buf[..copy_n]);
            return Some(copy_n);
        }

        let n = file.read(out).ok()?;
        (n > 0).then_some(n)
    }

    fn update_metrics(&mut self, p: &FileProgress) {
        let elapsed = self.last_speed_check.elapsed().as_secs_f64();
        if elapsed >= 0.4 {
            let delta = p.downloaded_size.saturating_sub(self.last_speed_bytes) as f64;
            let inst = delta / elapsed;
            self.bytes_per_sec = if self.bytes_per_sec <= 0.0 {
                inst
            } else {
                self.bytes_per_sec * 0.6 + inst * 0.4
            };
            self.last_speed_bytes = p.downloaded_size;
            self.last_speed_check = Instant::now();
        }
        if p.size > 0 {
            let s = (p.download_offset as f32 / p.size as f32).clamp(0.0, 1.0);
            let e = ((p.download_offset + p.downloaded_prefix_size) as f32 / p.size as f32)
                .clamp(s, 1.0);
            self.buffered_ranges.clear();
            if p.completed {
                self.buffered_ranges.push((0.0, 1.0));
            } else if e > s {
                self.buffered_ranges.push((s, e));
            }
        }
    }

    pub fn close(&mut self) {
        self.cached_file = None;
        if self.cache_mode == CacheMode::RollingStream {
            self.td.send(TdCommand::CancelDownload {
                file_id: self.file_id,
                only_if_pending: false,
            });
        }
    }
}

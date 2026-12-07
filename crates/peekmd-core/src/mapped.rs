//! Read-mostly view of huge files: a memory map plus a *sparse* line index built on a
//! background thread.
//!
//! Only every `CHECKPOINT`-th line start is stored (8 bytes per 128 lines, ~0.6 MB for a
//! 10-million-line file). Line N is found by jumping to checkpoint N/128 and skipping at most 127
//! newlines with `memchr`, which touches only a few KB of the map. The UI reads only the lines in
//! the viewport; nothing ever walks the whole file on the UI thread.

use crate::encoding::{self, TextEncoding};
use memmap2::Mmap;
use parking_lot::RwLock;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

pub const CHECKPOINT: u64 = 128;
/// Longest line we ever hand to the shaper. Longer lines are shown truncated (with a marker).
pub const MAX_DISPLAY_LINE: usize = 16 * 1024;
const INDEX_CHUNK: usize = 8 << 20;

struct IndexState {
    /// checkpoints[k] = byte offset of the start of line k*CHECKPOINT
    checkpoints: Vec<u64>,
    /// Number of '\n' seen in [0, scanned_to)
    newlines: u64,
    scanned_to: u64,
}

pub struct MappedFile {
    path: PathBuf,
    map: RwLock<Arc<Mmap>>,
    index: RwLock<IndexState>,
    done: AtomicBool,
    generation: AtomicU64,
    pub encoding: TextEncoding,
}

fn open_shared(path: &Path) -> io::Result<File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE: a log writer keeps appending.
        o.share_mode(0x1 | 0x2 | 0x4);
    }
    o.open(path)
}

fn map_file(path: &Path) -> io::Result<Mmap> {
    let f = open_shared(path)?;
    // SAFETY: the file may change under us (that's what tail-follow is for). All reads go
    // through bounds-checked slices of the current map, and we never hand out &str without
    // validating it, so a concurrent writer can only make us show stale or odd text.
    unsafe { Mmap::map(&f) }
}

impl MappedFile {
    /// Map the file and start indexing on a background thread. Returns immediately.
    pub fn open(path: &Path) -> io::Result<Arc<Self>> {
        let map = map_file(path)?;
        let head = &map[..map.len().min(64 * 1024)];
        let encoding = encoding::detect(head, map.len() <= 64 * 1024);
        let mf = Arc::new(MappedFile {
            path: path.to_path_buf(),
            map: RwLock::new(Arc::new(map)),
            index: RwLock::new(IndexState { checkpoints: vec![0], newlines: 0, scanned_to: 0 }),
            done: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            encoding,
        });
        Self::spawn_indexer(&mf);
        Ok(mf)
    }

    /// Synchronous variant for tests and benchmarks.
    pub fn open_blocking(path: &Path) -> io::Result<Arc<Self>> {
        let mf = Self::open(path)?;
        while !mf.is_indexed() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(mf)
    }

    fn spawn_indexer(this: &Arc<Self>) {
        let weak = Arc::downgrade(this);
        let generation = this.generation.load(Ordering::Acquire);
        this.done.store(false, Ordering::Release);
        std::thread::Builder::new()
            .name("peekmd-index".into())
            .spawn(move || index_worker(weak, generation))
            .ok();
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn len(&self) -> u64 {
        self.map.read().len() as u64
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn is_indexed(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
    /// Fraction of the file indexed so far (0..=1).
    pub fn index_progress(&self) -> f32 {
        let len = self.len().max(1);
        (self.index.read().scanned_to as f64 / len as f64).min(1.0) as f32
    }
    pub fn bytes(&self) -> Arc<Mmap> {
        self.map.read().clone()
    }

    /// Lines known so far. When indexing is finished this is the exact line count
    /// (a trailing newline produces a final empty line, like every editor shows it).
    pub fn line_count(&self) -> u64 {
        let ix = self.index.read();
        ix.newlines + 1
    }

    /// Byte offset where line `line` starts, if indexing has reached it.
    pub fn line_start(&self, line: u64) -> Option<u64> {
        if line == 0 {
            return Some(0);
        }
        let (cp_off, skip, scanned) = {
            let ix = self.index.read();
            if line > ix.newlines {
                return None;
            }
            let k = (line / CHECKPOINT) as usize;
            if k >= ix.checkpoints.len() {
                return None;
            }
            (ix.checkpoints[k], line % CHECKPOINT, ix.scanned_to)
        };
        let map = self.map.read().clone();
        let hay = &map[cp_off as usize..scanned as usize];
        if skip == 0 {
            return Some(cp_off);
        }
        memchr::memchr_iter(b'\n', hay)
            .nth(skip as usize - 1)
            .map(|p| cp_off + p as u64 + 1)
    }

    /// Byte range of line `line` without its terminator ('\n' or '\r\n').
    pub fn line_range(&self, line: u64) -> Option<std::ops::Range<u64>> {
        let start = self.line_start(line)?;
        let map = self.map.read().clone();
        let s = start as usize;
        let mut end = match memchr::memchr(b'\n', &map[s..]) {
            Some(p) => s + p,
            None => map.len(),
        };
        if end > s && map[end - 1] == b'\r' {
            end -= 1;
        }
        Some(start..end as u64)
    }

    /// Text of one line for display, truncated to `MAX_DISPLAY_LINE` bytes.
    /// Returns (text, was_truncated).
    pub fn line_text(&self, line: u64, out: &mut String) -> bool {
        out.clear();
        let Some(r) = self.line_range(line) else { return false };
        let map = self.map.read().clone();
        let full = &map[r.start as usize..r.end as usize];
        let truncated = full.len() > MAX_DISPLAY_LINE;
        let mut slice = &full[..full.len().min(MAX_DISPLAY_LINE)];
        if truncated {
            // don't cut a UTF-8 sequence in half
            while !slice.is_empty() && (slice[slice.len() - 1] & 0xC0) == 0x80 {
                slice = &slice[..slice.len() - 1];
            }
            if !slice.is_empty() && slice[slice.len() - 1] >= 0xC0 {
                slice = &slice[..slice.len() - 1];
            }
        }
        out.push_str(&encoding::decode_line_lossy(slice, self.encoding));
        truncated
    }

    /// Line that contains byte `offset` (clamped to the indexed part).
    pub fn byte_to_line(&self, offset: u64) -> u64 {
        let ix = self.index.read();
        let offset = offset.min(ix.scanned_to);
        let k = match ix.checkpoints.binary_search(&offset) {
            Ok(k) => k,
            Err(k) => k - 1,
        };
        let base = ix.checkpoints[k];
        let map = self.map.read().clone();
        let n = memchr::memchr_iter(b'\n', &map[base as usize..offset as usize]).count() as u64;
        k as u64 * CHECKPOINT + n
    }

    /// Tail-follow: pick up appended bytes. Returns true when the file grew or was replaced.
    pub fn refresh(self: &Arc<Self>) -> io::Result<bool> {
        let new_len = std::fs::metadata(&self.path)?.len();
        let old_len = self.len();
        if new_len == old_len {
            return Ok(false);
        }
        let map = map_file(&self.path)?;
        if new_len < old_len {
            // truncated / rotated: index from scratch
            self.generation.fetch_add(1, Ordering::AcqRel);
            *self.map.write() = Arc::new(map);
            *self.index.write() = IndexState { checkpoints: vec![0], newlines: 0, scanned_to: 0 };
        } else {
            self.generation.fetch_add(1, Ordering::AcqRel);
            *self.map.write() = Arc::new(map);
        }
        Self::spawn_indexer(self);
        Ok(true)
    }
}

fn index_worker(weak: Weak<MappedFile>, generation: u64) {
    loop {
        let Some(mf) = weak.upgrade() else { return };
        if mf.generation.load(Ordering::Acquire) != generation {
            return; // a newer indexer took over
        }
        let map = mf.map.read().clone();
        let (from, mut newlines) = {
            let ix = mf.index.read();
            (ix.scanned_to as usize, ix.newlines)
        };
        if from >= map.len() {
            mf.done.store(true, Ordering::Release);
            return;
        }
        let to = (from + INDEX_CHUNK).min(map.len());
        let mut new_cps: Vec<u64> = Vec::new();
        for p in memchr::memchr_iter(b'\n', &map[from..to]) {
            newlines += 1;
            if newlines % CHECKPOINT == 0 {
                new_cps.push((from + p + 1) as u64);
            }
        }
        {
            let mut ix = mf.index.write();
            if mf.generation.load(Ordering::Acquire) != generation {
                return;
            }
            ix.checkpoints.extend_from_slice(&new_cps);
            ix.newlines = newlines;
            ix.scanned_to = to as u64;
        }
        drop(map);
        drop(mf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str, content: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("peekmd-test-{}-{name}", std::process::id()));
        std::fs::File::create(&p).unwrap().write_all(content).unwrap();
        p
    }

    #[test]
    fn index_matches_naive_split() {
        let mut s = String::new();
        for i in 0..10_000 {
            s.push_str(&format!("line {i}{}", if i % 3 == 0 { "\r\n" } else { "\n" }));
        }
        s.push_str("tail without newline");
        let p = tmp("idx", s.as_bytes());
        let mf = MappedFile::open_blocking(&p).unwrap();
        let naive: Vec<&str> = s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        assert_eq!(mf.line_count() as usize, naive.len());
        let mut buf = String::new();
        for (i, want) in naive.iter().enumerate() {
            mf.line_text(i as u64, &mut buf);
            assert_eq!(&buf, want, "line {i}");
        }
        // byte_to_line agrees with line_start
        for i in [0u64, 1, 127, 128, 129, 5000, 9999, 10_000] {
            let st = mf.line_start(i).unwrap();
            assert_eq!(mf.byte_to_line(st), i);
        }
        assert_eq!(mf.line_start(10_001), None);
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn trailing_newline_and_empty() {
        let p = tmp("empty", b"");
        let mf = MappedFile::open_blocking(&p).unwrap();
        assert_eq!(mf.line_count(), 1);
        let p2 = tmp("trail", b"a\nb\n");
        let mf2 = MappedFile::open_blocking(&p2).unwrap();
        assert_eq!(mf2.line_count(), 3);
        let mut b = String::new();
        mf2.line_text(2, &mut b);
        assert_eq!(b, "");
        std::fs::remove_file(p).ok();
        std::fs::remove_file(p2).ok();
    }

    #[test]
    fn tail_follow_appends() {
        let p = tmp("tail", b"one\ntwo\n");
        let mf = MappedFile::open_blocking(&p).unwrap();
        assert_eq!(mf.line_count(), 3);
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"three\nfour\n").unwrap();
        assert!(mf.refresh().unwrap());
        while !mf.is_indexed() {
            std::thread::yield_now();
        }
        assert_eq!(mf.line_count(), 5);
        let mut b = String::new();
        mf.line_text(3, &mut b);
        assert_eq!(b, "four");
        drop(mf);
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn long_lines_truncated_on_char_boundary() {
        let mut s = "é".repeat(MAX_DISPLAY_LINE); // 2 bytes each
        s.push('\n');
        let p = tmp("long", s.as_bytes());
        let mf = MappedFile::open_blocking(&p).unwrap();
        let mut b = String::new();
        assert!(mf.line_text(0, &mut b));
        assert!(b.len() <= MAX_DISPLAY_LINE && b.chars().all(|c| c == 'é'));
        drop(mf);
        std::fs::remove_file(p).ok();
    }
}

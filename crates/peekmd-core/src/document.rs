//! The document model: a rope for editable text, a memory map for huge read-mostly files.
//!
//! All positions are **byte offsets** into the decoded text. Line breaks are kept exactly as
//! loaded (`\n`, `\r\n`, `\r`); the cursor can never land inside a `\r\n` pair because every
//! position is derived from (line, column) clamped to the line's content.

use crate::encoding::{self, TextEncoding};
use crate::line_ending::{LineEnding, LineEndingStats};
use crate::mapped::{MAX_DISPLAY_LINE, MappedFile};
use crate::undo::{EditKind, EditRecord, Selection, Transaction, UndoStack};
use ropey::Rope;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Files at or above this size open as a memory-mapped viewer.
pub const DEFAULT_MMAP_THRESHOLD: u64 = 64 << 20;
/// Largest mapped file we are willing to convert into an editable rope.
pub const MAX_EDITABLE: u64 = 512 << 20;

#[derive(Clone)]
pub enum Storage {
    Rope(Rope),
    Mapped(Arc<MappedFile>),
}

pub struct Document {
    pub storage: Storage,
    pub path: Option<PathBuf>,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    pub line_stats: LineEndingStats,
    /// Bumped on every change. Used to drop stale background results.
    pub version: u64,
    saved_version: u64,
    pub undo: UndoStack,
    pub decode_errors: bool,
    pub binary: bool,
}

impl Document {
    pub fn empty() -> Self {
        Self::from_text(String::new(), None, TextEncoding::Utf8)
    }

    pub fn from_text(text: String, path: Option<PathBuf>, encoding: TextEncoding) -> Self {
        let stats = LineEndingStats::scan(text.as_bytes());
        let le = stats.dominant().unwrap_or_else(LineEnding::platform_default);
        Document {
            storage: Storage::Rope(Rope::from_str(&text)),
            path,
            encoding,
            line_ending: le,
            line_stats: stats,
            version: 0,
            saved_version: 0,
            undo: UndoStack::default(),
            decode_errors: false,
            binary: false,
        }
    }

    pub fn from_decoded(d: encoding::Decoded, path: Option<PathBuf>) -> Self {
        let mut doc = Self::from_text(d.text, path, d.encoding);
        doc.decode_errors = d.had_errors;
        doc.binary = d.looks_binary;
        doc
    }

    pub fn from_mapped(mf: Arc<MappedFile>) -> Self {
        let head = mf.bytes();
        let head = &head[..head.len().min(1 << 20)];
        let stats = LineEndingStats::scan(head);
        Document {
            encoding: mf.encoding,
            path: Some(mf.path().to_path_buf()),
            storage: Storage::Mapped(mf),
            line_ending: stats.dominant().unwrap_or_else(LineEnding::platform_default),
            line_stats: stats,
            version: 0,
            saved_version: 0,
            undo: UndoStack::default(),
            decode_errors: false,
            binary: encoding::looks_binary(head, TextEncoding::Utf8),
        }
    }

    /// Load a file synchronously (call from a worker thread).
    pub fn load(path: &Path, mmap_threshold: u64) -> std::io::Result<Document> {
        let meta = std::fs::metadata(path)?;
        if meta.len() >= mmap_threshold {
            let mf = MappedFile::open(path)?;
            if mf.encoding.is_byte_oriented() {
                return Ok(Document::from_mapped(mf));
            }
            // UTF-16 giants: decode fully (rare); fall through.
        }
        let bytes = std::fs::read(path)?;
        Ok(Document::from_decoded(encoding::decode(&bytes), Some(path.to_path_buf())))
    }

    pub fn is_mapped(&self) -> bool {
        matches!(self.storage, Storage::Mapped(_))
    }
    pub fn mapped(&self) -> Option<&Arc<MappedFile>> {
        match &self.storage {
            Storage::Mapped(m) => Some(m),
            _ => None,
        }
    }
    pub fn rope(&self) -> Option<&Rope> {
        match &self.storage {
            Storage::Rope(r) => Some(r),
            _ => None,
        }
    }
    pub fn is_dirty(&self) -> bool {
        self.version != self.saved_version
    }
    pub fn mark_saved(&mut self) {
        self.saved_version = self.version;
    }
    /// Mark the document saved as of `version` (used when the save ran on a worker while the
    /// user kept typing: the document stays dirty if it changed since).
    pub fn set_saved_version(&mut self, version: u64) {
        self.saved_version = version;
    }
    pub fn len(&self) -> usize {
        match &self.storage {
            Storage::Rope(r) => r.len_bytes(),
            Storage::Mapped(m) => m.len() as usize,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `byte` falls between two characters (always true for read-only large files,
    /// whose offsets come from line starts).
    pub fn is_char_boundary(&self, byte: usize) -> bool {
        match &self.storage {
            Storage::Rope(r) => byte >= r.len_bytes() || r.char_to_byte(r.byte_to_char(byte)) == byte,
            Storage::Mapped(_) => true,
        }
    }

    pub fn line_count(&self) -> usize {
        match &self.storage {
            Storage::Rope(r) => r.len_lines(),
            Storage::Mapped(m) => m.line_count() as usize,
        }
    }

    pub fn line_start(&self, line: usize) -> usize {
        match &self.storage {
            Storage::Rope(r) => r.line_to_byte(line.min(r.len_lines())),
            Storage::Mapped(m) => m.line_start(line as u64).unwrap_or(m.len()) as usize,
        }
    }

    /// Byte length of a line's content, excluding its terminator.
    pub fn line_len(&self, line: usize) -> usize {
        match &self.storage {
            Storage::Rope(r) => {
                if line >= r.len_lines() {
                    return 0;
                }
                let sl = r.line(line);
                let mut n = sl.len_bytes();
                let mut chars = sl.chars_at(sl.len_chars());
                // strip \n, \r\n or \r
                if let Some(c) = chars.prev() {
                    if c == '\n' {
                        n -= 1;
                        if chars.prev() == Some('\r') {
                            n -= 1;
                        }
                    } else if c == '\r' {
                        n -= 1;
                    }
                }
                n
            }
            Storage::Mapped(m) => m.line_range(line as u64).map(|r| (r.end - r.start) as usize).unwrap_or(0),
        }
    }

    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }

    /// Text of a line without terminator into `out`. Very long lines are truncated for display;
    /// returns true when that happened.
    pub fn line_text(&self, line: usize, out: &mut String) -> bool {
        out.clear();
        match &self.storage {
            Storage::Rope(r) => {
                if line >= r.len_lines() {
                    return false;
                }
                let len = self.line_len(line);
                let sl = r.line(line).byte_slice(..len);
                let truncated = len > MAX_DISPLAY_LINE * 4;
                if truncated {
                    let cut = sl.byte_to_char(MAX_DISPLAY_LINE * 4);
                    for chunk in sl.slice(..cut).chunks() {
                        out.push_str(chunk);
                    }
                } else {
                    for chunk in sl.chunks() {
                        out.push_str(chunk);
                    }
                }
                truncated
            }
            Storage::Mapped(m) => m.line_text(line as u64, out),
        }
    }

    pub fn byte_to_line(&self, byte: usize) -> usize {
        match &self.storage {
            Storage::Rope(r) => r.byte_to_line(byte.min(r.len_bytes())),
            Storage::Mapped(m) => m.byte_to_line(byte as u64) as usize,
        }
    }

    /// (line, column-in-bytes) of a byte offset.
    pub fn offset_to_point(&self, byte: usize) -> (usize, usize) {
        let line = self.byte_to_line(byte);
        (line, byte.saturating_sub(self.line_start(line)))
    }

    /// Byte offset for (line, col), with col clamped to the line content and to a char boundary.
    pub fn point_to_offset(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.line_count().saturating_sub(1));
        let start = self.line_start(line);
        let len = self.line_len(line);
        let mut off = start + col.min(len);
        if let Storage::Rope(r) = &self.storage {
            // snap to char boundary
            off = r.char_to_byte(r.byte_to_char(off));
        }
        off
    }

    pub fn slice_to_string(&self, range: Range<usize>) -> String {
        match &self.storage {
            Storage::Rope(r) => {
                let a = range.start.min(r.len_bytes());
                let b = range.end.min(r.len_bytes());
                r.byte_slice(a..b).to_string()
            }
            Storage::Mapped(m) => {
                let map = m.bytes();
                let a = range.start.min(map.len());
                let b = range.end.min(map.len());
                encoding::decode_line_lossy(&map[a..b], m.encoding).into_owned()
            }
        }
    }

    pub fn text(&self) -> String {
        self.slice_to_string(0..self.len())
    }

    pub fn is_editable(&self) -> bool {
        matches!(self.storage, Storage::Rope(_))
    }

    /// Convert a mapped document into an editable rope (call on a worker; can take a while).
    pub fn mapped_to_rope(mf: &MappedFile) -> Result<Rope, String> {
        if mf.len() > MAX_EDITABLE {
            return Err(format!(
                "This file is {} MB. Files over {} MB open read-only.",
                mf.len() >> 20,
                MAX_EDITABLE >> 20
            ));
        }
        let map = mf.bytes();
        let d = encoding::decode_with(&map, mf.encoding);
        Ok(Rope::from_str(&d.text))
    }

    pub fn replace_storage_with_rope(&mut self, rope: Rope) {
        self.storage = Storage::Rope(rope);
    }

    // ---------------------------------------------------------------- editing

    fn raw_replace(&mut self, range: Range<usize>, text: &str) {
        let Storage::Rope(r) = &mut self.storage else { return };
        let a = r.byte_to_char(range.start);
        let b = r.byte_to_char(range.end);
        if a != b {
            r.remove(a..b);
        }
        if !text.is_empty() {
            r.insert(a, text);
        }
        self.version += 1;
    }

    /// Replace `range` with `text`, recording undo. Returns the new cursor offset.
    pub fn edit(&mut self, range: Range<usize>, text: &str, kind: EditKind, sel_before: Selection) -> usize {
        if !self.is_editable() {
            return range.start;
        }
        let old = self.slice_to_string(range.clone());
        self.raw_replace(range.clone(), text);
        let cursor = range.start + text.len();
        self.undo.push(
            EditRecord { start: range.start, old, new: text.to_string() },
            kind,
            sel_before,
            Selection::caret(cursor),
        );
        cursor
    }

    /// Several edits as one undo step. `edits` must be sorted and non-overlapping (in original
    /// coordinates); they're applied back to front so offsets stay valid.
    pub fn edit_many(&mut self, edits: &[(Range<usize>, String)], sel_before: Selection, sel_after: Selection) {
        if !self.is_editable() || edits.is_empty() {
            return;
        }
        let mut recs = Vec::with_capacity(edits.len());
        for (range, text) in edits.iter().rev() {
            let old = self.slice_to_string(range.clone());
            self.raw_replace(range.clone(), text);
            recs.push(EditRecord { start: range.start, old, new: text.clone() });
        }
        self.undo.push_transaction(Transaction {
            edits: recs,
            kind: EditKind::Other,
            sel_before,
            sel_after,
            time: std::time::Instant::now(),
            sealed: true,
        });
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let tx = self.undo.pop_undo()?;
        // edits are recorded in application order; undo them back to front
        for e in tx.edits.iter().rev() {
            self.raw_replace(e.start..e.start + e.new.len(), &e.old);
        }
        let sel = tx.sel_before;
        self.undo.push_redo(tx);
        Some(sel)
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let tx = self.undo.pop_redo()?;
        for e in tx.edits.iter() {
            self.raw_replace(e.start..e.start + e.old.len(), &e.new);
        }
        let sel = tx.sel_after;
        self.undo.push_undone_back(tx);
        Some(sel)
    }

    // ---------------------------------------------------------------- saving

    pub fn encoded_bytes(&self) -> Vec<u8> {
        encoding::encode(&self.text(), self.encoding)
    }

    /// Atomic save: write a sibling temp file, then replace. Line endings are untouched.
    pub fn save_to(&mut self, path: &Path) -> std::io::Result<()> {
        let bytes = self.encoded_bytes();
        write_atomic(path, &bytes)?;
        self.path = Some(path.to_path_buf());
        self.mark_saved();
        Ok(())
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.peekmd-tmp"));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // e.g. the target is open without FILE_SHARE_DELETE: fall back to an in-place write.
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(path, bytes).map_err(|_| e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(s: &str) -> Document {
        Document::from_text(s.to_string(), None, TextEncoding::Utf8)
    }

    #[test]
    fn lines_with_mixed_endings() {
        let d = doc("ab\r\ncd\nef\rgh");
        assert_eq!(d.line_count(), 4);
        let mut b = String::new();
        let want = ["ab", "cd", "ef", "gh"];
        for (i, w) in want.iter().enumerate() {
            d.line_text(i, &mut b);
            assert_eq!(&b, w);
            assert_eq!(d.line_len(i), 2);
        }
        assert_eq!(d.line_start(1), 4);
        assert_eq!(d.point_to_offset(0, 99), 2); // clamped before \r\n
        assert_eq!(d.offset_to_point(5), (1, 1));
    }

    #[test]
    fn edit_undo_redo_crlf_preserved() {
        let mut d = doc("one\r\ntwo\r\n");
        let c = d.edit(3..3, "!", EditKind::Insert, Selection::caret(3));
        assert_eq!(c, 4);
        assert_eq!(d.text(), "one!\r\ntwo\r\n");
        assert!(d.is_dirty());
        d.undo();
        assert_eq!(d.text(), "one\r\ntwo\r\n");
        d.redo();
        assert_eq!(d.text(), "one!\r\ntwo\r\n");
        // CRLF untouched by unrelated edits
        assert_eq!(LineEndingStats::scan(d.text().as_bytes()).crlf, 2);
    }

    #[test]
    fn typing_groups_into_one_undo() {
        let mut d = doc("");
        let mut cur = 0;
        for ch in ["h", "e", "l", "l", "o"] {
            cur = d.edit(cur..cur, ch, EditKind::Insert, Selection::caret(cur));
        }
        assert_eq!(d.text(), "hello");
        d.undo();
        assert_eq!(d.text(), "");
    }

    #[test]
    fn newline_breaks_group() {
        let mut d = doc("");
        let mut cur = d.edit(0..0, "a", EditKind::Insert, Selection::caret(0));
        cur = d.edit(cur..cur, "\r\n", EditKind::Insert, Selection::caret(cur));
        d.edit(cur..cur, "b", EditKind::Insert, Selection::caret(cur));
        d.undo();
        assert_eq!(d.text(), "a\r\n");
    }

    #[test]
    fn edit_many_is_one_step() {
        let mut d = doc("foo bar foo");
        d.edit_many(
            &[(0..3, "X".into()), (8..11, "X".into())],
            Selection::caret(0),
            Selection::caret(0),
        );
        assert_eq!(d.text(), "X bar X");
        d.undo();
        assert_eq!(d.text(), "foo bar foo");
    }

    #[test]
    fn save_roundtrip_utf16_crlf() {
        let p = std::env::temp_dir().join(format!("peekmd-save-{}.txt", std::process::id()));
        let original = encoding::encode("a\r\nb\nc", TextEncoding::Utf16Le);
        std::fs::write(&p, &original).unwrap();
        let mut d = Document::load(&p, DEFAULT_MMAP_THRESHOLD).unwrap();
        assert_eq!(d.encoding, TextEncoding::Utf16Le);
        d.save_to(&p).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), original);
        std::fs::remove_file(p).ok();
    }
}

//! Find / replace. Searching always runs on a worker thread and can be cancelled.
//!
//! Literal queries are compiled into an escaped `regex::bytes::Regex`; the regex crate uses
//! memchr/Teddy (SIMD) literal prefilters internally, so a literal search over a memory map
//! runs at several GB/s without us having to special-case it.

use crate::document::Storage;
use crate::mapped::MappedFile;
use regex::bytes::{Regex, RegexBuilder};
use ropey::Rope;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_MATCHES: usize = 1_000_000;
const MAPPED_WINDOW: usize = 16 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl Query {
    pub fn literal(p: &str) -> Self {
        Query { pattern: p.into(), ..Default::default() }
    }

    pub fn compile(&self) -> Result<Regex, String> {
        if self.pattern.is_empty() {
            return Err("empty".into());
        }
        let mut pat = if self.regex { self.pattern.clone() } else { regex::escape(&self.pattern) };
        if self.whole_word {
            pat = format!(r"\b(?:{pat})\b");
        }
        RegexBuilder::new(&pat)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .unicode(true)
            .size_limit(1 << 24)
            .build()
            .map_err(|e| e.to_string())
    }
}

/// Cheap snapshot of what to search: rope clones are O(1), mapped files are shared.
#[derive(Clone)]
pub enum Haystack {
    Rope(Rope),
    Mapped(Arc<MappedFile>),
}

impl From<&Storage> for Haystack {
    fn from(s: &Storage) -> Self {
        match s {
            Storage::Rope(r) => Haystack::Rope(r.clone()),
            Storage::Mapped(m) => Haystack::Mapped(m.clone()),
        }
    }
}

pub struct SearchOutcome {
    pub matches: Vec<Range<usize>>,
    pub truncated: bool,
    pub cancelled: bool,
}

/// Find all matches. `on_progress` is called with each new batch so the UI can show the first
/// hits while a big file is still being scanned.
pub fn find_all(
    hay: &Haystack,
    re: &Regex,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(&[Range<usize>]),
) -> SearchOutcome {
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut scan = |bytes: &[u8], base: usize, matches: &mut Vec<Range<usize>>| -> bool {
        let first = matches.len();
        for (n, m) in re.find_iter(bytes).enumerate() {
            if m.start() == m.end() {
                continue; // skip empty matches (e.g. `^`)
            }
            matches.push(base + m.start()..base + m.end());
            if matches.len() >= MAX_MATCHES {
                truncated = true;
                break;
            }
            if n % 4096 == 0 && cancel.load(Ordering::Relaxed) {
                return false;
            }
        }
        if matches.len() > first {
            on_progress(&matches[first..]);
        }
        !cancel.load(Ordering::Relaxed) && !truncated
    };
    match hay {
        Haystack::Rope(r) => {
            // One contiguous copy so matches can cross rope chunk boundaries.
            let mut buf = Vec::with_capacity(r.len_bytes());
            for c in r.chunks() {
                buf.extend_from_slice(c.as_bytes());
                if cancel.load(Ordering::Relaxed) {
                    return SearchOutcome { matches, truncated, cancelled: true };
                }
            }
            scan(&buf, 0, &mut matches);
        }
        Haystack::Mapped(m) => {
            let map = m.bytes();
            let mut start = 0usize;
            while start < map.len() {
                let mut end = (start + MAPPED_WINDOW).min(map.len());
                // extend the window to the end of a line so single-line matches never split
                if end < map.len() {
                    end = match memchr::memchr(b'\n', &map[end..]) {
                        Some(p) => end + p + 1,
                        None => map.len(),
                    };
                }
                if !scan(&map[start..end], start, &mut matches) {
                    break;
                }
                start = end;
            }
        }
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    SearchOutcome { matches, truncated, cancelled }
}

/// Replace every match in `text`. With `regex` on, `$1`/`${name}` expand capture groups.
/// Returns the new text and the number of replacements.
pub fn replace_all(text: &str, query: &Query, replacement: &str) -> Result<(String, usize), String> {
    let re = query.compile()?;
    let mut count = 0usize;
    let mut out = Vec::with_capacity(text.len());
    let mut last = 0;
    let bytes = text.as_bytes();
    for caps in re.captures_iter(bytes) {
        let m = caps.get(0).unwrap();
        if m.start() == m.end() {
            continue;
        }
        out.extend_from_slice(&bytes[last..m.start()]);
        if query.regex {
            caps.expand(replacement.as_bytes(), &mut out);
        } else {
            out.extend_from_slice(replacement.as_bytes());
        }
        last = m.end();
        count += 1;
    }
    out.extend_from_slice(&bytes[last..]);
    String::from_utf8(out).map(|s| (s, count)).map_err(|_| "replacement produced invalid UTF-8".into())
}

/// Expand the replacement for one match (for "Replace" on the current hit).
pub fn expand_one(matched: &str, query: &Query, replacement: &str) -> String {
    if !query.regex {
        return replacement.to_string();
    }
    match query.compile() {
        Ok(re) => match re.captures(matched.as_bytes()) {
            Some(caps) => {
                let mut out = Vec::new();
                caps.expand(replacement.as_bytes(), &mut out);
                String::from_utf8_lossy(&out).into_owned()
            }
            None => replacement.to_string(),
        },
        Err(_) => replacement.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rope_hay(s: &str) -> Haystack {
        Haystack::Rope(Rope::from_str(s))
    }

    #[test]
    fn literal_case_and_word() {
        let h = rope_hay("Foo foo food FOO");
        let c = AtomicBool::new(false);
        let mut q = Query::literal("foo");
        assert_eq!(find_all(&h, &q.compile().unwrap(), &c, |_| {}).matches.len(), 4);
        q.case_sensitive = true;
        assert_eq!(find_all(&h, &q.compile().unwrap(), &c, |_| {}).matches, vec![4..7, 8..11]);
        q.whole_word = true;
        assert_eq!(find_all(&h, &q.compile().unwrap(), &c, |_| {}).matches, vec![4..7]);
    }

    #[test]
    fn regex_special_chars_escaped_in_literal_mode() {
        let h = rope_hay("a.b axb a.b");
        let c = AtomicBool::new(false);
        let q = Query::literal("a.b");
        assert_eq!(find_all(&h, &q.compile().unwrap(), &c, |_| {}).matches.len(), 2);
    }

    #[test]
    fn cancel_stops() {
        let h = rope_hay(&"x".repeat(100_000));
        let c = AtomicBool::new(true);
        let out = find_all(&h, &Query::literal("x").compile().unwrap(), &c, |_| {});
        assert!(out.cancelled);
    }

    #[test]
    fn replace_all_literal_and_regex() {
        let (s, n) = replace_all("a1 b2 a3", &Query::literal("a"), "Z").unwrap();
        assert_eq!((s.as_str(), n), ("Z1 b2 Z3", 2));
        let q = Query { pattern: r"(\w)(\d)".into(), regex: true, case_sensitive: true, whole_word: false };
        let (s, n) = replace_all("a1 b2", &q, "$2$1").unwrap();
        assert_eq!((s.as_str(), n), ("1a 2b", 2));
        assert_eq!(expand_one("c9", &q, "$2-$1"), "9-c");
    }

    #[test]
    fn mapped_search_windows() {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!("peekmd-search-{}.log", std::process::id()));
        let mut f = std::fs::File::create(&p).unwrap();
        let mut expect = 0;
        for i in 0..400_000 {
            if i % 1000 == 7 {
                writeln!(f, "{i} ERROR something broke").unwrap();
                expect += 1;
            } else {
                writeln!(f, "{i} INFO all good, padding padding padding").unwrap();
            }
        }
        drop(f);
        let mf = MappedFile::open_blocking(&p).unwrap();
        let c = AtomicBool::new(false);
        let out = find_all(&Haystack::Mapped(mf.clone()), &Query::literal("ERROR").compile().unwrap(), &c, |_| {});
        assert_eq!(out.matches.len(), expect);
        let first = out.matches[0].clone();
        assert_eq!(mf.byte_to_line(first.start as u64), 7);
        drop(mf);
        std::fs::remove_file(p).ok();
    }
}

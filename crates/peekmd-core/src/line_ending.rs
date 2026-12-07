//! Line-ending statistics. PeekMD never rewrites existing line endings: the buffer keeps the
//! bytes as they are, and only *newly typed* line breaks use the document's dominant style.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub fn as_str(&self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
        }
    }
    /// Default for new documents on Windows.
    pub fn platform_default() -> Self {
        LineEnding::CrLf
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineEndingStats {
    pub lf: usize,
    pub crlf: usize,
    pub cr: usize,
}

impl LineEndingStats {
    pub fn scan(bytes: &[u8]) -> Self {
        let mut s = LineEndingStats::default();
        let mut i = 0;
        // memchr2 jumps between '\r' and '\n' only.
        while let Some(p) = memchr::memchr2(b'\r', b'\n', &bytes[i..]) {
            let at = i + p;
            if bytes[at] == b'\n' {
                s.lf += 1;
                i = at + 1;
            } else if bytes.get(at + 1) == Some(&b'\n') {
                s.crlf += 1;
                i = at + 2;
            } else {
                s.cr += 1;
                i = at + 1;
            }
        }
        s
    }

    pub fn dominant(&self) -> Option<LineEnding> {
        if self.lf == 0 && self.crlf == 0 && self.cr == 0 {
            return None;
        }
        Some(if self.crlf >= self.lf && self.crlf >= self.cr {
            LineEnding::CrLf
        } else if self.lf >= self.cr {
            LineEnding::Lf
        } else {
            LineEnding::Cr
        })
    }

    pub fn is_mixed(&self) -> bool {
        [self.lf, self.crlf, self.cr].iter().filter(|&&n| n > 0).count() > 1
    }
}

/// Convert every line break in pasted text to `le`. Used for paste only, never on load/save.
pub fn normalize_to(text: &str, le: LineEnding) -> std::borrow::Cow<'_, str> {
    if !text.contains(['\r', '\n']) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    let b = text.as_bytes();
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => {
                out.push_str(&text[last..i]);
                out.push_str(le.as_str());
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                last = i;
            }
            b'\n' => {
                out.push_str(&text[last..i]);
                out.push_str(le.as_str());
                i += 1;
                last = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[last..]);
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stats() {
        let s = LineEndingStats::scan(b"a\r\nb\r\nc\nd\re");
        assert_eq!(s, LineEndingStats { lf: 1, crlf: 2, cr: 1 });
        assert_eq!(s.dominant(), Some(LineEnding::CrLf));
        assert!(s.is_mixed());
        assert_eq!(LineEndingStats::scan(b"abc").dominant(), None);
        // A trailing lone \r at the end of the buffer counts as CR.
        assert_eq!(LineEndingStats::scan(b"a\r").cr, 1);
    }
    #[test]
    fn normalize() {
        assert_eq!(normalize_to("a\nb\r\nc\rd", LineEnding::CrLf), "a\r\nb\r\nc\r\nd");
        assert_eq!(normalize_to("a\r\nb", LineEnding::Lf), "a\nb");
    }
}

//! Encoding detection, decoding and byte-exact re-encoding.
//!
//! Rules:
//! * A BOM always wins (UTF-8, UTF-16 LE/BE). The BOM is remembered and written back.
//! * Otherwise valid UTF-8 is UTF-8 (ASCII is a subset).
//! * Otherwise BOM-less UTF-16 is recognised by its NUL-byte pattern.
//! * Otherwise `chardetng` guesses a legacy encoding (Windows-1252 for Western text).
//!
//! Line endings are never touched here: the decoded text keeps `\r\n`, `\r` and `\n` exactly as
//! they were, and `encode(decode(x)) == x` for every input that decodes without errors.

use encoding_rs::{Encoding as RsEncoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// A single/multi-byte legacy encoding from encoding_rs (Windows-1252, Shift_JIS, ...).
    Legacy(&'static RsEncoding),
}

impl TextEncoding {
    pub fn label(&self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::Utf8Bom => "UTF-8 BOM",
            TextEncoding::Utf16Le => "UTF-16 LE",
            TextEncoding::Utf16Be => "UTF-16 BE",
            TextEncoding::Legacy(e) => e.name(),
        }
    }

    /// True when every byte offset in the raw file maps 1:1 onto the decoded text's line
    /// structure, i.e. the file can be shown straight from a memory map.
    pub fn is_byte_oriented(&self) -> bool {
        match self {
            TextEncoding::Utf8 | TextEncoding::Utf8Bom => true,
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => false,
            TextEncoding::Legacy(e) => e.is_single_byte(),
        }
    }

    pub fn bom_len(&self) -> usize {
        match self {
            TextEncoding::Utf8Bom => 3,
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => 2,
            _ => 0,
        }
    }
}

#[derive(Debug)]
pub struct Decoded {
    pub text: String,
    pub encoding: TextEncoding,
    /// Malformed sequences were replaced with U+FFFD. Saving would not round-trip.
    pub had_errors: bool,
    /// The file looks binary (NUL bytes that are not UTF-16).
    pub looks_binary: bool,
}

/// Detect the encoding from (a prefix of) the file. `is_complete` says whether `bytes` is the
/// whole file; a truncated UTF-8 sequence at the end of a prefix is not an error.
pub fn detect(bytes: &[u8], is_complete: bool) -> TextEncoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return TextEncoding::Utf8Bom;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return TextEncoding::Utf16Le;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return TextEncoding::Utf16Be;
    }
    if is_valid_utf8_prefix(bytes, is_complete) {
        return TextEncoding::Utf8;
    }
    if let Some(e) = sniff_utf16(bytes) {
        return e;
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(bytes, is_complete);
    let guess = det.guess(None, chardetng::Utf8Detection::Allow);
    if guess == UTF_8 {
        // chardetng only says UTF-8 for valid UTF-8, which we've excluded; be safe.
        TextEncoding::Legacy(WINDOWS_1252)
    } else {
        TextEncoding::Legacy(guess)
    }
}

fn is_valid_utf8_prefix(bytes: &[u8], is_complete: bool) -> bool {
    match std::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(e) => {
            // A sequence cut off by the end of a prefix is fine.
            !is_complete && e.error_len().is_none()
        }
    }
}

fn sniff_utf16(bytes: &[u8]) -> Option<TextEncoding> {
    let sample = &bytes[..bytes.len().min(4096) & !1];
    if sample.len() < 4 {
        return None;
    }
    let pairs = sample.len() / 2;
    let (mut even_nul, mut odd_nul) = (0usize, 0usize);
    for ch in sample.chunks_exact(2) {
        if ch[0] == 0 {
            even_nul += 1;
        }
        if ch[1] == 0 {
            odd_nul += 1;
        }
    }
    // ASCII-heavy UTF-16: one byte of almost every pair is NUL, the other almost never.
    if odd_nul * 10 > pairs * 4 && even_nul * 20 < pairs {
        Some(TextEncoding::Utf16Le)
    } else if even_nul * 10 > pairs * 4 && odd_nul * 20 < pairs {
        Some(TextEncoding::Utf16Be)
    } else {
        None
    }
}

pub fn looks_binary(bytes: &[u8], enc: TextEncoding) -> bool {
    if matches!(enc, TextEncoding::Utf16Le | TextEncoding::Utf16Be) {
        return false;
    }
    memchr::memchr(0, &bytes[..bytes.len().min(8192)]).is_some()
}

/// Decode a whole file.
pub fn decode(bytes: &[u8]) -> Decoded {
    let encoding = detect(bytes, true);
    decode_with(bytes, encoding)
}

pub fn decode_with(bytes: &[u8], encoding: TextEncoding) -> Decoded {
    let binary = looks_binary(bytes, encoding);
    let body = &bytes[encoding.bom_len().min(bytes.len())..];
    let (text, had_errors) = match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => match std::str::from_utf8(body) {
            Ok(s) => (s.to_owned(), false),
            Err(_) => (String::from_utf8_lossy(body).into_owned(), true),
        },
        TextEncoding::Utf16Le => decode_rs(UTF_16LE, body),
        TextEncoding::Utf16Be => decode_rs(UTF_16BE, body),
        TextEncoding::Legacy(e) => decode_rs(e, body),
    };
    Decoded { text, encoding, had_errors, looks_binary: binary }
}

/// Decode a prefix of a file for the first screen. Never errors on a truncated tail.
pub fn decode_prefix(bytes: &[u8], encoding: TextEncoding) -> String {
    let body = &bytes[encoding.bom_len().min(bytes.len())..];
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => match std::str::from_utf8(body) {
            Ok(s) => s.to_owned(),
            Err(e) if e.error_len().is_none() => {
                // SAFETY-free: valid_up_to is a char boundary.
                std::str::from_utf8(&body[..e.valid_up_to()]).unwrap().to_owned()
            }
            Err(_) => String::from_utf8_lossy(body).into_owned(),
        },
        TextEncoding::Utf16Le => decode_rs(UTF_16LE, &body[..body.len() & !1]).0,
        TextEncoding::Utf16Be => decode_rs(UTF_16BE, &body[..body.len() & !1]).0,
        TextEncoding::Legacy(e) => decode_rs(e, body).0,
    }
}

fn decode_rs(enc: &'static RsEncoding, body: &[u8]) -> (String, bool) {
    let (cow, had_errors) = enc.decode_without_bom_handling(body);
    (cow.into_owned(), had_errors)
}

/// Decode one line of a byte-oriented (memory-mapped) file for display.
pub fn decode_line_lossy(bytes: &[u8], encoding: TextEncoding) -> std::borrow::Cow<'_, str> {
    match encoding {
        TextEncoding::Legacy(e) if e != UTF_8 => e.decode_without_bom_handling(bytes).0,
        _ => String::from_utf8_lossy(bytes),
    }
}

/// Encode text for saving. Writes the BOM back when the file had one.
pub fn encode(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut v = Vec::with_capacity(text.len() + 3);
            v.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            v.extend_from_slice(text.as_bytes());
            v
        }
        TextEncoding::Utf16Le => {
            let mut v = Vec::with_capacity(text.len() * 2 + 2);
            v.extend_from_slice(&[0xFF, 0xFE]);
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        TextEncoding::Utf16Be => {
            let mut v = Vec::with_capacity(text.len() * 2 + 2);
            v.extend_from_slice(&[0xFE, 0xFF]);
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_be_bytes());
            }
            v
        }
        TextEncoding::Legacy(e) => {
            let (bytes, _, _) = e.encode(text);
            bytes.into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(bytes: &[u8]) -> TextEncoding {
        let d = decode(bytes);
        assert!(!d.had_errors, "decode errors for {:?}", d.encoding);
        assert_eq!(encode(&d.text, d.encoding), bytes, "round-trip failed for {:?}", d.encoding);
        d.encoding
    }

    #[test]
    fn utf8_plain_and_bom() {
        assert_eq!(roundtrip("héllo\r\nwörld\n".as_bytes()), TextEncoding::Utf8);
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice("# Title\r\n".as_bytes());
        assert_eq!(roundtrip(&b), TextEncoding::Utf8Bom);
        assert_eq!(decode(&b).text, "# Title\r\n");
    }

    #[test]
    fn utf16_with_and_without_bom() {
        let s = "Hello, wörld\r\nline two\r\n";
        let le = encode(s, TextEncoding::Utf16Le);
        assert_eq!(roundtrip(&le), TextEncoding::Utf16Le);
        let be = encode(s, TextEncoding::Utf16Be);
        assert_eq!(roundtrip(&be), TextEncoding::Utf16Be);
        // BOM-less UTF-16 LE is sniffed.
        let mut bomless = Vec::new();
        for u in s.encode_utf16() {
            bomless.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(detect(&bomless, true), TextEncoding::Utf16Le);
    }

    #[test]
    fn windows_1252() {
        // "café – naïve" in Windows-1252 (0x96 is an en dash)
        let b = b"caf\xe9 \x96 na\xefve\r\n";
        let enc = roundtrip(b);
        assert_eq!(enc, TextEncoding::Legacy(WINDOWS_1252));
        assert_eq!(decode(b).text, "café – naïve\r\n");
    }

    #[test]
    fn prefix_with_cut_utf8_is_utf8() {
        let s = "aé".as_bytes(); // 'é' is 2 bytes
        assert_eq!(detect(&s[..2], false), TextEncoding::Utf8);
        assert_eq!(decode_prefix(&s[..2], TextEncoding::Utf8), "a");
    }

    #[test]
    fn binary_detection() {
        assert!(decode(b"\x00\x01\x02garbage\xff").looks_binary);
        assert!(!decode(b"plain").looks_binary);
    }

    #[test]
    fn mixed_line_endings_preserved() {
        let b = b"a\r\nb\nc\rd";
        let d = decode(b);
        assert_eq!(d.text.as_bytes(), b);
        assert_eq!(encode(&d.text, d.encoding), b);
    }
}

//! Names for documents: the file name, or for a document that was never saved, the start of
//! its text, so tabs read "Meeting notes for Friday" instead of "Untitled".

use std::path::PathBuf;

use peekmd_core::document::Document;

/// Longest name taken from the text, in characters (the ellipsis included).
pub const MAX: usize = 60;

pub fn file_title(p: &Option<PathBuf>) -> String {
    p.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into())
}

/// The tab title of a document.
pub fn doc_title(d: &Document) -> String {
    if d.path.is_some() {
        return file_title(&d.path);
    }
    content_title(d).unwrap_or_else(|| "Untitled".into())
}

/// The first line with words in it, without Markdown markers, at most [`MAX`] characters.
pub fn content_title(d: &Document) -> Option<String> {
    let mut line = String::new();
    for i in 0..d.line_count().min(64) {
        line.clear();
        d.line_text(i, &mut line);
        if let Some(t) = title_from_line(&line) {
            return Some(t);
        }
    }
    None
}

pub fn title_from_line(line: &str) -> Option<String> {
    let mut s = line.trim();
    if s.starts_with("```") || s.starts_with("~~~") || s.chars().all(|c| matches!(c, '-' | '=' | '*' | '_' | ' ')) {
        return None;
    }
    loop {
        let before = s;
        s = s.trim_start_matches('#').trim_start_matches('>').trim_start();
        for m in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "- ", "* ", "+ ", "[ ] ", "[x] "] {
            if let Some(r) = s.strip_prefix(m) {
                s = r.trim_start();
            }
        }
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && digits < 4 && (s[digits..].starts_with(". ") || s[digits..].starts_with(") ")) {
            s = s[digits + 2..].trim_start();
        }
        if s == before {
            break;
        }
    }
    let s = s.trim_end_matches('#').trim();
    // inline markup that would only add noise to a name
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if matches!(c, '*' | '`' | '~') || (c == '_' && last_space) {
            continue;
        }
        if c == ' ' && last_space {
            continue;
        }
        last_space = c == ' ';
        out.push(c);
    }
    let out = out.trim().to_string();
    if !out.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some(clip(&out, MAX))
}

/// At most `max` characters, cut at a word when one ends in the last third, with "…".
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max - 1).collect();
    let cut = head.rfind(' ').filter(|&i| head[..i].chars().count() >= max * 2 / 3).unwrap_or(head.len());
    format!("{}…", head[..cut].trim_end())
}

/// A file name for saving an untitled document ("Meeting notes.md").
pub fn suggested_file_name(d: &Document, ext: &str) -> String {
    let base = content_title(d).unwrap_or_else(|| "Untitled".into());
    let mut name: String = base
        .trim_end_matches('…')
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c })
        .collect();
    name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(|c| c == '.' || c == ' ');
    let name = if name.is_empty() { "Untitled" } else { name };
    format!("{name}.{ext}")
}

/// A tab label of at most `max` characters that still tells files apart: the extension goes
/// first, then the middle of the name, so both its start and its end stay readable
/// ("the only tiktok…scale it").
pub fn fit_label(name: &str, max: usize) -> String {
    let n = name.chars().count();
    if n <= max {
        return name.to_string();
    }
    let stem = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 6 => &name[..i],
        _ => name,
    };
    let chars: Vec<char> = stem.trim_end().chars().collect();
    if chars.len() <= max {
        return chars.into_iter().collect();
    }
    let max = max.max(2);
    // the start usually names the file; keep the larger part of it
    let tail = (max - 1) * 2 / 5;
    let head = max - 1 - tail;
    let mut out: String = chars[..head].iter().collect::<String>().trim_end().to_string();
    out.push('…');
    out.extend(chars[chars.len() - tail..].iter().collect::<String>().trim_start().chars());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use peekmd_core::encoding::TextEncoding;

    fn doc(t: &str) -> Document {
        Document::from_text(t.to_string(), None, TextEncoding::Utf8)
    }

    #[test]
    fn titles_from_text() {
        assert_eq!(doc_title(&doc("")), "Untitled");
        assert_eq!(doc_title(&doc("\n\n   \n")), "Untitled");
        assert_eq!(doc_title(&doc("# Meeting notes ##\nbody")), "Meeting notes");
        assert_eq!(doc_title(&doc("---\n\n> - [ ] **Buy** milk")), "Buy milk");
        assert_eq!(doc_title(&doc("```rust\nfn main() {}")), "fn main() {}");
        assert_eq!(doc_title(&doc("12. step   one")), "step one");
        let long = "word ".repeat(30);
        let t = doc_title(&doc(&long));
        assert!(t.chars().count() <= MAX && t.ends_with('…'), "{t}");
        let t = doc_title(&doc(&"x".repeat(200)));
        assert_eq!(t.chars().count(), MAX);
    }

    #[test]
    fn file_names() {
        assert_eq!(suggested_file_name(&doc("# a/b: c?\n"), "md"), "a b c.md");
        assert_eq!(suggested_file_name(&doc(""), "md"), "Untitled.md");
        assert_eq!(suggested_file_name(&doc("...dots..."), "txt"), "dots.txt");
    }

    #[test]
    fn labels_shrink_from_the_middle() {
        assert_eq!(fit_label("beta.md", 10), "beta.md");
        assert_eq!(fit_label("Apple_Ads_Guide.md", 16), "Apple_Ads_Guide");
        assert_eq!(fit_label("83 God-Mode SEO Backlink Tips.md", 12), "83 God-…Tips");
        assert_eq!(fit_label("app-stack.md", 6), "app…ck");
        assert_eq!(fit_label("README", 3), "RE…");
    }
}

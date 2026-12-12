//! Turn a link into a Markdown document: an X post or long-form X Article, a GitHub file, a
//! raw `.md`/`.txt` file, or any web page (its readable part).
//!
//! This crate does no networking itself. The app downloads what [`plan`] asks for and hands
//! the bytes back; that keeps it testable and lets the app use Windows' own downloader.
//!
//! X content comes from the public FxTwitter API (`api.fxtwitter.com`), which needs no login
//! and returns Articles in full as Draft.js blocks. The conversion follows Offprint, the
//! browser extension that saves X Articles as Markdown.

pub mod release;
mod html;
mod x;

pub use html::{html_to_markdown, meta_refresh};
pub use x::{x_to_markdown, XFetch};

/// A converted document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebDoc {
    /// A short title (the Article title, "Name on X", or the page title).
    pub title: String,
    pub markdown: String,
    /// The link the document came from, shown at the bottom.
    pub source: String,
}

/// What to download for a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// An X post: download this API URL and pass it to [`x_to_markdown`].
    X { api: String, status_id: String },
    /// A text file (Markdown or plain): use the body as it is.
    Raw { url: String },
    /// A web page (or unknown): pass the body to [`body_to_markdown`].
    Page { url: String },
}

/// Normalise what the user pasted ("x.com/a/status/1", a GitHub blob link, ...) and decide
/// how to fetch it.
pub fn plan(input: &str) -> Result<Plan, String> {
    let mut url = input.trim().trim_matches(|c| c == '<' || c == '>' || c == '"').to_string();
    if url.is_empty() {
        return Err("Paste a link first".into());
    }
    if !url.contains("://") {
        url = format!("https://{url}");
    }
    let Some((scheme, rest)) = url.split_once("://") else { return Err("That doesn't look like a link".into()) };
    if scheme != "http" && scheme != "https" {
        return Err("Only http and https links can be opened".into());
    }
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("mobile.")).unwrap_or(&host).to_string();
    let path_only = path.split(['?', '#']).next().unwrap_or("");

    if matches!(host.as_str(), "x.com" | "twitter.com" | "fxtwitter.com" | "vxtwitter.com" | "fixupx.com" | "nitter.net") {
        // /<user>/status/<id>, /i/status/<id>, /i/web/status/<id>
        let parts: Vec<&str> = path_only.split('/').collect();
        if let Some(i) = parts.iter().position(|p| *p == "status" || *p == "statuses") {
            if let Some(id) = parts.get(i + 1).filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())) {
                return Ok(Plan::X { api: format!("https://api.fxtwitter.com/i/status/{id}"), status_id: id.to_string() });
            }
        }
        if parts.first() == Some(&"i") && parts.get(1) == Some(&"article") {
            return Err("Paste the link of the post that shares this Article (x.com/<name>/status/<number>)".into());
        }
        return Err("Paste the link of a post: x.com/<name>/status/<number>".into());
    }
    if host == "github.com" {
        // github.com/<owner>/<repo>/blob/<ref>/<path> → raw file
        let parts: Vec<&str> = path_only.split('/').collect();
        if parts.len() >= 5 && parts[2] == "blob" {
            let raw = format!("https://raw.githubusercontent.com/{}/{}/{}", parts[0], parts[1], parts[3..].join("/"));
            return Ok(Plan::Raw { url: raw });
        }
        if parts.len() == 2 || (parts.len() == 3 && parts[2].is_empty()) {
            // a repository: its README
            let raw = format!("https://raw.githubusercontent.com/{}/{}/HEAD/README.md", parts[0], parts[1]);
            return Ok(Plan::Raw { url: raw });
        }
    }
    if host == "gist.github.com" {
        let parts: Vec<&str> = path_only.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() == 2 {
            return Ok(Plan::Raw { url: format!("https://gist.githubusercontent.com/{}/{}/raw", parts[0], parts[1]) });
        }
    }
    let lower = path_only.to_ascii_lowercase();
    if host == "raw.githubusercontent.com"
        || host == "gist.githubusercontent.com"
        || [".md", ".markdown", ".mdown", ".txt", ".text"].iter().any(|e| lower.ends_with(e))
    {
        return Ok(Plan::Raw { url });
    }
    Ok(Plan::Page { url })
}

/// Decode a downloaded body (BOM-aware UTF-8/UTF-16, else lossy UTF-8).
pub fn decode(bytes: &[u8]) -> String {
    if let Some(b) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(b).into_owned();
    }
    let utf16 = |b: &[u8], le: bool| {
        let units: Vec<u16> = b.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(b) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(b, true);
    }
    if let Some(b) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(b, false);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// A downloaded body of a [`Plan::Page`] or [`Plan::Raw`] link, as Markdown. HTML is reduced
/// to its readable part; anything else is kept as text.
pub fn body_to_markdown(body: &str, url: &str, raw: bool) -> WebDoc {
    let head = body.trim_start().get(..512).unwrap_or(body.trim_start()).to_ascii_lowercase();
    let is_html = !raw && (head.starts_with("<!doctype html") || head.starts_with("<html") || head.contains("<head") || head.contains("<body"));
    if is_html {
        return html_to_markdown(body, url);
    }
    let title = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .unwrap_or_default();
    // relative images and links in a fetched file point next to it on the web
    let markdown = html::absolutize(&body.replace("\r\n", "\n"), url);
    WebDoc { title, markdown, source: url.to_string() }
}

/// Escape characters that would turn plain text into Markdown syntax.
pub(crate) fn escape_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escape what only matters at the start of a line (`# `, `- `, `1. `, `> `).
pub(crate) fn escape_line_start(s: &str) -> String {
    let t = s.trim_start();
    let lead = &s[..s.len() - t.len()];
    let needs = t.starts_with('#')
        || t.starts_with("- ")
        || t.starts_with("+ ")
        || t.starts_with("= ")
        || {
            let d = t.bytes().take_while(u8::is_ascii_digit).count();
            d > 0 && (t[d..].starts_with(". ") || t[d..].starts_with(") "))
        };
    if !needs {
        return s.to_string();
    }
    if t.starts_with('#') || t.starts_with('-') || t.starts_with('+') || t.starts_with('=') {
        format!("{lead}\\{t}")
    } else {
        let d = t.bytes().take_while(u8::is_ascii_digit).count();
        format!("{lead}{}\\{}", &t[..d], &t[d..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans() {
        assert_eq!(
            plan("x.com/jack/status/20?s=20").unwrap(),
            Plan::X { api: "https://api.fxtwitter.com/i/status/20".into(), status_id: "20".into() }
        );
        assert!(matches!(plan("https://twitter.com/i/web/status/123").unwrap(), Plan::X { status_id, .. } if status_id == "123"));
        assert!(plan("https://x.com/jack").is_err());
        assert_eq!(
            plan("https://github.com/o/r/blob/main/docs/a.md").unwrap(),
            Plan::Raw { url: "https://raw.githubusercontent.com/o/r/main/docs/a.md".into() }
        );
        assert_eq!(plan("github.com/o/r").unwrap(), Plan::Raw { url: "https://raw.githubusercontent.com/o/r/HEAD/README.md".into() });
        assert!(matches!(plan("https://example.com/notes.MD").unwrap(), Plan::Raw { .. }));
        assert!(matches!(plan("https://example.com/post").unwrap(), Plan::Page { .. }));
        assert!(plan("ftp://example.com/a").is_err());
        assert!(plan("   ").is_err());
    }

    #[test]
    fn escaping() {
        assert_eq!(escape_inline("a*b_[c]"), "a\\*b\\_\\[c\\]");
        assert_eq!(escape_line_start("# not a heading"), "\\# not a heading");
        assert_eq!(escape_line_start("2. not a list"), "2\\. not a list");
        assert_eq!(escape_line_start("plain"), "plain");
    }

    #[test]
    fn raw_text_kept() {
        let d = body_to_markdown("# Title\r\n\r\nbody", "https://e.com/a.md", true);
        assert_eq!(d.title, "Title");
        assert_eq!(d.markdown, "# Title\n\nbody");
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }
}

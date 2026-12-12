//! Web pages: keep the readable part (Mozilla Readability's method, via `dom_smoothie`), then
//! convert that HTML to Markdown (`htmd`). Relative links and images are made absolute so the
//! document still works once it's saved somewhere else.

use crate::WebDoc;

pub fn html_to_markdown(html: &str, url: &str) -> WebDoc {
    let (title, content) = match readable(html, url) {
        Some(r) => r,
        None => (page_title(html), html.to_string()),
    };
    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["script", "style", "noscript", "iframe", "form", "button", "svg", "nav", "footer"])
        .build();
    let md = converter.convert(&content).unwrap_or_default();
    let md = absolutize(&tidy(&md), url);
    let title = if title.trim().is_empty() { host_of(url).to_string() } else { title.trim().to_string() };
    // start with the title as a heading unless the page already does
    let first = md.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let markdown = if first.trim_start_matches('#').trim() == title || title.is_empty() {
        md
    } else {
        format!("# {}\n\n{md}", crate::escape_inline(&title))
    };
    WebDoc { title, markdown, source: url.to_string() }
}

/// The target of a `<meta http-equiv="refresh" content="0; url=...">` redirect page.
pub fn meta_refresh(html: &str, base: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let head_end = lower.find("</head>").unwrap_or(lower.len().min(4096));
    let head = &lower[..head_end];
    let i = head.find("http-equiv=\"refresh\"").or_else(|| head.find("http-equiv='refresh'")).or_else(|| head.find("http-equiv=refresh"))?;
    let tag_start = head[..i].rfind('<')?;
    let tag_end = i + head[i..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let u = tag.to_ascii_lowercase().find("url=")?;
    let target: String = tag[u + 4..].trim_start_matches(['\'', '"']).chars().take_while(|c| !matches!(c, '"' | '\'' | '>' | ' ')).collect();
    if target.is_empty() {
        return None;
    }
    Some(join(base, &target))
}

fn readable(html: &str, url: &str) -> Option<(String, String)> {
    let mut r = dom_smoothie::Readability::new(html, Some(url), None).ok()?;
    let a = r.parse().ok()?;
    let content = a.content.to_string();
    if content.trim().is_empty() {
        return None;
    }
    Some((a.title.to_string(), content))
}

fn page_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(s) = lower.find("<title") else { return String::new() };
    let Some(gt) = lower[s..].find('>') else { return String::new() };
    let start = s + gt + 1;
    let Some(end) = lower[start..].find("</title>") else { return String::new() };
    html[start..start + end].trim().replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"")
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest)
}

/// At most one blank line in a row, no trailing spaces.
fn tidy(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut blank = 0;
    for line in md.lines() {
        let l = line.trim_end();
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim().to_string() + "\n"
}

/// Resolve `](/path)` and `](rel)` targets against the page URL.
pub(crate) fn absolutize(md: &str, base: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(i) = rest.find("](") {
        out.push_str(&rest[..i + 2]);
        rest = &rest[i + 2..];
        let end = rest.find([')', ' ']).unwrap_or(rest.len());
        let target = &rest[..end];
        out.push_str(&join(base, target));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn join(base: &str, target: &str) -> String {
    let t = target.trim_start_matches('<').trim_end_matches('>');
    if t.is_empty() || t.contains("://") || t.starts_with('#') || t.starts_with("mailto:") || t.starts_with("data:") {
        return target.to_string();
    }
    let Some((scheme, rest)) = base.split_once("://") else { return target.to_string() };
    let host = rest.split('/').next().unwrap_or("");
    if let Some(t2) = t.strip_prefix("//") {
        return format!("{scheme}://{t2}");
    }
    if t.starts_with('/') {
        return format!("{scheme}://{host}{t}");
    }
    let path = rest[host.len()..].split(['?', '#']).next().unwrap_or("");
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    format!("{scheme}://{host}{dir}{t}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects() {
        let h = r#"<html><head><meta http-equiv="refresh" content="0; url=/2024/a/"></head><body>x</body></html>"#;
        assert_eq!(meta_refresh(h, "https://b.org/old.html").as_deref(), Some("https://b.org/2024/a/"));
        assert_eq!(meta_refresh("<html><head></head></html>", "https://b.org"), None);
    }

    #[test]
    fn joins() {
        assert_eq!(join("https://e.com/a/b.html", "/img.png"), "https://e.com/img.png");
        assert_eq!(join("https://e.com/a/b.html?x=1", "c.png"), "https://e.com/a/c.png");
        assert_eq!(join("https://e.com", "//cdn.e.com/x.png"), "https://cdn.e.com/x.png");
        assert_eq!(join("https://e.com/a", "https://o.com/y"), "https://o.com/y");
        assert_eq!(join("https://e.com/a", "#top"), "#top");
        assert_eq!(absolutize("![a](/i.png) [b](c \"t\")", "https://e.com/d/p"), "![a](https://e.com/i.png) [b](https://e.com/d/c \"t\")");
    }

    #[test]
    fn page_to_markdown() {
        let html = r#"<!doctype html><html><head><title>Fast notes</title></head><body>
            <nav><a href="/">Home</a> <a href="/about">About</a></nav>
            <article><h1>Fast notes</h1>
            <p>PeekMD opens files <strong>quickly</strong>. It reads them with a memory map and draws
            only what is on screen, so even very large logs open at once. See the
            <a href="/bench">benchmarks</a> for the numbers.</p>
            <p>Another paragraph with enough words in it that the readability scoring keeps this
            article and drops the navigation around it, as a real page would have.</p>
            <ul><li>one</li><li>two</li></ul>
            <img src="/shot.png" alt="shot">
            <pre><code>cargo build --release</code></pre>
            </article><footer>© 2026</footer></body></html>"#;
        let d = html_to_markdown(html, "https://e.com/posts/fast");
        assert_eq!(d.title, "Fast notes");
        assert!(d.markdown.contains("**quickly**"), "{}", d.markdown);
        assert!(d.markdown.contains("[benchmarks](https://e.com/bench)"), "{}", d.markdown);
        assert!(d.markdown.contains("https://e.com/shot.png"), "{}", d.markdown);
        assert!(d.markdown.contains("cargo build --release"), "{}", d.markdown);
        assert!(!d.markdown.contains("About"), "{}", d.markdown);
        assert!(!d.markdown.contains("© 2026"), "{}", d.markdown);
    }
}

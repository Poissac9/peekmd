//! X posts and Articles (FxTwitter API JSON) to Markdown.
//!
//! - A post: its author, text (links and @mentions kept as links), photos, video (as a
//!   linked thumbnail) and the post it quotes, as a block quote.
//! - An Article: title, byline, cover image, then the body. Article bodies are Draft.js
//!   blocks; offsets in them count Unicode code points, and `entityRanges[].key` names an
//!   entry of `entityMap` by its `key` field (the array order means nothing). Posts embedded
//!   in an Article are fetched one by one and shown like quotes.

use serde_json::Value;

use crate::{WebDoc, escape_inline, escape_line_start};

/// Fetches the API JSON of another post by its id (for posts embedded in an Article).
pub type XFetch<'a> = dyn FnMut(&str) -> Option<String> + 'a;

/// Most embedded posts fetched for one Article.
const MAX_EMBEDS: usize = 25;

pub fn x_to_markdown(json: &str, fetch: &mut XFetch) -> Result<WebDoc, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "X didn't send a readable answer. Try again in a moment.".to_string())?;
    let code = v["code"].as_i64().unwrap_or(200);
    let tweet = &v["tweet"];
    if code != 200 || !tweet.is_object() {
        let msg = v["message"].as_str().unwrap_or("");
        return Err(match code {
            401 | 403 => "This post is private or age-restricted, so it can't be opened without signing in to X.".into(),
            404 => "That post doesn't exist or was deleted.".into(),
            _ => format!("X couldn't send this post ({code} {msg}).").trim().to_string(),
        });
    }
    let url = tweet["url"].as_str().unwrap_or("").to_string();
    if tweet["article"].is_object() {
        Ok(article(tweet, fetch, &url))
    } else {
        Ok(post(tweet, &url))
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn author(t: &Value) -> (String, String) {
    (s(&t["author"], "name").to_string(), s(&t["author"], "screen_name").to_string())
}

/// "Mon Jul 13 18:24:10 +0000 2026" or "2026-01-13T16:09:17.000Z" → "Jul 13, 2026".
pub(crate) fn short_date(d: &str) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let p: Vec<&str> = d.split_whitespace().collect();
    if p.len() == 6 {
        return format!("{} {}, {}", p[1], p[2].trim_start_matches('0'), p[5]);
    }
    let date = d.split('T').next().unwrap_or("");
    let n: Vec<&str> = date.split('-').collect();
    if n.len() == 3 {
        if let (Ok(m), Ok(day)) = (n[1].parse::<usize>(), n[2].parse::<u32>()) {
            if (1..=12).contains(&m) {
                return format!("{} {}, {}", M[m - 1], day, n[0]);
            }
        }
    }
    String::new()
}

/// Post text to Markdown: escape, keep line breaks, link URLs and @mentions.
pub(crate) fn text_to_md(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut l = String::new();
        for (i, word) in line.split(' ').enumerate() {
            if i > 0 {
                l.push(' ');
            }
            l.push_str(&word_to_md(word));
        }
        out.push(escape_line_start(&l));
    }
    // single newlines are line breaks in a post; blank lines stay paragraph breaks
    let mut md = String::new();
    for (i, l) in out.iter().enumerate() {
        md.push_str(l);
        if i + 1 < out.len() {
            let next_blank = out[i + 1].trim().is_empty();
            md.push_str(if l.trim().is_empty() || next_blank { "\n" } else { "  \n" });
        }
    }
    md
}

fn word_to_md(w: &str) -> String {
    if w.starts_with("https://") || w.starts_with("http://") {
        let end = w.trim_end_matches(['.', ',', '!', '?', ')', ';', ':', '"', '\'']).len();
        let (u, tail) = w.split_at(end);
        if u.contains("x.com/i/article/") {
            return escape_inline(tail);
        }
        return format!("<{u}>{}", escape_inline(tail));
    }
    if let Some(h) = w.strip_prefix('@') {
        let n = h.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').count();
        if n > 0 {
            let (name, tail) = h.split_at(n);
            return format!("[@{name}](https://x.com/{name}){}", escape_inline(tail));
        }
    }
    escape_inline(w)
}

fn media_md(t: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for p in t["media"]["photos"].as_array().into_iter().flatten() {
        let alt = escape_inline(p["altText"].as_str().unwrap_or("Photo"));
        out.push(format!("![{alt}]({})", s(p, "url")));
    }
    for v in t["media"]["videos"].as_array().into_iter().flatten() {
        let thumb = s(v, "thumbnail_url");
        let url = s(v, "url");
        if thumb.is_empty() {
            out.push(format!("[▶ Video]({url})"));
        } else {
            out.push(format!("[![▶ Video]({thumb})]({url})"));
        }
    }
    out
}

/// A post shown inside another document: a block quote with author, date, text and media.
fn card(t: &Value) -> String {
    let (name, handle) = author(t);
    let url = s(t, "url");
    let date = short_date(s(t, "created_at"));
    let mut lines = vec![format!(
        "**{}** [@{handle}]({}){}",
        escape_inline(&name),
        if url.is_empty() { format!("https://x.com/{handle}") } else { url.to_string() },
        if date.is_empty() { String::new() } else { format!(" · {date}") }
    )];
    let text = s(t, "text");
    if !text.trim().is_empty() {
        lines.push(String::new());
        lines.extend(text_to_md(text).lines().map(str::to_string));
    }
    if t["article"].is_object() {
        lines.push(String::new());
        lines.push(format!("**{}**", escape_inline(s(&t["article"], "title"))));
        let pre = s(&t["article"], "preview_text");
        if !pre.is_empty() {
            lines.push(String::new());
            lines.push(escape_inline(pre));
        }
    }
    for m in media_md(t) {
        lines.push(String::new());
        lines.push(m);
    }
    lines.iter().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

fn footer(url: &str, t: &Value) -> String {
    let mut parts = vec![format!("[View on X]({url})")];
    let date = short_date(s(t, "created_at"));
    if !date.is_empty() {
        parts.push(date);
    }
    if let Some(l) = t["likes"].as_u64() {
        parts.push(format!("{} likes", compact(l)));
    }
    format!("---\n\n<sub>{}</sub>\n", parts.join(" · "))
}

fn compact(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{:.1}K", n as f64 / 1e3).replace(".0K", "K"),
        _ => format!("{:.1}M", n as f64 / 1e6).replace(".0M", "M"),
    }
}

fn post(t: &Value, url: &str) -> WebDoc {
    let (name, handle) = author(t);
    let title = format!("{name} on X");
    let mut md = format!("# {}\n\n[@{handle}](https://x.com/{handle})\n\n", escape_inline(&title));
    let text = s(t, "text");
    if !text.trim().is_empty() {
        md.push_str(&text_to_md(text));
        md.push_str("\n\n");
    }
    for m in media_md(t) {
        md.push_str(&m);
        md.push_str("\n\n");
    }
    if t["quote"].is_object() {
        md.push_str(&card(&t["quote"]));
        md.push_str("\n\n");
    }
    md.push_str(&footer(url, t));
    WebDoc { title, markdown: md, source: url.to_string() }
}

// ------------------------------------------------------------------ Articles

#[derive(Clone, Copy, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

/// One Draft.js block's text with its inline styles and links, as Markdown.
fn inline(block: &Value, entities: &Value) -> String {
    let chars: Vec<char> = s(block, "text").chars().collect();
    let n = chars.len();
    let mut style = vec![Style::default(); n];
    let mut link: Vec<Option<String>> = vec![None; n];
    let span = |r: &Value| {
        let o = r["offset"].as_u64().unwrap_or(0) as usize;
        let l = r["length"].as_u64().unwrap_or(0) as usize;
        o.min(n)..(o + l).min(n)
    };
    for r in block["inlineStyleRanges"].as_array().into_iter().flatten() {
        let st = s(r, "style").to_ascii_lowercase();
        for st_ix in span(r) {
            let x = &mut style[st_ix];
            match st.as_str() {
                "bold" => x.bold = true,
                "italic" => x.italic = true,
                "strikethrough" => x.strike = true,
                "code" => x.code = true,
                _ => {}
            }
        }
    }
    for r in block["entityRanges"].as_array().into_iter().flatten() {
        if let Some(e) = entity(entities, &r["key"]) {
            if s(e, "type") == "LINK" {
                let u = s(&e["data"], "url").to_string();
                for i in span(r) {
                    link[i] = Some(u.clone());
                }
            }
        }
    }
    // runs of equal style and link
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        let l = link[i].clone();
        let mut j = i;
        let mut text = String::new();
        while j < n && link[j] == l {
            let st = style[j];
            let mut k = j;
            while k < n && link[k] == l && style[k] == st {
                k += 1;
            }
            let run: String = chars[j..k].iter().collect();
            text.push_str(&styled(&run, st));
            j = k;
        }
        match l {
            Some(u) if !text.trim().is_empty() => out.push_str(&format!("[{}]({})", text.trim(), u.replace(' ', "%20").replace(')', "%29"))),
            _ => out.push_str(&text),
        }
        i = j;
    }
    out
}

fn styled(run: &str, st: Style) -> String {
    let t = run.trim();
    if t.is_empty() {
        return run.to_string();
    }
    let lead = &run[..run.len() - run.trim_start().len()];
    let tail = &run[run.trim_end().len()..];
    let body = if st.code {
        format!("`{}`", t.replace('`', "'"))
    } else {
        let mut b = escape_inline(t);
        if st.strike {
            b = format!("~~{b}~~");
        }
        match (st.bold, st.italic) {
            (true, true) => b = format!("***{b}***"),
            (true, false) => b = format!("**{b}**"),
            (false, true) => b = format!("*{b}*"),
            _ => {}
        }
        b
    };
    format!("{lead}{body}{tail}")
}

/// The entity a range points to: matched by the entity's `key` field, not by position.
fn entity<'a>(entities: &'a Value, key: &Value) -> Option<&'a Value> {
    let k = match key {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return None,
    };
    entities.as_array()?.iter().find(|e| match &e["key"] {
        Value::String(s) => *s == k,
        Value::Number(n) => n.to_string() == k,
        _ => false,
    }).map(|e| &e["value"])
}

fn article(t: &Value, fetch: &mut XFetch, url: &str) -> WebDoc {
    let a = &t["article"];
    let title = s(a, "title").trim().to_string();
    let (name, handle) = author(t);
    let date = short_date(s(a, "created_at"));
    let mut md = format!("# {}\n\n", escape_inline(if title.is_empty() { "Article" } else { &title }));
    md.push_str(&format!(
        "By **{}** ([@{handle}](https://x.com/{handle})){}\n\n",
        escape_inline(&name),
        if date.is_empty() { String::new() } else { format!(" · {date}") }
    ));
    let cover = s(&a["cover_media"]["media_info"], "original_img_url");
    if !cover.is_empty() {
        md.push_str(&format!("![Cover]({cover})\n\n"));
    }
    let entities = &a["content"]["entityMap"];
    let media = a["media_entities"].as_array().cloned().unwrap_or_default();
    let mut embeds = 0;
    let mut ordered_n = 0usize;
    let mut prev_ty = String::new();
    for b in a["content"]["blocks"].as_array().into_iter().flatten() {
        let ty = s(b, "type");
        let is_list = ty.ends_with("list-item");
        if ty != "ordered-list-item" {
            ordered_n = 0;
        }
        let piece = match ty {
            "header-one" => format!("## {}", inline(b, entities)),
            "header-two" => format!("### {}", inline(b, entities)),
            "header-three" | "header-four" | "header-five" | "header-six" => format!("#### {}", inline(b, entities)),
            "blockquote" => inline(b, entities).lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
            "unordered-list-item" => format!("- {}", inline(b, entities)),
            "ordered-list-item" => {
                ordered_n += 1;
                format!("{ordered_n}. {}", inline(b, entities))
            }
            "code-block" => format!("```\n{}\n```", s(b, "text")),
            "atomic" => atomic(b, entities, &media, fetch, &mut embeds),
            _ => {
                let text = inline(b, entities);
                if text.trim().is_empty() {
                    String::new()
                } else {
                    text.split('\n').map(escape_line_start).collect::<Vec<_>>().join("  \n")
                }
            }
        };
        if piece.trim().is_empty() {
            continue;
        }
        if is_list && prev_ty == ty {
            // items of one list stay together
            while md.ends_with("\n\n") {
                md.pop();
            }
        }
        md.push_str(&piece);
        md.push_str("\n\n");
        prev_ty = ty.to_string();
    }
    md.push_str(&footer(url, t));
    WebDoc { title: if title.is_empty() { format!("{name} on X") } else { title }, markdown: md, source: url.to_string() }
}

fn atomic(b: &Value, entities: &Value, media: &[Value], fetch: &mut XFetch, embeds: &mut usize) -> String {
    let Some(r) = b["entityRanges"].as_array().and_then(|r| r.first()) else { return String::new() };
    let Some(e) = entity(entities, &r["key"]) else { return String::new() };
    let data = &e["data"];
    match s(e, "type") {
        "DIVIDER" => "---".into(),
        "MARKDOWN" => s(data, "markdown").trim().to_string(),
        "MEDIA" => {
            let caption = s(data, "caption");
            let mut out = Vec::new();
            for item in data["mediaItems"].as_array().into_iter().flatten() {
                let id = match &item["mediaId"] {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                let Some(m) = media.iter().find(|m| m["media_id"].as_str() == Some(&id) || m["media_id"].as_u64().map(|n| n.to_string()) == Some(id.clone())) else {
                    continue;
                };
                let info = &m["media_info"];
                if s(info, "__typename") == "ApiVideo" {
                    let best = info["variants"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| s(v, "content_type") == "video/mp4")
                        .max_by_key(|v| v["bit_rate"].as_u64().unwrap_or(0));
                    let poster = s(&info["preview_image"], "original_img_url");
                    if let Some(v) = best {
                        out.push(format!("[![▶ Video]({poster})]({})", s(v, "url")));
                    }
                } else {
                    let src = s(info, "original_img_url");
                    if !src.is_empty() {
                        let alt = if caption.is_empty() { "Image".to_string() } else { escape_inline(caption) };
                        out.push(format!("![{alt}]({src})"));
                    }
                }
            }
            if !caption.is_empty() && !out.is_empty() {
                out.push(format!("*{}*", escape_inline(caption)));
            }
            out.join("\n\n")
        }
        "TWEET" => {
            let id = match &data["tweetId"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return String::new(),
            };
            let fallback = format!("> [Post on X](https://x.com/i/status/{id})");
            if *embeds >= MAX_EMBEDS {
                return fallback;
            }
            *embeds += 1;
            fetch(&id)
                .and_then(|j| serde_json::from_str::<Value>(&j).ok())
                .filter(|v| v["tweet"].is_object())
                .map(|v| card(&v["tweet"]))
                .unwrap_or(fallback)
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POST: &str = r#"{"code":200,"message":"OK","tweet":{"url":"https://x.com/ada/status/1","text":"Shipping today!\nRead more: https://e.com/notes. Thanks @bob_2 *really*","author":{"name":"Ada L","screen_name":"ada"},"created_at":"Mon Jul 13 18:24:10 +0000 2026","likes":105931,
        "media":{"photos":[{"type":"photo","url":"https://pbs.twimg.com/media/a.jpg?name=orig"}],"videos":[{"url":"https://v.twimg.com/v.mp4","thumbnail_url":"https://pbs.twimg.com/t.jpg"}]},
        "quote":{"url":"https://x.com/bob_2/status/2","text":"original","author":{"name":"Bob","screen_name":"bob_2"},"created_at":"Sun Jul 12 10:00:00 +0000 2026"}}}"#;

    const ARTICLE: &str = r##"{"code":200,"tweet":{"url":"https://x.com/ada/status/9","text":"https://x.com/i/article/77","author":{"name":"Ada","screen_name":"ada"},"created_at":"Mon Jul 13 18:24:10 +0000 2026",
      "article":{"title":"How we made it fast","created_at":"2026-01-03T16:09:17.000Z","cover_media":{"media_info":{"original_img_url":"https://pbs.twimg.com/media/cover.jpg"}},
       "content":{"blocks":[
         {"type":"unstyled","text":"Hello 👋 bold and a link.","inlineStyleRanges":[{"offset":8,"length":4,"style":"Bold"}],"entityRanges":[{"key":1,"offset":19,"length":4}]},
         {"type":"header-one","text":"Part one"},
         {"type":"unordered-list-item","text":"first"},
         {"type":"unordered-list-item","text":"second"},
         {"type":"ordered-list-item","text":"a"},
         {"type":"ordered-list-item","text":"b"},
         {"type":"blockquote","text":"wise words"},
         {"type":"atomic","text":" ","entityRanges":[{"key":0,"offset":0,"length":1}]},
         {"type":"atomic","text":" ","entityRanges":[{"key":2,"offset":0,"length":1}]},
         {"type":"atomic","text":" ","entityRanges":[{"key":3,"offset":0,"length":1}]},
         {"type":"atomic","text":" ","entityRanges":[{"key":4,"offset":0,"length":1}]},
         {"type":"unstyled","text":"# not a heading"},
         {"type":"unstyled","text":""}
       ],
       "entityMap":[
         {"key":"4","value":{"type":"TWEET","data":{"tweetId":"5"}}},
         {"key":"0","value":{"type":"MEDIA","data":{"caption":"The chart","mediaItems":[{"mediaId":"100","mediaCategory":"DraftTweetImage"}]}}},
         {"key":"1","value":{"type":"LINK","data":{"url":"https://e.com/x"}}},
         {"key":"2","value":{"type":"DIVIDER","data":{}}},
         {"key":"3","value":{"type":"MARKDOWN","data":{"markdown":"```rust\nfn main() {}\n```"}}}
       ]},
       "media_entities":[{"media_id":"100","media_info":{"__typename":"ApiImage","original_img_url":"https://pbs.twimg.com/media/chart.jpg"}}]}}}"##;

    #[test]
    fn post_to_markdown() {
        let d = x_to_markdown(POST, &mut |_| None).unwrap();
        assert_eq!(d.title, "Ada L on X");
        let m = &d.markdown;
        assert!(m.starts_with("# Ada L on X\n"), "{m}");
        assert!(m.contains("Shipping today!  \nRead more: <https://e.com/notes>."), "{m}");
        assert!(m.contains("[@bob_2](https://x.com/bob_2)"), "{m}");
        assert!(m.contains("\\*really\\*"), "{m}");
        assert!(m.contains("![Photo](https://pbs.twimg.com/media/a.jpg?name=orig)"), "{m}");
        assert!(m.contains("[![▶ Video](https://pbs.twimg.com/t.jpg)](https://v.twimg.com/v.mp4)"), "{m}");
        assert!(m.contains("> **Bob** [@bob_2](https://x.com/bob_2/status/2) · Jul 12, 2026"), "{m}");
        assert!(m.contains("[View on X](https://x.com/ada/status/1) · Jul 13, 2026 · 105.9K likes"), "{m}");
    }

    #[test]
    fn article_to_markdown() {
        let mut asked = Vec::new();
        let d = x_to_markdown(ARTICLE, &mut |id| {
            asked.push(id.to_string());
            Some(r#"{"code":200,"tweet":{"url":"https://x.com/c/status/5","text":"embedded","author":{"name":"C","screen_name":"c"}}}"#.into())
        })
        .unwrap();
        let m = &d.markdown;
        assert_eq!(d.title, "How we made it fast");
        assert_eq!(asked, vec!["5"]);
        assert!(m.starts_with("# How we made it fast\n\nBy **Ada** ([@ada](https://x.com/ada)) · Jan 3, 2026"), "{m}");
        assert!(m.contains("![Cover](https://pbs.twimg.com/media/cover.jpg)"), "{m}");
        // code points: the emoji counts as one, so "bold" and "link" line up
        assert!(m.contains("Hello 👋 **bold** and a [link](https://e.com/x)."), "{m}");
        assert!(m.contains("## Part one"), "{m}");
        assert!(m.contains("- first\n- second\n\n1. a\n2. b"), "{m}");
        assert!(m.contains("> wise words"), "{m}");
        assert!(m.contains("![The chart](https://pbs.twimg.com/media/chart.jpg)\n\n*The chart*"), "{m}");
        assert!(m.contains("\n---\n"), "{m}");
        assert!(m.contains("```rust\nfn main() {}\n```"), "{m}");
        assert!(m.contains("> **C** [@c](https://x.com/c/status/5)\n>\n> embedded"), "{m}");
        assert!(m.contains("\\# not a heading"), "{m}");
    }

    #[test]
    fn errors() {
        assert!(x_to_markdown(r#"{"code":404,"message":"NOT_FOUND"}"#, &mut |_| None).unwrap_err().contains("doesn't exist"));
        assert!(x_to_markdown("<html>", &mut |_| None).is_err());
        assert_eq!(short_date("2026-12-01T00:00:00Z"), "Dec 1, 2026");
        assert_eq!(compact(1_260_000), "1.3M");
    }
}

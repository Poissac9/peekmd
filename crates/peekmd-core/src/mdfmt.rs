//! Markdown formatting commands for the source editor (bold, headings, lists, blocks…).
//!
//! Each command works on a *region*: the full lines that hold the selection, without the
//! final line break. It returns one replacement for part of that region and the selection
//! to show afterwards, all as byte offsets inside the region. Undo sees a single edit.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Fmt {
    Bold,
    Italic,
    Strike,
    Code,
    Highlight,
    /// `[text](url)`; the URL comes from the clipboard when it holds one
    Link(Option<String>),
    Image,
    /// 1–6; 0 turns a heading back into a paragraph
    Heading(u8),
    Bullet,
    Numbered,
    Task,
    Quote,
    CodeBlock,
    Math,
    Table,
    Rule,
    /// GitHub alert: `> [!NOTE]`
    Callout(&'static str),
    Details,
    /// remove inline marks and line markers
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub anchor: usize,
    pub head: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

/// Apply `fmt` to `region` with the selection `anchor..head` (offsets in the region).
pub fn apply(fmt: &Fmt, region: &str, anchor: usize, head: usize) -> Option<Change> {
    let sel = anchor.min(head)..anchor.max(head);
    match fmt {
        Fmt::Bold => Some(toggle_inline(region, sel, "**")),
        Fmt::Italic => Some(toggle_inline(region, sel, "*")),
        Fmt::Strike => Some(toggle_inline(region, sel, "~~")),
        Fmt::Code => Some(toggle_inline(region, sel, "`")),
        Fmt::Highlight => Some(toggle_inline(region, sel, "==")),
        Fmt::Link(url) => Some(link(region, sel, url.as_deref(), "")),
        Fmt::Image => Some(link(region, sel, None, "!")),
        Fmt::Heading(n) => Some(lines(region, anchor, head, |l| heading(l, *n))),
        Fmt::Bullet => Some(list(region, anchor, head, |_| "- ".into())),
        Fmt::Numbered => Some(list(region, anchor, head, |i| format!("{}. ", i + 1))),
        Fmt::Task => Some(list(region, anchor, head, |_| "- [ ] ".into())),
        Fmt::Quote => Some(quote(region, anchor, head)),
        Fmt::CodeBlock => Some(fence(region, sel, "```", "```")),
        Fmt::Math => Some(fence(region, sel, "$$", "$$")),
        Fmt::Details => Some(fence(region, sel, "<details>\n<summary>Details</summary>\n", "</details>")),
        Fmt::Callout(kind) => Some(callout(region, sel, kind)),
        Fmt::Table => Some(block(region, sel, "| Column | Column |\n| --- | --- |\n|  |  |", 2..8)),
        Fmt::Rule => Some(block(region, sel, "---", 3..3)),
        Fmt::Clear => Some(clear(region, sel)),
    }
}

// ------------------------------------------------------------ inline marks

fn toggle_inline(s: &str, mut sel: Range<usize>, m: &str) -> Change {
    let n = m.len();
    if sel.is_empty() {
        // the word under the caret, or a pair of marks to type into
        let a = s[..sel.start].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(sel.start, |(i, _)| i);
        let b = sel.start + s[sel.start..].char_indices().take_while(|(_, c)| is_word(*c)).last().map_or(0, |(i, c)| i + c.len_utf8());
        if a == b {
            // caret between empty marks: take them away again
            if s[..sel.start].ends_with(m) && s[sel.start..].starts_with(m) {
                let at = sel.start - n;
                return Change { range: at..sel.start + n, text: String::new(), anchor: at, head: at };
            }
            let at = sel.start;
            return Change { range: at..at, text: format!("{m}{m}"), anchor: at + n, head: at + n };
        }
        let caret = sel.start;
        let mut c = toggle_inline(s, a..b, m);
        // keep the caret on the same letter
        let shift = c.anchor as isize - a as isize;
        let p = (caret as isize + shift) as usize;
        c.anchor = p;
        c.head = p;
        return c;
    }
    // trim spaces at the ends of the selection: "**word **" doesn't render
    let t = &s[sel.clone()];
    sel.start += t.len() - t.trim_start().len();
    sel.end -= t.len() - t.trim_end().len();
    let inner = &s[sel.clone()];
    let single_star = m == "*";
    let lone = |before: &str, after: &str| {
        // for italic, "**" around the text is bold, not italic (unless "***")
        !single_star || {
            let b2 = before.ends_with("**") && !before.ends_with("***");
            let a2 = after.starts_with("**") && !after.starts_with("***");
            !(b2 && a2)
        }
    };
    // marks just outside the selection
    if s[..sel.start].ends_with(m) && s[sel.end..].starts_with(m) && lone(&s[..sel.start], &s[sel.end..]) {
        let r = sel.start - n..sel.end + n;
        return Change { range: r, text: inner.to_string(), anchor: sel.start - n, head: sel.end - n };
    }
    // marks inside the selection
    if inner.len() >= 2 * n && inner.starts_with(m) && inner.ends_with(m) && lone(inner, &inner[inner.len() - n..]) {
        let text = inner[n..inner.len() - n].to_string();
        let len = text.len();
        return Change { range: sel.clone(), text, anchor: sel.start, head: sel.start + len };
    }
    Change { range: sel.clone(), text: format!("{m}{inner}{m}"), anchor: sel.start + n, head: sel.end + n }
}

fn looks_like_url(t: &str) -> bool {
    let t = t.trim();
    (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("mailto:") || t.starts_with("www.")) && !t.contains(char::is_whitespace)
}

fn link(s: &str, sel: Range<usize>, url: Option<&str>, bang: &str) -> Change {
    let text = &s[sel.clone()];
    let url = url.map(str::trim).filter(|u| looks_like_url(u));
    let at = sel.start;
    let lead = bang.len() + 1; // "![" or "["
    if looks_like_url(text) {
        // a selected address becomes the target; the caret goes to the link text
        let out = format!("{bang}[]({})", text.trim());
        return Change { range: sel, text: out, anchor: at + lead, head: at + lead };
    }
    let label = if text.is_empty() { if bang.is_empty() { "text" } else { "alt text" } } else { text };
    match url {
        Some(u) => {
            let out = format!("{bang}[{label}]({u})");
            let end = at + out.len();
            if text.is_empty() {
                Change { range: sel, text: out, anchor: at + lead, head: at + lead + label.len() }
            } else {
                Change { range: sel, text: out, anchor: end, head: end }
            }
        }
        None => {
            let out = format!("{bang}[{label}](url)");
            if text.is_empty() {
                Change { range: sel, text: out, anchor: at + lead, head: at + lead + label.len() }
            } else {
                // select "url" so it can be typed over
                let u = at + lead + label.len() + 2;
                Change { range: sel, text: out, anchor: u, head: u + 3 }
            }
        }
    }
}

// ------------------------------------------------------------ line markers

fn indent_of(l: &str) -> usize {
    l.len() - l.trim_start_matches([' ', '\t']).len()
}

/// Length of a list marker at the start of `rest` ("- ", "1. ", "- [ ] ").
fn list_marker_len(rest: &str) -> Option<usize> {
    for b in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "+ [ ] "] {
        if rest.starts_with(b) {
            return Some(b.len());
        }
    }
    if ["- ", "* ", "+ "].iter().any(|b| rest.starts_with(b)) {
        return Some(2);
    }
    let d = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..10).contains(&d) && (rest[d..].starts_with(". ") || rest[d..].starts_with(") ")) {
        return Some(d + 2);
    }
    None
}

fn heading_len(l: &str) -> (usize, u8) {
    let h = l.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&h) && (l.len() == h || l.as_bytes()[h] == b' ') {
        ((h + 1).min(l.len()), h as u8)
    } else {
        (0, 0)
    }
}

/// Rewrite each line's leading marker: `f(line)` gives (old marker length, new marker),
/// where the marker sits right after the indent... or at column 0 for headings.
fn lines(s: &str, anchor: usize, head: usize, f: impl Fn(&str) -> (usize, usize, String)) -> Change {
    rewrite(s, anchor, head, |_, l| Some(f(l)))
}

/// `f(index among non-empty lines, line)` → Some((start, old_len, new_marker)) or None to keep.
fn rewrite(s: &str, anchor: usize, head: usize, f: impl Fn(usize, &str) -> Option<(usize, usize, String)>) -> Change {
    let mut out = String::with_capacity(s.len() + 16);
    // (old line start, marker start, old marker len, new marker len, new line start)
    let mut map = Vec::new();
    let mut pos = 0;
    let mut k = 0;
    for (i, l) in s.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let new_start = out.len();
        let edit = if l.trim().is_empty() && s.contains('\n') { None } else { f(k, l) };
        if !l.trim().is_empty() {
            k += 1;
        }
        match edit {
            Some((at, old, new)) => {
                out.push_str(&l[..at]);
                out.push_str(&new);
                out.push_str(&l[at + old..]);
                map.push((pos, at, old, new.len(), new_start));
            }
            None => {
                out.push_str(l);
                map.push((pos, 0, 0, 0, new_start));
            }
        }
        pos += l.len() + 1;
    }
    let tr = |p: usize| {
        let &(ls, at, old, new, ns) = map.iter().rev().find(|m| m.0 <= p).unwrap_or(&map[0]);
        let col = p - ls;
        if col <= at {
            ns + col
        } else if col < at + old {
            ns + at + new
        } else {
            ns + col - old + new
        }
    };
    let (a, h) = (tr(anchor), tr(head));
    Change { range: 0..s.len(), text: out, anchor: a, head: h }
}

fn heading(l: &str, n: u8) -> (usize, usize, String) {
    let (old, level) = heading_len(l);
    let new = if n == 0 || level == n { String::new() } else { format!("{} ", "#".repeat(n as usize)) };
    (0, old, new)
}

fn list(s: &str, anchor: usize, head: usize, marker: impl Fn(usize) -> String) -> Change {
    let probe = marker(0);
    let rows: Vec<&str> = s.split('\n').filter(|l| !l.trim().is_empty()).collect();
    // every line already has this kind of marker: take them off
    let same = |l: &str| {
        let r = &l[indent_of(l)..];
        match list_marker_len(r) {
            Some(len) => {
                let m = &r[..len];
                let task = m.contains('[');
                let num = m.as_bytes()[0].is_ascii_digit();
                let want_task = probe.contains('[');
                let want_num = probe.as_bytes()[0].is_ascii_digit();
                task == want_task && num == want_num
            }
            None => false,
        }
    };
    let off = !rows.is_empty() && rows.iter().all(|l| same(l));
    rewrite(s, anchor, head, |k, l| {
        let ind = indent_of(l);
        let rest = &l[ind..];
        let (hl, _) = heading_len(rest);
        let old = list_marker_len(rest).or_else(|| rest.starts_with("> ").then_some(2)).unwrap_or(hl);
        Some((ind, old, if off { String::new() } else { marker(k) }))
    })
}

fn quote(s: &str, anchor: usize, head: usize) -> Change {
    let rows: Vec<&str> = s.split('\n').filter(|l| !l.trim().is_empty()).collect();
    let off = !rows.is_empty() && rows.iter().all(|l| l.starts_with('>'));
    rewrite(s, anchor, head, |_, l| {
        if off {
            Some((0, if l.starts_with("> ") { 2 } else { 1 }, String::new()))
        } else {
            Some((0, 0, "> ".into()))
        }
    })
}

// ------------------------------------------------------------ blocks

/// Put `body` on lines of its own in place of the selection; `pick` selects part of it.
fn block(s: &str, sel: Range<usize>, body: &str, pick: Range<usize>) -> Change {
    let line_start = s[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = sel.end + s[sel.end..].find('\n').unwrap_or(s.len() - sel.end);
    let before = s[line_start..sel.start].trim().is_empty();
    let after = s[sel.end..line_end].trim().is_empty();
    let (range, lead, tail) = match (before, after) {
        (true, true) => (line_start..line_end, "", ""),
        (true, false) => (line_start..sel.end, "", "\n\n"),
        (false, true) => (sel.start..line_end, "\n\n", ""),
        (false, false) => (sel.clone(), "\n\n", "\n\n"),
    };
    let text = format!("{lead}{body}{tail}");
    let base = range.start + lead.len();
    Change { range, text, anchor: base + pick.start, head: base + pick.end }
}

fn fence(s: &str, sel: Range<usize>, open: &str, close: &str) -> Change {
    let inner = &s[sel.clone()];
    if inner.is_empty() {
        let body = format!("{open}\n\n{close}");
        let at = open.len() + 1;
        return block(s, sel, &body, at..at);
    }
    // whole lines when the selection covers them
    let ls = s[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let le = sel.end + s[sel.end..].find('\n').unwrap_or(s.len() - sel.end);
    let text = &s[ls..le];
    let body = format!("{open}\n{text}\n{close}");
    let len = body.len();
    Change { range: ls..le, text: body, anchor: ls, head: ls + len }
}

fn callout(s: &str, sel: Range<usize>, kind: &str) -> Change {
    let inner = &s[sel.clone()];
    if inner.trim().is_empty() {
        let body = format!("> [!{kind}]\n> ");
        let at = body.len();
        return block(s, sel, &body, at..at);
    }
    let ls = s[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let le = sel.end + s[sel.end..].find('\n').unwrap_or(s.len() - sel.end);
    let quoted: Vec<String> = s[ls..le].split('\n').map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect();
    let body = format!("> [!{kind}]\n{}", quoted.join("\n"));
    let len = body.len();
    Change { range: ls..le, text: body, anchor: ls, head: ls + len }
}

fn clear(s: &str, sel: Range<usize>) -> Change {
    let (ls, le) = if sel.is_empty() {
        (s[..sel.start].rfind('\n').map_or(0, |i| i + 1), sel.end + s[sel.end..].find('\n').unwrap_or(s.len() - sel.end))
    } else {
        (sel.start, sel.end)
    };
    let mut out = Vec::new();
    for l in s[ls..le].split('\n') {
        let ind = indent_of(l);
        let mut rest = &l[ind..];
        loop {
            if let Some(n) = list_marker_len(rest) {
                rest = &rest[n..];
            } else if let Some(r) = rest.strip_prefix("> ").or_else(|| rest.strip_prefix('>')) {
                rest = r;
            } else if heading_len(rest).0 > 0 {
                rest = &rest[heading_len(rest).0..];
            } else {
                break;
            }
        }
        let mut t = rest.to_string();
        for m in ["**", "__", "~~", "==", "`"] {
            t = t.replace(m, "");
        }
        // single * or _ used as emphasis (not inside words like snake_case)
        let chars: Vec<char> = t.chars().collect();
        let mut kept = String::with_capacity(t.len());
        for (i, &c) in chars.iter().enumerate() {
            let prev = i.checked_sub(1).map(|j| chars[j]);
            let next = chars.get(i + 1).copied();
            let inside = prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric);
            if (c == '*' || c == '_') && !inside {
                continue;
            }
            kept.push(c);
        }
        out.push(format!("{}{}", &l[..ind], kept));
    }
    let text = out.join("\n");
    let len = text.len();
    Change { range: ls..le, text, anchor: ls, head: ls + len }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(fmt: Fmt, s: &str, a: usize, h: usize) -> (String, String) {
        let c = apply(&fmt, s, a, h).unwrap();
        let mut out = s.to_string();
        out.replace_range(c.range.clone(), &c.text);
        let (x, y) = (c.anchor.min(c.head), c.anchor.max(c.head));
        (out.clone(), out[x..y].to_string())
    }

    #[test]
    fn bold_toggles() {
        assert_eq!(run(Fmt::Bold, "make it bold", 8, 12), ("make it **bold**".into(), "bold".into()));
        assert_eq!(run(Fmt::Bold, "make it **bold**", 10, 14), ("make it bold".into(), "bold".into()));
        assert_eq!(run(Fmt::Bold, "make it **bold**", 8, 16), ("make it bold".into(), "bold".into()));
        // caret in a word wraps the word, caret stays on its letter
        let c = apply(&Fmt::Bold, "a word here", 4, 4).unwrap();
        assert_eq!((c.range.clone(), c.text.as_str(), c.anchor), (2..6, "**word**", 6));
        // empty caret: marks to type between, and away again
        let c = apply(&Fmt::Bold, "a  b", 2, 2).unwrap();
        assert_eq!((c.text.as_str(), c.anchor), ("****", 4));
        let c = apply(&Fmt::Bold, "a **** b", 4, 4).unwrap();
        assert_eq!((c.range, c.text.as_str()), (2..6, ""));
        // trailing space stays outside
        assert_eq!(run(Fmt::Bold, "bold this", 0, 5).0, "**bold** this");
    }

    #[test]
    fn italic_inside_bold() {
        // italic on bold text adds a star pair, it does not strip the bold
        assert_eq!(run(Fmt::Italic, "**w**", 2, 3).0, "***w***");
        assert_eq!(run(Fmt::Italic, "***w***", 3, 4).0, "**w**");
        assert_eq!(run(Fmt::Code, "x y", 2, 3).0, "x `y`");
        assert_eq!(run(Fmt::Strike, "x y", 2, 3).0, "x ~~y~~");
    }

    #[test]
    fn links() {
        assert_eq!(run(Fmt::Link(None), "see docs", 4, 8), ("see [docs](url)".into(), "url".into()));
        assert_eq!(run(Fmt::Link(Some("https://a.b".into())), "see docs", 4, 8).0, "see [docs](https://a.b)");
        assert_eq!(run(Fmt::Link(None), "go https://a.b", 3, 14).0, "go [](https://a.b)");
        assert_eq!(run(Fmt::Link(None), "x ", 2, 2), ("x [text](url)".into(), "text".into()));
        assert_eq!(run(Fmt::Image, "", 0, 0), ("![alt text](url)".into(), "alt text".into()));
    }

    #[test]
    fn headings() {
        assert_eq!(run(Fmt::Heading(2), "Title", 2, 2).0, "## Title");
        assert_eq!(run(Fmt::Heading(2), "## Title", 5, 5).0, "Title");
        assert_eq!(run(Fmt::Heading(1), "### Title", 5, 5).0, "# Title");
        assert_eq!(run(Fmt::Heading(0), "### Title", 5, 5).0, "Title");
        let c = apply(&Fmt::Heading(3), "Title", 2, 2).unwrap();
        assert_eq!(c.anchor, 6);
    }

    #[test]
    fn lists() {
        assert_eq!(run(Fmt::Bullet, "a\nb", 0, 3).0, "- a\n- b");
        assert_eq!(run(Fmt::Bullet, "- a\n- b", 0, 7).0, "a\nb");
        assert_eq!(run(Fmt::Numbered, "a\n\nb\nc", 0, 6).0, "1. a\n\n2. b\n3. c");
        assert_eq!(run(Fmt::Numbered, "- a\n- b", 0, 7).0, "1. a\n2. b");
        assert_eq!(run(Fmt::Task, "  - a", 4, 4).0, "  - [ ] a");
        assert_eq!(run(Fmt::Task, "- [x] done", 0, 0).0, "done");
        assert_eq!(run(Fmt::Bullet, "## Head", 0, 0).0, "- Head");
        assert_eq!(run(Fmt::Quote, "a\nb", 0, 3).0, "> a\n> b");
        assert_eq!(run(Fmt::Quote, "> a\n> b", 0, 7).0, "a\nb");
        // caret keeps its letter
        let c = apply(&Fmt::Bullet, "word", 2, 2).unwrap();
        assert_eq!(c.anchor, 4);
    }

    #[test]
    fn blocks() {
        assert_eq!(run(Fmt::CodeBlock, "", 0, 0).0, "```\n\n```");
        assert_eq!(run(Fmt::CodeBlock, "let x = 1;", 0, 10).0, "```\nlet x = 1;\n```");
        assert_eq!(run(Fmt::Rule, "text", 4, 4).0, "text\n\n---");
        assert_eq!(run(Fmt::Table, "", 0, 0), ("| Column | Column |\n| --- | --- |\n|  |  |".into(), "Column".into()));
        assert_eq!(run(Fmt::Callout("NOTE"), "Be careful", 0, 10).0, "> [!NOTE]\n> Be careful");
        assert_eq!(run(Fmt::Clear, "## **Bold** and _it_ snake_case", 0, 0).0, "Bold and it snake_case");
    }
}

//! Copied HTML (a web page, Google Docs, Word, Excel, Notion…) to Markdown, for pasting.
//!
//! A small, forgiving parser and a renderer that keeps what Markdown can say: links,
//! bold/italic/strikethrough, inline code, headings, lists (nested, numbered, tasks),
//! quotes, code blocks with their language, tables and images. Everything else becomes
//! plain text. No dependencies, so the binary and start-up stay the same.

/// The result of [`convert`].
pub struct Converted {
    pub markdown: String,
    /// The HTML carried formatting that plain text would lose (a link, bold, a list…).
    pub formatted: bool,
    /// The copy was one image and nothing else (its address).
    pub only_image: Option<String>,
}

/// `source_url` is the page the HTML came from; relative links are resolved against it.
pub fn convert(html: &str, source_url: Option<&str>) -> Converted {
    let root = parse(html);
    let mut r = Renderer { base: source_url.filter(|u| u.starts_with("http")).map(str::to_string), formatted: false, images: Vec::new(), text_chars: 0, lang_hint: None };
    let blocks = r.blocks(&root.kids, &Inline::default());
    let markdown = join_blocks(&blocks);
    let only_image = (r.images.len() == 1 && r.text_chars == 0).then(|| r.images[0].clone());
    Converted { markdown, formatted: r.formatted, only_image }
}

// ---------------------------------------------------------------- parsing

#[derive(Debug, Default)]
struct Node {
    tag: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Child>,
}

#[derive(Debug)]
enum Child {
    Text(String),
    El(Node),
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    fn style(&self) -> String {
        self.attr("style").unwrap_or("").to_ascii_lowercase().replace(' ', "")
    }
    fn class(&self) -> &str {
        self.attr("class").unwrap_or("")
    }
}

const VOID: &[&str] = &["br", "img", "hr", "input", "meta", "link", "col", "area", "base", "embed", "source", "wbr", "param", "track"];
const RAW_SKIP: &[&str] = &["script", "style", "title", "template", "noscript", "svg", "math", "head", "textarea", "select", "button"];
/// A Word list marker (`1.`, `·`) lifted out of `<![if !supportLists]>`, kept as a text child.
const WORD_MARK: char = '\u{E001}';

fn parse(html: &str) -> Node {
    let mut stack: Vec<Node> = vec![Node { tag: "#root".into(), ..Default::default() }];
    let b = html.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let mut word_marker: Option<String> = None;

    fn flush(text: &mut String, stack: &mut [Node], marker: &mut Option<String>) {
        if text.is_empty() {
            return;
        }
        let t = decode_entities(text);
        text.clear();
        if let Some(m) = marker {
            m.push_str(&t);
        } else if let Some(top) = stack.last_mut() {
            top.kids.push(Child::Text(t));
        }
    }
    fn close_to(stack: &mut Vec<Node>, idx: usize) {
        while stack.len() > idx {
            let n = stack.pop().unwrap();
            stack.last_mut().unwrap().kids.push(Child::El(n));
        }
    }

    while i < b.len() {
        if b[i] != b'<' {
            let next = html[i..].find('<').map_or(b.len(), |p| i + p);
            text.push_str(&html[i..next]);
            i = next;
            continue;
        }
        let rest = &html[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map_or(rest.len(), |p| p + 3);
            continue;
        }
        if rest.starts_with("<![") {
            let end = rest.find(']').map(|p| rest[p..].find('>').map_or(rest.len(), |q| p + q + 1)).unwrap_or(rest.len());
            let inner = rest[3..end].to_ascii_lowercase();
            flush(&mut text, &mut stack, &mut word_marker);
            if inner.starts_with("if !supportlists") {
                word_marker = Some(String::new());
            } else if inner.starts_with("endif") {
                if let Some(m) = word_marker.take() {
                    let m = m.trim().to_string();
                    if !m.is_empty() {
                        stack.last_mut().unwrap().kids.push(Child::Text(format!("{WORD_MARK}{m}{WORD_MARK}")));
                    }
                }
            }
            i += end;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            i += rest.find('>').map_or(rest.len(), |p| p + 1);
            continue;
        }
        let closing = rest.starts_with("</");
        let name_start = if closing { 2 } else { 1 };
        let name_len = rest[name_start..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b':' || *c == b'-').count();
        if name_len == 0 {
            text.push('<');
            i += 1;
            continue;
        }
        let tag = rest[name_start..name_start + name_len].to_ascii_lowercase();
        let (attrs, self_closing, consumed) = parse_attrs(&rest[name_start + name_len..]);
        i += name_start + name_len + consumed;
        flush(&mut text, &mut stack, &mut word_marker);
        if closing {
            if let Some(idx) = stack.iter().rposition(|n| n.tag == tag) {
                if idx > 0 {
                    close_to(&mut stack, idx);
                }
            }
            continue;
        }
        if RAW_SKIP.contains(&tag.as_str()) && !self_closing {
            let close = format!("</{tag}");
            let lower = html[i..].to_ascii_lowercase();
            i += lower.find(&close).map_or(html.len() - i, |p| p + html[i + p..].find('>').map_or(0, |q| q + 1));
            continue;
        }
        // implied end tags
        let implied: &[&str] = match tag.as_str() {
            "p" => &["p"],
            "li" => &["li"],
            "td" | "th" => &["td", "th"],
            "tr" => &["tr", "td", "th"],
            "dt" | "dd" => &["dt", "dd"],
            _ => &[],
        };
        if !implied.is_empty() {
            let fence: &[&str] = match tag.as_str() {
                "li" => &["ul", "ol"],
                "td" | "th" | "tr" => &["table"],
                _ => &["div", "td", "th", "li", "blockquote"],
            };
            if let Some(idx) = stack.iter().rposition(|n| implied.contains(&n.tag.as_str()) || fence.contains(&n.tag.as_str())) {
                if implied.contains(&stack[idx].tag.as_str()) && idx > 0 {
                    close_to(&mut stack, idx);
                }
            }
        }
        let node = Node { tag: tag.clone(), attrs, kids: Vec::new() };
        if self_closing || VOID.contains(&tag.as_str()) {
            stack.last_mut().unwrap().kids.push(Child::El(node));
        } else {
            stack.push(node);
        }
    }
    flush(&mut text, &mut stack, &mut word_marker);
    close_to(&mut stack, 1);
    stack.pop().unwrap()
}

/// Attributes after the tag name, up to and including `>`. Returns (attrs, self-closing, bytes).
fn parse_attrs(s: &str) -> (Vec<(String, String)>, bool, usize) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut attrs = Vec::new();
    let mut self_closing = false;
    while i < b.len() {
        match b[i] {
            b'>' => return (attrs, self_closing, i + 1),
            b'/' => {
                self_closing = true;
                i += 1;
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                self_closing = false;
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
                    i += 1;
                }
                let name = s[start..i].to_ascii_lowercase();
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                let mut value = String::new();
                if i < b.len() && b[i] == b'=' {
                    i += 1;
                    while i < b.len() && b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                        let q = b[i];
                        let vs = i + 1;
                        i = vs + b[vs..].iter().position(|&c| c == q).unwrap_or(b.len() - vs);
                        value = decode_entities(&s[vs..i]);
                        i = (i + 1).min(b.len());
                    } else {
                        let vs = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        value = decode_entities(&s[vs..i]);
                    }
                }
                if !name.is_empty() {
                    attrs.push((name, value));
                }
            }
        }
    }
    (attrs, self_closing, b.len())
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(|e| e + 1);
        let decoded = end.filter(|&e| e > 1 && e <= 12).and_then(|e| {
            let name = &rest[1..e];
            let ch = if let Some(num) = name.strip_prefix('#') {
                let n = if let Some(h) = num.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
                n.and_then(char::from_u32)
            } else {
                Some(match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    "nbsp" => '\u{a0}',
                    "mdash" => '—',
                    "ndash" => '–',
                    "hellip" => '…',
                    "rsquo" => '\u{2019}',
                    "lsquo" => '\u{2018}',
                    "rdquo" => '\u{201d}',
                    "ldquo" => '\u{201c}',
                    "copy" => '©',
                    "reg" => '®',
                    "trade" => '™',
                    "middot" => '·',
                    "bull" => '•',
                    "laquo" => '«',
                    "raquo" => '»',
                    "times" => '×',
                    "deg" => '°',
                    "euro" => '€',
                    "larr" => '←',
                    "rarr" => '→',
                    "zwnj" | "zwj" | "shy" => '\u{200b}',
                    _ => return None,
                })
            }?;
            let len = e + usize::from(rest.as_bytes().get(e) == Some(&b';'));
            Some((ch, len))
        });
        match decoded {
            Some((ch, len)) => {
                if ch != '\u{200b}' {
                    out.push(ch);
                }
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------- rendering

const BLOCK: &[&str] = &[
    "p", "div", "section", "article", "main", "header", "footer", "aside", "nav", "figure", "figcaption", "address", "center", "form", "fieldset",
    "details", "summary", "dl", "dt", "dd", "body", "html", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "hr", "table",
    "thead", "tbody", "tfoot", "tr", "td", "th", "caption", "#root",
];

/// A block element, or an unknown wrapper around blocks (GitHub's `<markdown-accessiblity-table>`).
fn is_block(n: &Node) -> bool {
    BLOCK.contains(&n.tag.as_str()) || n.kids.iter().any(|k| matches!(k, Child::El(c) if is_block(c)))
}

#[derive(Clone, Copy, Default)]
struct Inline {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
    heading: bool,
    table: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Para,
    List,
    /// One Word list paragraph; neighbours join into a list.
    WordItem,
    Other,
}

struct Block {
    kind: Kind,
    text: String,
}

/// Hard line break inside a paragraph until the final pass.
const BR: char = '\u{E002}';

struct Renderer {
    base: Option<String>,
    formatted: bool,
    images: Vec<String>,
    text_chars: usize,
    /// Code language named by a wrapper (`<div class="highlight-source-rust"><pre>`).
    lang_hint: Option<String>,
}

const LANGS: &[&str] = &[
    "js", "javascript", "ts", "typescript", "jsx", "tsx", "json", "html", "css", "scss", "rust", "rs", "python", "py", "go", "java", "kotlin", "swift",
    "c", "cpp", "c++", "csharp", "cs", "php", "ruby", "rb", "bash", "sh", "shell", "zsh", "powershell", "ps1", "sql", "yaml", "yml", "toml", "xml",
    "markdown", "md", "lua", "dart", "scala", "r", "diff", "dockerfile", "graphql", "console", "text", "plaintext",
];

fn join_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut prev: Option<Kind> = None;
    for b in blocks {
        if b.text.trim().is_empty() {
            continue;
        }
        if let Some(p) = prev {
            out.push_str(if p == Kind::WordItem && b.kind == Kind::WordItem { "\n" } else { "\n\n" });
        }
        out.push_str(&b.text);
        prev = Some(b.kind);
    }
    out
}

impl Renderer {
    fn blocks(&mut self, kids: &[Child], st: &Inline) -> Vec<Block> {
        let mut out = Vec::new();
        let mut para = String::new();
        for k in kids {
            match k {
                Child::El(n) if is_block(n) => {
                    self.flush_para(&mut para, &mut out);
                    let hint = n.class().split_whitespace().find_map(|c| c.strip_prefix("highlight-source-")).map(str::to_string);
                    let saved = if hint.is_some() { std::mem::replace(&mut self.lang_hint, hint) } else { self.lang_hint.clone() };
                    self.block(n, st, &mut out);
                    self.lang_hint = saved;
                }
                _ => para.push_str(&self.inline_child(k, st)),
            }
        }
        self.flush_para(&mut para, &mut out);
        drop_language_labels(&mut out);
        out
    }

    fn flush_para(&mut self, para: &mut String, out: &mut Vec<Block>) {
        let text = finish_inline(para);
        para.clear();
        if !text.is_empty() {
            out.push(Block { kind: Kind::Para, text: escape_line_starts(&text) });
        }
    }

    fn block(&mut self, n: &Node, st: &Inline, out: &mut Vec<Block>) {
        match n.tag.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = (n.tag.as_bytes()[1] - b'0') as usize;
                // a heading's own permalink (`<a href="#syntax">`) is not a link worth keeping
                let text = finish_inline(&self.inline_kids(&n.kids, &Inline { heading: true, link: true, ..*st })).replace('\n', " ");
                if !text.is_empty() {
                    self.formatted = true;
                    out.push(Block { kind: Kind::Other, text: format!("{} {}", "#".repeat(level), text) });
                }
            }
            "p" if is_word_list_para(n) => {
                let (marker, level) = word_list_info(n);
                let mut body = finish_inline(&self.inline_kids(&n.kids, st));
                body = body.replace(WORD_MARK, "");
                if let Some(m) = &marker {
                    body = body.trim_start_matches(m.as_str()).trim_start().to_string();
                }
                let ordered = marker.as_deref().is_some_and(|m| m.trim_end_matches(['.', ')']).chars().all(|c| c.is_ascii_alphanumeric()) && m.len() <= 5);
                let bullet = if ordered { format!("{}.", marker.as_deref().unwrap().trim_end_matches(['.', ')'])) } else { "-".into() };
                self.formatted = true;
                out.push(Block { kind: Kind::WordItem, text: format!("{}{bullet} {body}", "  ".repeat(level.saturating_sub(1))) });
            }
            // a paragraph typed as "• item" (Reddit, chat apps, some docs) is a list item
            "p" | "div" if bullet_para(n) => {
                let body = finish_inline(&self.inline_kids(&n.kids, st));
                let body = body.trim_start().trim_start_matches(BULLETS).trim_start().to_string();
                if !body.is_empty() {
                    self.formatted = true;
                    out.push(Block { kind: Kind::WordItem, text: format!("- {body}") });
                }
            }
            "ul" | "ol" => {
                let text = self.list(n, st);
                if !text.is_empty() {
                    self.formatted = true;
                    out.push(Block { kind: Kind::List, text });
                }
            }
            "li" => {
                let body = join_blocks(&self.blocks(&n.kids, st));
                if !body.is_empty() {
                    self.formatted = true;
                    out.push(Block { kind: Kind::List, text: format!("- {}", indent_rest(&body, 2)) });
                }
            }
            "blockquote" => {
                let body = join_blocks(&self.blocks(&n.kids, st));
                if !body.is_empty() {
                    self.formatted = true;
                    let q = body.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n");
                    out.push(Block { kind: Kind::Other, text: q });
                }
            }
            "pre" => {
                let mut code = String::new();
                raw_text(&n.kids, &mut code);
                let code = code.trim_end_matches(['\n', '\r', ' ']).trim_start_matches(['\n', '\r']).replace('\u{a0}', " ");
                if !code.trim().is_empty() {
                    self.formatted = true;
                    self.text_chars += code.len();
                    let lang = code_language(n).or_else(|| self.lang_hint.clone()).unwrap_or_default();
                    let fence = "`".repeat(longest_run(&code, '`').max(2) + 1);
                    out.push(Block { kind: Kind::Other, text: format!("{fence}{lang}\n{code}\n{fence}") });
                }
            }
            "hr" => {
                self.formatted = true;
                out.push(Block { kind: Kind::Other, text: "---".into() });
            }
            "table" => {
                if let Some(t) = self.table(n, st) {
                    out.push(t);
                }
            }
            // structure without its own Markdown: render what is inside
            _ => out.extend(self.blocks(&n.kids, st)),
        }
    }

    fn list(&mut self, n: &Node, st: &Inline) -> String {
        let ordered = n.tag == "ol";
        let mut num: i64 = n.attr("start").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
        let mut items: Vec<String> = Vec::new();
        for k in &n.kids {
            let Child::El(c) = k else { continue };
            if c.tag == "ul" || c.tag == "ol" {
                // a list nested directly in a list belongs to the item before it
                let nested = self.list(c, st);
                if let Some(last) = items.last_mut() {
                    let w = last.lines().next().map_or(2, |l| l.find(' ').map_or(2, |p| p + 1));
                    last.push('\n');
                    last.push_str(&indent_all(&nested, w));
                } else {
                    items.push(nested);
                }
                continue;
            }
            if c.tag != "li" {
                continue;
            }
            let blocks = self.blocks(&c.kids, st);
            let mut body = String::new();
            for (i, b) in blocks.iter().filter(|b| !b.text.trim().is_empty()).enumerate() {
                if i > 0 {
                    body.push_str(if b.kind == Kind::List { "\n" } else { "\n\n" });
                }
                body.push_str(&b.text);
            }
            let marker = if ordered { format!("{num}.") } else { "-".to_string() };
            num += 1;
            let w = marker.len() + 1;
            let level: usize = c.attr("aria-level").and_then(|l| l.parse().ok()).unwrap_or(1);
            let pad = " ".repeat(level.saturating_sub(1) * w);
            items.push(format!("{pad}{marker} {}", indent_rest(body.trim(), w + pad.len())));
        }
        items.join("\n")
    }

    fn table(&mut self, n: &Node, st: &Inline) -> Option<Block> {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut aligns: Vec<&'static str> = Vec::new();
        fn collect<'a>(n: &'a Node, rows: &mut Vec<&'a Node>) {
            for k in &n.kids {
                if let Child::El(c) = k {
                    match c.tag.as_str() {
                        "tr" => rows.push(c),
                        "thead" | "tbody" | "tfoot" => collect(c, rows),
                        _ => {}
                    }
                }
            }
        }
        let mut trs = Vec::new();
        collect(n, &mut trs);
        let cell_st = Inline { table: true, ..*st };
        for tr in trs {
            let mut row = Vec::new();
            for k in &tr.kids {
                let Child::El(td) = k else { continue };
                if td.tag != "td" && td.tag != "th" {
                    continue;
                }
                let mut s = String::new();
                flatten_inline(self, &td.kids, &cell_st, &mut s);
                let s = finish_inline(&s).replace('\n', " ").replace('|', "\\|");
                if rows.is_empty() {
                    let style = td.style();
                    let a = td.attr("align").unwrap_or("").to_ascii_lowercase();
                    aligns.push(if a == "center" || style.contains("text-align:center") {
                        ":---:"
                    } else if a == "right" || style.contains("text-align:right") {
                        "---:"
                    } else {
                        "---"
                    });
                }
                let span: usize = td.attr("colspan").and_then(|c| c.parse().ok()).unwrap_or(1).clamp(1, 50);
                row.push(s);
                for _ in 1..span {
                    row.push(String::new());
                }
            }
            if !row.is_empty() {
                rows.push(row);
            }
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if rows.is_empty() || cols == 0 {
            return None;
        }
        // one cell is not a table (a single cell copied from a spreadsheet)
        if rows.len() == 1 && cols == 1 {
            let text = rows[0][0].clone();
            return (!text.is_empty()).then_some(Block { kind: Kind::Para, text });
        }
        self.formatted = true;
        aligns.resize(cols, "---");
        let mut out = String::new();
        for (i, r) in rows.iter().enumerate() {
            let mut cells = r.clone();
            cells.resize(cols, String::new());
            out.push_str(&format!("| {} |\n", cells.join(" | ")));
            if i == 0 {
                out.push_str(&format!("| {} |\n", aligns[..cols].join(" | ")));
            }
        }
        out.pop();
        Some(Block { kind: Kind::Other, text: out })
    }

    fn inline_kids(&mut self, kids: &[Child], st: &Inline) -> String {
        let mut s = String::new();
        for k in kids {
            s.push_str(&self.inline_child(k, st));
        }
        s
    }

    fn inline_child(&mut self, k: &Child, st: &Inline) -> String {
        match k {
            Child::Text(t) => {
                let collapsed = collapse_ws(t);
                self.text_chars += collapsed.trim().chars().filter(|&c| c != WORD_MARK).count();
                if st.code { collapsed } else { escape_text(&collapsed) }
            }
            Child::El(n) => self.inline_el(n, st),
        }
    }

    fn inline_el(&mut self, n: &Node, st: &Inline) -> String {
        let style = n.style();
        match n.tag.as_str() {
            "br" => {
                if st.heading || st.table {
                    " ".into()
                } else {
                    BR.to_string()
                }
            }
            "img" => {
                let src = n.attr("src").unwrap_or("").trim();
                let alt = collapse_ws(n.attr("alt").unwrap_or("")).trim().to_string();
                if src.is_empty() || src.starts_with("data:") {
                    return escape_text(&alt);
                }
                let src = self.resolve(src);
                self.images.push(src.clone());
                self.formatted = true;
                format!("![{}]({})", escape_text(&alt), escape_dest(&src))
            }
            "input" if n.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) => {
                self.formatted = true;
                if n.attr("checked").is_some() { "[x] ".into() } else { "[ ] ".into() }
            }
            "a" => {
                let inner = self.inline_kids(&n.kids, &Inline { link: true, ..*st });
                let href = n.attr("href").unwrap_or("").trim();
                if st.link || href.is_empty() || href.starts_with('#') && self.base.is_none() || href.to_ascii_lowercase().starts_with("javascript:") {
                    return inner;
                }
                let href = self.resolve(href);
                let text = inner.trim();
                if text.is_empty() {
                    return inner;
                }
                self.formatted = true;
                let (lead, _, trail) = split_ws(&inner);
                let plain = text.replace('\\', "");
                if plain == href || format!("mailto:{plain}") == href {
                    return format!("{lead}<{href}>{trail}");
                }
                format!("{lead}[{text}]({}){trail}", escape_dest(&href))
            }
            "code" | "kbd" | "samp" | "tt" if !st.code => {
                let mut raw = String::new();
                raw_text(&n.kids, &mut raw);
                let raw = collapse_ws(&raw.replace('\u{a0}', " "));
                self.text_chars += raw.trim().len();
                code_span(self, &raw)
            }
            "strong" | "b" => {
                // Google Docs wraps the whole copy in <b style="font-weight:normal">
                if style.contains("font-weight:normal") || style.contains("font-weight:400") {
                    return self.inline_kids(&n.kids, st);
                }
                self.emph(n, st, "**", |s| s.bold, |s| s.bold = true)
            }
            "em" | "i" | "cite" | "dfn" => self.emph(n, st, "*", |s| s.italic, |s| s.italic = true),
            "del" | "s" | "strike" => self.emph(n, st, "~~", |s| s.strike, |s| s.strike = true),
            _ => {
                // styled spans (Google Docs, Word): weight, slant, line-through, monospace
                let bold = (style.contains("font-weight:bold") || ["600", "700", "800", "900"].iter().any(|w| style.contains(&format!("font-weight:{w}"))))
                    && !st.heading;
                let italic = style.contains("font-style:italic");
                let strike = style.contains("line-through");
                let mono = ["monospace", "courier", "consolas", "menlo", "monaco"].iter().any(|f| style.contains(&format!("font-family:{f}")) || style.contains(&format!("font-family:'{f}")) || style.contains(&format!("font-family:\"{f}")));
                if mono && !st.code {
                    let mut raw = String::new();
                    raw_text(&n.kids, &mut raw);
                    let raw = collapse_ws(&raw.replace('\u{a0}', " "));
                    self.text_chars += raw.trim().len();
                    return code_span(self, &raw);
                }
                let mut s = *st;
                let mut wraps: Vec<&str> = Vec::new();
                if bold && !st.bold {
                    s.bold = true;
                    wraps.push("**");
                }
                if italic && !st.italic {
                    s.italic = true;
                    wraps.push("*");
                }
                if strike && !st.strike {
                    s.strike = true;
                    wraps.push("~~");
                }
                let mut inner = self.inline_kids(&n.kids, &s);
                for w in wraps.iter().rev() {
                    inner = wrap(self, &inner, w);
                }
                inner
            }
        }
    }

    fn emph(&mut self, n: &Node, st: &Inline, mark: &str, has: fn(&Inline) -> bool, set: fn(&mut Inline)) -> String {
        if has(st) || st.heading && mark == "**" {
            return self.inline_kids(&n.kids, st);
        }
        let mut s = *st;
        set(&mut s);
        let inner = self.inline_kids(&n.kids, &s);
        wrap(self, &inner, mark)
    }

    fn resolve(&self, href: &str) -> String {
        let href = href.trim();
        let has_scheme = href.find(':').is_some_and(|p| p > 0 && href[..p].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-' || c == b'.'));
        let Some(base) = self.base.as_deref() else { return href.to_string() };
        if has_scheme {
            return href.to_string();
        }
        let scheme_end = base.find("://").map_or(0, |p| p + 3);
        let origin_end = base[scheme_end..].find('/').map_or(base.len(), |p| scheme_end + p);
        if let Some(rest) = href.strip_prefix("//") {
            return format!("{}{rest}", &base[..scheme_end]);
        }
        if href.starts_with('/') {
            return format!("{}{href}", &base[..origin_end]);
        }
        let no_frag = base.split('#').next().unwrap_or(base);
        if href.starts_with('#') {
            return format!("{no_frag}{href}");
        }
        let no_query = no_frag.split('?').next().unwrap_or(no_frag);
        if href.starts_with('?') {
            return format!("{no_query}{href}");
        }
        let dir_end = no_query.rfind('/').filter(|&p| p >= origin_end).map_or(no_query.len(), |p| p + 1);
        let mut path: Vec<&str> = no_query[origin_end..dir_end].split('/').filter(|s| !s.is_empty()).collect();
        for seg in href.split('/') {
            match seg {
                "." => {}
                ".." => {
                    path.pop();
                }
                s => path.push(s),
            }
        }
        format!("{}/{}", &base[..origin_end], path.join("/"))
    }
}

/// Everything inside a table cell or other inline-only place as one line of inline Markdown.
fn flatten_inline(r: &mut Renderer, kids: &[Child], st: &Inline, out: &mut String) {
    for k in kids {
        match k {
            Child::El(n) if is_block(n) => {
                out.push(' ');
                flatten_inline(r, &n.kids, st, out);
                out.push(' ');
            }
            _ => out.push_str(&r.inline_child(k, st)),
        }
    }
}

fn wrap(r: &mut Renderer, inner: &str, mark: &str) -> String {
    let (lead, core, trail) = split_ws(inner);
    if core.is_empty() || core.chars().all(|c| c == BR) {
        return inner.to_string();
    }
    r.formatted = true;
    format!("{lead}{mark}{core}{mark}{trail}")
}

fn code_span(r: &mut Renderer, raw: &str) -> String {
    let (lead, core, trail) = split_ws(raw);
    if core.is_empty() {
        return raw.to_string();
    }
    r.formatted = true;
    let ticks = "`".repeat(longest_run(core, '`') + 1);
    let pad = if core.starts_with('`') || core.ends_with('`') { " " } else { "" };
    format!("{lead}{ticks}{pad}{core}{pad}{ticks}{trail}")
}

fn split_ws(s: &str) -> (&str, &str, &str) {
    let ws = |c: char| c.is_whitespace() || c == BR;
    let core_start = s.len() - s.trim_start_matches(ws).len();
    let core = s[core_start..].trim_end_matches(ws);
    (&s[..core_start], core, &s[core_start + core.len()..])
}

fn raw_text(kids: &[Child], out: &mut String) {
    for k in kids {
        match k {
            Child::Text(t) => out.push_str(t),
            Child::El(n) if n.tag == "br" => out.push('\n'),
            Child::El(n) => {
                // a line per block inside <pre> (some highlighters wrap each line in a div)
                let block_line = matches!(n.tag.as_str(), "div" | "p" | "tr") && !out.is_empty() && !out.ends_with('\n');
                if block_line {
                    out.push('\n');
                }
                raw_text(&n.kids, out);
            }
        }
    }
}

fn code_language(pre: &Node) -> Option<String> {
    let mut classes = pre.class().to_string();
    for k in &pre.kids {
        if let Child::El(c) = k {
            if c.tag == "code" {
                classes.push(' ');
                classes.push_str(c.class());
            }
        }
    }
    if let Some(l) = pre.attr("data-language").or(pre.attr("lang")) {
        return Some(l.to_string());
    }
    let words: Vec<&str> = classes.split_whitespace().collect();
    for (i, c) in words.iter().enumerate() {
        for p in ["language-", "lang-", "highlight-source-"] {
            if let Some(l) = c.strip_prefix(p) {
                if !l.is_empty() && l.len() < 20 {
                    return Some(l.to_string());
                }
            }
        }
        // MDN and other SyntaxHighlighter users: class="brush: js"
        if *c == "brush:" {
            if let Some(l) = words.get(i + 1) {
                return Some(l.to_string());
            }
        }
    }
    None
}

/// Doc sites print the language above a code block ("js"); keep it on the fence instead.
fn drop_language_labels(blocks: &mut Vec<Block>) {
    let mut i = 0;
    while i + 1 < blocks.len() {
        let label = blocks[i].text.trim().to_ascii_lowercase();
        let next = &blocks[i + 1].text;
        let is_code = blocks[i].kind == Kind::Para && next.starts_with("```");
        if is_code && LANGS.contains(&label.as_str()) {
            let fence_end = next.find(|c| c != '`').unwrap_or(next.len());
            let first_line = next.lines().next().unwrap_or("");
            if first_line.len() == fence_end {
                // the fence had no language: take the label's
                let mut t = next.clone();
                t.insert_str(fence_end, &label);
                blocks[i + 1].text = t;
                blocks.remove(i);
                continue;
            } else if first_line[fence_end..].eq_ignore_ascii_case(&label) {
                blocks.remove(i);
                continue;
            }
        }
        i += 1;
    }
}

const BULLETS: &[char] = &['•', '◦', '▪', '‣', '·'];

/// A paragraph whose text starts with a typed bullet and a space, holding no other blocks.
fn bullet_para(n: &Node) -> bool {
    if n.kids.iter().any(|k| matches!(k, Child::El(e) if matches!(e.tag.as_str(), "p" | "div" | "ul" | "ol" | "table" | "pre" | "blockquote"))) {
        return false;
    }
    let mut t = String::new();
    raw_text(&n.kids, &mut t);
    let t = t.trim_start_matches([' ', '\u{a0}', '\n', '\t']);
    let mut c = t.chars();
    c.next().is_some_and(|b| BULLETS.contains(&b)) && c.next().is_some_and(|w| w == ' ' || w == '\u{a0}')
}

fn is_word_list_para(n: &Node) -> bool {
    n.class().contains("MsoListParagraph") || n.style().contains("mso-list:l")
}

/// (marker text such as `1.` or `·`, nesting level) of a Word list paragraph.
fn word_list_info(n: &Node) -> (Option<String>, usize) {
    let style = n.style();
    let level = style.find("level").and_then(|p| style[p + 5..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()).unwrap_or(1);
    fn find_marker(kids: &[Child]) -> Option<String> {
        for k in kids {
            match k {
                Child::Text(t) if t.starts_with(WORD_MARK) => return Some(t.trim_matches(WORD_MARK).trim().to_string()),
                Child::El(c) => {
                    if let Some(m) = find_marker(&c.kids) {
                        return Some(m);
                    }
                }
                _ => {}
            }
        }
        None
    }
    (find_marker(&n.kids), level)
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c == ' ' || c == '\n' || c == '\t' || c == '\r' || c == '\u{c}' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// Collapse spaces left between pieces, trim each line, turn line breaks into Markdown.
fn finish_inline(s: &str) -> String {
    let s = collapse_ws(s);
    let s = s.replace('\u{a0}', " ");
    let lines: Vec<&str> = s.split(BR).map(str::trim).collect();
    let mut kept: Vec<&str> = lines.clone();
    while kept.last().is_some_and(|l| l.is_empty()) {
        kept.pop();
    }
    while kept.first().is_some_and(|l| l.is_empty()) {
        kept.remove(0);
    }
    kept.join("\\\n").replace("\\\n\\\n", "\\\n")
}

fn escape_text(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        let needs = match c {
            '\\' | '*' | '`' | '[' | ']' => true,
            // intraword underscores are plain text in GFM (snake_case)
            '_' => !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || n == '/' || n == '!'),
            '~' => next == Some('~'),
            _ => false,
        };
        if needs {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A paragraph line that starts like a heading, quote or list item would turn into one.
fn escape_line_starts(s: &str) -> String {
    s.split('\n')
        .map(|l| {
            let t = l.trim_start();
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            let numbered = digits > 0 && digits < 10 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "));
            if numbered {
                format!("{}\\{}", &t[..digits], &t[digits..])
            } else if t.starts_with('#') || t.starts_with('>') || t.starts_with("- ") || t.starts_with("+ ") || t == "-" || t.starts_with("===") || t.starts_with("---") {
                format!("\\{t}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape_dest(url: &str) -> String {
    url.replace(' ', "%20").replace('(', "\\(").replace(')', "\\)").replace('<', "%3C").replace('>', "%3E")
}

fn longest_run(s: &str, ch: char) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in s.chars() {
        cur = if c == ch { cur + 1 } else { 0 };
        best = best.max(cur);
    }
    best
}

fn indent_rest(s: &str, n: usize) -> String {
    let pad = " ".repeat(n);
    s.split('\n').enumerate().map(|(i, l)| if i == 0 || l.is_empty() { l.to_string() } else { format!("{pad}{l}") }).collect::<Vec<_>>().join("\n")
}

fn indent_all(s: &str, n: usize) -> String {
    let pad = " ".repeat(n);
    s.split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{pad}{l}") }).collect::<Vec<_>>().join("\n")
}

/// The fragment and page address inside Windows' `HTML Format` clipboard data.
pub fn split_cf_html(data: &[u8]) -> (String, Option<String>) {
    let text = String::from_utf8_lossy(data);
    let header_num = |key: &str| -> Option<usize> {
        let p = text.find(key)? + key.len();
        text[p..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
    };
    let source = text.find("SourceURL:").map(|p| text[p + 10..].lines().next().unwrap_or("").trim().to_string()).filter(|s| !s.is_empty());
    let frag = match (header_num("StartFragment:"), header_num("EndFragment:")) {
        (Some(a), Some(b)) if a < b && b <= data.len() => String::from_utf8_lossy(&data[a..b]).into_owned(),
        _ => match text.find("<html").or_else(|| text.find("<HTML")) {
            Some(p) => text[p..].to_string(),
            None => text.into_owned(),
        },
    };
    (frag, source)
}

#[cfg(test)]
mod tests {
    use super::convert;

    fn md(html: &str) -> String {
        convert(html, Some("https://example.com/docs/page.html")).markdown
    }

    #[test]
    fn links_keep_their_address() {
        assert_eq!(md(r#"Read <a href="https://rust-lang.org">the Rust site</a> today."#), "Read [the Rust site](https://rust-lang.org) today.");
        assert_eq!(md(r#"<a href="/about">About</a>"#), "[About](https://example.com/about)");
        assert_eq!(md(r#"<a href="guide.html#x">Guide</a>"#), "[Guide](https://example.com/docs/guide.html#x)");
        assert_eq!(md(r#"<a href="https://a.io">https://a.io</a>"#), "<https://a.io>");
        assert_eq!(md(r#"<a href="https://en.wikipedia.org/wiki/Rust_(language)">Rust</a>"#), r"[Rust](https://en.wikipedia.org/wiki/Rust_\(language\))");
        assert!(convert("<a href=\"https://x.io\">x</a>", None).formatted);
    }

    #[test]
    fn typed_bullets_become_a_list() {
        let c = convert("<p>Courses</p><p>• <a href=\"https://a.io\">Andrew</a>'s course</p><p>• Joseph's course</p><p>Next</p>", None);
        assert!(c.formatted);
        assert_eq!(c.markdown, "Courses\n\n- [Andrew](https://a.io)'s course\n- Joseph's course\n\nNext");
    }

    #[test]
    fn plain_copy_is_not_formatted() {
        let c = convert("<span style=\"color:red\">just words</span>", None);
        assert!(!c.formatted);
        assert_eq!(c.markdown, "just words");
        // VS Code: a div per line, no Markdown worth keeping
        assert!(!convert("<div><div><span>fn main() {}</span></div></div>", None).formatted);
    }

    #[test]
    fn emphasis_with_spaces_outside_markers() {
        assert_eq!(md("<p>a<b> bold </b>word and <em>it</em></p>"), "a **bold** word and *it*");
        assert_eq!(md("<strong><strong>x</strong></strong>"), "**x**");
        assert_eq!(md("<del>gone</del>"), "~~gone~~");
    }

    #[test]
    fn google_docs_spans() {
        let html = r#"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr"><span style="font-weight:700;">Bold</span><span style="font-weight:400;"> and </span><span style="font-style:italic;">slanted</span></p></b>"#;
        assert_eq!(md(html), "**Bold** and *slanted*");
    }

    #[test]
    fn headings_lists_and_tasks() {
        let html = "<h2>Plan <b>now</b></h2><ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><ol start=\"3\"><li>c</li><li>d</li></ol><ul><li><input type=checkbox checked> done</li><li><input type=checkbox> todo</li></ul>";
        assert_eq!(md(html), "## Plan now\n\n- one\n- two\n  - deep\n\n3. c\n4. d\n\n- [x] done\n- [ ] todo");
    }

    #[test]
    fn code_blocks_and_inline_code() {
        assert_eq!(md(r#"<pre><code class="language-rust">fn main() {
    println!("*hi*");
}
</code></pre>"#), "```rust\nfn main() {\n    println!(\"*hi*\");\n}\n```");
        assert_eq!(md("Run <code>cargo run</code> now"), "Run `cargo run` now");
        assert_eq!(md("<code>a`b</code>"), "``a`b``");
    }

    #[test]
    fn tables() {
        let html = "<table><tr><th>Name</th><th align=right>Size</th></tr><tr><td>a|b</td><td>1</td></tr></table>";
        assert_eq!(md(html), "| Name | Size |\n| --- | ---: |\n| a\\|b | 1 |");
        // one spreadsheet cell is just its text
        assert_eq!(md("<table><tr><td>42</td></tr></table>"), "42");
    }

    #[test]
    fn quotes_rules_images_breaks() {
        assert_eq!(md("<blockquote><p>one</p><p>two</p></blockquote><hr><p>a<br>b</p>"), "> one\n>\n> two\n\n---\n\na\\\nb");
        let c = convert(r#"<img src="https://x.io/cat.png" alt="A cat">"#, None);
        assert_eq!(c.markdown, "![A cat](https://x.io/cat.png)");
        assert_eq!(c.only_image.as_deref(), Some("https://x.io/cat.png"));
    }

    #[test]
    fn escapes_markdown_in_text() {
        assert_eq!(md("<p>2 * 3 = 6, see [1] and my_var</p>"), r"2 \* 3 = 6, see \[1\] and my_var");
        assert_eq!(md("<p># not a heading</p><p>1. not a list</p>"), "\\# not a heading\n\n1\\. not a list");
        assert_eq!(md("<p>Tom &amp; Jerry&nbsp;&mdash; &#128512;</p>"), "Tom & Jerry — 😀");
    }

    #[test]
    fn real_page_shapes() {
        // GitHub wraps tables in a custom element and code in a div naming the language
        let gh = r#"<markdown-accessiblity-table><table><thead><tr><th>Tool</th><th>Time</th></tr></thead><tbody><tr><td>rg</td><td><strong>0.08s</strong></td></tr></tbody></table></markdown-accessiblity-table><div class="highlight highlight-source-shell"><pre>rg -n foo</pre></div>"#;
        assert_eq!(md(gh), "| Tool | Time |\n| --- | --- |\n| rg | **0.08s** |\n\n```shell\nrg -n foo\n```");
        // MDN: permalinked headings, a "js" label over the code, class="brush: js"
        let mdn = r##"<h2 id="syntax"><a href="#syntax">Syntax</a></h2><div class="code-example"><div class="example-header"><span class="language-name">js</span></div><pre class="brush: js notranslate"><code>map(fn)</code></pre></div>"##;
        assert_eq!(md(mdn), "## Syntax\n\n```js\nmap(fn)\n```");
    }

    #[test]
    fn word_lists() {
        let html = r#"<p class=MsoListParagraphCxSpFirst style='mso-list:l0 level1 lfo1'><![if !supportLists]><span>1.<span>&nbsp;&nbsp; </span></span><![endif]>First<o:p></o:p></p>
<p class=MsoListParagraphCxSpLast style='mso-list:l0 level2 lfo1'><![if !supportLists]><span>·<span>&nbsp; </span></span><![endif]>Inner</p>"#;
        assert_eq!(md(html), "1. First\n  - Inner");
    }

    #[test]
    fn cf_html_header() {
        let body = "<html><body><!--StartFragment--><b>x</b><!--EndFragment--></body></html>";
        let head = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:SSSSSSSSSS\r\nEndFragment:EEEEEEEEEE\r\nSourceURL:https://a.io/p\r\n";
        let start = head.len() + body.find("<b>").unwrap();
        let end = head.len() + body.find("<!--EndFragment").unwrap();
        let head = head.replace("SSSSSSSSSS", &format!("{start:010}")).replace("EEEEEEEEEE", &format!("{end:010}"));
        let data = format!("{head}{body}");
        let (frag, src) = super::split_cf_html(data.as_bytes());
        assert_eq!(frag, "<b>x</b>");
        assert_eq!(src.as_deref(), Some("https://a.io/p"));
    }
}

#[cfg(test)]
mod try_file {
    /// PEEKMD_HTML=page.html PEEKMD_URL=https://… cargo test -p peekmd-app try_html -- --ignored --nocapture
    #[test]
    #[ignore]
    fn try_html() {
        let path = std::env::var("PEEKMD_HTML").unwrap();
        let html = std::fs::read_to_string(path).unwrap();
        let c = super::convert(&html, std::env::var("PEEKMD_URL").ok().as_deref());
        println!("----8<----\n{}\n----8<---- formatted={}", c.markdown, c.formatted);
    }
}

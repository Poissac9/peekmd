//! Markdown → a flat, renderer-agnostic block list.
//!
//! pulldown-cmark's pull events (with source offsets) are folded into `Block`s: one block per
//! heading, paragraph, list item, code block, table, rule, image... Nesting (lists, quotes) is
//! kept as `depth`/`quote` numbers, so a UI can render the document as a *virtualized list* of
//! blocks: only on-screen blocks are laid out. Every block carries its source byte range and line
//! range, which drives synced scrolling and the TOC. No HTML is generated anywhere.

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, MetadataBlockKind, Options, Parser, Tag,
    TagEnd,
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Style(pub u8);

impl Style {
    pub const BOLD: u8 = 1;
    pub const ITALIC: u8 = 2;
    pub const STRIKE: u8 = 4;
    pub const CODE: u8 = 8;
    pub const LINK: u8 = 16;
    pub const MATH: u8 = 32;
    pub const SUP: u8 = 64;
    pub fn has(&self, f: u8) -> bool {
        self.0 & f != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// byte range into `Inline::text`
    pub range: Range<usize>,
    pub style: Style,
    /// index into `Inline::links` when `style` has LINK
    pub link: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<Span>,
    pub links: Vec<String>,
}

impl Inline {
    fn push(&mut self, s: &str, style: Style, link: Option<usize>) {
        if s.is_empty() {
            return;
        }
        let a = self.text.len();
        self.text.push_str(s);
        let b = self.text.len();
        if let Some(last) = self.spans.last_mut() {
            if last.style == style && last.link == link && last.range.end == a {
                last.range.end = b;
                return;
            }
        }
        self.spans.push(Span { range: a..b, style, link });
    }
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
    pub fn plain(text: &str) -> Self {
        let mut i = Inline::default();
        i.push(text, Style::default(), None);
        i
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListMarker {
    Bullet,
    Ordered(u64),
    /// Task item; `src` is the byte range of the `[ ]` / `[x]` marker in the source.
    Task { checked: bool, src: Range<usize> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callout {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Heading { level: u8, text: Inline, anchor: String },
    Paragraph(Inline),
    ListItem { marker: ListMarker, text: Inline },
    Code { lang: String, text: String },
    Table { aligns: Vec<Align>, header: Vec<Inline>, rows: Vec<Vec<Inline>> },
    Rule,
    Image { url: String, alt: String },
    Html(String),
    FrontMatter(String),
    FootnoteDef { label: String, text: Inline },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// byte range in the source
    pub src: Range<usize>,
    /// first and last source line (0-based, inclusive)
    pub lines: (usize, usize),
    /// list nesting depth (0 = not in a list)
    pub depth: u8,
    /// block-quote nesting depth
    pub quote: u8,
    pub callout: Option<Callout>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TocEntry {
    pub level: u8,
    pub title: String,
    pub anchor: String,
    pub block: usize,
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct MdDoc {
    pub blocks: Vec<Block>,
    pub toc: Vec<TocEntry>,
}

impl MdDoc {
    /// Index of the block that contains (or is the first one after) source line `line`.
    pub fn block_for_line(&self, line: usize) -> usize {
        match self.blocks.binary_search_by(|b| {
            if b.lines.1 < line {
                std::cmp::Ordering::Less
            } else if b.lines.0 > line {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        }) {
            Ok(i) => i,
            Err(i) => i.min(self.blocks.len().saturating_sub(1)),
        }
    }

    /// Shallowest heading level present (1 if the document has no headings).
    pub fn min_toc_level(&self) -> u8 {
        self.toc.iter().map(|e| e.level).min().unwrap_or(1)
    }

    pub fn anchor_block(&self, anchor: &str) -> Option<usize> {
        let a = anchor.trim_start_matches('#');
        self.toc.iter().find(|t| t.anchor == a).map(|t| t.block)
    }
}

pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

/// GitHub-style heading anchor: lowercase, spaces → '-', punctuation dropped.
pub fn slugify(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == ' ' || c == '-' {
            out.push('-');
        } else if c == '_' {
            out.push('_');
        }
    }
    out
}

struct LineMap {
    newlines: Vec<usize>,
}

impl LineMap {
    fn new(src: &str) -> Self {
        // '\r\n' and '\n' both end at the '\n'; a lone '\r' is rare in Markdown and ignored.
        LineMap { newlines: memchr::memchr_iter(b'\n', src.as_bytes()).collect() }
    }
    fn line_of(&self, off: usize) -> usize {
        self.newlines.partition_point(|&p| p < off)
    }
}

enum Container {
    List { next: Option<u64> },
    Item { marker: ListMarker, start: usize, emitted: bool, text: Inline, has_text: bool },
    Quote,
    Footnote { label: String },
}

struct TableBuild {
    aligns: Vec<Align>,
    header: Vec<Inline>,
    rows: Vec<Vec<Inline>>,
    in_head: bool,
    row: Vec<Inline>,
}

struct Builder<'s> {
    src: &'s str,
    lines: LineMap,
    out: MdDoc,
    stack: Vec<Container>,
    inline: Option<(Inline, usize)>, // (text, src start)
    style: u8,
    links: Vec<usize>,
    image: Option<(String, String)>, // url, alt being collected
    images_in_para: Vec<(String, String)>,
    code: Option<(String, String, usize)>, // lang, text, src start
    html: Option<(String, usize)>,
    meta: Option<(String, usize)>,
    table: Option<(TableBuild, usize)>,
    heading: Option<u8>,
    quote: u8,
    callouts: Vec<Option<Callout>>,
    anchors: std::collections::HashSet<String>,
    /// next suffix to try per base anchor, so de-duplication stays O(1) per heading
    anchor_next: std::collections::HashMap<String, usize>,
}

impl<'s> Builder<'s> {
    fn depth(&self) -> u8 {
        self.stack.iter().filter(|c| matches!(c, Container::List { .. })).count() as u8
    }

    fn emit(&mut self, mut kind: BlockKind, src: Range<usize>) {
        autolink_kind(&mut kind);
        let end = src.end.saturating_sub(1).max(src.start);
        let lines = (self.lines.line_of(src.start), self.lines.line_of(end));
        let depth = self.depth();
        let callout = self.callouts.iter().rev().find_map(|c| c.clone());
        if let BlockKind::Heading { level, text, anchor } = &kind {
            let mut a = anchor.clone();
            // de-duplicate anchors like GitHub: foo, foo-1, foo-2
            let base = a.clone();
            let mut n = self.anchor_next.get(&base).copied().unwrap_or(1);
            while !self.anchors.insert(a.clone()) {
                a = format!("{base}-{n}");
                n += 1;
            }
            self.anchor_next.insert(base, n);
            self.out.toc.push(TocEntry {
                level: *level,
                title: text.text.clone(),
                anchor: a,
                block: self.out.blocks.len(),
                line: lines.0,
            });
        }
        self.out.blocks.push(Block { kind, src, lines, depth, quote: self.quote, callout });
    }

    fn current_item(&mut self) -> Option<&mut Container> {
        self.stack.iter_mut().rev().find(|c| matches!(c, Container::Item { .. } | Container::List { .. }))
            .filter(|c| matches!(c, Container::Item { .. }))
    }

    /// Emit the enclosing list item's first line (marker + text) if it hasn't been yet.
    fn flush_item(&mut self, until: usize) {
        let Some(Container::Item { marker, start, emitted, text, .. }) = self.current_item() else { return };
        if *emitted {
            return;
        }
        *emitted = true;
        let marker = marker.clone();
        let start = *start;
        let text = std::mem::take(text);
        // the item's own depth is the depth of its list
        self.emit(BlockKind::ListItem { marker, text }, start..until.max(start + 1));
    }

    fn push_text(&mut self, t: &str, extra: u8) {
        if let Some((alt_url, alt)) = self.image.as_mut() {
            let _ = alt_url;
            alt.push_str(t);
            return;
        }
        let link = self.links.last().copied();
        let st = Style(self.style | extra | if link.is_some() { Style::LINK } else { 0 });
        if let Some((inl, _)) = self.inline.as_mut() {
            inl.push(t, st, link);
        } else if let Some(Container::Item { text, has_text, .. }) = self.current_item() {
            // tight list: text directly inside the item
            text.push(t, st, link);
            *has_text = true;
        }
    }

    fn inline_mut(&mut self) -> Option<&mut Inline> {
        if self.inline.is_some() {
            return self.inline.as_mut().map(|(inl, _)| inl);
        }
        match self.current_item() {
            Some(Container::Item { text, .. }) => Some(text),
            _ => None,
        }
    }

    fn event(&mut self, ev: Event<'s>, range: Range<usize>) {
        if let Some((_, text, _)) = self.code.as_mut() {
            match ev {
                Event::Text(t) => {
                    text.push_str(&t);
                    return;
                }
                Event::End(TagEnd::CodeBlock) => {}
                _ => return,
            }
        }
        if let Some((text, _)) = self.meta.as_mut() {
            match ev {
                Event::Text(t) => {
                    text.push_str(&t);
                    return;
                }
                Event::End(TagEnd::MetadataBlock(_)) => {}
                _ => return,
            }
        }
        match ev {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag, range),
            Event::Text(t) => self.push_text(&t, 0),
            Event::Code(t) => self.push_text(&t, Style::CODE),
            Event::InlineMath(t) => self.push_text(&t, Style::MATH),
            Event::DisplayMath(t) => {
                let s = format!("{t}");
                self.push_text(&s, Style::MATH)
            }
            Event::Html(t) => {
                if let Some((h, _)) = self.html.as_mut() {
                    h.push_str(&t);
                } else {
                    self.emit(BlockKind::Html(t.to_string()), range);
                }
            }
            Event::InlineHtml(t) => {
                let tl = t.to_ascii_lowercase();
                if tl.starts_with("<br") {
                    self.push_text("\n", 0);
                } else if !tl.starts_with("</") && !tl.starts_with("<!--") {
                    // unknown inline tags are dropped; their text content still flows
                }
            }
            Event::FootnoteReference(label) => {
                let s = format!("[{label}]");
                self.push_text(&s, Style::SUP)
            }
            Event::SoftBreak => self.push_text(" ", 0),
            Event::HardBreak => self.push_text("\n", 0),
            Event::Rule => self.emit(BlockKind::Rule, range),
            Event::TaskListMarker(checked) => {
                if let Some(Container::Item { marker, .. }) = self.current_item() {
                    *marker = ListMarker::Task { checked, src: range };
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'s>, range: Range<usize>) {
        match tag {
            Tag::Paragraph => {
                let in_fresh_item = matches!(self.current_item(), Some(Container::Item { emitted: false, has_text: false, .. }));
                if in_fresh_item && self.inline.is_none() {
                    // first paragraph of a loose list item: it *is* the item text
                    self.inline = None;
                    if let Some(Container::Item { has_text, .. }) = self.current_item() {
                        *has_text = true;
                    }
                } else {
                    self.flush_item(range.start);
                    self.inline = Some((Inline::default(), range.start));
                }
                self.images_in_para.clear();
            }
            Tag::Heading { level, .. } => {
                self.flush_item(range.start);
                self.heading = Some(heading_level(level));
                self.inline = Some((Inline::default(), range.start));
            }
            Tag::BlockQuote(kind) => {
                self.flush_item(range.start);
                self.quote += 1;
                self.callouts.push(kind.map(|k| match k {
                    BlockQuoteKind::Note => Callout::Note,
                    BlockQuoteKind::Tip => Callout::Tip,
                    BlockQuoteKind::Important => Callout::Important,
                    BlockQuoteKind::Warning => Callout::Warning,
                    BlockQuoteKind::Caution => Callout::Caution,
                }));
                self.stack.push(Container::Quote);
            }
            Tag::CodeBlock(kind) => {
                self.flush_item(range.start);
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new(), range.start));
            }
            Tag::HtmlBlock => {
                self.flush_item(range.start);
                self.html = Some((String::new(), range.start));
            }
            Tag::List(first) => {
                self.flush_item(range.start);
                self.stack.push(Container::List { next: first });
            }
            Tag::Item => {
                let marker = match self.stack.iter_mut().rev().find(|c| matches!(c, Container::List { .. })) {
                    Some(Container::List { next: Some(n) }) => {
                        let m = ListMarker::Ordered(*n);
                        *n += 1;
                        m
                    }
                    _ => ListMarker::Bullet,
                };
                self.stack.push(Container::Item { marker, start: range.start, emitted: false, text: Inline::default(), has_text: false });
            }
            Tag::FootnoteDefinition(label) => {
                self.flush_item(range.start);
                self.stack.push(Container::Footnote { label: label.to_string() });
            }
            Tag::Table(aligns) => {
                self.flush_item(range.start);
                let aligns = aligns
                    .into_iter()
                    .map(|a| match a {
                        Alignment::None => Align::None,
                        Alignment::Left => Align::Left,
                        Alignment::Center => Align::Center,
                        Alignment::Right => Align::Right,
                    })
                    .collect();
                self.table = Some((TableBuild { aligns, header: vec![], rows: vec![], in_head: false, row: vec![] }, range.start));
            }
            Tag::TableHead => {
                if let Some((t, _)) = self.table.as_mut() {
                    t.in_head = true;
                    t.row.clear();
                }
            }
            Tag::TableRow => {
                if let Some((t, _)) = self.table.as_mut() {
                    t.row.clear();
                }
            }
            Tag::TableCell => self.inline = Some((Inline::default(), range.start)),
            Tag::Emphasis => self.style |= Style::ITALIC,
            Tag::Strong => self.style |= Style::BOLD,
            Tag::Strikethrough => self.style |= Style::STRIKE,
            Tag::Superscript => self.style |= Style::SUP,
            Tag::Subscript => {}
            Tag::Link { dest_url, .. } => {
                let ix = self.inline_mut().map(|inl| {
                    inl.links.push(dest_url.to_string());
                    inl.links.len() - 1
                });
                self.links.push(ix.unwrap_or(0));
            }
            Tag::Image { dest_url, .. } => {
                self.image = Some((dest_url.to_string(), String::new()));
            }
            Tag::MetadataBlock(kind) => {
                let _ = matches!(kind, MetadataBlockKind::YamlStyle);
                self.meta = Some((String::new(), range.start));
            }
            Tag::DefinitionList | Tag::DefinitionListTitle | Tag::DefinitionListDefinition => {}
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph => {
                if let Some((inl, start)) = self.inline.take() {
                    self.finish_paragraph(inl, start..range.end);
                } else {
                    // that paragraph was a list item's text
                    self.flush_item(range.end);
                }
            }
            TagEnd::Heading(_) => {
                if let Some((inl, start)) = self.inline.take() {
                    let level = self.heading.take().unwrap_or(1);
                    let anchor = slugify(&inl.text);
                    self.emit(BlockKind::Heading { level, text: inl, anchor }, start..range.end);
                }
            }
            TagEnd::BlockQuote(_) => {
                self.quote = self.quote.saturating_sub(1);
                self.callouts.pop();
                if matches!(self.stack.last(), Some(Container::Quote)) {
                    self.stack.pop();
                }
            }
            TagEnd::CodeBlock => {
                if let Some((lang, mut text, start)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                        if text.ends_with('\r') {
                            text.pop();
                        }
                    }
                    self.emit(BlockKind::Code { lang, text }, start..range.end);
                }
            }
            TagEnd::HtmlBlock => {
                if let Some((h, start)) = self.html.take() {
                    let h = h.trim_end().to_string();
                    // README-style <img src="..."> in an HTML block → show the image
                    let imgs = html_images(&h);
                    if !imgs.is_empty() {
                        for (url, alt) in imgs {
                            self.emit(BlockKind::Image { url, alt }, start..range.end);
                        }
                    } else if !h.is_empty() {
                        self.emit(BlockKind::Html(h), start..range.end);
                    }
                }
            }
            TagEnd::List(_) => {
                if matches!(self.stack.last(), Some(Container::List { .. })) {
                    self.stack.pop();
                }
            }
            TagEnd::Item => {
                self.flush_item(range.end);
                if matches!(self.stack.last(), Some(Container::Item { .. })) {
                    self.stack.pop();
                }
            }
            TagEnd::FootnoteDefinition => {
                if matches!(self.stack.last(), Some(Container::Footnote { .. })) {
                    self.stack.pop();
                }
            }
            TagEnd::Table => {
                if let Some((t, start)) = self.table.take() {
                    self.emit(BlockKind::Table { aligns: t.aligns, header: t.header, rows: t.rows }, start..range.end);
                }
            }
            TagEnd::TableHead => {
                if let Some((t, _)) = self.table.as_mut() {
                    t.header = std::mem::take(&mut t.row);
                    t.in_head = false;
                }
            }
            TagEnd::TableRow => {
                if let Some((t, _)) = self.table.as_mut() {
                    let row = std::mem::take(&mut t.row);
                    t.rows.push(row);
                }
            }
            TagEnd::TableCell => {
                let inl = self.inline.take().map(|(i, _)| i).unwrap_or_default();
                if let Some((t, _)) = self.table.as_mut() {
                    t.row.push(inl);
                }
            }
            TagEnd::Emphasis => self.style &= !Style::ITALIC,
            TagEnd::Strong => self.style &= !Style::BOLD,
            TagEnd::Strikethrough => self.style &= !Style::STRIKE,
            TagEnd::Superscript => self.style &= !Style::SUP,
            TagEnd::Subscript => {}
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some((url, alt)) = self.image.take() {
                    self.images_in_para.push((url.clone(), alt.clone()));
                    // inline placeholder; whole-image paragraphs become Image blocks
                    let label = if alt.is_empty() { "image".to_string() } else { alt };
                    let s = format!("🖼 {label}");
                    let ix = self.inline_mut().map(|inl| {
                        inl.links.push(url);
                        inl.links.len() - 1
                    });
                    if let Some(ix) = ix {
                        self.links.push(ix);
                        self.push_text(&s, 0);
                        self.links.pop();
                    }
                }
            }
            TagEnd::MetadataBlock(_) => {
                if let Some((text, start)) = self.meta.take() {
                    self.emit(BlockKind::FrontMatter(text.trim_end().to_string()), start..range.end);
                }
            }
            TagEnd::DefinitionList | TagEnd::DefinitionListTitle | TagEnd::DefinitionListDefinition => {}
        }
    }

    fn finish_paragraph(&mut self, inl: Inline, src: Range<usize>) {
        // A paragraph that is only images → image blocks.
        let only_images = !self.images_in_para.is_empty()
            && inl.spans.iter().all(|s| s.link.is_some() || inl.text[s.range.clone()].trim().is_empty());
        if only_images {
            for (url, alt) in std::mem::take(&mut self.images_in_para) {
                self.emit(BlockKind::Image { url, alt }, src.clone());
            }
            return;
        }
        if let Some(Container::Footnote { label }) = self.stack.iter().rev().find(|c| matches!(c, Container::Footnote { .. })) {
            let label = label.clone();
            self.emit(BlockKind::FootnoteDef { label, text: inl }, src);
            return;
        }
        if !inl.is_blank() {
            self.emit(BlockKind::Paragraph(inl), src);
        }
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Pull `src`/`alt` out of `<img ...>` tags in raw HTML.
fn html_images(h: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let lower = h.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find("<img") {
        let tag_start = from + p;
        let tag_end = lower[tag_start..].find('>').map(|e| tag_start + e).unwrap_or(h.len());
        let tag = &h[tag_start..tag_end];
        let attr = |name: &str| -> Option<String> {
            let tl = tag.to_ascii_lowercase();
            let k = tl.find(&format!("{name}="))?;
            let rest = &tag[k + name.len() + 1..];
            let q = rest.chars().next()?;
            if q == '"' || q == '\'' {
                rest[1..].find(q).map(|e| rest[1..1 + e].to_string())
            } else {
                Some(rest.split_whitespace().next().unwrap_or("").to_string())
            }
        };
        if let Some(src) = attr("src") {
            out.push((src, attr("alt").unwrap_or_default()));
        }
        from = tag_end;
    }
    out
}

/// Bare `https://`, `http://` and `www.` addresses in text become links, like GitHub renders
/// them (pulldown-cmark only links `<...>` autolinks).
fn autolink_kind(kind: &mut BlockKind) {
    match kind {
        BlockKind::Heading { text, .. } | BlockKind::Paragraph(text) | BlockKind::ListItem { text, .. } | BlockKind::FootnoteDef { text, .. } => autolink(text),
        BlockKind::Table { header, rows, .. } => {
            header.iter_mut().for_each(autolink);
            rows.iter_mut().flatten().for_each(autolink);
        }
        _ => {}
    }
}

/// Byte ranges of bare URLs in `t`.
pub fn find_urls(t: &str) -> Vec<Range<usize>> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let rest = &t[i..];
        let starts = rest.starts_with("https://") || rest.starts_with("http://") || rest.starts_with("www.");
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'/' || b[i - 1] == b'@');
        if starts && boundary {
            let mut j = i;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'<' && b[j] != b'>' && b[j] != b'"' && b[j] != b'`' {
                j += 1;
            }
            // trailing punctuation belongs to the sentence; a ')' only when unbalanced
            while j > i {
                let c = b[j - 1];
                if matches!(c, b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'*' | b'_' | b'~') {
                    j -= 1;
                } else if c == b')' && t[i..j].matches('(').count() < t[i..j].matches(')').count() {
                    j -= 1;
                } else {
                    break;
                }
            }
            let min = i + if rest.starts_with("www.") { 5 } else { 9 };
            if j >= min {
                out.push(i..j);
                i = j;
                continue;
            }
        }
        i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    out
}

fn autolink(inl: &mut Inline) {
    if !inl.text.contains("http") && !inl.text.contains("www.") {
        return;
    }
    let urls: Vec<Range<usize>> = find_urls(&inl.text)
        .into_iter()
        .filter(|u| {
            !inl.spans.iter().any(|s| s.range.start < u.end && u.start < s.range.end && (s.style.has(Style::LINK) || s.style.has(Style::CODE) || s.style.has(Style::MATH)))
        })
        .collect();
    if urls.is_empty() {
        return;
    }
    // spans may leave gaps of unstyled text; make every byte covered first
    let mut full: Vec<Span> = Vec::with_capacity(inl.spans.len() + 2);
    let mut pos = 0;
    for s in &inl.spans {
        if s.range.start > pos {
            full.push(Span { range: pos..s.range.start, style: Style::default(), link: None });
        }
        full.push(s.clone());
        pos = s.range.end;
    }
    if pos < inl.text.len() {
        full.push(Span { range: pos..inl.text.len(), style: Style::default(), link: None });
    }
    let mut ixs = Vec::with_capacity(urls.len());
    for u in &urls {
        let s = &inl.text[u.clone()];
        inl.links.push(if s.starts_with("www.") { format!("https://{s}") } else { s.to_string() });
        ixs.push(inl.links.len() - 1);
    }
    let mut out: Vec<Span> = Vec::with_capacity(full.len() + urls.len() * 2);
    for s in full {
        let mut a = s.range.start;
        while a < s.range.end {
            let hit = urls.iter().position(|u| u.start <= a && a < u.end);
            let (b, style, link) = match hit {
                Some(k) => (urls[k].end.min(s.range.end), Style(s.style.0 | Style::LINK), Some(ixs[k])),
                None => {
                    let next = urls.iter().filter(|u| u.start > a).map(|u| u.start).min().unwrap_or(usize::MAX);
                    (next.min(s.range.end), s.style, s.link)
                }
            };
            match out.last_mut() {
                Some(l) if l.style == style && l.link == link && l.range.end == a => l.range.end = b,
                _ => out.push(Span { range: a..b, style, link }),
            }
            a = b;
        }
    }
    inl.spans = out;
}

/// Parse a whole document. Pure function; run it on a worker thread.
pub fn parse(src: &str) -> MdDoc {
    let mut b = Builder {
        src,
        lines: LineMap::new(src),
        out: MdDoc::default(),
        stack: vec![],
        inline: None,
        style: 0,
        links: vec![],
        image: None,
        images_in_para: vec![],
        code: None,
        html: None,
        meta: None,
        table: None,
        heading: None,
        quote: 0,
        callouts: vec![],
        anchors: Default::default(),
        anchor_next: Default::default(),
    };
    for (ev, range) in Parser::new_ext(src, options()).into_offset_iter() {
        b.event(ev, range);
    }
    let _ = b.src;
    b.out
}

/// Toggle a task list checkbox in the source: returns the edit (range, replacement).
pub fn toggle_task(src: &str, marker: &Range<usize>) -> Option<(Range<usize>, &'static str)> {
    let m = src.get(marker.clone())?;
    if m.contains("[ ]") {
        let p = marker.start + m.find("[ ]")? + 1;
        Some((p..p + 1, "x"))
    } else if m.contains("[x]") || m.contains("[X]") {
        let p = marker.start + m.find(['x', 'X'])?;
        Some((p..p + 1, " "))
    } else {
        None
    }
}

/// Equal as far as rendering is concerned: ignores heading anchors (an edit to one heading
/// can renumber every later duplicate) and task-marker source offsets (they shift with edits).
fn same_layout(a: &BlockKind, b: &BlockKind) -> bool {
    match (a, b) {
        (BlockKind::Heading { level: l1, text: t1, .. }, BlockKind::Heading { level: l2, text: t2, .. }) => l1 == l2 && t1 == t2,
        (BlockKind::ListItem { marker: m1, text: t1 }, BlockKind::ListItem { marker: m2, text: t2 }) => {
            t1 == t2
                && match (m1, m2) {
                    (ListMarker::Task { checked: c1, .. }, ListMarker::Task { checked: c2, .. }) => c1 == c2,
                    _ => m1 == m2,
                }
        }
        _ => a == b,
    }
}

/// Which blocks changed between two parses of an edited document: returns
/// `(prefix, old_changed, new_changed)` so a renderer only re-measures
/// `new[prefix..prefix + new_changed]`. Blocks after the edit match if they are equal
/// apart from being shifted by the same byte/line offset.
pub fn changed_blocks(old: &[Block], new: &[Block]) -> (usize, usize, usize) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (o, n) = (&old[prefix..], &new[prefix..]);
    let shift = |a: &Block, b: &Block| {
        (b.src.start as i64 - a.src.start as i64, b.lines.0 as i64 - a.lines.0 as i64)
    };
    let mut suffix = 0;
    if let (Some(a), Some(b)) = (o.last(), n.last()) {
        let d = shift(a, b);
        suffix = o
            .iter()
            .rev()
            .zip(n.iter().rev())
            .take_while(|(a, b)| {
                same_layout(&a.kind, &b.kind)
                    && a.depth == b.depth
                    && a.quote == b.quote
                    && a.callout == b.callout
                    && a.src.len() == b.src.len()
                    && a.lines.1 - a.lines.0 == b.lines.1 - b.lines.0
                    && shift(a, b) == d
            })
            .count();
    }
    (prefix, o.len() - suffix, n.len() - suffix)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod anchor_tests {
    #[test]
    fn duplicate_anchors_get_suffixes_in_linear_time() {
        let mut src = String::new();
        for _ in 0..5000 {
            src.push_str("# Foo\n\npara\n\n");
        }
        src.push_str("# Foo 1\n");
        let t = std::time::Instant::now();
        let d = super::parse(&src);
        assert!(t.elapsed().as_secs() < 2, "anchor dedup is not linear");
        let a: Vec<&str> = d.toc.iter().map(|e| e.anchor.as_str()).collect();
        assert_eq!(&a[..3], ["foo", "foo-1", "foo-2"]);
        // a real heading whose slug collides with a generated one still gets a unique anchor
        let set: std::collections::HashSet<&str> = a.iter().copied().collect();
        assert_eq!(set.len(), a.len());
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;
    #[test]
    fn changed_blocks_finds_only_the_edited_block() {
        let a = "# A

one

two

three
";
        let b = "# A

one

two, edited

three
";
        let (x, y) = (parse(a), parse(b));
        assert_eq!(changed_blocks(&x.blocks, &y.blocks), (2, 1, 1));
        // inserting a block
        let c = "# A

one

new

two

three
";
        assert_eq!(changed_blocks(&x.blocks, &parse(c).blocks), (2, 0, 1));
        // identical
        assert_eq!(changed_blocks(&x.blocks, &x.blocks), (x.blocks.len(), 0, 0));
        // editing the first of many duplicate headings renumbers later anchors but changes
        // no layout; task markers shift
        let rep = "# H

- [ ] t

".repeat(50);
        let edited = format!("# Hx{}", &rep[3..]);
        assert_eq!(changed_blocks(&parse(&rep).blocks, &parse(&edited).blocks), (0, 1, 1));
        // opening a code fence changes everything after it
        let d = "# A

```
one

two

three
";
        let (p, o, n) = changed_blocks(&x.blocks, &parse(d).blocks);
        assert_eq!(p, 1);
        assert_eq!(o, x.blocks.len() - 1);
        assert_eq!(n, 1);
    }
}

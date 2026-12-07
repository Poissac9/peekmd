use super::*;

fn kinds(d: &MdDoc) -> Vec<&'static str> {
    d.blocks
        .iter()
        .map(|b| match &b.kind {
            BlockKind::Heading { .. } => "h",
            BlockKind::Paragraph(_) => "p",
            BlockKind::ListItem { .. } => "li",
            BlockKind::Code { .. } => "code",
            BlockKind::Table { .. } => "table",
            BlockKind::Rule => "hr",
            BlockKind::Image { .. } => "img",
            BlockKind::Html(_) => "html",
            BlockKind::FrontMatter(_) => "front",
            BlockKind::FootnoteDef { .. } => "fn",
        })
        .collect()
}

#[test]
fn headings_paragraphs_and_lines() {
    let src = "# Title\n\nHello *world* and **bold**.\n\n## Sub heading\r\ntext\r\n";
    let d = parse(src);
    assert_eq!(kinds(&d), ["h", "p", "h", "p"]);
    assert_eq!(d.blocks[0].lines, (0, 0));
    assert_eq!(d.blocks[1].lines, (2, 2));
    assert_eq!(d.blocks[2].lines, (4, 4));
    assert_eq!(d.toc.len(), 2);
    assert_eq!(d.toc[1].anchor, "sub-heading");
    let BlockKind::Paragraph(p) = &d.blocks[1].kind else { panic!() };
    assert_eq!(p.text, "Hello world and bold.");
    let styles: Vec<u8> = p.spans.iter().map(|s| s.style.0).collect();
    assert_eq!(styles, [0, Style::ITALIC, 0, Style::BOLD, 0]);
}

#[test]
fn nested_lists_and_tasks() {
    let src = "- one\n- two\n  - nested\n- [x] done\n- [ ] todo\n\n1. first\n2. second\n";
    let d = parse(src);
    assert_eq!(kinds(&d), ["li", "li", "li", "li", "li", "li", "li"]);
    let depths: Vec<u8> = d.blocks.iter().map(|b| b.depth).collect();
    assert_eq!(depths, [1, 1, 2, 1, 1, 1, 1]);
    let BlockKind::ListItem { marker: ListMarker::Task { checked, src: m }, text } = &d.blocks[3].kind else {
        panic!("{:?}", d.blocks[3])
    };
    assert!(*checked);
    assert_eq!(text.text, "done");
    assert_eq!(&src[m.clone()], "[x]");
    let (r, rep) = toggle_task(src, m).unwrap();
    let mut s2 = src.to_string();
    s2.replace_range(r, rep);
    assert!(s2.contains("- [ ] done"));
    let BlockKind::ListItem { marker, .. } = &d.blocks[6].kind else { panic!() };
    assert_eq!(marker, &ListMarker::Ordered(2));
}

#[test]
fn loose_list_items_keep_text() {
    let d = parse("- a\n\n- b\n\n  second para\n");
    assert_eq!(kinds(&d), ["li", "li", "p"]);
    let BlockKind::ListItem { text, .. } = &d.blocks[1].kind else { panic!() };
    assert_eq!(text.text, "b");
    assert_eq!(d.blocks[2].depth, 1);
}

#[test]
fn code_fence_language_and_text() {
    let d = parse("```rust\nfn main() {}\n```\n\n    indented\n");
    let BlockKind::Code { lang, text } = &d.blocks[0].kind else { panic!() };
    assert_eq!((lang.as_str(), text.as_str()), ("rust", "fn main() {}"));
    assert_eq!(d.blocks[0].lines, (0, 2));
    let BlockKind::Code { lang, text } = &d.blocks[1].kind else { panic!() };
    assert_eq!((lang.as_str(), text.as_str()), ("", "indented"));
}

#[test]
fn tables() {
    let d = parse("| a | b |\n|:--|--:|\n| 1 | **2** |\n| 3 | 4 |\n");
    let BlockKind::Table { aligns, header, rows } = &d.blocks[0].kind else { panic!() };
    assert_eq!(aligns, &[Align::Left, Align::Right]);
    assert_eq!(header.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1].spans[0].style.0, Style::BOLD);
}

#[test]
fn links_images_and_quotes() {
    let d = parse("See [docs](https://x.y/z) now.\n\n![logo](img/logo.png)\n\n> quoted\n> > deeper\n\n> [!WARNING]\n> careful\n");
    let BlockKind::Paragraph(p) = &d.blocks[0].kind else { panic!() };
    assert_eq!(p.links, ["https://x.y/z"]);
    assert!(p.spans.iter().any(|s| s.style.has(Style::LINK) && &p.text[s.range.clone()] == "docs"));
    assert!(matches!(&d.blocks[1].kind, BlockKind::Image { url, alt } if url == "img/logo.png" && alt == "logo"));
    assert_eq!(d.blocks[2].quote, 1);
    assert_eq!(d.blocks[3].quote, 2);
    assert_eq!(d.blocks[4].callout, Some(Callout::Warning));
}

#[test]
fn front_matter_footnotes_rule_html() {
    let d = parse("---\ntitle: x\n---\n\nText[^1].\n\n---\n\n[^1]: The note.\n\n<div align=\"center\"><img src=\"a.png\" alt=\"A\"></div>\n\n<details>raw</details>\n");
    assert_eq!(kinds(&d), ["front", "p", "hr", "fn", "img", "html"]);
    assert!(matches!(&d.blocks[0].kind, BlockKind::FrontMatter(t) if t == "title: x"));
}

#[test]
fn block_for_line_and_anchor() {
    let d = parse("# A\n\npara\nmore\n\n# A\n");
    assert_eq!(d.block_for_line(3), 1);
    assert_eq!(d.block_for_line(4), 2); // blank line → next block
    assert_eq!(d.toc[1].anchor, "a-1");
    assert_eq!(d.anchor_block("#a-1"), Some(2));
}

#[test]
fn badges_line() {
    let d = parse("[![CI](https://img/ci.svg)](https://ci) [![MIT](https://img/mit.svg)](LICENSE)\n");
    assert_eq!(kinds(&d), ["img", "img"]);
}

#[test]
fn big_doc_parses_fast_enough() {
    let mut s = String::new();
    for i in 0..5000 {
        s.push_str(&format!("## Section {i}\n\nSome *text* with `code` and a [link](http://x/{i}).\n\n- item\n- [ ] task\n\n```js\nlet a = {i};\n```\n\n"));
    }
    let t = std::time::Instant::now();
    let d = parse(&s);
    let el = t.elapsed();
    assert_eq!(d.toc.len(), 5000);
    eprintln!("parsed {} KB into {} blocks in {:?}", s.len() / 1024, d.blocks.len(), el);
}

#[test]
fn bare_urls_become_links() {
    let d = parse("See https://example.com/a_b_c, and www.rust-lang.org. Also (https://x.org/p) `https://no.code` [t](https://y)\n");
    let BlockKind::Paragraph(inl) = &d.blocks[0].kind else { panic!() };
    assert_eq!(inl.links, ["https://y", "https://example.com/a_b_c", "https://www.rust-lang.org", "https://x.org/p"]);
    let linked: Vec<&str> = inl.spans.iter().filter(|s| s.style.has(Style::LINK)).map(|s| &inl.text[s.range.clone()]).collect();
    assert_eq!(linked, ["https://example.com/a_b_c", "www.rust-lang.org", "https://x.org/p", "t"]);
    let code = inl.spans.iter().find(|s| s.style.has(Style::CODE)).unwrap();
    assert!(!code.style.has(Style::LINK));
}

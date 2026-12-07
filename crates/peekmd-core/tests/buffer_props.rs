//! Property tests: the rope document behaves exactly like a `String` under random edits, and
//! undoing everything restores the original bytes (including CRLF / CR line endings).
use peekmd_core::{Document, EditKind, Selection, TextEncoding};
use proptest::prelude::*;

#[derive(Debug, Clone)]
enum Op {
    Insert { at: usize, text: String },
    Delete { at: usize, len: usize },
    Undo,
    Redo,
}

fn text_strategy() -> impl Strategy<Value = String> {
    prop::collection::vec(prop_oneof![
        Just("a".to_string()), Just("é".to_string()), Just("😀".to_string()),
        Just("\r\n".to_string()), Just("\n".to_string()), Just("\r".to_string()),
        Just(" ".to_string()), Just("xyz".to_string()),
    ], 0..6).prop_map(|v| v.concat())
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (any::<usize>(), text_strategy()).prop_map(|(at, text)| Op::Insert { at, text }),
        3 => (any::<usize>(), 0usize..8).prop_map(|(at, len)| Op::Delete { at, len }),
        1 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

/// Snap a byte offset down to a char boundary that is not inside a "\r\n" pair.
fn snap(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    if i > 0 && s.as_bytes()[i - 1] == b'\r' && s.as_bytes().get(i) == Some(&b'\n') {
        i -= 1;
    }
    i
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]
    #[test]
    fn rope_matches_string_model(initial in text_strategy(), ops in prop::collection::vec(op_strategy(), 1..60)) {
        let mut doc = Document::from_text(initial.clone(), None, TextEncoding::Utf8);
        // history of model states to check undo/redo against
        let mut model = initial.clone();
        for op in ops {
            match op {
                Op::Insert { at, text } => {
                    let at = snap(&model, at % (model.len() + 1));
                    doc.edit(at..at, &text, EditKind::Insert, Selection::caret(at));
                    model.insert_str(at, &text);
                }
                Op::Delete { at, len } => {
                    let a = snap(&model, at % (model.len() + 1));
                    let b = snap(&model, a + len);
                    if b > a {
                        doc.edit(a..b, "", EditKind::Delete, Selection::caret(b));
                        model.replace_range(a..b, "");
                    }
                }
                Op::Undo => { doc.undo(); model = doc.text(); }
                Op::Redo => { doc.redo(); model = doc.text(); }
            }
            prop_assert_eq!(doc.text(), model.clone());
            // line structure agrees with a naive split on \r\n | \n | \r
            let naive = naive_lines(&model);
            prop_assert_eq!(doc.line_count(), naive.len());
            let mut buf = String::new();
            for (i, l) in naive.iter().enumerate() {
                doc.line_text(i, &mut buf);
                prop_assert_eq!(&buf, l);
            }
        }
        while doc.undo().is_some() {}
        prop_assert_eq!(doc.text(), initial);
    }
}

fn naive_lines(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') { it.next(); }
                out.push(std::mem::take(&mut cur));
            }
            '\n' => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

//! A tiny, allocation-free, line-at-a-time highlighter.
//!
//! Each language is a table (comments, string quotes, keywords). Highlighting a line needs only
//! that line plus a one-byte state carried over from the previous line (inside a block comment,
//! a triple-quoted string, a fenced code block...). States for a whole file are computed on a
//! worker (`line_states`) for files up to `MAX_STATEFUL_BYTES`; the UI thread only lexes the
//! visible lines. See STACK.md for why this replaced tree-sitter in v1.

use smallvec::SmallVec;
use std::path::Path;

pub const MAX_STATEFUL_BYTES: usize = 5 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Plain,
    Markdown,
    Rust,
    Json,
    Toml,
    Yaml,
    Python,
    JavaScript,
    TypeScript,
    C,
    Cpp,
    CSharp,
    Go,
    Java,
    Kotlin,
    Swift,
    Shell,
    PowerShell,
    Batch,
    Css,
    Html,
    Xml,
    Sql,
    Ini,
    Lua,
    Ruby,
    Php,
    Log,
    Csv,
    Diff,
}

impl Lang {
    pub fn from_path(path: &Path) -> Lang {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        match name.as_str() {
            "cargo.lock" => return Lang::Toml,
            "makefile" | "dockerfile" | ".bashrc" | ".zshrc" | ".profile" => return Lang::Shell,
            ".gitignore" | ".gitattributes" | ".editorconfig" | ".env" => return Lang::Ini,
            _ => {}
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        Self::from_ext(&ext)
    }

    pub fn from_ext(ext: &str) -> Lang {
        match ext {
            "md" | "markdown" | "mdown" | "mkd" | "mdx" => Lang::Markdown,
            "rs" => Lang::Rust,
            "json" | "jsonc" | "json5" | "geojson" | "ipynb" | "webmanifest" => Lang::Json,
            "toml" => Lang::Toml,
            "yaml" | "yml" => Lang::Yaml,
            "py" | "pyw" | "pyi" => Lang::Python,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Lang::TypeScript,
            "c" | "h" => Lang::C,
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "inl" => Lang::Cpp,
            "cs" => Lang::CSharp,
            "go" => Lang::Go,
            "java" => Lang::Java,
            "kt" | "kts" => Lang::Kotlin,
            "swift" => Lang::Swift,
            "sh" | "bash" | "zsh" | "fish" => Lang::Shell,
            "ps1" | "psm1" | "psd1" => Lang::PowerShell,
            "bat" | "cmd" => Lang::Batch,
            "css" | "scss" | "less" => Lang::Css,
            "html" | "htm" | "xhtml" | "vue" | "svelte" => Lang::Html,
            "xml" | "svg" | "xaml" | "csproj" | "props" | "targets" | "plist" | "resx" => Lang::Xml,
            "sql" => Lang::Sql,
            "ini" | "cfg" | "conf" | "properties" | "reg" | "inf" => Lang::Ini,
            "lua" => Lang::Lua,
            "rb" => Lang::Ruby,
            "php" => Lang::Php,
            "log" | "out" => Lang::Log,
            "csv" | "tsv" => Lang::Csv,
            "diff" | "patch" => Lang::Diff,
            _ => Lang::Plain,
        }
    }

    /// Language for a fenced code block info string (```rust, ```js ...).
    pub fn from_fence(info: &str) -> Lang {
        let tag = info.split([' ', ',', '{']).next().unwrap_or("").to_ascii_lowercase();
        match tag.as_str() {
            "rust" => Lang::Rust,
            "python" | "py" => Lang::Python,
            "javascript" | "js" | "jsx" | "node" => Lang::JavaScript,
            "typescript" | "ts" | "tsx" => Lang::TypeScript,
            "bash" | "sh" | "shell" | "zsh" | "console" => Lang::Shell,
            "powershell" | "pwsh" | "ps1" => Lang::PowerShell,
            "c++" | "cpp" => Lang::Cpp,
            "c#" | "csharp" | "cs" => Lang::CSharp,
            "markdown" | "md" => Lang::Markdown,
            "yml" | "yaml" => Lang::Yaml,
            other => Self::from_ext(other),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Lang::Plain => "Plain Text",
            Lang::Markdown => "Markdown",
            Lang::Rust => "Rust",
            Lang::Json => "JSON",
            Lang::Toml => "TOML",
            Lang::Yaml => "YAML",
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript => "TypeScript",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::CSharp => "C#",
            Lang::Go => "Go",
            Lang::Java => "Java",
            Lang::Kotlin => "Kotlin",
            Lang::Swift => "Swift",
            Lang::Shell => "Shell",
            Lang::PowerShell => "PowerShell",
            Lang::Batch => "Batch",
            Lang::Css => "CSS",
            Lang::Html => "HTML",
            Lang::Xml => "XML",
            Lang::Sql => "SQL",
            Lang::Ini => "INI",
            Lang::Lua => "Lua",
            Lang::Ruby => "Ruby",
            Lang::Php => "PHP",
            Lang::Log => "Log",
            Lang::Csv => "CSV",
            Lang::Diff => "Diff",
        }
    }

    /// Languages whose lines can be highlighted without knowing the previous line. These are
    /// highlighted at any file size (only visible lines are ever lexed).
    pub fn is_stateless(&self) -> bool {
        matches!(self, Lang::Plain | Lang::Log | Lang::Csv | Lang::Diff | Lang::Ini)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tok {
    Text,
    Keyword,
    Type,
    Str,
    Number,
    Comment,
    Punct,
    Key,
    Heading,
    Strong,
    Emphasis,
    Code,
    Link,
    Marker,
    Quote,
    Tag,
    Attr,
    Error,
    Warn,
    Info,
    Added,
    Removed,
    Column(u8),
}

pub type Spans = SmallVec<[(u32, u32, Tok); 24]>;

/// Line state carried between lines.
pub mod state {
    pub const NORMAL: u8 = 0;
    pub const BLOCK_COMMENT: u8 = 1;
    pub const TRIPLE_DQ: u8 = 2;
    pub const TRIPLE_SQ: u8 = 3;
    pub const TEMPLATE: u8 = 4;
    pub const MD_FENCE: u8 = 5;
    pub const MD_FENCE_TILDE: u8 = 6;
    pub const HTML_COMMENT: u8 = 7;
}

struct Spec {
    line_comment: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [u8],
    triple_quotes: bool,
    backtick_template: bool,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    case_insensitive: bool,
    /// `$var` / `@attr` style sigils start a variable token
    sigil: Option<u8>,
}

const NO: &[&str] = &[];

const RUST_KW: &[&str] = &["as","async","await","break","const","continue","crate","dyn","else","enum","extern","false","fn","for","if","impl","in","let","loop","match","mod","move","mut","pub","ref","return","self","Self","static","struct","super","trait","true","type","unsafe","use","where","while","yield"];
const RUST_TY: &[&str] = &["i8","i16","i32","i64","i128","isize","u8","u16","u32","u64","u128","usize","f32","f64","bool","char","str","String","Vec","Option","Result","Box","Rc","Arc","Some","None","Ok","Err"];
const PY_KW: &[&str] = &["False","None","True","and","as","assert","async","await","break","class","continue","def","del","elif","else","except","finally","for","from","global","if","import","in","is","lambda","nonlocal","not","or","pass","raise","return","try","while","with","yield","match","case","self"];
const PY_TY: &[&str] = &["int","float","str","bytes","bool","list","dict","set","tuple","object","print","len","range"];
const JS_KW: &[&str] = &["async","await","break","case","catch","class","const","continue","debugger","default","delete","do","else","export","extends","false","finally","for","from","function","if","import","in","instanceof","let","new","null","of","return","static","super","switch","this","throw","true","try","typeof","undefined","var","void","while","with","yield"];
const TS_KW: &[&str] = &["abstract","any","as","async","await","boolean","break","case","catch","class","const","constructor","continue","declare","default","delete","do","else","enum","export","extends","false","finally","for","from","function","get","if","implements","import","in","infer","instanceof","interface","is","keyof","let","module","namespace","never","new","null","number","object","of","private","protected","public","readonly","return","set","static","string","super","switch","symbol","this","throw","true","try","type","typeof","undefined","unknown","var","void","while","yield"];
const C_KW: &[&str] = &["auto","break","case","char","const","continue","default","do","double","else","enum","extern","float","for","goto","if","inline","int","long","register","return","short","signed","sizeof","static","struct","switch","typedef","union","unsigned","void","volatile","while","#include","#define","#ifdef","#ifndef","#endif","#if","#else","#pragma","NULL","true","false","bool"];
const CPP_KW: &[&str] = &["alignas","auto","bool","break","case","catch","char","class","const","constexpr","continue","decltype","default","delete","do","double","else","enum","explicit","export","extern","false","float","for","friend","goto","if","inline","int","long","mutable","namespace","new","noexcept","nullptr","operator","override","private","protected","public","return","short","signed","sizeof","static","struct","switch","template","this","throw","true","try","typedef","typename","union","unsigned","using","virtual","void","volatile","while","#include","#define","#ifdef","#ifndef","#endif","#if","#else","#pragma"];
const CS_KW: &[&str] = &["abstract","as","async","await","base","bool","break","byte","case","catch","char","class","const","continue","decimal","default","delegate","do","double","else","enum","event","false","finally","float","for","foreach","get","if","in","int","interface","internal","is","let","lock","long","namespace","new","null","object","out","override","params","private","protected","public","readonly","record","ref","return","sealed","set","static","string","struct","switch","this","throw","true","try","typeof","using","var","virtual","void","while","yield"];
const GO_KW: &[&str] = &["break","case","chan","const","continue","default","defer","else","fallthrough","for","func","go","goto","if","import","interface","map","package","range","return","select","struct","switch","type","var","nil","true","false","string","int","int64","uint","byte","rune","error","bool","float64"];
const JAVA_KW: &[&str] = &["abstract","boolean","break","byte","case","catch","char","class","const","continue","default","do","double","else","enum","extends","final","finally","float","for","if","implements","import","instanceof","int","interface","long","new","null","package","private","protected","public","return","short","static","super","switch","this","throw","throws","try","void","while","true","false","var","record"];
const KT_KW: &[&str] = &["as","break","class","continue","do","else","false","for","fun","if","in","interface","is","null","object","package","return","super","this","throw","true","try","typealias","val","var","when","while","import","private","public","override","data","sealed","suspend"];
const SWIFT_KW: &[&str] = &["class","deinit","enum","extension","func","import","init","let","protocol","struct","subscript","typealias","var","break","case","continue","default","do","else","for","guard","if","in","repeat","return","switch","where","while","as","false","is","nil","self","Self","super","throw","throws","true","try","async","await","private","public","static"];
const SH_KW: &[&str] = &["if","then","else","elif","fi","case","esac","for","while","until","do","done","in","function","return","exit","export","local","readonly","echo","cd","set","unset","source","true","false"];
const PS_KW: &[&str] = &["begin","break","catch","class","continue","data","do","dynamicparam","else","elseif","end","exit","filter","finally","for","foreach","from","function","if","in","param","process","return","switch","throw","trap","try","until","using","while","-eq","-ne","-gt","-lt","-ge","-le","-and","-or","-not","-like","-match"];
const BAT_KW: &[&str] = &["echo","set","if","else","goto","call","exit","for","in","do","not","exist","defined","errorlevel","setlocal","endlocal","rem","pushd","popd","shift","start"];
const SQL_KW: &[&str] = &["select","from","where","and","or","not","insert","into","values","update","set","delete","create","table","index","view","drop","alter","add","primary","key","foreign","references","join","inner","left","right","outer","on","group","by","order","having","limit","offset","as","distinct","union","all","null","is","in","like","between","case","when","then","else","end","exists","integer","text","varchar","int","boolean","default","begin","commit","rollback","with"];
const LUA_KW: &[&str] = &["and","break","do","else","elseif","end","false","for","function","goto","if","in","local","nil","not","or","repeat","return","then","true","until","while"];
const RUBY_KW: &[&str] = &["alias","and","begin","break","case","class","def","defined?","do","else","elsif","end","ensure","false","for","if","in","module","next","nil","not","or","redo","rescue","retry","return","self","super","then","true","undef","unless","until","when","while","yield","require","attr_accessor"];
const PHP_KW: &[&str] = &["abstract","and","array","as","break","case","catch","class","clone","const","continue","declare","default","do","echo","else","elseif","empty","enddeclare","endfor","endforeach","endif","endswitch","endwhile","extends","final","finally","fn","for","foreach","function","global","if","implements","include","instanceof","interface","isset","list","match","namespace","new","or","print","private","protected","public","require","return","static","switch","throw","trait","try","unset","use","var","while","yield","true","false","null"];
const CSS_KW: &[&str] = &["@media","@import","@keyframes","@font-face","@supports","!important","inherit","initial","none","auto"];

fn spec(lang: Lang) -> Option<Spec> {
    let c_like = |kw: &'static [&'static str], ty: &'static [&'static str]| Spec {
        line_comment: &["//"],
        block_comment: Some(("/*", "*/")),
        quotes: b"\"'",
        triple_quotes: false,
        backtick_template: false,
        keywords: kw,
        types: ty,
        case_insensitive: false,
        sigil: None,
    };
    Some(match lang {
        Lang::Rust => Spec { quotes: b"\"", ..c_like(RUST_KW, RUST_TY) },
        Lang::C => c_like(C_KW, NO),
        Lang::Cpp => c_like(CPP_KW, NO),
        Lang::CSharp => c_like(CS_KW, NO),
        Lang::Go => Spec { backtick_template: true, ..c_like(GO_KW, NO) },
        Lang::Java => c_like(JAVA_KW, NO),
        Lang::Kotlin => Spec { triple_quotes: true, ..c_like(KT_KW, NO) },
        Lang::Swift => Spec { triple_quotes: true, ..c_like(SWIFT_KW, NO) },
        Lang::JavaScript => Spec { backtick_template: true, ..c_like(JS_KW, NO) },
        Lang::TypeScript => Spec { backtick_template: true, ..c_like(TS_KW, NO) },
        Lang::Css => Spec { line_comment: NO, ..c_like(CSS_KW, NO) },
        Lang::Php => Spec { line_comment: &["//", "#"], sigil: Some(b'$'), ..c_like(PHP_KW, NO) },
        Lang::Python => Spec {
            line_comment: &["#"],
            block_comment: None,
            quotes: b"\"'",
            triple_quotes: true,
            backtick_template: false,
            keywords: PY_KW,
            types: PY_TY,
            case_insensitive: false,
            sigil: Some(b'@'),
        },
        Lang::Shell => Spec {
            line_comment: &["#"],
            block_comment: None,
            quotes: b"\"'",
            triple_quotes: false,
            backtick_template: false,
            keywords: SH_KW,
            types: NO,
            case_insensitive: false,
            sigil: Some(b'$'),
        },
        Lang::PowerShell => Spec {
            line_comment: &["#"],
            block_comment: Some(("<#", "#>")),
            quotes: b"\"'",
            triple_quotes: false,
            backtick_template: false,
            keywords: PS_KW,
            types: NO,
            case_insensitive: true,
            sigil: Some(b'$'),
        },
        Lang::Batch => Spec {
            line_comment: &["::", "rem ", "REM "],
            block_comment: None,
            quotes: b"\"",
            triple_quotes: false,
            backtick_template: false,
            keywords: BAT_KW,
            types: NO,
            case_insensitive: true,
            sigil: Some(b'%'),
        },
        Lang::Sql => Spec {
            line_comment: &["--"],
            block_comment: Some(("/*", "*/")),
            quotes: b"'\"",
            triple_quotes: false,
            backtick_template: false,
            keywords: SQL_KW,
            types: NO,
            case_insensitive: true,
            sigil: None,
        },
        Lang::Lua => Spec {
            line_comment: &["--"],
            block_comment: Some(("--[[", "]]")),
            quotes: b"\"'",
            triple_quotes: false,
            backtick_template: false,
            keywords: LUA_KW,
            types: NO,
            case_insensitive: false,
            sigil: None,
        },
        Lang::Ruby => Spec {
            line_comment: &["#"],
            block_comment: None,
            quotes: b"\"'",
            triple_quotes: false,
            backtick_template: false,
            keywords: RUBY_KW,
            types: NO,
            case_insensitive: false,
            sigil: Some(b'@'),
        },
        _ => return None,
    })
}

#[inline]
fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn push(out: &mut Spans, a: usize, b: usize, t: Tok) {
    if b > a && t != Tok::Text {
        out.push((a as u32, b as u32, t));
    }
}

/// Highlight one line (without its terminator). Returns the state for the next line.
pub fn highlight_line(lang: Lang, line: &str, state_in: u8, out: &mut Spans) -> u8 {
    out.clear();
    let st = highlight_raw(lang, line, state_in, out);
    // The scanners work on bytes. Snap every span to whole characters so no caller can
    // slice a line inside a multi-byte character (emoji, accented letters, CJK).
    if !line.is_ascii() {
        let snap = |mut x: usize, up: bool| {
            x = x.min(line.len());
            while !line.is_char_boundary(x) {
                if up { x += 1 } else { x -= 1 }
            }
            x as u32
        };
        out.retain(|sp| {
            sp.0 = snap(sp.0 as usize, false);
            sp.1 = snap(sp.1 as usize, true);
            sp.1 > sp.0
        });
    }
    st
}

fn highlight_raw(lang: Lang, line: &str, state_in: u8, out: &mut Spans) -> u8 {
    match lang {
        Lang::Plain => state::NORMAL,
        Lang::Markdown => markdown_line(line, state_in, out),
        Lang::Json => json_line(line, out),
        Lang::Toml | Lang::Ini => toml_line(line, out),
        Lang::Yaml => yaml_line(line, out),
        Lang::Log => log_line(line, out),
        Lang::Csv => csv_line(line, out),
        Lang::Diff => diff_line(line, out),
        Lang::Html | Lang::Xml => xml_line(line, state_in, out),
        _ => match spec(lang) {
            Some(sp) => code_line(&sp, line, state_in, out),
            None => state::NORMAL,
        },
    }
}

fn code_line(sp: &Spec, line: &str, state_in: u8, out: &mut Spans) -> u8 {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    // continue multi-line constructs
    match state_in {
        state::BLOCK_COMMENT => {
            let end = sp.block_comment.map(|(_, e)| e).unwrap_or("*/");
            match line.find(end) {
                Some(p) => {
                    push(out, 0, p + end.len(), Tok::Comment);
                    i = p + end.len();
                }
                None => {
                    push(out, 0, n, Tok::Comment);
                    return state::BLOCK_COMMENT;
                }
            }
        }
        state::TRIPLE_DQ | state::TRIPLE_SQ => {
            let end = if state_in == state::TRIPLE_DQ { "\"\"\"" } else { "'''" };
            match line.find(end) {
                Some(p) => {
                    push(out, 0, p + 3, Tok::Str);
                    i = p + 3;
                }
                None => {
                    push(out, 0, n, Tok::Str);
                    return state_in;
                }
            }
        }
        state::TEMPLATE => match memchr::memchr(b'`', b) {
            Some(p) => {
                push(out, 0, p + 1, Tok::Str);
                i = p + 1;
            }
            None => {
                push(out, 0, n, Tok::Str);
                return state::TEMPLATE;
            }
        },
        _ => {}
    }
    while i < n {
        let c = b[i];
        let rest = &b[i..];
        // comments
        if let Some(lc) = sp.line_comment.iter().find(|lc| {
            if sp.case_insensitive {
                rest.len() >= lc.len() && rest[..lc.len()].eq_ignore_ascii_case(lc.as_bytes())
            } else {
                rest.starts_with(lc.as_bytes())
            }
        }) {
            let _ = lc;
            push(out, i, n, Tok::Comment);
            return state::NORMAL;
        }
        if let Some((start, end)) = sp.block_comment {
            if rest.starts_with(start.as_bytes()) {
                match memchr::memmem::find(&rest[start.len()..], end.as_bytes()) {
                    Some(p) => {
                        let e = i + start.len() + p + end.len();
                        push(out, i, e, Tok::Comment);
                        i = e;
                        continue;
                    }
                    None => {
                        push(out, i, n, Tok::Comment);
                        return state::BLOCK_COMMENT;
                    }
                }
            }
        }
        // strings
        if sp.triple_quotes && (rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''")) {
            let q = &rest[..3];
            match memchr::memmem::find(&rest[3..], q) {
                Some(p) => {
                    let e = i + 3 + p + 3;
                    push(out, i, e, Tok::Str);
                    i = e;
                    continue;
                }
                None => {
                    push(out, i, n, Tok::Str);
                    return if q == b"\"\"\"" { state::TRIPLE_DQ } else { state::TRIPLE_SQ };
                }
            }
        }
        if sp.backtick_template && c == b'`' {
            match memchr::memchr(b'`', &b[i + 1..]) {
                Some(p) => {
                    push(out, i, i + p + 2, Tok::Str);
                    i += p + 2;
                    continue;
                }
                None => {
                    push(out, i, n, Tok::Str);
                    return state::TEMPLATE;
                }
            }
        }
        if sp.quotes.contains(&c) {
            // Rust lifetimes / char literals: 'a is not a string start
            let mut j = i + 1;
            while j < n {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == c {
                    break;
                }
                j += 1;
            }
            let e = (j + 1).min(n);
            push(out, i, e, Tok::Str);
            i = e;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') {
                j += 1;
            }
            push(out, i, j, Tok::Number);
            i = j;
            continue;
        }
        if let Some(s) = sp.sigil {
            if c == s {
                let mut j = i + 1;
                while j < n && (is_ident(b[j]) || b[j] == b'{' || b[j] == b'}') {
                    j += 1;
                }
                if j > i + 1 {
                    push(out, i, j, Tok::Attr);
                    i = j;
                    continue;
                }
            }
        }
        if is_ident(c) || c == b'#' || (c == b'-' && sp.case_insensitive) {
            let mut j = i + 1;
            while j < n && (is_ident(b[j]) || (sp.case_insensitive && b[j] == b'-')) {
                j += 1;
            }
            let word = &line[i..j];
            let is_kw = if sp.case_insensitive {
                sp.keywords.iter().any(|k| k.eq_ignore_ascii_case(word))
            } else {
                sp.keywords.contains(&word)
            };
            if is_kw {
                push(out, i, j, Tok::Keyword);
            } else if sp.types.contains(&word) || (word.as_bytes()[0].is_ascii_uppercase() && word.len() > 1 && !sp.case_insensitive) {
                push(out, i, j, Tok::Type);
            } else if j < n && b[j] == b'(' {
                push(out, i, j, Tok::Key);
            } else if j < n && b[j] == b'!' && sp.keywords.contains(&"fn") {
                push(out, i, j + 1, Tok::Key); // rust macro
                i = j + 1;
                continue;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    state::NORMAL
}

fn markdown_line(line: &str, state_in: u8, out: &mut Spans) -> u8 {
    let n = line.len();
    let trimmed = line.trim_start();
    let indent = n - trimmed.len();
    // fenced code
    let fence = if trimmed.starts_with("```") {
        Some(state::MD_FENCE)
    } else if trimmed.starts_with("~~~") {
        Some(state::MD_FENCE_TILDE)
    } else {
        None
    };
    if state_in == state::MD_FENCE || state_in == state::MD_FENCE_TILDE {
        push(out, 0, n, Tok::Code);
        if fence == Some(state_in) && indent < 4 {
            return state::NORMAL;
        }
        return state_in;
    }
    if state_in == state::HTML_COMMENT {
        push(out, 0, n, Tok::Comment);
        return if line.contains("-->") { state::NORMAL } else { state::HTML_COMMENT };
    }
    if let Some(f) = fence {
        if indent < 4 {
            push(out, 0, n, Tok::Code);
            return f;
        }
    }
    if trimmed.starts_with("<!--") {
        push(out, 0, n, Tok::Comment);
        return if trimmed.contains("-->") { state::NORMAL } else { state::HTML_COMMENT };
    }
    if indent < 4 && trimmed.starts_with('#') {
        let hashes = trimmed.bytes().take_while(|&c| c == b'#').count();
        if hashes <= 6 && trimmed.as_bytes().get(hashes).is_none_or(|&c| c == b' ') {
            push(out, 0, n, Tok::Heading);
            return state::NORMAL;
        }
    }
    if trimmed.starts_with("---") || trimmed.starts_with("***") || trimmed.starts_with("===") {
        if trimmed.bytes().all(|c| c == b'-' || c == b'*' || c == b'=' || c == b' ') {
            push(out, 0, n, Tok::Marker);
            return state::NORMAL;
        }
    }
    let mut i = indent;
    let b = line.as_bytes();
    if trimmed.starts_with('>') {
        push(out, 0, n, Tok::Quote);
        return state::NORMAL;
    }
    // list marker
    if let Some(&c) = b.get(i) {
        if (c == b'-' || c == b'*' || c == b'+') && b.get(i + 1) == Some(&b' ') {
            push(out, i, i + 1, Tok::Marker);
            i += 2;
            if b[i..].starts_with(b"[ ]") || b[i..].starts_with(b"[x]") || b[i..].starts_with(b"[X]") {
                push(out, i, i + 3, Tok::Marker);
                i += 3;
            }
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < n && b[j].is_ascii_digit() {
                j += 1;
            }
            if j < n && (b[j] == b'.' || b[j] == b')') && b.get(j + 1) == Some(&b' ') {
                push(out, i, j + 1, Tok::Marker);
                i = j + 2;
            }
        }
    }
    if trimmed.starts_with('|') {
        // table row: color the pipes
        for (k, &c) in b.iter().enumerate() {
            if c == b'|' {
                push(out, k, k + 1, Tok::Marker);
            }
        }
    }
    md_inline(line, i, out);
    out.sort_by_key(|s| s.0);
    state::NORMAL
}

fn md_inline(line: &str, from: usize, out: &mut Spans) {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = from;
    while i < n {
        match b[i] {
            b'`' => {
                if let Some(p) = memchr::memchr(b'`', &b[i + 1..]) {
                    push(out, i, i + p + 2, Tok::Code);
                    i += p + 2;
                    continue;
                }
            }
            b'*' | b'_' => {
                let c = b[i];
                let double = b.get(i + 1) == Some(&c);
                let w = if double { 2 } else { 1 };
                let pat: &[u8] = if double { if c == b'*' { b"**" } else { b"__" } } else { std::slice::from_ref(&b[i]) };
                if i + w < n && b[i + w] != b' ' {
                    if let Some(p) = memchr::memmem::find(&b[i + w..], pat) {
                        if p > 0 {
                            push(out, i, i + w + p + w, if double { Tok::Strong } else { Tok::Emphasis });
                            i += w + p + w;
                            continue;
                        }
                    }
                }
                i += w;
                continue;
            }
            b'[' | b'!' => {
                let s = if b[i] == b'!' { i + 1 } else { i };
                if b.get(s) == Some(&b'[') {
                    if let Some(close) = memchr::memchr(b']', &b[s..]) {
                        let close = s + close;
                        if b.get(close + 1) == Some(&b'(') {
                            if let Some(pe) = memchr::memchr(b')', &b[close..]) {
                                push(out, i, close + pe + 1, Tok::Link);
                                i = close + pe + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            b'h' if b[i..].starts_with(b"http://") || b[i..].starts_with(b"https://") => {
                let mut j = i;
                while j < n && !b[j].is_ascii_whitespace() && b[j] != b')' && b[j] != b'>' {
                    j += 1;
                }
                push(out, i, j, Tok::Link);
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
}

fn json_line(line: &str, out: &mut Spans) -> u8 {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        let c = b[i];
        if c == b'"' {
            let mut j = i + 1;
            while j < n && b[j] != b'"' {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            let e = (j + 1).min(n);
            let mut k = e;
            while k < n && b[k] == b' ' {
                k += 1;
            }
            push(out, i, e, if k < n && b[k] == b':' { Tok::Key } else { Tok::Str });
            i = e;
        } else if c == b'-' || c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_digit() || b"eE.+-".contains(&b[j])) {
                j += 1;
            }
            push(out, i, j, Tok::Number);
            i = j;
        } else if b[i..].starts_with(b"true") || b[i..].starts_with(b"null") {
            push(out, i, i + 4, Tok::Keyword);
            i += 4;
        } else if b[i..].starts_with(b"false") {
            push(out, i, i + 5, Tok::Keyword);
            i += 5;
        } else if b[i..].starts_with(b"//") {
            push(out, i, n, Tok::Comment);
            break;
        } else {
            if b"{}[],:".contains(&c) {
                push(out, i, i + 1, Tok::Punct);
            }
            i += 1;
        }
    }
    state::NORMAL
}

fn value_tokens(line: &str, from: usize, out: &mut Spans) {
    let v = line[from..].trim();
    if v.is_empty() {
        return;
    }
    let start = from + (line[from..].len() - line[from..].trim_start().len());
    let end = start + v.len();
    let first = v.as_bytes()[0];
    let t = if first == b'"' || first == b'\'' {
        Tok::Str
    } else if first.is_ascii_digit() || first == b'-' && v.len() > 1 && v.as_bytes()[1].is_ascii_digit() {
        Tok::Number
    } else if matches!(v, "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~") {
        Tok::Keyword
    } else {
        Tok::Text
    };
    push(out, start, end, t);
}

fn toml_line(line: &str, out: &mut Spans) -> u8 {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with('#') || t.starts_with(';') {
        push(out, 0, line.len(), Tok::Comment);
    } else if t.starts_with('[') {
        push(out, ind, line.len(), Tok::Heading);
    } else if let Some(eq) = line.find('=') {
        push(out, ind, eq, Tok::Key);
        let comment = line[eq..].find(" #").map(|p| eq + p);
        let vend = comment.unwrap_or(line.len());
        value_tokens(&line[..vend], eq + 1, out);
        if let Some(c) = comment {
            push(out, c, line.len(), Tok::Comment);
        }
    }
    state::NORMAL
}

fn yaml_line(line: &str, out: &mut Spans) -> u8 {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with('#') {
        push(out, 0, line.len(), Tok::Comment);
        return state::NORMAL;
    }
    if t.starts_with("---") || t.starts_with("...") {
        push(out, ind, line.len(), Tok::Marker);
        return state::NORMAL;
    }
    let mut i = ind;
    if t.starts_with("- ") {
        push(out, i, i + 1, Tok::Marker);
        i += 2;
    }
    let rest = &line[i..];
    let comment = rest.find(" #").map(|p| i + p);
    let end = comment.unwrap_or(line.len());
    if let Some(colon) = line[i..end].find(": ").or_else(|| line[i..end].ends_with(':').then(|| end - i - 1)) {
        push(out, i, i + colon, Tok::Key);
        value_tokens(&line[..end], i + colon + 1, out);
    } else {
        value_tokens(&line[..end], i, out);
    }
    if let Some(c) = comment {
        push(out, c, line.len(), Tok::Comment);
    }
    state::NORMAL
}

fn log_line(line: &str, out: &mut Spans) -> u8 {
    let b = line.as_bytes();
    // leading timestamp-ish run: digits, '-', ':', '.', 'T', ' ', '[', ']'
    let mut ts = 0;
    while ts < b.len().min(40) && (b[ts].is_ascii_digit() || b"-:.T Z+,/[]".contains(&b[ts])) {
        ts += 1;
    }
    if ts >= 8 && b[..ts].iter().filter(|c| c.is_ascii_digit()).count() >= 6 {
        push(out, 0, ts, Tok::Number);
    }
    const LEVELS: &[(&str, Tok)] = &[
        ("FATAL", Tok::Error), ("ERROR", Tok::Error), ("ERR", Tok::Error), ("CRITICAL", Tok::Error), ("PANIC", Tok::Error),
        ("WARNING", Tok::Warn), ("WARN", Tok::Warn), ("INFO", Tok::Info), ("NOTICE", Tok::Info),
        ("DEBUG", Tok::Comment), ("TRACE", Tok::Comment), ("VERBOSE", Tok::Comment),
    ];
    let head = &b[..b.len().min(160)];
    let mut found: Option<(usize, usize, Tok)> = None;
    for (word, tok) in LEVELS {
        if let Some(p) = memchr::memmem::find(head, word.as_bytes()) {
            let before_ok = p == 0 || !b[p - 1].is_ascii_alphanumeric();
            let after = p + word.len();
            let after_ok = after >= b.len() || !b[after].is_ascii_alphanumeric();
            if before_ok && after_ok && found.is_none_or(|f| p < f.0) {
                found = Some((p, after, *tok));
            }
        }
    }
    if let Some((a, e, t)) = found {
        if a >= ts {
            push(out, a, e, t);
        }
        if t == Tok::Error {
            // tint the message too, like most log viewers
            push(out, e, line.len(), Tok::Removed);
        }
    }
    state::NORMAL
}

fn csv_line(line: &str, out: &mut Spans) -> u8 {
    let b = line.as_bytes();
    let sep = if memchr::memchr(b'\t', b).is_some() { b'\t' } else if memchr::memchr(b';', b).is_some() && memchr::memchr(b',', b).is_none() { b';' } else { b',' };
    let mut col = 0u8;
    let mut start = 0;
    let mut in_q = false;
    for (i, &c) in b.iter().enumerate() {
        if c == b'"' {
            in_q = !in_q;
        } else if c == sep && !in_q {
            push(out, start, i, Tok::Column(col % 6));
            col = col.wrapping_add(1);
            start = i + 1;
        }
    }
    push(out, start, b.len(), Tok::Column(col % 6));
    state::NORMAL
}

fn diff_line(line: &str, out: &mut Spans) -> u8 {
    let t = if line.starts_with("+++") || line.starts_with("---") {
        Tok::Heading
    } else if line.starts_with('+') {
        Tok::Added
    } else if line.starts_with('-') {
        Tok::Removed
    } else if line.starts_with("@@") {
        Tok::Info
    } else if line.starts_with("diff ") || line.starts_with("index ") {
        Tok::Keyword
    } else {
        Tok::Text
    };
    push(out, 0, line.len(), t);
    state::NORMAL
}

fn xml_line(line: &str, state_in: u8, out: &mut Spans) -> u8 {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0;
    if state_in == state::HTML_COMMENT {
        match line.find("-->") {
            Some(p) => {
                push(out, 0, p + 3, Tok::Comment);
                i = p + 3;
            }
            None => {
                push(out, 0, n, Tok::Comment);
                return state::HTML_COMMENT;
            }
        }
    }
    while i < n {
        if b[i..].starts_with(b"<!--") {
            match memchr::memmem::find(&b[i..], b"-->") {
                Some(p) => {
                    push(out, i, i + p + 3, Tok::Comment);
                    i += p + 3;
                    continue;
                }
                None => {
                    push(out, i, n, Tok::Comment);
                    return state::HTML_COMMENT;
                }
            }
        }
        if b[i] == b'<' {
            let mut j = i + 1;
            if j < n && (b[j] == b'/' || b[j] == b'!' || b[j] == b'?') {
                j += 1;
            }
            while j < n && (is_ident(b[j]) || b[j] == b'-' || b[j] == b':') {
                j += 1;
            }
            push(out, i, j, Tok::Tag);
            i = j;
            // attributes until '>'
            while i < n && b[i] != b'>' {
                if b[i] == b'"' || b[i] == b'\'' {
                    let q = b[i];
                    let e = memchr::memchr(q, &b[i + 1..]).map(|p| i + p + 2).unwrap_or(n);
                    push(out, i, e, Tok::Str);
                    i = e;
                } else if is_ident(b[i]) {
                    let mut j = i;
                    while j < n && (is_ident(b[j]) || b[j] == b'-' || b[j] == b':') {
                        j += 1;
                    }
                    push(out, i, j, Tok::Attr);
                    i = j;
                } else {
                    i += 1;
                }
            }
            if i < n {
                push(out, i, i + 1, Tok::Tag);
                i += 1;
            }
            continue;
        }
        if b[i] == b'&' {
            if let Some(p) = memchr::memchr(b';', &b[i..]) {
                if p < 10 {
                    push(out, i, i + p + 1, Tok::Number);
                    i += p + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    state::NORMAL
}

/// States at the start of every line, for a whole text (run on a worker).
pub fn line_states<'a>(lang: Lang, lines: impl Iterator<Item = &'a str>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut spans = Spans::new();
    let mut st = state::NORMAL;
    for l in lines {
        out.push(st);
        st = highlight_line(lang, l, st, &mut spans);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn toks(lang: Lang, line: &str, st: u8) -> (Vec<(String, Tok)>, u8) {
        let mut sp = Spans::new();
        let s = highlight_line(lang, line, st, &mut sp);
        (sp.iter().map(|&(a, b, t)| (line[a as usize..b as usize].to_string(), t)).collect(), s)
    }

    #[test]
    fn rust_basics() {
        let (t, s) = toks(Lang::Rust, r#"fn main() { let s = "hi"; } // done"#, 0);
        assert!(t.contains(&("fn".into(), Tok::Keyword)));
        assert!(t.contains(&("\"hi\"".into(), Tok::Str)));
        assert!(t.contains(&("// done".into(), Tok::Comment)));
        assert_eq!(s, 0);
        let (_, s) = toks(Lang::Rust, "let x = 1; /* open", 0);
        assert_eq!(s, state::BLOCK_COMMENT);
        let (t, s) = toks(Lang::Rust, "still */ let", s);
        assert_eq!(t[0], ("still */".into(), Tok::Comment));
        assert_eq!(s, 0);
    }

    #[test]
    fn python_triple_quotes() {
        let (_, s) = toks(Lang::Python, "x = \"\"\"doc", 0);
        assert_eq!(s, state::TRIPLE_DQ);
        let (_, s) = toks(Lang::Python, "end\"\"\"", s);
        assert_eq!(s, 0);
    }

    #[test]
    fn markdown_fence_and_heading() {
        let (t, s) = toks(Lang::Markdown, "## Title", 0);
        assert_eq!(t[0].1, Tok::Heading);
        assert_eq!(s, 0);
        let (_, s) = toks(Lang::Markdown, "```rust", 0);
        assert_eq!(s, state::MD_FENCE);
        let (t, s) = toks(Lang::Markdown, "# not a heading in code", s);
        assert_eq!(t[0].1, Tok::Code);
        let (_, s) = toks(Lang::Markdown, "```", s);
        assert_eq!(s, 0);
        let (t, _) = toks(Lang::Markdown, "use **bold** and `code` [x](y)", 0);
        let kinds: Vec<Tok> = t.iter().map(|x| x.1).collect();
        assert_eq!(kinds, vec![Tok::Strong, Tok::Code, Tok::Link]);
    }

    #[test]
    fn json_keys() {
        let (t, _) = toks(Lang::Json, r#"  "name": "peek", "n": 12, "ok": true"#, 0);
        assert_eq!(t[0], ("\"name\"".into(), Tok::Key));
        assert!(t.contains(&("\"peek\"".into(), Tok::Str)));
        assert!(t.contains(&("12".into(), Tok::Number)));
        assert!(t.contains(&("true".into(), Tok::Keyword)));
    }

    #[test]
    fn log_levels() {
        let (t, _) = toks(Lang::Log, "2026-12-06 10:00:01.123 ERROR db: timeout", 0);
        assert_eq!(t[0].1, Tok::Number);
        assert_eq!(t[1], ("ERROR".into(), Tok::Error));
    }

    #[test]
    fn states_vector() {
        let text = "a\n/* x\ny */\nb";
        let st = line_states(Lang::C, text.split('\n'));
        assert_eq!(st, vec![0, 0, state::BLOCK_COMMENT, 0]);
    }

    #[test]
    fn lang_detection() {
        assert_eq!(Lang::from_path(Path::new("README.md")), Lang::Markdown);
        assert_eq!(Lang::from_path(Path::new("Cargo.lock")), Lang::Toml);
        assert_eq!(Lang::from_path(Path::new("x.LOG")), Lang::Log);
        assert_eq!(Lang::from_fence("rust,ignore"), Lang::Rust);
    }
    #[test]
    fn multibyte_text_never_splits_a_character() {
        use Lang::*;
        const ALL: [Lang; 30] = [
            Plain, Markdown, Rust, Json, Toml, Yaml, Python, JavaScript, TypeScript, C, Cpp, CSharp, Go,
            Java, Kotlin, Swift, Shell, PowerShell, Batch, Css, Html, Xml, Sql, Ini, Lua, Ruby, Php, Log,
            Csv, Diff,
        ];
        // The line that crashed PeekMD on an HTML landing page, plus markup glued to emoji,
        // accents and CJK in every position a scanner might stop.
        let mut lines = vec![
            r##"<p class="n-apply"><a href="#apply">link to apply below</a> <span class="n-hand" aria-hidden="true">👇</span></p>"##.to_string(),
        ];
        let marks = [
            "<!--", "-->", "<", ">", "&amp;", "\"", "'", "`", "//", "/*", "*/", "#", "--", "\"\"\"", "'''",
            "[ ]", "http://x", "true", "false", "null", "ERROR", "1.5", "=", ": ", ",", "\t", "$x", "@",
        ];
        for m in marks {
            for ch in ["👇", "é", "日本", "🇫🇷"] {
                lines.push(format!("{ch}{m}{ch}"));
                lines.push(format!("a{m}{ch}{m}b"));
                lines.push(format!("{m}{ch} {ch}{m}"));
            }
        }
        let mut sp = Spans::new();
        for lang in ALL {
            for st in 0..8u8 {
                for l in &lines {
                    highlight_line(lang, l, st, &mut sp);
                    for &(a, b, _) in sp.iter() {
                        assert!(l.is_char_boundary(a as usize) && l.is_char_boundary(b as usize), "{lang:?} {l:?} {a}..{b}");
                        assert!(a < b && b as usize <= l.len());
                    }
                }
            }
        }
    }
}

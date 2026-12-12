//! Embedded line icons (24×24, stroke-based, drawn for PeekMD in the style of the rustyfiles
//! chrome). GPUI renders an SVG as an alpha mask tinted with the element's text color.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! svg {
    ($body:expr) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
    };
}

pub fn icon_svg(name: &str) -> Option<&'static str> {
    Some(match name {
        "panel-left" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16"/>"#),
        "file" => svg!(r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#),
        "file-md" => svg!(r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M8 17v-4l2 2 2-2v4"/><path d="M15 13v4m-1.5-1.5L15 17l1.5-1.5"/>"#),
        "file-text" => svg!(r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6M9 17h6M9 9h2"/>"#),
        "file-plus" => svg!(r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M12 11v6M9 14h6"/>"#),
        "folder" => svg!(r#"<path d="M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2.5h7.5A2.5 2.5 0 0 1 21 10v7.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5z"/>"#),
        "folder-open" => svg!(r#"<path d="M3 17V7.5A2.5 2.5 0 0 1 5.5 5H9l2 2.5h6.5A2.5 2.5 0 0 1 20 10v1"/><path d="M3 17l2.2-5.2A2 2 0 0 1 7 10.5h13.5a1 1 0 0 1 .9 1.4L19 18a2 2 0 0 1-1.8 1.2H5a2 2 0 0 1-2-2.2z"/>"#),
        "corner-down-right" => svg!(r#"<path d="M6 4v8a3 3 0 0 0 3 3h10"/><path d="M15 11l4 4-4 4"/>"#),
        "cursor" => svg!(r#"<path d="M9 4h6M9 20h6M12 4v16"/>"#),
        "select" => svg!(r#"<path d="M5 4h2M11 4h2M17 4h2M5 20h2M11 20h2M17 20h2M4 8v2M4 14v2M20 8v2M20 14v2"/>"#),
        "lines" => svg!(r#"<path d="M9 6h11M9 12h11M9 18h11M4 6h1M4 12h1M4 18h1"/>"#),
        "info" => svg!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/>"#),
        "layers" => svg!(r#"<path d="M12 3l9 5-9 5-9-5z"/><path d="M3 13l9 5 9-5"/>"#),
        "zoom" => svg!(r#"<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4M11 8v6M8 11h6"/>"#),
        "globe" => svg!(r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z"/>"#),
        "return" => svg!(r#"<path d="M19 5v6a3 3 0 0 1-3 3H6"/><path d="M10 10l-4 4 4 4"/>"#),
        "code" => svg!(r#"<path d="M8 7l-5 5 5 5M16 7l5 5-5 5M14 4l-4 16"/>"#),
        "wand" => svg!(r#"<path d="M4 20L15 9"/><path d="M15 3v2M15 13v2M19 9h2M9 9h2M18 6l1.4-1.4M18 12l1.4 1.4M12 6l-1.4-1.4"/>"#),
        "power" => svg!(r#"<path d="M12 3v8"/><path d="M6.4 7.2a8 8 0 1 0 11.2 0"/>"#),
        "external" => svg!(r#"<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>"#),
        "history" => svg!(r#"<path d="M3 12a9 9 0 1 0 2.6-6.4L3 8"/><path d="M3 3v5h5M12 8v4l3 2"/>"#),
        "app-window" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 9h18M7 6.5h.01M10 6.5h.01"/>"#),
        "menu" => svg!(r#"<rect x="4" y="3" width="16" height="18" rx="2.5"/><path d="M8 8h8M8 12h8M8 16h5"/>"#),
        "palette" => svg!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 3v18"/><path d="M12 3a9 9 0 0 1 0 18" fill="black"/>"#),
        "rows" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M8 4v16"/><path d="M5 8h1M5 12h1M5 16h1"/>"#),
        "x" => svg!(r#"<path d="M6 6l12 12M18 6L6 18"/>"#),
        "plus" => svg!(r#"<path d="M12 5v14M5 12h14"/>"#),
        "plus-circle" => svg!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 8v8M8 12h8"/>"#),
        "minimize" => svg!(r#"<path d="M5 12h14"/>"#),
        "maximize" => svg!(r#"<rect x="5" y="5" width="14" height="14" rx="1"/>"#),
        "restore" => svg!(r#"<rect x="5" y="8" width="11" height="11" rx="1"/><path d="M8 8V6a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-2"/>"#),
        "chevron-left" => svg!(r#"<path d="M15 6l-6 6 6 6"/>"#),
        "chevron-right" => svg!(r#"<path d="M9 6l6 6-6 6"/>"#),
        "chevron-down" => svg!(r#"<path d="M6 9l6 6 6-6"/>"#),
        "chevron-up" => svg!(r#"<path d="M6 15l6-6 6 6"/>"#),
        "arrow-up" => svg!(r#"<path d="M12 19V5M6 11l6-6 6 6"/>"#),
        "refresh" => svg!(r#"<path d="M20 12a8 8 0 1 1-2.6-5.9"/><path d="M20 4v5h-5"/>"#),
        "home" => svg!(r#"<path d="M4 10.5L12 4l8 6.5V19a1 1 0 0 1-1 1h-4.5v-6h-5v6H5a1 1 0 0 1-1-1z"/>"#),
        "search" => svg!(r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>"#),
        "replace" => svg!(r#"<path d="M4 7h11l-3-3M20 17H9l3 3"/>"#),
        "columns" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M12 4v16"/>"#),
        "panel-right" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M15 4v16"/>"#),
        "eye" => svg!(r#"<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>"#),
        "alert" => svg!(r#"<path d="M10.3 4.2L2.6 17.5A2 2 0 0 0 4.3 20.5h15.4a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0z"/><path d="M12 9.5v4M12 17h.01"/>"#),
        "download" => svg!(r#"<path d="M12 4v11M7.5 10.5L12 15l4.5-4.5"/><path d="M5 19h14"/>"#),
        "bold" => svg!(r#"<path d="M7 5h6a3.5 3.5 0 0 1 0 7H7zM7 12h7a3.5 3.5 0 0 1 0 7H7z"/>"#),
        "italic" => svg!(r#"<path d="M10 5h8M6 19h8M14 5l-4 14"/>"#),
        "strike" => svg!(r#"<path d="M4 12h16"/><path d="M16.5 7.5C16 5.9 14.3 5 12.2 5 9.5 5 7.7 6.4 7.7 8.4c0 1.3.8 2.2 2.3 2.9M8 16.5c.6 1.6 2.3 2.5 4.4 2.5 2.7 0 4.6-1.4 4.6-3.5 0-.8-.3-1.5-.9-2"/>"#),
        "highlighter" => svg!(r#"<path d="M9 11l-5 5v3h6l5-5"/><path d="M20 7.5L15.5 3 8 10.5l5.5 5.5z"/>"#),
        "heading" => svg!(r#"<path d="M6 5v14M18 5v14M6 12h12"/>"#),
        "type" => svg!(r#"<path d="M5 7V5h14v2M12 5v14M9 19h6"/>"#),
        "list-ordered" => svg!(r#"<path d="M10 6h10M10 12h10M10 18h10"/><path d="M4 5l1.5-1v5M4 9h3"/><path d="M4 14.5c.3-.9 1-1.5 1.8-1.5.9 0 1.5.6 1.5 1.3 0 1.4-3.3 2.6-3.3 4.7h3.3"/>"#),
        "quote" => svg!(r#"<path d="M5 6v12"/><path d="M10 8h9M10 12h9M10 16h6"/>"#),
        "braces" => svg!(r#"<path d="M8 4H7a2 2 0 0 0-2 2v4a2 2 0 0 1-2 2 2 2 0 0 1 2 2v4a2 2 0 0 0 2 2h1M16 4h1a2 2 0 0 1 2 2v4a2 2 0 0 0 2 2 2 2 0 0 0-2 2v4a2 2 0 0 1-2 2h-1"/>"#),
        "sigma" => svg!(r#"<path d="M18 7V4H6l6 8-6 8h12v-3"/>"#),
        "table" => svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 10h18M3 15h18M10 10v10"/>"#),
        "minus" => svg!(r#"<path d="M4 12h16"/>"#),
        "eraser" => svg!(r#"<path d="M8 20h12"/><path d="M4.6 15.4l9.8-9.8a2 2 0 0 1 2.8 0l2.2 2.2a2 2 0 0 1 0 2.8L11 19H7.6z"/><path d="M9.5 10.5l5 5"/>"#),
        "insert" => svg!(r#"<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M12 8v8M8 12h8"/>"#),
        "pen" => svg!(r#"<path d="M16.5 4.5l3 3L8 19l-4 1 1-4z"/>"#),
        "command" => svg!(r#"<path d="M9 9V6.5A2.5 2.5 0 1 0 6.5 9H9zm0 0h6m-6 0v6m6-6V6.5A2.5 2.5 0 1 1 17.5 9H15zm0 0v6m0 0h-6m6 0v2.5a2.5 2.5 0 1 0 2.5-2.5H15zm-6 0v2.5A2.5 2.5 0 1 1 6.5 15H9z"/>"#),
        "list" => svg!(r#"<path d="M9 6h11M9 12h11M9 18h11"/><circle cx="4.5" cy="6" r=".6"/><circle cx="4.5" cy="12" r=".6"/><circle cx="4.5" cy="18" r=".6"/>"#),
        "toc" => svg!(r#"<path d="M4 6h16M7 11h13M10 16h10M7 21h13"/>"#),
        "clock" => svg!(r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>"#),
        "settings" => svg!(r#"<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>"#),
        "scissors" => svg!(r#"<circle cx="6" cy="7" r="2.5"/><circle cx="6" cy="17" r="2.5"/><path d="M8.2 8.3L19 18M8.2 15.7L19 6"/>"#),
        "copy" => svg!(r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>"#),
        "paste" => svg!(r#"<rect x="6" y="4.5" width="12" height="16" rx="2"/><path d="M9.5 4.5V3.5h5v1"/><path d="M9 11h6M9 15h4"/>"#),
        "undo" => svg!(r#"<path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#),
        "redo" => svg!(r#"<path d="M15 14l5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/>"#),
        "wrap" => svg!(r#"<path d="M4 6h16M4 12h13a3 3 0 0 1 0 6h-4"/><path d="M15 16l-2 2 2 2"/><path d="M4 18h5"/>"#),
        "hash" => svg!(r#"<path d="M5 9h15M4 15h15M10 3L8 21M16 3l-2 18"/>"#),
        "save" => svg!(r#"<path d="M5 4h11l4 4v11a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"/><path d="M8 4v5h7V4M8 20v-6h8v6"/>"#),
        "zen" => svg!(r#"<path d="M4 9V5a1 1 0 0 1 1-1h4M15 4h4a1 1 0 0 1 1 1v4M20 15v4a1 1 0 0 1-1 1h-4M9 20H5a1 1 0 0 1-1-1v-4"/>"#),
        "check" => svg!(r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#),
        "square" => svg!(r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/>"#),
        "check-square" => svg!(r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/><path d="M8.5 12l2.5 2.5 4.5-5"/>"#),
        "link" => svg!(r#"<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>"#),
        "image" => svg!(r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.8"/><path d="M20.5 16l-5-5L6 19.5"/>"#),
        "sun" => svg!(r#"<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/>"#),
        "moon" => svg!(r#"<path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/>"#),
        "tail" => svg!(r#"<path d="M12 4v13M6.5 11.5L12 17l5.5-5.5"/><path d="M5 20.5h14"/>"#),
        "jump" => svg!(r#"<path d="M4 12h12M12 7l5 5-5 5"/><path d="M20 5v14"/>"#),
        "lock" => svg!(r#"<rect x="5" y="10.5" width="14" height="10" rx="2"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3"/>"#),
        "trash" => svg!(r#"<path d="M4 7h16M10 11v6M14 11v6"/><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12"/><path d="M9 7V4.5h6V7"/>"#),
        "select-all" => svg!(r#"<path d="M5 4h2M11 4h2M17 4h2M5 20h2M11 20h2M17 20h2M4 8v2M4 14v2M20 8v2M20 14v2"/><path d="M8.5 9.5h7M8.5 14.5h5"/>"#),
        "tabs-x" => svg!(r#"<rect x="3.5" y="6.5" width="13" height="13" rx="2.5"/><path d="M7.5 6.5V5.5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-2"/><path d="M7.8 10.8l4.4 4.4M12.2 10.8l-4.4 4.4"/>"#),
        "tabs-right" => svg!(r#"<rect x="3.5" y="5" width="9" height="14" rx="2"/><path d="M16 8l4 4-4 4M20 12h-4"/>"#),
        "image-copy" => svg!(r#"<rect x="8" y="8" width="12.5" height="12.5" rx="2"/><path d="M20.5 17l-4-4-6 7"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>"#),
        "outline" => svg!(r#"<path d="M4 6h3M4 12h3M4 18h3M10 6h10M13 12h7M13 18h7"/>"#),
        "bolt" => svg!(r#"<path d="M13 2.5L4.5 13.5H11l-1 8 8.5-11H12z" fill="black"/>"#),
        _ => return None,
    })
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let name = path.trim_start_matches("icons/").trim_end_matches(".svg");
        Ok(icon_svg(name).map(|s| Cow::Borrowed(s.as_bytes())))
    }
    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn icon_path(name: &'static str) -> SharedString {
    SharedString::from(format!("icons/{name}.svg"))
}

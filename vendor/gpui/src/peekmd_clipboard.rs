//! PeekMD: the clipboard formats gpui's own reader skips. gpui returns the first format it
//! knows (plain text, or a PNG), but a paste into Markdown also wants the HTML a browser or
//! word processor put next to the text, a screenshot that only exists as a bitmap, and files
//! copied in Explorer or Finder.

use std::path::PathBuf;

/// What is on the clipboard besides plain text. Empty fields mean "not there".
#[derive(Debug, Default)]
pub struct RichClipboard {
    /// The copied HTML: on Windows the whole `HTML Format` data with its header.
    pub html: Option<Vec<u8>>,
    /// Image bytes and their kind: png, jpg, gif, tiff, or dib (a Windows bitmap without a file header).
    pub image: Option<(Vec<u8>, &'static str)>,
    /// Files copied in the file manager.
    pub files: Vec<PathBuf>,
    /// The clipboard also has plain text.
    pub has_text: bool,
}

/// The clipboard holds an image or copied files (cheap: nothing is read).
#[cfg(target_os = "windows")]
pub fn has_image_or_files() -> bool {
    use windows::Win32::System::{
        DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW},
        Ole::{CF_DIB, CF_HDROP},
    };
    unsafe {
        let png = RegisterClipboardFormatW(windows::core::w!("PNG"));
        [CF_DIB.0 as u32, CF_HDROP.0 as u32, png].iter().any(|&f| IsClipboardFormatAvailable(f).is_ok())
    }
}

/// The clipboard holds an image or copied files.
#[cfg(not(target_os = "windows"))]
pub fn has_image_or_files() -> bool {
    let c = read();
    c.image.is_some() || !c.files.is_empty()
}

#[cfg(target_os = "windows")]
/// Read the formats a Markdown paste can use (each platform below).
pub fn read() -> RichClipboard {
    use windows::Win32::{
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW},
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
        },
        Foundation::HGLOBAL,
        UI::Shell::{DragQueryFileW, HDROP},
    };
    let mut out = RichClipboard::default();
    unsafe {
        // another program may hold the clipboard for a moment
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return out;
        }
        let bytes = |format: u32| -> Option<Vec<u8>> {
            IsClipboardFormatAvailable(format).ok()?;
            let h = GetClipboardData(format).ok()?;
            let g = HGLOBAL(h.0);
            let size = GlobalSize(g);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(p, size).to_vec();
            let _ = GlobalUnlock(g);
            Some(v)
        };
        out.has_text = IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok();
        let html_fmt = RegisterClipboardFormatW(windows::core::w!("HTML Format"));
        if let Some(mut data) = bytes(html_fmt) {
            while data.last() == Some(&0) {
                data.pop();
            }
            out.html = Some(data);
        }
        for (name, ext) in [(windows::core::w!("PNG"), "png"), (windows::core::w!("JFIF"), "jpg"), (windows::core::w!("GIF"), "gif")] {
            if let Some(data) = bytes(RegisterClipboardFormatW(name)) {
                out.image = Some((data, ext));
                break;
            }
        }
        if out.image.is_none() {
            // screenshots (Win+Shift+S, Print Screen) and "Copy image" in browsers: a DIB
            if let Some(dib) = bytes(CF_DIB.0 as u32) {
                out.image = Some((dib, "dib"));
            }
        }
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            if let Ok(h) = GetClipboardData(CF_HDROP.0 as u32) {
                let drop = HDROP(h.0);
                let n = DragQueryFileW(drop, u32::MAX, None);
                for i in 0..n {
                    let len = DragQueryFileW(drop, i, None) as usize;
                    let mut buf = vec![0u16; len + 1];
                    DragQueryFileW(drop, i, Some(&mut buf));
                    out.files.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
                }
            }
        }
        let _ = CloseClipboard();
    }
    out
}

#[cfg(target_os = "macos")]
/// Read the formats a Markdown paste can use (each platform below).
pub fn read() -> RichClipboard {
    use cocoa::{
        appkit::NSPasteboard,
        base::{id, nil},
        foundation::{NSArray, NSString},
    };
    use objc::{msg_send, sel, sel_impl};
    let mut out = RichClipboard::default();
    unsafe {
        let pb: id = NSPasteboard::generalPasteboard(nil);
        if pb == nil {
            return out;
        }
        let data_for = |uti: &str| -> Option<Vec<u8>> {
            let t: id = NSString::alloc(nil).init_str(uti);
            let data: id = msg_send![pb, dataForType: t];
            let _: () = msg_send![t, release];
            if data == nil {
                return None;
            }
            let len: usize = msg_send![data, length];
            let p: *const u8 = msg_send![data, bytes];
            if p.is_null() || len == 0 {
                return None;
            }
            Some(std::slice::from_raw_parts(p, len).to_vec())
        };
        out.has_text = data_for("public.utf8-plain-text").is_some();
        out.html = data_for("public.html");
        for (uti, ext) in [("public.png", "png"), ("public.jpeg", "jpg"), ("com.compuserve.gif", "gif"), ("public.tiff", "tiff")] {
            if let Some(d) = data_for(uti) {
                out.image = Some((d, ext));
                break;
            }
        }
        // files copied in Finder: one file URL per pasteboard item
        let items: id = msg_send![pb, pasteboardItems];
        if items != nil {
            let t: id = NSString::alloc(nil).init_str("public.file-url");
            for i in 0..NSArray::count(items) {
                let item = NSArray::objectAtIndex(items, i);
                let s: id = msg_send![item, stringForType: t];
                if s != nil {
                    let c = std::ffi::CStr::from_ptr(NSString::UTF8String(s)).to_string_lossy().into_owned();
                    if let Some(p) = c.strip_prefix("file://") {
                        let p = p.trim_start_matches("localhost");
                        out.files.push(PathBuf::from(percent_decode(p)));
                    }
                }
            }
            let _: () = msg_send![t, release];
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
/// Read the formats a Markdown paste can use (each platform below).
pub fn read() -> RichClipboard {
    RichClipboard::default()
}

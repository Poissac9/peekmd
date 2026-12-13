//! macOS integration: the menu bar, and files opened from Finder ("Open With", a double-click
//! on a .md file, a drop on the Dock icon). macOS sends those as file URLs to the running app
//! instead of as command-line arguments. Nothing here runs on other platforms.

use gpui::{App, Menu, MenuItem, OsAction, SystemMenuType};
use std::path::PathBuf;

use crate::editor::{Copy, Cut, Paste, PastePlain, Redo, SelectAll, Undo};
use crate::workspace::*;

/// `file:///Users/me/notes.md` → `/Users/me/notes.md`; other schemes are ignored.
pub fn paths_from_urls(urls: &[String]) -> Vec<PathBuf> {
    urls.iter()
        .filter_map(|u| u.strip_prefix("file://"))
        .map(|p| PathBuf::from(percent_decode(p)))
        .collect()
}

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

pub fn set_menus(cx: &mut App) {
    cx.set_menus(vec![
        Menu {
            name: "PeekMD".into(),
            items: vec![
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::action("Quick Setup", QuickSetup),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Quit PeekMD", Quit),
            ],
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Tab", NewTab),
                MenuItem::action("New Window", NewWindow),
                MenuItem::separator(),
                MenuItem::action("Open…", OpenFile),
                MenuItem::action("Open from URL or X Post…", OpenUrl),
                MenuItem::separator(),
                MenuItem::action("Save", Save),
                MenuItem::action("Save As…", SaveAs),
                MenuItem::action("Rename…", RenameFile),
                MenuItem::action("Reload from Disk", ReloadFromDisk),
                MenuItem::action("Reveal in Finder", RevealInExplorer),
                MenuItem::action("Copy Path", CopyPath),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseTab),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::action("Paste and Match Style", PastePlain),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action("Find", Find),
                MenuItem::action("Find and Replace", FindReplace),
                MenuItem::action("Go to Line…", GotoLine),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Viewer", ShowPreview),
                MenuItem::action("Editor", ShowEditor),
                MenuItem::action("Split", ShowSplit),
                MenuItem::separator(),
                MenuItem::action("Command Palette", CommandPalette),
                MenuItem::action("Toggle Sidebar", ToggleSidebar),
                MenuItem::action("Word Wrap", ToggleWrap),
                MenuItem::action("Line Numbers", ToggleLineNumbers),
                MenuItem::action("Switch Theme", ToggleTheme),
                MenuItem::action("Zen Mode", ToggleZen),
                MenuItem::separator(),
                MenuItem::action("Zoom In", ZoomIn),
                MenuItem::action("Zoom Out", ZoomOut),
                MenuItem::action("Actual Size", ZoomReset),
            ],
        },
        Menu { name: "Window".into(), items: vec![MenuItem::action("Next Tab", NextTab), MenuItem::action("Previous Tab", PrevTab)] },
    ]);
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_urls_become_paths() {
        let p = super::paths_from_urls(&["file:///Users/a/My%20Notes.md".into(), "https://x.com".into()]);
        assert_eq!(p, vec![std::path::PathBuf::from("/Users/a/My Notes.md")]);
    }
}

//! Per-user shell integration (HKCU only, no admin rights, fully reversible):
//!
//! * `PeekMD.Document` ProgID with an open command,
//! * `Applications\peekmd.exe` with `SupportedTypes`, so PeekMD shows up under "Open with",
//! * `OpenWithProgids` entries for each text extension,
//! * Default-apps capabilities (`RegisteredApplications`), so Windows' Default apps page lists
//!   PeekMD and the user can pick it there,
//! * optionally an "Open with PeekMD" entry on every file's context menu,
//! * optionally a `Run` entry that starts PeekMD in the background at sign-in.
//!
//! Windows 10/11 do not let programs make themselves the *default* app (the UserChoice hash is
//! protected); the user picks PeekMD on the Default apps page or in "Open with → Always".

pub const EXTENSIONS: &[&str] = &[
    "md", "markdown", "mdown", "mkd", "mdx", "txt", "text", "log", "json", "jsonc", "toml", "yaml", "yml", "csv", "tsv",
    "ini", "cfg", "conf", "xml", "rs", "py", "js", "mjs", "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "go", "java",
    "kt", "swift", "sh", "ps1", "bat", "cmd", "css", "scss", "html", "htm", "sql", "lua", "rb", "php", "diff", "patch",
    "env", "gitignore", "editorconfig", "properties",
];

const PROGID: &str = "PeekMD.Document";
const CONTEXT_KEY: &str = r"Software\Classes\*\shell\PeekMD";
const CAPS_KEY: &str = r"Software\PeekMD\Capabilities";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Full registration used by `peekmd --register`: app + Explorer context menu.
#[cfg(windows)]
pub fn register(exe: &std::path::Path) -> Result<(), String> {
    register_app(exe)?;
    set_context_menu(exe, true)
}

/// ProgID, "Open with" entries and Default-apps capabilities. Never changes the user's
/// current default apps.
#[cfg(windows)]
pub fn register_app(exe: &std::path::Path) -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let exe = exe.to_string_lossy();
    let cmd = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");

    CURRENT_USER.create(format!(r"Software\Classes\{PROGID}")).map_err(err)?.set_string("", "PeekMD Document").map_err(err)?;
    CURRENT_USER.create(format!(r"Software\Classes\{PROGID}\DefaultIcon")).map_err(err)?.set_string("", &icon).map_err(err)?;
    CURRENT_USER.create(format!(r"Software\Classes\{PROGID}\shell\open\command")).map_err(err)?.set_string("", &cmd).map_err(err)?;

    let app = CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe").map_err(err)?;
    app.set_string("FriendlyAppName", "PeekMD").map_err(err)?;
    CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe\DefaultIcon").map_err(err)?.set_string("", &icon).map_err(err)?;
    CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe\shell\open\command").map_err(err)?.set_string("", &cmd).map_err(err)?;
    let st = CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe\SupportedTypes").map_err(err)?;
    for ext in EXTENSIONS {
        st.set_string(format!(".{ext}"), "").map_err(err)?;
        CURRENT_USER.create(format!(r"Software\Classes\.{ext}\OpenWithProgids")).map_err(err)?.set_string(PROGID, "").map_err(err)?;
    }

    let caps = CURRENT_USER.create(CAPS_KEY).map_err(err)?;
    caps.set_string("ApplicationName", "PeekMD").map_err(err)?;
    caps.set_string("ApplicationDescription", "Fast Markdown and text viewer and editor").map_err(err)?;
    caps.set_string("ApplicationIcon", &icon).map_err(err)?;
    let fa = CURRENT_USER.create(format!(r"{CAPS_KEY}\FileAssociations")).map_err(err)?;
    for ext in EXTENSIONS {
        fa.set_string(format!(".{ext}"), PROGID).map_err(err)?;
    }
    CURRENT_USER.create(r"Software\RegisteredApplications").map_err(err)?.set_string("PeekMD", CAPS_KEY).map_err(err)?;

    notify_assoc_changed();
    Ok(())
}

#[cfg(windows)]
pub fn is_app_registered() -> bool {
    windows_registry::CURRENT_USER.open(r"Software\RegisteredApplications").and_then(|k| k.get_string("PeekMD")).is_ok()
}

/// "Open with PeekMD" on every file's right-click menu.
#[cfg(windows)]
pub fn set_context_menu(exe: &std::path::Path, on: bool) -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    if !on {
        let _ = CURRENT_USER.remove_tree(CONTEXT_KEY);
        return Ok(());
    }
    let exe = exe.to_string_lossy();
    let ctx = CURRENT_USER.create(CONTEXT_KEY).map_err(err)?;
    ctx.set_string("", "Open with PeekMD").map_err(err)?;
    ctx.set_string("Icon", &format!("\"{exe}\",0")).map_err(err)?;
    CURRENT_USER.create(format!(r"{CONTEXT_KEY}\command")).map_err(err)?.set_string("", &format!("\"{exe}\" \"%1\"")).map_err(err)?;
    Ok(())
}

#[cfg(windows)]
pub fn context_menu_enabled() -> bool {
    windows_registry::CURRENT_USER.open(format!(r"{CONTEXT_KEY}\command")).is_ok()
}

/// Start in the background (no window) when the user signs in.
#[cfg(windows)]
pub fn set_run_at_login(exe: &std::path::Path, on: bool) -> Result<(), String> {
    let k = windows_registry::CURRENT_USER.create(RUN_KEY).map_err(err)?;
    if on {
        k.set_string("PeekMD", &format!("\"{}\" --background", exe.to_string_lossy())).map_err(err)
    } else {
        let _ = k.remove_value("PeekMD");
        Ok(())
    }
}

#[cfg(windows)]
pub fn run_at_login() -> bool {
    windows_registry::CURRENT_USER.open(RUN_KEY).and_then(|k| k.get_string("PeekMD")).is_ok()
}

/// True when the user picked PeekMD as the default app for `.ext` (read-only).
#[cfg(windows)]
pub fn is_default_for(ext: &str) -> bool {
    windows_registry::CURRENT_USER
        .open(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{ext}\UserChoice"))
        .and_then(|k| k.get_string("ProgId"))
        .map(|p| p == PROGID || p.eq_ignore_ascii_case(r"Applications\peekmd.exe"))
        .unwrap_or(false)
}

/// Open Windows' Default apps page for PeekMD, where the user chooses the file types.
#[cfg(windows)]
pub fn open_default_apps_page() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::HSTRING;
    let uri = HSTRING::from("ms-settings:defaultapps?registeredAppUser=PeekMD");
    unsafe { ShellExecuteW(None, &HSTRING::from("open"), &uri, None, None, SW_SHOWNORMAL) };
}

#[cfg(windows)]
pub fn unregister() -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let _ = CURRENT_USER.remove_tree(format!(r"Software\Classes\{PROGID}"));
    let _ = CURRENT_USER.remove_tree(r"Software\Classes\Applications\peekmd.exe");
    let _ = CURRENT_USER.remove_tree(CONTEXT_KEY);
    let _ = CURRENT_USER.remove_tree(r"Software\PeekMD");
    if let Ok(k) = CURRENT_USER.options().read().write().open(r"Software\RegisteredApplications") {
        let _ = k.remove_value("PeekMD");
    }
    if let Ok(k) = CURRENT_USER.options().read().write().open(RUN_KEY) {
        let _ = k.remove_value("PeekMD");
    }
    for ext in EXTENSIONS {
        if let Ok(k) = CURRENT_USER.options().read().write().open(format!(r"Software\Classes\.{ext}\OpenWithProgids")) {
            let _ = k.remove_value(PROGID);
        }
    }
    notify_assoc_changed();
    Ok(())
}

#[cfg(windows)]
fn notify_assoc_changed() {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(not(windows))]
mod stubs {
    use std::path::Path;
    pub fn register(_: &Path) -> Result<(), String> {
        Err("only supported on Windows".into())
    }
    pub fn register_app(_: &Path) -> Result<(), String> {
        Err("only supported on Windows".into())
    }
    pub fn unregister() -> Result<(), String> {
        Err("only supported on Windows".into())
    }
    pub fn is_app_registered() -> bool {
        false
    }
    pub fn set_context_menu(_: &Path, _: bool) -> Result<(), String> {
        Err("only supported on Windows".into())
    }
    pub fn context_menu_enabled() -> bool {
        false
    }
    pub fn set_run_at_login(_: &Path, _: bool) -> Result<(), String> {
        Err("only supported on Windows".into())
    }
    pub fn run_at_login() -> bool {
        false
    }
    pub fn is_default_for(_: &str) -> bool {
        false
    }
    pub fn open_default_apps_page() {}
}
#[cfg(not(windows))]
pub use stubs::*;

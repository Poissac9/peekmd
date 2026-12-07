//! Per-user shell integration (HKCU only, no admin rights, fully reversible):
//!
//! * `PeekMD.Document` ProgID with an open command,
//! * `Applications\peekmd.exe` with `SupportedTypes`, so PeekMD shows up under "Open with",
//! * `OpenWithProgids` entries for each text extension,
//! * an "Open with PeekMD" entry on every file's context menu.
//!
//! Windows 10/11 do not let programs make themselves the *default* app (the UserChoice hash is
//! protected); the user picks PeekMD once in "Open with → Always".

pub const EXTENSIONS: &[&str] = &[
    "md", "markdown", "mdown", "mkd", "mdx", "txt", "text", "log", "json", "jsonc", "toml", "yaml", "yml", "csv", "tsv",
    "ini", "cfg", "conf", "xml", "rs", "py", "js", "mjs", "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "go", "java",
    "kt", "swift", "sh", "ps1", "bat", "cmd", "css", "scss", "html", "htm", "sql", "lua", "rb", "php", "diff", "patch",
    "env", "gitignore", "editorconfig", "properties",
];

const PROGID: &str = "PeekMD.Document";

#[cfg(windows)]
pub fn register(exe: &std::path::Path) -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let exe = exe.to_string_lossy();
    let cmd = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    let e = |r: windows_registry::Result<()>| r.map_err(|e| e.to_string());

    let k = CURRENT_USER.create(format!(r"Software\Classes\{PROGID}")).map_err(|e| e.to_string())?;
    e(k.set_string("", "PeekMD Document"))?;
    e(CURRENT_USER.create(format!(r"Software\Classes\{PROGID}\DefaultIcon")).map_err(|e| e.to_string())?.set_string("", &icon))?;
    e(CURRENT_USER.create(format!(r"Software\Classes\{PROGID}\shell\open\command")).map_err(|e| e.to_string())?.set_string("", &cmd))?;

    let app = CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe").map_err(|e| e.to_string())?;
    e(app.set_string("FriendlyAppName", "PeekMD"))?;
    e(CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe\shell\open\command").map_err(|e| e.to_string())?.set_string("", &cmd))?;
    let st = CURRENT_USER.create(r"Software\Classes\Applications\peekmd.exe\SupportedTypes").map_err(|e| e.to_string())?;
    for ext in EXTENSIONS {
        e(st.set_string(format!(".{ext}"), ""))?;
        let k = CURRENT_USER.create(format!(r"Software\Classes\.{ext}\OpenWithProgids")).map_err(|e| e.to_string())?;
        e(k.set_string(PROGID, ""))?;
    }

    let ctx = CURRENT_USER.create(r"Software\Classes\*\shell\PeekMD").map_err(|e| e.to_string())?;
    e(ctx.set_string("", "Open with PeekMD"))?;
    e(ctx.set_string("Icon", &icon))?;
    e(CURRENT_USER.create(r"Software\Classes\*\shell\PeekMD\command").map_err(|e| e.to_string())?.set_string("", &cmd))?;

    notify_assoc_changed();
    Ok(())
}

#[cfg(windows)]
pub fn unregister() -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let _ = CURRENT_USER.remove_tree(format!(r"Software\Classes\{PROGID}"));
    let _ = CURRENT_USER.remove_tree(r"Software\Classes\Applications\peekmd.exe");
    let _ = CURRENT_USER.remove_tree(r"Software\Classes\*\shell\PeekMD");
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
pub fn register(_exe: &std::path::Path) -> Result<(), String> {
    Err("only supported on Windows".into())
}
#[cfg(not(windows))]
pub fn unregister() -> Result<(), String> {
    Err("only supported on Windows".into())
}

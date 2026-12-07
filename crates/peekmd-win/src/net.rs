//! The one network call PeekMD makes: fetching an image that an open Markdown file links to
//! (`![alt](https://...)`). It uses Windows' own URL Moniker download, so proxies, TLS and
//! the system's certificate store behave as in Explorer, and adds no HTTP stack to the exe.
//! Nothing else is sent anywhere; turn it off with `remote_images = false`.

/// Blocking download of `url` to `dest` (written to a temporary name, then renamed).
#[cfg(windows)]
pub fn download(url: &str, dest: &std::path::Path) -> Result<(), String> {
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    use windows::core::HSTRING;
    let tmp = dest.with_extension("part");
    let _ = std::fs::remove_file(&tmp);
    unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(tmp.as_os_str()), 0, None) }.map_err(|e| e.message())?;
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn download(_: &str, _: &std::path::Path) -> Result<(), String> {
    Err("only supported on Windows".into())
}

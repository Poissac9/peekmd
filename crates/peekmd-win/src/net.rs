//! The one network call PeekMD makes: fetching an image that an open Markdown file links to
//! (`![alt](https://...)`), the update check and Open from URL. On Windows it uses the URL
//! Moniker download, so proxies, TLS and the certificate store behave as in Explorer; on macOS
//! the system curl. Neither adds an HTTP stack to the binary.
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

/// macOS and Linux: the system `curl` (always present on macOS), so the binary still carries
/// no HTTP or TLS stack of its own.
#[cfg(not(windows))]
pub fn download(url: &str, dest: &std::path::Path) -> Result<(), String> {
    let tmp = dest.with_extension("part");
    let _ = std::fs::remove_file(&tmp);
    let out = std::process::Command::new("curl")
        .args(["-fsSL", "--proto", "=https,http,file", "--max-time", "120", "-o"])
        .arg(&tmp)
        .arg(url)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

//! GitHub release check for auto-update: reads the `releases/latest` API answer, compares
//! versions, and finds the Windows executable among the release assets.

use serde_json::Value;

/// A release newer than the running build.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// "1.2.0" (tag without the leading v)
    pub version: String,
    /// Release notes contain `<!-- peekmd: important -->`: the update toast asks for a restart now.
    pub important: bool,
    /// Download address of the executable asset.
    pub asset_url: String,
    pub page_url: String,
}

/// Marker a release author puts in the notes to flag fixes everyone should get at once.
pub const IMPORTANT_MARKER: &str = "<!-- peekmd: important -->";

/// Parse a `releases/latest` answer. `asset` is the executable's file name ("peekmd.exe").
/// Drafts and pre-releases are ignored.
pub fn parse_latest(json: &str, asset: &str) -> Result<Release, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("Unexpected answer from GitHub: {e}"))?;
    if let Some(m) = v.get("message").and_then(Value::as_str) {
        return Err(format!("GitHub: {m}"));
    }
    if v.get("draft").and_then(Value::as_bool) == Some(true) || v.get("prerelease").and_then(Value::as_bool) == Some(true) {
        return Err("No published release yet".into());
    }
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or("The release has no tag")?;
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let notes = v.get("body").and_then(Value::as_str).unwrap_or("");
    let asset_url = v
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|a| a.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(asset)))
        .and_then(|a| a.get("browser_download_url").and_then(Value::as_str))
        .ok_or_else(|| format!("Release {tag} has no {asset}"))?
        .to_string();
    let page_url = v.get("html_url").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(Release { version, important: notes.contains(IMPORTANT_MARKER), asset_url, page_url })
}

fn parts(v: &str) -> Vec<u64> {
    // "1.2.3-beta" compares as 1.2.3
    v.trim_start_matches(['v', 'V']).split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Whether `candidate` is a later version than `current` ("1.10.0" > "1.9.3").
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("1.10.0", "1.9.3"));
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("1.0.1", "1.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("1.0.0-beta", "1.0.0"));
    }

    #[test]
    fn latest() {
        let j = r#"{"tag_name":"v0.3.0","html_url":"https://github.com/o/peekmd/releases/tag/v0.3.0",
            "draft":false,"prerelease":false,"body":"Fixes a crash.\n<!-- peekmd: important -->",
            "assets":[{"name":"PeekMD-Setup.zip","browser_download_url":"https://x/zip"},
                      {"name":"peekmd.exe","browser_download_url":"https://x/exe"}]}"#;
        let r = parse_latest(j, "peekmd.exe").unwrap();
        assert_eq!(r.version, "0.3.0");
        assert!(r.important);
        assert_eq!(r.asset_url, "https://x/exe");
        let calm = j.replace("<!-- peekmd: important -->", "");
        assert!(!parse_latest(&calm, "peekmd.exe").unwrap().important);
        assert!(parse_latest(j, "other.exe").is_err());
        assert!(parse_latest(r#"{"message":"Not Found"}"#, "peekmd.exe").unwrap_err().contains("Not Found"));
    }
}

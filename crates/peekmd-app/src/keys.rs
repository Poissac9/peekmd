//! Keyboard shortcuts across platforms. Bindings and hints are written once in Windows form
//! ("ctrl-shift-s", "Ctrl+Shift+S"); on macOS `k` maps them to the Mac convention (Cmd for
//! commands, Option for words, Cmd+arrows for line and document ends) and `hint` draws them
//! with ⌃⌥⇧⌘ symbols. Elsewhere both return their input unchanged.

/// A binding string for this platform.
pub fn k(key: &str) -> String {
    if !cfg!(target_os = "macos") {
        return key.to_string();
    }
    let mapped = match key {
        // Word and document movement keep the platform's own keys.
        "ctrl-left" => "alt-left",
        "ctrl-right" => "alt-right",
        "ctrl-shift-left" => "alt-shift-left",
        "ctrl-shift-right" => "alt-shift-right",
        "ctrl-backspace" => "alt-backspace",
        "ctrl-delete" => "alt-delete",
        "ctrl-home" => "cmd-up",
        "ctrl-end" => "cmd-down",
        "ctrl-shift-home" => "cmd-shift-up",
        "ctrl-shift-end" => "cmd-shift-down",
        // Tab switching stays on Control, as in Safari and Finder.
        "ctrl-tab" | "ctrl-shift-tab" | "ctrl-pageup" | "ctrl-pagedown" | "ctrl-insert" | "ctrl-f4" => key,
        // Cmd+H hides the app and Cmd+` cycles windows on macOS.
        "ctrl-h" => "cmd-alt-f",
        "ctrl-`" => "ctrl-`",
        _ => return key.replacen("ctrl-", "cmd-", 1),
    };
    mapped.to_string()
}

/// A shortcut as shown in menus and tooltips: "Ctrl+Shift+S" on Windows, "⇧⌘S" on macOS.
/// Accepts either the hint form ("Ctrl+Shift+S") or the binding form ("ctrl-shift-s").
pub fn hint(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let binding = if text.contains('+') && text.len() > 1 {
        text.split('+').map(|p| if p.is_empty() { "+".to_string() } else { p.to_lowercase() }).collect::<Vec<_>>().join("-")
    } else {
        text.to_lowercase()
    };
    let binding = k(&binding);
    let parts: Vec<&str> = split_binding(&binding);
    if cfg!(target_os = "macos") {
        let mut mods = String::new();
        let mut key = String::new();
        for p in ["ctrl", "alt", "shift", "cmd"] {
            if parts.contains(&p) {
                mods.push_str(match p { "ctrl" => "⌃", "alt" => "⌥", "shift" => "⇧", _ => "⌘" });
            }
        }
        if let Some(last) = parts.last() {
            key = key_name(last, true);
        }
        mods + &key
    } else {
        parts
            .iter()
            .map(|p| match *p {
                "ctrl" => "Ctrl".to_string(),
                "shift" => "Shift".to_string(),
                "alt" => "Alt".to_string(),
                "cmd" => "Cmd".to_string(),
                k => key_name(k, false),
            })
            .collect::<Vec<_>>()
            .join("+")
    }
}

/// "ctrl--" → ["ctrl", "-"]; "ctrl-shift-s" → ["ctrl", "shift", "s"].
fn split_binding(b: &str) -> Vec<&str> {
    if let Some(stripped) = b.strip_suffix("--") {
        let mut v: Vec<&str> = stripped.split('-').filter(|p| !p.is_empty()).collect();
        v.push("-");
        return v;
    }
    b.split('-').filter(|p| !p.is_empty()).collect()
}

fn key_name(k: &str, mac: bool) -> String {
    match (k, mac) {
        ("minus", _) => "-".into(),
        ("up", true) => "↑".into(),
        ("down", true) => "↓".into(),
        ("left", true) => "←".into(),
        ("right", true) => "→".into(),
        ("backspace", true) => "⌫".into(),
        ("enter", true) => "↩".into(),
        ("tab", true) => "⇥".into(),
        (k, _) if k.chars().count() == 1 => k.to_uppercase(),
        (k, _) => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_form_is_unchanged() {
        if cfg!(target_os = "macos") {
            return;
        }
        assert_eq!(k("ctrl-shift-s"), "ctrl-shift-s");
        assert_eq!(hint("Ctrl+Shift+S"), "Ctrl+Shift+S");
        assert_eq!(hint("ctrl-alt-minus"), "Ctrl+Alt+-");
        assert_eq!(hint("Ctrl+-"), "Ctrl+-");
        assert_eq!(hint("Ctrl+="), "Ctrl+=");
        assert_eq!(hint("ctrl-\\"), "Ctrl+\\");
        assert_eq!(hint("F11"), "F11");
    }
}

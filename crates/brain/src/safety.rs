//! Safety rules, enforced in Rust and never by the model.
//!
//! * Each tool has a fixed risk tier.
//! * File actions are limited to the user's home folder; system and app-data folders are blocked.

use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    Safe,
    Confirm,
    NotOffered,
}

/// The risk tier of a tool. Unknown tools are not offered.
pub fn risk_of(tool: &str) -> Risk {
    match tool {
        "find_file" | "open_file" | "reveal_file" | "open_app" | "open_url" | "summarize_file" | "set_timer" | "remind" | "look_at_screen" | "ask_user" => Risk::Safe,
        "create_folder" | "move_files" | "rename_file" => Risk::Confirm,
        // the phone: launching, media keys and reading the screen are safe; anything that
        // taps, types or copies files asks first
        "phone_status" | "phone_open_app" | "phone_open_url" | "phone_key" | "phone_scroll" | "phone_screenshot" | "phone_look" | "phone_dial" | "phone_sms_draft" => Risk::Safe,
        "phone_tap" | "phone_type" | "phone_send_file" | "phone_get_photos" => Risk::Confirm,
        // never: raw shell, deleting, installing, calling or sending on the user's behalf
        _ => Risk::NotOffered,
    }
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Folders inside home that are still off limits.
const BLOCKED_IN_HOME: &[&str] = &["appdata", "ntuser.dat", ".ssh", ".gnupg", "library"];

/// Remove the `\\?\` prefix Windows canonicalisation adds.
pub fn display(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve the nearest existing ancestor canonically, then re-append the rest.
fn canonical_ish(p: &Path) -> PathBuf {
    let p = lexical_normalize(p);
    let mut existing = p.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match (existing.file_name().map(|n| n.to_owned()), existing.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                existing = parent.to_path_buf();
            }
            _ => return p,
        }
    }
    let mut base = std::fs::canonicalize(&existing).unwrap_or(existing);
    for r in rest.into_iter().rev() {
        base.push(r);
    }
    base
}

/// Check that a path is inside the home folder and not in a blocked folder.
/// Returns the normalised path on success.
pub fn check_path(p: &Path, home: &Path) -> Result<PathBuf, String> {
    let home_c = canonical_ish(home);
    let pc = canonical_ish(p);
    let rel = pc.strip_prefix(&home_c).map_err(|_| format!("{} is outside your home folder, so I can't touch it", display(&pc)))?;
    if rel.as_os_str().is_empty() {
        return Err("I won't change your whole home folder".into());
    }
    if let Some(first) = rel.components().next() {
        let f = first.as_os_str().to_string_lossy().to_lowercase();
        if BLOCKED_IN_HOME.contains(&f.as_str()) {
            return Err(format!("{} is a system folder, so it's blocked", display(&pc)));
        }
    }
    Ok(pc)
}

/// Turn what the model or user wrote ("~/Desktop/x", "Downloads", "C:\\...") into a path.
pub fn resolve_user_path(s: &str, home: &Path) -> PathBuf {
    let s = s.trim().trim_matches('"');
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        return home.join(rest);
    }
    if s == "~" {
        return home.to_path_buf();
    }
    let p = Path::new(s);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    // "Desktop/Screenshots" or just "Downloads"
    let mut comps = s.splitn(2, ['/', '\\']);
    let first = comps.next().unwrap_or("");
    let rest = comps.next();
    let known = match first.to_lowercase().as_str() {
        "desktop" => dirs::desktop_dir(),
        "documents" | "docs" => dirs::document_dir(),
        "downloads" => dirs::download_dir(),
        "pictures" | "photos" => dirs::picture_dir(),
        "music" => dirs::audio_dir(),
        "videos" => dirs::video_dir(),
        _ => None,
    };
    match (known, rest) {
        (Some(k), Some(r)) => k.join(r),
        (Some(k), None) => k,
        _ => home.join(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_are_fixed() {
        assert_eq!(risk_of("find_file"), Risk::Safe);
        assert_eq!(risk_of("move_files"), Risk::Confirm);
        assert_eq!(risk_of("delete_file"), Risk::NotOffered);
        assert_eq!(risk_of("run_shell"), Risk::NotOffered);
        assert_eq!(risk_of("phone_shell"), Risk::NotOffered);
        assert_eq!(risk_of("phone_open_app"), Risk::Safe);
        assert_eq!(risk_of("phone_type"), Risk::Confirm);
    }

    #[test]
    fn home_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        std::fs::create_dir_all(home.join("AppData/Roaming")).unwrap();
        assert!(check_path(&home.join("Documents/new.txt"), home).is_ok());
        assert!(check_path(&home.join("Documents/a/b/c.txt"), home).is_ok());
        assert!(check_path(&home.join("AppData/Roaming/x"), home).is_err());
        assert!(check_path(&home.join("Documents/../../escape.txt"), home).is_err());
        assert!(check_path(Path::new(r"C:\Windows\System32\drivers"), home).is_err());
        assert!(check_path(home, home).is_err());
    }

    #[test]
    fn resolves_aliases() {
        let home = Path::new(r"C:\Users\test");
        assert_eq!(resolve_user_path("~/notes.txt", home), home.join("notes.txt"));
        assert_eq!(resolve_user_path("stuff/x", home), home.join("stuff/x"));
        assert!(resolve_user_path("Downloads", home).ends_with("Downloads"));
    }
}

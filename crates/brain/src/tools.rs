//! Tool definitions sent to the model, and the file operations behind the confirm-tier tools.
//! Risk tiers live in [`crate::safety`]; nothing here trusts the model's arguments.

use crate::safety::{check_path, display};
use crate::store::{UndoBatch, UndoOp};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MAX_MOVE: usize = 200;

fn func(name: &str, description: &str, params: Value) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": description, "parameters": params } })
}

/// Every tool, phone tools included (for tests and the eval set).
pub fn definitions() -> Value {
    definitions_for(true)
}

/// The v1 tool list. delete_file is deliberately not offered, and there is no shell tool.
/// Phone tools are only sent when a phone has been paired, to keep prompts short.
pub fn definitions_for(phone: bool) -> Value {
    let mut v = json!([
        func("find_file", "Search the user's files and folders by name (fuzzy). The cat walks to the file, grabs it and brings it back, then reveals it in Explorer (or opens it).", json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Words from the file name, e.g. 'resume' or 'tax 2025'"},
                "kind": {"type": "string", "enum": ["pdf", "document", "spreadsheet", "slides", "image", "screenshot", "video", "audio", "archive", "code", "folder"]},
                "modified_within": {"type": "string", "description": "e.g. 'today', '7d', '2 weeks', 'month'"},
                "then": {"type": "string", "enum": ["reveal", "open", "none"], "description": "What to do with the best match. Default reveal."}
            },
            "required": ["query"]
        })),
        func("open_file", "Open a file with its default app.", json!({
            "type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]
        })),
        func("reveal_file", "Show a file selected in Explorer.", json!({
            "type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]
        })),
        func("open_app", "Launch an installed app by name, e.g. 'Spotify', 'Chrome', 'VS Code'.", json!({
            "type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]
        })),
        func("open_url", "Open a web page in the default browser. Use a full https URL.", json!({
            "type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]
        })),
        func("summarize_file", "Read a PDF, DOCX or text file (first 20 pages) so you can summarise or answer questions about it. Sends the file's text to the model.", json!({
            "type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]
        })),
        func("set_timer", "Set a timer or reminder. The cat sets an hourglass and meows when it's done.", json!({
            "type": "object",
            "properties": {"minutes": {"type": "number"}, "message": {"type": "string"}},
            "required": ["minutes"]
        })),
        func("look_at_screen", "Look at the user's screen (a screenshot goes to a vision model) to find something visible, like a button, window, icon or text, and walk the cat right up to it. Can also answer a question about what is on screen.", json!({
            "type": "object",
            "properties": {
                "target": {"type": "string", "description": "What to find, described visually, e.g. 'the Spotify play button', 'the close X of the Chrome window'"},
                "question": {"type": "string", "description": "A question about the screen, e.g. 'what song is playing?'"},
                "then": {"type": "string", "enum": ["go", "none"], "description": "go: the cat walks to the target (default). none: just report where it is."}
            }
        })),
        func("create_folder", "Create a folder. Needs the user's confirmation.", json!({
            "type": "object",
            "properties": {"parent": {"type": "string", "description": "e.g. 'Desktop', 'Documents/Projects' or a full path"}, "name": {"type": "string"}},
            "required": ["parent", "name"]
        })),
        func("move_files", "Move files into a folder (created if missing). Paths may end in a wildcard like 'Desktop/Screenshot*.png'. Needs confirmation; undoable.", json!({
            "type": "object",
            "properties": {"paths": {"type": "array", "items": {"type": "string"}}, "dest": {"type": "string"}},
            "required": ["paths", "dest"]
        })),
        func("rename_file", "Rename a file or folder. Needs confirmation; undoable.", json!({
            "type": "object",
            "properties": {"path": {"type": "string"}, "new_name": {"type": "string"}},
            "required": ["path", "new_name"]
        })),
        func("ask_user", "Ask the user ONE short clarifying question when the request is ambiguous (e.g. two files match). Returns their answer. Use at most once per request.", json!({
            "type": "object",
            "properties": {
                "question": {"type": "string"},
                "options": {"type": "array", "items": {"type": "string"}, "description": "Up to 4 short choices, if there are obvious ones"}
            },
            "required": ["question"]
        })),
    ]);
    if phone {
        let arr = v.as_array_mut().unwrap();
        arr.extend(phone_definitions().as_array().unwrap().iter().cloned());
    }
    v
}

/// Tools for the user's Android phone (over ADB wireless debugging). Use these whenever the
/// user says "on my phone" / "phone".
pub fn phone_definitions() -> Value {
    json!([
        func("phone_status", "Check the user's Android phone: connected or not, model, battery level and charging.", json!({"type": "object", "properties": {}})),
        func("phone_open_app", "Open an app on the user's phone, e.g. 'WhatsApp', 'Spotify', 'camera', 'settings'.", json!({
            "type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]
        })),
        func("phone_open_url", "Open a web page (https URL) on the phone's browser.", json!({
            "type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]
        })),
        func("phone_key", "Press a button on the phone: media control, volume, navigation, lock/wake, or pull down notifications.", json!({
            "type": "object",
            "properties": {
                "key": {"type": "string", "enum": crate::phone::KEY_NAMES},
                "times": {"type": "integer", "description": "How many presses (1-10), e.g. volume steps. Default 1."}
            },
            "required": ["key"]
        })),
        func("phone_scroll", "Scroll the phone screen.", json!({
            "type": "object", "properties": {"direction": {"type": "string", "enum": ["up", "down", "left", "right"]}}, "required": ["direction"]
        })),
        func("phone_screenshot", "Take a screenshot of the phone and save it on this PC (Pictures/Phone), then show it.", json!({"type": "object", "properties": {}})),
        func("phone_look", "Look at the phone's screen (a screenshot goes to the vision model) and answer a question about it, e.g. 'what's playing?', 'any new messages?'.", json!({
            "type": "object", "properties": {"question": {"type": "string"}}, "required": ["question"]
        })),
        func("phone_tap", "Tap something visible on the phone screen, described in words (found with the vision model). Asks the user first.", json!({
            "type": "object", "properties": {"target": {"type": "string", "description": "e.g. 'the Search bar', 'the blue Send button'"}}, "required": ["target"]
        })),
        func("phone_type", "Type text into whatever field is focused on the phone (plain ASCII). Asks the user first.", json!({
            "type": "object",
            "properties": {"text": {"type": "string"}, "submit": {"type": "boolean", "description": "Press Enter afterwards"}},
            "required": ["text"]
        })),
        func("phone_dial", "Open the phone's dialer with a number filled in (the user presses call).", json!({
            "type": "object", "properties": {"number": {"type": "string"}}, "required": ["number"]
        })),
        func("phone_sms_draft", "Open a text message draft on the phone (the user presses send).", json!({
            "type": "object", "properties": {"number": {"type": "string"}, "text": {"type": "string"}}, "required": ["number", "text"]
        })),
        func("phone_send_file", "Copy a file from this PC to the phone's Download folder. Asks first.", json!({
            "type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]
        })),
        func("phone_get_photos", "Copy the newest photos/videos from the phone's camera to this PC (Pictures/Phone). Asks first; undoable.", json!({
            "type": "object", "properties": {"count": {"type": "integer", "description": "1-30, default 5"}}
        })),
    ])
}

pub fn tool_names() -> Vec<String> {
    names_of(&definitions())
}

pub fn names_of(defs: &Value) -> Vec<String> {
    defs.as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
}

// ---------- wildcard expansion ----------

/// `*` and `?` matching, case-insensitive.
pub fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Expand a path whose last component may contain wildcards.
pub fn expand(p: &Path) -> Vec<PathBuf> {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !name.contains(['*', '?']) {
        return if p.exists() { vec![p.to_path_buf()] } else { vec![] };
    }
    let Some(dir) = p.parent() else { return vec![] };
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| wildcard(&name, &e.file_name().to_string_lossy())).map(|e| e.path()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// A destination name that doesn't clash: "a.png" → "a (1).png".
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    for i in 1.. {
        let c = dir.join(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

fn move_one(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) if from.is_file() => {
            // across drives: copy then remove
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

/// A validated, ready-to-run file change.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Move { files: Vec<PathBuf>, dest: PathBuf, create_dest: bool },
    Rename { from: PathBuf, to: PathBuf },
    CreateFolder { path: PathBuf },
}

impl Plan {
    /// Exactly what will change, for the confirm dialog.
    pub fn describe(&self) -> (String, Vec<String>) {
        match self {
            Plan::Move { files, dest, create_dest } => {
                let mut lines = Vec::new();
                if *create_dest {
                    lines.push(format!("+ new folder {}", short(dest)));
                }
                for f in files.iter().take(8) {
                    lines.push(format!("> {}", f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                }
                if files.len() > 8 {
                    lines.push(format!("...and {} more", files.len() - 8));
                }
                (format!("Move {} item{} to {}?", files.len(), if files.len() == 1 { "" } else { "s" }, short(dest)), lines)
            }
            Plan::Rename { from, to } => (
                "Rename?".into(),
                vec![format!("{}", from.file_name().unwrap_or_default().to_string_lossy()), format!("-> {}", to.file_name().unwrap_or_default().to_string_lossy())],
            ),
            Plan::CreateFolder { path } => ("Create folder?".into(), vec![format!("+ {}", short(path))]),
        }
    }

    /// Run the change and return the undo batch.
    pub fn apply(&self) -> Result<UndoBatch, String> {
        let mut ops = Vec::new();
        let result = (|| -> Result<String, String> {
            match self {
                Plan::Move { files, dest, create_dest } => {
                    if *create_dest {
                        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
                        ops.push(UndoOp::Created { path: dest.to_string_lossy().to_string() });
                    }
                    for f in files {
                        let to = free_name(dest, &f.file_name().unwrap_or_default().to_string_lossy());
                        move_one(f, &to).map_err(|e| format!("couldn't move {}: {e}", display(f)))?;
                        ops.push(UndoOp::Moved { from: f.to_string_lossy().to_string(), to: to.to_string_lossy().to_string() });
                    }
                    Ok(format!("moved {} to {}", files.len(), short(dest)))
                }
                Plan::Rename { from, to } => {
                    std::fs::rename(from, to).map_err(|e| e.to_string())?;
                    ops.push(UndoOp::Moved { from: from.to_string_lossy().to_string(), to: to.to_string_lossy().to_string() });
                    Ok("renamed".into())
                }
                Plan::CreateFolder { path } => {
                    std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
                    ops.push(UndoOp::Created { path: path.to_string_lossy().to_string() });
                    Ok("created".into())
                }
            }
        })();
        let batch = UndoBatch { label: result.clone().unwrap_or_else(|e| e.clone()), ops };
        match result {
            Ok(_) => Ok(batch),
            Err(e) => {
                // put back whatever already moved, so a failure leaves nothing half-done
                let _ = undo(&batch);
                Err(e)
            }
        }
    }
}

pub fn short(p: &Path) -> String {
    let home = crate::safety::home();
    match p.strip_prefix(&home) {
        Ok(r) => format!("~\\{}", r.display()),
        Err(_) => display(p),
    }
}

/// Reverse a batch (last op first). Folders are removed only if empty.
pub fn undo(batch: &UndoBatch) -> Result<usize, String> {
    let mut n = 0;
    for op in batch.ops.iter().rev() {
        match op {
            UndoOp::Moved { from, to } => {
                let (from, to) = (Path::new(from), Path::new(to));
                if to.exists() && !from.exists() {
                    if let Some(parent) = from.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    move_one(to, from).map_err(|e| e.to_string())?;
                    n += 1;
                }
            }
            UndoOp::Created { path } => {
                if std::fs::remove_dir(path).is_ok() {
                    n += 1;
                }
            }
            UndoOp::Copied { path } => {
                if std::path::Path::new(path).is_file() && std::fs::remove_file(path).is_ok() {
                    n += 1;
                }
            }
        }
    }
    Ok(n)
}

/// Validate move_files arguments into a plan.
pub fn plan_move(paths: &[String], dest: &str, home: &Path) -> Result<Plan, String> {
    let dest = crate::safety::resolve_user_path(dest, home);
    let dest = check_path(&dest, home)?;
    if dest.is_file() {
        return Err(format!("{} is a file, not a folder", display(&dest)));
    }
    let mut files = Vec::new();
    for p in paths {
        let expanded = expand(&crate::safety::resolve_user_path(p, home));
        if expanded.is_empty() {
            return Err(format!("nothing matches {p}"));
        }
        for f in expanded {
            let f = check_path(&f, home)?;
            if f == dest || dest.starts_with(&f) {
                continue;
            }
            if f.parent() == Some(dest.as_path()) {
                continue; // already there
            }
            if !files.contains(&f) {
                files.push(f);
            }
        }
    }
    if files.is_empty() {
        return Err("those files are already in that folder".into());
    }
    if files.len() > MAX_MOVE {
        return Err(format!("that's {} files; I move at most {MAX_MOVE} at a time", files.len()));
    }
    Ok(Plan::Move { files, create_dest: !dest.exists(), dest })
}

pub fn plan_rename(path: &str, new_name: &str, home: &Path) -> Result<Plan, String> {
    if new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || new_name.trim().is_empty() || new_name.trim() == ".." {
        return Err("that isn't a valid file name".into());
    }
    let from = check_path(&crate::safety::resolve_user_path(path, home), home)?;
    if !from.exists() {
        return Err(format!("{} doesn't exist", display(&from)));
    }
    let to = from.with_file_name(new_name.trim());
    if to.exists() {
        return Err(format!("{} already exists", new_name.trim()));
    }
    Ok(Plan::Rename { from, to })
}

pub fn plan_create(parent: &str, name: &str, home: &Path) -> Result<Plan, String> {
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || name.trim().is_empty() {
        return Err("that isn't a valid folder name".into());
    }
    let p = check_path(&crate::safety::resolve_user_path(parent, home).join(name.trim()), home)?;
    if p.exists() {
        return Err(format!("{} already exists", short(&p)));
    }
    Ok(Plan::CreateFolder { path: p })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard("Screenshot*.png", "Screenshot 2026-12-01 101010.png"));
        assert!(wildcard("*.PNG", "a.png"));
        assert!(!wildcard("Screenshot*.png", "notes.png"));
        assert!(wildcard("a?c", "abc"));
    }

    #[test]
    fn move_then_undo() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        for n in ["Screenshot 1.png", "Screenshot 2.png", "notes.txt"] {
            std::fs::write(home.join("Desktop").join(n), n).unwrap();
        }
        let plan = plan_move(&[format!("{}/Desktop/Screenshot*.png", home.display())], &format!("{}/Desktop/Screenshots", home.display()), home).unwrap();
        let (title, lines) = plan.describe();
        assert!(title.starts_with("Move 2 items"));
        assert!(lines[0].starts_with("+ new folder"));
        let batch = plan.apply().unwrap();
        assert!(home.join("Desktop/Screenshots/Screenshot 1.png").exists());
        assert!(!home.join("Desktop/Screenshot 1.png").exists());
        undo(&batch).unwrap();
        assert!(home.join("Desktop/Screenshot 1.png").exists());
        assert!(!home.join("Desktop/Screenshots").exists());
        assert!(home.join("Desktop/notes.txt").exists());
    }

    #[test]
    fn refuses_outside_home_and_bad_names() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(dir.path().join("outside.txt"), "x").unwrap();
        assert!(plan_move(&[dir.path().join("outside.txt").to_string_lossy().to_string()], "~/x", &home).is_err());
        std::fs::write(home.join("a.txt"), "x").unwrap();
        assert!(plan_rename("~/a.txt", "../b.txt", &home).is_err());
        assert!(plan_rename("~/a.txt", "b.txt", &home).is_ok());
        assert!(plan_create("~", "New", &home).is_ok());
    }

    #[test]
    fn free_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.png"), "x").unwrap();
        assert_eq!(free_name(dir.path(), "a.png"), dir.path().join("a (1).png"));
    }

    #[test]
    fn tool_list_has_no_delete_or_shell() {
        let names = tool_names();
        assert!(names.contains(&"find_file".to_string()));
        assert!(!names.iter().any(|n| n.contains("delete") || n.contains("shell") || n.contains("install")));
        assert!(names.contains(&"phone_open_app".to_string()));
        assert!(!names_of(&definitions_for(false)).iter().any(|n| n.starts_with("phone_")));
        for n in names {
            assert_ne!(crate::safety::risk_of(&n), crate::safety::Risk::NotOffered, "{n}");
        }
    }
}

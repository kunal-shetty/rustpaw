//! Local file search: a walkdir scan of the home folder on first run, `notify` to keep it fresh,
//! and nucleo for fuzzy name matching. The index lives in redb and is streamed during search, so
//! it never sits in memory.

use crate::store::{Store, FOLDER};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SKIP_DIRS: &[&str] = &[
    "appdata", "node_modules", "target", "build", "dist", "__pycache__", "venv", ".venv", "env", "site-packages",
    "vendor", "bower_components", "packages", "obj", "bin", "cache", "caches", "temp", "tmp", "$recycle.bin",
    "library", "application data", "local settings", "gradle", "android", "sdk", "go", "anaconda3", "miniconda3",
];
const MAX_ENTRIES: usize = 400_000;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub modified: String,
    #[serde(skip)]
    pub score: u32,
}

pub struct FileIndex {
    store: Arc<Store>,
    home: PathBuf,
    scanning: AtomicBool,
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn mtime_of(md: &std::fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether a directory entry should be skipped (hidden, build output, app data...).
pub fn skip_name(name: &str) -> bool {
    let l = name.to_lowercase();
    l.starts_with('.') || l.starts_with('$') || SKIP_DIRS.contains(&l.as_str())
}

fn skip_path(home: &Path, p: &Path) -> bool {
    match p.strip_prefix(home) {
        Ok(rel) => rel.components().any(|c| skip_name(&c.as_os_str().to_string_lossy())),
        Err(_) => true,
    }
}

/// Extensions for each `kind` the model may ask for.
pub fn kind_exts(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind.to_lowercase().as_str() {
        "pdf" => &["pdf"],
        "doc" | "document" | "docs" | "documents" => &["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "pages"],
        "sheet" | "spreadsheet" => &["xls", "xlsx", "csv", "ods", "numbers"],
        "slides" | "presentation" => &["ppt", "pptx", "odp", "key"],
        "image" | "images" | "photo" | "picture" | "screenshot" => &["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "svg"],
        "video" | "videos" => &["mp4", "mkv", "mov", "avi", "webm"],
        "audio" | "music" | "song" => &["mp3", "wav", "flac", "m4a", "ogg", "aac"],
        "archive" | "zip" => &["zip", "rar", "7z", "tar", "gz"],
        "code" => &["rs", "py", "js", "ts", "java", "kt", "c", "cpp", "h", "go", "html", "css", "json"],
        _ => return None,
    })
}

/// "today", "7d", "2 weeks", "month" → seconds.
pub fn parse_within(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let day = 86_400u64;
    match s.as_str() {
        "today" => return Some(day),
        "yesterday" => return Some(2 * day),
        "week" | "this week" | "last week" => return Some(7 * day),
        "month" | "this month" | "last month" => return Some(31 * day),
        "year" | "this year" => return Some(365 * day),
        _ => {}
    }
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: u64 = digits.parse().ok()?;
    let unit = s[digits.len()..].trim();
    let mult = match unit.chars().next()? {
        'h' => 3600,
        'd' => day,
        'w' => 7 * day,
        'm' if unit.starts_with("mi") => 60,
        'm' => 31 * day,
        'y' => 365 * day,
        _ => return None,
    };
    Some(n * mult)
}

fn fmt_time(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Remove filler words so "where is my resume" matches "Resume_Kunal.pdf".
pub fn clean_query(q: &str) -> String {
    const FILLER: &[&str] = &["my", "the", "a", "an", "file", "files", "document", "doc", "folder", "called", "named", "where", "is", "find", "me"];
    let words: Vec<&str> = q.split_whitespace().filter(|w| !FILLER.contains(&w.to_lowercase().as_str())).collect();
    if words.is_empty() {
        q.trim().to_string()
    } else {
        words.join(" ")
    }
}

impl FileIndex {
    pub fn new(store: Arc<Store>, home: PathBuf) -> Arc<Self> {
        Arc::new(FileIndex { store, home, scanning: AtomicBool::new(false) })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed)
    }

    pub fn len(&self) -> u64 {
        self.store.index_len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Scan if the index is empty or older than a day, then watch for changes. Runs on its own
    /// thread for the life of the app.
    pub fn start_background(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("file-index".into())
            .spawn(move || {
                let stale = me
                    .store
                    .meta("scanned_at")
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(|t| now_secs().saturating_sub(t) > 86_400)
                    .unwrap_or(true);
                if stale || me.is_empty() {
                    if let Err(e) = me.full_scan() {
                        crate::log(&format!("index scan failed: {e}"));
                    }
                }
                me.watch();
            })
            .ok();
    }

    pub fn full_scan(&self) -> anyhow::Result<usize> {
        self.scanning.store(true, Ordering::Relaxed);
        let started = std::time::Instant::now();
        self.store.index_clear()?;
        let mut batch = Vec::with_capacity(4096);
        let mut n = 0usize;
        let walker = walkdir::WalkDir::new(&self.home).follow_links(false).into_iter().filter_entry(|e| {
            e.depth() == 0 || !skip_name(&e.file_name().to_string_lossy())
        });
        for e in walker.filter_map(|e| e.ok()) {
            if e.depth() == 0 {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let size = if md.is_dir() { FOLDER } else { md.len() };
            batch.push((e.path().to_string_lossy().to_string(), mtime_of(&md), size));
            n += 1;
            if batch.len() >= 4096 {
                self.store.index_put_many(&batch)?;
                batch.clear();
                // be gentle with the disk and CPU
                std::thread::sleep(Duration::from_millis(5));
            }
            if n >= MAX_ENTRIES {
                break;
            }
        }
        self.store.index_put_many(&batch)?;
        self.store.set_meta("scanned_at", &now_secs().to_string())?;
        self.scanning.store(false, Ordering::Relaxed);
        crate::log(&format!("indexed {n} entries in {:?}", started.elapsed()));
        Ok(n)
    }

    fn upsert(&self, p: &Path) {
        if skip_path(&self.home, p) {
            return;
        }
        match std::fs::metadata(p) {
            Ok(md) => {
                let size = if md.is_dir() { FOLDER } else { md.len() };
                let _ = self.store.index_put_many(&[(p.to_string_lossy().to_string(), mtime_of(&md), size)]);
            }
            Err(_) => {
                let _ = self.store.index_remove(&[p.to_string_lossy().to_string()]);
            }
        }
    }

    fn watch(&self) {
        use notify::{EventKind, RecursiveMode, Watcher};
        let (tx, rx) = std::sync::mpsc::channel();
        let mut watcher = match notify::recommended_watcher(tx) {
            Ok(w) => w,
            Err(e) => {
                crate::log(&format!("file watcher unavailable: {e}"));
                return;
            }
        };
        if let Err(e) = watcher.watch(&self.home, RecursiveMode::Recursive) {
            crate::log(&format!("cannot watch home: {e}"));
            return;
        }
        for res in rx {
            let Ok(ev): Result<notify::Event, _> = res else { continue };
            match ev.kind {
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) => {
                    for p in &ev.paths {
                        self.upsert(p);
                    }
                }
                _ => {}
            }
        }
    }

    /// Fuzzy-search file and folder names.
    pub fn search(&self, query: &str, kind: Option<&str>, within_secs: Option<u64>, limit: usize) -> Vec<Hit> {
        let q = clean_query(query);
        let exts = kind.and_then(kind_exts);
        let want_folder = kind.map(|k| matches!(k.to_lowercase().as_str(), "folder" | "directory" | "dir")).unwrap_or(false);
        let cutoff = within_secs.map(|w| now_secs().saturating_sub(w));
        let mut matcher = Matcher::new(MatcherConfig::DEFAULT.match_paths());
        let pattern = Pattern::new(&q, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy);
        let mut buf = Vec::new();
        let mut top: Vec<Hit> = Vec::with_capacity(limit + 1);
        let now = now_secs();
        let favoured: Vec<String> = [dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir()]
            .into_iter()
            .flatten()
            .map(|p| p.to_string_lossy().to_lowercase())
            .collect();

        let _ = self.store.index_for_each(|path, mtime, size| {
            let folder = size == FOLDER;
            if want_folder && !folder {
                return;
            }
            let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
            if let Some(exts) = exts {
                let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
                if folder || !exts.contains(&ext.as_str()) {
                    return;
                }
            }
            if let Some(c) = cutoff {
                if mtime < c {
                    return;
                }
            }
            let score = if q.is_empty() {
                1
            } else {
                let s = pattern.score(Utf32Str::new(name, &mut buf), &mut matcher).unwrap_or(0);
                if s > 0 {
                    s * 3
                } else {
                    // a weaker match on the folder path ("resume" in Documents\Resumes\cv.pdf)
                    pattern.score(Utf32Str::new(path, &mut buf), &mut matcher).unwrap_or(0)
                }
            };
            if score == 0 {
                return;
            }
            let age_days = now.saturating_sub(mtime) / 86_400;
            let recency = match age_days {
                0..=1 => 30,
                2..=7 => 20,
                8..=30 => 10,
                _ => 0,
            };
            let lower = path.to_lowercase();
            let place = if favoured.iter().any(|f| lower.starts_with(f.as_str())) { 25 } else { 0 };
            let total = score + recency + place;
            if top.len() == limit && top.last().map(|h| h.score >= total).unwrap_or(false) {
                return;
            }
            top.push(Hit { path: path.to_string(), name: name.to_string(), folder, modified: fmt_time(mtime), score: total });
            top.sort_by(|a, b| b.score.cmp(&a.score));
            top.truncate(limit);
        });
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_resume_by_fuzzy_name() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("Documents/old")).unwrap();
        std::fs::create_dir_all(home.join("node_modules/resume")).unwrap();
        std::fs::write(home.join("Documents/Resume_Kunal.pdf"), b"x").unwrap();
        std::fs::write(home.join("Documents/old/notes.txt"), b"x").unwrap();
        std::fs::write(home.join("node_modules/resume/index.js"), b"x").unwrap();
        let store = Arc::new(Store::open(&dir.path().join("i.redb")).unwrap());
        let idx = FileIndex::new(store, home.clone());
        let n = idx.full_scan().unwrap();
        assert_eq!(n, 4, "node_modules must be skipped");
        let hits = idx.search("where is my resume", None, None, 5);
        assert_eq!(hits[0].name, "Resume_Kunal.pdf");
        assert!(idx.search("resume", Some("image"), None, 5).is_empty());
        assert_eq!(idx.search("old", Some("folder"), None, 5)[0].name, "old");
        assert_eq!(idx.search("resume", Some("pdf"), Some(86_400), 5).len(), 1);
    }

    #[test]
    fn parses_time_windows() {
        assert_eq!(parse_within("7d"), Some(7 * 86_400));
        assert_eq!(parse_within("2 weeks"), Some(14 * 86_400));
        assert_eq!(parse_within("today"), Some(86_400));
        assert_eq!(parse_within("30 minutes"), Some(1800));
        assert_eq!(parse_within("soon"), None);
    }
}

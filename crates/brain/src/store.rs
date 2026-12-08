//! Embedded storage (redb): the file index, command history and the undo log.

use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// path → (modified unix seconds, size; u64::MAX marks a folder)
pub const FILES: TableDefinition<&str, (u64, u64)> = TableDefinition::new("files");
pub const META: TableDefinition<&str, &str> = TableDefinition::new("meta");
pub const HISTORY: TableDefinition<u64, &str> = TableDefinition::new("history");
pub const UNDO: TableDefinition<u64, &str> = TableDefinition::new("undo");
/// Every tool action, for the audit log viewer.
pub const AUDIT: TableDefinition<u64, &str> = TableDefinition::new("audit");
/// One row per command: route, success and time, for /stats and the beta metrics.
pub const METRICS: TableDefinition<u64, &str> = TableDefinition::new("metrics");

const AUDIT_CAP: u64 = 500;
const METRICS_CAP: u64 = 2000;

/// One line of the audit log.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AuditEntry {
    /// unix seconds
    pub ts: i64,
    pub tool: String,
    /// What it did, in a few words ("opened Spotify", "moved 3 files to ~\Desktop\Shots").
    pub summary: String,
    pub ok: bool,
}

/// How one command went.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CommandRecord {
    pub ts: i64,
    /// "local" (keyword parser) or "model"
    pub route: String,
    pub ok: bool,
    /// time to the final reply
    pub ms: u64,
    #[serde(default)]
    pub tools: Vec<String>,
}

/// Aggregates over the command log.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stats {
    pub commands: usize,
    pub ok: usize,
    pub success_rate: f32,
    pub median_ms: u64,
    pub median_model_ms: u64,
    pub local_share: f32,
}

impl Stats {
    pub fn from_records(rs: &[CommandRecord]) -> Stats {
        if rs.is_empty() {
            return Stats::default();
        }
        let ok = rs.iter().filter(|r| r.ok).count();
        let median = |mut v: Vec<u64>| -> u64 {
            if v.is_empty() {
                return 0;
            }
            v.sort_unstable();
            v[v.len() / 2]
        };
        let local = rs.iter().filter(|r| r.route == "local").count();
        Stats {
            commands: rs.len(),
            ok,
            success_rate: ok as f32 / rs.len() as f32,
            median_ms: median(rs.iter().map(|r| r.ms).collect()),
            median_model_ms: median(rs.iter().filter(|r| r.route == "model").map(|r| r.ms).collect()),
            local_share: local as f32 / rs.len() as f32,
        }
    }
}

pub const FOLDER: u64 = u64::MAX;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum UndoOp {
    Moved { from: String, to: String },
    Created { path: String },
    /// A new file copied in (from the phone); undo removes it.
    Copied { path: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UndoBatch {
    pub label: String,
    pub ops: Vec<UndoOp>,
}

pub struct Store {
    pub db: Database,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Store> {
        // a small cache keeps idle memory low
        let db = Database::builder().set_cache_size(4 * 1024 * 1024).create(path)?;
        let tx = db.begin_write()?;
        {
            tx.open_table(FILES)?;
            tx.open_table(META)?;
            tx.open_table(HISTORY)?;
            tx.open_table(UNDO)?;
            tx.open_table(AUDIT)?;
            tx.open_table(METRICS)?;
        }
        tx.commit()?;
        Ok(Store { db })
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        let rx = self.db.begin_read().ok()?;
        let t = rx.open_table(META).ok()?;
        let v = t.get(key).ok()??;
        Some(v.value().to_string())
    }

    pub fn set_meta(&self, key: &str, val: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.open_table(META)?.insert(key, val)?;
        tx.commit()?;
        Ok(())
    }

    // ---- command history (for the Up arrow) ----

    pub fn push_history(&self, cmd: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut t = tx.open_table(HISTORY)?;
            let next = t.last()?.map(|(k, _)| k.value() + 1).unwrap_or(0);
            t.insert(next, cmd)?;
            // keep the last 50
            while t.len()? > 50 {
                let first = t.first()?.map(|(k, _)| k.value());
                match first {
                    Some(k) => {
                        t.remove(k)?;
                    }
                    None => break,
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Most recent first.
    pub fn recent_history(&self, n: usize) -> Vec<String> {
        let Ok(rx) = self.db.begin_read() else { return vec![] };
        let Ok(t) = rx.open_table(HISTORY) else { return vec![] };
        let Ok(iter) = t.iter() else { return vec![] };
        let mut v: Vec<String> = iter.rev().filter_map(|r| r.ok()).map(|(_, v)| v.value().to_string()).take(n).collect();
        v.dedup();
        v
    }

    /// Forget command history, the command log and the audit log (the undo log stays, so
    /// recent file changes can still be reverted).
    pub fn clear_history(&self) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        for t in [HISTORY, AUDIT, METRICS] {
            tx.delete_table(t)?;
            tx.open_table(t)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn append_capped(&self, table: TableDefinition<u64, &str>, json: &str, cap: u64) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut t = tx.open_table(table)?;
            let next = t.last()?.map(|(k, _)| k.value() + 1).unwrap_or(0);
            t.insert(next, json)?;
            if next >= cap {
                // drop the oldest in one sweep
                let cut = next - cap;
                let old: Vec<u64> = t.range(..=cut)?.filter_map(|r| r.ok()).map(|(k, _)| k.value()).collect();
                for k in old {
                    t.remove(k)?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn recent<T: serde::de::DeserializeOwned>(&self, table: TableDefinition<u64, &str>, n: usize) -> Vec<T> {
        let Ok(rx) = self.db.begin_read() else { return vec![] };
        let Ok(t) = rx.open_table(table) else { return vec![] };
        let Ok(iter) = t.iter() else { return vec![] };
        iter.rev().filter_map(|r| r.ok()).filter_map(|(_, v)| serde_json::from_str(v.value()).ok()).take(n).collect()
    }

    // ---- audit log ----

    pub fn push_audit(&self, e: &AuditEntry) -> anyhow::Result<()> {
        self.append_capped(AUDIT, &serde_json::to_string(e)?, AUDIT_CAP)
    }

    /// Most recent first.
    pub fn recent_audit(&self, n: usize) -> Vec<AuditEntry> {
        self.recent(AUDIT, n)
    }

    // ---- command log ----

    pub fn push_command(&self, r: &CommandRecord) -> anyhow::Result<()> {
        self.append_capped(METRICS, &serde_json::to_string(r)?, METRICS_CAP)
    }

    /// Most recent first.
    pub fn recent_commands(&self, n: usize) -> Vec<CommandRecord> {
        self.recent(METRICS, n)
    }

    /// Stats over commands since `since` (unix seconds).
    pub fn stats_since(&self, since: i64) -> Stats {
        let rs: Vec<CommandRecord> = self.recent_commands(METRICS_CAP as usize).into_iter().filter(|r| r.ts >= since).collect();
        Stats::from_records(&rs)
    }

    /// Bump a counter kept in the meta table.
    pub fn bump(&self, key: &str) -> u64 {
        let n = self.meta(key).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) + 1;
        let _ = self.set_meta(key, &n.to_string());
        n
    }

    pub fn counter(&self, key: &str) -> u64 {
        self.meta(key).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    // ---- undo log ----

    pub fn push_undo(&self, batch: &UndoBatch) -> anyhow::Result<()> {
        let json = serde_json::to_string(batch)?;
        let tx = self.db.begin_write()?;
        {
            let mut t = tx.open_table(UNDO)?;
            let next = t.last()?.map(|(k, _)| k.value() + 1).unwrap_or(0);
            t.insert(next, json.as_str())?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn pop_undo(&self) -> anyhow::Result<Option<UndoBatch>> {
        let tx = self.db.begin_write()?;
        let out = {
            let mut t = tx.open_table(UNDO)?;
            let popped = t.pop_last()?.map(|(_, v)| v.value().to_string());
            popped
        };
        tx.commit()?;
        Ok(match out {
            Some(s) => Some(serde_json::from_str(&s)?),
            None => None,
        })
    }

    // ---- file index ----

    pub fn index_len(&self) -> u64 {
        self.db.begin_read().ok().and_then(|rx| rx.open_table(FILES).ok()).and_then(|t| t.len().ok()).unwrap_or(0)
    }

    pub fn index_put_many(&self, items: &[(String, u64, u64)]) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut t = tx.open_table(FILES)?;
            for (p, m, s) in items {
                t.insert(p.as_str(), (*m, *s))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn index_remove(&self, paths: &[String]) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut t = tx.open_table(FILES)?;
            for p in paths {
                t.remove(p.as_str())?;
                // a removed folder takes its children with it
                let prefix = format!("{p}\\");
                let kids: Vec<String> = t
                    .range(prefix.as_str()..)?
                    .filter_map(|r| r.ok())
                    .map(|(k, _)| k.value().to_string())
                    .take_while(|k| k.starts_with(&prefix))
                    .collect();
                for k in kids {
                    t.remove(k.as_str())?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn index_clear(&self) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.delete_table(FILES)?;
        tx.open_table(FILES)?;
        tx.commit()?;
        Ok(())
    }

    /// Stream every indexed entry through `f` without loading them all into memory.
    pub fn index_for_each(&self, mut f: impl FnMut(&str, u64, u64)) -> anyhow::Result<()> {
        let rx = self.db.begin_read()?;
        let t = rx.open_table(FILES)?;
        for r in t.iter()? {
            let (k, v) = r?;
            let (m, s) = v.value();
            f(k.value(), m, s);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_is_lifo_and_history_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.redb")).unwrap();
        for i in 0..3 {
            s.push_undo(&UndoBatch { label: format!("b{i}"), ops: vec![UndoOp::Created { path: format!("p{i}") }] }).unwrap();
        }
        assert_eq!(s.pop_undo().unwrap().unwrap().label, "b2");
        assert_eq!(s.pop_undo().unwrap().unwrap().label, "b1");
        for i in 0..60 {
            s.push_history(&format!("cmd {i}")).unwrap();
        }
        let h = s.recent_history(5);
        assert_eq!(h[0], "cmd 59");
        assert_eq!(h.len(), 5);
    }

    #[test]
    fn audit_and_metrics_are_capped_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.redb")).unwrap();
        for i in 0..(AUDIT_CAP + 20) {
            s.push_audit(&AuditEntry { ts: i as i64, tool: "open_app".into(), summary: format!("a{i}"), ok: true }).unwrap();
        }
        let a = s.recent_audit(1000);
        assert_eq!(a.len() as u64, AUDIT_CAP);
        assert_eq!(a[0].summary, format!("a{}", AUDIT_CAP + 19));
        for (i, ms) in [100u64, 900, 300].iter().enumerate() {
            s.push_command(&CommandRecord { ts: 10 + i as i64, route: if i == 0 { "local".into() } else { "model".into() }, ok: i != 2, ms: *ms, tools: vec![] }).unwrap();
        }
        let st = s.stats_since(0);
        assert_eq!(st.commands, 3);
        assert_eq!(st.median_ms, 300);
        assert_eq!(st.median_model_ms, 900);
        assert!((st.success_rate - 2.0 / 3.0).abs() < 1e-6);
        s.clear_history().unwrap();
        assert!(s.recent_audit(5).is_empty());
        assert_eq!(s.stats_since(0).commands, 0);
        assert_eq!(s.bump("x"), 1);
        assert_eq!(s.bump("x"), 2);
    }

    #[test]
    fn removing_a_folder_removes_children() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.redb")).unwrap();
        s.index_put_many(&[
            (r"C:\h\a".into(), 0, FOLDER),
            (r"C:\h\a\x.txt".into(), 0, 1),
            (r"C:\h\ab.txt".into(), 0, 1),
        ])
        .unwrap();
        s.index_remove(&[r"C:\h\a".into()]).unwrap();
        let mut left = vec![];
        s.index_for_each(|p, _, _| left.push(p.to_string())).unwrap();
        assert_eq!(left, vec![r"C:\h\ab.txt".to_string()]);
    }
}

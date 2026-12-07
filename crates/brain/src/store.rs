//! Embedded storage (redb): the file index, command history and the undo log.

use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// path → (modified unix seconds, size; u64::MAX marks a folder)
pub const FILES: TableDefinition<&str, (u64, u64)> = TableDefinition::new("files");
pub const META: TableDefinition<&str, &str> = TableDefinition::new("meta");
pub const HISTORY: TableDefinition<u64, &str> = TableDefinition::new("history");
pub const UNDO: TableDefinition<u64, &str> = TableDefinition::new("undo");

pub const FOLDER: u64 = u64::MAX;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum UndoOp {
    Moved { from: String, to: String },
    Created { path: String },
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

    pub fn clear_history(&self) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.delete_table(HISTORY)?;
        tx.open_table(HISTORY)?;
        tx.commit()?;
        Ok(())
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

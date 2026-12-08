//! Storage: Postgres in production, memory for tests and local runs.

use serde_json::{json, Value};
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub type DeviceId = i64;

/// Days since 1970-01-01, UTC.
pub fn today() -> i32 {
    (chrono::Utc::now().timestamp() / 86_400) as i32
}

#[derive(Debug, PartialEq)]
pub enum Spend {
    /// The command was counted (or already had been); this many used today.
    Ok(u64),
    /// Today's free commands are used up.
    Exceeded(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cost_micros: i64,
}

#[derive(Clone)]
pub enum Store {
    Pg(PgPool),
    Mem(Arc<Mutex<Mem>>),
}

#[derive(Default)]
pub struct Mem {
    devices: Vec<(String, i32)>, // (token hash, created day); id = index + 1
    days: HashSet<(DeviceId, i32)>,
    commands: HashSet<(DeviceId, i32, String)>,
    usage: HashMap<(DeviceId, i32), (i64, Usage)>,
    reports: Vec<(DeviceId, String, i32, Value)>,
}

impl Store {
    pub fn memory() -> Store {
        Store::Mem(Arc::default())
    }

    pub async fn postgres(url: &str) -> anyhow::Result<Store> {
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(10).connect(url).await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Store::Pg(pool))
    }

    pub async fn create_device(&self, token_hash: &str, app_version: &str, os: &str) -> anyhow::Result<DeviceId> {
        let day = today();
        match self {
            Store::Pg(p) => {
                let id: i64 = sqlx::query_scalar("INSERT INTO devices (token_hash, app_version, os, created_day) VALUES ($1, $2, $3, $4) RETURNING id")
                    .bind(token_hash)
                    .bind(app_version)
                    .bind(os)
                    .bind(day)
                    .fetch_one(p)
                    .await?;
                Ok(id)
            }
            Store::Mem(m) => {
                let mut m = m.lock().unwrap();
                m.devices.push((token_hash.to_string(), day));
                Ok(m.devices.len() as DeviceId)
            }
        }
    }

    /// The device a token belongs to; marks it active today.
    pub async fn device(&self, token_hash: &str) -> anyhow::Result<Option<DeviceId>> {
        let day = today();
        match self {
            Store::Pg(p) => {
                let id: Option<i64> = sqlx::query_scalar("SELECT id FROM devices WHERE token_hash = $1").bind(token_hash).fetch_optional(p).await?;
                if let Some(id) = id {
                    sqlx::query("INSERT INTO device_days (device_id, day) VALUES ($1, $2) ON CONFLICT DO NOTHING").bind(id).bind(day).execute(p).await?;
                }
                Ok(id)
            }
            Store::Mem(m) => {
                let mut m = m.lock().unwrap();
                let id = m.devices.iter().position(|(h, _)| h == token_hash).map(|i| i as DeviceId + 1);
                if let Some(id) = id {
                    m.days.insert((id, day));
                }
                Ok(id)
            }
        }
    }

    /// Count a command against today's free tier. Repeats of a counted command are free.
    pub async fn spend_command(&self, device: DeviceId, command_id: &str, limit: u64) -> anyhow::Result<Spend> {
        let day = today();
        match self {
            Store::Pg(p) => {
                let mut tx = p.begin().await?;
                // serialize spends per device so two parallel calls can't both take the last one
                sqlx::query("SELECT id FROM devices WHERE id = $1 FOR UPDATE").bind(device).execute(&mut *tx).await?;
                let known: Option<i32> = sqlx::query_scalar("SELECT 1 FROM commands WHERE device_id = $1 AND day = $2 AND command_id = $3").bind(device).bind(day).bind(command_id).fetch_optional(&mut *tx).await?;
                let used: i64 = sqlx::query_scalar("SELECT count(*) FROM commands WHERE device_id = $1 AND day = $2").bind(device).bind(day).fetch_one(&mut *tx).await?;
                let used = used as u64;
                if known.is_some() {
                    tx.commit().await?;
                    return Ok(Spend::Ok(used));
                }
                if used >= limit {
                    tx.commit().await?;
                    return Ok(Spend::Exceeded(used));
                }
                sqlx::query("INSERT INTO commands (device_id, day, command_id) VALUES ($1, $2, $3)").bind(device).bind(day).bind(command_id).execute(&mut *tx).await?;
                tx.commit().await?;
                Ok(Spend::Ok(used + 1))
            }
            Store::Mem(m) => {
                let mut m = m.lock().unwrap();
                let used = m.commands.iter().filter(|(d, dy, _)| *d == device && *dy == day).count() as u64;
                let key = (device, day, command_id.to_string());
                if m.commands.contains(&key) {
                    Ok(Spend::Ok(used))
                } else if used >= limit {
                    Ok(Spend::Exceeded(used))
                } else {
                    m.commands.insert(key);
                    Ok(Spend::Ok(used + 1))
                }
            }
        }
    }

    pub async fn used_today(&self, device: DeviceId) -> anyhow::Result<u64> {
        let day = today();
        match self {
            Store::Pg(p) => {
                let n: i64 = sqlx::query_scalar("SELECT count(*) FROM commands WHERE device_id = $1 AND day = $2").bind(device).bind(day).fetch_one(p).await?;
                Ok(n as u64)
            }
            Store::Mem(m) => Ok(m.lock().unwrap().commands.iter().filter(|(d, dy, _)| *d == device && *dy == day).count() as u64),
        }
    }

    pub async fn add_usage(&self, device: DeviceId, u: Usage) -> anyhow::Result<()> {
        let day = today();
        match self {
            Store::Pg(p) => {
                sqlx::query(
                    "INSERT INTO usage (device_id, day, calls, prompt_tokens, completion_tokens, cost_micros) VALUES ($1, $2, 1, $3, $4, $5)
                     ON CONFLICT (device_id, day) DO UPDATE SET calls = usage.calls + 1, prompt_tokens = usage.prompt_tokens + $3,
                     completion_tokens = usage.completion_tokens + $4, cost_micros = usage.cost_micros + $5",
                )
                .bind(device)
                .bind(day)
                .bind(u.prompt_tokens)
                .bind(u.completion_tokens)
                .bind(u.cost_micros)
                .execute(p)
                .await?;
            }
            Store::Mem(m) => {
                let mut m = m.lock().unwrap();
                let e = m.usage.entry((device, day)).or_default();
                e.0 += 1;
                e.1.prompt_tokens += u.prompt_tokens;
                e.1.completion_tokens += u.completion_tokens;
                e.1.cost_micros += u.cost_micros;
            }
        }
        Ok(())
    }

    pub async fn save_report(&self, device: DeviceId, kind: &str, body: &Value) -> anyhow::Result<()> {
        let day = today();
        match self {
            Store::Pg(p) => {
                sqlx::query("INSERT INTO reports (device_id, kind, day, body) VALUES ($1, $2, $3, $4)").bind(device).bind(kind).bind(day).bind(sqlx::types::Json(body)).execute(p).await?;
            }
            Store::Mem(m) => m.lock().unwrap().reports.push((device, kind.to_string(), day, body.clone())),
        }
        Ok(())
    }

    /// The phase metrics: retention, hosted cost per user, and what heartbeats report.
    pub async fn metrics(&self) -> anyhow::Result<Value> {
        let day = today();
        let raw = match self {
            Store::Pg(p) => pg_raw(p, day).await?,
            Store::Mem(m) => mem_raw(&m.lock().unwrap(), day),
        };
        Ok(raw.into_json())
    }
}

/// Numbers both backends produce; turned into the metrics report in one place.
#[derive(Default)]
struct Raw {
    devices: i64,
    active_today: i64,
    active_7d: i64,
    d1: (i64, i64), // (returned, cohort)
    d7: (i64, i64),
    commands_today: i64,
    calls_30d: i64,
    cost_micros_30d: i64,
    users_30d: i64,
    feedback_7d: i64,
    crashes_7d: i64,
    /// The latest heartbeat of each device that sent one in the last 7 days.
    heartbeats: Vec<Value>,
}

impl Raw {
    fn into_json(self) -> Value {
        let ratio = |(a, b): (i64, i64)| if b == 0 { Value::Null } else { json!(a as f64 / b as f64) };
        let hb = &self.heartbeats;
        let sum = |k: &str| hb.iter().filter_map(|h| h[k].as_f64()).sum::<f64>();
        let sessions = sum("sessions");
        let crashes = sum("crashes");
        let median = |k: &str| {
            let mut v: Vec<f64> = hb.iter().filter_map(|h| h[k].as_f64()).collect();
            v.sort_by(|a, b| a.total_cmp(b));
            if v.is_empty() {
                Value::Null
            } else {
                json!(v[v.len() / 2])
            }
        };
        json!({
            "devices": self.devices,
            "active_today": self.active_today,
            "active_7d": self.active_7d,
            "retention": { "d1": ratio(self.d1), "d1_cohort": self.d1.1, "d7": ratio(self.d7), "d7_cohort": self.d7.1 },
            "hosted": {
                "commands_today": self.commands_today,
                "model_calls_30d": self.calls_30d,
                "cost_usd_30d": self.cost_micros_30d as f64 / 1e6,
                "users_30d": self.users_30d,
                "cost_per_user_usd_30d": if self.users_30d == 0 { Value::Null } else { json!(self.cost_micros_30d as f64 / 1e6 / self.users_30d as f64) },
            },
            "heartbeats_7d": {
                "devices": hb.len(),
                "crash_free_sessions": if sessions > 0.0 { json!(1.0 - crashes / sessions) } else { Value::Null },
                "median_success_rate": median("success_rate_24h"),
                "median_reply_ms": median("median_ms_24h"),
                "median_ram_mb": median("ram_mb"),
            },
            "feedback_7d": self.feedback_7d,
            "crash_reports_7d": self.crashes_7d,
        })
    }
}

fn mem_raw(m: &Mem, day: i32) -> Raw {
    let seen = |id: DeviceId, d: i32| m.days.contains(&(id, d));
    let cohort = |lo: i32, hi: i32, after: i32| {
        let ids: Vec<DeviceId> = m.devices.iter().enumerate().filter(|(_, (_, c))| *c >= lo && *c <= hi).map(|(i, _)| i as DeviceId + 1).collect();
        let back = ids.iter().filter(|id| seen(**id, m.devices[**id as usize - 1].1 + after)).count() as i64;
        (back, ids.len() as i64)
    };
    let mut latest: HashMap<DeviceId, &Value> = HashMap::new();
    for (d, kind, dy, body) in &m.reports {
        if kind == "heartbeat" && *dy > day - 7 {
            latest.insert(*d, body);
        }
    }
    let recent = |k: &str| m.reports.iter().filter(|(_, kind, dy, _)| kind == k && *dy > day - 7).count() as i64;
    let usage30: Vec<_> = m.usage.iter().filter(|((_, dy), _)| *dy > day - 30).collect();
    Raw {
        devices: m.devices.len() as i64,
        active_today: m.days.iter().filter(|(_, d)| *d == day).count() as i64,
        active_7d: m.days.iter().filter(|(_, d)| *d > day - 7).map(|(id, _)| *id).collect::<HashSet<_>>().len() as i64,
        d1: cohort(day - 8, day - 1, 1),
        d7: cohort(day - 21, day - 7, 7),
        commands_today: m.commands.iter().filter(|(_, d, _)| *d == day).count() as i64,
        calls_30d: usage30.iter().map(|(_, (c, _))| *c).sum(),
        cost_micros_30d: usage30.iter().map(|(_, (_, u))| u.cost_micros).sum(),
        users_30d: usage30.iter().map(|((id, _), _)| *id).collect::<HashSet<_>>().len() as i64,
        feedback_7d: recent("feedback"),
        crashes_7d: recent("crash"),
        heartbeats: latest.into_values().cloned().collect(),
    }
}

async fn pg_raw(p: &PgPool, day: i32) -> anyhow::Result<Raw> {
    let one = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql).bind(day);
    let cohort = |lo: i32, hi: i32, after: i32| async move {
        let r: (i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE EXISTS (SELECT 1 FROM device_days dd WHERE dd.device_id = d.id AND dd.day = d.created_day + $3)), count(*)
             FROM devices d WHERE d.created_day BETWEEN $1 AND $2",
        )
        .bind(lo)
        .bind(hi)
        .bind(after)
        .fetch_one(p)
        .await?;
        anyhow::Ok(r)
    };
    let (calls, cost, users): (Option<i64>, Option<i64>, i64) =
        sqlx::query_as("SELECT sum(calls)::BIGINT, sum(cost_micros)::BIGINT, count(DISTINCT device_id) FROM usage WHERE day > $1 - 30").bind(day).fetch_one(p).await?;
    let heartbeats: Vec<sqlx::types::Json<Value>> = sqlx::query_scalar("SELECT DISTINCT ON (device_id) body FROM reports WHERE kind = 'heartbeat' AND day > $1 - 7 ORDER BY device_id, id DESC").bind(day).fetch_all(p).await?;
    Ok(Raw {
        devices: sqlx::query_scalar("SELECT count(*) FROM devices").fetch_one(p).await?,
        active_today: one("SELECT count(*) FROM device_days WHERE day = $1").fetch_one(p).await?,
        active_7d: one("SELECT count(DISTINCT device_id) FROM device_days WHERE day > $1 - 7").fetch_one(p).await?,
        d1: cohort(day - 8, day - 1, 1).await?,
        d7: cohort(day - 21, day - 7, 7).await?,
        commands_today: one("SELECT count(*) FROM commands WHERE day = $1").fetch_one(p).await?,
        calls_30d: calls.unwrap_or(0),
        cost_micros_30d: cost.unwrap_or(0),
        users_30d: users,
        feedback_7d: one("SELECT count(*) FROM reports WHERE kind = 'feedback' AND day > $1 - 7").fetch_one(p).await?,
        crashes_7d: one("SELECT count(*) FROM reports WHERE kind = 'crash' AND day > $1 - 7").fetch_one(p).await?,
        heartbeats: heartbeats.into_iter().map(|j| j.0).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn commands_count_once_and_stop_at_the_limit() {
        let s = Store::memory();
        let d = s.create_device("h", "0.1.0", "windows").await.unwrap();
        assert_eq!(s.device("h").await.unwrap(), Some(d));
        assert_eq!(s.device("nope").await.unwrap(), None);
        assert_eq!(s.spend_command(d, "a", 2).await.unwrap(), Spend::Ok(1));
        assert_eq!(s.spend_command(d, "a", 2).await.unwrap(), Spend::Ok(1));
        assert_eq!(s.spend_command(d, "b", 2).await.unwrap(), Spend::Ok(2));
        assert_eq!(s.spend_command(d, "c", 2).await.unwrap(), Spend::Exceeded(2));
        // an already-counted command still goes through
        assert_eq!(s.spend_command(d, "b", 2).await.unwrap(), Spend::Ok(2));
        assert_eq!(s.used_today(d).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn metrics_report_cost_per_user_and_crash_free_sessions() {
        let s = Store::memory();
        let a = s.create_device("a", "", "").await.unwrap();
        let b = s.create_device("b", "", "").await.unwrap();
        s.device("a").await.unwrap();
        s.add_usage(a, Usage { prompt_tokens: 100, completion_tokens: 10, cost_micros: 3000 }).await.unwrap();
        s.add_usage(b, Usage { prompt_tokens: 100, completion_tokens: 10, cost_micros: 1000 }).await.unwrap();
        s.save_report(a, "heartbeat", &json!({"sessions": 10, "crashes": 1, "ram_mb": 20.0})).await.unwrap();
        s.save_report(b, "heartbeat", &json!({"sessions": 10, "crashes": 0, "ram_mb": 30.0})).await.unwrap();
        let m = s.metrics().await.unwrap();
        assert_eq!(m["devices"], 2);
        assert_eq!(m["active_today"], 1);
        assert_eq!(m["hosted"]["cost_per_user_usd_30d"], 0.002);
        assert_eq!(m["heartbeats_7d"]["crash_free_sessions"], 0.95);
    }
}

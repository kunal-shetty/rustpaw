//! The Rustpaw cloud: the hosted free tier (30 commands a day without an API key), plus the
//! beta program's feedback, opt-in heartbeat and opt-in crash reports.
//!
//! Each install registers once for an anonymous device token. Nothing identifies the user.

use serde_json::{json, Value};
use std::time::Duration;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("Rustpaw/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client")
}

fn url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

/// The device token, registering this install on first use.
pub async fn ensure_device_token(base: &str) -> Result<String, String> {
    if let Some(t) = crate::secrets::device_token() {
        return Ok(t);
    }
    let token = register(base).await?;
    crate::secrets::set_device_token(&token).map_err(|e| format!("couldn't save the device token: {e}"))?;
    Ok(token)
}

async fn register(base: &str) -> Result<String, String> {
    let resp = http().post(url(base, "device")).json(&json!({ "app_version": APP_VERSION, "os": std::env::consts::OS })).send().await.map_err(|e| format!("couldn't reach Rustpaw cloud ({e})"))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|e| format!("Rustpaw cloud sent a bad reply ({e})"))?;
    if !status.is_success() {
        return Err(v["error"]["message"].as_str().unwrap_or("registration failed").to_string());
    }
    v["token"].as_str().map(String::from).ok_or_else(|| "Rustpaw cloud sent no token".to_string())
}

/// Today's use of the free tier: (used, limit).
pub async fn quota(base: &str, token: &str) -> Result<(u64, u64), String> {
    let v: Value = http().get(url(base, "quota")).bearer_auth(token).send().await.map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())?;
    Ok((v["used"].as_u64().unwrap_or(0), v["limit"].as_u64().unwrap_or(0)))
}

async fn post(base: &str, token: &str, path: &str, body: &Value) -> Result<(), String> {
    let resp = http().post(url(base, path)).bearer_auth(token).json(body).send().await.map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", resp.status().as_u16()))
    }
}

pub async fn send_feedback(base: &str, token: &str, body: &Value) -> Result<(), String> {
    post(base, token, "feedback", body).await
}

pub async fn send_heartbeat(base: &str, token: &str, body: &Value) -> Result<(), String> {
    post(base, token, "heartbeat", body).await
}

pub async fn send_crash(base: &str, token: &str, body: &Value) -> Result<(), String> {
    post(base, token, "crash", body).await
}

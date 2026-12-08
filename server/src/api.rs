//! The HTTP API the Rustpaw app talks to (base URL ends in /v1).
//!
//! POST /v1/device                 register an install, get an anonymous token
//! POST /v1/chat/completions       OpenAI-compatible proxy to NVIDIA, 30 commands a day
//! GET  /v1/models                 the models the free tier offers
//! GET  /v1/quota                  {used, limit} for today
//! POST /v1/feedback|heartbeat|crash
//! GET  /admin/metrics             phase metrics (Bearer ADMIN_TOKEN)
//! GET  /healthz

use crate::limit::Limiter;
use crate::store::{DeviceId, Spend, Store, Usage};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct Settings {
    pub upstream_url: String,
    pub upstream_key: String,
    pub admin_token: String,
    pub daily_limit: u64,
    pub models: Vec<String>,
    /// USD per million prompt / completion tokens, for cost tracking.
    pub price_in: f64,
    pub price_out: f64,
    /// Cap on max_tokens per model call.
    pub max_tokens: u64,
    /// Take the client address from X-Forwarded-For (behind a proxy you trust).
    pub trust_proxy: bool,
}

impl Settings {
    pub fn from_env() -> Settings {
        let var = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        Settings {
            upstream_url: var("UPSTREAM_URL", "https://integrate.api.nvidia.com/v1"),
            upstream_key: var("UPSTREAM_KEY", ""),
            admin_token: var("ADMIN_TOKEN", ""),
            daily_limit: var("DAILY_LIMIT", "30").parse().unwrap_or(30),
            models: var("ALLOWED_MODELS", "nvidia/nemotron-3.5-bolt-e4b,nvidia/nemotron-3-super-120b-a12b,nvidia/nemotron-nano-12b-v2-vl").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            price_in: var("PRICE_IN_PER_M", "0").parse().unwrap_or(0.0),
            price_out: var("PRICE_OUT_PER_M", "0").parse().unwrap_or(0.0),
            max_tokens: var("MAX_TOKENS", "1024").parse().unwrap_or(1024),
            trust_proxy: var("TRUST_PROXY", "0") == "1",
        }
    }

    fn cost_micros(&self, prompt: i64, completion: i64) -> i64 {
        (prompt as f64 * self.price_in + completion as f64 * self.price_out).round() as i64
    }
}

pub struct AppState {
    pub store: Store,
    pub settings: Settings,
    pub http: reqwest::Client,
    /// Device registrations per client address: 10 an hour.
    pub register_limit: Limiter,
    /// Model calls per device: 20 a minute.
    pub chat_limit: Limiter,
    /// Reports per device: 30 an hour.
    pub report_limit: Limiter,
}

impl AppState {
    pub fn new(store: Store, settings: Settings) -> Arc<AppState> {
        Arc::new(AppState {
            store,
            settings,
            http: reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(120)).build().expect("http client"),
            register_limit: Limiter::new(10, Duration::from_secs(3600)),
            chat_limit: Limiter::new(20, Duration::from_secs(60)),
            report_limit: Limiter::new(30, Duration::from_secs(3600)),
        })
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/device", post(register))
        .route("/v1/models", get(models))
        .route("/v1/quota", get(quota))
        .route("/v1/chat/completions", post(chat).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/v1/feedback", post(|s, h, b| report(s, h, b, "feedback")))
        .route("/v1/heartbeat", post(|s, h, b| report(s, h, b, "heartbeat")))
        .route("/v1/crash", post(|s, h, b| report(s, h, b, "crash")))
        .route("/admin/metrics", get(metrics))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), client_ip))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

#[derive(Clone)]
struct ClientIp(String);

async fn client_ip(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let forwarded = st.settings.trust_proxy.then(|| req.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).map(|s| s.trim().to_string())).flatten();
    let ip = forwarded.or_else(|| req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_string())).unwrap_or_else(|| "unknown".into());
    req.extensions_mut().insert(ClientIp(ip));
    next.run(req).await
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
}

fn internal(e: anyhow::Error) -> Response {
    tracing::error!("{e:#}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "something went wrong on our side")
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn bearer(h: &HeaderMap) -> Option<&str> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim).filter(|t| !t.is_empty())
}

async fn auth(st: &AppState, h: &HeaderMap) -> Result<DeviceId, Response> {
    let Some(token) = bearer(h) else {
        return Err(error(StatusCode::UNAUTHORIZED, "no_token", "missing device token"));
    };
    match st.store.device(&hash_token(token)).await {
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(error(StatusCode::UNAUTHORIZED, "bad_token", "unknown device token")),
        Err(e) => Err(internal(e)),
    }
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

async fn register(State(st): State<Arc<AppState>>, Extension(ip): Extension<ClientIp>, body: Bytes) -> Response {
    if !st.register_limit.allow(&ip.0) {
        return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many new devices from this address; try again later");
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let token = format!("rp_{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let version = short(body["app_version"].as_str().unwrap_or(""), 32);
    let os = short(body["os"].as_str().unwrap_or(""), 16);
    match st.store.create_device(&hash_token(&token), &version, &os).await {
        Ok(_) => Json(json!({ "token": token, "daily_limit": st.settings.daily_limit })).into_response(),
        Err(e) => internal(e),
    }
}

async fn models(State(st): State<Arc<AppState>>) -> Response {
    let data: Vec<Value> = st.settings.models.iter().map(|m| json!({ "id": m, "object": "model", "owned_by": "rustpaw" })).collect();
    Json(json!({ "object": "list", "data": data })).into_response()
}

async fn quota(State(st): State<Arc<AppState>>, h: HeaderMap) -> Response {
    let device = match auth(&st, &h).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    match st.store.used_today(device).await {
        Ok(used) => Json(json!({ "used": used, "limit": st.settings.daily_limit })).into_response(),
        Err(e) => internal(e),
    }
}

async fn report(State(st): State<Arc<AppState>>, h: HeaderMap, Json(body): Json<Value>, kind: &'static str) -> Response {
    let device = match auth(&st, &h).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    if !st.report_limit.allow(&format!("{device}")) {
        return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many reports; try again later");
    }
    if !body.is_object() {
        return error(StatusCode::BAD_REQUEST, "bad_body", "expected a JSON object");
    }
    match st.store.save_report(device, kind, &body).await {
        Ok(()) => (StatusCode::NO_CONTENT, ()).into_response(),
        Err(e) => internal(e),
    }
}

async fn metrics(State(st): State<Arc<AppState>>, h: HeaderMap) -> Response {
    let ok = !st.settings.admin_token.is_empty() && bearer(&h).is_some_and(|t| constant_eq(t.as_bytes(), st.settings.admin_token.as_bytes()));
    if !ok {
        return error(StatusCode::UNAUTHORIZED, "admin_only", "admin token required");
    }
    match st.store.metrics().await {
        Ok(m) => Json(m).into_response(),
        Err(e) => internal(e),
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Token counts from an OpenAI-style `usage` object.
fn usage_of(v: &Value) -> Option<(i64, i64)> {
    let u = v.get("usage")?;
    if u.is_null() {
        return None;
    }
    Some((u["prompt_tokens"].as_i64().unwrap_or(0), u["completion_tokens"].as_i64().unwrap_or(0)))
}

/// Finds the usage chunk in a server-sent event stream, across chunk boundaries.
#[derive(Default)]
struct SseUsage {
    buf: String,
    found: Option<(i64, i64)>,
}

impl SseUsage {
    fn feed(&mut self, bytes: &[u8]) {
        self.buf.push_str(&String::from_utf8_lossy(bytes));
        while let Some(i) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=i).collect();
            if let Some(data) = line.trim().strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                    if let Some(u) = usage_of(&v) {
                        self.found = Some(u);
                    }
                }
            }
        }
    }
}

async fn chat(State(st): State<Arc<AppState>>, h: HeaderMap, Json(mut body): Json<Value>) -> Response {
    let device = match auth(&st, &h).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    if !st.chat_limit.allow(&format!("{device}")) {
        return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "slow down a little");
    }
    let model = body["model"].as_str().unwrap_or("").to_string();
    if !st.settings.models.contains(&model) {
        return error(StatusCode::BAD_REQUEST, "model_not_allowed", &format!("the free tier doesn't offer {model}"));
    }
    if st.settings.upstream_key.is_empty() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "not_configured", "the free tier isn't set up on this server");
    }
    // one user command may take several model calls: count it once
    let command = h.get("x-rustpaw-command").and_then(|v| v.to_str().ok()).map(|s| short(s, 64)).filter(|s| !s.is_empty()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    match st.store.spend_command(device, &command, st.settings.daily_limit).await {
        Ok(Spend::Ok(_)) => {}
        Ok(Spend::Exceeded(n)) => return error(StatusCode::TOO_MANY_REQUESTS, "quota_exceeded", &format!("you've used today's {n} free commands")),
        Err(e) => return internal(e),
    }
    // keep calls bounded
    let cap = st.settings.max_tokens;
    let asked = body["max_tokens"].as_u64().unwrap_or(cap);
    body["max_tokens"] = json!(asked.min(cap));
    let stream = body["stream"].as_bool().unwrap_or(false);
    if stream {
        body["stream_options"] = json!({ "include_usage": true });
    }
    let upstream = st.http.post(format!("{}/chat/completions", st.settings.upstream_url.trim_end_matches('/'))).bearer_auth(&st.settings.upstream_key).json(&body).send().await;
    let resp = match upstream {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("upstream unreachable: {e}");
            return error(StatusCode::BAD_GATEWAY, "upstream", "the model service is unreachable");
        }
    };
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        tracing::warn!("upstream {status}: {}", short(&text, 300));
        // never pass the upstream's auth errors on: the app would throw its device token away
        let code = if matches!(status.as_u16(), 401 | 403) { StatusCode::BAD_GATEWAY } else { StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY) };
        return error(code, "upstream", &format!("the model service said {}", status.as_u16()));
    }
    let ctype = resp.headers().get(header::CONTENT_TYPE).cloned().unwrap_or(HeaderValue::from_static("application/json"));
    if !stream {
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_GATEWAY, "upstream", &format!("the model service broke off ({e})")),
        };
        if let Some((p, c)) = serde_json::from_slice::<Value>(&bytes).ok().as_ref().and_then(usage_of) {
            let _ = st.store.add_usage(device, Usage { prompt_tokens: p, completion_tokens: c, cost_micros: st.settings.cost_micros(p, c) }).await;
        }
        return ([(header::CONTENT_TYPE, ctype)], bytes).into_response();
    }
    // pass the stream through as it arrives, noting the usage chunk on the way
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(32);
    let st2 = st.clone();
    tokio::spawn(async move {
        let mut up = resp.bytes_stream();
        let mut usage = SseUsage::default();
        while let Some(chunk) = up.next().await {
            match chunk {
                Ok(b) => {
                    usage.feed(&b);
                    if tx.send(Ok(b)).await.is_err() {
                        break; // the app hung up
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e))).await;
                    break;
                }
            }
        }
        let (p, c) = usage.found.unwrap_or((0, 0));
        let _ = st2.store.add_usage(device, Usage { prompt_tokens: p, completion_tokens: c, cost_micros: st2.settings.cost_micros(p, c) }).await;
    });
    let body = Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|c| (c, rx)) }));
    ([(header::CONTENT_TYPE, ctype), (header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))], body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// A fake NVIDIA endpoint: JSON, or SSE when asked to stream; 401 for model "bad-key".
    async fn fake_upstream() -> String {
        async fn completions(Json(b): Json<Value>) -> Response {
            if b["model"] == "bad-key" {
                return (StatusCode::UNAUTHORIZED, "no").into_response();
            }
            if b["stream"] == true {
                assert_eq!(b["stream_options"]["include_usage"], true);
                let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Me\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"ow\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500}}\n\ndata: [DONE]\n\n";
                return ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response();
            }
            assert!(b["max_tokens"].as_u64().unwrap() <= 1024);
            Json(json!({"choices":[{"message":{"role":"assistant","content":"Meow"}}],"usage":{"prompt_tokens":1000,"completion_tokens":1000}})).into_response()
        }
        let app = Router::new().route("/chat/completions", post(completions));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    async fn setup(limit: u64) -> (Router, Store) {
        let mut s = Settings::from_env();
        s.upstream_url = fake_upstream().await;
        s.upstream_key = "server-key".into();
        s.admin_token = "admin".into();
        s.daily_limit = limit;
        s.price_in = 0.5; // $0.50 per million tokens
        s.price_out = 1.5;
        s.models.push("bad-key".into());
        let store = Store::memory();
        (router(AppState::new(store.clone(), s)), store)
    }

    async fn call(app: &Router, method: &str, path: &str, token: Option<&str>, headers: &[(&str, &str)], body: Option<Value>) -> (StatusCode, String) {
        let mut b = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json");
        if let Some(t) = token {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let req = b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_default()).unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn new_device(app: &Router) -> String {
        let (s, body) = call(app, "POST", "/v1/device", None, &[], Some(json!({"app_version": "0.1.0", "os": "windows"}))).await;
        assert_eq!(s, StatusCode::OK, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()["token"].as_str().unwrap().to_string()
    }

    fn chat_body(stream: bool) -> Value {
        json!({"model": "nvidia/nemotron-3.5-bolt-e4b", "messages": [{"role": "user", "content": "hi"}], "max_tokens": 5000, "stream": stream})
    }

    #[tokio::test]
    async fn free_tier_counts_commands_not_model_calls() {
        let (app, _) = setup(2).await;
        let t = new_device(&app).await;
        for _ in 0..3 {
            let (s, body) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[("x-rustpaw-command", "c1")], Some(chat_body(false))).await;
            assert_eq!(s, StatusCode::OK, "{body}");
            assert!(body.contains("Meow"));
        }
        let (s, _) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[("x-rustpaw-command", "c2")], Some(chat_body(false))).await;
        assert_eq!(s, StatusCode::OK);
        let (_, q) = call(&app, "GET", "/v1/quota", Some(&t), &[], None).await;
        assert_eq!(serde_json::from_str::<Value>(&q).unwrap(), json!({"used": 2, "limit": 2}));
        // the app looks for "quota_exceeded" in a 429
        let (s, body) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[("x-rustpaw-command", "c3")], Some(chat_body(false))).await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
        assert!(body.contains("quota_exceeded"), "{body}");
    }

    #[tokio::test]
    async fn streams_pass_through_and_cost_is_tracked() {
        let (app, store) = setup(30).await;
        let t = new_device(&app).await;
        let (s, body) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[("x-rustpaw-command", "s1")], Some(chat_body(true))).await;
        assert_eq!(s, StatusCode::OK);
        assert!(body.contains("\"Me\"") && body.contains("[DONE]"), "{body}");
        let (_, body) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[("x-rustpaw-command", "s2")], Some(chat_body(false))).await;
        assert!(body.contains("Meow"));
        // usage is recorded after the stream ends
        tokio::time::sleep(Duration::from_millis(100)).await;
        let m = store.metrics().await.unwrap();
        assert_eq!(m["hosted"]["model_calls_30d"], 2);
        // stream: 1000*0.5 + 500*1.5 = 1250; plain: 1000*0.5 + 1000*1.5 = 2000 micro-dollars
        assert_eq!(m["hosted"]["cost_usd_30d"], 0.00325);
        assert_eq!(m["hosted"]["cost_per_user_usd_30d"], 0.00325);
    }

    #[tokio::test]
    async fn rejects_bad_tokens_models_and_upstream_auth_errors() {
        let (app, _) = setup(30).await;
        let (s, body) = call(&app, "POST", "/v1/chat/completions", Some("rp_nope"), &[], Some(chat_body(false))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{body}");
        let (s, _) = call(&app, "GET", "/v1/quota", None, &[], None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let t = new_device(&app).await;
        let (s, body) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[], Some(json!({"model": "gpt-9", "messages": []}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert!(body.contains("model_not_allowed"));
        // the server's own key failing must not look like the device token failing
        let (s, _) = call(&app, "POST", "/v1/chat/completions", Some(&t), &[], Some(json!({"model": "bad-key", "messages": []}))).await;
        assert_eq!(s, StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn reports_metrics_and_registration_limits() {
        let (app, _) = setup(30).await;
        let t = new_device(&app).await;
        for (path, body) in [("/v1/feedback", json!({"text": "love the cat"})), ("/v1/heartbeat", json!({"sessions": 4, "crashes": 0, "ram_mb": 18.5})), ("/v1/crash", json!({"report": "panicked"}))] {
            let (s, b) = call(&app, "POST", path, Some(&t), &[], Some(body)).await;
            assert_eq!(s, StatusCode::NO_CONTENT, "{path}: {b}");
        }
        let (s, _) = call(&app, "GET", "/admin/metrics", Some(&t), &[], None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, m) = call(&app, "GET", "/admin/metrics", Some("admin"), &[], None).await;
        assert_eq!(s, StatusCode::OK);
        let m: Value = serde_json::from_str(&m).unwrap();
        assert_eq!(m["feedback_7d"], 1);
        assert_eq!(m["crash_reports_7d"], 1);
        assert_eq!(m["heartbeats_7d"]["crash_free_sessions"], 1.0);
        // 10 registrations an hour per address (this one made one already)
        for _ in 0..9 {
            new_device(&app).await;
        }
        let (s, _) = call(&app, "POST", "/v1/device", None, &[], Some(json!({}))).await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    }

    #[test]
    fn finds_usage_split_across_chunks() {
        let mut u = SseUsage::default();
        u.feed(b"data: {\"choices\":[]}\n\ndata: {\"usage\":{\"prompt_");
        assert_eq!(u.found, None);
        u.feed(b"tokens\":7,\"completion_tokens\":3}}\n\ndata: [DONE]\n\n");
        assert_eq!(u.found, Some((7, 3)));
    }
}

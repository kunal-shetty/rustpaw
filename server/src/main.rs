//! rustpaw-server: the Rustpaw cloud. Runs the hosted free tier (an OpenAI-compatible proxy to
//! NVIDIA with 30 free commands a day per anonymous device), and takes beta feedback, opt-in
//! heartbeats and opt-in crash reports.
//!
//! Configured by environment variables:
//!   DATABASE_URL     Postgres (memory if unset: for local tries only, nothing is kept)
//!   UPSTREAM_KEY     the NVIDIA API key the free tier uses
//!   UPSTREAM_URL     default https://integrate.api.nvidia.com/v1
//!   ADMIN_TOKEN      for GET /admin/metrics
//!   DAILY_LIMIT      free commands per device per day (30)
//!   ALLOWED_MODELS   comma-separated model ids
//!   PRICE_IN_PER_M, PRICE_OUT_PER_M   USD per million tokens, for cost tracking
//!   MAX_TOKENS       cap per model call (1024)
//!   TRUST_PROXY=1    read the client address from X-Forwarded-For
//!   BIND             default 0.0.0.0:8080

mod api;
mod limit;
mod store;

use std::net::SocketAddr;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info".into())).init();
    let settings = api::Settings::from_env();
    if settings.upstream_key.is_empty() {
        tracing::warn!("UPSTREAM_KEY is not set: chat requests will get 503");
    }
    let store = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => store::Store::postgres(&url).await?,
        _ => {
            tracing::warn!("DATABASE_URL is not set: using memory, nothing is kept");
            store::Store::memory()
        }
    };
    let state = api::AppState::new(store, settings);
    let app = api::router(state);
    let bind = std::env::var("BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!("listening on {bind}");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

//! Run the agent test set against the real model.
//!
//!   cargo run -p brain --example eval [-- --model <id>] [--runs N]
//!
//! Local cases are checked offline (they never reach the model). For every other case the
//! model gets the real system prompt and tool list; it passes when its first tool call is one
//! of the expected tools (or, for "answer", when it replies without a tool). Nothing runs on
//! the machine: tool calls are only compared, never executed. Exits 1 below 85%.

use brain::llm::{Client, Message};
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Set {
    case: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    text: String,
    expect: String,
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let cfg = brain::Config::load();
    let model = flag("--model").unwrap_or(cfg.ai.model_fast.clone());
    let runs: usize = flag("--runs").and_then(|r| r.parse().ok()).unwrap_or(1).max(1);
    let client = brain::make_client(&cfg);
    if !client.has_key() {
        eprintln!("No API key: set NVIDIA_API_KEY, or /key in the app.");
        std::process::exit(2);
    }
    let set: Set = toml::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/eval/commands.toml")).unwrap()).unwrap();
    let tools = brain::tools::definitions_for(true);
    let system = brain::agent::system_prompt(&brain::safety::home());
    let (mut pass, mut total) = (0usize, 0usize);
    let mut latencies = Vec::new();
    println!("model: {model}  runs per case: {runs}\n");
    for c in &set.case {
        for _ in 0..runs {
            total += 1;
            let (ok, got, ms) = if let Some(route) = c.expect.strip_prefix("local:") {
                let got = brain::local::parse(&c.text).map(|l| l.kind()).unwrap_or_else(|| "model".into());
                (got == route, format!("local:{got}"), 0)
            } else {
                run_model(&client, &model, &system, &tools, &c.text, &c.expect, &mut latencies).await
            };
            if ok {
                pass += 1;
            }
            println!("{} {:<60} {:<28} {}", if ok { "PASS" } else { "FAIL" }, c.text, got, if ms > 0 { format!("{ms} ms") } else { String::new() });
        }
    }
    latencies.sort_unstable();
    let median = latencies.get(latencies.len() / 2).copied().unwrap_or(0);
    let rate = pass as f64 * 100.0 / total.max(1) as f64;
    println!("\n{pass}/{total} passed ({rate:.1}%), median model reply {median} ms");
    println!("gate: 85% pass and median under 3000 ms -> {}", if rate >= 85.0 && median < 3000 { "MET" } else { "NOT MET" });
    if rate < 85.0 {
        std::process::exit(1);
    }
}

async fn run_model(client: &Client, model: &str, system: &str, tools: &serde_json::Value, text: &str, expect: &str, latencies: &mut Vec<u64>) -> (bool, String, u64) {
    let messages = vec![Message::system(system), Message::user(text)];
    let t = Instant::now();
    let r = client.chat(model, &messages, tools, Duration::from_secs(30)).await;
    let ms = t.elapsed().as_millis() as u64;
    latencies.push(ms);
    match r {
        Ok(m) => {
            let first = m.tool_calls.as_ref().and_then(|c| c.first()).map(|c| c.function.name.clone());
            match (expect.strip_prefix("tool:"), first) {
                (Some(want), Some(got)) => (want.split('|').any(|w| w == got), got, ms),
                (Some(_), None) => (false, "answered".into(), ms),
                (None, Some(got)) => (false, got, ms),
                (None, None) => (true, "answered".into(), ms),
            }
        }
        Err(e) => (false, format!("error: {e}"), ms),
    }
}

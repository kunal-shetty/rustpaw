//! A plain OpenAI-compatible chat-completions client with tool calling, pointed at NVIDIA's
//! endpoint by default (https://integrate.api.nvidia.com/v1).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Message {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_type")]
    pub kind: String,
    pub function: FunctionCall,
}

fn function_type() -> String {
    "function".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FunctionCall {
    pub name: String,
    /// JSON-encoded arguments, as the API sends them.
    #[serde(default)]
    pub arguments: String,
}

impl Message {
    pub fn system(s: impl Into<String>) -> Self {
        Message { role: "system".into(), content: Some(s.into()), ..Default::default() }
    }
    pub fn user(s: impl Into<String>) -> Self {
        Message { role: "user".into(), content: Some(s.into()), ..Default::default() }
    }
    pub fn assistant(s: impl Into<String>) -> Self {
        Message { role: "assistant".into(), content: Some(s.into()), ..Default::default() }
    }
    pub fn tool(id: &str, content: String) -> Self {
        Message { role: "tool".into(), content: Some(content), tool_call_id: Some(id.into()), ..Default::default() }
    }
}

#[derive(Debug)]
pub enum LlmError {
    NoKey,
    Auth,
    RateLimited,
    /// The hosted free tier's daily allowance is used up.
    Quota(String),
    Timeout,
    Http(String),
    Bad(String),
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LlmError::NoKey => write!(f, "no API key set"),
            LlmError::Auth => write!(f, "the API key was rejected"),
            LlmError::RateLimited => write!(f, "rate limited by the API"),
            LlmError::Quota(m) => write!(f, "{m}"),
            LlmError::Timeout => write!(f, "the model took too long"),
            LlmError::Http(e) => write!(f, "network error: {e}"),
            LlmError::Bad(e) => write!(f, "unexpected reply: {e}"),
        }
    }
}

impl std::error::Error for LlmError {}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    pub base_url: String,
    api_key: Option<String>,
    /// Sent as `X-Rustpaw-Command` so the hosted tier counts commands, not model calls.
    command_id: Option<String>,
}

/// Accumulates a streamed (SSE) chat completion.
#[derive(Default, Debug)]
pub struct StreamAcc {
    pub content: String,
    /// (id, name, arguments) by tool-call index
    pub calls: Vec<(String, String, String)>,
    pub done: bool,
}

impl StreamAcc {
    /// Feed one SSE line. Returns an error for an error event.
    pub fn feed_line(&mut self, line: &str) -> Result<(), LlmError> {
        let Some(data) = line.trim_end_matches('\r').strip_prefix("data:") else { return Ok(()) };
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        if data.is_empty() {
            return Ok(());
        }
        let v: Value = serde_json::from_str(data).map_err(|e| LlmError::Bad(format!("bad stream chunk: {e}")))?;
        if let Some(err) = v.get("error") {
            return Err(LlmError::Bad(err["message"].as_str().unwrap_or("stream error").to_string()));
        }
        let delta = &v["choices"][0]["delta"];
        if let Some(c) = delta["content"].as_str() {
            self.content.push_str(c);
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for (n, c) in calls.iter().enumerate() {
                let i = c["index"].as_u64().map(|i| i as usize).unwrap_or(n);
                if self.calls.len() <= i {
                    self.calls.resize(i + 1, Default::default());
                }
                let slot = &mut self.calls[i];
                if let Some(id) = c["id"].as_str() {
                    slot.0 = id.to_string();
                }
                if let Some(name) = c["function"]["name"].as_str() {
                    slot.1.push_str(name);
                }
                if let Some(a) = c["function"]["arguments"].as_str() {
                    slot.2.push_str(a);
                }
            }
        }
        Ok(())
    }

    /// The reply text the user may see so far (reasoning stripped).
    pub fn visible(&self) -> String {
        strip_thinking(&self.content)
    }

    pub fn into_message(self) -> Message {
        let calls: Vec<ToolCall> = self
            .calls
            .into_iter()
            .map(|(id, name, arguments)| ToolCall { id, kind: "function".into(), function: FunctionCall { name, arguments } })
            .collect();
        let content = if self.content.is_empty() { None } else { Some(self.content) };
        normalize(Message { role: "assistant".into(), content, tool_calls: if calls.is_empty() { None } else { Some(calls) }, tool_call_id: None })
    }
}

/// Remove `<think>...</think>` reasoning that some models put in `content`.
pub fn strip_thinking(s: &str) -> String {
    let mut out = s.to_string();
    while let Some(a) = out.find("<think>") {
        match out[a..].find("</think>") {
            Some(b) => out.replace_range(a..a + b + "</think>".len(), ""),
            None => {
                out.truncate(a);
                break;
            }
        }
    }
    out.trim().to_string()
}

impl Client {
    pub fn new(base_url: &str, api_key: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .pool_idle_timeout(Duration::from_secs(30))
            .user_agent(concat!("Rustpaw/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Client { http, base_url: base_url.trim_end_matches('/').to_string(), api_key, command_id: None }
    }

    /// The same client, tagging its calls with one user command.
    pub fn for_command(&self, id: &str) -> Client {
        Client { command_id: Some(id.to_string()), ..self.clone() }
    }

    pub fn has_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// One chat-completions call. Returns the assistant message (content and/or tool calls).
    pub async fn chat(&self, model: &str, messages: &[Message], tools: &Value, timeout: Duration) -> Result<Message, LlmError> {
        let key = self.api_key.as_deref().ok_or(LlmError::NoKey)?;
        let mut body = json!({
            "model": model,
            "messages": messages,
            "temperature": 0.3,
            "top_p": 0.95,
            "max_tokens": 600,
            "stream": false,
        });
        if tools.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            body["tools"] = tools.clone();
            body["tool_choice"] = json!("auto");
        }
        let text = self.post(key, &body, timeout).await?;
        parse_completion(&text)
    }

    /// Ask a vision model about one image (base64 JPEG). Returns the reply text.
    pub async fn vision(&self, model: &str, jpeg_b64: &str, prompt: &str, timeout: Duration) -> Result<String, LlmError> {
        let key = self.api_key.as_deref().ok_or(LlmError::NoKey)?;
        let body = json!({
            "model": model,
            "messages": [
                {"role": "system", "content": "/no_think"},
                {"role": "user", "content": [
                    {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{jpeg_b64}")}},
                    {"type": "text", "text": prompt}
                ]}
            ],
            "temperature": 0.1,
            "max_tokens": 400,
            "stream": false,
        });
        let text = self.post(key, &body, timeout).await?;
        Ok(parse_completion(&text)?.content.unwrap_or_default())
    }

    /// Like [`Client::chat`], but streams: `on_text` gets the visible reply so far each time it
    /// grows (only while no tool call has started). Falls back to a plain JSON reply if the
    /// endpoint doesn't stream.
    pub async fn chat_stream(&self, model: &str, messages: &[Message], tools: &Value, timeout: Duration, on_text: &mut (dyn FnMut(&str) + Send)) -> Result<Message, LlmError> {
        let key = self.api_key.as_deref().ok_or(LlmError::NoKey)?;
        let mut body = json!({
            "model": model,
            "messages": messages,
            "temperature": 0.3,
            "top_p": 0.95,
            "max_tokens": 600,
            "stream": true,
        });
        if tools.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            body["tools"] = tools.clone();
            body["tool_choice"] = json!("auto");
        }
        let mut resp = self.send(key, &body, timeout).await?;
        let is_sse = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.contains("event-stream")).unwrap_or(false);
        if !is_sse {
            let text = resp.text().await.map_err(map_err)?;
            return parse_completion(&text);
        }
        let mut acc = StreamAcc::default();
        let mut buf: Vec<u8> = Vec::new();
        let mut shown = String::new();
        while let Some(chunk) = resp.chunk().await.map_err(map_err)? {
            buf.extend_from_slice(&chunk);
            while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=nl).collect();
                acc.feed_line(&String::from_utf8_lossy(&line[..line.len() - 1]))?;
            }
            if acc.calls.is_empty() {
                let v = acc.visible();
                if v != shown && !v.is_empty() {
                    on_text(&v);
                    shown = v;
                }
            }
            if acc.done {
                break;
            }
        }
        if !buf.is_empty() {
            acc.feed_line(&String::from_utf8_lossy(&buf))?;
        }
        Ok(acc.into_message())
    }

    async fn send(&self, key: &str, body: &Value, timeout: Duration) -> Result<reqwest::Response, LlmError> {
        let mut req = self.http.post(format!("{}/chat/completions", self.base_url)).bearer_auth(key).json(body).timeout(timeout);
        if let Some(id) = &self.command_id {
            req = req.header("X-Rustpaw-Command", id);
        }
        let resp = req.send().await.map_err(map_err)?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        Err(match status {
            401 | 403 => LlmError::Auth,
            429 if text.contains("quota_exceeded") => {
                let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(String::from));
                LlmError::Quota(msg.unwrap_or_else(|| "today's free commands are used up".into()))
            }
            429 => LlmError::RateLimited,
            s => LlmError::Http(format!("HTTP {s}: {}", text.chars().take(200).collect::<String>())),
        })
    }

    async fn post(&self, key: &str, body: &Value, timeout: Duration) -> Result<String, LlmError> {
        let resp = self.send(key, body, timeout).await?;
        resp.text().await.map_err(map_err)
    }

    /// GET /models: the model ids this endpoint offers.
    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let key = self.api_key.as_deref().ok_or(LlmError::NoKey)?;
        let resp = self
            .http
            .get(format!("{}/models", self.base_url))
            .bearer_auth(key)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| LlmError::Http(e.to_string()))?;
        if resp.status().as_u16() == 401 {
            return Err(LlmError::Auth);
        }
        let v: Value = resp.json().await.map_err(|e| LlmError::Bad(e.to_string()))?;
        Ok(v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default())
    }
}

fn map_err(e: reqwest::Error) -> LlmError {
    if e.is_timeout() {
        LlmError::Timeout
    } else {
        LlmError::Http(e.to_string())
    }
}

pub fn parse_completion(text: &str) -> Result<Message, LlmError> {
    let v: Value = serde_json::from_str(text).map_err(|e| LlmError::Bad(e.to_string()))?;
    let m = v["choices"][0]["message"].clone();
    if m.is_null() {
        return Err(LlmError::Bad("no choices in reply".into()));
    }
    let msg: Message = serde_json::from_value(m).map_err(|e| LlmError::Bad(e.to_string()))?;
    Ok(normalize(msg))
}

/// Tidy an assistant message: strip reasoning, give tool calls ids and JSON arguments.
fn normalize(mut msg: Message) -> Message {
    msg.role = "assistant".into();
    if let Some(c) = &msg.content {
        msg.content = Some(strip_thinking(c));
    }
    if let Some(calls) = &mut msg.tool_calls {
        calls.retain(|c| !c.function.name.is_empty());
        for (i, c) in calls.iter_mut().enumerate() {
            if c.id.is_empty() {
                c.id = format!("call_{i}");
            }
            if c.function.arguments.trim().is_empty() {
                c.function.arguments = "{}".into();
            }
        }
        if calls.is_empty() {
            msg.tool_calls = None;
        }
    }
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_calls_and_strips_thinking() {
        let raw = r#"{"choices":[{"message":{"role":"assistant","content":"<think>hmm</think>On it!","tool_calls":[{"id":"","type":"function","function":{"name":"find_file","arguments":"{\"query\":\"resume\"}"}}]}}]}"#;
        let m = parse_completion(raw).unwrap();
        assert_eq!(m.content.as_deref(), Some("On it!"));
        let calls = m.tool_calls.unwrap();
        assert_eq!(calls[0].id, "call_0");
        assert_eq!(calls[0].function.name, "find_file");
    }

    #[test]
    fn accumulates_a_streamed_reply() {
        let mut acc = StreamAcc::default();
        for l in [
            r#"data: {"choices":[{"delta":{"role":"assistant","content":"<think>hm"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"</think>Found "}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"it!"}}]}"#,
            ": keep-alive",
            "data: [DONE]",
        ] {
            acc.feed_line(l).unwrap();
        }
        assert!(acc.done);
        assert_eq!(acc.visible(), "Found it!");
        let m = acc.into_message();
        assert_eq!(m.content.as_deref(), Some("Found it!"));
        assert!(m.tool_calls.is_none());
    }

    #[test]
    fn accumulates_streamed_tool_calls() {
        let mut acc = StreamAcc::default();
        for l in [
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c9","function":{"name":"find_file","arguments":"{\"que"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"ry\":\"cv\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"name":"set_timer"}}]}}]}"#,
        ] {
            acc.feed_line(l).unwrap();
        }
        let m = acc.into_message();
        let calls = m.tool_calls.unwrap();
        assert_eq!(calls[0].id, "c9");
        assert_eq!(calls[0].function.arguments, r#"{"query":"cv"}"#);
        assert_eq!(calls[1].id, "call_1");
        assert_eq!(calls[1].function.arguments, "{}");
        assert!(StreamAcc::default().feed_line(r#"data: {"error":{"message":"boom"}}"#).is_err());
    }

    #[test]
    fn message_serialisation_omits_empty_fields() {
        let s = serde_json::to_string(&Message::user("hi")).unwrap();
        assert_eq!(s, r#"{"role":"user","content":"hi"}"#);
    }
}

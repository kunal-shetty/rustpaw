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
        Client { http, base_url: base_url.trim_end_matches('/').to_string(), api_key }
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

    async fn post(&self, key: &str, body: &Value, timeout: Duration) -> Result<String, LlmError> {
        let req = self.http.post(format!("{}/chat/completions", self.base_url)).bearer_auth(key).json(body).timeout(timeout).send();
        let resp = req.await.map_err(|e| if e.is_timeout() { LlmError::Timeout } else { LlmError::Http(e.to_string()) })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| if e.is_timeout() { LlmError::Timeout } else { LlmError::Http(e.to_string()) })?;
        match status.as_u16() {
            200..=299 => {}
            401 | 403 => return Err(LlmError::Auth),
            429 => return Err(LlmError::RateLimited),
            s => return Err(LlmError::Http(format!("HTTP {s}: {}", text.chars().take(200).collect::<String>()))),
        }
        Ok(text)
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

pub fn parse_completion(text: &str) -> Result<Message, LlmError> {
    let v: Value = serde_json::from_str(text).map_err(|e| LlmError::Bad(e.to_string()))?;
    let m = v["choices"][0]["message"].clone();
    if m.is_null() {
        return Err(LlmError::Bad("no choices in reply".into()));
    }
    let mut msg: Message = serde_json::from_value(m).map_err(|e| LlmError::Bad(e.to_string()))?;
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
    Ok(msg)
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
    fn message_serialisation_omits_empty_fields() {
        let s = serde_json::to_string(&Message::user("hi")).unwrap();
        assert_eq!(s, r#"{"role":"user","content":"hi"}"#);
    }
}

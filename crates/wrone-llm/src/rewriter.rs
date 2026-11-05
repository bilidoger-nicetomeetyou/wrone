//! HTTP client for the managed `llama-server` (enabled with `llama`).
//!
//! Only `POST /v1/chat/completions` is used. The request carries the fixed
//! dictation system prompt, the API key stays in the `Authorization` header,
//! and the response is validated before it can replace the raw transcript.
//!
//! Privacy: the transcript and the model output are never logged. Debug logs
//! contain only character counts and elapsed time (F-03).

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use wrone_foundation::contracts::{RewriteRequest, RewriteResult};
use wrone_foundation::{Result, WroneError};

use crate::TextRewriter;
use crate::prompt::{SYSTEM_PROMPT, user_prompt};
use crate::server::LlamaServer;
use crate::validate::sanitize_output;

/// Default per-request budget, matching `[llm].timeout_ms`.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1500);
/// Default completion cap; dictation cleanups are short.
pub const DEFAULT_MAX_TOKENS: u32 = 256;

/// Everything the rewriter needs to reach one loopback sidecar.
#[derive(Clone)]
pub struct LlamaRewriterConfig {
    /// `http://127.0.0.1:<port>` (no path).
    pub base_url: String,
    pub api_key: String,
    /// Optional model name; llama-server ignores it when one model is loaded.
    pub model: Option<String>,
    pub timeout: Duration,
    pub max_tokens: u32,
    pub temperature: f32,
}

impl std::fmt::Debug for LlamaRewriterConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlamaRewriterConfig")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("timeout", &self.timeout)
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .finish()
    }
}

impl LlamaRewriterConfig {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: api_key.into(),
            model: None,
            timeout: DEFAULT_TIMEOUT,
            max_tokens: DEFAULT_MAX_TOKENS,
            temperature: 0.0,
        }
    }
}

/// Client bound to one running [`LlamaServer`].
pub struct LlamaRewriter {
    client: reqwest::Client,
    endpoint: String,
    api_key: String,
    model: Option<String>,
    max_tokens: u32,
    temperature: f32,
}

impl LlamaRewriter {
    pub fn new(config: LlamaRewriterConfig) -> Result<Self> {
        validate_base_url(&config.base_url)?;
        if config.api_key.trim().is_empty() {
            return Err(WroneError::Llm("llama-server API key is empty".into()));
        }
        if config.timeout.is_zero() {
            return Err(WroneError::Llm("llm.timeout_ms must be > 0".into()));
        }
        // `no_proxy` keeps loopback traffic direct even when the desktop
        // session exports HTTP_PROXY (F-07).
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .no_proxy()
            .user_agent(concat!("wrone/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|err| WroneError::Llm(format!("cannot build HTTP client: {err}")))?;
        let endpoint = format!(
            "{}/v1/chat/completions",
            config.base_url.trim_end_matches('/')
        );
        Ok(Self {
            client,
            endpoint,
            api_key: config.api_key,
            model: config.model,
            max_tokens: config.max_tokens,
            temperature: config.temperature,
        })
    }

    /// Convenience constructor for a freshly started sidecar.
    pub fn from_server(server: &LlamaServer, timeout: Duration, max_tokens: u32) -> Result<Self> {
        let mut config = LlamaRewriterConfig::new(server.base_url(), server.api_key());
        config.timeout = timeout;
        config.max_tokens = max_tokens;
        Self::new(config)
    }

    /// Endpoint used for chat completions (diagnostics only).
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

#[async_trait]
impl TextRewriter for LlamaRewriter {
    fn name(&self) -> &str {
        "llama-server"
    }

    async fn rewrite(&self, request: RewriteRequest) -> Result<RewriteResult> {
        let prompt = user_prompt(&request.text);
        let payload = ChatRequest {
            model: self.model.as_deref(),
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: SYSTEM_PROMPT,
                },
                ChatMessage {
                    role: "user",
                    content: &prompt,
                },
            ],
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            stream: false,
            // Qwen3 and other hybrid-reasoning templates otherwise spend the
            // whole completion budget inside `reasoning_content` and leave
            // `content` empty. Dictation cleanup never wants chain-of-thought.
            chat_template_kwargs: ChatTemplateKwargs {
                enable_thinking: false,
            },
        };

        let started = std::time::Instant::now();
        let response = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .json(&payload)
            .send()
            .await
            .map_err(classify_transport_error)?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(WroneError::Llm(format!(
                "llama-server returned HTTP {}: {}",
                status.as_u16(),
                snippet(&body)
            )));
        }

        let parsed: ChatResponse = response
            .json()
            .await
            .map_err(|err| WroneError::Llm(format!("invalid chat-completion response: {err}")))?;
        let message = parsed
            .choices
            .into_iter()
            .next()
            .map(|choice| choice.message);
        let content = message
            .as_ref()
            .map(|message| message.content.trim())
            .unwrap_or_default();
        let content = strip_thinking(content);
        if content.is_empty() {
            let reason = if message
                .as_ref()
                .and_then(|message| message.reasoning_content.as_deref())
                .is_some_and(|reasoning| !reasoning.trim().is_empty())
            {
                "the model produced only reasoning tokens; the chat template did not honor enable_thinking=false"
            } else {
                "llama-server returned an empty completion"
            };
            return Err(WroneError::Llm(reason.into()));
        }

        let elapsed_ms = started.elapsed().as_millis();
        match sanitize_output(&request.text, &content, request.language) {
            Some(text) => {
                tracing::debug!(
                    elapsed_ms,
                    input_chars = request.text.chars().count(),
                    output_chars = text.chars().count(),
                    "LLM rewrite accepted"
                );
                Ok(RewriteResult {
                    text,
                    used_llm: true,
                    reason: None,
                })
            }
            None => {
                tracing::debug!(
                    elapsed_ms,
                    input_chars = request.text.chars().count(),
                    output_chars = content.chars().count(),
                    "LLM rewrite rejected by validator"
                );
                Ok(RewriteResult::passthrough(
                    request.text,
                    "llm output rejected by validator",
                ))
            }
        }
    }
}

/// Strip a leading `<think>…</think>` block.
///
/// Thinking is disabled in the request, but some templates/models still emit
/// the wrapper; the transcript must never contain the model's deliberation.
fn strip_thinking(content: &str) -> String {
    const OPEN: &str = "\x3cthink\x3e";
    const OPEN_LONG: &str = "\x3cthinking\x3e";
    const CLOSE: &str = "\x3c/think\x3e";
    const CLOSE_LONG: &str = "\x3c/thinking\x3e";
    const CLOSE_FULL_WIDTH: &str = "\x3c｜end▁of▁thinking｜\x3e";

    let trimmed = content.trim();
    let Some(rest) = trimmed
        .strip_prefix(OPEN)
        .or_else(|| trimmed.strip_prefix(OPEN_LONG))
    else {
        return trimmed.to_string();
    };
    match rest
        .split_once(CLOSE)
        .or_else(|| rest.split_once(CLOSE_LONG))
        .or_else(|| rest.split_once(CLOSE_FULL_WIDTH))
    {
        Some((_, answer)) => answer.trim().to_string(),
        // An unterminated block means the model ran out of budget while still
        // thinking; treat it as empty so the caller falls back to the raw text.
        None => String::new(),
    }
}

fn classify_transport_error(err: reqwest::Error) -> WroneError {
    if err.is_timeout() {
        WroneError::Timeout("llama-server request timed out".into())
    } else if err.is_connect() {
        WroneError::Llm(format!("cannot reach llama-server: {err}"))
    } else {
        WroneError::Llm(format!("llama-server request failed: {err}"))
    }
}

/// Keep an error body short; it never contains the transcript by design, but
/// truncation also keeps CLI output readable.
fn snippet(body: &str) -> String {
    body.trim().chars().take(160).collect()
}

fn validate_base_url(base_url: &str) -> Result<()> {
    let url = reqwest::Url::parse(base_url)
        .map_err(|err| WroneError::Llm(format!("invalid llm base URL `{base_url}`: {err}")))?;
    if url.scheme() != "http" {
        return Err(WroneError::Llm(format!(
            "llama-server must be reached over plain HTTP on loopback, got `{base_url}` (F-07)"
        )));
    }
    let host = url
        .host_str()
        .ok_or_else(|| WroneError::Llm(format!("llm base URL has no host: `{base_url}`")))?;
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !loopback {
        return Err(WroneError::Llm(format!(
            "llm base URL must be loopback (F-07), got `{host}`"
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(WroneError::Llm(
            "llm base URL must not embed credentials".into(),
        ));
    }
    Ok(())
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
    max_tokens: u32,
    stream: bool,
    chat_template_kwargs: ChatTemplateKwargs,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ChatTemplateKwargs {
    enable_thinking: bool,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessageResponse,
}

#[derive(Deserialize)]
struct ChatMessageResponse {
    #[serde(default)]
    content: String,
    #[serde(default)]
    reasoning_content: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use wrone_foundation::contracts::Language;

    #[derive(Debug, Default, Clone)]
    struct Captured {
        request_line: String,
        headers: String,
        body: String,
    }

    #[derive(Clone)]
    enum Behavior {
        Success(String),
        Status(u16, String),
        Delay(Duration, String),
    }

    /// Serve exactly one HTTP request and return the base URL plus capture.
    fn fake_server(behavior: Behavior) -> (String, Arc<Mutex<Captured>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Captured::default()));
        let capture = Arc::clone(&captured);
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let request = read_request(&mut stream);
            *capture.lock().unwrap() = request;

            let (status, body, content_type) = match behavior {
                Behavior::Success(content) => (
                    200,
                    format!(
                        r#"{{"choices":[{{"message":{{"role":"assistant","content":{}}}}}]}}"#,
                        json_string(&content)
                    ),
                    "application/json",
                ),
                Behavior::Status(code, body) => (code, body, "text/plain"),
                Behavior::Delay(delay, content) => {
                    thread::sleep(delay);
                    (
                        200,
                        format!(
                            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
                            json_string(&content)
                        ),
                        "application/json",
                    )
                }
            };
            let reason = if status == 200 { "OK" } else { "ERR" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        (format!("http://{addr}"), captured)
    }

    fn json_string(value: &str) -> String {
        serde_json::to_string(value).unwrap()
    }

    fn read_request(stream: &mut std::net::TcpStream) -> Captured {
        let mut raw = Vec::new();
        let mut chunk = [0_u8; 1024];
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&chunk[..n]);
            if let Some(index) = find_headers_end(&raw) {
                let headers = String::from_utf8_lossy(&raw[..index + 4]).to_string();
                let length = content_length(&headers);
                let mut body = raw[index + 4..].to_vec();
                while body.len() < length {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                body.truncate(length);
                return Captured {
                    request_line: headers.lines().next().unwrap_or_default().to_string(),
                    headers,
                    body: String::from_utf8_lossy(&body).to_string(),
                };
            }
        }
        Captured::default()
    }

    fn find_headers_end(raw: &[u8]) -> Option<usize> {
        raw.windows(4).position(|window| window == b"\r\n\r\n")
    }

    fn content_length(headers: &str) -> usize {
        headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())
                    .flatten()
            })
            .unwrap_or(0)
    }

    fn rewriter(base_url: &str, timeout: Duration) -> LlamaRewriter {
        let mut config = LlamaRewriterConfig::new(base_url, "test-key");
        config.timeout = timeout;
        LlamaRewriter::new(config).unwrap()
    }

    fn request(text: &str, language: Language) -> RewriteRequest {
        RewriteRequest {
            text: text.into(),
            language,
        }
    }

    #[tokio::test]
    async fn posts_chat_completion_with_bearer_key() {
        let (base_url, captured) = fake_server(Behavior::Success("我们明天下午三点开会。".into()));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);

        let result = rewriter
            .rewrite(request("嗯那个我们明天下午三点开会", Language::Zh))
            .await
            .unwrap();
        assert_eq!(result.text, "我们明天下午三点开会。");
        assert!(result.used_llm);

        let captured = captured.lock().unwrap();
        assert!(
            captured
                .request_line
                .starts_with("POST /v1/chat/completions "),
            "{}",
            captured.request_line
        );
        assert!(
            captured
                .headers
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key"),
            "{}",
            captured.headers
        );
        let body: serde_json::Value = serde_json::from_str(&captured.body).unwrap();
        assert_eq!(body["temperature"], 0.0);
        assert_eq!(body["stream"], false);
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(body["messages"][0]["role"], "system");
        assert!(
            body["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("我们明天下午三点开会")
        );
        // The transcript must not be logged, but the request obviously carries it.
        assert!(!captured.headers.contains("我们明天下午三点开会"));
    }

    #[tokio::test]
    async fn timeout_returns_within_budget() {
        let (base_url, _) =
            fake_server(Behavior::Delay(Duration::from_secs(3), "迟到的结果".into()));
        let rewriter = rewriter(&base_url, Duration::from_millis(200));
        let started = std::time::Instant::now();
        let err = rewriter
            .rewrite(request("你好", Language::Zh))
            .await
            .unwrap_err();
        assert!(matches!(err, WroneError::Timeout(_)), "{err}");
        assert!(started.elapsed() < Duration::from_millis(1_000));
    }

    #[tokio::test]
    async fn non_2xx_is_classified() {
        let (base_url, _) = fake_server(Behavior::Status(500, "boom".into()));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);
        let err = rewriter
            .rewrite(request("hello", Language::En))
            .await
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("500"), "{message}");
        assert!(message.contains("boom"), "{message}");
    }

    #[tokio::test]
    async fn bad_json_is_reported() {
        let (base_url, _) = fake_server(Behavior::Status(200, "not json".into()));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);
        let err = rewriter
            .rewrite(request("hello", Language::En))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("invalid chat-completion"), "{err}");
    }

    #[tokio::test]
    async fn empty_content_is_reported() {
        let (base_url, _) = fake_server(Behavior::Success("   ".into()));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);
        let err = rewriter
            .rewrite(request("hello", Language::En))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("empty completion"), "{err}");
    }

    #[tokio::test]
    async fn rejected_output_falls_back_to_raw_text() {
        let (base_url, _) = fake_server(Behavior::Success(
            "I cannot answer that because I am an AI.".into(),
        ));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);
        let result = rewriter
            .rewrite(request("现在几点", Language::Zh))
            .await
            .unwrap();
        assert_eq!(result.text, "现在几点");
        assert!(!result.used_llm);
        assert!(result.reason.unwrap().contains("validator"));
    }

    #[test]
    fn security_rejects_non_loopback_urls() {
        for url in [
            "http://192.0.2.5:8080",
            "https://127.0.0.1:8080",
            "http://user:pass@127.0.0.1:8080",
        ] {
            let err = LlamaRewriter::new(LlamaRewriterConfig::new(url, "key"))
                .err()
                .expect("must be rejected");
            let message = err.to_string();
            assert!(
                message.contains("loopback")
                    || message.contains("plain HTTP")
                    || message.contains("credentials"),
                "{message}"
            );
        }
        let config = LlamaRewriterConfig::new("http://127.0.0.1:1234", "key");
        assert!(LlamaRewriter::new(config).is_ok());
    }

    #[test]
    fn strips_thinking_blocks() {
        let open = "\x3cthink\x3e";
        let close = "\x3c/think\x3e";
        assert_eq!(strip_thinking("我们明天开会。"), "我们明天开会。");
        let wrapped = format!("{open}用户只是打了个招呼。{close}你好。");
        assert_eq!(strip_thinking(&wrapped), "你好。");
        assert_eq!(strip_thinking("  嗯  "), "嗯");
        let unterminated = format!("{open}没有结束");
        assert_eq!(strip_thinking(&unterminated), "");
    }

    #[tokio::test]
    async fn reasoning_only_response_is_diagnosed() {
        let (base_url, _) = fake_server(Behavior::Status(
            200,
            r#"{"choices":[{"message":{"content":"","reasoning_content":"想了很久"}}]}"#.into(),
        ));
        let rewriter = rewriter(&base_url, DEFAULT_TIMEOUT);
        let err = rewriter
            .rewrite(request("hello", Language::En))
            .await
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("enable_thinking"), "{message}");
    }

    #[test]
    fn security_debug_output_redacts_the_api_key() {
        let config = LlamaRewriterConfig::new("http://127.0.0.1:1234", "secret-key");
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("secret-key"));
        assert!(rendered.contains("<redacted>"));
    }
}

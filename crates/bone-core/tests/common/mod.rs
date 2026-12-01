#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use bone_core::config::ProviderConfig;
use bone_core::provider::{self, Completion, CompletionRequest, Delta, ProviderError};
use bone_core::tools::ToolSpec;
use bone_proto::types::{ChatMessage, ImageAttachment, ReasoningState, ToolCall};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub split: Option<usize>,
}

impl Reply {
    pub fn status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
            split: None,
        }
    }

    pub fn split_after(mut self, body_bytes: usize) -> Reply {
        self.split = Some(body_bytes);
        self
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn sse(events: &[Value]) -> Reply {
        let body: String = events
            .iter()
            .map(|e| format!("data: {}\n\n", data(e)))
            .collect();
        Reply::sse_raw(&body)
    }

    pub fn sse_raw(body: &str) -> Reply {
        Reply::status(200, body).with_header("content-type", "text/event-stream")
    }

    fn bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            422 => "Unprocessable Entity",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "Status",
        };
        let mut out = format!(
            "HTTP/1.1 {} {reason}\r\ncontent-length: {}\r\nconnection: close\r\n",
            self.status,
            self.body.len()
        );
        for (name, value) in &self.headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str("\r\n");
        out.push_str(&self.body);
        out.into_bytes()
    }
}

pub fn data(event: &Value) -> String {
    match event {
        Value::String(raw) => raw.clone(),
        other => other.to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("request body is JSON")
    }

    pub fn header(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

pub struct Server {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    task: JoinHandle<()>,
}

impl Server {
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> Seen {
    let mut buf = Vec::new();
    let header_end = loop {
        let mut chunk = [0; 8192];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "client closed before sending a request");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let path = request_line
        .split(' ')
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_lowercase(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .map(|(_, v)| v.parse().unwrap())
        .unwrap_or(0);
    while buf.len() < header_end + len {
        let mut chunk = [0; 8192];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "client closed mid-body");
        buf.extend_from_slice(&chunk[..n]);
    }
    Seen {
        path,
        headers,
        body: String::from_utf8_lossy(&buf[header_end..header_end + len]).into_owned(),
    }
}

pub async fn serve(replies: Vec<Reply>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let task = tokio::spawn({
        let seen = seen.clone();
        async move {
            let mut replies = replies.into_iter();
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let request = read_request(&mut socket).await;
                seen.lock().unwrap().push(request);
                let reply = replies
                    .next()
                    .unwrap_or_else(|| Reply::status(500, "the test script has no replies left"));
                let bytes = reply.bytes();
                match reply.split {
                    Some(n) => {
                        let head = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                        let at = (head + n).min(bytes.len());
                        let _ = socket.write_all(&bytes[..at]).await;
                        let _ = socket.flush().await;
                        for _ in 0..8 {
                            tokio::task::yield_now().await;
                        }
                        let _ = socket.write_all(&bytes[at..]).await;
                    }
                    None => {
                        let _ = socket.write_all(&bytes).await;
                    }
                }
                let _ = socket.shutdown().await;
            }
        }
    });
    Server { url, seen, task }
}

pub fn config(url: &str, api: &str, extra: Value) -> ProviderConfig {
    let mut config = json!({ "model": "m", "base_url": url, "api": api });
    if let Value::Object(extra) = extra {
        for (k, v) in extra {
            config[k] = v;
        }
    }
    serde_json::from_value(config).unwrap()
}

pub async fn run(
    config: ProviderConfig,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> (Result<Completion, ProviderError>, Vec<Delta>) {
    let provider = provider::built_in(config);
    let mut deltas = Vec::new();
    let result = {
        let mut sink = |d: Delta| deltas.push(d);
        provider
            .complete(
                CompletionRequest {
                    session_id: "test",
                    messages,
                    tools,
                    depth: 0,
                },
                &mut sink,
            )
            .await
    };
    (result, deltas)
}

pub fn system(text: &str) -> ChatMessage {
    ChatMessage::System {
        content: text.into(),
    }
}

pub fn user(text: &str) -> ChatMessage {
    user_images(text, Vec::new())
}

pub fn user_images(text: &str, images: Vec<ImageAttachment>) -> ChatMessage {
    ChatMessage::User {
        content: text.into(),
        images,
        source: None,
    }
}

pub fn assistant(content: &str, tool_calls: Vec<ToolCall>) -> ChatMessage {
    assistant_with(content, "", tool_calls, None)
}

pub fn assistant_with(
    content: &str,
    reasoning: &str,
    tool_calls: Vec<ToolCall>,
    reasoning_state: Option<ReasoningState>,
) -> ChatMessage {
    ChatMessage::Assistant {
        content: content.into(),
        reasoning: reasoning.into(),
        tool_calls,
        reasoning_state,
    }
}

pub fn state(model: &str, field: Option<&str>, items: Vec<Value>) -> ReasoningState {
    ReasoningState {
        model: model.into(),
        items,
        prefix: None,
        field: field.map(str::to_owned),
    }
}

pub fn tool(call_id: &str, content: &str) -> ChatMessage {
    tool_images(call_id, content, Vec::new())
}

pub fn tool_images(call_id: &str, content: &str, images: Vec<ImageAttachment>) -> ChatMessage {
    ChatMessage::Tool {
        call_id: call_id.into(),
        content: content.into(),
        images,
        is_error: false,
    }
}

pub fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

pub fn image(data: Option<&str>) -> ImageAttachment {
    ImageAttachment {
        id: "i".into(),
        name: "a.png".into(),
        mime_type: "image/png".into(),
        width: 1,
        height: 1,
        bytes: 3,
        data: data.map(str::to_owned),
    }
}

pub fn shell_tool() -> ToolSpec {
    ToolSpec {
        name: "shell".into(),
        description: "run a command".into(),
        parameters: json!({ "type": "object" }),
    }
}

fn normalized_id(id: &str) -> String {
    let generated = id
        .strip_prefix("call_")
        .and_then(|rest| rest.split_once('_'))
        .filter(|(n, tail)| {
            !n.is_empty()
                && n.chars().all(|c| c.is_ascii_digit())
                && !tail.is_empty()
                && tail.chars().all(|c| c.is_ascii_hexdigit())
        });
    match generated {
        Some((n, _)) => format!("call_{n}_*"),
        None => id.to_owned(),
    }
}

pub fn summary(c: &Completion) -> Value {
    json!({
        "content": c.content,
        "reasoning": c.reasoning,
        "calls": c.tool_calls.iter()
            .map(|t| json!([normalized_id(&t.id), t.name, t.arguments]))
            .collect::<Vec<_>>(),
        "usage": c.usage.as_ref().map(|u| json!([
            u.input_tokens, u.output_tokens, u.context_tokens, u.cached_tokens
        ])),
        "state": c.reasoning_state.as_ref().map(|s| json!({
            "model": s.model, "items": s.items, "prefix": s.prefix, "field": s.field
        })),
    })
}

pub fn want(content: &str, reasoning: &str, calls: Value, usage: Value, state: Value) -> Value {
    json!({
        "content": content,
        "reasoning": reasoning,
        "calls": calls,
        "usage": usage,
        "state": state,
    })
}

pub fn deltas_json(deltas: &[Delta]) -> Value {
    Value::Array(
        deltas
            .iter()
            .map(|d| match d {
                Delta::Text(t) => json!(["text", t]),
                Delta::Reasoning(t) => json!(["reasoning", t]),
            })
            .collect(),
    )
}

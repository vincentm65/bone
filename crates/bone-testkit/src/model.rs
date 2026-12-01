use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
pub struct Gate(Arc<tokio::sync::Semaphore>);

impl Gate {
    pub fn new() -> Self {
        Gate(Arc::new(tokio::sync::Semaphore::new(0)))
    }

    pub fn open(&self) {
        self.0.add_permits(1);
    }
}

impl Default for Gate {
    fn default() -> Self {
        Gate::new()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reply {
    gate: Option<Gate>,
    thinking: String,
    text: String,
    calls: Vec<(String, Value)>,
    usage: Option<(u64, u64)>,
    status: Option<(u16, String)>,
}

impl Reply {
    pub fn text(text: &str) -> Self {
        Reply {
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn call(name: &str, arguments: Value) -> Self {
        Reply::default().and_call(name, arguments)
    }

    pub fn error(status: u16, message: &str) -> Self {
        Reply {
            status: Some((status, message.into())),
            ..Default::default()
        }
    }

    pub fn and_call(mut self, name: &str, arguments: Value) -> Self {
        self.calls.push((name.into(), arguments));
        self
    }

    pub fn thinking(mut self, thinking: &str) -> Self {
        self.thinking = thinking.into();
        self
    }

    pub fn usage(mut self, prompt: u64, completion: u64) -> Self {
        self.usage = Some((prompt, completion));
        self
    }

    pub fn held_by(mut self, gate: &Gate) -> Self {
        self.gate = Some(gate.clone());
        self
    }

    fn sse(&self, ids: &AtomicU64) -> String {
        let mut chunks = Vec::new();
        if !self.thinking.is_empty() {
            chunks.push(json!({"choices":[{"delta":{"reasoning_content": self.thinking}}]}));
        }
        if !self.text.is_empty() {
            chunks.push(json!({"choices":[{"delta":{"content": self.text}}]}));
        }
        for (index, (name, arguments)) in self.calls.iter().enumerate() {
            let id = format!("call_{}", ids.fetch_add(1, Ordering::Relaxed));
            chunks.push(json!({"choices":[{"delta":{"tool_calls":[{
                "index": index,
                "id": id,
                "function": {"name": name, "arguments": arguments.to_string()},
            }]}}]}));
        }
        let finish = if self.calls.is_empty() {
            "stop"
        } else {
            "tool_calls"
        };
        chunks.push(json!({"choices":[{"delta":{},"finish_reason": finish}]}));
        if let Some((prompt, completion)) = self.usage {
            chunks.push(json!({"choices":[],"usage":{"prompt_tokens": prompt, "completion_tokens": completion}}));
        }
        let mut out: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
        out.push_str("data: [DONE]\n\n");
        out
    }
}

#[derive(Default)]
struct State {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<Value>>,
    ids: AtomicU64,
}

#[derive(Clone)]
pub struct Model {
    url: String,
    state: Arc<State>,
}

impl Model {
    pub async fn start(replies: impl IntoIterator<Item = Reply>) -> Model {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let state = Arc::new(State {
            replies: Mutex::new(replies.into_iter().collect()),
            ids: AtomicU64::new(1),
            ..Default::default()
        });
        let served = state.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(serve(sock, served.clone()));
            }
        });
        Model { url, state }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn push(&self, reply: Reply) {
        self.state.replies.lock().unwrap().push_back(reply);
    }

    pub fn requests(&self) -> Vec<Value> {
        self.state.requests.lock().unwrap().clone()
    }

    pub fn left(&self) -> usize {
        self.state.replies.lock().unwrap().len()
    }

    pub async fn wait_requests(&self, count: usize) -> Vec<Value> {
        crate::eventually(&format!("{count} model requests"), || {
            self.requests().len() >= count
        })
        .await;
        self.requests()
    }
}

async fn serve(mut sock: TcpStream, state: Arc<State>) {
    let Some((post, body)) = read_request(&mut sock).await else {
        return;
    };
    let response = if !post {
        "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned()
    } else {
        state
            .requests
            .lock()
            .unwrap()
            .push(serde_json::from_slice(&body).unwrap_or(Value::Null));
        let next = state.replies.lock().unwrap().pop_front();
        if let Some(gate) = next.as_ref().and_then(|r| r.gate.clone())
            && let Ok(permit) = gate.0.acquire().await
        {
            permit.forget();
        }
        match next {
            Some(Reply {
                status: Some((status, message)),
                ..
            }) => error(status, &message),
            Some(reply) => format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
                reply.sse(&state.ids)
            ),
            None => error(500, "bone-testkit: the model script has no replies left"),
        }
    };
    let _ = sock.write_all(response.as_bytes()).await;
    let _ = sock.shutdown().await;
}

fn error(status: u16, message: &str) -> String {
    let body = json!({"error": {"message": message}}).to_string();
    format!(
        "HTTP/1.1 {status} Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn read_request(sock: &mut TcpStream) -> Option<(bool, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..end]).to_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < end + 4 + len {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        return Some((
            head.starts_with("post"),
            buf[end + 4..end + 4 + len].to_vec(),
        ));
    }
}

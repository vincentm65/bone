use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::tools::{Tool, ToolContext, ToolResult, ToolSpec};

pub mod oauth;
use oauth::AUTH_REQUIRED;

const PROTOCOL_VERSION: &str = "2025-06-18";
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const START_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESTARTS: u32 = 5;
const STDERR_LINES: usize = 20;
const SESSION_LOST: &str = "the server ended the session";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ServerConfig {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub allow: Option<Vec<String>>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub lazy: bool,
    #[serde(default)]
    pub on_call: bool,
    #[serde(default)]
    pub timeout: Option<u64>,
    #[serde(default)]
    pub client_id: Option<String>,
}

impl ServerConfig {
    pub fn from_lua_json(mut v: Value) -> Result<Self, String> {
        for k in ["args", "allow", "deny"] {
            if let Some(x) = v.get(k) {
                v[k] = crate::agent::list(x);
            }
        }
        let c: ServerConfig = serde_json::from_value(v).map_err(|e| e.to_string())?;
        match (&c.command, &c.url) {
            (Some(_), None) | (None, Some(_)) => Ok(c),
            _ => Err(format!(
                "MCP server {}: give either command (stdio) or url (HTTP)",
                c.name
            )),
        }
    }

    fn wants(&self, tool: &str) -> bool {
        self.allow
            .as_ref()
            .is_none_or(|a| a.iter().any(|t| t == tool))
            && !self.deny.iter().any(|t| t == tool)
    }

    fn call_timeout(&self) -> Duration {
        self.timeout
            .map(Duration::from_millis)
            .unwrap_or(CALL_TIMEOUT)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
}

pub fn tool_name(server: &str, tool: &str) -> String {
    let mut n: String = format!("{server}_{tool}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    n.truncate(64);
    n
}

#[derive(Debug, PartialEq)]
pub enum ConnEvent {
    ToolsChanged,
    Closed(String),
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct LineConn {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: AtomicU64,
    _process: Option<ProcessGuard>,
}

impl LineConn {
    pub fn new(
        reader: impl AsyncRead + Unpin + Send + 'static,
        writer: impl AsyncWrite + Unpin + Send + 'static,
    ) -> (Self, mpsc::UnboundedReceiver<ConnEvent>) {
        let (out, mut out_rx) = mpsc::unbounded_channel::<String>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        let pending: Pending = Default::default();
        let mut writer = writer;
        tokio::spawn(async move {
            while let Some(line) = out_rx.recv().await {
                if writer.write_all(line.as_bytes()).await.is_err()
                    || writer.write_all(b"\n").await.is_err()
                    || writer.flush().await.is_err()
                {
                    return;
                }
            }
        });
        let pending2 = pending.clone();
        let replies = out.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(reader);
            let why = loop {
                let line = match next_line(&mut reader).await {
                    Ok(Some(l)) => l,
                    Ok(None) => break "the server closed the connection".to_owned(),
                    Err(e) => break format!("reading from the server: {e}"),
                };
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                handle_incoming(msg, &pending2, &ev_tx, |reply| {
                    let _ = replies.send(reply.to_string());
                });
            };
            for (_, tx) in pending2.lock().unwrap().drain() {
                let _ = tx.send(Err(why.clone()));
            }
            let _ = ev_tx.send(ConnEvent::Closed(why));
        });
        (
            LineConn {
                out,
                pending,
                next: AtomicU64::new(0),
                _process: None,
            },
            ev_rx,
        )
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.out.send(msg.to_string()).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("the server is gone".into());
        }
        let mut guard = CancelOnDrop {
            conn: self,
            id,
            armed: true,
        };
        let r = rx
            .await
            .unwrap_or_else(|_| Err("the server is gone".into()));
        guard.armed = false;
        r
    }

    fn notify(&self, method: &str, params: Value) {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let _ = self.out.send(msg.to_string());
    }
}

struct CancelOnDrop<'a> {
    conn: &'a LineConn,
    id: u64,
    armed: bool,
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.conn.pending.lock().unwrap().remove(&self.id);
            self.conn.notify(
                "notifications/cancelled",
                json!({ "requestId": self.id, "reason": "cancelled" }),
            );
        }
    }
}

fn handle_incoming(
    msg: Value,
    pending: &Pending,
    events: &mpsc::UnboundedSender<ConnEvent>,
    reply: impl Fn(Value),
) {
    let id = msg.get("id").cloned();
    match msg.get("method").and_then(Value::as_str) {
        None => {
            let Some(id) = id.as_ref().and_then(Value::as_u64) else {
                return;
            };
            let Some(tx) = pending.lock().unwrap().remove(&id) else {
                return;
            };
            let r = match msg.get("error") {
                Some(e) => Err(e
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .to_owned()),
                None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(r);
        }
        Some("notifications/tools/list_changed") => {
            let _ = events.send(ConnEvent::ToolsChanged);
        }
        Some(method) => {
            let Some(id) = id else { return };
            reply(if method == "ping" {
                json!({ "jsonrpc": "2.0", "id": id, "result": {} })
            } else {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("bone does not support {method}") } })
            });
        }
    }
}

struct ProcessGuard {
    _child: tokio::process::Child,
    pgid: Option<u32>,
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.pgid {
            bone_lua::sys::kill_tree(pid);
        }
    }
}

pub struct HttpConn {
    http: reqwest::Client,
    name: String,
    url: String,
    headers: BTreeMap<String, String>,
    session: Mutex<Option<String>>,
    next: AtomicU64,
    events: mpsc::UnboundedSender<ConnEvent>,
}

impl HttpConn {
    fn post(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut b = self
            .http
            .post(&self.url)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL_VERSION)
            .json(body);
        for (k, v) in &self.headers {
            b = b.header(k, v);
        }
        if !self.has_own_auth()
            && let Some(t) = oauth::access_token(&self.name, &self.url)
        {
            b = b.bearer_auth(t);
        }
        if let Some(s) = self.session.lock().unwrap().as_ref() {
            b = b.header("mcp-session-id", s);
        }
        b
    }

    fn has_own_auth(&self) -> bool {
        self.headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("authorization"))
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if !self.has_own_auth() && oauth::needs_refresh(&self.name, &self.url) {
            let _ = oauth::refresh(&self.name, &self.url, None).await;
        }
        let sent = oauth::access_token(&self.name, &self.url);
        let in_session = self.session.lock().unwrap().is_some();
        let send = || self.post(&body).send();
        let failed = |e: reqwest::Error| format!("{}: {e}", self.url);
        let denied = |r: &reqwest::Response| r.status() == reqwest::StatusCode::UNAUTHORIZED;
        let mut res = send().await.map_err(failed)?;
        if denied(&res) && self.has_own_auth() {
            return Err(format!(
                "{AUTH_REQUIRED}: the server rejected the Authorization header in its config (HTTP 401)"
            ));
        }
        if denied(&res)
            && oauth::refresh(&self.name, &self.url, sent.as_deref())
                .await
                .is_ok()
        {
            res = send().await.map_err(failed)?;
        }
        if denied(&res) {
            return Err(format!(
                "{AUTH_REQUIRED}: sign in to {} (HTTP 401)",
                self.name
            ));
        }
        if let Some(s) = res.headers().get("mcp-session-id")
            && let Ok(s) = s.to_str()
        {
            *self.session.lock().unwrap() = Some(s.to_owned());
        }
        if !res.status().is_success() {
            let status = res.status();
            if in_session && status == reqwest::StatusCode::NOT_FOUND {
                let _ = self.events.send(ConnEvent::Closed(SESSION_LOST.into()));
                return Err(format!("{SESSION_LOST} (HTTP 404)"));
            }
            let text = res.text().await.unwrap_or_default();
            return Err(format!("HTTP {status}: {}", text.trim()));
        }
        let sse = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        let pending: Pending = Default::default();
        let (tx, mut rx) = oneshot::channel();
        pending.lock().unwrap().insert(id, tx);
        let reply = |r: Value| drop(tokio::spawn(self.post(&r).send()));
        let handle = |msg: Value| handle_incoming(msg, &pending, &self.events, reply);
        if !sse {
            let msg: Value = res.json().await.map_err(|e| e.to_string())?;
            handle(msg);
        } else {
            let mut parser = crate::provider::sse::SseParser::default();
            'read: loop {
                let chunk = res.chunk().await.map_err(|e| e.to_string())?;
                let datas = match &chunk {
                    Some(bytes) => parser.push(bytes),
                    None => parser.finish().into_iter().collect(),
                };
                for d in datas {
                    if let Ok(msg) = serde_json::from_str(&d) {
                        handle(msg);
                    }
                    if !pending.lock().unwrap().contains_key(&id) {
                        break 'read;
                    }
                }
                if chunk.is_none() {
                    break;
                }
            }
        }
        rx.try_recv()
            .unwrap_or_else(|_| Err("the server sent no answer".into()))
    }

    async fn notify(&self, method: &str, params: Value) {
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let _ = self.post(&body).send().await;
    }
}

pub enum Conn {
    Lines(LineConn),
    Http(HttpConn),
}

impl Conn {
    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        match self {
            Conn::Lines(c) => c.request(method, params).await,
            Conn::Http(c) => c.request(method, params).await,
        }
    }

    async fn notify(&self, method: &str, params: Value) {
        match self {
            Conn::Lines(c) => c.notify(method, params),
            Conn::Http(c) => c.notify(method, params).await,
        }
    }

    async fn initialize(&self) -> Result<(), String> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "bone", "version": env!("CARGO_PKG_VERSION") },
            }),
        )
        .await?;
        self.notify("notifications/initialized", json!({})).await;
        Ok(())
    }

    async fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let r = self.request("tools/list", params).await?;
            for t in r["tools"].as_array().into_iter().flatten() {
                let Some(name) = t["name"].as_str() else {
                    continue;
                };
                out.push(RemoteTool {
                    name: name.to_owned(),
                    description: t["description"].as_str().unwrap_or_default().to_owned(),
                    input_schema: match &t["inputSchema"] {
                        Value::Null => json!({ "type": "object", "properties": {} }),
                        s => s.clone(),
                    },
                    annotations: t["annotations"].clone(),
                });
            }
            match r["nextCursor"].as_str() {
                Some(c) if !c.is_empty() => cursor = Some(c.to_owned()),
                _ => return Ok(out),
            }
        }
    }

    async fn call_tool(&self, name: &str, args: Value) -> Result<(String, bool), String> {
        let r = self
            .request("tools/call", json!({ "name": name, "arguments": args }))
            .await?;
        Ok((result_text(&r), r["isError"].as_bool().unwrap_or(false)))
    }
}

fn result_text(r: &Value) -> String {
    let mut parts = Vec::new();
    for c in r["content"].as_array().into_iter().flatten() {
        match c["type"].as_str() {
            Some("text") => parts.push(c["text"].as_str().unwrap_or_default().to_owned()),
            Some("resource") => parts.push(
                c["resource"]["text"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("[resource {}]", c["resource"]["uri"])),
            ),
            Some(kind) => parts.push(format!(
                "[{kind}{}]",
                c["mimeType"]
                    .as_str()
                    .map(|m| format!(" {m}"))
                    .unwrap_or_default()
            )),
            None => {}
        }
    }
    if parts.is_empty() && !r["structuredContent"].is_null() {
        return r["structuredContent"].to_string();
    }
    parts.join("\n")
}

pub type Connector = Arc<
    dyn Fn(
            &ServerConfig,
        )
            -> BoxFuture<'static, Result<(Conn, mpsc::UnboundedReceiver<ConnEvent>), String>>
        + Send
        + Sync,
>;

pub fn connect(
    config: &ServerConfig,
) -> BoxFuture<'static, Result<(Conn, mpsc::UnboundedReceiver<ConnEvent>), String>> {
    let config = config.clone();
    Box::pin(async move {
        if let Some(url) = &config.url {
            let (events, rx) = mpsc::unbounded_channel();
            let conn = HttpConn {
                http: reqwest::Client::new(),
                name: config.name.clone(),
                url: url.clone(),
                headers: config.headers.clone(),
                session: Mutex::new(None),
                next: AtomicU64::new(0),
                events,
            };
            return Ok((Conn::Http(conn), rx));
        }
        let program = config.command.clone().unwrap_or_default();
        let mut cmd = tokio::process::Command::new(bone_lua::sys::program(&program));
        bone_lua::sys::hide_window(cmd.as_std_mut());
        cmd.args(&config.args)
            .envs(config.env.iter())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        bone_lua::sys::new_group(cmd.as_std_mut());
        if let Some(cwd) = &config.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot run {program}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let tail: Arc<Mutex<VecDeque<String>>> = Default::default();
        if let Some(err) = child.stderr.take() {
            let tail = tail.clone();
            tokio::spawn(async move {
                let mut err = BufReader::new(err);
                while let Ok(Some(l)) = next_line(&mut err).await {
                    let mut t = tail.lock().unwrap();
                    if t.len() == STDERR_LINES {
                        t.pop_front();
                    }
                    t.push_back(l);
                }
            });
        }
        let pgid = child.id();
        let (mut conn, mut events) = LineConn::new(stdout, stdin);
        conn._process = Some(ProcessGuard {
            _child: child,
            pgid,
        });
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                let ev = match ev {
                    ConnEvent::Closed(why) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        let t = tail.lock().unwrap();
                        match t.back() {
                            Some(last) => ConnEvent::Closed(format!("{why}: {last}")),
                            None => ConnEvent::Closed(why),
                        }
                    }
                    other => other,
                };
                let _ = tx.send(ev);
            }
        });
        Ok((Conn::Lines(conn), rx))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Idle,
    Starting,
    Ready,
    Auth,
    Failed,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Starting => "starting",
            Status::Ready => "ready",
            Status::Auth => "auth",
            Status::Failed => "failed",
        }
    }
}

struct State {
    status: Status,
    error: Option<String>,
    conn: Option<Arc<Conn>>,
    tools: Vec<RemoteTool>,
}

struct Server {
    config: ServerConfig,
    state: Mutex<State>,
    changed: Notify,
    task: Mutex<Option<tokio::task::AbortHandle>>,
}

struct PendingAuth {
    paste: mpsc::UnboundedSender<String>,
    task: tokio::task::AbortHandle,
}

impl Drop for PendingAuth {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
        self.changed.notify_waiters();
    }

    fn status(&self) -> Status {
        self.state.lock().unwrap().status
    }
}

impl Server {
    fn stop(&self) {
        if let Some(t) = self.task.lock().unwrap().take() {
            t.abort();
        }
        self.set(|s| s.conn = None);
    }
}

async fn supervise(server: Arc<Server>, connector: Connector) {
    let mut restarts = 0;
    loop {
        server.set(|s| s.status = Status::Starting);
        let started = tokio::time::timeout(START_TIMEOUT, async {
            let (conn, events) = connector(&server.config).await?;
            conn.initialize().await?;
            let tools = conn.list_tools().await?;
            Ok::<_, String>((Arc::new(conn), events, tools))
        })
        .await
        .unwrap_or_else(|_| Err("did not start in time".into()));
        let why = match started {
            Ok((conn, mut events, tools)) => {
                let up = std::time::Instant::now();
                server.set(|s| {
                    s.status = Status::Ready;
                    s.error = None;
                    s.conn = Some(conn.clone());
                    s.tools = tools;
                });
                let why = loop {
                    match events.recv().await {
                        Some(ConnEvent::ToolsChanged) => {
                            if let Ok(Ok(tools)) =
                                tokio::time::timeout(START_TIMEOUT, conn.list_tools()).await
                            {
                                server.set(|s| s.tools = tools);
                            }
                        }
                        Some(ConnEvent::Closed(why)) => break why,
                        None => break "the server closed the connection".to_owned(),
                    }
                };
                if up.elapsed() > Duration::from_secs(60) {
                    restarts = 0;
                }
                why
            }
            Err(why) => why,
        };
        if why.starts_with(AUTH_REQUIRED) {
            server.set(|s| {
                s.conn = None;
                s.tools.clear();
                s.error = Some(why.clone());
                s.status = Status::Auth;
            });
            std::future::pending::<()>().await;
        }
        restarts += 1;
        let give_up = restarts > MAX_RESTARTS;
        server.set(|s| {
            s.conn = None;
            s.tools.clear();
            s.error = Some(why.clone());
            s.status = if give_up {
                Status::Failed
            } else {
                Status::Starting
            };
        });
        if give_up {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1u64 << (restarts - 1).min(4))).await;
    }
}

async fn next_line(r: &mut (impl AsyncBufReadExt + Unpin)) -> std::io::Result<Option<String>> {
    let mut b = Vec::new();
    if r.read_until(b'\n', &mut b).await? == 0 {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8_lossy(&b)
            .trim_end_matches(['\n', '\r'])
            .to_owned(),
    ))
}

pub struct McpManager {
    servers: Mutex<BTreeMap<String, Arc<Server>>>,
    connector: Mutex<Connector>,
    auths: Mutex<HashMap<String, PendingAuth>>,
}

impl Default for McpManager {
    fn default() -> Self {
        McpManager {
            servers: Default::default(),
            connector: Mutex::new(Arc::new(connect)),
            auths: Default::default(),
        }
    }
}

impl McpManager {
    #[cfg(test)]
    pub fn set_connector(&self, connector: Connector) {
        *self.connector.lock().unwrap() = connector;
    }

    pub fn apply(&self, configs: Vec<ServerConfig>) {
        let mut servers = self.servers.lock().unwrap();
        servers.retain(|name, s| {
            let keep = configs.iter().any(|c| &c.name == name && *c == s.config);
            if !keep {
                s.stop();
                self.auths.lock().unwrap().remove(name);
            }
            keep
        });
        for config in configs {
            if servers.contains_key(&config.name) {
                continue;
            }
            let server = Arc::new(Server {
                state: Mutex::new(State {
                    status: Status::Idle,
                    error: None,
                    conn: None,
                    tools: Vec::new(),
                }),
                changed: Notify::new(),
                task: Mutex::new(None),
                config,
            });
            if !server.config.lazy && !server.config.on_call {
                self.start(&server);
            }
            servers.insert(server.config.name.clone(), server);
        }
    }

    fn start(&self, server: &Arc<Server>) {
        let connector = self.connector.lock().unwrap().clone();
        spawn_supervisor(server, connector, false);
    }

    fn server(&self, name: &str) -> Result<Arc<Server>, String> {
        self.servers
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no MCP server {name}"))
    }

    pub fn wake(&self, name: &str) -> Result<(), String> {
        let server = self.server(name)?;
        if server.status() == Status::Idle {
            self.start(&server);
        }
        Ok(())
    }

    pub fn reconnect(&self, name: &str) -> Result<(), String> {
        let server = self.server(name)?;
        let connector = self.connector.lock().unwrap().clone();
        spawn_supervisor(&server, connector, true);
        Ok(())
    }

    pub async fn auth_begin(&self, name: &str) -> Result<(String, String), String> {
        let server = self.server(name)?;
        let url = server
            .config
            .url
            .clone()
            .ok_or_else(|| format!("{name} is a stdio server; it has no sign-in"))?;
        let start = oauth::Flow::start(name, &url, server.config.client_id.clone());
        let mut flow = tokio::time::timeout(Duration::from_secs(60), start)
            .await
            .map_err(|_| format!("{name}: the sign-in server did not answer in time"))??;
        let listener = flow.take_listener().ok_or("no redirect socket")?;
        let (shown, redirect) = (flow.url.clone(), flow.redirect_uri.clone());
        let flow = Arc::new(flow);
        let (paste, mut pasted) = mpsc::unbounded_channel::<String>();
        let connector = self.connector.lock().unwrap().clone();
        let task_server = server.clone();
        let handle = tokio::spawn(async move {
            let outcome = async {
                let redirected = flow.wait_for_redirect(listener);
                tokio::pin!(redirected);
                let code = loop {
                    tokio::select! {
                        r = &mut redirected => break r?,
                        p = pasted.recv() => {
                            let p = p.ok_or("cancelled")?;
                            match flow.code_from(&p) {
                                Ok(code) => break code,
                                Err(e) => task_server.set(|s| s.error = Some(format!("{AUTH_REQUIRED}: {e}"))),
                            }
                        }
                    }
                };
                flow.exchange(&code).await
            };
            let why = match tokio::time::timeout(Duration::from_secs(600), outcome).await {
                Ok(Ok(())) => return spawn_supervisor(&task_server, connector, true),
                Ok(Err(e)) => format!("sign-in failed: {e}"),
                Err(_) => "the sign-in timed out".into(),
            };
            task_server.set(|s| {
                s.status = Status::Auth;
                s.error = Some(format!("{AUTH_REQUIRED}: {why}"));
            });
        });
        self.auths.lock().unwrap().insert(
            name.to_owned(),
            PendingAuth {
                paste,
                task: handle.abort_handle(),
            },
        );
        Ok((shown, redirect))
    }

    pub fn auth_code(&self, name: &str, pasted: &str) -> Result<(), String> {
        let auths = self.auths.lock().unwrap();
        let pending = auths
            .get(name)
            .ok_or_else(|| format!("no sign-in is waiting for {name}; start one first"))?;
        pending
            .paste
            .send(pasted.to_owned())
            .map_err(|_| "that sign-in is over; start a new one".to_owned())
    }

    pub fn sign_out(&self, name: &str) -> Result<(), String> {
        let server = self.server(name)?;
        self.auths.lock().unwrap().remove(name);
        oauth::sign_out(name)?;
        let connector = self.connector.lock().unwrap().clone();
        spawn_supervisor(&server, connector, true);
        Ok(())
    }

    fn all(&self) -> Vec<Arc<Server>> {
        self.servers.lock().unwrap().values().cloned().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.servers.lock().unwrap().is_empty()
    }

    pub async fn ensure_ready(&self, limit: Duration) {
        let servers = self.all();
        for s in &servers {
            if s.status() == Status::Idle && !s.config.on_call {
                self.start(s);
            }
        }
        let _ = tokio::time::timeout(limit, async {
            for s in &servers {
                loop {
                    let changed = s.changed.notified();
                    {
                        let st = s.state.lock().unwrap();
                        if st.status != Status::Starting || st.error.is_some() {
                            break;
                        }
                    }
                    changed.await;
                }
            }
        })
        .await;
    }

    pub fn tool_specs(&self) -> Vec<ToolSpec> {
        let mut out = Vec::new();
        for s in self.all() {
            let st = s.state.lock().unwrap();
            if st.status != Status::Ready {
                continue;
            }
            for t in st.tools.iter().filter(|t| s.config.wants(&t.name)) {
                out.push(ToolSpec {
                    name: tool_name(&s.config.name, &t.name),
                    description: t.description.clone(),
                    parameters: t.input_schema.clone(),
                });
            }
        }
        out
    }

    pub fn tool(&self, name: &str) -> Option<Arc<dyn Tool>> {
        for s in self.all() {
            let st = s.state.lock().unwrap();
            let Some(t) = st
                .tools
                .iter()
                .find(|t| s.config.wants(&t.name) && tool_name(&s.config.name, &t.name) == name)
            else {
                continue;
            };
            return Some(Arc::new(McpTool {
                read_only: t.annotations["readOnlyHint"] == true,
                spec: ToolSpec {
                    name: name.to_owned(),
                    description: t.description.clone(),
                    parameters: t.input_schema.clone(),
                },
                remote: t.name.clone(),
                server: s.clone(),
            }));
        }
        None
    }

    pub fn describe(&self, name: &str) -> Option<Value> {
        for s in self.all() {
            let st = s.state.lock().unwrap();
            if let Some(t) = st
                .tools
                .iter()
                .find(|t| tool_name(&s.config.name, &t.name) == name)
            {
                return Some(
                    json!({ "server": s.config.name, "tool": t.name, "annotations": t.annotations }),
                );
            }
        }
        None
    }

    pub async fn call(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<(String, bool), String> {
        self.wake(server)?;
        let server = self.server(server)?;
        call_on(&server, tool, args).await
    }

    pub fn list(&self) -> Vec<bone_proto::methods::McpServerInfo> {
        self.all()
            .iter()
            .map(|s| {
                let st = s.state.lock().unwrap();
                let shown: Vec<&RemoteTool> = st
                    .tools
                    .iter()
                    .filter(|t| s.config.wants(&t.name))
                    .collect();
                bone_proto::methods::McpServerInfo {
                    name: s.config.name.clone(),
                    state: st.status.name().into(),
                    error: st.error.clone(),
                    tools: shown
                        .iter()
                        .map(|t| tool_name(&s.config.name, &t.name))
                        .collect(),
                    url: s.config.url.clone(),
                    command: s.config.command.as_ref().map(|c| {
                        std::iter::once(c.as_str())
                            .chain(s.config.args.iter().map(String::as_str))
                            .collect::<Vec<_>>()
                            .join(" ")
                    }),
                    lazy: s.config.lazy,
                    signed_in: s
                        .config
                        .url
                        .as_deref()
                        .is_some_and(|u| oauth::signed_in(&s.config.name, u)),
                    tool_info: shown
                        .iter()
                        .map(|t| bone_proto::methods::McpToolInfo {
                            name: t.name.clone(),
                            description: t.description.clone(),
                            read_only: t.annotations["readOnlyHint"] == true,
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

async fn call_on(server: &Server, tool: &str, args: Value) -> Result<(String, bool), String> {
    let mut lost: Option<Arc<Conn>> = None;
    loop {
        let conn = tokio::time::timeout(START_TIMEOUT, async {
            loop {
                let changed = server.changed.notified();
                {
                    let st = server.state.lock().unwrap();
                    match (st.status, &st.conn, &lost) {
                        (Status::Ready, Some(c), Some(l)) if Arc::ptr_eq(c, l) => {}
                        (Status::Ready, conn, _) => return conn.clone(),
                        (Status::Failed | Status::Auth, ..) => return None,
                        _ => {}
                    }
                }
                changed.await;
            }
        })
        .await
        .ok()
        .flatten();
        let Some(conn) = conn else {
            let why = server.state.lock().unwrap().error.clone();
            return Err(format!(
                "MCP server {} is not running{}",
                server.config.name,
                why.map(|w| format!(": {w}")).unwrap_or_default()
            ));
        };
        let result = tokio::time::timeout(
            server.config.call_timeout(),
            conn.call_tool(tool, args.clone()),
        )
        .await
        .map_err(|_| format!("{tool} did not answer in time"))?;
        match &result {
            Err(e) if e.starts_with(SESSION_LOST) && lost.is_none() => {
                lost = Some(conn);
                continue;
            }
            Err(e) if e.starts_with(AUTH_REQUIRED) => {
                server.set(|s| {
                    s.conn = None;
                    s.tools.clear();
                    s.error = Some(e.clone());
                    s.status = Status::Auth;
                });
            }
            _ => {}
        }
        return result;
    }
}

fn spawn_supervisor(server: &Arc<Server>, connector: Connector, force: bool) {
    let mut task = server.task.lock().unwrap();
    if let Some(t) = task.as_ref() {
        if !force {
            return;
        }
        t.abort();
    }
    server.set(|s| {
        s.status = Status::Starting;
        s.error = None;
        s.conn = None;
        s.tools.clear();
    });
    let handle = tokio::spawn(supervise(server.clone(), connector));
    *task = Some(handle.abort_handle());
}

struct McpTool {
    spec: ToolSpec,
    read_only: bool,
    remote: String,
    server: Arc<Server>,
}

impl Tool for McpTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn parallel(&self) -> Option<usize> {
        self.read_only.then_some(crate::tools::MAX_PARALLEL)
    }

    fn call<'a>(&'a self, args: Value, ctx: &'a ToolContext) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            tokio::select! {
                r = call_on(&self.server, &self.remote, args) => match r? {
                    (text, false) => Ok(text),
                    (text, true) => Err(text),
                },
                _ = ctx.cancel.cancelled() => Err("cancelled".into()),
            }
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;

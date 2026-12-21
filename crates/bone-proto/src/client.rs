use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::methods::{
    AskList, AskRequestedParams, Empty, Initialize, InitializeParams, InitializeResult,
    SettingsGet, Shutdown,
};
use crate::{Connection, Message, Method, Notification, PROTOCOL_VERSION, RequestId, RpcError};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Rpc(#[from] RpcError),
    #[error("connection closed")]
    Disconnected,
    #[error("malformed response: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("server speaks protocol {server}, this client speaks {PROTOCOL_VERSION}")]
    VersionMismatch { server: u32 },
}

type Reply = oneshot::Sender<Result<Value, RpcError>>;

#[derive(Default)]
struct Pending {
    closed: bool,
    replies: HashMap<RequestId, Reply>,
}

pub struct Client {
    tx: mpsc::UnboundedSender<Message>,
    pending: Arc<Mutex<Pending>>,
    next_id: AtomicI64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub method: String,
    pub params: Option<Value>,
}

impl Event {
    pub fn parse<N: Notification>(&self) -> Option<Result<N::Params, serde_json::Error>> {
        (self.method == N::METHOD)
            .then(|| serde_json::from_value(self.params.clone().unwrap_or(Value::Null)))
    }
}

pub struct EventStream {
    rx: mpsc::UnboundedReceiver<Event>,
}

impl EventStream {
    pub async fn recv(&mut self) -> Option<Event> {
        self.rx.recv().await
    }
}

impl Client {
    pub fn new(conn: Connection) -> (Client, EventStream) {
        let Connection { tx, rx } = conn;
        let pending = Arc::new(Mutex::new(Pending::default()));
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        tokio::spawn(read_loop(rx, pending.clone(), events_tx));
        let (outbox, mut queued) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(msg) = queued.recv().await {
                if tx.send(msg).await.is_err() {
                    return;
                }
            }
        });
        let client = Client {
            tx: outbox,
            pending,
            next_id: AtomicI64::new(1),
        };
        (client, EventStream { rx: events_rx })
    }

    pub fn request<M: Method>(
        &self,
        params: M::Params,
    ) -> impl Future<Output = Result<M::Result, ClientError>> + use<M> {
        let sent = serde_json::to_value(params)
            .map(|params| self.request_raw(M::METHOD, params))
            .map_err(ClientError::from);
        async move { Ok(serde_json::from_value(sent?.await?)?) }
    }

    pub fn request_raw(
        &self,
        method: &str,
        params: Value,
    ) -> impl Future<Output = Result<Value, ClientError>> + use<> {
        let id = RequestId::Number(self.next_id.fetch_add(1, Ordering::Relaxed));
        let (reply_tx, reply_rx) = oneshot::channel();
        let sent = {
            let mut pending = self.pending.lock().unwrap();
            if pending.closed {
                Err(ClientError::Disconnected)
            } else {
                pending.replies.insert(id.clone(), reply_tx);
                let msg = Message::Request {
                    id: id.clone(),
                    method: method.to_owned(),
                    params: Some(params),
                };
                self.tx.send(msg).map_err(|_| {
                    pending.replies.remove(&id);
                    ClientError::Disconnected
                })
            }
        };
        async move {
            sent?;
            Ok(reply_rx.await.map_err(|_| ClientError::Disconnected)??)
        }
    }

    pub async fn initialize(&self, client_name: &str) -> Result<InitializeResult, ClientError> {
        let result = self
            .request::<Initialize>(InitializeParams {
                protocol_version: PROTOCOL_VERSION,
                client_name: client_name.to_owned(),
            })
            .await?;
        if result.protocol_version != PROTOCOL_VERSION {
            return Err(ClientError::VersionMismatch {
                server: result.protocol_version,
            });
        }
        Ok(result)
    }

    pub async fn shutdown(&self) -> Result<(), ClientError> {
        self.request::<Shutdown>(Default::default()).await
    }
}

pub async fn connect(path: impl AsRef<std::path::Path>) -> std::io::Result<Connection> {
    #[cfg(unix)]
    let (r, w) = tokio::net::UnixStream::connect(path).await?.into_split();
    #[cfg(windows)]
    let (r, w) = tokio::io::split(open_pipe(path.as_ref()).await?);
    Ok(crate::transport::framed(r, w))
}

pub struct Reconnected {
    pub client: Client,
    pub events: EventStream,
    pub settings: Value,
    pub asks: Vec<AskRequestedParams>,
}

pub async fn reconnect(path: PathBuf, client_name: &'static str) -> Reconnected {
    let mut wait = Duration::from_millis(250);
    loop {
        tokio::time::sleep(wait).await;
        let attempt = async {
            let (client, events) = Client::new(connect(&path).await.ok()?);
            client.initialize(client_name).await.ok()?;
            let settings = client.request::<SettingsGet>(Empty {}).await.ok()?;
            let asks = client.request::<AskList>(Empty {}).await.ok()?;
            Some(Reconnected {
                client,
                events,
                settings,
                asks,
            })
        };
        if let Ok(Some(connection)) = tokio::time::timeout(Duration::from_secs(5), attempt).await {
            return connection;
        }
        wait = (wait * 2).min(Duration::from_secs(5));
    }
}

#[cfg(windows)]
async fn open_pipe(
    path: &std::path::Path,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    const ERROR_PIPE_BUSY: i32 = 231;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(path) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            r => return r,
        }
    }
}

pub fn spawn(
    mut cmd: tokio::process::Command,
) -> std::io::Result<(Connection, tokio::process::Child)> {
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    Ok((crate::transport::framed(stdout, stdin), child))
}

async fn read_loop(
    mut rx: mpsc::Receiver<Message>,
    pending: Arc<Mutex<Pending>>,
    events: mpsc::UnboundedSender<Event>,
) {
    while let Some(msg) = rx.recv().await {
        match msg {
            Message::Response { id, result } => {
                if let Some(reply) = pending.lock().unwrap().replies.remove(&id) {
                    let _ = reply.send(result);
                }
            }
            Message::Notification { method, params } => {
                let _ = events.send(Event { method, params });
            }
            Message::Request { .. } => {}
        }
    }
    let mut pending = pending.lock().unwrap();
    pending.closed = true;
    pending.replies.clear();
}

#[cfg(windows)]
mod pipe;
#[cfg(unix)]
mod unix;

use std::sync::Arc;

use bone_core::{Core, Event, dispatch};
use bone_proto::methods::{
    CoreStop, Initialize, InitializeParams, InitializeResult, QueueAdd, SessionUpdated,
    SessionUpdatedParams, Shutdown, StopResult, TurnStart, TurnSteer,
};
use bone_proto::{Connection, Message, Method, PROTOCOL_VERSION, RequestId, RpcError, transport};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};

#[cfg(windows)]
pub use pipe::Listener;
#[cfg(unix)]
pub use unix::Listener;

pub const SERVER_NAME: &str = "bone";

#[derive(Clone)]
pub struct Server {
    core: Arc<Core>,
    stop: Arc<watch::Sender<bool>>,
}

impl Server {
    pub fn new(core: Arc<Core>) -> Self {
        Server {
            core,
            stop: Arc::new(watch::channel(false).0),
        }
    }

    pub fn stopped(&self) -> impl Future<Output = ()> + use<> {
        let mut rx = self.stop.subscribe();
        async move {
            let _ = rx.wait_for(|stop| *stop).await;
        }
    }

    pub fn connect_in_process(&self) -> Connection {
        let (client, server) = transport::in_process();
        let this = self.clone();
        tokio::spawn(async move { this.serve(server).await });
        client
    }

    pub async fn serve_stdio(&self) {
        let (conn, writer) = transport::framed_with_writer(tokio::io::stdin(), tokio::io::stdout());
        self.serve(conn).await;
        let _ = writer.await;
    }

    pub async fn serve(&self, conn: Connection) {
        let Connection { tx, mut rx } = conn;
        let mut events: Option<broadcast::Receiver<Event>> = None;
        let mut client: Option<String> = None;
        let (ordered, mut ordered_rx) =
            mpsc::unbounded_channel::<(RequestId, String, Option<Value>)>();
        let core = self.core.clone();
        let worker_tx = tx.clone();
        tokio::spawn(async move {
            while let Some((id, method, params)) = ordered_rx.recv().await {
                let result = core.handle(&method, params).await;
                let _ = respond(&worker_tx, id, result).await;
            }
        });

        loop {
            let msg = tokio::select! {
                msg = rx.recv() => match msg {
                    Some(msg) => msg,
                    None => return,
                },
                event = recv_event(&mut events) => {
                    let note = Message::Notification {
                        method: event.method.to_owned(),
                        params: Some(event.params),
                    };
                    if tx.send(note).await.is_err() {
                        return;
                    }
                    continue;
                }
            };

            let Message::Request { id, method, params } = msg else {
                continue;
            };

            let initialized = events.is_some();
            let result = match method.as_str() {
                Initialize::METHOD if initialized => Err(RpcError::new(
                    RpcError::INVALID_REQUEST,
                    "connection already initialized",
                )),
                Initialize::METHOD => {
                    client = params
                        .as_ref()
                        .and_then(|p| p["client_name"].as_str())
                        .map(str::to_owned);
                    let result = dispatch::<Initialize, _>(params, initialize);
                    if result.is_ok() {
                        events = Some(self.core.subscribe());
                    }
                    result
                }
                _ if !initialized => Err(RpcError::new(
                    RpcError::NOT_INITIALIZED,
                    "first request must be initialize",
                )),
                Shutdown::METHOD => {
                    let result = dispatch::<Shutdown, _>(params, |_| Ok(()));
                    let _ = respond(&tx, id, result).await;
                    return;
                }
                CoreStop::METHOD => {
                    let stopping = self.stop.receiver_count() > 0;
                    let result = dispatch::<CoreStop, _>(params, |_| Ok(StopResult { stopping }));
                    let stop = result.is_ok();
                    let _ = respond(&tx, id, result).await;
                    if stop {
                        self.stop.send_replace(true);
                    }
                    continue;
                }
                _ => {
                    let mut params = params;
                    if [TurnStart::METHOD, TurnSteer::METHOD, QueueAdd::METHOD]
                        .contains(&method.as_str())
                    {
                        if let (Some(Value::Object(p)), Some(name)) = (&mut params, &client) {
                            p.insert("client".into(), Value::String(name.clone()));
                        }
                        let _ = ordered.send((id, method, params));
                        continue;
                    }
                    let core = self.core.clone();
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let result = core.handle(&method, params).await;
                        let _ = respond(&tx, id, result).await;
                    });
                    continue;
                }
            };

            if respond(&tx, id, result).await.is_err() {
                return;
            }
        }
    }
}

fn initialize(params: InitializeParams) -> Result<InitializeResult, RpcError> {
    if params.protocol_version != PROTOCOL_VERSION {
        let mut err = RpcError::new(
            RpcError::VERSION_MISMATCH,
            format!(
                "protocol version mismatch: client {}, server {PROTOCOL_VERSION}",
                params.protocol_version
            ),
        );
        err.data = Some(json!({ "server_protocol_version": PROTOCOL_VERSION }));
        return Err(err);
    }
    Ok(InitializeResult {
        protocol_version: PROTOCOL_VERSION,
        server_name: SERVER_NAME.to_owned(),
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
    })
}

async fn respond(
    tx: &tokio::sync::mpsc::Sender<Message>,
    id: RequestId,
    result: Result<Value, RpcError>,
) -> Result<(), ()> {
    tx.send(Message::Response { id, result })
        .await
        .map_err(|_| ())
}

async fn recv_event(events: &mut Option<broadcast::Receiver<Event>>) -> Event {
    let Some(rx) = events else {
        return std::future::pending().await;
    };
    match rx.recv().await {
        Ok(event) => event,
        Err(broadcast::error::RecvError::Lagged(_)) => {
            Event::new::<SessionUpdated>(SessionUpdatedParams {
                session_id: String::new(),
                reason: "lagged".into(),
            })
        }
        Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
    }
}

#[cfg(any(unix, windows))]
async fn accept_failed(e: std::io::Error, failures: &mut u32) {
    if (*failures).is_multiple_of(100) {
        eprintln!("bone: accepting a connection failed: {e}");
    }
    *failures += 1;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
}

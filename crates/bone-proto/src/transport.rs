use std::path::PathBuf;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::{Message, RequestId, RpcError, codec};

const CHANNEL_CAPACITY: usize = 256;
const MAX_FRAME_BYTES: u64 = 32 * 1024 * 1024;
const TRIM_AFTER_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub struct Connection {
    pub tx: mpsc::Sender<Message>,
    pub rx: mpsc::Receiver<Message>,
}

pub fn in_process() -> (Connection, Connection) {
    let (client_tx, server_rx) = mpsc::channel(CHANNEL_CAPACITY);
    let (server_tx, client_rx) = mpsc::channel(CHANNEL_CAPACITY);
    (
        Connection {
            tx: client_tx,
            rx: client_rx,
        },
        Connection {
            tx: server_tx,
            rx: server_rx,
        },
    )
}

pub fn framed<R, W>(reader: R, writer: W) -> Connection
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    framed_with_writer(reader, writer).0
}

pub fn framed_with_writer<R, W>(reader: R, writer: W) -> (Connection, tokio::task::JoinHandle<()>)
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (in_tx, in_rx) = mpsc::channel(CHANNEL_CAPACITY);
    let (out_tx, out_rx) = mpsc::channel(CHANNEL_CAPACITY);
    let errors = out_tx.downgrade();
    let writer = tokio::spawn(write_loop(writer, out_rx));
    tokio::spawn(read_loop(reader, in_tx, errors));
    (
        Connection {
            tx: out_tx,
            rx: in_rx,
        },
        writer,
    )
}

async fn read_loop<R: AsyncRead + Unpin>(
    reader: R,
    tx: mpsc::Sender<Message>,
    errors: mpsc::WeakSender<Message>,
) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let mut limited = (&mut reader).take(MAX_FRAME_BYTES + 1);
        let size = tokio::select! {
            size = limited.read_until(b'\n', &mut buffer) => match size {
                Ok(0) | Err(_) => return,
                Ok(size) => size,
            },
            _ = tx.closed() => return,
        };
        if size as u64 > MAX_FRAME_BYTES {
            if let Some(out) = errors.upgrade() {
                let _ = out
                    .send(Message::Response {
                        id: RequestId::Null,
                        result: Err(RpcError::new(
                            RpcError::INVALID_REQUEST,
                            "JSON frame exceeds the 32 MiB limit",
                        )),
                    })
                    .await;
            }
            return;
        }
        let line = match std::str::from_utf8(&buffer) {
            Ok(line) => line,
            Err(_) => return,
        };
        if line.trim().is_empty() {
            continue;
        }
        match codec::decode(line) {
            Ok(msg) => {
                if tx.send(msg).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                let Some(out) = errors.upgrade() else {
                    continue;
                };
                let reply = Message::Response {
                    id: RequestId::Null,
                    result: Err(RpcError::new(
                        RpcError::PARSE_ERROR,
                        format!("parse error: {e}"),
                    )),
                };
                let _ = out.send(reply).await;
            }
        }
    }
}

async fn write_loop<W: AsyncWrite + Unpin>(mut writer: W, mut rx: mpsc::Receiver<Message>) {
    while let Some(first) = rx.recv().await {
        let mut big = false;
        let mut next = Some(first);
        while let Some(msg) = next.take().or_else(|| rx.try_recv().ok()) {
            let line = codec::encode(&msg);
            big |= line.len() > TRIM_AFTER_BYTES;
            if writer.write_all(line.as_bytes()).await.is_err() {
                return;
            }
        }
        if writer.flush().await.is_err() {
            return;
        }
        if big {
            trim_heap();
        }
    }
    let _ = writer.shutdown().await;
}

pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim takes an integer and may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub fn default_socket_path() -> PathBuf {
    if cfg!(windows) {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        return PathBuf::from(format!(r"\\.\pipe\bone3-{user}"));
    }
    let dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("bone3"),
        None => {
            let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
            std::env::temp_dir().join(format!("bone3-{user}"))
        }
    };
    dir.join("bone.sock")
}

#[cfg(unix)]
pub fn own_socket_dir(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    // SAFETY: this is geteuid's C signature on every Unix (uid_t is a u32), and it cannot fail.
    unsafe extern "C" {
        safe fn geteuid() -> u32;
    }
    let default = default_socket_path();
    let Some(dir) = default.parent().filter(|_| path == default) else {
        return Ok(());
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != geteuid() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{} is not your own directory (another user's, or a link)",
                dir.display()
            ),
        ));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::*;

    async fn recv(rx: &mut mpsc::Receiver<Message>) -> Option<Message> {
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("timed out")
    }

    #[tokio::test]
    async fn framed_round_trip_over_a_byte_stream() {
        let (a, b) = tokio::io::duplex(64);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let mut left = framed(ar, aw);
        let mut right = framed(br, bw);

        let big = "x".repeat(10_000);
        let msg = Message::Notification {
            method: "n".into(),
            params: Some(json!({ "text": big })),
        };
        left.tx.send(msg.clone()).await.unwrap();
        assert_eq!(recv(&mut right.rx).await, Some(msg));

        drop(left.tx);
        assert_eq!(recv(&mut right.rx).await, None);
        right
            .tx
            .send(Message::Notification {
                method: "back".into(),
                params: None,
            })
            .await
            .unwrap();
        assert!(matches!(
            recv(&mut left.rx).await,
            Some(Message::Notification { .. })
        ));
    }

    #[tokio::test]
    async fn queued_messages_around_a_large_one_arrive_in_order_then_close() {
        let (a, b) = tokio::io::duplex(64);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let left = framed(ar, aw);
        let mut right = framed(br, bw);

        let sent: Vec<Message> = [10, 2 * TRIM_AFTER_BYTES, 10]
            .into_iter()
            .enumerate()
            .map(|(i, len)| Message::Notification {
                method: format!("m{i}"),
                params: Some(json!({ "text": "x".repeat(len) })),
            })
            .collect();
        for msg in &sent {
            left.tx.send(msg.clone()).await.unwrap();
        }
        drop(left.tx);

        for msg in sent {
            assert_eq!(recv(&mut right.rx).await, Some(msg));
        }
        assert_eq!(recv(&mut right.rx).await, None);
    }

    #[tokio::test]
    async fn oversized_frame_is_rejected_before_decoding() {
        let (mut raw, b) = tokio::io::duplex(64 * 1024);
        let (br, bw) = tokio::io::split(b);
        let mut conn = framed(br, bw);
        let writer = tokio::spawn(async move {
            let block = vec![b'x'; 64 * 1024];
            for _ in 0..MAX_FRAME_BYTES / block.len() as u64 {
                raw.write_all(&block).await.unwrap();
            }
            raw.write_all(b"x").await.unwrap();
            let mut reply = BufReader::new(raw).lines();
            codec::decode(&reply.next_line().await.unwrap().unwrap()).unwrap()
        });
        assert_eq!(recv(&mut conn.rx).await, None);
        assert!(matches!(
            writer.await.unwrap(),
            Message::Response {
                result: Err(RpcError {
                    code: RpcError::INVALID_REQUEST,
                    ..
                }),
                ..
            }
        ));
    }

    #[tokio::test]
    async fn malformed_lines_get_a_parse_error() {
        let (raw, b) = tokio::io::duplex(1024);
        let (br, bw) = tokio::io::split(b);
        let mut conn = framed(br, bw);
        let (raw_r, mut raw_w) = tokio::io::split(raw);
        let mut replies = BufReader::new(raw_r).lines();

        raw_w
            .write_all(b"garbage\n\n{\"jsonrpc\":\"2.0\",\"method\":\"ok\"}\n")
            .await
            .unwrap();
        let reply = codec::decode(&replies.next_line().await.unwrap().unwrap()).unwrap();
        assert!(matches!(
            reply,
            Message::Response {
                id: RequestId::Null,
                result: Err(RpcError {
                    code: RpcError::PARSE_ERROR,
                    ..
                })
            }
        ));
        assert!(
            matches!(recv(&mut conn.rx).await, Some(Message::Notification { method, .. }) if method == "ok")
        );
    }
}

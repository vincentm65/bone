#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bone_proto::client::{Client, ClientError, Event, connect, reconnect, spawn};
use bone_proto::methods::{
    AskList, AskRequested, AskRequestedParams, Echo, EchoParams, Echoed, Empty, SettingsGet,
};
use bone_proto::transport::{framed, in_process};
use bone_proto::{Connection, Message, PROTOCOL_VERSION, RequestId, RpcError};
use serde_json::{Value, json};

async fn next(conn: &mut Connection) -> Message {
    tokio::time::timeout(Duration::from_secs(5), conn.rx.recv())
        .await
        .expect("timed out waiting for a message")
        .expect("connection closed")
}

async fn next_request(conn: &mut Connection) -> (RequestId, String, Option<Value>) {
    match next(conn).await {
        Message::Request { id, method, params } => (id, method, params),
        other => panic!("expected a request, got {other:?}"),
    }
}

async fn reply(conn: &Connection, id: RequestId, result: Value) {
    conn.tx
        .send(Message::Response {
            id,
            result: Ok(result),
        })
        .await
        .unwrap();
}

async fn reply_error(conn: &Connection, id: RequestId, error: RpcError) {
    conn.tx
        .send(Message::Response {
            id,
            result: Err(error),
        })
        .await
        .unwrap();
}

async fn notify(conn: &Connection, method: &str, params: Option<Value>) {
    conn.tx
        .send(Message::Notification {
            method: method.to_owned(),
            params,
        })
        .await
        .unwrap();
}

fn init_result(version: u32) -> Value {
    json!({"protocol_version": version, "server_name": "test", "server_version": "1"})
}

fn socket_path(tag: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "bone-proto-client-{}-{}-{tag}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("s.sock")
}

fn echo(text: &str) -> EchoParams {
    EchoParams {
        text: text.to_owned(),
    }
}

fn client_pair() -> (Arc<Client>, bone_proto::client::EventStream, Connection) {
    let (conn, server) = in_process();
    let (client, events) = Client::new(conn);
    (Arc::new(client), events, server)
}

#[tokio::test]
async fn requests_send_their_method_and_params_and_return_the_matching_result() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.request::<Echo>(echo("hello")).await });
    let (id, method, params) = next_request(&mut server).await;
    assert_eq!(method, "echo");
    assert_eq!(params, Some(json!({"text": "hello"})));
    reply(&server, id, json!({"text": "hello back"})).await;
    assert_eq!(call.await.unwrap().unwrap(), echo("hello back"));
}

#[tokio::test]
async fn typed_requests_use_each_methods_wire_name() {
    let (client, _events, mut server) = client_pair();
    let settings = {
        let client = client.clone();
        tokio::spawn(async move { client.request::<SettingsGet>(Empty {}).await })
    };
    let (id, method, params) = next_request(&mut server).await;
    assert_eq!(method, "settings/get");
    assert_eq!(params, Some(json!({})));
    reply(&server, id, json!({"theme": "dark"})).await;
    assert_eq!(settings.await.unwrap().unwrap(), json!({"theme": "dark"}));

    let asks = {
        let client = client.clone();
        tokio::spawn(async move { client.request::<AskList>(Empty {}).await })
    };
    let (id, method, _) = next_request(&mut server).await;
    assert_eq!(method, "ask/list");
    reply(&server, id, json!([])).await;
    assert!(asks.await.unwrap().unwrap().is_empty());
}

#[tokio::test]
async fn request_ids_are_unique_per_request() {
    let (client, _events, mut server) = client_pair();
    let first = client.request_raw("a", json!(null));
    let second = client.request_raw("b", json!(null));
    let answer = async {
        let (id_a, method_a, _) = next_request(&mut server).await;
        let (id_b, method_b, _) = next_request(&mut server).await;
        assert_eq!((method_a.as_str(), method_b.as_str()), ("a", "b"));
        assert_ne!(id_a, id_b);
        reply(&server, id_a, json!("A")).await;
        reply(&server, id_b, json!("B")).await;
    };
    let (first, second, ()) = tokio::join!(first, second, answer);
    assert_eq!(first.unwrap(), json!("A"));
    assert_eq!(second.unwrap(), json!("B"));
}

#[tokio::test]
async fn out_of_order_responses_reach_the_request_they_answer() {
    let (client, _events, mut server) = client_pair();
    let mut calls = Vec::new();
    for i in 0..4 {
        let client = client.clone();
        calls.push(tokio::spawn(async move {
            client
                .request::<Echo>(echo(&format!("q{i}")))
                .await
                .unwrap()
        }));
    }
    let mut received = Vec::new();
    for _ in 0..4 {
        let (id, _, params) = next_request(&mut server).await;
        let text = params.unwrap()["text"].as_str().unwrap().to_owned();
        received.push((id, text));
    }
    for (id, text) in received.into_iter().rev() {
        reply(&server, id, json!({"text": format!("answer to {text}")})).await;
    }
    for (i, call) in calls.into_iter().enumerate() {
        assert_eq!(call.await.unwrap(), echo(&format!("answer to q{i}")));
    }
}

#[tokio::test]
async fn a_response_with_an_unknown_id_is_ignored() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.request_raw("m", json!({})).await });
    let (id, _, _) = next_request(&mut server).await;
    reply(&server, RequestId::Number(9999), json!("stray")).await;
    reply(&server, id, json!("mine")).await;
    assert_eq!(call.await.unwrap().unwrap(), json!("mine"));
}

#[tokio::test]
async fn an_error_response_surfaces_as_an_rpc_error() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.request_raw("nope", json!({})).await });
    let (id, _, _) = next_request(&mut server).await;
    reply_error(&server, id, RpcError::method_not_found("nope")).await;
    match call.await.unwrap() {
        Err(ClientError::Rpc(e)) => {
            assert_eq!(e.code, RpcError::METHOD_NOT_FOUND);
            assert_eq!(e.message, "method not found: nope");
        }
        other => panic!("expected an rpc error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_result_of_the_wrong_shape_is_a_decode_error() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.request::<Echo>(echo("x")).await });
    let (id, _, _) = next_request(&mut server).await;
    reply(&server, id, json!({"unexpected": 1})).await;
    let err = call.await.unwrap().unwrap_err();
    assert!(matches!(err, ClientError::Decode(_)), "{err:?}");
    assert!(err.to_string().starts_with("malformed response: "));
}

#[tokio::test]
async fn dropping_the_server_fails_pending_and_later_requests_as_disconnected() {
    let (client, mut events, mut server) = client_pair();
    let pending = {
        let client = client.clone();
        tokio::spawn(async move { client.request_raw("m", json!({})).await })
    };
    let _ = next_request(&mut server).await;
    drop(server);
    assert!(matches!(
        pending.await.unwrap(),
        Err(ClientError::Disconnected)
    ));
    assert!(events.recv().await.is_none());
    let later = tokio::time::timeout(
        Duration::from_secs(5),
        client.request_raw("again", json!({})),
    )
    .await
    .expect("request hung");
    assert!(matches!(later, Err(ClientError::Disconnected)), "{later:?}");
    assert_eq!(ClientError::Disconnected.to_string(), "connection closed");
}

#[tokio::test]
async fn initialize_sends_the_protocol_version_and_client_name() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.initialize("my-client").await });
    let (id, method, params) = next_request(&mut server).await;
    assert_eq!(method, "initialize");
    assert_eq!(
        params,
        Some(json!({"protocol_version": PROTOCOL_VERSION, "client_name": "my-client"}))
    );
    reply(&server, id, init_result(PROTOCOL_VERSION)).await;
    let result = call.await.unwrap().unwrap();
    assert_eq!(result.server_name, "test");
    assert_eq!(result.server_version, "1");
    assert_eq!(result.protocol_version, PROTOCOL_VERSION);
}

#[tokio::test]
async fn initialize_rejects_a_server_with_another_protocol_version() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.initialize("c").await });
    let (id, _, _) = next_request(&mut server).await;
    let other = PROTOCOL_VERSION + 7;
    reply(&server, id, init_result(other)).await;
    let err = call.await.unwrap().unwrap_err();
    assert!(
        matches!(err, ClientError::VersionMismatch { server } if server == other),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        format!("server speaks protocol {other}, this client speaks {PROTOCOL_VERSION}")
    );
}

#[tokio::test]
async fn initialize_passes_a_server_error_through() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.initialize("c").await });
    let (id, _, _) = next_request(&mut server).await;
    reply_error(
        &server,
        id,
        RpcError::new(RpcError::VERSION_MISMATCH, "too old"),
    )
    .await;
    match call.await.unwrap() {
        Err(ClientError::Rpc(e)) => assert_eq!(e.code, RpcError::VERSION_MISMATCH),
        other => panic!("expected an rpc error, got {other:?}"),
    }
}

#[tokio::test]
async fn shutdown_sends_the_request_and_succeeds_when_the_server_acknowledges() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.shutdown().await });
    let (id, method, params) = next_request(&mut server).await;
    assert_eq!(method, "shutdown");
    assert_eq!(params, Some(json!({})));
    reply(&server, id, Value::Null).await;
    call.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_reports_a_server_error() {
    let (client, _events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.shutdown().await });
    let (id, _, _) = next_request(&mut server).await;
    reply_error(&server, id, RpcError::new(RpcError::BUSY, "busy")).await;
    let outcome = call.await.unwrap();
    assert!(
        matches!(outcome, Err(ClientError::Rpc(ref e)) if e.code == RpcError::BUSY),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn shutdown_fails_when_the_connection_is_gone() {
    let (client, _events, server) = client_pair();
    drop(server);
    let outcome = tokio::time::timeout(Duration::from_secs(5), client.shutdown())
        .await
        .expect("shutdown hung");
    assert!(matches!(outcome, Err(ClientError::Disconnected)));
}

#[tokio::test]
async fn notifications_arrive_as_events_in_order() {
    let (_client, mut events, server) = client_pair();
    notify(&server, "first", Some(json!({"n": 1}))).await;
    notify(&server, "second", None).await;
    notify(&server, "third", Some(json!([1, 2]))).await;
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(
            tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("timed out")
                .expect("stream ended"),
        );
    }
    assert_eq!(
        seen,
        vec![
            Event {
                method: "first".into(),
                params: Some(json!({"n": 1}))
            },
            Event {
                method: "second".into(),
                params: None
            },
            Event {
                method: "third".into(),
                params: Some(json!([1, 2]))
            },
        ]
    );
}

#[tokio::test]
async fn events_and_server_requests_do_not_disturb_pending_requests() {
    let (client, mut events, mut server) = client_pair();
    let call = tokio::spawn(async move { client.request_raw("m", json!({})).await });
    let (id, _, _) = next_request(&mut server).await;
    notify(&server, "note", None).await;
    server
        .tx
        .send(Message::Request {
            id: RequestId::Number(77),
            method: "server/asks".into(),
            params: None,
        })
        .await
        .unwrap();
    reply(&server, id, json!("done")).await;
    assert_eq!(call.await.unwrap().unwrap(), json!("done"));
    let event = events.recv().await.unwrap();
    assert_eq!(event.method, "note");
    drop(server);
    assert!(events.recv().await.is_none());
}

#[test]
fn event_parse_returns_params_only_for_the_matching_notification() {
    let event = Event {
        method: "echoed".into(),
        params: Some(json!({"text": "hi"})),
    };
    let parsed = event.parse::<Echoed>().expect("method matches").unwrap();
    assert_eq!(parsed, echo("hi"));
    assert!(event.parse::<AskRequested>().is_none());

    let other = Event {
        method: "ask/requested".into(),
        params: Some(json!({"ask_id": 1, "question": {"q": 1}})),
    };
    assert!(other.parse::<Echoed>().is_none());
    let ask: AskRequestedParams = other.parse::<AskRequested>().unwrap().unwrap();
    assert_eq!(ask.question, json!({"q": 1}));
}

#[test]
fn event_parse_reports_malformed_and_missing_params_as_errors() {
    let bad = Event {
        method: "echoed".into(),
        params: Some(json!({"text": 5})),
    };
    assert!(bad.parse::<Echoed>().unwrap().is_err());
    let missing = Event {
        method: "echoed".into(),
        params: None,
    };
    assert!(missing.parse::<Echoed>().unwrap().is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn connect_reaches_a_unix_socket_server() {
    let path = socket_path("connect");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (r, w) = stream.into_split();
        let mut conn = framed(r, w);
        let (id, method, params) = next_request(&mut conn).await;
        assert_eq!(method, "echo");
        reply(&conn, id, params.unwrap()).await;
        notify(&conn, "echoed", Some(json!({"text": "pushed"}))).await;
        conn
    });
    let (client, mut events) = Client::new(connect(&path).await.unwrap());
    assert_eq!(
        client.request::<Echo>(echo("over a socket")).await.unwrap(),
        echo("over a socket")
    );
    let event = events.recv().await.unwrap();
    assert_eq!(event.parse::<Echoed>().unwrap().unwrap(), echo("pushed"));
    let _keep = server.await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn connect_to_a_missing_socket_is_an_io_error() {
    let path = socket_path("missing");
    assert!(connect(&path).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn spawn_connects_to_the_childs_stdin_and_stdout() {
    let mut cmd = tokio::process::Command::new("cat");
    cmd.stderr(std::process::Stdio::null());
    let (mut conn, _child) = spawn(cmd).unwrap();
    let sent = Message::Notification {
        method: "echoed".into(),
        params: Some(json!({"text": "via cat"})),
    };
    conn.tx.send(sent.clone()).await.unwrap();
    assert_eq!(next(&mut conn).await, sent);
}

#[cfg(unix)]
#[tokio::test]
async fn spawn_fails_for_a_missing_program() {
    let cmd = tokio::process::Command::new("/nonexistent/bone-proto-test-program");
    assert!(spawn(cmd).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_waits_for_the_server_then_returns_a_ready_client() {
    let path = socket_path("reconnect");
    let waiting = tokio::spawn(reconnect(path.clone(), "reconnector"));
    tokio::task::yield_now().await;
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (r, w) = stream.into_split();
        let mut conn = framed(r, w);
        let (id, method, params) = next_request(&mut conn).await;
        assert_eq!(method, "initialize");
        assert_eq!(params.unwrap()["client_name"], "reconnector");
        reply(&conn, id, init_result(PROTOCOL_VERSION)).await;
        let (id, method, _) = next_request(&mut conn).await;
        assert_eq!(method, "settings/get");
        reply(&conn, id, json!({"model": "m1"})).await;
        let (id, method, _) = next_request(&mut conn).await;
        assert_eq!(method, "ask/list");
        reply(
            &conn,
            id,
            json!([{"ask_id": 1, "question": {"text": "ok?"}}]),
        )
        .await;
        notify(&conn, "echoed", Some(json!({"text": "after"}))).await;
        conn
    });
    let mut got = tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("reconnect never returned")
        .unwrap();
    assert_eq!(got.settings, json!({"model": "m1"}));
    assert_eq!(got.asks.len(), 1);
    assert_eq!(got.asks[0].question, json!({"text": "ok?"}));
    let event = got.events.recv().await.unwrap();
    assert_eq!(event.parse::<Echoed>().unwrap().unwrap(), echo("after"));
    let _keep = server.await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_backs_off_between_failed_attempts() {
    let path = socket_path("backoff");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let started = std::time::Instant::now();
    let waiting = tokio::spawn(reconnect(path.clone(), "reconnector"));
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            drop(stream);
        }
        let (stream, _) = listener.accept().await.unwrap();
        let reached = started.elapsed();
        let (r, w) = stream.into_split();
        let mut conn = framed(r, w);
        for result in [init_result(PROTOCOL_VERSION), json!({}), json!([])] {
            let (id, _, _) = next_request(&mut conn).await;
            reply(&conn, id, result).await;
        }
        (conn, reached)
    });
    tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("reconnect never returned")
        .unwrap();
    let (_conn, reached) = server.await.unwrap();
    assert!(
        reached >= Duration::from_millis(1700),
        "third attempt came after only {reached:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_retries_after_a_server_that_fails_the_handshake() {
    let path = socket_path("badhandshake");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let waiting = tokio::spawn(reconnect(path.clone(), "reconnector"));
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (r, w) = stream.into_split();
        let mut conn = framed(r, w);
        let (id, _, _) = next_request(&mut conn).await;
        reply(&conn, id, init_result(PROTOCOL_VERSION + 1)).await;
        drop(conn);

        let (stream, _) = listener.accept().await.unwrap();
        let (r, w) = stream.into_split();
        let mut conn = framed(r, w);
        for result in [
            init_result(PROTOCOL_VERSION),
            json!({"second": true}),
            json!([]),
        ] {
            let (id, _, _) = next_request(&mut conn).await;
            reply(&conn, id, result).await;
        }
        conn
    });
    let got = tokio::time::timeout(Duration::from_secs(20), waiting)
        .await
        .expect("reconnect never returned")
        .unwrap();
    assert_eq!(got.settings, json!({"second": true}));
    assert!(got.asks.is_empty());
    let _keep = server.await.unwrap();
}

#[cfg(unix)]
async fn accept(listener: &tokio::net::UnixListener) -> Connection {
    let (stream, _) = tokio::time::timeout(Duration::from_secs(15), listener.accept())
        .await
        .expect("reconnect did not attempt a connection")
        .unwrap();
    let (r, w) = stream.into_split();
    framed(r, w)
}

#[cfg(unix)]
async fn serve_snapshot(
    conn: &mut Connection,
    settings: Value,
    asks: Value,
    buffered: Vec<(&str, Value)>,
) -> Vec<String> {
    let mut methods = Vec::new();
    for _ in 0..3 {
        let (id, method, _) = next_request(conn).await;
        let result = match method.as_str() {
            "initialize" => init_result(PROTOCOL_VERSION),
            "settings/get" => settings.clone(),
            "ask/list" => {
                for (name, params) in &buffered {
                    notify(conn, name, Some(params.clone())).await;
                }
                asks.clone()
            }
            other => panic!("unexpected request {other}"),
        };
        reply(conn, id, result).await;
        methods.push(method);
    }
    methods
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_waits_out_an_absent_socket_and_delivers_the_snapshot_before_buffered_events() {
    let path = socket_path("snapshot");
    let mut waiting = Box::pin(reconnect(path.clone(), "reconnector"));
    assert!(
        tokio::time::timeout(Duration::from_millis(350), &mut waiting)
            .await
            .is_err()
    );
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let ask = json!({
        "ask_id": 17,
        "session_id": "s-new",
        "question": {"kind": "approval", "title": "Allow shell?"}
    });
    let resolved = json!({"ask_id": 17, "answer": "allow"});
    let settings = json!({"marker": "snapshot", "tui": {"prompt_max_height": 6}});
    let server = async {
        let mut conn = accept(&listener).await;
        let methods = serve_snapshot(
            &mut conn,
            settings.clone(),
            json!([ask]),
            vec![
                ("ask/requested", ask.clone()),
                ("ask/resolved", resolved.clone()),
            ],
        )
        .await;
        (conn, methods)
    };
    let (mut got, (_conn, methods)) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(waiting, server)
    })
    .await
    .expect("reconnect failed after the socket appeared");
    assert_eq!(methods, ["initialize", "settings/get", "ask/list"]);
    assert_eq!(got.settings, settings);
    assert_eq!(serde_json::to_value(&got.asks).unwrap(), json!([ask]));
    for (method, params) in [("ask/requested", ask), ("ask/resolved", resolved)] {
        let event = tokio::time::timeout(Duration::from_secs(10), got.events.recv())
            .await
            .expect("a buffered notification never arrived")
            .unwrap();
        assert_eq!(event.method, method);
        assert_eq!(event.params, Some(params));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_retries_a_failed_initialize_or_snapshot_without_returning_partial_state() {
    for failed in ["initialize", "settings/get", "ask/list"] {
        let path = socket_path("partial");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let server = async {
            let mut bad = accept(&listener).await;
            for method in ["initialize", "settings/get", "ask/list"] {
                let (id, got, _) = next_request(&mut bad).await;
                assert_eq!(got, method);
                if method == failed {
                    reply_error(&bad, id, RpcError::new(1, "retry me")).await;
                    break;
                }
                let result = match method {
                    "initialize" => init_result(PROTOCOL_VERSION),
                    _ => json!({"partial": true}),
                };
                reply(&bad, id, result).await;
            }
            let mut good = accept(&listener).await;
            let methods =
                serve_snapshot(&mut good, json!({"complete": true}), json!([]), vec![]).await;
            (bad, good, methods)
        };
        let (got, (_bad, _good, methods)) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(reconnect(path, "reconnector"), server)
        })
        .await
        .expect("failed handshake was not retried");
        assert_eq!(
            got.settings,
            json!({"complete": true}),
            "failure at {failed}"
        );
        assert!(got.asks.is_empty(), "failure at {failed}");
        assert_eq!(methods, ["initialize", "settings/get", "ask/list"]);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_times_out_a_stalled_ask_snapshot_and_retries() {
    let path = socket_path("stalled");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let server = async {
        let mut stalled = accept(&listener).await;
        for (expected, result) in [
            ("initialize", init_result(PROTOCOL_VERSION)),
            ("settings/get", json!({"partial": true})),
        ] {
            let (id, method, _) = next_request(&mut stalled).await;
            assert_eq!(method, expected);
            reply(&stalled, id, result).await;
        }
        let (_, method, _) = next_request(&mut stalled).await;
        assert_eq!(method, "ask/list");
        let mut good = accept(&listener).await;
        let methods = serve_snapshot(&mut good, json!({"complete": true}), json!([]), vec![]).await;
        (stalled, good, methods)
    };
    let (got, (_stalled, _good, methods)) = tokio::time::timeout(Duration::from_secs(25), async {
        tokio::join!(reconnect(path, "reconnector"), server)
    })
    .await
    .expect("the stalled snapshot was never abandoned");
    assert_eq!(got.settings, json!({"complete": true}));
    assert!(got.asks.is_empty());
    assert_eq!(methods, ["initialize", "settings/get", "ask/list"]);
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_dropping_the_future_closes_the_pending_handshake_and_stops_trying() {
    let path = socket_path("drop-handshake");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let mut waiting = Box::pin(reconnect(path, "reconnector"));
    let mut conn = tokio::select! {
        conn = accept(&listener) => conn,
        _ = &mut waiting => panic!("reconnect returned without a handshake"),
    };
    let (_, method, _) = tokio::select! {
        request = next_request(&mut conn) => request,
        _ = &mut waiting => panic!("reconnect returned without an initialize reply"),
    };
    assert_eq!(method, "initialize");
    drop(waiting);
    let closed = tokio::time::timeout(Duration::from_secs(10), conn.rx.recv())
        .await
        .expect("dropping reconnect left the pending connection open");
    assert!(closed.is_none());
    assert!(
        tokio::time::timeout(Duration::from_millis(800), listener.accept())
            .await
            .is_err(),
        "dropping reconnect left another attempt running"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn reconnect_dropping_the_future_during_backoff_stops_trying() {
    let path = socket_path("drop-backoff");
    let mut waiting = Box::pin(reconnect(path.clone(), "reconnector"));
    assert!(
        tokio::time::timeout(Duration::from_millis(350), &mut waiting)
            .await
            .is_err()
    );
    drop(waiting);
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(800), listener.accept())
            .await
            .is_err(),
        "a cancelled reconnect still attempted a connection"
    );
}

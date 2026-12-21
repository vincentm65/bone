#![cfg_attr(not(target_os = "linux"), allow(unused_imports))]

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use bone_proto::client::{Client, ClientError, connect, spawn};
use bone_proto::methods::{
    CoreStop, Echo, EchoParams, Echoed, Empty, SessionCreate, SessionCreateParams, SessionList,
};
use bone_testkit::eventually;
use tokio::process::Command;
use tokio::time::timeout;

fn bone(data: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bone"));
    cmd.env("BONE_BASE_URL", "http://127.0.0.1:9")
        .env("BONE_MODEL", "m")
        .env("BONE_DATA_DIR", data)
        .env("BONE_CONFIG_DIR", data)
        .kill_on_drop(true);
    cmd
}

#[cfg(unix)]
async fn wait_for(path: &Path) {
    eventually(&format!("{} to appear", path.display()), || path.exists()).await;
}

#[cfg(target_os = "linux")]
struct Reaper<'a>(&'a [String; 2]);

#[cfg(target_os = "linux")]
impl Drop for Reaper<'_> {
    fn drop(&mut self) {
        for p in self.0 {
            if let Ok(pid) = p.parse::<i32>() {
                // SAFETY: kill takes plain integers and touches none of our memory.
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }
    }
}

#[tokio::test]
async fn stdio_session_and_shutdown() {
    let data = tempfile::tempdir().unwrap();
    let mut cmd = bone(data.path());
    cmd.arg("--headless");
    let (conn, mut child) = spawn(cmd).unwrap();
    let (client, _events) = Client::new(conn);

    let init = client.initialize("test").await.unwrap();
    assert_eq!(init.server_name, "bone");
    let info = client
        .request::<SessionCreate>(Default::default())
        .await
        .unwrap();
    let list = client
        .request::<SessionList>(Default::default())
        .await
        .unwrap();
    assert_eq!(list[0].session_id, info.session_id);

    client.shutdown().await.unwrap();
    let status = timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[tokio::test]
async fn stdio_exits_when_stdin_closes() {
    let data = tempfile::tempdir().unwrap();
    let mut child = bone(data.path())
        .arg("--headless")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let status = timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[cfg(unix)]
#[tokio::test]
async fn socket_serves_many_clients_and_cleans_up() {
    let data = tempfile::tempdir().unwrap();
    let sock = data.path().join("run/bone.sock");
    let mut server = bone(data.path())
        .args(["--headless", "--listen"])
        .arg(&sock)
        .spawn()
        .unwrap();
    wait_for(&sock).await;

    let (a, _a_events) = Client::new(connect(&sock).await.unwrap());
    let (b, mut b_events) = Client::new(connect(&sock).await.unwrap());
    a.initialize("a").await.unwrap();
    b.initialize("b").await.unwrap();
    a.request::<Echo>(EchoParams { text: "hi".into() })
        .await
        .unwrap();
    let event = timeout(Duration::from_secs(5), b_events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.parse::<Echoed>().unwrap().unwrap().text, "hi");

    a.shutdown().await.unwrap();
    b.request::<Echo>(EchoParams {
        text: "still here".into(),
    })
    .await
    .unwrap();

    let second = bone(data.path())
        .args(["--headless", "--listen"])
        .arg(&sock)
        .stderr(Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(!second.success());
    assert!(sock.exists());

    // SAFETY: kill takes plain integers and touches none of our memory.
    unsafe { libc::kill(server.id().unwrap() as i32, libc::SIGTERM) };
    let status = timeout(Duration::from_secs(5), server.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(!sock.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn core_stop_ends_a_listening_core_for_every_client() {
    let data = tempfile::tempdir().unwrap();
    let sock = data.path().join("bone.sock");
    let mut server = bone(data.path())
        .args(["--headless", "--listen"])
        .arg(&sock)
        .spawn()
        .unwrap();
    wait_for(&sock).await;
    let (a, _a_events) = Client::new(connect(&sock).await.unwrap());
    let (b, mut b_events) = Client::new(connect(&sock).await.unwrap());
    a.initialize("a").await.unwrap();
    b.initialize("b").await.unwrap();

    match a.request::<CoreStop>(Empty {}).await {
        Ok(stop) => assert!(stop.stopping),
        Err(e) => assert!(matches!(e, ClientError::Disconnected), "{e}"),
    }
    let status = timeout(Duration::from_secs(5), server.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
    assert!(!sock.exists());
    let closed = timeout(Duration::from_secs(5), b_events.recv())
        .await
        .unwrap();
    assert!(closed.is_none());
}

#[tokio::test]
async fn core_stop_leaves_a_core_without_a_listener_running() {
    let data = tempfile::tempdir().unwrap();
    let mut cmd = bone(data.path());
    cmd.arg("--headless");
    let (conn, _child) = spawn(cmd).unwrap();
    let (client, _events) = Client::new(conn);
    client.initialize("test").await.unwrap();
    let stop = client.request::<CoreStop>(Empty {}).await.unwrap();
    assert!(!stop.stopping);
    client
        .request::<Echo>(EchoParams {
            text: "still here".into(),
        })
        .await
        .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn stale_socket_is_replaced() {
    let data = tempfile::tempdir().unwrap();
    let sock = data.path().join("bone.sock");
    drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());

    let _server = bone(data.path())
        .args(["--headless", "--listen"])
        .arg(&sock)
        .spawn()
        .unwrap();
    eventually("the stale socket to be replaced", || {
        std::os::unix::net::UnixStream::connect(&sock).is_ok()
    })
    .await;
    let conn = timeout(Duration::from_secs(5), connect(&sock))
        .await
        .unwrap()
        .unwrap();
    let (client, _events) = Client::new(conn);
    client.initialize("test").await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_default_socket_directory_is_refused() {
    let data = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(data.path(), data.path().join("bone3")).unwrap();
    let mut cmd = bone(data.path());
    cmd.env("XDG_RUNTIME_DIR", data.path())
        .args(["--headless", "--listen"]);
    let output = timeout(Duration::from_secs(5), cmd.output())
        .await
        .unwrap()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("not your own directory"), "{stderr}");
}

#[tokio::test]
async fn explicit_connect_failure_does_not_load_core_or_start_one() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("core.lua"), "error('CORE_MUST_NOT_LOAD')").unwrap();
    let sock = data.path().join("missing.sock");
    let output = timeout(
        Duration::from_secs(5),
        bone(data.path()).arg("--connect").arg(&sock).output(),
    )
    .await
    .unwrap()
    .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("cannot connect to"), "{stderr}");
    assert!(!stderr.contains("CORE_MUST_NOT_LOAD"), "{stderr}");
    assert!(!sock.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn attaching_skips_core_config_even_with_empty_overrides() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".bone");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("core.lua"), "error('CORE_MUST_NOT_LOAD')").unwrap();
    let runtime = tempfile::tempdir().unwrap();
    let sock = runtime.path().join("bone3/bone.sock");
    let server_data = tempfile::tempdir().unwrap();
    let _server = bone(server_data.path())
        .args(["--headless", "--listen"])
        .arg(&sock)
        .spawn()
        .unwrap();
    wait_for(&sock).await;

    for explicit in [false, true] {
        let mut cmd = bone(&config);
        cmd.env("HOME", home.path())
            .env("XDG_RUNTIME_DIR", runtime.path())
            .stdin(Stdio::null());
        // SAFETY: the child runs only setsid, an async-signal-safe call, before exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            })
        };
        for name in [
            "BONE_CONFIG_DIR",
            "BONE_DATA_DIR",
            "BONE_MODEL",
            "BONE_BASE_URL",
            "BONE_API_KEY",
            "BONE_REASONING_EFFORT",
            "BONE_SYSTEM_PROMPT",
            "BONE_APPROVAL",
            "BONE_DEBUG_HTTP",
        ] {
            cmd.env(name, "");
        }
        if explicit {
            cmd.arg("--connect").arg(&sock);
        }
        let output = timeout(Duration::from_secs(10), cmd.output())
            .await
            .unwrap()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(!stderr.contains("CORE_MUST_NOT_LOAD"), "{stderr}");
        assert!(!stderr.contains("cannot connect"), "{stderr}");
        assert!(sock.exists());
    }
}

#[tokio::test]
async fn core_config_errors_keep_exit_code_two() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("core.lua"), "error('BROKEN_CORE')").unwrap();
    let output = timeout(
        Duration::from_secs(5),
        bone(data.path()).arg("--headless").output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("BROKEN_CORE"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn signals_end_the_shell_jobs_too() {
    let running = |pid: &str| {
        !pid.is_empty()
            && std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|s| !s.rsplit(") ").next().unwrap_or("").starts_with('Z'))
    };
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        let data = tempfile::tempdir().unwrap();
        let lua = r#"local n = 0
          bone.provider.register("jobs", { complete = function()
            n = n + 1
            local cmd = ({ "echo $$ > bg; exec sleep 99", "echo $$ > fg; exec sleep 99" })[n]
            if not cmd then return { content = "done" } end
            return { tool_calls = { { id = "c" .. n, name = "shell",
              arguments = { command = cmd, mode = n == 1 and "start" or nil } } } }
          end })
          bone.config.providers.jobs = { type = "jobs", model = "m" }"#;
        std::fs::write(data.path().join("core.lua"), lua).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_bone"));
        cmd.env("BONE_CONFIG_DIR", data.path()).arg("--headless");
        // SAFETY: the child runs only signal, async-signal-safe, before exec.
        unsafe {
            cmd.pre_exec(|| {
                for s in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                    if libc::signal(s, libc::SIG_DFL) == libc::SIG_ERR {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            })
        };
        let (conn, mut child) = spawn(cmd).unwrap();
        let (client, _events) = Client::new(conn);
        client.initialize("test").await.unwrap();
        let info = client
            .request::<SessionCreate>(SessionCreateParams {
                cwd: Some(data.path().display().to_string()),
                ..Default::default()
            })
            .await
            .unwrap();
        let turn = serde_json::json!({ "session_id": info.session_id, "text": "go" });
        client.request_raw("turn/start", turn).await.unwrap();
        let pid = |f| {
            std::fs::read_to_string(data.path().join(f))
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        eventually("both shell jobs to start", || {
            [pid("bg"), pid("fg")].iter().all(|p| running(p))
        })
        .await;
        let pids = [pid("bg"), pid("fg")];
        // SAFETY: kill takes plain integers and touches none of our memory.
        unsafe { libc::kill(child.id().unwrap() as i32, signal) };
        timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
        let reaper = Reaper(&pids);
        eventually(&format!("signal {signal}: shell jobs to end"), || {
            !pids.iter().any(|p| running(p))
        })
        .await;
        drop(reaper);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn nohup_still_keeps_a_core_running() {
    let data = tempfile::tempdir().unwrap();
    let mut cmd = bone(data.path());
    cmd.arg("--headless");
    // SAFETY: the child runs only signal, async-signal-safe, before exec.
    unsafe {
        cmd.pre_exec(|| {
            (libc::signal(libc::SIGHUP, libc::SIG_IGN) != libc::SIG_ERR)
                .then_some(())
                .ok_or_else(std::io::Error::last_os_error)
        })
    };
    let (conn, mut child) = spawn(cmd).unwrap();
    let (client, _events) = Client::new(conn);
    client.initialize("test").await.unwrap();
    // SAFETY: kill takes plain integers and touches none of our memory.
    unsafe { libc::kill(child.id().unwrap() as i32, libc::SIGHUP) };
    let echoed = timeout(
        Duration::from_secs(5),
        client.request::<Echo>(EchoParams {
            text: "after hup".into(),
        }),
    )
    .await
    .expect("core stopped answering after an ignored SIGHUP")
    .unwrap();
    assert_eq!(echoed.text, "after hup");
    assert!(
        child.try_wait().unwrap().is_none(),
        "bone exited on an ignored SIGHUP"
    );
}

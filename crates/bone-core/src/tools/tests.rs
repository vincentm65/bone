use std::time::{Duration, Instant};

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::*;

fn ctx(dir: &tempfile::TempDir) -> ToolContext {
    ToolContext {
        call_id: String::new(),
        cwd: dir.path().to_owned(),
        session_id: "test".into(),
        cancel: CancellationToken::new(),
        jobs: Default::default(),
        output: None,
        processes: None,
    }
}

async fn call(ctx: &ToolContext, name: &str, args: Value) -> ToolResult {
    Registry::builtin().get(name).unwrap().call(args, ctx).await
}

#[tokio::test]
async fn write_read_edit() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);

    let out = call(
        &ctx,
        "write_file",
        json!({"path": "sub/a.txt", "content": "one\ntwo\ntwo\n"}),
    )
    .await;
    assert!(out.unwrap().starts_with("Created"));

    let out = call(
        &ctx,
        "read_file",
        json!({"path": "sub/a.txt", "offset": 2, "limit": 1}),
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        "two\n\n[showing lines 2-2 of 3; 1 line not shown. Raise limit instead of another small read]\n"
    );

    let err = call(
        &ctx,
        "edit_file",
        json!({"path": "sub/a.txt", "old_string": "two", "new_string": "2"}),
    )
    .await;
    assert!(err.unwrap_err().contains("matches 2 places"));
    let err = call(
        &ctx,
        "edit_file",
        json!({"path": "sub/a.txt", "old_string": "zzz", "new_string": "2"}),
    )
    .await;
    assert!(err.unwrap_err().contains("not found"));

    let out = call(
        &ctx,
        "edit_file",
        json!({"path": "sub/a.txt", "old_string": "one", "new_string": "1"}),
    )
    .await;
    assert_eq!(
        out.unwrap(),
        format!(
            "Replaced 1 occurrence in {}",
            dir.path().join("sub/a.txt").display()
        )
    );
    let out = call(
        &ctx,
        "edit_file",
        json!({"path": "sub/a.txt", "old_string": "two", "new_string": "2", "replace_all": true}),
    )
    .await;
    assert!(out.unwrap().starts_with("Replaced 2 occurrences"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("sub/a.txt")).unwrap(),
        "1\n2\n2\n"
    );
}

#[tokio::test]
async fn bad_arguments_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let err = call(&ctx(&dir), "read_file", json!({"nope": 1}))
        .await
        .unwrap_err();
    assert!(err.starts_with("invalid arguments"), "{err}");
    assert!(
        parse_args("{not json")
            .unwrap_err()
            .contains("not valid JSON")
    );
    assert!(
        parse_args(r#"{"path": "a", "edits": [{"#)
            .unwrap_err()
            .contains("cut off")
    );
    assert_eq!(parse_args("  ").unwrap(), json!({}));
}

#[tokio::test]
async fn shell_combines_output_and_reports_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let out = call(
        &ctx(&dir),
        "shell",
        json!({"command": "echo out; echo err >&2; pwd; exit 3"}),
    )
    .await
    .unwrap();
    let pwd = std::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(out, format!("out\nerr\n{}\n[exit code: 3]", pwd.display()));
}

#[tokio::test]
async fn shell_does_not_wait_for_background_processes() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("leaked");
    let start = Instant::now();
    let out = call(
        &ctx(&dir),
        "shell",
        json!({"command": format!("(sleep 0.3; echo leaked > '{}') & echo started", marker.display())}),
    )
    .await
    .unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(out, "started\n[exit code: 0]");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        !marker.exists(),
        "background descendant survived shell exit"
    );
}

#[tokio::test]
async fn shell_timeout_and_cancel_kill_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let start = Instant::now();
    let err = call(
        &ctx,
        "shell",
        json!({"command": "echo hi; sleep 30", "timeout_secs": 1}),
    )
    .await
    .unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(err, "hi\n[timed out after 1s; process killed]");

    let mut ctx = ctx;
    let cancel = ctx.cancel.clone();
    ctx.output = Some(std::sync::Arc::new(move |_: &str| cancel.cancel()));
    let err = call(&ctx, "shell", json!({"command": "echo ready; sleep 30"}))
        .await
        .unwrap_err();
    assert!(err.ends_with("[cancelled; process killed]"), "{err}");
}

#[test]
fn truncate_middle_respects_char_boundaries() {
    let s = "ééééé";
    let t = truncate_middle(s, 3, 3);
    assert!(t.starts_with("é\n") && t.ends_with("\né"), "{t}");
    assert_eq!(truncate_middle("short", 3, 3), "short");
}

#[tokio::test]
async fn plain_read_partial_pagination_and_end_behavior() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    std::fs::write(dir.path().join("plain.txt"), "first\n  second\t\n\nlast\n").unwrap();
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "plain.txt", "offset": 2, "limit": 2}),
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        "  second\t\n\n\n[showing lines 2-3 of 4; 1 line not shown. Raise limit instead of another small read]\n"
    );
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "plain.txt", "offset": 4, "limit": 2}),
    )
    .await
    .unwrap();
    assert_eq!(out, "last\n");
    let err = call(&ctx, "read_file", json!({"path": "plain.txt", "offset": 5}))
        .await
        .unwrap_err();
    assert_eq!(err, "offset 5 is past the end of the file (4 lines)");
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "plain.txt", "offset": 0, "limit": 0}),
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        "first\n\n[showing lines 1-1 of 4; 3 lines not shown. Raise limit instead of another small read]\n"
    );
}

#[tokio::test]
async fn plain_read_empty_binary_and_lossy_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    std::fs::write(dir.path().join("empty.txt"), "").unwrap();
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "empty.txt", "offset": 99}),
    )
    .await
    .unwrap();
    assert_eq!(out, "(empty file)");
    std::fs::write(dir.path().join("binary.txt"), b"a\0b").unwrap();
    let err = call(&ctx, "read_file", json!({"path": "binary.txt"}))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        format!(
            "{} looks like a binary file",
            dir.path().join("binary.txt").display()
        )
    );
    std::fs::write(dir.path().join("lossy.txt"), b"a\xffb\n").unwrap();
    let out = call(&ctx, "read_file", json!({"path": "lossy.txt"}))
        .await
        .unwrap();
    assert_eq!(out, "a\u{ff}b\n");
}

#[tokio::test]
async fn plain_read_default_limit_is_2000_lines() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let first = "line\n".repeat(2000);
    let text = format!("{first}last\n");
    std::fs::write(dir.path().join("many.txt"), &text).unwrap();
    let out = call(&ctx, "read_file", json!({"path": "many.txt"}))
        .await
        .unwrap();
    assert_eq!(
        out,
        format!("{first}\n[showing lines 1-2000 of 2001; 1 line not shown]\n")
    );
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "many.txt", "offset": 2001}),
    )
    .await
    .unwrap();
    assert_eq!(out, "last\n");
    let out = call(
        &ctx,
        "read_file",
        json!({"path": "many.txt", "limit": 2001}),
    )
    .await
    .unwrap();
    assert_eq!(out, text);
}

#[tokio::test]
async fn plain_read_to_exact_edit_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let original = "  α\t\n\n\tβ  \n";
    let updated = "  α\t\n\n\tchanged β  \n";
    std::fs::write(dir.path().join("roundtrip.txt"), original).unwrap();
    let read = call(&ctx, "read_file", json!({"path": "roundtrip.txt"}))
        .await
        .unwrap();
    assert_eq!(read, original);
    let out = call(
        &ctx,
        "edit_file",
        json!({"path": "roundtrip.txt", "old_string": read, "new_string": updated}),
    )
    .await
    .unwrap();
    assert!(out.starts_with("Replaced 1 occurrence"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("roundtrip.txt")).unwrap(),
        updated
    );
    let read = call(
        &ctx,
        "read_file",
        json!({"path": "roundtrip.txt", "offset": 3, "limit": 1}),
    )
    .await
    .unwrap();
    assert_eq!(read, "\tchanged β  \n");
    call(
        &ctx,
        "edit_file",
        json!({"path": "roundtrip.txt", "old_string": read, "new_string": "\tfinal β  \n"}),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("roundtrip.txt")).unwrap(),
        "  α\t\n\n\tfinal β  \n"
    );
}

#[tokio::test]
async fn batch_validation_failure_never_writes() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let path = dir.path().join("a.txt");
    let original = "alpha beta gamma\r\n";
    std::fs::write(&path, original).unwrap();
    for edits in [
        json!([{"old_string":"alpha", "new_string":"A"}, {"old_string":"missing", "new_string":"B"}]),
        json!([{"old_string":"alpha beta", "new_string":"A"}, {"old_string":"beta", "new_string":"B"}]),
        json!([{"old_string":"alpha", "new_string":"A"}, {"old_string":"beta", "new_string":"beta"}]),
        json!([{"old_string":"alpha", "new_string":"A"}, {"old_string":"", "new_string":"B"}]),
        json!([{"old_string":"alpha", "new_string":"A"}, {"old_string":"alpha", "new_string":"B"}]),
        json!([{"old_string":"alpha", "new_string":"A"}, {"old_string":"beta", "new_string":"B", "typo":true}]),
    ] {
        assert!(
            call(&ctx, "edit_file", json!({"path":"a.txt", "edits": edits}))
                .await
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }
    let out = call(
        &ctx,
        "edit_file",
        json!({"path":"a.txt", "edits":[
            {"old_string":"gamma", "new_string":"G"},
            {"old_string":"alpha", "new_string":"longer alpha"}
        ]}),
    )
    .await
    .unwrap();
    assert!(out.contains("2 edits"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "longer alpha beta G\r\n"
    );
}

#[tokio::test]
async fn shell_streams_output_while_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = got.clone();
    let mut ctx = ctx(&dir);
    ctx.output = Some(std::sync::Arc::new(move |t: &str| {
        sink.lock().unwrap().push(t.to_owned())
    }));
    let out = call(
        &ctx,
        "shell",
        json!({"command": "printf 'a\\n'; sleep 0.2; printf 'b é\\n'"}),
    )
    .await
    .unwrap();
    assert_eq!(out, "a\nb é\n[exit code: 0]");
    let chunks = got.lock().unwrap().clone();
    assert_eq!(
        chunks.first().map(String::as_str),
        Some("a\n"),
        "{chunks:?}"
    );
    assert_eq!(chunks.concat(), "a\nb é\n");
}

#[tokio::test]
async fn shell_manages_background_jobs_and_reports_completion() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = ctx(&dir);
    let (seen, mut updates) = tokio::sync::mpsc::unbounded_channel();
    ctx.processes = Some(std::sync::Arc::new(move |view, _| {
        let _ = seen.send(view);
    }));

    let started = call(
        &ctx,
        "shell",
        json!({"command": "printf first; sleep 0.1; printf second", "mode": "start"}),
    )
    .await
    .unwrap();
    let id = started
        .strip_prefix("background process started: ")
        .unwrap();
    let status = call(&ctx, "shell", json!({"action": "status", "id": id}))
        .await
        .unwrap();
    assert!(status.contains(id));

    let result = call(&ctx, "shell", json!({"action": "wait", "id": id}))
        .await
        .unwrap();
    assert_eq!(result, "firstsecond\n[exit code: 0]");

    let exited = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = updates.recv().await.expect("process updates");
            if view.state == ProcessState::Exited {
                break view;
            }
        }
    })
    .await
    .expect("an exit update");
    assert!(exited.tail.contains("first"), "{:?}", exited.tail);
}

#[test]
fn trim_front_cuts_in_batches_on_char_boundaries() {
    let mut s = "é".repeat(5);
    assert_eq!(shell::trim_front(&mut s, 8), 0);
    s.push_str("abc");
    assert_eq!(shell::trim_front(&mut s, 8), 6);
    assert_eq!(s, "ééabc");
}

#[test]
fn the_cleaner_settles_progress_lines_and_drops_escapes() {
    let mut c = shell::Cleaner::default();
    let mut out = String::new();
    for part in [
        "a\u{1b}[3",
        "1mred\u{1b}[0m\r",
        "\nbar 1\rbar 2\rbar 3\r\n",
        "x\u{8}y",
        "\u{1b}]0;title\u{7}z\n",
    ] {
        c.apply(part, &mut out);
    }
    assert_eq!(out, "ared\nbar 3\nyz\n");
}

#[tokio::test]
async fn edits_keep_crlf_and_bytes_that_are_not_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    std::fs::write(dir.path().join("a"), b"one\r\ntwo\r\n\x93caf\xe9\x94\r\n").unwrap();
    let shown = call(&ctx, "read_file", json!({"path": "a"})).await.unwrap();
    assert_eq!(shown, "one\ntwo\n“café”\n");
    let edits = json!([{"old_string": "one", "new_string": "1\n1b"},
        {"old_string": "two\n“café”", "new_string": "2\n‘cafè’"}]);
    call(&ctx, "edit_file", json!({"path": "a", "edits": edits}))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("a")).unwrap(),
        b"1\r\n1b\r\n2\r\n\x91caf\xe8\x92\r\n"
    );
    let edits = json!([{"old_string": "1b", "new_string": "🙂"}]);
    let err = call(&ctx, "edit_file", json!({"path": "a", "edits": edits})).await;
    assert!(err.unwrap_err().contains("Windows-1252"));
    std::fs::write(dir.path().join("b"), b"\xc3\xa9\n\xc3\xbf\xff").unwrap();
    let shown = call(&ctx, "read_file", json!({"path": "b"})).await.unwrap();
    assert_eq!(shown, "é\nÿ\u{fffd}\n");
    let edits = json!([{"old_string": "é", "new_string": "e"}]);
    assert!(
        call(&ctx, "edit_file", json!({"path": "b", "edits": edits}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn reads_are_capped_and_tilde_is_home() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    std::fs::write(
        dir.path().join("wide"),
        format!("{}\n", "x".repeat(1999)).repeat(3000),
    )
    .unwrap();
    let out = call(&ctx, "read_file", json!({"path": "wide"}))
        .await
        .unwrap();
    assert!(
        out.len() < 300_000 && out.contains("of 3000"),
        "{}",
        out.len()
    );
    let home = bone_lua::sys::home_dir().unwrap();
    assert_eq!(ctx.resolve("~/a"), home.join("a"));
    assert_eq!(ctx.resolve("~x"), dir.path().join("~x"));
}

#[tokio::test]
async fn shell_stdin_cannot_block_output_and_old_jobs_go_first() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let cmd = "head -c 300000 /dev/zero | tr '\\0' y; wc -c";
    let args = json!({"command": cmd, "stdin": "x".repeat(2_000_000), "timeout_secs": 5});
    let out = tokio::time::timeout(Duration::from_secs(10), call(&ctx, "shell", args));
    let out = out.await.expect("stdin blocked the command").unwrap();
    assert!(
        out.ends_with("2000000\n[exit code: 0]"),
        "{}",
        &out[out.len() - 50..]
    );
    for _ in 0..99 {
        call(&ctx, "shell", json!({"command": "true"}))
            .await
            .unwrap();
    }
    call(
        &ctx,
        "shell",
        json!({"command": "echo kept", "mode": "start"}),
    )
    .await
    .unwrap();
    call(&ctx, "shell", json!({"action": "wait", "id": "shell-101"}))
        .await
        .unwrap();
    let status = call(
        &ctx,
        "shell",
        json!({"action": "status", "id": "shell-101"}),
    )
    .await;
    assert!(status.unwrap().contains("kept"));
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn ctx_as(base: &ToolContext, session: &str) -> ToolContext {
    ToolContext {
        call_id: String::new(),
        cwd: base.cwd.clone(),
        session_id: session.into(),
        cancel: CancellationToken::new(),
        jobs: base.jobs.clone(),
        output: None,
        processes: None,
    }
}

async fn start(ctx: &ToolContext, mut args: Value) -> String {
    args["mode"] = json!("start");
    call(ctx, "shell", args)
        .await
        .unwrap()
        .strip_prefix("background process started: ")
        .unwrap()
        .to_owned()
}

async fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tick.tick().await;
    }
}

fn raw(ctx: &ToolContext, id: &str) -> String {
    ctx.jobs.read(&ctx.session_id, id, 0).unwrap().1
}

fn view_of(ctx: &ToolContext, id: &str) -> ProcessView {
    ctx.jobs
        .views(&ctx.session_id)
        .into_iter()
        .find(|v| v.id == id)
        .unwrap()
}

async fn status(ctx: &ToolContext, id: &str) -> Value {
    let out = call(ctx, "shell", json!({"action": "status", "id": id}))
        .await
        .unwrap();
    serde_json::from_str(&out).unwrap()
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit(')')
            .next()
            .and_then(|rest| rest.trim_start().chars().next())
            != Some('Z')
    })
}

fn pids_in(text: &str) -> Option<(u32, u32)> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == "pids").then_some(())?;
        Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
    })
}

#[tokio::test]
async fn background_jobs_end_in_the_state_that_describes_how_they_ended() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let mut missing = ctx_as(&ctx, "test");
    missing.cwd = dir.path().join("missing");
    let before = now_ms();
    let exited = start(
        &ctx,
        json!({"command": "printf '\\033[31mred\\033[0m\\nbar 1\\rbar 2\\n'"}),
    )
    .await;
    let timed_out = start(&ctx, json!({"command": "sleep 30", "timeout_secs": 1})).await;
    let cancelled = start(&ctx, json!({"command": "sleep 30"})).await;
    let running = start(&ctx, json!({"command": "sleep 30"})).await;
    let failed = start(&missing, json!({"command": "true"})).await;

    let out = call(&ctx, "shell", json!({"action": "kill", "id": cancelled}))
        .await
        .unwrap();
    assert_eq!(out, format!("cancel requested: {cancelled}"));

    let waited = |id: &str| call(&ctx, "shell", json!({"action": "wait", "id": id}));
    assert_eq!(waited(&exited).await.unwrap(), "red\nbar 2\n[exit code: 0]");
    let err = waited(&timed_out).await.unwrap_err();
    assert!(
        err.ends_with("[timed out after 1s; process killed]"),
        "{err}"
    );
    let err = waited(&cancelled).await.unwrap_err();
    assert!(err.ends_with("[cancelled; process killed]"), "{err}");
    let err = waited(&failed).await.unwrap_err();
    assert!(err.contains("[failed: "), "{err}");
    let after = now_ms();

    let table = [
        (&exited, "exited", false),
        (&timed_out, "timed_out", false),
        (&cancelled, "cancelled", false),
        (&failed, "failed", false),
        (&running, "running", true),
    ];
    for (id, state, live) in table {
        let s = status(&ctx, id).await;
        assert_eq!(s["state"], state, "{id}");
        assert_eq!(s["running"], live, "{id}");
        let started = s["started_at_ms"].as_u64().unwrap();
        assert!(before <= started && started <= after, "{id}: {started}");
        if live {
            assert!(s["finished_at_ms"].is_null(), "{id}");
        } else {
            let finished = s["finished_at_ms"].as_u64().unwrap();
            assert!(started <= finished && finished <= after, "{id}: {finished}");
        }
    }
    let s = status(&ctx, &exited).await;
    assert_eq!(s["output"], "red\nbar 2");
    assert_eq!(s["code"], 0);
    assert!(s["output_bytes"].as_u64().unwrap() > 0);
    assert!(raw(&ctx, &exited).contains('\u{1b}'));
    let s = status(&ctx, &failed).await;
    assert!(s["pid"].is_null());
    assert!(s["error"].as_str().unwrap().contains("No such file"), "{s}");

    call(&ctx, "shell", json!({"action": "kill", "id": running}))
        .await
        .unwrap();
}

#[tokio::test]
async fn cancel_terminates_then_kills_the_whole_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let polite = start(
        &ctx,
        json!({"command": "trap 'echo got-term; exit 0' TERM; echo ready; sleep 30 & wait"}),
    )
    .await;
    let stubborn = start(
        &ctx,
        json!({"command": "trap '' TERM; sleep 30 & echo \"pids $$ $!\"; wait"}),
    )
    .await;
    until("the polite job to be ready", || {
        raw(&ctx, &polite).contains("ready").then_some(())
    })
    .await;
    let (shell_pid, sleep_pid) =
        until("the stubborn job's pids", || pids_in(&raw(&ctx, &stubborn))).await;
    assert!(alive(shell_pid) && alive(sleep_pid));

    for id in [&polite, &stubborn] {
        let out = call(&ctx, "shell", json!({"action": "kill", "id": id}))
            .await
            .unwrap();
        assert_eq!(out, format!("cancel requested: {id}"));
    }
    for id in [&polite, &stubborn] {
        let err = call(&ctx, "shell", json!({"action": "wait", "id": id}))
            .await
            .unwrap_err();
        assert!(err.ends_with("[cancelled; process killed]"), "{err}");
    }
    assert!(
        raw(&ctx, &polite).contains("got-term"),
        "{}",
        raw(&ctx, &polite)
    );
    until("the stubborn group to die", || {
        (!alive(shell_pid) && !alive(sleep_pid)).then_some(())
    })
    .await;

    assert_eq!(
        ctx.jobs.cancel("test", &polite),
        Err("job is no longer running".into())
    );
    assert!(
        ctx.jobs
            .cancel("test", "shell-99")
            .unwrap_err()
            .contains("unknown shell job")
    );
    assert!(
        ctx.jobs
            .cancel("other", &polite)
            .unwrap_err()
            .contains("unknown shell job")
    );
}

#[tokio::test]
async fn jobs_are_listed_viewed_and_cancelled_per_owner() {
    let dir = tempfile::tempdir().unwrap();
    let base = ctx(&dir);
    let a = ctx_as(&base, "a");
    let b = ctx_as(&base, "b");
    call(&a, "shell", json!({"command": "true"})).await.unwrap();
    let a1 = start(&a, json!({"command": "sleep 30"})).await;
    let a2 = start(&a, json!({"command": "sleep 30"})).await;
    let b1 = start(&b, json!({"command": "sleep 30"})).await;

    for (ctx, expected) in [(&a, vec![&a1, &a2]), (&b, vec![&b1])] {
        let out = call(ctx, "shell", json!({"action": "list"})).await.unwrap();
        let listed: Vec<Value> = serde_json::from_str(&out).unwrap();
        let ids: Vec<&str> = listed.iter().map(|j| j["id"].as_str().unwrap()).collect();
        assert_eq!(ids, expected);
        assert!(listed.iter().all(|j| j["state"] == "running"));
    }
    for ctx in [&a, &b] {
        let other = if ctx.session_id == "a" { &b1 } else { &a1 };
        assert!(
            call(ctx, "shell", json!({"action": "status", "id": other}))
                .await
                .is_err()
        );
        assert!(
            call(ctx, "shell", json!({"action": "kill", "id": other}))
                .await
                .is_err()
        );
    }

    let own: Vec<_> = a
        .jobs
        .views("a")
        .into_iter()
        .map(|v| (v.id, v.running))
        .collect();
    assert_eq!(
        own,
        [
            ("shell-1".to_owned(), false),
            (a1.clone(), true),
            (a2.clone(), true)
        ]
    );
    assert_eq!(a.jobs.views("a")[0].ending, Some(String::new()));
    assert!(a.jobs.views("a")[1].ending.is_none());
    let all: Vec<_> = a
        .jobs
        .owned_views(None)
        .into_iter()
        .map(|(owner, v)| (owner, v.id))
        .collect();
    assert_eq!(
        all,
        [
            ("a".to_owned(), "shell-1".to_owned()),
            ("a".to_owned(), a1.clone()),
            ("a".to_owned(), a2.clone()),
            ("b".to_owned(), b1.clone())
        ]
    );
    let only_b: Vec<_> = a
        .jobs
        .owned_views(Some("b"))
        .into_iter()
        .map(|(owner, v)| (owner, v.id))
        .collect();
    assert_eq!(only_b, [("b".to_owned(), b1.clone())]);
    assert!(a.jobs.views("nobody").is_empty());

    a.jobs.cancel_owner("a");
    for id in [&a1, &a2] {
        let err = call(&a, "shell", json!({"action": "wait", "id": id}))
            .await
            .unwrap_err();
        assert!(err.ends_with("[cancelled; process killed]"), "{err}");
    }
    assert!(view_of(&b, &b1).running);

    a.jobs.cancel_all();
    let err = call(&b, "shell", json!({"action": "wait", "id": b1}))
        .await
        .unwrap_err();
    assert!(err.ends_with("[cancelled; process killed]"), "{err}");
}

#[tokio::test]
async fn written_data_reaches_a_jobs_stdin_until_it_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let id = start(&ctx, json!({"command": "cat", "stdin": "pipe"})).await;
    for word in ["hello", "world"] {
        let out = call(
            &ctx,
            "shell",
            json!({"action": "write", "id": id, "data": format!("{word}\n")}),
        )
        .await
        .unwrap();
        assert_eq!(out, format!("wrote to {id}"));
        until(word, || raw(&ctx, &id).contains(word).then_some(())).await;
    }
    let out = call(&ctx, "shell", json!({"action": "close_stdin", "id": id}))
        .await
        .unwrap();
    assert_eq!(out, format!("closed stdin: {id}"));
    let out = call(&ctx, "shell", json!({"action": "wait", "id": id}))
        .await
        .unwrap();
    assert_eq!(out, "hello\nworld\n[exit code: 0]");
    let err = call(
        &ctx,
        "shell",
        json!({"action": "write", "id": id, "data": "x"}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("no open stdin"), "{err}");

    let plain = start(&ctx, json!({"command": "sleep 30"})).await;
    let err = call(
        &ctx,
        "shell",
        json!({"action": "write", "id": plain, "data": "x"}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("no open stdin"), "{err}");
    call(&ctx, "shell", json!({"action": "kill", "id": plain}))
        .await
        .unwrap();

    let gone = start(&ctx, json!({"command": "true", "stdin": "pipe"})).await;
    call(&ctx, "shell", json!({"action": "wait", "id": gone}))
        .await
        .unwrap();
    for action in ["write", "close_stdin"] {
        let err = call(
            &ctx,
            "shell",
            json!({"action": action, "id": gone, "data": "x"}),
        )
        .await
        .unwrap_err();
        assert_eq!(err, "job is no longer running", "{action}");
    }

    let out = call(&ctx, "shell", json!({"command": "cat", "stdin": "text"}))
        .await
        .unwrap();
    assert_eq!(out, "text\n[exit code: 0]");
}

#[tokio::test]
async fn read_resumes_from_byte_offsets_on_char_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    call(&ctx, "shell", json!({"command": "printf 'héllo wörld'"}))
        .await
        .unwrap();
    let table = [
        (0, 0, "héllo wörld"),
        (1, 1, "éllo wörld"),
        (2, 3, "llo wörld"),
        (8, 8, "örld"),
        (9, 10, "rld"),
        (13, 13, ""),
        (999, 13, ""),
    ];
    for (from, start, text) in table {
        assert_eq!(
            ctx.jobs.read("test", "shell-1", from).unwrap(),
            (start, text.to_owned(), 13),
            "from {from}"
        );
    }
    assert!(ctx.jobs.read("other", "shell-1", 0).is_err());
    assert!(
        ctx.jobs
            .read("test", "shell-9", 0)
            .unwrap_err()
            .contains("unknown shell job")
    );
}

#[tokio::test]
async fn huge_output_keeps_exact_counts_and_a_bounded_replayable_tail() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&dir);
        let out = call(
            &ctx,
            "shell",
            json!({"command": "yes abcdefghi | head -c 6000000"}),
        )
        .await
        .unwrap();
        assert!(out.contains("bytes omitted"), "{}", out.len());
        assert!(out.ends_with("[exit code: 0]"));
        let v = view_of(&ctx, "shell-1");
        assert!(v.truncated);
        assert_eq!(v.output_bytes, 6_000_000);

        let (start, text, total) = ctx.jobs.read("test", "shell-1", 0).unwrap();
        assert_eq!(total, 6_000_000);
        assert_eq!(start + text.len() as u64, total);
        assert!(start > 0);
        assert!(text.len() >= 1 << 20 && text.len() <= (1 << 20) + (1 << 18));
        assert!(
            text.bytes()
                .enumerate()
                .all(|(i, b)| b"abcdefghi\n"[(start as usize + i) % 10] == b)
        );
        assert_eq!(
            ctx.jobs.read("test", "shell-1", start - 5).unwrap(),
            (start, text.clone(), total)
        );
        assert_eq!(
            ctx.jobs.read("test", "shell-1", total - 10).unwrap(),
            (total - 10, text[text.len() - 10..].to_owned(), total)
        );

        call(&ctx, "shell", json!({"command": "printf small"}))
            .await
            .unwrap();
        let v = view_of(&ctx, "shell-2");
        assert!(!v.truncated);
        assert_eq!(v.output_bytes, 5);
    })
    .await
    .expect("huge output stalled the job");
}

#[tokio::test]
async fn views_show_the_last_line_and_the_ending_of_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let thirty: Vec<String> = (11..=30).map(|n| n.to_string()).collect();
    let cases = [
        ("seq 1 30", "30".to_owned(), thirty.join("\n")),
        ("printf 'a\\n\\n  \\n'", "a".to_owned(), "a".to_owned()),
        (
            "printf a; yes é | head -n 150 | tr -d '\\n'",
            format!("a{}", "é".repeat(99)),
            format!("a{}", "é".repeat(150)),
        ),
        (
            "yes é | head -n 1500 | tr -d '\\n'; printf z",
            "é".repeat(100),
            format!("{}z", "é".repeat(999)),
        ),
    ];
    for (i, (command, tail, ending)) in cases.into_iter().enumerate() {
        call(&ctx, "shell", json!({"command": command}))
            .await
            .unwrap();
        let v = view_of(&ctx, &format!("shell-{}", i + 1));
        assert_eq!(v.tail, tail, "{command}");
        assert_eq!(v.ending, Some(ending), "{command}");
    }
}

#[tokio::test]
async fn process_updates_carry_increasing_versions_state_and_streamed_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = ctx(&dir);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(ProcessView, u64)>::new()));
    let sink = seen.clone();
    ctx.processes = Some(std::sync::Arc::new(move |view, version| {
        sink.lock().unwrap().push((view, version))
    }));
    let id = start(&ctx, json!({"command": "printf 'one\\ntwo\\n'"})).await;
    let events = until("the exit update", || {
        let seen = seen.lock().unwrap();
        seen.last()
            .filter(|(view, _)| view.state == ProcessState::Exited)
            .map(|_| seen.clone())
    })
    .await;

    let mut versions: Vec<u64> = events.iter().map(|(_, n)| *n).collect();
    versions.sort();
    assert_eq!(versions, (1..=versions.len() as u64).collect::<Vec<_>>());
    assert_eq!(ctx.jobs.version(), versions.len() as u64);

    let first = &events[0].0;
    assert!(first.running && first.state == ProcessState::Running);
    assert!(first.ending.is_none() && first.chunk.is_none() && first.terminal);
    assert!(events.iter().any(|(view, _)| view.pid.is_some()));
    let last = &events.last().unwrap().0;
    assert!(!last.running && last.state == ProcessState::Exited);
    assert_eq!(last.code, Some(0));
    assert_eq!(last.tail, "two");
    assert_eq!(last.ending.as_deref(), Some("one\ntwo"));
    assert_eq!(last.output_bytes, 10);
    assert!(last.finished_at_ms.is_some());

    let mut at = 0;
    let mut joined = String::new();
    for (view, _) in &events {
        if let Some((offset, text)) = &view.chunk {
            assert_eq!(*offset, at);
            at += text.len() as u64;
            joined.push_str(text);
        }
    }
    assert_eq!(joined, "one\r\ntwo\r\n");
    assert_eq!(joined, raw(&ctx, &id));
}

#[tokio::test]
async fn only_the_newest_finished_jobs_are_kept_and_running_ones_never_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let running = start(&ctx, json!({"command": "sleep 30"})).await;
    for _ in 0..70 {
        call(&ctx, "shell", json!({"command": "true"}))
            .await
            .unwrap();
    }
    let mut kept: Vec<u64> = ctx
        .jobs
        .views("test")
        .into_iter()
        .map(|v| v.id.trim_start_matches("shell-").parse().unwrap())
        .collect();
    kept.sort();
    let mut expected = vec![1];
    expected.extend(8..=71);
    assert_eq!(kept, expected);
    assert!(view_of(&ctx, &running).running);
    ctx.jobs.cancel_all();
}

#[tokio::test]
async fn a_job_killed_by_a_signal_reports_the_signal() {
    let dir = tempfile::tempdir().unwrap();
    let out = call(&ctx(&dir), "shell", json!({"command": "kill -KILL $$"}))
        .await
        .unwrap();
    assert_eq!(out, "(no output)\n[killed by signal 9]");
}

#[test]
fn the_cleaner_ends_osc_at_string_terminators_and_drops_control_characters() {
    let table = [
        ("a\u{1b}]0;title\u{1b}\\b", "ab"),
        ("a\u{1b}]0;title\u{7}b", "ab"),
        ("a\u{7}b\u{0}c\u{7f}d\n", "abcd\n"),
        ("a\tb\n", "a\tb\n"),
    ];
    for (input, expected) in table {
        let mut out = String::new();
        shell::Cleaner::default().apply(input, &mut out);
        assert_eq!(out, expected, "{input:?}");
    }
}

#[tokio::test]
async fn resizing_a_terminal_job_changes_its_window_and_signals_its_group() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(&dir);
    let id = start(
        &ctx,
        json!({"command": "( trap 'echo winch $(stty size <&2)' WINCH; echo ready; while :; do sleep 30 & wait $!; done ) & wait"}),
    )
    .await;
    until("the job to be ready", || {
        raw(&ctx, &id).contains("ready").then_some(())
    })
    .await;
    ctx.jobs.resize("test", &id, 100, 40).unwrap();
    until("the resize to reach the job", || {
        raw(&ctx, &id).contains("winch 40 100").then_some(())
    })
    .await;
    assert!(ctx.jobs.resize("test", "shell-99", 10, 10).is_err());
    assert!(ctx.jobs.resize("other", &id, 10, 10).is_err());

    call(&ctx, "shell", json!({"action": "kill", "id": id}))
        .await
        .unwrap();
    call(&ctx, "shell", json!({"action": "wait", "id": id}))
        .await
        .unwrap_err();
    let err = ctx.jobs.resize("test", &id, 10, 10).unwrap_err();
    assert!(err.contains("no terminal"), "{err}");
}

#[tokio::test]
async fn kill_all_jobs_kills_every_live_job() {
    if std::env::var_os("BONE_KILL_ALL_WORKER").is_some() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(&dir);
        let id = start(
            &ctx,
            json!({"command": "trap '' TERM; sleep 30 & echo \"pids $$ $!\"; wait"}),
        )
        .await;
        let (shell_pid, sleep_pid) = until("the job's pids", || pids_in(&raw(&ctx, &id))).await;
        call(&ctx, "shell", json!({"command": "true"}))
            .await
            .unwrap();
        assert!(alive(shell_pid) && alive(sleep_pid));
        shell::kill_all_jobs();
        until("the job to die", || {
            (!alive(shell_pid) && !alive(sleep_pid)).then_some(())
        })
        .await;
        return;
    }
    let name = format!(
        "{}::kill_all_jobs_kills_every_live_job",
        module_path!().trim_start_matches("bone_core::")
    );
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture", "--test-threads=1"])
        .env("BONE_KILL_ALL_WORKER", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

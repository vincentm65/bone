use std::time::Duration;

use super::*;

fn write(dir: &Path, core_lua: &str) {
    std::fs::write(dir.join("core.lua"), core_lua).unwrap();
}

fn no_env(_: &str) -> Option<String> {
    None
}

const PROVIDER: &str = r#"bone.config.providers.x = { base_url = "http://x/v1", model = "m" }"#;

#[test]
fn config_and_env_overrides() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        r#"
        bone.config.providers.a = { base_url = "http://a/v1", model = "ma" }
        bone.config.providers.b = { base_url = "http://b/v1", model = "mb", api_key = "kb", stream_usage = false, replay_reasoning = true }
        bone.config.provider = "b"
        bone.config.data_dir = "~/somewhere"
        "#,
    );
    let lua = setup(
        dir.path(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
    )
    .unwrap();
    let ex = extract(&lua).unwrap();
    let c = resolve(dir.path(), &ex, &no_env).unwrap();
    assert_eq!(ex.providers["a"].replay_reasoning, None);
    assert_eq!(c.provider.replay_reasoning, Some(true));
    assert_eq!(
        (c.provider.model.as_str(), c.provider.api_key.as_deref()),
        ("mb", Some("kb"))
    );
    assert!(!c.provider.stream_usage);
    assert!(c.data_dir.ends_with("somewhere") && !c.data_dir.starts_with("~"));
    assert!(c.system_prompt.is_none() && ex.system_prompt_fn);

    let env = |k: &str| match k {
        "BONE_MODEL" => Some("override".into()),
        "BONE_DATA_DIR" => Some("/d".into()),
        _ => None,
    };
    let c = resolve(dir.path(), &ex, &env).unwrap();
    assert_eq!(c.provider.replay_reasoning, Some(true));
    assert_eq!(
        (c.provider.base_url.as_str(), c.provider.model.as_str()),
        ("http://b/v1", "override")
    );
    assert_eq!(c.data_dir, PathBuf::from("/d"));

    let env = |k: &str| (k == "BONE_BASE_URL").then(|| "http://env/v1".to_string());
    let c = resolve(dir.path(), &ex, &env).unwrap();
    assert_eq!(c.provider.replay_reasoning, None);
    assert_eq!(
        (c.provider.base_url.as_str(), c.provider.model.as_str()),
        ("http://env/v1", "mb")
    );
}

#[test]
fn tool_get_and_mcp_configured_work_at_load_and_after() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        r#"
        bone.config.providers.x = { base_url = "http://x/v1", model = "m" }
        bone.config.provider = "x"
        local before = bone.mcp.configured()
        bone.mcp.add("docs", { url = "https://example.com/mcp" })
        bone.config.data_dir = "/" .. (before and "yes" or "no") .. (bone.mcp.configured() and "yes" or "no")
        "#,
    );
    let lua = setup(
        dir.path(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
    )
    .unwrap();
    let ex = extract(&lua).unwrap();
    let c = resolve(dir.path(), &ex, &no_env).unwrap();
    assert_eq!(c.data_dir, PathBuf::from("/noyes"));
    lua.load(
        r#"
        local spec = { name = "probe", description = "d", parameters = { type = "object" }, run = function() return "ok" end }
        bone.tool.register(spec)
        assert(bone.tool.get("probe") == spec)
        assert(bone.tool.get("missing") == nil)
        bone.mcp.remove("docs")
        assert(not bone.mcp.configured())
        bone.mcp.add("docs", { url = "https://example.com/mcp" })
        assert(bone.mcp.configured())
        bone.mcp.remove("docs")
        assert(not bone.mcp.configured())
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn missing_or_bad_config_is_explained() {
    let dir = tempfile::tempdir().unwrap();
    let ex = extract(
        &setup(
            dir.path(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let none = resolve(dir.path(), &ex, &no_env).unwrap();
    assert!(crate::provider::unconfigured(&none.provider));
    let env = |k: &str| match k {
        "BONE_BASE_URL" => Some("http://x".into()),
        "BONE_MODEL" => Some("m".into()),
        _ => None,
    };
    assert_eq!(resolve(dir.path(), &ex, &env).unwrap().data_dir, dir.path());

    write(dir.path(), r#"bone.config.provider = "nope""#);
    let ex = extract(
        &setup(
            dir.path(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        resolve(dir.path(), &ex, &no_env)
            .unwrap_err()
            .contains("no such entry")
    );

    write(dir.path(), "this is not lua");
    assert!(load(dir.path()).err().unwrap().contains("core.lua"));
}

#[tokio::test]
async fn hooks_tools_and_system_prompt() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &format!(
            r#"
            {PROVIDER}
            bone.config.system_prompt = function(ctx) return "prompt for " .. ctx.cwd end
            bone.tool.register {{
              name = "shout",
              description = "Upper-case text",
              parameters = {{ type = "object", properties = {{ text = {{ type = "string" }} }} }},
              run = function(args, ctx)
                if args.text == "" then return nil, "nothing to shout" end
                if args.text == "table" then return {{ a = 1 }} end
                if args.text == "boom" then error("exploded") end
                print("shouting", args.text)
                return args.text:upper() .. " in " .. ctx.cwd .. " " .. bone.system("echo hi").stdout
              end,
            }}
            bone.hook("tool_call", function(ev)
              if ev.name == "shell" and ev.arguments.command:match("rm %-rf") then return {{ deny = "no rm -rf" }} end
              if ev.name == "read_file" then return {{ arguments = {{ path = "x" .. ev.arguments.path }} }} end
            end)
            bone.hook("tool_call", function(ev)
              if ev.name == "read_file" and ev.arguments.path ~= "xa" then error("saw old args") end
              if ev.name == "explode" then error("hook bug") end
            end)
            bone.hook("tool_result", function(ev)
              if ev.is_error then return {{ output = "[hidden] " .. ev.output, is_error = false }} end
            end)
            -- A custom hook point, run from Lua.
            bone.hook("greet", function(ev) return {{ text = "hello " .. ev.name }} end)
            bone.tool.register {{
              name = "greet",
              run = function(args) local ev = bone.run_hooks("greet", {{ name = args.name }}); return ev.text end,
            }}
            "#
        ),
    );
    let loaded = load(dir.path()).unwrap();
    let s = loaded.scripting.clone();
    assert!(s.has_hook("tool_call") && s.has_hook("tool_result") && s.has_system_prompt_fn());
    assert_eq!(
        s.system_prompt("/w", "s", None).await.unwrap(),
        "prompt for /w"
    );

    let tool = |name: &str| {
        LuaTool::new(
            loaded
                .tools
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .clone(),
            s.clone(),
            false,
        )
    };
    let ctx = ToolContext {
        cwd: "/w".into(),
        call_id: String::new(),
        session_id: "s".into(),
        cancel: Default::default(),
        jobs: Default::default(),
        output: None,
        processes: None,
    };
    let shout = tool("shout");
    assert_eq!(
        shout
            .call(json!({"text": "hey"}), &ctx)
            .await
            .unwrap()
            .replace('\r', ""),
        "HEY in /w hi\n"
    );
    assert_eq!(
        shout.call(json!({"text": ""}), &ctx).await.unwrap_err(),
        "nothing to shout"
    );
    assert_eq!(
        shout.call(json!({"text": "table"}), &ctx).await.unwrap(),
        "{\n  \"a\": 1\n}"
    );
    assert!(
        shout
            .call(json!({"text": "boom"}), &ctx)
            .await
            .unwrap_err()
            .contains("exploded")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("core.log")).unwrap(),
        "shouting\they\n"
    );
    assert_eq!(
        tool("greet")
            .call(json!({"name": "bo"}), &ctx)
            .await
            .unwrap(),
        "hello bo"
    );

    let ev = |name: &str, args: Json| json!({ "id": "c", "name": name, "arguments": args, "session_id": "s" });
    let out = s
        .hooks("tool_call", ev("shell", json!({"command": "rm -rf /"})))
        .await;
    assert_eq!(out.deny.as_deref(), Some("no rm -rf"));
    let out = s
        .hooks("tool_call", ev("read_file", json!({"path": "a"})))
        .await;
    assert_eq!(
        (out.deny, out.event["arguments"].clone()),
        (None, json!({"path": "xa"}))
    );
    let out = s.hooks("tool_call", ev("explode", json!({}))).await;
    assert!(out.deny.unwrap().contains("hook bug"));
    let out = s
        .hooks("tool_result", json!({"output": "bad", "is_error": true}))
        .await;
    assert_eq!(
        (
            out.event["output"].as_str(),
            out.event["is_error"].as_bool()
        ),
        (Some("[hidden] bad"), Some(false))
    );
    let out = s.hooks("nothing", json!({"x": 1})).await;
    assert_eq!((out.deny, out.event), (None, json!({"x": 1})));
}

fn lua_tool(loaded: &Loaded, name: &str) -> std::sync::Arc<LuaTool> {
    let spec = loaded
        .tools
        .iter()
        .find(|t| t.name == name)
        .unwrap()
        .clone();
    std::sync::Arc::new(LuaTool::new(spec, loaded.scripting.clone(), false))
}

fn ctx(session: &str) -> ToolContext {
    ToolContext {
        call_id: String::new(),
        cwd: "/".into(),
        session_id: session.into(),
        cancel: Default::default(),
        jobs: Default::default(),
        output: None,
        processes: None,
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn system_sleep_and_http_wait_without_blocking() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/x", listener.local_addr().unwrap());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let n = sock.read(&mut buf).await.unwrap();
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        let body = if req.contains("x-test: yes") {
            "hello"
        } else {
            "no header"
        };
        let resp = format!(
            "HTTP/1.1 201 Created\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &format!(
            r#"
            {PROVIDER}
            -- Blocking fallback while core.lua loads.
            assert(bone.system("echo loading").stdout == "loading\n")
            bone.tool.register {{ name = "slow", run = function(args)
              bone.sleep(100)
              local mark = args.mark and ("touch " .. args.mark .. "; ") or ""
              local r = bone.system(mark .. "sleep 0.3; printf %s " .. args.tag)
              if r == nil then return "cancelled" end
              return r.stdout .. " " .. r.code
            end }}
            bone.tool.register {{ name = "fetch", run = function(args)
              local r = bone.http({{ url = args.url, headers = {{ ["x-test"] = "yes" }} }})
              return r.status .. " " .. r.body
            end }}
            bone.tool.register {{ name = "stdin", run = function()
              local r = bone.system("tr a-z A-Z", {{ stdin = "abc" }})
              local t = bone.system("sleep 5", {{ timeout = 50 }})
              return r.stdout .. " " .. tostring(t.timed_out)
            end }}
            bone.tool.register {{ name = "bad", run = function()
              return bone.http({{ url = "http://127.0.0.1:1/" }})
            end }}
            "#
        ),
    );
    let loaded = load(dir.path()).unwrap();
    let slow = lua_tool(&loaded, "slow");

    let started = std::time::Instant::now();
    let (c1, c2) = (ctx("s1"), ctx("s2"));
    let (a, b) = tokio::join!(
        slow.call(json!({"tag": "a"}), &c1),
        slow.call(json!({"tag": "b"}), &c2)
    );
    assert_eq!((a.unwrap(), b.unwrap()), ("a 0".into(), "b 0".into()));
    assert!(
        started.elapsed() < Duration::from_millis(700),
        "{:?}",
        started.elapsed()
    );

    let fetch = lua_tool(&loaded, "fetch");
    assert_eq!(
        fetch.call(json!({"url": url}), &ctx("s")).await.unwrap(),
        "201 hello"
    );
    let stdin = lua_tool(&loaded, "stdin");
    assert_eq!(stdin.call(json!({}), &ctx("s")).await.unwrap(), "ABC true");
    let bad = lua_tool(&loaded, "bad");
    assert!(
        bad.call(json!({}), &ctx("s"))
            .await
            .unwrap_err()
            .contains("127.0.0.1:1")
    );

    let s = loaded.scripting.clone();
    let mark = dir.path().join("running");
    let cancelled = tokio::spawn({
        let slow = slow.clone();
        let args = json!({"tag": "c", "mark": mark});
        async move { slow.call(args, &ctx("s3")).await }
    });
    let other = tokio::spawn({
        let slow = slow.clone();
        async move { slow.call(json!({"tag": "d"}), &ctx("s4")).await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while !mark.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the command started");
    let started = std::time::Instant::now();
    s.cancel_session("s3");
    assert_eq!(cancelled.await.unwrap().unwrap(), "cancelled");
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(other.await.unwrap().unwrap(), "d 0");
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_text_keeps_characters_split_between_chunks() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let _ = sock.read(&mut [0u8; 4096]).await;
        let reply = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n1\r\n\xc3\r\n1\r\n\xa9\r\n0\r\n\r\n";
        sock.write_all(reply).await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let body = format!(r#"function() return bone.http_stream({{ url = "{url}" }}):text() end"#);
    write(
        dir.path(),
        &format!("{PROVIDER}\nbone.tool.register {{ name = 'body', run = {body} }}"),
    );
    let tool = lua_tool(&load(dir.path()).unwrap(), "body");
    assert_eq!(tool.call(json!({}), &ctx("s")).await.unwrap(), "é");
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_provider_streams_and_calls_tools() {
    use crate::Core;
    use bone_proto::methods::*;
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        r#"
        local requests = 0
        bone.provider.register("fixture", { complete = function(req, emit)
          requests = requests + 1
          assert(req.session_id and req.messages and req.tools)
          if requests == 1 then
            emit({ reasoning = "stamp it" })
            return { reasoning = "stamp it", tool_calls = {
              { id = "tu_1", name = "stamp", arguments = { word = "hi" } }
            }, usage = { input_tokens = 12, output_tokens = 7 } }
          end
          assert(req.messages[#req.messages].content == "HI")
          emit({ text = "Stamped HI." })
          return { content = "Stamped HI." }
        end })
        bone.config.providers.x = { type = "fixture", model = "m" }
        bone.tool.register { name = "stamp", run = function(a) return a.word:upper() end }
    "#,
    );
    let core = Core::from_loaded(load(dir.path()).unwrap());
    let mut events = core.subscribe();
    let info = core
        .handle(SessionCreate::METHOD, Some(json!({ "cwd": dir.path() })))
        .await
        .unwrap();
    let sid = info["session_id"].clone();
    core.handle(
        TurnStart::METHOD,
        Some(json!({ "session_id": sid, "text": "stamp hi" })),
    )
    .await
    .unwrap();
    let mut deltas = String::new();
    loop {
        let e = next_core_event(&mut events).await;
        if e.method == MessageDelta::METHOD {
            deltas.push_str(e.params["text"].as_str().unwrap());
        }
        if e.method == TurnFinished::METHOD {
            assert_eq!(e.params["outcome"]["status"], "completed", "{}", e.params);
            break;
        }
    }
    assert_eq!(deltas, "stamp itStamped HI.");
    let msgs = core
        .handle(SessionMessages::METHOD, Some(json!({ "session_id": sid })))
        .await
        .unwrap();
    let msgs = msgs["messages"].as_array().unwrap();
    assert_eq!(msgs[1]["tool_calls"][0]["arguments"], r#"{"word":"hi"}"#);
    assert_eq!(msgs[1]["reasoning"], "stamp it");
    assert_eq!(msgs[2]["content"], "HI");
    assert_eq!(msgs[3]["content"], "Stamped HI.");
}

#[test]
fn unknown_lua_provider_type_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        r#"bone.config.providers.x = { type = "nope", model = "m" }"#,
    );
    let e = load(dir.path()).err().unwrap();
    assert!(e.contains("no Lua provider of type \"nope\""), "{e}");
}

async fn next_core_event(
    events: &mut tokio::sync::broadcast::Receiver<crate::Event>,
) -> crate::Event {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("event")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_stops_a_lua_provider_mid_stream() {
    use crate::Core;
    use bone_proto::methods::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 8192];
        let _ = sock.read(&mut buf).await;
        sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: one\n\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &format!(
            r#"
            bone.provider.register("hang", {{ complete = function(req, emit)
              local s = bone.http_stream({{ url = "{url}" }})
              for data in s:events() do emit({{ text = data }}) end
              return {{ content = "never" }}
            end }})
            bone.config.providers.h = {{ type = "hang", model = "m" }}
            "#
        ),
    );
    let core = Core::from_loaded(load(dir.path()).unwrap());
    let mut events = core.subscribe();
    let info = core
        .handle(SessionCreate::METHOD, Some(json!({ "cwd": "/" })))
        .await
        .unwrap();
    let sid = info["session_id"].clone();
    core.handle(
        TurnStart::METHOD,
        Some(json!({ "session_id": sid, "text": "go" })),
    )
    .await
    .unwrap();
    loop {
        let e = next_core_event(&mut events).await;
        if e.method == MessageDelta::METHOD {
            assert_eq!(e.params["text"], "one");
            break;
        }
    }
    let started = std::time::Instant::now();
    core.handle(TurnCancel::METHOD, Some(json!({ "session_id": sid })))
        .await
        .unwrap();
    loop {
        let e = next_core_event(&mut events).await;
        if e.method == TurnFinished::METHOD {
            assert_eq!(e.params["outcome"]["status"], "cancelled");
            break;
        }
    }
    assert!(started.elapsed() < Duration::from_secs(2));
    let s = core.inner.runtime().scripting.clone().unwrap();
    let out = tokio::time::timeout(Duration::from_secs(2), s.hooks("x", json!({})))
        .await
        .expect("Lua thread free");
    assert_eq!(out.deny, None);
}

async fn fake_openai(bodies: Vec<String>) -> (String, Arc<std::sync::Mutex<Vec<(String, Json)>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen: Arc<std::sync::Mutex<Vec<(String, Json)>>> = Default::default();
    let seen2 = seen.clone();
    tokio::spawn(async move {
        for body in bodies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                    assert!(head.starts_with("post /v1/chat/completions"), "{head}");
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map(|v| v.trim().parse().unwrap())
                        .unwrap_or(0);
                    while buf.len() < i + 4 + len {
                        let n = sock.read(&mut chunk).await.unwrap();
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let auth = head
                        .lines()
                        .find_map(|l| l.strip_prefix("authorization:"))
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    seen2.lock().unwrap().push((
                        auth,
                        serde_json::from_slice(&buf[i + 4..i + 4 + len]).unwrap(),
                    ));
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            sock.shutdown().await.unwrap();
        }
    });
    (url, seen)
}

fn openai_sse(chunks: &[Json]) -> String {
    let mut s: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    s.push_str("data: [DONE]\n\n");
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn request_error_hooks_can_fall_back_to_another_provider() {
    use crate::Core;
    use bone_proto::methods::*;
    let delta = |d: Json| json!({ "choices": [{ "index": 0, "delta": d }] });
    let (url, seen) = fake_openai(vec![openai_sse(&[delta(
        json!({ "content": "from backup" }),
    )])])
    .await;
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &format!(
            r#"
            -- Nothing listens here, so every call to main fails at once.
            bone.config.providers.main = {{ base_url = "http://127.0.0.1:9/v1", model = "big" }}
            bone.config.providers.backup = {{ base_url = "{url}", model = "spare" }}
            bone.config.provider = "main"
            bone.hook("request_error", function(ev)
              if ev.attempt == 1 then return {{ retry = 1, provider = "backup" }} end
            end)
            "#
        ),
    );
    let core = Core::from_loaded(load(dir.path()).unwrap());
    let mut events = core.subscribe();
    let work = tempfile::tempdir().unwrap();
    let info = core
        .handle(SessionCreate::METHOD, Some(json!({ "cwd": work.path() })))
        .await
        .unwrap();
    core.handle(
        TurnStart::METHOD,
        Some(json!({ "session_id": info["session_id"], "text": "hi" })),
    )
    .await
    .unwrap();
    let outcome = loop {
        let e = tokio::time::timeout(Duration::from_secs(20), events.recv())
            .await
            .expect("event")
            .unwrap();
        if e.method == TurnFinished::METHOD {
            break e.params["outcome"].clone();
        }
    };
    assert_eq!(outcome["status"], "completed", "{outcome}");
    assert_eq!(seen.lock().unwrap()[0].1["model"], "spare");
}

const SHOW: &str = r#"
    bone.tool.register { name = "show", display = { summary = "showed" }, run = function(args)
      if args.mode == "err" then return nil, "long model error", { display = "short error" } end
      return "full text", nil, { display = "short" }
    end }
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_display_table_as_third_value_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &format!("{PROVIDER}\n{SHOW}"));
    let loaded = crate::scripting::load_with(dir.path(), &no_env).unwrap();
    let tool = lua_tool(&loaded, "show");
    let r = tool
        .call_with_images(json!({}), &ctx("s"))
        .await
        .ok()
        .unwrap();
    assert_eq!((r.output.as_str(), r.images.len()), ("full text", 0));
    let e = tool
        .call_with_images(json!({ "mode": "err" }), &ctx("s"))
        .await
        .err()
        .unwrap();
    assert_eq!(e, "long model error");
}

async fn timer_counts(loaded: &Loaded) -> Json {
    let out = (lua_tool(loaded, "counts").call(json!({}), &ctx("s")).await).unwrap();
    serde_json::from_str(&out).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn timers_fire_wait_skip_overlaps_and_stop_at_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &format!(
            r#"
            {PROVIDER}
            n = {{ after = 0, every = 0, stopped = 0, slow = 0, busy = 0, most = 0, bad = 0, past = 0, late = 0 }}
            bone.timer.after(0, function() bone.sleep(10); n.after = n.after + 1 end)
            bone.timer.every(100, function(h)
              n.every = n.every + 1
              if n.every == 3 then h:stop() end
            end)
            bone.timer.every(100, function() n.stopped = n.stopped + 1 end):stop()
            bone.timer.every(100, function()
              n.busy = n.busy + 1
              n.most = math.max(n.most, n.busy)
              bone.sleep(350)
              n.busy = n.busy - 1
              n.slow = n.slow + 1
            end)
            bone.timer.every(100, function() n.bad = n.bad + 1; error("tick failed") end)
            bone.timer.at(os.time() - 5, function() n.past = n.past + 1 end)
            local daily = bone.timer.at("23:59", function() end)
            assert(not pcall(bone.timer.at, "24:00", function() end))
            assert(not pcall(bone.timer.every, 10, function() end))
            bone.tool.register {{ name = "counts", run = function()
              daily:stop()
              return n
            end }}
            bone.tool.register {{ name = "arm", run = function()
              bone.timer.after(0, function() n.late = 1 end)
              return "armed"
            end }}
            "#
        ),
    );
    let loaded = load(dir.path()).unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let n = timer_counts(&loaded).await;
    let count = |k: &str| n[k].as_u64();
    assert_eq!(
        (count("after"), count("every"), count("past"), count("bad")),
        (Some(0), Some(0), Some(0), Some(0)),
        "{n}"
    );
    loaded.scripting.start_timers();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let n = loop {
        let n = timer_counts(&loaded).await;
        let at_least = |k: &str, min: u64| n[k].as_u64().is_some_and(|v| v >= min);
        if at_least("every", 3) && at_least("slow", 1) && at_least("bad", 3) {
            break n;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the timers did not run: {n}"
        );
        tick.tick().await;
    };
    let once = |k: &str| n[k].as_u64();
    assert_eq!(
        (once("after"), once("every"), once("stopped"), once("past")),
        (Some(1), Some(3), Some(0), Some(1)),
        "{n}"
    );
    assert_eq!(n["most"], 1, "runs of one timer overlapped: {n}");
    assert!(n["slow"].as_u64().unwrap() >= 1, "{n}");
    assert!(
        n["bad"].as_u64().unwrap() >= 3,
        "an error stopped the timer: {n}"
    );
    let log = std::fs::read_to_string(dir.path().join("core.log")).unwrap();
    assert!(
        log.contains("bone.timer: ") && log.contains("tick failed"),
        "{log}"
    );

    assert!(
        loaded
            .scripting
            .shutdown(Duration::from_secs(1))
            .await
            .is_empty()
    );
    let before = timer_counts(&loaded).await;
    (lua_tool(&loaded, "arm").call(json!({}), &ctx("s")).await).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let after = timer_counts(&loaded).await;
    assert_eq!(
        (&after["bad"], &after["late"]),
        (&before["bad"], &json!(0)),
        "{after}"
    );
}

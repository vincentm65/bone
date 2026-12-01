use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bone_proto::methods::*;
use bone_proto::types::*;
use bone_proto::{Method, Notification, RpcError};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::config::{CoreConfig, ProviderConfig};
use crate::provider::{Completion, CompletionRequest, Delta, DeltaSink, Provider, ProviderError};
use crate::tools::Registry;
use crate::{Core, Event};

enum Step {
    Reply(Completion),
    Gate(Arc<tokio::sync::Notify>, Completion),
    Hang(String),
    Fail(String),
}

#[derive(Default)]
struct Scripted {
    steps: Mutex<VecDeque<Step>>,
    seen: Mutex<Vec<Vec<ChatMessage>>>,
    tools: Mutex<Vec<Vec<String>>>,
    systems: Mutex<Vec<String>>,
}

impl Provider for Scripted {
    fn complete<'a>(
        &'a self,
        req: CompletionRequest<'a>,
        on_delta: DeltaSink<'a>,
    ) -> BoxFuture<'a, Result<Completion, ProviderError>> {
        self.seen.lock().unwrap().push(req.messages[1..].to_vec());
        if let ChatMessage::System { content } = &req.messages[0] {
            self.systems.lock().unwrap().push(content.clone());
        }
        self.tools
            .lock()
            .unwrap()
            .push(req.tools.iter().map(|t| t.name.clone()).collect());
        let step = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .expect("unscripted request");
        Box::pin(async move {
            match step {
                Step::Reply(c) => {
                    if !c.content.is_empty() {
                        on_delta(Delta::Text(c.content.clone()));
                    }
                    Ok(c)
                }
                Step::Gate(gate, c) => {
                    gate.notified().await;
                    if !c.content.is_empty() {
                        on_delta(Delta::Text(c.content.clone()));
                    }
                    Ok(c)
                }
                Step::Hang(text) => {
                    on_delta(Delta::Text(text));
                    std::future::pending().await
                }
                Step::Fail(msg) => Err(ProviderError(msg)),
            }
        })
    }
}

fn text(s: &str) -> Step {
    Step::Reply(Completion {
        content: s.into(),
        ..Default::default()
    })
}

fn gated(s: &str) -> (Arc<tokio::sync::Notify>, Step) {
    let gate = Arc::new(tokio::sync::Notify::new());
    let step = Step::Gate(
        gate.clone(),
        Completion {
            content: s.into(),
            ..Default::default()
        },
    );
    (gate, step)
}

struct FileGate(tempfile::TempDir);

impl FileGate {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn lua_wait(&self) -> String {
        format!(
            "for _ = 1, 1000 do local f = io.open([[{}]]) if f then f:close() break end bone.sleep(10) end",
            self.0.path().join("open").display()
        )
    }

    fn open(&self) {
        std::fs::write(self.0.path().join("open"), "").unwrap();
    }
}

fn calls(calls: &[(&str, &str, Value)]) -> Step {
    Step::Reply(Completion {
        tool_calls: calls
            .iter()
            .map(|(id, name, args)| ToolCall {
                id: (*id).into(),
                name: (*name).into(),
                arguments: args
                    .as_str()
                    .map_or_else(|| args.to_string(), str::to_owned),
            })
            .collect(),
        ..Default::default()
    })
}

struct Harness {
    core: Core,
    provider: Arc<Scripted>,
    events: broadcast::Receiver<Event>,
    session_id: String,
    work: tempfile::TempDir,
    _data: tempfile::TempDir,
}

impl Harness {
    async fn new(steps: Vec<Step>) -> Self {
        let data = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            provider: ProviderConfig {
                base_url: "http://unused".into(),
                model: "m".into(),
                ..Default::default()
            },
            system_prompt: None,
            data_dir: data.path().to_owned(),
            parallel_tools: true,
            compact: Default::default(),
        };
        let provider = Arc::new(Scripted {
            steps: Mutex::new(steps.into()),
            ..Default::default()
        });
        let core = Core::with_parts(config, provider.clone(), Registry::builtin());
        Self::finish(core, provider, work, data).await
    }

    async fn with_lua(core_lua: &str, steps: Vec<Step>) -> Self {
        Self::with_lua_data(core_lua, steps).await.0
    }

    async fn with_lua_data(core_lua: &str, steps: Vec<Step>) -> (Self, PathBuf) {
        let data = tempfile::tempdir().unwrap();
        let config_dir = data.path().to_path_buf();
        let work = tempfile::tempdir().unwrap();
        let lua = format!(
            "bone.config.providers.x = {{ base_url = \"http://unused\", model = \"m\" }}
{core_lua}"
        );
        std::fs::write(data.path().join("core.lua"), lua).unwrap();
        let loaded = crate::scripting::load_with(data.path(), &|_| None).unwrap();
        let provider = Arc::new(Scripted {
            steps: Mutex::new(steps.into()),
            ..Default::default()
        });
        let core = Core::with_lua(loaded, provider.clone());
        (Self::finish(core, provider, work, data).await, config_dir)
    }

    async fn finish(
        core: Core,
        provider: Arc<Scripted>,
        work: tempfile::TempDir,
        data: tempfile::TempDir,
    ) -> Self {
        let events = core.subscribe();
        let mut h = Harness {
            core,
            provider,
            events,
            session_id: String::new(),
            work,
            _data: data,
        };
        let info: SessionInfo = h
            .call::<SessionCreate>(SessionCreateParams {
                cwd: Some(h.work.path().to_string_lossy().into()),
                ..Default::default()
            })
            .await
            .unwrap();
        h.session_id = info.session_id;
        h
    }

    async fn call<M: Method>(&self, params: M::Params) -> Result<M::Result, RpcError> {
        let v = self
            .core
            .handle(M::METHOD, Some(serde_json::to_value(params).unwrap()))
            .await?;
        Ok(serde_json::from_value(v).unwrap())
    }

    async fn start(&self, text: &str) -> TurnId {
        self.call::<TurnStart>(TurnStartParams {
            session_id: self.session_id.clone(),
            text: text.into(),
            images: Vec::new(),
        })
        .await
        .unwrap()
        .turn_id
    }

    async fn next(&mut self) -> Event {
        tokio::time::timeout(Duration::from_secs(5), self.events.recv())
            .await
            .expect("event")
            .unwrap()
    }

    async fn until<N: Notification>(&mut self) -> N::Params {
        loop {
            let e = self.next().await;
            if e.method == N::METHOD {
                return serde_json::from_value(e.params).unwrap();
            }
        }
    }

    async fn child_created(&mut self) -> SessionInfo {
        loop {
            let info = self.until::<SessionCreated>().await;
            if info.owner.is_some() {
                return info;
            }
        }
    }
    async fn transcript(&self) -> Vec<ChatMessage> {
        self.call::<SessionMessages>(SessionMessagesParams {
            session_id: self.session_id.clone(),
            tail: None,
        })
        .await
        .unwrap()
        .messages
    }

    async fn cancel(&self) {
        self.call::<TurnCancel>(SessionRef {
            session_id: self.session_id.clone(),
        })
        .await
        .unwrap();
    }

    async fn requests_reach(&self, n: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while self.provider.seen.lock().unwrap().len() < n {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("model requests");
    }
}

impl Event {
    fn parse_as<N: Notification>(&self) -> Option<serde_json::Result<N::Params>> {
        (self.method == N::METHOD).then(|| serde_json::from_value(self.params.clone()))
    }
}

fn tool_result(m: &ChatMessage) -> (&str, bool) {
    match m {
        ChatMessage::Tool {
            content, is_error, ..
        } => (content, *is_error),
        other => panic!("expected tool message, got {other:?}"),
    }
}

#[tokio::test]
async fn runs_tools_until_the_model_answers() {
    let mut h = Harness::new(vec![
        calls(&[
            (
                "c1",
                "write_file",
                json!({"path": "a.txt", "content": "hi"}),
            ),
            ("c2", "nope", json!({})),
        ]),
        calls(&[("c3", "read_file", Value::String("{broken".into()))]),
        text("all done"),
    ])
    .await;
    let turn_id = h.start("make a.txt").await;

    let started = h.until::<ToolStarted>().await;
    assert_eq!(
        (started.turn_id, started.call.name.as_str()),
        (turn_id, "write_file")
    );
    let finished = h.until::<TurnFinished>().await;
    assert_eq!(finished.outcome, TurnOutcome::Completed);

    assert_eq!(
        std::fs::read_to_string(h.work.path().join("a.txt")).unwrap(),
        "hi"
    );
    let t = h.transcript().await;
    assert_eq!(t.len(), 7, "{t:#?}");
    assert!(!tool_result(&t[2]).1);
    assert!(tool_result(&t[3]).0.starts_with("Unknown tool \"nope\""));
    assert!(
        tool_result(&t[5])
            .0
            .starts_with("the arguments are not valid JSON")
    );
    assert_eq!(
        t[6],
        ChatMessage::Assistant {
            content: "all done".into(),
            reasoning: String::new(),
            tool_calls: vec![],
            reasoning_state: None,
        }
    );

    assert_eq!(h.provider.seen.lock().unwrap()[2].len(), 6);
}

#[tokio::test]
async fn hooks_run_at_every_step() {
    let mut h = Harness::with_lua(
        r#"
        bone.hook("turn_start", function(ev) return { text = ev.text .. " (via hook)" } end)
        bone.hook("request", function(ev)
          local keep = {}
          for _, t in ipairs(ev.tools) do if t.name ~= "shell" then keep[#keep + 1] = t end end
          table.insert(ev.messages, 2, { role = "system", content = "extra context" })
          return { tools = keep, messages = ev.messages }
        end)
        bone.hook("message", function(ev)
          if ev.content ~= "" then return { content = ev.content .. "!" } end
        end)
        bone.hook("tool_call", function(ev)
          if ev.name == "write_file" then
            local answer = bone.ask({ kind = "confirm", path = ev.arguments.path })
            if answer ~= "yes" then return { deny = "not confirmed" } end
            return { arguments = { path = ev.arguments.path, content = "from hook" } }
          end
        end)
        bone.hook("tool_result", function(ev) return { output = "seen: " .. ev.output } end)
        bone.hook("turn_end", function(ev) print("ended " .. ev.outcome.status) end)
        "#,
        vec![
            calls(&[
                (
                    "c1",
                    "write_file",
                    json!({"path": "a.txt", "content": "hi"}),
                ),
                (
                    "c2",
                    "write_file",
                    json!({"path": "b.txt", "content": "hi"}),
                ),
            ]),
            text("done"),
        ],
    )
    .await;
    h.start("go").await;
    let started = h.until::<TurnStarted>().await;
    assert_eq!(started.text, "go (via hook)");

    let q = h.until::<AskRequested>().await;
    assert_eq!(
        (q.session_id.as_deref(), q.question["path"].as_str()),
        (Some(h.session_id.as_str()), Some("a.txt"))
    );
    h.call::<AskRespond>(AskRespondParams {
        ask_id: q.ask_id,
        answer: json!("yes"),
    })
    .await
    .unwrap();
    assert_eq!(h.until::<AskResolved>().await.answer, "yes");
    let q = h.until::<AskRequested>().await;
    h.call::<AskRespond>(AskRespondParams {
        ask_id: q.ask_id,
        answer: json!("no"),
    })
    .await
    .unwrap();
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    let err = h
        .call::<AskRespond>(AskRespondParams {
            ask_id: q.ask_id,
            answer: json!("no"),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, RpcError::INVALID_PARAMS);

    assert_eq!(
        std::fs::read_to_string(h.work.path().join("a.txt")).unwrap(),
        "from hook"
    );
    assert!(!h.work.path().join("b.txt").exists());
    let t = h.transcript().await;
    assert_eq!(
        t[0],
        ChatMessage::User {
            content: "go (via hook)".into(),
            images: Vec::new(),
            source: None,
        }
    );
    assert!(tool_result(&t[2]).0.starts_with("seen: Created"), "{t:#?}");
    assert_eq!(tool_result(&t[3]), ("not confirmed", true));
    assert_eq!(
        t[4],
        ChatMessage::Assistant {
            content: "done!".into(),
            reasoning: String::new(),
            tool_calls: vec![],
            reasoning_state: None,
        }
    );
    assert!(!h.provider.tools.lock().unwrap()[0].contains(&"shell".to_owned()));
    assert_eq!(
        h.provider.seen.lock().unwrap()[0][0],
        ChatMessage::System {
            content: "extra context".into()
        }
    );
    let log = std::fs::read_to_string(h._data.path().join("core.log")).unwrap();
    assert_eq!(
        log,
        "ended completed
"
    );
}

#[tokio::test]
async fn turns_leave_usage_and_tool_calls_in_the_index() {
    let used = |input, output| Usage {
        input_tokens: input,
        output_tokens: output,
        context_tokens: (input == 30).then_some(17),
        cached_tokens: None,
    };
    let lua = r#"
        -- A provider that relays to another: its usage is counted once, in
        -- the relay's result, not again for the inner call.
        bone.provider.register("relay", { complete = function(req)
          return assert(bone.model.complete({ messages = req.messages }))
        end })
        bone.config.providers.relay = { type = "relay", model = "r" }
        bone.config.provider = "x"
        bone.rpc.register("ask", function(args)
          return bone.model.complete({ prompt = "side question" }).content
        end)
        bone.rpc.register("relay", function(args)
          return bone.model.complete({ provider = "relay", prompt = "relay q" }).content
        end)
    "#;
    let mut h = Harness::with_lua(
        lua,
        vec![
            match calls(&[("c1", "nope", json!({}))]) {
                Step::Reply(c) => Step::Reply(Completion {
                    usage: Some(used(10, 2)),
                    ..c
                }),
                _ => unreachable!(),
            },
            Step::Reply(Completion {
                content: "done".into(),
                usage: Some(used(30, 4)),
                ..Default::default()
            }),
            Step::Reply(Completion {
                content: "lua".into(),
                usage: Some(used(5, 1)),
                ..Default::default()
            }),
            Step::Reply(Completion {
                content: "relay".into(),
                usage: Some(used(9, 3)),
                ..Default::default()
            }),
            Step::Reply(Completion {
                content: "client".into(),
                usage: Some(used(7, 2)),
                ..Default::default()
            }),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let sid = h.session_id.clone();
    let answer = h
        .call::<LuaCall>(LuaCallParams {
            name: "ask".into(),
            args: Value::Null,
            session_id: Some(sid.clone()),
            cwd: None,
        })
        .await
        .unwrap();
    assert_eq!(answer, json!("lua"));
    let answer = h
        .call::<LuaCall>(LuaCallParams {
            name: "relay".into(),
            args: Value::Null,
            session_id: Some(sid.clone()),
            cwd: None,
        })
        .await
        .unwrap();
    assert_eq!(answer, json!("relay"));
    h.call::<ModelComplete>(ModelCompleteParams {
        provider: None,
        messages: vec![ChatMessage::User {
            content: "hi".into(),
            images: Vec::new(),
            source: None,
        }],
        tools: vec![],
        options: Value::Null,
        stream: false,
    })
    .await
    .unwrap();
    h.until::<ModelCompleted>().await;
    let q = |sql: &str| StoreQueryParams {
        sql: sql.into(),
        params: Value::Null,
    };
    let out = h
        .call::<StoreQuery>(q(
            "SELECT count(*), sum(input_tokens), sum(output_tokens) FROM usage",
        ))
        .await
        .unwrap();
    assert_eq!(out.rows, [[json!(5), json!(61), json!(12)]]);
    let contexts = h
        .call::<StoreQuery>(q(
            "SELECT coalesce(context_tokens, input_tokens) FROM usage ORDER BY at, rowid",
        ))
        .await
        .unwrap();
    assert_eq!(
        contexts.rows,
        [[json!(10)], [json!(17)], [json!(5)], [json!(9)], [json!(7)]]
    );
    let out = h
        .call::<StoreQuery>(q("SELECT name, is_error FROM tool_calls"))
        .await
        .unwrap();
    assert_eq!(out.rows, [[json!("nope"), json!(1)]]);
    let err = h
        .call::<StoreQuery>(q("DROP TABLE usage"))
        .await
        .unwrap_err();
    assert_eq!(err.code, RpcError::INVALID_PARAMS, "{err:?}");
    h.call::<StoreQuery>(q("SELECT count(*) FROM usage"))
        .await
        .unwrap();
}

#[tokio::test]
async fn turn_start_hooks_can_refuse() {
    let mut h = Harness::with_lua(
        r#"bone.hook("turn_start", function(ev) return { deny = "quiet hours" } end)"#,
        vec![],
    )
    .await;
    h.start("go").await;
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Failed {
            message: "quiet hours".into()
        }
    );
    assert!(h.transcript().await.is_empty());
}

#[tokio::test]
async fn cancel_while_streaming_keeps_partial_text() {
    let mut h = Harness::new(vec![Step::Hang("partial".into()), text("next")]).await;
    h.start("one").await;
    let delta = h.until::<MessageDelta>().await;
    assert_eq!(delta.text, "partial");

    let err = h
        .call::<TurnStart>(TurnStartParams {
            session_id: h.session_id.clone(),
            text: "x".into(),
            images: Vec::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, RpcError::BUSY);

    h.cancel().await;
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Cancelled
    );
    let t = h.transcript().await;
    assert_eq!(
        t[1],
        ChatMessage::Assistant {
            content: "partial".into(),
            reasoning: String::new(),
            tool_calls: vec![],
            reasoning_state: None,
        }
    );

    let turn = h.start("two").await;
    assert_eq!(turn, 2);
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
}

#[tokio::test]
async fn cancel_while_asking_closes_every_tool_call() {
    let mut h = Harness::with_lua(
        r#"bone.hook("tool_call", function(ev)
          local answer = bone.ask({ kind = "approval", tool = ev.name })
          if answer ~= "allow" then return { deny = "not approved" } end
        end)"#,
        vec![
            calls(&[
                ("c1", "shell", json!({"command": "true"})),
                ("c2", "shell", json!({"command": "true"})),
            ]),
            text("after"),
        ],
    )
    .await;
    h.start("go").await;
    let q = h.until::<AskRequested>().await;
    assert_eq!(
        (q.question["kind"].as_str(), q.question["tool"].as_str()),
        (Some("approval"), Some("shell"))
    );
    h.cancel().await;
    let (mut resolved, mut outcome) = (None, None);
    while resolved.is_none() || outcome.is_none() {
        let e = h.next().await;
        if let Some(Ok(r)) = Event::parse_as::<AskResolved>(&e) {
            resolved = Some(r);
        } else if let Some(Ok(f)) = Event::parse_as::<TurnFinished>(&e) {
            outcome = Some(f.outcome);
        }
    }
    let resolved = resolved.unwrap();
    assert_eq!((resolved.ask_id, resolved.answer), (q.ask_id, Value::Null));
    assert_eq!(outcome, Some(TurnOutcome::Cancelled));

    let t = h.transcript().await;
    assert_eq!(t.len(), 4, "{t:#?}");
    assert!(tool_result(&t[2]).1 && tool_result(&t[3]).1);
}

#[tokio::test]
async fn sessions_reload_from_disk() {
    let mut h = Harness::new(vec![text("hello")]).await;
    h.start("hi there").await;
    h.until::<TurnFinished>().await;

    let config = h.core.inner.runtime().config.clone();
    let fresh = Core::with_parts(config, h.provider.clone(), Registry::builtin());
    let list: Vec<SessionInfo> =
        serde_json::from_value(fresh.handle(SessionList::METHOD, None).await.unwrap()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title.as_deref(), Some("hi there"));
    let msgs: SessionMessagesResult = serde_json::from_value(
        fresh
            .handle(
                SessionMessages::METHOD,
                Some(json!({"session_id": h.session_id})),
            )
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(msgs.messages, h.transcript().await);
}

#[tokio::test]
async fn tools_run_without_asking_by_default() {
    let mut h = Harness::with_lua(
        "",
        vec![
            calls(&[("c1", "shell", json!({"command": "echo ran"}))]),
            text("done"),
        ],
    )
    .await;
    h.start("go").await;
    loop {
        let e = h.next().await;
        assert!(e.parse_as::<AskRequested>().is_none(), "nothing should ask");
        if let Some(f) = e.parse_as::<ToolFinished>() {
            assert!(f.unwrap().output.starts_with("ran\n"));
        }
        if let Some(f) = e.parse_as::<TurnFinished>() {
            assert_eq!(f.unwrap().outcome, TurnOutcome::Completed);
            break;
        }
    }
}

#[tokio::test]
async fn health_check_reports_core_and_lua_checks() {
    let h = Harness::with_lua(
        r#"
        bone.tool.register { name = "mine", run = function() return "" end }
        bone.health("echo", function()
          local r = bone.system("printf fine")
          return r.code == 0, r.stdout
        end)
        bone.health("warns", function() return "warn", "careful" end)
        bone.health("breaks", function() error("oops") end)
        "#,
        vec![],
    )
    .await;
    let items = h.call::<HealthCheck>(Empty {}).await.unwrap();
    let get = |n: &str| {
        let i = items
            .iter()
            .find(|i| i.name == n)
            .unwrap_or_else(|| panic!("{n}: {items:?}"));
        (i.status, i.message.clone())
    };
    use bone_proto::methods::HealthStatus::*;
    assert_eq!(get("provider").0, Ok);
    assert_eq!(get("api key").0, Warn);
    assert_eq!(get("reachable").0, Error);
    assert_eq!(get("sessions").0, Ok);
    assert_eq!(get("core lua"), (Ok, "loaded; Lua tools: mine".into()));
    assert_eq!(get("echo"), (Ok, "fine".into()));
    assert_eq!(get("warns"), (Warn, "careful".into()));
    let (status, msg) = get("breaks");
    assert!(status == Error && msg.contains("oops"), "{msg}");
}

impl Harness {
    fn write_core_lua(&self, core_lua: &str) {
        std::fs::write(
            self._data.path().join("core.lua"),
            format!("bone.config.providers.x = {{ base_url = \"http://unused\", model = \"m\" }}\n{core_lua}"),
        )
        .unwrap();
    }

    fn tool_names(&self) -> Vec<String> {
        self.core
            .inner
            .runtime()
            .tools
            .specs()
            .iter()
            .map(|s| s.name.clone())
            .collect()
    }
}

#[tokio::test]
async fn reload_switches_config_but_running_turns_keep_theirs() {
    let gate = FileGate::new();
    let mut h = Harness::with_lua(
        &format!(
            r#"bone.tool.register {{ name = "probe", run = function() {} return "old" end }}"#,
            gate.lua_wait()
        ),
        vec![
            calls(&[("c1", "probe", json!({}))]),
            text("one"),
            calls(&[("c2", "probe", json!({}))]),
            text("two"),
        ],
    )
    .await;
    h.start("first").await;
    h.until::<ToolStarted>().await;
    h.write_core_lua(
        r#"bone.tool.register { name = "probe", run = function() return "new" end }
           bone.tool.register { name = "extra", run = function() return "" end }"#,
    );
    let r = h.core.reload().await.unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(h.tool_names().contains(&"extra".to_owned()));
    let reloaded = h.until::<CoreReloaded>().await;
    assert_eq!(reloaded, r);
    gate.open();
    h.until::<TurnFinished>().await;
    h.start("second").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "old", "{t:#?}");
    assert_eq!(tool_result(&t[6]).0, "new", "{t:#?}");
}

#[tokio::test]
async fn a_failed_reload_changes_nothing() {
    let h = Harness::with_lua(
        r#"bone.tool.register { name = "probe", run = function() return "kept" end }"#,
        vec![],
    )
    .await;
    h.write_core_lua("error('broken config')");
    let e = h.core.handle(CoreReload::METHOD, None).await.unwrap_err();
    assert!(e.message.contains("broken config"), "{e:?}");
    assert!(h.tool_names().contains(&"probe".to_owned()));
}

#[tokio::test]
async fn core_plugins_load_and_unload_by_reloading() {
    let h = Harness::with_lua("", vec![]).await;
    let plugins = h._data.path().join("plugins");
    std::fs::create_dir_all(plugins.join("p")).unwrap();
    std::fs::create_dir_all(plugins.join("ui_only")).unwrap();
    std::fs::write(
        plugins.join("p/core.lua"),
        r#"bone.tool.register { name = "p_tool", run = function() return bone.plugin.current() and "" or "ok" end }
           bone.on_shutdown(function() bone.state.save("p-bye", { at = "shutdown" }) end)"#,
    )
    .unwrap();
    std::fs::write(plugins.join("ui_only/tui.lua"), "").unwrap();

    let list = h.call::<PluginList>(Empty {}).await.unwrap();
    assert_eq!(
        list,
        vec![
            PluginInfo {
                name: "p".into(),
                core: true,
                loaded: true,
                error: None,
            },
            PluginInfo {
                name: "ui_only".into(),
                core: false,
                loaded: false,
                error: None,
            },
        ]
    );
    assert!(!h.tool_names().contains(&"p_tool".to_owned()));
    h.call::<CoreReload>(Empty {}).await.unwrap();
    assert!(h.tool_names().contains(&"p_tool".to_owned()));

    let name = || PluginRef { name: "p".into() };
    let r = h.call::<PluginUnload>(name()).await.unwrap();
    assert!(!r.plugins[0].loaded);
    assert!(!h.tool_names().contains(&"p_tool".to_owned()));
    assert!(h._data.path().join("state/core/p-bye.json").is_file());
    let r = h.call::<PluginLoad>(name()).await.unwrap();
    assert!(r.plugins[0].loaded);
    assert!(h.tool_names().contains(&"p_tool".to_owned()));
    h.call::<PluginReload>(name()).await.unwrap();
    assert!(h.tool_names().contains(&"p_tool".to_owned()));

    for (method, name, want) in [
        (PluginLoad::METHOD, "nope", "no plugin nope"),
        (PluginUnload::METHOD, "ui_only", "has no core.lua"),
    ] {
        let e = h
            .core
            .handle(method, Some(json!({ "name": name })))
            .await
            .unwrap_err();
        assert!(e.message.contains(want), "{e:?}");
    }
}

#[tokio::test]
async fn shutdown_errors_are_warnings_and_hooks_can_be_added_later() {
    let mut h = Harness::with_lua(
        r#"bone.on_shutdown(function() error("cleanup failed") end)
           bone.tool.register { name = "late", run = function()
             if not added then
               added = true
               bone.hook("tool_result", function(ev) return { output = ev.output .. " (seen)" } end)
             end
             return "result"
           end }"#,
        vec![
            calls(&[("c1", "late", json!({}))]),
            calls(&[("c2", "late", json!({}))]),
            text("done"),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "result (seen)");
    assert_eq!(tool_result(&t[4]).0, "result (seen)");

    let r = h.core.reload().await.unwrap();
    assert!(
        r.warnings.iter().any(|w| w.contains("cleanup failed")),
        "{:?}",
        r.warnings
    );
}

#[tokio::test]
async fn questions_survive_a_reload_and_ids_stay_unique() {
    let mut h = Harness::with_lua(
        r#"bone.tool.register { name = "ask", run = function() return tostring(bone.ask({ q = "?" })) end }"#,
        vec![
            calls(&[("c1", "ask", json!({}))]),
            text("one"),
            calls(&[("c2", "ask", json!({}))]),
            text("two"),
        ],
    )
    .await;
    h.start("first").await;
    let q1 = h.until::<AskRequested>().await;
    h.core.reload().await.unwrap();
    h.call::<AskRespond>(AskRespondParams {
        ask_id: q1.ask_id,
        answer: json!("yes"),
    })
    .await
    .unwrap();
    h.until::<TurnFinished>().await;
    h.start("second").await;
    let q2 = h.until::<AskRequested>().await;
    assert!(q2.ask_id > q1.ask_id);
    h.call::<AskRespond>(AskRespondParams {
        ask_id: q2.ask_id,
        answer: json!("again"),
    })
    .await
    .unwrap();
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "yes");
    assert_eq!(tool_result(&t[6]).0, "again");
}

async fn file_text(path: &std::path::Path) -> String {
    for _ in 0..200 {
        if let Ok(t) = std::fs::read_to_string(path) {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{} never appeared", path.display());
}

#[tokio::test]
async fn system_and_context_hooks_shape_each_request() {
    let mut h = Harness::with_lua(
        r#"
        bone.hook("system", function(ev) return { prompt = ev.prompt .. "\nB" } end)
        bone.hook("system", function(ev) return { prompt = ev.prompt .. "\nA" } end, { priority = 5 })
        -- Only the latest user message reaches the model.
        bone.hook("context", function(ev)
          local keep = { ev.messages[1] }
          keep[2] = ev.messages[#ev.messages]
          return { messages = keep }
        end)
        bone.hook("message", function(ev) seen_usage = ev.usage and ev.usage.output_tokens end)
        "#,
        vec![text("one"), text("two")],
    )
    .await;
    h.start("first").await;
    h.until::<TurnFinished>().await;
    h.start("second").await;
    h.until::<TurnFinished>().await;
    let systems = h.provider.systems.lock().unwrap().clone();
    assert!(systems[0].ends_with("\nA\nB"), "{:?}", systems[0]);
    let seen = h.provider.seen.lock().unwrap().clone();
    assert_eq!(
        seen[1],
        vec![ChatMessage::User {
            content: "second".into(),
            images: Vec::new(),
            source: None,
        }]
    );
    assert_eq!(h.transcript().await.len(), 4);
}

async fn request_override_case(
    override_fields: &str,
    pin: Option<(&str, &str)>,
    expected_entry: &str,
    expected_model: &str,
    expected_effort: &str,
) {
    let lua = format!(
        r#"
        bone.provider.register("echo", {{ complete = function(req)
          return {{ content = req.options.tag .. ":" .. req.options.model .. "/" .. tostring(req.options.reasoning_effort),
                    usage = {{ input_tokens = 7, output_tokens = 2 }} }}
        end }})
        bone.config.providers.x = {{ type = "echo", model = "x-default", tag = "x", reasoning_effort = "high" }}
        bone.config.providers.y = {{ type = "echo", model = "y-default", tag = "y" }}
        bone.config.provider = "x"
        local count = 0
        bone.hook("request", function(ev)
          count = count + 1
          if count == 1 then return {{ {override_fields} }} end
        end)
        "#
    );
    let mut h = Harness::with_lua(&lua, vec![text("runtime-default")]).await;
    let original = pin
        .map(|(entry, model)| (Some(entry.to_owned()), model.to_owned()))
        .unwrap_or((Some("x".into()), "x-default".into()));
    if pin.is_some() {
        h.core
            .inner
            .session(&h.session_id)
            .unwrap()
            .lock()
            .unwrap()
            .pin(original.clone())
            .unwrap();
    }
    h.start("first").await;
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    assert!(
        matches!(h.transcript().await.last(), Some(ChatMessage::Assistant { content, .. })
        if content == &format!("{expected_entry}:{expected_model}/{expected_effort}"))
    );
    let out = h
        .call::<StoreQuery>(StoreQueryParams {
            sql: "SELECT provider, model FROM usage".into(),
            params: Value::Null,
        })
        .await
        .unwrap();
    assert_eq!(out.rows, [[json!(expected_entry), json!(expected_model)]]);
    assert_eq!(
        h.core
            .inner
            .session(&h.session_id)
            .unwrap()
            .lock()
            .unwrap()
            .model,
        Some(original.clone())
    );

    h.start("second").await;
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    let expected = if pin.is_some() {
        let entry = original.0.unwrap();
        let configured = if entry == "x" { "high" } else { "nil" };
        format!("{entry}:{}/{configured}", original.1)
    } else {
        "runtime-default".into()
    };
    assert!(
        matches!(h.transcript().await.last(), Some(ChatMessage::Assistant { content, .. })
        if content == &expected)
    );
}

#[tokio::test]
async fn request_hook_overrides_provider_model_and_effort() {
    for (hook, pin, entry, model, effort) in [
        (
            "provider = 'y', model = 'custom'",
            None,
            "y",
            "custom",
            "nil",
        ),
        ("provider = 'y'", None, "y", "y-default", "nil"),
        ("model = 'custom'", None, "x", "custom", "high"),
        (
            "model = 'custom'",
            Some(("y", "session-model")),
            "y",
            "custom",
            "nil",
        ),
        (
            "reasoning_effort = 'low'",
            Some(("x", "pinned")),
            "x",
            "pinned",
            "low",
        ),
    ] {
        request_override_case(hook, pin, entry, model, effort).await;
    }
}

#[tokio::test]
async fn request_error_hooks_can_retry() {
    let mut h = Harness::with_lua(
        r#"
        tries = {}
        bone.hook("request_error", function(ev)
          tries[#tries + 1] = ev.attempt .. ":" .. ev.error
          if ev.attempt < 3 then return { retry = 1 } end
        end)
        bone.tool.register { name = "tries", run = function() return table.concat(tries, ",") end }
        "#,
        vec![
            Step::Fail("overloaded".into()),
            Step::Fail("still overloaded".into()),
            calls(&[("c1", "tries", json!({}))]),
            Step::Fail("a".into()),
            Step::Fail("b".into()),
            Step::Fail("c".into()),
        ],
    )
    .await;
    h.start("go").await;
    let finished = h.until::<TurnFinished>().await;
    assert_eq!(
        finished.outcome,
        TurnOutcome::Failed {
            message: "c".into()
        }
    );
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "1:overloaded,2:still overloaded");
}

#[tokio::test]
async fn stream_and_session_start_hooks_watch_without_blocking() {
    let mut h = Harness::with_lua(
        r#"
        local text = ""
        bone.hook("stream", function(ev)
          text = text .. ev.text
          if text == "Hello there" then bone.state.save("streamed", { text = text }) end
        end)
        bone.hook("session_start", function(ev)
          bone.state.save("started", { new = ev.new, cwd = ev.cwd })
        end)
        "#,
        vec![text("Hello there")],
    )
    .await;
    let started = file_text(&h._data.path().join("state/core/started.json")).await;
    assert!(started.contains("\"new\": true"), "{started}");
    h.start("hi").await;
    h.until::<TurnFinished>().await;
    let streamed = file_text(&h._data.path().join("state/core/streamed.json")).await;
    assert!(streamed.contains("Hello there"), "{streamed}");
}

#[tokio::test]
async fn hooks_can_add_to_and_compact_the_transcript() {
    let mut h = Harness::with_lua(
        r#"
        bone.hook("context", function(ev)
          if not injected then
            injected = true
            bone.session.append(ev.session_id, { role = "user", content = "remember: be brief" })
          end
        end)
        bone.tool.register { name = "poke", run = function(_, ctx)
          local ok, err = pcall(bone.session.append, ctx.session_id, { role = "user", content = "x" })
          return tostring(ok) .. ": " .. tostring(err)
        end }
        bone.hook("turn_end", function(ev)
          local before = #bone.session.messages(ev.session_id)
          bone.session.compact(ev.session_id, {
            { role = "user", content = "summary of " .. before .. " messages" },
          })
        end)
        "#,
        vec![calls(&[("c1", "poke", json!({}))]), text("done"), text("again")],
    )
    .await;
    let first = h.start("go").await;
    let mut reasons = Vec::new();
    while reasons.len() < 2 {
        let reason = h.until::<SessionUpdated>().await.reason;
        if reason != "indexed" {
            reasons.push(reason);
        }
    }
    assert_eq!(reasons, ["append", "compact"]);
    h.until::<TurnFinished>().await;
    let seen = h.provider.seen.lock().unwrap().clone();
    let poke = seen[1].iter().find_map(|m| match m {
        ChatMessage::Tool { content, .. } => Some(content.clone()),
        _ => None,
    });
    assert!(
        poke.as_deref().is_some_and(
            |p| p.starts_with("false: ") && p.contains("can only change between model calls")
        ),
        "{seen:#?}"
    );
    assert!(seen[1].contains(&ChatMessage::User {
        content: "remember: be brief".into(),
        images: Vec::new(),
        source: None,
    }));
    let t = h.transcript().await;
    assert_eq!(
        t,
        vec![ChatMessage::User {
            content: "summary of 5 messages".into(),
            images: Vec::new(),
            source: None,
        }]
    );
    let second = h.start("next").await;
    assert!(second > first);
    h.until::<TurnFinished>().await;
    let store = crate::session::SessionStore::new(h._data.path());
    let reloaded = store.get(&h.session_id).unwrap();
    let s = reloaded.lock().unwrap();
    assert_eq!(s.messages.len(), 1);
    assert_eq!(
        s.messages[0],
        ChatMessage::User {
            content: "summary of 3 messages".into(),
            images: Vec::new(),
            source: None,
        }
    );
}

#[tokio::test]
async fn lua_tools_call_the_model() {
    let mut h = Harness::with_lua(
        r#"
        bone.tool.register { name = "ask_model", run = function()
          local parts = {}
          local r = assert(bone.model.complete({
            prompt = "say hi", system = "be brief",
            on_delta = function(d) parts[#parts + 1] = d.text end,
          }))
          return r.content .. "|" .. table.concat(parts) .. "|" .. #bone.model.list()
        end }
        "#,
        vec![
            calls(&[("c1", "ask_model", json!({}))]),
            text("inner answer"),
            text("outer"),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "inner answer|inner answer|1");
    assert_eq!(
        h.provider.seen.lock().unwrap()[1],
        vec![ChatMessage::User {
            content: "say hi".into(),
            images: Vec::new(),
            source: None,
        }]
    );
    assert_eq!(h.provider.systems.lock().unwrap()[1], "be brief");
}

#[tokio::test]
async fn nested_model_calls_stop_at_the_limit() {
    let mut h = Harness::with_lua(
        r#"
        bone.provider.register("loop", { complete = function(req)
          return assert(bone.model.complete({ provider = "loopy", prompt = "again" }))
        end })
        bone.config.providers.loopy = { type = "loop", model = "l" }
        bone.config.provider = "x"
        bone.tool.register { name = "spin", run = function()
          local r, err = bone.model.complete({ provider = "loopy", prompt = "go" })
          return tostring(r) .. " " .. tostring(err)
        end }
        "#,
        vec![calls(&[("c1", "spin", json!({}))]), text("done")],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert!(
        tool_result(&t[2]).0.contains("nested more than 4 deep"),
        "{}",
        tool_result(&t[2]).0
    );
}

#[tokio::test]
async fn cancelling_a_turn_stops_its_model_calls() {
    let mut h = Harness::with_lua(
        r#"bone.tool.register { name = "slow", run = function()
             local r, err = bone.model.complete({ prompt = "think" })
             return tostring(err)
           end }"#,
        vec![
            calls(&[("c1", "slow", json!({}))]),
            Step::Hang("partial".into()),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<ToolStarted>().await;
    h.requests_reach(2).await;
    h.cancel().await;
    let finished = tokio::time::timeout(Duration::from_secs(3), h.until::<TurnFinished>())
        .await
        .expect("the turn ends promptly");
    assert_eq!(finished.outcome, TurnOutcome::Cancelled);
}

const CHILD_TOOL: &str = r#"
bone.tool.register { name = "child", parallel = true, run = function(args, ctx)
  local info = assert(bone.session.create({
    title = "helper",
    owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = "helper" },
  }))
  local r, err = bone.session.run(info.session_id, args.prompt or "work")
  if not r then return "error: " .. tostring(err) end
  return r.outcome.status .. ":" .. r.text .. "|" .. (info.owner.call_id or "?")
end }
"#;

#[tokio::test]
async fn lua_tools_run_owned_child_sessions() {
    let mut h = Harness::with_lua(
        CHILD_TOOL,
        vec![
            calls(&[("c1", "child", json!({ "prompt": "look around" }))]),
            text("child answer"),
            text("outer"),
        ],
    )
    .await;
    h.start("go").await;
    let created = h.child_created().await;
    let owner = created.owner.clone().expect("owned");
    assert_eq!(owner.session_id, h.session_id);
    assert_eq!(owner.call_id.as_deref(), Some("c1"));
    assert_eq!(created.title.as_deref(), Some("helper"));
    let started = h.until::<TurnStarted>().await;
    assert_eq!(started.session_id, created.session_id);
    loop {
        let f = h.until::<TurnFinished>().await;
        if f.session_id == h.session_id {
            break;
        }
    }
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "completed:child answer|c1");
    let child: SessionMessagesResult = h
        .call::<SessionMessages>(SessionMessagesParams {
            session_id: created.session_id.clone(),
            tail: None,
        })
        .await
        .unwrap();
    assert_eq!(child.info.owner, Some(owner));
    assert_eq!(child.messages.len(), 2);
    assert_eq!(
        child.info.cwd,
        h.work.path().canonicalize().unwrap().to_string_lossy()
    );
}

#[tokio::test]
async fn cancelling_a_turn_cancels_its_child_sessions() {
    let mut h = Harness::with_lua(
        CHILD_TOOL,
        vec![
            calls(&[("c1", "child", json!({}))]),
            Step::Hang("thinking".into()),
        ],
    )
    .await;
    h.start("go").await;
    let created = h.child_created().await;
    h.until::<MessageDelta>().await;
    h.cancel().await;
    let mut ended = Vec::new();
    while ended.len() < 2 {
        let f = tokio::time::timeout(Duration::from_secs(3), h.until::<TurnFinished>())
            .await
            .expect("both turns end promptly");
        ended.push((f.session_id, f.outcome));
    }
    assert!(ended.contains(&(created.session_id, TurnOutcome::Cancelled)));
    assert!(ended.contains(&(h.session_id.clone(), TurnOutcome::Cancelled)));
}

#[tokio::test]
async fn clients_call_the_model_over_the_protocol() {
    let mut h = Harness::with_lua(
        "",
        vec![text("streamed answer"), Step::Hang("never ends".into())],
    )
    .await;
    let list = h.call::<ModelList>(Default::default()).await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].current && list[0].name == "x");
    let req = h
        .call::<ModelComplete>(ModelCompleteParams {
            provider: None,
            messages: vec![ChatMessage::User {
                content: "hi".into(),
                images: Vec::new(),
                source: None,
            }],
            tools: vec![],
            options: Value::Null,
            stream: true,
        })
        .await
        .unwrap();
    let delta = h.until::<ModelDeltaEvent>().await;
    assert_eq!(
        (delta.request_id, delta.text.as_str()),
        (req.request_id, "streamed answer")
    );
    let done = h.until::<ModelCompleted>().await;
    assert_eq!(done.request_id, req.request_id);
    assert!(matches!(
        done.message,
        Some(ChatMessage::Assistant { ref content, .. }) if content == "streamed answer"
    ));

    let req = h
        .call::<ModelComplete>(ModelCompleteParams {
            provider: None,
            messages: vec![ChatMessage::User {
                content: "again".into(),
                images: Vec::new(),
                source: None,
            }],
            tools: vec![],
            options: Value::Null,
            stream: false,
        })
        .await
        .unwrap();
    h.requests_reach(2).await;
    h.call::<ModelCancel>(req).await.unwrap();
    let done = h.until::<ModelCompleted>().await;
    assert_eq!(done.error.as_deref(), Some("cancelled"));
}

#[tokio::test]
async fn mcp_tools_reach_the_model_and_survive_reloads() {
    let fixtures = tempfile::tempdir().unwrap();
    let script = fixtures.path().join("server.sh");
    std::fs::write(&script, crate::mcp::tests::BASH_SERVER).unwrap();
    let starts = fixtures.path().join("starts");
    let mcp_json = fixtures.path().join("mcp.json");
    std::fs::write(
        &mcp_json,
        json!({ "mcpServers": {
            "fromfile": { "command": "bash", "args": [script.to_string_lossy()] },
            "off": { "command": "nope", "disabled": true },
        } })
        .to_string(),
    )
    .unwrap();
    let mcp = |extra: &str| {
        format!(
            r#"
            bone.mcp.add("sh", {{ command = "bash", args = {{ "{script}"{extra} }}, env = {{ STARTS = "{starts}" }} }})
            bone.mcp.load("{json}")
            bone.hook("tool_call", function(ev)
              if ev.mcp then seen = ev.mcp.server .. "/" .. ev.mcp.tool end
            end)
            bone.tool.register {{ name = "probe", run = function()
              local r = bone.mcp.call("sh", "hello", {{}})
              return seen .. " " .. r.text .. " " .. #bone.mcp.list()
            end }}
            "#,
            script = script.display(),
            starts = starts.display(),
            json = mcp_json.display(),
        )
    };
    let mut h = Harness::with_lua(
        &mcp(""),
        vec![
            calls(&[("c1", "sh_hello", json!({}))]),
            calls(&[("c2", "probe", json!({}))]),
            text("done"),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(tool_result(&t[2]).0, "hi from bash", "{t:#?}");
    assert_eq!(tool_result(&t[4]).0, "sh/hello hi from bash 2");
    assert!(h.provider.tools.lock().unwrap()[0].contains(&"sh_hello".to_owned()));

    let list = h.call::<McpList>(Empty {}).await.unwrap();
    let names: Vec<(&str, &str)> = list
        .iter()
        .map(|s| (s.name.as_str(), s.state.as_str()))
        .collect();
    assert_eq!(names, [("fromfile", "ready"), ("sh", "ready")]);

    let started = || std::fs::read_to_string(&starts).unwrap().lines().count();
    assert_eq!(started(), 1);
    h.write_core_lua(&(mcp("") + "\n-- something else changed"));
    h.core.reload().await.unwrap();
    assert_eq!(started(), 1);
    h.write_core_lua(&mcp(r#", "--again""#));
    h.core.reload().await.unwrap();
    h.core.mcp().ensure_ready(Duration::from_secs(10)).await;
    assert_eq!(started(), 2);
    h.write_core_lua("");
    h.core.reload().await.unwrap();
    assert!(h.call::<McpList>(Empty {}).await.unwrap().is_empty());
}

#[tokio::test]
async fn mcp_servers_can_wait_and_empty_lists_survive_hooks() {
    let fixtures = tempfile::tempdir().unwrap();
    let script = fixtures.path().join("server.sh");
    std::fs::write(&script, crate::mcp::tests::BASH_SERVER).unwrap();
    let lua = format!(
        r#"
        bone.mcp.add("sh", {{ command = "bash", args = {{ "{script}" }} }}, {{ on_call = true }})
        bone.hook("turn_start", function(ev)
          if ev.text == "wake" then bone.mcp.start("sh") end
        end)
        bone.hook("tool_call", function(ev) return {{ arguments = ev.arguments }} end)
        bone.tool.register {{ name = "probe", run = function(args) return bone.json.encode(args) end }}
        "#,
        script = script.display(),
    );
    let mut h = Harness::with_lua(
        &lua,
        vec![
            calls(&[("c1", "probe", json!({ "labels": [], "meta": {} }))]),
            text("one"),
            text("two"),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(
        serde_json::from_str::<Value>(tool_result(&t[2]).0).unwrap(),
        json!({ "labels": [], "meta": {} }),
        "{t:#?}"
    );
    assert_eq!(h.call::<McpList>(Empty {}).await.unwrap()[0].state, "idle");
    h.start("wake").await;
    h.until::<TurnFinished>().await;
    let tools = h.provider.tools.lock().unwrap().clone();
    assert!(!tools[0].contains(&"sh_hello".to_owned()), "{tools:?}");
    assert!(tools[2].contains(&"sh_hello".to_owned()), "{tools:?}");
}

impl Harness {
    async fn lua_call(
        &self,
        name: &str,
        args: Value,
        cwd: Option<&str>,
    ) -> Result<Value, RpcError> {
        self.call::<LuaCall>(LuaCallParams {
            name: name.into(),
            args,
            session_id: Some(self.session_id.clone()),
            cwd: cwd.map(str::to_owned),
        })
        .await
    }
}

#[tokio::test]
async fn default_system_prompt_points_at_the_docs() {
    let (mut h, config_dir) = Harness::with_lua_data("", vec![text("plain")]).await;
    h.start("hi").await;
    h.until::<TurnFinished>().await;
    let system = h.provider.systems.lock().unwrap()[0].clone();
    let docs = config_dir.join("docs").to_string_lossy().into_owned();
    assert!(
        system.contains(&format!("{docs}/customizing.md")),
        "system prompt should point at the config dir's customization docs: {system:?}"
    );
    let libraries = config_dir.join("libraries").to_string_lossy().into_owned();
    assert!(
        system.contains(&format!("a folder in {libraries}/")),
        "system prompt should say where UI changes go: {system:?}"
    );
}

#[cfg(unix)]
fn civil_date(secs: i64, local: bool) -> String {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let done = unsafe {
        if local {
            !libc::localtime_r(&t, &mut tm).is_null()
        } else {
            !libc::gmtime_r(&t, &mut tm).is_null()
        }
    };
    assert!(done);
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

#[cfg(unix)]
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[cfg(unix)]
async fn prompt_date() -> (String, String) {
    let (mut h, _config_dir) = Harness::with_lua_data("", vec![text("plain")]).await;
    h.start("hi").await;
    h.until::<TurnFinished>().await;
    let system = h.provider.systems.lock().unwrap()[0].clone();
    let mut lines = system.lines().rev();
    let date = lines.next().unwrap().to_owned();
    let cwd = lines.next().unwrap().to_owned();
    (cwd, date)
}

#[cfg(unix)]
#[tokio::test]
async fn system_prompt_ends_with_the_local_calendar_date() {
    let before = civil_date(now_secs(), true);
    let (cwd, date) = prompt_date().await;
    let after = civil_date(now_secs(), true);
    assert!(cwd.starts_with("Working directory: "), "{cwd:?}");
    let date = date.strip_prefix("Date: ").expect(&date).to_owned();
    assert!(
        date == before || date == after,
        "prompt date {date:?}, local date {before:?}..{after:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn system_prompt_date_follows_the_timezone() {
    if std::env::var_os("BONE_TEST_DATE_CHILD").is_some() {
        let (_, date) = prompt_date().await;
        println!("PROMPT_{date}");
        return;
    }
    let zones = [
        ("XXX-14", 14 * 3600),
        ("XXX+12", -12 * 3600),
        ("XXX-5:30", 5 * 3600 + 1800),
        ("XXX+3:45", -(3 * 3600 + 2700)),
    ];
    for (tz, offset) in zones {
        let before = civil_date(now_secs() + offset, false);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "agent_tests::system_prompt_date_follows_the_timezone",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("BONE_TEST_DATE_CHILD", "1")
            .env("TZ", tz)
            .output()
            .unwrap();
        let after = civil_date(now_secs() + offset, false);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{tz}: {stdout}");
        let date = stdout
            .lines()
            .find_map(|l| l.split_once("PROMPT_Date: ").map(|(_, d)| d.trim()))
            .unwrap_or_else(|| panic!("{tz}: no date line in {stdout:?}"));
        assert!(
            date == before || date == after,
            "TZ={tz}: prompt date {date:?}, expected {before:?} or {after:?}"
        );
    }
}

#[tokio::test]
async fn clients_call_functions_core_lua_registered() {
    let h = Harness::with_lua(
        r#"bone.rpc.register("demo.echo", function(args, ctx)
             bone.sleep(1)
             return { said = args.word, session = ctx.session_id, cwd = ctx.cwd }
           end)
           bone.rpc.register("demo.fail", function() error("nope") end)"#,
        vec![],
    )
    .await;
    let r = h
        .lua_call("demo.echo", json!({ "word": "hi" }), Some("/proj"))
        .await
        .unwrap();
    assert_eq!(
        r,
        json!({ "said": "hi", "session": h.session_id, "cwd": "/proj" })
    );
    let e = h.lua_call("demo.fail", json!({}), None).await.unwrap_err();
    assert!(e.message.contains("nope"), "{e:?}");
}

impl Harness {
    async fn compact(&self, clear: bool) -> Result<SessionCompactedParams, RpcError> {
        self.call::<SessionCompact>(SessionCompactParams {
            session_id: self.session_id.clone(),
            clear,
        })
        .await
    }

    fn last_seen(&self) -> Vec<ChatMessage> {
        self.provider.seen.lock().unwrap().last().unwrap().clone()
    }
}

fn user(text: &str) -> ChatMessage {
    ChatMessage::User {
        content: text.into(),
        images: Vec::new(),
        source: None,
    }
}

fn assistant(text: &str) -> ChatMessage {
    ChatMessage::Assistant {
        content: text.into(),
        reasoning: String::new(),
        tool_calls: vec![],
        reasoning_state: None,
    }
}

fn assert_handoff(message: &ChatMessage, text: &str) {
    let ChatMessage::User { content, .. } = message else {
        panic!("not a summary: {message:?}");
    };
    assert!(
        content.starts_with(&format!("Summary of the earlier conversation:\n\n{text}"))
            && content.contains("Handoff, not a new request.")
            && content.contains("newest turns"),
        "{content}"
    );
}

#[tokio::test]
async fn compact_summarizes_for_the_model_and_keeps_the_transcript() {
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1 }",
        vec![text("a1"), text("a2"), text("SUMMARY"), text("a3")],
    )
    .await;
    assert_eq!(
        h.compact(false).await.unwrap_err().message,
        "nothing to compact yet"
    );
    for q in ["q1", "q2"] {
        h.start(q).await;
        h.until::<TurnFinished>().await;
    }
    let done = h.compact(false).await.unwrap();
    assert_eq!((done.messages, done.reason.as_str()), (2, "manual"));
    assert!(done.tokens_before > 0 && done.tokens_after > 0, "{done:?}");
    assert_eq!(h.until::<SessionCompacted>().await, done);
    let read = h.last_seen();
    assert!(
        matches!(&read[0], ChatMessage::User { content, .. } if content.contains("USER: q1") && !content.contains("q2")),
        "{read:#?}"
    );

    h.start("q3").await;
    h.until::<TurnFinished>().await;
    let seen = h.last_seen();
    assert_handoff(&seen[0], "SUMMARY");
    assert!(
        matches!(&seen[0], ChatMessage::User { content, .. } if content.contains("q1") && content.contains("Learned:")),
        "{seen:?}"
    );
    assert_eq!(&seen[1..], &[user("q2"), assistant("a2"), user("q3")]);
    let t = h.transcript().await;
    assert_eq!(t.len(), 6, "{t:#?}");
    assert_eq!(t[0], user("q1"));
    let file = h
        ._data
        .path()
        .join(format!("sessions/{}.jsonl", h.session_id));
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains(r#""kind":"summary""#), "{text}");
}

#[tokio::test]
async fn compaction_uses_the_session_model_unless_explicitly_overridden() {
    for (named, expected) in [("nil", "session-model"), ("\"x\"", "x-default")] {
        let mut h = Harness::with_lua(
            &format!(
                r#"bone.provider.register("echo", {{ complete = function(req)
                  return {{ content = req.options.model }} end }})
                bone.config.providers.x = {{ type = "echo", model = "x-default" }}
                bone.config.providers.y = {{ type = "echo", model = "y-default" }}
                bone.config.provider = "x"
                bone.config.compact = {{ provider = {named} }}"#,
            ),
            vec![text("runtime default")],
        )
        .await;
        h.start("question").await;
        h.until::<TurnFinished>().await;
        let session = h.core.inner.session(&h.session_id).unwrap();
        let pin = (Some("y".to_owned()), "session-model".to_owned());
        session.lock().unwrap().pin(pin.clone()).unwrap();
        h.compact(false).await.unwrap();
        let s = session.lock().unwrap();
        assert_eq!(s.summary.as_ref().unwrap().text, expected, "{named}");
        assert_eq!(s.model, Some(pin));
    }
}

#[tokio::test]
async fn compacting_again_folds_in_the_earlier_summary() {
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1 }",
        vec![
            text("a1"),
            text("a2"),
            text("S1"),
            text("a3"),
            text("S2"),
            text("a4"),
        ],
    )
    .await;
    for q in ["q1", "q2"] {
        h.start(q).await;
        h.until::<TurnFinished>().await;
    }
    h.compact(false).await.unwrap();
    h.start("q3").await;
    h.until::<TurnFinished>().await;
    let done = h.compact(false).await.unwrap();
    assert_eq!(done.messages, 2);
    let read = h.last_seen();
    assert!(
        matches!(&read[0], ChatMessage::User { content, .. }
            if content.contains("Summary of the earlier conversation:\n\nS1") && content.contains("USER: q2")),
        "{read:#?}"
    );
    h.start("q4").await;
    h.until::<TurnFinished>().await;
    let seen = h.last_seen();
    assert_handoff(&seen[0], "S2");
    assert!(
        matches!(&seen[0], ChatMessage::User { content, .. } if content.contains("q2") && content.contains("Learned:")),
        "{seen:?}"
    );
    assert_eq!(&seen[1..], &[user("q3"), assistant("a3"), user("q4")]);
}

#[tokio::test]
async fn clearing_sends_the_whole_transcript_again() {
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1 }",
        vec![text("a1"), text("a2"), text("S"), text("a3")],
    )
    .await;
    assert_eq!(
        h.compact(true).await.unwrap_err().message,
        "this session is not compacted"
    );
    for q in ["q1", "q2"] {
        h.start(q).await;
        h.until::<TurnFinished>().await;
    }
    h.compact(false).await.unwrap();
    let cleared = h.compact(true).await.unwrap();
    assert_eq!((cleared.messages, cleared.reason.as_str()), (0, "clear"));
    h.start("q3").await;
    h.until::<TurnFinished>().await;
    assert_eq!(h.last_seen()[0], user("q1"));
}

#[tokio::test]
async fn a_full_context_compacts_and_retries() {
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1, limit = 1 }; bone.config.providers.x.compact_limit = 0",
        vec![
            text("a1"),
            Step::Fail("HTTP 400: maximum context length exceeded".into()),
            text("SUM"),
            text("a2"),
        ],
    )
    .await;
    h.start("q1").await;
    h.until::<TurnFinished>().await;
    h.start("q2").await;
    assert_eq!(h.until::<SessionCompacted>().await.reason, "overflow");
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    let seen = h.last_seen();
    assert_handoff(&seen[0], "SUM");
    assert_eq!(&seen[1..], &[user("q2")]);
    assert_eq!(h.transcript().await.len(), 4);
}

#[tokio::test]
async fn the_limit_compacts_before_the_call() {
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1, limit = 1 }",
        vec![text("a1"), text("SUM"), text("a2")],
    )
    .await;
    h.start("q1").await;
    h.until::<TurnFinished>().await;
    assert_eq!(h.last_seen(), vec![user("q1")]);
    h.start("q2").await;
    assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
    h.until::<TurnFinished>().await;
    let seen = h.provider.seen.lock().unwrap().clone();
    let tools = h.provider.tools.lock().unwrap().clone();
    let systems = h.provider.systems.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:#?}");
    assert_eq!(&seen[1][..3], &[user("q1"), assistant("a1"), user("q2")]);
    assert_eq!(seen[1].len(), 4, "{:#?}", seen[1]);
    let ChatMessage::User { content, .. } = &seen[1][3] else {
        panic!("no instruction: {:?}", seen[1]);
    };
    assert!(content.starts_with("Stop the task here."), "{content}");
    assert!(content.contains("containing \"q2\""), "{content}");
    assert!(!tools[0].is_empty());
    assert_eq!(tools[1], tools[0]);
    assert_eq!(systems[1], systems[0]);
    assert_handoff(&seen[2][0], "SUM");
    assert_eq!(&seen[2][1..], &[user("q2")]);
    h.provider.steps.lock().unwrap().extend([
        Step::Fail("summary unavailable".into()),
        Step::Fail("summary unavailable".into()),
        text("a3"),
        text("SUM2"),
    ]);
    h.start("q3").await;
    let failed = h.until::<SessionCompactFailed>().await;
    assert_eq!(failed.session_id, h.session_id);
    assert_eq!(failed.reason, "limit");
    assert!(failed.error.contains("summary unavailable"), "{failed:?}");
    assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    let seen = h.provider.seen.lock().unwrap();
    let call = seen.iter().rev().nth(1).unwrap();
    assert_handoff(&call[0], "SUM");
    assert_eq!(&call[1..], &[user("q2"), assistant("a2"), user("q3")]);
}

#[tokio::test]
async fn an_in_place_reply_with_a_tool_call_falls_back_to_the_rendered_transcript() {
    let busy = Step::Reply(Completion {
        content: "Let me check first.".into(),
        tool_calls: vec![ToolCall {
            id: "c1".into(),
            name: "read".into(),
            arguments: "{}".into(),
        }],
        ..Default::default()
    });
    let mut h = Harness::with_lua(
        "bone.config.compact = { keep = 1, limit = 1 }",
        vec![text("a1"), busy, text("SUM"), text("a2")],
    )
    .await;
    h.start("q1").await;
    h.until::<TurnFinished>().await;
    h.start("q2").await;
    assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
    h.until::<TurnFinished>().await;
    let seen = h.provider.seen.lock().unwrap().clone();
    let tools = h.provider.tools.lock().unwrap().clone();
    assert_eq!(seen.len(), 4, "{seen:#?}");
    assert!(tools[2].is_empty());
    let ChatMessage::User { content, .. } = &seen[2][0] else {
        panic!("not the rendered transcript: {:?}", seen[2]);
    };
    assert!(
        content.contains("USER: q1") && content.contains("ASSISTANT: a1"),
        "{content}"
    );
    assert_handoff(&seen[3][0], "SUM");
}

#[tokio::test]
async fn cd_moves_the_session_and_tells_the_model_where() {
    let mut h = Harness::new(vec![text("a1"), text("a2"), text("a3")]).await;
    h.start("q1").await;
    h.until::<TurnFinished>().await;
    std::fs::create_dir(h.work.path().join("sub")).unwrap();
    let session = h.core.inner.sessions.get(&h.session_id).unwrap();
    let from = session.lock().unwrap().info.cwd.clone();
    let cd = |dir: &str| SessionCdParams {
        session_id: h.session_id.clone(),
        cwd: dir.into(),
    };
    assert!(h.call::<SessionCd>(cd("missing")).await.is_err());
    let to = h.call::<SessionCd>(cd("sub")).await.unwrap().cwd;
    assert_eq!(to, format!("{from}/sub"));
    h.start("q2").await;
    h.until::<TurnFinished>().await;
    h.start("q3").await;
    h.until::<TurnFinished>().await;
    let seen = h.last_seen();
    assert_eq!(seen[0], user("q1"));
    let ChatMessage::User { content, .. } = &seen[2] else {
        panic!("{seen:#?}");
    };
    assert!(content.starts_with(&format!(
        "[The working directory changed from {from} to {to}."
    )));
    assert!(content.ends_with("\n\nq2"), "{content}");
    assert_eq!(seen[4], user("q3"));
    let store = crate::session::SessionStore::new(h._data.path());
    let fresh = store.get(&h.session_id).unwrap();
    assert_eq!(fresh.lock().unwrap().info.cwd, to);
    assert_eq!(
        fresh.lock().unwrap().context(),
        session.lock().unwrap().context()
    );
    let listed = crate::session::SessionStore::new(h._data.path())
        .list()
        .unwrap();
    assert_eq!(listed[0].cwd, to);
}

#[tokio::test]
async fn provider_limits_override_the_global_limit_at_both_checks() {
    for keep in [0, 1] {
        let mut steps = vec![text("a1"), text("SUM")];
        if keep == 1 {
            steps.push(text("a2"));
        }
        let mut h = Harness::with_lua(
            &format!("bone.config.compact = {{ keep = {keep}, limit = 200000000 }}; bone.config.providers.x.compact_limit = 1"),
            steps,
        ).await;
        h.start("q1").await;
        if keep == 0 {
            assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
            h.until::<TurnFinished>().await;
        } else {
            h.until::<TurnFinished>().await;
            h.start("q2").await;
            assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
            h.until::<TurnFinished>().await;
            let seen = h.last_seen();
            assert_handoff(&seen[0], "SUM");
            assert_eq!(&seen[1..], &[user("q2")]);
        }
        assert!(h.provider.steps.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn provider_limits_follow_the_session_provider() {
    let h = Harness::with_lua(
        r#"bone.config.providers.x.compact_limit = 100000
        bone.config.providers.other = { base_url = "http://other/v1", model = "other", compact_limit = 0 }
        bone.config.providers.inherit = { base_url = "http://inherit/v1", model = "inherit" }
        bone.config.provider = "x""#,
        vec![],
    ).await;
    let rt = h.core.inner.runtime();
    assert_eq!(rt.compact_limit(None, Some(200000000)), Some(100000));
    assert_eq!(rt.compact_limit(Some("other"), Some(200000000)), None);
    assert_eq!(
        rt.compact_limit(Some("inherit"), Some(200000000)),
        Some(200000000)
    );
}

#[tokio::test]
async fn tool_definitions_do_not_inflate_the_estimate() {
    let used = |s: &str| {
        Step::Reply(Completion {
            content: s.into(),
            usage: Some(Usage {
                input_tokens: 100_000,
                output_tokens: 1,
                context_tokens: None,
                cached_tokens: None,
            }),
            ..Default::default()
        })
    };
    let mut h = Harness::with_lua(
        r#"bone.config.compact = { keep = 0, limit = 150000 }
        bone.tool.register { name = "big", description = string.rep("x", 400000),
          run = function() return "" end }"#,
        vec![used("a1"), used("a2")],
    )
    .await;
    h.start("q1").await;
    h.until::<TurnFinished>().await;
    h.start(&"q".repeat(2000)).await;
    h.until::<TurnFinished>().await;
    assert_eq!(h.last_seen().len(), 3, "compacted: {:?}", h.last_seen());
}

#[tokio::test]
async fn a_long_tool_loop_compacts_again_without_a_new_user_message() {
    let mut h = Harness::with_lua(
        r#"bone.config.compact = { keep = 0, limit = 20000 }
        bone.tool.register { name = "look", run = function() return string.rep("x", 100000) end }"#,
        vec![
            calls(&[("c1", "look", json!({}))]),
            text("S1"),
            calls(&[("c2", "look", json!({}))]),
            text("S2"),
            text("done"),
        ],
    )
    .await;
    h.start("q1").await;
    for _ in 0..2 {
        assert_eq!(h.until::<SessionCompacted>().await.reason, "limit");
    }
    assert_eq!(
        h.until::<TurnFinished>().await.outcome,
        TurnOutcome::Completed
    );
    assert!(h.provider.steps.lock().unwrap().is_empty());
    let seen = h.last_seen();
    assert_eq!(seen.len(), 1, "{seen:#?}");
    let ChatMessage::User { content, .. } = &seen[0] else {
        panic!("not a summary: {seen:?}");
    };
    assert!(
        content.starts_with("Summary of the earlier conversation:\n\nS2"),
        "{content}"
    );
}

const PARALLEL_TOOLS: &str = r#"
log = {}
started = {}
local function slow(name, parallel)
  bone.tool.register { name = name, parallel = parallel, run = function(args)
    log[#log + 1] = "start " .. name
    started[name] = true
    for _ = 1, 1000 do
      if not args.with or started[args.with] then break end
      bone.sleep(10)
    end
    bone.sleep(100)
    log[#log + 1] = "end " .. name
    return name .. " done"
  end }
end
slow("p1", true)
slow("p2", true)
slow("p3", true)
slow("w", false)
bone.tool.register { name = "log", run = function() return table.concat(log, ", ") end }
"#;

fn parallel_steps(together: bool) -> Vec<Step> {
    let with = |other: &str| {
        if together {
            json!({ "with": other })
        } else {
            json!({})
        }
    };
    vec![
        calls(&[
            ("c1", "p1", with("p2")),
            ("c2", "p2", with("p1")),
            ("c3", "w", json!({})),
            ("c4", "p3", json!({})),
        ]),
        calls(&[("c5", "log", json!({}))]),
        text("done"),
    ]
}

#[tokio::test]
async fn read_only_calls_run_together_in_order() {
    let mut h = Harness::with_lua(PARALLEL_TOOLS, parallel_steps(true)).await;
    h.start("go").await;
    let mut seen = Vec::new();
    while seen.len() < 3 {
        let e = h.next().await;
        if e.method == ToolStarted::METHOD {
            seen.push(format!(
                "start {}",
                e.params["call"]["name"].as_str().unwrap()
            ));
        } else if e.method == ToolFinished::METHOD {
            seen.push(format!("end {}", e.params["call_id"].as_str().unwrap()));
        }
    }
    assert_eq!(seen[..2], ["start p1", "start p2"]);
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    let results: Vec<&str> = t[2..6].iter().map(|m| tool_result(m).0).collect();
    assert_eq!(results, ["p1 done", "p2 done", "w done", "p3 done"]);
    let log = tool_result(&t[7]).0;
    assert!(log.starts_with("start p1, start p2, "), "{log}");
    assert!(log.ends_with("start w, end w, start p3, end p3"), "{log}");
}

#[tokio::test]
async fn parallel_calls_can_be_switched_off() {
    let mut h = Harness::with_lua(
        &format!("{PARALLEL_TOOLS}\nbone.config.parallel_tools = false"),
        parallel_steps(false),
    )
    .await;
    h.start("go").await;
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    assert_eq!(
        tool_result(&t[7]).0,
        "start p1, end p1, start p2, end p2, start w, end w, start p3, end p3"
    );
}

#[tokio::test]
async fn sessions_can_be_renamed_and_deleted() {
    let mut h = Harness::new(vec![text("a1"), text("a2"), Step::Hang("…".into())]).await;
    for q in ["q1", "q2"] {
        h.start(q).await;
        h.until::<TurnFinished>().await;
    }
    let sid = h.session_id.clone();

    let info = h
        .call::<SessionSet>(SessionSetParams {
            session_id: sid.clone(),
            title: Some("  Typo hunt ".into()),
            pinned: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(info.title.as_deref(), Some("Typo hunt"));
    assert_eq!(h.until::<SessionChanged>().await, info);
    let store = crate::session::SessionStore::new(h._data.path());
    let listed = &store.list().unwrap()[0];
    assert_eq!(
        (listed.title.as_deref(), listed.pinned),
        (Some("Typo hunt"), true)
    );

    let msgs = |id: &str| SessionRef {
        session_id: id.to_owned(),
    };
    h.start("busy").await;
    h.until::<MessageDelta>().await;
    let e = h.call::<SessionDelete>(msgs(&sid)).await.unwrap_err();
    assert_eq!(e.code, RpcError::BUSY);
    h.cancel().await;
    h.until::<TurnFinished>().await;
    h.call::<SessionDelete>(msgs(&sid)).await.unwrap();
    assert_eq!(h.until::<SessionDeleted>().await.session_id, sid);
    let all = SessionMessagesParams {
        session_id: sid.clone(),
        tail: None,
    };
    assert!(h.call::<SessionMessages>(all).await.is_err());
    assert!(
        !h._data
            .path()
            .join(format!("sessions/{sid}.jsonl"))
            .exists()
    );
    let left: Vec<String> = h
        .call::<SessionList>(Empty {})
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.session_id)
        .collect();
    assert!(left.is_empty());
}

#[tokio::test]
async fn session_active_tracks_all_running_turns_without_disk_access() {
    let mut h = Harness::new(vec![Step::Hang("one".into()), Step::Hang("two".into())]).await;
    let other = h
        .call::<SessionCreate>(SessionCreateParams::default())
        .await
        .unwrap();
    assert!(h.call::<SessionActive>(Empty {}).await.unwrap().is_empty());

    h.start("first").await;
    h.until::<MessageDelta>().await;
    h.call::<TurnStart>(TurnStartParams {
        session_id: other.session_id.clone(),
        text: "second".into(),
        images: Vec::new(),
    })
    .await
    .unwrap();
    h.until::<MessageDelta>().await;

    let sessions = h._data.path().join("sessions");
    let hidden = h._data.path().join("hidden-sessions");
    std::fs::rename(&sessions, &hidden).unwrap();
    let mut active = h.call::<SessionActive>(Empty {}).await.unwrap();
    let mut expected = vec![h.session_id.clone(), other.session_id.clone()];
    active.sort();
    expected.sort();
    assert_eq!(active, expected);
    std::fs::rename(&hidden, &sessions).unwrap();

    h.cancel().await;
    h.until::<TurnFinished>().await;
    assert_eq!(
        h.call::<SessionActive>(Empty {}).await.unwrap(),
        vec![other.session_id.clone()]
    );
    h.call::<TurnCancel>(SessionRef {
        session_id: other.session_id,
    })
    .await
    .unwrap();
    h.until::<TurnFinished>().await;
    assert!(h.call::<SessionActive>(Empty {}).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_message_steered_during_the_last_answer_still_gets_one() {
    let tool_gate = FileGate::new();
    let (answer_gate, first_answer) = gated("first answer");
    let mut h = Harness::with_lua(
        &format!(
            r#"bone.tool.register {{ name = "slow", run = function() {} return "slow done" end }}"#,
            tool_gate.lua_wait()
        ),
        vec![
            calls(&[("c1", "slow", json!({}))]),
            first_answer,
            text("second answer"),
        ],
    )
    .await;
    h.start("go").await;
    h.until::<ToolStarted>().await;
    h.call::<TurnSteer>(TurnSteerParams {
        session_id: h.session_id.clone(),
        text: "also check the README".into(),
        images: Vec::new(),
    })
    .await
    .unwrap();
    tool_gate.open();
    let steered = h.until::<TurnSteered>().await;
    assert_eq!(steered.text, "also check the README");
    h.requests_reach(2).await;
    h.call::<TurnSteer>(TurnSteerParams {
        session_id: h.session_id.clone(),
        text: "and one more thing".into(),
        images: Vec::new(),
    })
    .await
    .unwrap();
    answer_gate.notify_one();
    h.until::<TurnFinished>().await;
    let t = h.transcript().await;
    let texts: Vec<String> = t
        .iter()
        .map(|m| match m {
            ChatMessage::User { content, .. } => format!("user: {content}"),
            ChatMessage::Assistant { content, .. } => format!("assistant: {content}"),
            ChatMessage::Tool { content, .. } => format!("tool: {content}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        texts,
        [
            "user: go",
            "assistant: ",
            "tool: slow done",
            "user: also check the README",
            "assistant: first answer",
            "user: and one more thing",
            "assistant: second answer"
        ]
    );
    assert_eq!(
        t[3],
        ChatMessage::User {
            content: "also check the README".into(),
            images: Vec::new(),
            source: None,
        }
    );
    assert_eq!(h.provider.seen.lock().unwrap()[1].last(), Some(&t[3]));
    let e = h
        .call::<TurnSteer>(TurnSteerParams {
            session_id: h.session_id.clone(),
            text: "late".into(),
            images: Vec::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code, RpcError::INVALID_PARAMS, "{e:?}");
}

impl Harness {
    async fn queue(&self, text: &str, mode: QueueMode) -> QueueAddResult {
        self.call::<QueueAdd>(QueueAddParams {
            session_id: self.session_id.clone(),
            text: text.into(),
            mode,
            images: Vec::new(),
        })
        .await
        .unwrap()
    }

    fn queued_texts(&self) -> Vec<String> {
        let s = self.core.inner.sessions.get(&self.session_id).unwrap();
        let s = s.lock().unwrap();
        s.queue.iter().map(|q| q.text.clone()).collect()
    }

    async fn turns(&mut self, n: usize) -> Vec<(String, TurnOutcome)> {
        let mut out = Vec::new();
        let mut text = String::new();
        while out.len() < n {
            let e = self.next().await;
            if let Some(Ok(p)) = e.parse_as::<TurnStarted>() {
                text = p.text;
            } else if let Some(Ok(p)) = e.parse_as::<TurnFinished>() {
                out.push((text.clone(), p.outcome));
            }
        }
        out
    }
}

#[tokio::test]
async fn queued_messages_run_one_turn_each_in_order() {
    let (gate, a1) = gated("a1");
    let mut h = Harness::new(vec![a1, text("a2"), Step::Fail("boom".into()), text("a4")]).await;
    let first = h.queue("one", QueueMode::Next).await;
    assert!(first.turn_id.is_some() && first.id.is_none());
    let second = h.queue("two", QueueMode::Next).await;
    assert!(second.id.is_some());
    h.queue("three", QueueMode::Next).await;
    h.queue("four", QueueMode::Next).await;
    gate.notify_one();
    let changed = h.until::<QueueChanged>().await;
    assert_eq!(changed.items.len(), 1);
    let turns = h.turns(4).await;
    let texts: Vec<&str> = turns.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(texts, ["one", "two", "three", "four"]);
    assert!(matches!(turns[2].1, TurnOutcome::Failed { .. }));
    assert!(h.queued_texts().is_empty());
}

#[tokio::test]
async fn a_cancelled_turn_pauses_the_queue_until_resumed() {
    let mut h = Harness::new(vec![Step::Hang("…".into()), text("after")]).await;
    h.queue("first", QueueMode::Next).await;
    h.until::<MessageDelta>().await;
    h.queue("steered", QueueMode::Steer).await;
    h.queue("second", QueueMode::Next).await;
    h.cancel().await;
    h.until::<TurnFinished>().await;
    let state = h
        .call::<SessionMessages>(SessionMessagesParams {
            session_id: h.session_id.clone(),
            tail: None,
        })
        .await
        .unwrap();
    assert!(state.queue_paused);
    assert_eq!(
        state
            .queue
            .iter()
            .map(|q| (q.text.as_str(), q.mode))
            .collect::<Vec<_>>(),
        [("steered", QueueMode::Next), ("second", QueueMode::Next)]
    );
    let second = state.queue[1].id;
    let steered = state.queue[0].id;
    let r = |id| QueueItemRef {
        session_id: h.session_id.clone(),
        id,
    };
    h.call::<QueueUpdate>(QueueUpdateParams {
        session_id: h.session_id.clone(),
        id: second,
        text: Some("second, edited".into()),
        mode: None,
        images: None,
    })
    .await
    .unwrap();
    h.call::<QueueMove>(QueueMoveParams {
        session_id: h.session_id.clone(),
        id: second,
        to: 0,
    })
    .await
    .unwrap();
    h.call::<QueueRemove>(r(steered)).await.unwrap();
    assert!(h.call::<QueueRemove>(r(99)).await.is_err());
    assert_eq!(h.queued_texts(), ["second, edited"]);
    h.call::<QueueResume>(SessionRef {
        session_id: h.session_id.clone(),
    })
    .await
    .unwrap();
    let turns = h.turns(1).await;
    assert_eq!(turns[0].0, "second, edited");
    assert!(h.queued_texts().is_empty());
}

#[tokio::test]
async fn the_queue_survives_a_restart() {
    let mut h = Harness::new(vec![Step::Hang("…".into())]).await;
    h.queue("running", QueueMode::Next).await;
    h.until::<MessageDelta>().await;
    let previous = h.queue("later", QueueMode::Next).await.id.unwrap();
    let path = h
        ._data
        .path()
        .join(format!("sessions/{}.queue.json", h.session_id));
    assert!(path.is_file());
    let store = crate::session::SessionStore::new(h._data.path());
    {
        let s = store.get(&h.session_id).unwrap();
        let s = s.lock().unwrap();
        assert_eq!(s.queue[0].text, "later");
        assert!(s.queue_paused);
    }
    h.call::<QueueClear>(SessionRef {
        session_id: h.session_id.clone(),
    })
    .await
    .unwrap();
    let fresh = crate::session::SessionStore::new(h._data.path());
    let session = fresh.get(&h.session_id).unwrap();
    let mut s = session.lock().unwrap();
    assert!(s.queue.is_empty());
    assert!(s.enqueue_with_images("new".into(), QueueMode::Next, Vec::new(), None) > previous);
}

#[tokio::test]
async fn accepted_queue_changes_report_persistence_failures_without_rejecting() {
    let mut h = Harness::new(vec![Step::Hang("…".into())]).await;
    h.queue("running", QueueMode::Next).await;
    h.until::<MessageDelta>().await;
    let path = h
        ._data
        .path()
        .join(format!("sessions/{}.queue.json", h.session_id));
    std::fs::create_dir(&path).unwrap();
    h.queue("later", QueueMode::Next).await;
    let changed = h.until::<QueueChanged>().await;
    assert!(changed.error.unwrap().starts_with("Could not save queue:"));
    assert!(!changed.paused);
    assert_eq!(h.queued_texts(), ["later"]);
    std::fs::remove_dir(&path).unwrap();
    let session = h.core.inner.sessions.get(&h.session_id).unwrap();
    session.lock().unwrap().save_queue().unwrap();
    let fresh = crate::session::SessionStore::new(h._data.path());
    let session = fresh.get(&h.session_id).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    {
        let mut s = session.lock().unwrap();
        s.queue.clear();
        assert!(s.save_queue().is_err());
    }
    drop(session);
    for _ in 0..8 {
        fresh.create("/more".into()).unwrap();
    }
    let session = fresh.get(&h.session_id).unwrap();
    assert!(session.lock().unwrap().queue.is_empty());
    std::fs::remove_dir(&path).unwrap();
}

#[tokio::test]
async fn queue_add_hooks_rewrite_or_refuse() {
    let mut h = Harness::with_lua(
        r#"bone.hook("queue_add", function(ev)
             if ev.text == "no" then return { deny = "not that" } end
             return { text = ev.text .. "!", mode = "next" }
           end)"#,
        vec![Step::Hang("…".into())],
    )
    .await;
    h.queue("go", QueueMode::Steer).await;
    h.until::<TurnStarted>().await;
    h.queue("more", QueueMode::Steer).await;
    let state = h
        .call::<SessionMessages>(SessionMessagesParams {
            session_id: h.session_id.clone(),
            tail: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (state.queue[0].text.as_str(), state.queue[0].mode),
        ("more!", QueueMode::Next)
    );
    let e = h
        .call::<QueueAdd>(QueueAddParams {
            session_id: h.session_id.clone(),
            text: "no".into(),
            mode: QueueMode::Next,
            images: Vec::new(),
        })
        .await
        .unwrap_err();
    assert!(e.message.contains("not that"));
}

#[tokio::test]
async fn core_lua_can_queue_messages() {
    let mut h = Harness::with_lua(
        r#"bone.hook("turn_end", function(ev)
             if not queued then
               queued = true
               bone.queue.add(ev.session_id, "follow up", "next", nil, "job")
             end
           end)
           bone.tool.register { name = "peek", run = function(_, ctx)
             return #bone.queue.list(ctx.session_id)
           end }"#,
        vec![
            text("first"),
            calls(&[("c1", "peek", json!({}))]),
            text("second"),
        ],
    )
    .await;
    h.start("go").await;
    let turns = h.turns(2).await;
    assert_eq!(turns[1].0, "follow up");
    let transcript = h.transcript().await;
    assert!(matches!(&transcript[2], ChatMessage::User { source: Some(s), .. } if s == "job"));
    assert_eq!(tool_result(&transcript[4]).0, "0");
}

#[tokio::test]
async fn tool_events_carry_timing_and_live_output() {
    let mut h = Harness::with_lua(
        "",
        vec![
            calls(&[(
                "c1",
                "shell",
                json!({"command": "printf 'a\\n'; sleep 0.2; printf 'b\\n'"}),
            )]),
            text("done"),
        ],
    )
    .await;
    h.start("go").await;
    let started = h.until::<ToolStarted>().await;
    assert!(started.started_at.is_some_and(|t| t > 1_700_000_000_000));
    let mut live = String::new();
    let finished = loop {
        let e = h.next().await;
        if let Some(Ok(o)) = Event::parse_as::<ToolOutput>(&e) {
            assert_eq!(o.call_id, "c1");
            live.push_str(&o.text);
        } else if let Some(Ok(f)) = Event::parse_as::<ToolFinished>(&e) {
            break f;
        }
    };
    assert_eq!(live, "a\nb\n");
    assert!(
        finished.duration_ms.is_some_and(|d| d >= 150),
        "{:?}",
        finished.duration_ms
    );
    let timing = h.until::<TurnFinished>().await.timing.unwrap();
    assert!(timing.duration_ms >= finished.duration_ms.unwrap());
    let all = SessionMessagesParams {
        session_id: h.session_id.clone(),
        tail: None,
    };
    let loaded = h.call::<SessionMessages>(all).await.unwrap();
    assert_eq!(loaded.turn_times, [(1, timing)].into());
    let fresh = crate::session::SessionStore::new(h._data.path());
    let s = fresh.get(&h.session_id).unwrap();
    assert_eq!(s.lock().unwrap().turn_ends[0].timing, timing);
}

#[tokio::test]
async fn settings_choose_the_model_and_are_saved_for_every_client() {
    let mut h = Harness::with_lua(
        r#"bone.config.providers.y = { base_url = "http://unused", model = "y1" }
           bone.config.provider = "x"
           bone.tool.register { name = "probe_" .. tostring(bone.settings.get("probe.word")),
             run = function() return "" end }"#,
        vec![],
    )
    .await;
    let current = |h: &Harness| -> (String, String) {
        let m = h.core.inner.runtime().model_list(None);
        let c = m.iter().find(|m| m.current).unwrap();
        (c.name.clone(), c.model.clone())
    };
    assert_eq!(current(&h), ("x".into(), "m".into()));
    assert_eq!(
        h.core.handle(SettingsGet::METHOD, None).await.unwrap(),
        json!({})
    );

    let all = h
        .core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "providers.x.model", "value": "m2" })),
        )
        .await
        .unwrap();
    assert_eq!(all, json!({ "providers": { "x": { "model": "m2" } } }));
    let changed = h.until::<SettingsChanged>().await;
    assert_eq!(
        (changed.path.as_str(), &changed.value),
        ("providers.x.model", &json!("m2"))
    );
    assert_eq!(current(&h), ("x".into(), "m2".into()));
    h.core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "provider", "value": "y" })),
        )
        .await
        .unwrap();
    assert_eq!(current(&h), ("y".into(), "y1".into()));
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(h._data.path().join("settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        file,
        json!({ "provider": "y", "providers": { "x": { "model": "m2" } } })
    );

    let e = h
        .core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "provider", "value": "nope" })),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("no provider \"nope\""), "{e:?}");
    h.write_core_lua("error('broken')");
    let e = h
        .core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "provider", "value": "x" })),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, RpcError::INVALID_PARAMS, "{e:?}");
    assert_eq!(
        h.core.handle(SettingsGet::METHOD, None).await.unwrap()["provider"],
        json!("y")
    );

    h.core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "probe.word", "value": "hi" })),
        )
        .await
        .unwrap();
    h.write_core_lua(
        r#"bone.tool.register { name = "probe_" .. tostring(bone.settings.get("probe.word")),
             run = function() return "" end }"#,
    );
    h.core.reload().await.unwrap();
    assert!(
        h.tool_names().contains(&"probe_hi".to_owned()),
        "{:?}",
        h.tool_names()
    );
    h.core
        .handle(SettingsReset::METHOD, Some(json!({ "path": "probe.word" })))
        .await
        .unwrap();
    assert!(
        h.core
            .handle(SettingsGet::METHOD, None)
            .await
            .unwrap()
            .get("probe")
            .is_none()
    );
}

#[tokio::test]
async fn a_broken_settings_file_is_never_overwritten() {
    let h = Harness::with_lua("", vec![]).await;
    std::fs::write(h._data.path().join("settings.json"), "{ not json").unwrap();
    *h.core.inner.settings.lock().unwrap() = crate::settings::load(h._data.path());
    let e = h
        .core
        .handle(
            SettingsSet::METHOD,
            Some(json!({ "path": "a.b", "value": 1 })),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("fix or remove it"), "{e:?}");
    assert_eq!(
        std::fs::read_to_string(h._data.path().join("settings.json")).unwrap(),
        "{ not json"
    );
}

#[tokio::test]
async fn core_plugins_switched_off_in_settings_stay_off() {
    let data = tempfile::tempdir().unwrap();
    let p = data.path().join("plugins/quiet");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(
        p.join("core.lua"),
        r#"bone.tool.register { name = "quiet_tool", run = function() return "" end }"#,
    )
    .unwrap();
    std::fs::write(
        data.path().join("core.lua"),
        r#"bone.config.providers.x = { base_url = "http://unused", model = "m" }"#,
    )
    .unwrap();
    std::fs::write(
        data.path().join("settings.json"),
        r#"{ "plugins": { "disabled": ["quiet"] } }"#,
    )
    .unwrap();
    let loaded = crate::scripting::load_with(data.path(), &|_| None).unwrap();
    assert!(!loaded.tools.iter().any(|t| t.name == "quiet_tool"));
    assert!(loaded.options.disabled.contains("quiet"));
}

#[tokio::test]
async fn providers_list_models_to_switch_between() {
    let h = Harness::with_lua(
        r#"bone.config.providers.y = { base_url = "http://unused", model = "y1", models = { "y2", "y1", "y2" } }
           bone.config.providers.z = { base_url = "http://unused", model = "z1", models = {} }
           bone.config.provider = "y""#,
        vec![],
    )
    .await;
    let models = |h: &Harness, name: &str| -> Vec<String> {
        let list = h.core.inner.runtime().model_list(None);
        list.into_iter().find(|m| m.name == name).unwrap().models
    };
    async fn set(h: &Harness, path: &str, value: Value) -> Result<Value, RpcError> {
        h.core
            .handle(
                SettingsSet::METHOD,
                Some(json!({ "path": path, "value": value })),
            )
            .await
    }
    assert_eq!(models(&h, "y"), ["y2", "y1"]);
    assert_eq!(models(&h, "z"), ["z1"]);
    assert_eq!(models(&h, "x"), ["m"]);

    set(&h, "providers.y.models", json!(["a", "b"]))
        .await
        .unwrap();
    assert_eq!(models(&h, "y"), ["y1", "a", "b"]);
    set(&h, "providers.y.model", json!("b")).await.unwrap();
    assert_eq!(models(&h, "y"), ["a", "b"]);
    for bad in [json!("a"), json!([1]), json!([""]), json!([" "])] {
        let e = set(&h, "providers.y.models", bad.clone())
            .await
            .unwrap_err();
        assert!(e.message.contains("list of model names"), "{bad}: {e:?}");
    }
    let pinned = h
        .core
        .inner
        .runtime()
        .model_list(Some((Some("y".into()), "old".into())));
    let y = pinned.iter().find(|m| m.name == "y").unwrap();
    assert_eq!(
        (y.model.as_str(), &y.models[..]),
        ("old", &["old", "a", "b"].map(String::from)[..])
    );
    set(&h, "providers.y.models", Value::Null).await.unwrap();
    assert_eq!(models(&h, "y"), ["b", "y2", "y1"]);
    set(
        &h,
        "providers.w",
        json!({ "base_url": "http://w/v1", "model": "w1", "models": ["w1", "w2"] }),
    )
    .await
    .unwrap();
    assert_eq!(models(&h, "w"), ["w1", "w2"]);
    let e = set(
        &h,
        "providers.v",
        json!({ "base_url": "http://v/v1", "model": "v1", "models": "v2" }),
    )
    .await
    .unwrap_err();
    assert!(e.message.contains("list of model names"), "{e:?}");
}

#[tokio::test]
async fn model_use_switches_provider_model_and_list_in_one_change() {
    let h = Harness::with_lua(
        r#"bone.config.providers.y = { base_url = "http://unused", model = "y1", models = { "y1", "y2" } }
           bone.config.provider = "x""#,
        vec![],
    )
    .await;
    async fn use_model(h: &Harness, params: Value) -> Result<Value, RpcError> {
        h.core.handle(ModelUse::METHOD, Some(params)).await
    }
    let saved = |h: &Harness| -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(h._data.path().join("settings.json")).unwrap(),
        )
        .unwrap()
    };
    use_model(&h, json!({ "provider": "y", "model": "y2" }))
        .await
        .unwrap();
    assert_eq!(
        saved(&h),
        json!({ "provider": "y", "providers": { "y": { "model": "y2" } } })
    );
    use_model(&h, json!({ "model": "y3" })).await.unwrap();
    assert_eq!(
        saved(&h)["providers"]["y"],
        json!({ "model": "y3", "models": ["y1", "y2", "y3"] })
    );
    let sid = h.session_id.clone();
    use_model(&h, json!({ "session_id": sid, "model": "y1" }))
        .await
        .unwrap();
    use_model(&h, json!({ "provider": "x", "model": "m" }))
        .await
        .unwrap();
    let list = h
        .core
        .handle(ModelList::METHOD, Some(json!({ "session_id": sid })))
        .await
        .unwrap();
    let current = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["current"] == true)
        .unwrap();
    assert_eq!(
        (&current["name"], &current["model"]),
        (&json!("y"), &json!("y1"))
    );
    for (bad, want) in [
        (
            json!({ "provider": "nope", "model": "m" }),
            "no provider \"nope\"",
        ),
        (json!({ "model": " " }), "which model?"),
    ] {
        let e = use_model(&h, bad).await.unwrap_err();
        assert!(e.message.contains(want), "{e:?}");
    }
}

#[tokio::test]
async fn providers_and_keys_from_settings_and_secrets() {
    let h = Harness::with_lua("", vec![]).await;
    async fn set_on(core: &Core, path: &str, value: Value) -> Result<Value, RpcError> {
        core.handle(
            SettingsSet::METHOD,
            Some(json!({ "path": path, "value": value })),
        )
        .await
    }
    set_on(
        &h.core,
        "providers.local",
        json!({ "base_url": "http://localhost:8080/v1", "model": "small", "compact_limit": 0 }),
    )
    .await
    .unwrap();
    set_on(&h.core, "provider", json!("local")).await.unwrap();
    let models = h.core.inner.runtime().model_list(None);
    let local = models.iter().find(|m| m.name == "local").unwrap();
    assert!(local.current && local.model == "small" && local.added);
    assert_eq!(local.compact_limit, Some(0));
    for (v, want) in [
        (json!({ "base_url": "http://x" }), "needs a model"),
        (json!({ "model": "m" }), "needs a base_url"),
        (
            json!({ "base_url": "http://x", "model": "m", "api_key": "k" }),
            "secrets.json",
        ),
    ] {
        let e = set_on(&h.core, "providers.bad", v).await.unwrap_err();
        assert!(e.message.contains(want), "{want}: {e:?}");
    }

    let names = h
        .core
        .handle(
            SecretsSet::METHOD,
            Some(json!({ "provider": "local", "key": "sk-1" })),
        )
        .await
        .unwrap();
    assert_eq!(names, json!(["local"]));
    #[cfg(unix)]
    let path = h._data.path().join("secrets.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        h.core.inner.runtime().models["local"].api_key.as_deref(),
        Some("sk-1")
    );
    let list = h.core.handle(SecretsList::METHOD, None).await.unwrap();
    assert_eq!(list, json!(["local"]));
    assert!(
        !h.core
            .handle(SettingsGet::METHOD, None)
            .await
            .unwrap()
            .to_string()
            .contains("sk-1")
    );
    h.core
        .handle(
            SecretsSet::METHOD,
            Some(json!({ "provider": "local", "key": null })),
        )
        .await
        .unwrap();
    assert_eq!(h.core.inner.runtime().models["local"].api_key, None);

    h.write_core_lua(
        r#"bone.config.providers["local"] = { base_url = "http://mine", model = "mine" }"#,
    );
    h.core.reload().await.unwrap();
    {
        let rt = h.core.inner.runtime();
        let p = &rt.models["local"];
        assert_eq!(
            (p.model.as_str(), p.base_url.as_str()),
            ("small", "http://localhost:8080/v1")
        );
        assert!(!rt.settings_providers.contains("local"));
    }
    h.core
        .handle(
            SettingsReset::METHOD,
            Some(json!({ "path": "providers.local" })),
        )
        .await
        .unwrap();
    assert_eq!(h.core.inner.runtime().models["local"].model, "mine");
    set_on(&h.core, "providers.local.reasoning_effort", json!("high"))
        .await
        .unwrap();
    set_on(&h.core, "providers.local.stream_usage", json!(false))
        .await
        .unwrap();
    set_on(&h.core, "providers.local.compact_limit", json!(100000))
        .await
        .unwrap();
    let info = h.core.inner.runtime().model_list(None);
    let local = info.iter().find(|m| m.name == "local").unwrap();
    assert_eq!(
        (
            local.reasoning_effort.as_deref(),
            local.stream_usage,
            local.compact_limit,
            local.added
        ),
        (Some("high"), false, Some(100000), false)
    );
    assert!(
        set_on(&h.core, "providers.local.colour", json!("red"))
            .await
            .is_err()
    );
}

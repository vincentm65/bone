#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::sync::{Arc, Mutex};

use bone_testkit::{Bone, Gate, Gui, Reply, Setup, json};

const ASK_FIRST: &str = r#"
bone.hook("tool_call", function(ev)
  local answer = bone.ask({ title = "Allow " .. ev.name .. "?", options = { "allow", "deny" } })
  if answer ~= "allow" then return { deny = "The user denied this tool call." } end
end)
"#;

const TUI_POPUP: &str = r#"
bone.on("ask/requested", function(ev)
  local popup
  popup = bone.ui.popup({ lines = { ev.question.title }, guard = 0,
    keys = { y = function()
      bone.request("ask/respond", { ask_id = ev.ask_id, answer = "allow" })
      bone.ui.close(popup)
    end } })
  bone.on("ask/resolved", function(r)
    if r.ask_id == ev.ask_id then bone.ui.close(popup) end
  end)
end)
"#;

fn base() -> Setup {
    Bone::setup().config_file("gui-library", "standard\n")
}

fn shell(command: &str) -> Reply {
    Reply::call("shell", json!({ "command": command }))
}

fn session_of(gui: &Gui) -> String {
    let state = gui.state();
    state.chats[state.current].session_id().unwrap().to_owned()
}

async fn finished(gui: &mut Gui, text: &str) {
    gui.wait_state(&format!("{text:?} and an idle GUI"), |g| {
        g.transcript().contains(text) && !g.running()
    })
    .await;
}

fn lagged(gui: &mut Gui) {
    gui.inner().gui.handle_event(&bone_proto::client::Event {
        method: "session/updated".into(),
        params: Some(json!({ "session_id": "", "reason": "lagged" })),
    });
}

fn add_stale_notice(gui: &mut Gui) {
    let state = &mut gui.inner().gui;
    let cur = state.current;
    state.chats[cur].notice("stale".into(), false);
}

#[tokio::test(flavor = "multi_thread")]
async fn both_clients_drive_one_session() {
    let bone = base()
        .reply(Reply::text("hi gui"))
        .reply(Reply::text("hi tui"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    let mut tui = bone.tui_sized(100, 30).await;

    gui.send("hello from gui");
    finished(&mut gui, "hi gui").await;
    let id = session_of(&gui);

    tui.inner().open_session(id.clone());
    tui.wait_until("the TUI to attach", |s| {
        s.contains("hello from gui") && s.contains("hi gui")
    })
    .await;

    tui.send("hello from tui");
    gui.wait_state("the GUI to see the TUI's turn", |g| {
        let t = g.transcript();
        t.contains("hello from tui") && t.contains("hi tui") && !g.running()
    })
    .await;
    tui.wait_text("hi tui").await;
    assert_eq!(session_of(&gui), id);

    let sent = bone.model.requests();
    assert_eq!(sent.len(), 2);
    let second = sent[1].to_string();
    assert!(second.contains("hello from gui"), "{second}");
    assert!(second.contains("hello from tui"), "{second}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_running_command_shows_what_it_is_for() {
    let answer = Gate::new();
    let bone = base()
        .reply(shell("echo ready"))
        .reply(Reply::call(
            "shell",
            json!({
                "command": "until [ -e gate ]; do sleep 0.02; done",
                "description": "Checking all files",
            }),
        ))
        .reply(Reply::text("all done").held_by(&answer))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.send("go");
    let screen = gui.wait_text("Checking all files").await;
    assert!(!screen.contains("until ["), "{screen}");
    assert!(screen.contains("echo ready"), "{screen}");
    std::fs::write(bone.work_path("gate"), "").unwrap();
    let screen = gui.wait_text("Ran 2 shell commands").await;
    assert!(!screen.contains("Checking all files"), "{screen}");
    let open = "require('bone.tool_display').activity(bone.chat.items({ kind = 'tool' }), function(t) return not t.done end).open";
    assert_eq!(gui.eval(open), "true");
    answer.open();
    finished(&mut gui, "all done").await;
    assert_eq!(gui.eval(open), "false");
}

const MARKS: &str = r#"
function marks()
  local icons, tools = require("bone.nodes.icons"), require("bone.desktop.tools")
  local real, seen = icons.node, {}
  icons.node = function(name, o)
    if name == "close" or name == "check" or name == "stop" then seen[#seen + 1] = name end
    return real(name, o)
  end
  for _, t in ipairs(bone.chat.items({ kind = "tool", full = true })) do tools.view(t, { width = 800 }) end
  icons.node = real
  return table.concat(seen, " ")
end
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_exits_non_zero_counts_as_failed() {
    let next = Gate::new();
    let bone = base()
        .reply(shell("echo broken; exit 3"))
        .reply(shell("echo fine").held_by(&next))
        .reply(Reply::text("all done"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua(MARKS);
    gui.send("go");
    gui.wait_text("Ran echo broken; exit 3, 1 failed").await;
    next.open();
    finished(&mut gui, "all done").await;
    gui.wait_text("Ran 2 shell commands, 1 failed").await;
    assert_eq!(gui.eval("marks()"), "check");

    gui.click_text("Ran 2 shell commands");
    gui.wait_text("exit 3").await;
    assert_eq!(gui.eval("marks()"), "check close check");

    for detail in ["rows", "full"] {
        gui.lua(&format!("bone.o.tool_detail = '{detail}'"));
        let screen = gui.wait_gone("1 failed").await;
        assert!(screen.contains("exit 3"), "{detail}: {screen}");
        assert_eq!(gui.eval("marks()"), "close check", "{detail}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_where_every_command_failed_has_a_cross() {
    let bone = base()
        .reply(shell("echo broken; exit 3"))
        .reply(Reply::text("one failed"))
        .reply(shell("exit 4"))
        .reply(shell("exit 5"))
        .reply(Reply::text("both failed"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua(MARKS);
    gui.send("go");
    finished(&mut gui, "one failed").await;
    gui.wait_text("Ran echo broken; exit 3, 1 failed").await;
    assert_eq!(gui.eval("marks()"), "close");

    gui.send("again");
    finished(&mut gui, "both failed").await;
    gui.wait_text("Ran 2 shell commands, 2 failed").await;
    assert_eq!(gui.eval("marks()"), "close close");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn stopped_cut_off_and_failed_calls_are_told_apart() {
    let mut bone = base()
        .reply(shell("until [ -e g1 ]; do sleep 0.02; done"))
        .reply(
            Reply::call(
                "edit_file",
                json!({"path": "missing.rs", "edits": [{"old_string": "a", "new_string": "b"}]}),
            )
            .and_call(
                "shell",
                json!({ "command": "until [ -e g2 ]; do sleep 0.02; done" }),
            ),
        )
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua(MARKS);
    gui.send("go");
    gui.wait_text("Running until [ -e g1 ]").await;
    gui.lua("bone.request('turn/cancel', { session_id = bone.chat.session().session_id })");
    gui.wait_text("Ran until [ -e g1 ]; do sleep 0.02; done, 1 stopped")
        .await;
    assert_eq!(gui.eval("marks()"), "stop");

    gui.send("again");
    gui.wait_text("Running until [ -e g2 ]").await;
    gui.wait_text("Edited missing.rs, 1 failed").await;
    let session = session_of(&gui);
    drop(gui);
    bone.restart();

    let mut gui = bone.gui().await;
    gui.lua(MARKS);
    gui.inner().gui.open_session(session, true);
    let screen = gui
        .wait_text("edited missing.rs, 1 failed, 1 interrupted")
        .await;
    assert!(screen.contains("done, 1 stopped"), "{screen}");
    assert!(!screen.contains("Running"), "{screen}");
    assert_eq!(gui.eval("marks()"), "stop stop");

    gui.lua("bone.o.tool_detail = 'rows'");
    let screen = gui.wait_text("interrupted").await;
    assert!(screen.contains("stopped"), "{screen}");
    assert!(!screen.contains("Running"), "{screen}");
    assert_eq!(gui.eval("marks()"), "stop close stop");
    std::fs::write(bone.work_path("g2"), "").unwrap();
}

#[cfg(unix)]
fn shows_whole_seconds(screen: &str, label: &str) -> bool {
    screen
        .split_once(label)
        .and_then(|(_, rest)| rest.lines().nth(1)?.strip_suffix('s'))
        .is_some_and(|secs| secs.parse::<u64>().is_ok())
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_background_command_keeps_its_time_when_it_ends() {
    let bone = base()
        .reply(Reply::call(
            "shell",
            json!({ "mode": "start", "command": "until [ -e gate ]; do sleep 0.02; done" }),
        ))
        .reply(Reply::text("started"))
        .reply(Reply::text("it ended"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.send("go");
    gui.wait_until("the time of the running command", |s| {
        shows_whole_seconds(s, "Running until")
    })
    .await;
    std::fs::write(bone.work_path("gate"), "").unwrap();
    finished(&mut gui, "it ended").await;
    let screen = gui.wait_text("Ran until").await;
    assert!(shows_whole_seconds(&screen, "Ran until"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn events_arrive_in_order() {
    let bone = base()
        .reply(shell("echo tool-ran"))
        .reply(Reply::text("all done"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    let mut tui = bone.tui_sized(100, 30).await;
    gui.send("run something");
    gui.wait_state("the tool run and the answer", |g| {
        let t = g.transcript();
        t.contains("Ran echo tool-ran") && t.contains("all done") && !g.running()
    })
    .await;
    let live = gui.transcript();
    let order: Vec<_> = ["run something", "Ran echo tool-ran", "all done"]
        .iter()
        .map(|s| {
            live.find(s)
                .unwrap_or_else(|| panic!("{s} missing:\n{live}"))
        })
        .collect();
    assert!(order.is_sorted(), "out of order:\n{live}");

    tui.settle().await;
    tui.inner().open_session(session_of(&gui));
    let screen = tui
        .wait_until("the TUI to show the finished turn", |s| {
            s.contains("Ran 1 shell command") && s.contains("all done")
        })
        .await;
    assert_eq!(screen.matches("all done").count(), 1, "{screen}");

    add_stale_notice(&mut gui);
    lagged(&mut gui);
    gui.wait_state("the stale notice to go", |g| {
        !g.transcript().contains("stale")
    })
    .await;
    assert_eq!(gui.transcript(), live);
    assert_eq!(bone.model.requests().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_counts_calls_whose_view_gives_a_many_phrase() {
    let bone = base()
        .reply(shell("echo one"))
        .reply(shell("echo two"))
        .reply(shell("echo three"))
        .reply(Reply::text("all done"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua(
        "bone.ui.tool_views.shell = function(item, ctx)
           if ctx.summary then
             return { summary = 'said ' .. item.arguments.command:sub(6), many = 'said %d words' }
           end
         end",
    );
    gui.send("say them");
    finished(&mut gui, "all done").await;
    gui.wait_state("the many phrase", |g| {
        g.transcript().contains("Said 3 words")
    })
    .await;
    assert!(!gui.transcript().contains("said one"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_answered_in_one_client_closes_in_the_other() {
    let bone = base()
        .core_lua(ASK_FIRST)
        .tui_lua(TUI_POPUP)
        .reply(shell("echo allowed"))
        .reply(Reply::text("finished"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    let mut tui = bone.tui_sized(100, 30).await;
    gui.send("needs approval");
    gui.wait_state("the question", |g| !g.asks.is_empty()).await;
    let ask = gui.state().asks.values().next().unwrap().clone();
    assert_eq!(ask.question["title"], "Allow shell?");

    tui.wait_text("Allow shell?").await;
    assert_eq!(tui.context(), "popup");
    tui.press("y");

    gui.wait_state("the question to close", |g| g.asks.is_empty())
        .await;
    finished(&mut gui, "finished").await;
    gui.wait_state("the tool summary", |g| {
        g.transcript().contains("Ran echo allowed")
    })
    .await;
    gui.inner().gui.answer(ask.ask_id, json!("allow"));
    gui.wait_state("an error for the stale answer", |g| {
        g.status.as_ref().is_some_and(|s| s.error)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lagging_gui_reloads_its_chats() {
    let bone = base().reply(Reply::text("first answer")).start().await;
    let mut gui = bone.gui().await;
    gui.send("question");
    finished(&mut gui, "first answer").await;
    let saved = gui.transcript();
    add_stale_notice(&mut gui);
    gui.inner().gui.view.invalidate();
    gui.inner().frame();
    assert!(gui.transcript().contains("stale"));

    lagged(&mut gui);
    gui.wait_state("the stale notice to go", |g| {
        !g.transcript().contains("stale")
    })
    .await;
    assert_eq!(gui.transcript(), saved);
}

#[cfg(unix)]
async fn gui_on(bone: &Bone, sock: &Path) -> Gui {
    let conn = bone_proto::client::connect(sock).await.unwrap();
    let opts = bone.gui_options(Some(sock.to_owned()));
    let ui = bone_gui::Headless::start(conn, opts, 1000.0, 700.0)
        .await
        .unwrap();
    Gui::adopt(ui)
}

#[cfg(unix)]
struct Proxy {
    open: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    to: Arc<Mutex<std::path::PathBuf>>,
}

#[cfg(unix)]
impl Proxy {
    fn start(from: &Path, to: &Path) -> Proxy {
        let listener = tokio::net::UnixListener::bind(from).unwrap();
        let target = Arc::new(Mutex::new(to.to_owned()));
        let open: Arc<Mutex<Vec<_>>> = Arc::default();
        let (tasks, to) = (open.clone(), target.clone());
        tokio::spawn(async move {
            loop {
                let (mut a, _) = listener.accept().await.unwrap();
                let to = to.lock().unwrap().clone();
                let task = tokio::spawn(async move {
                    let Ok(mut b) = tokio::net::UnixStream::connect(&to).await else {
                        return;
                    };
                    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                });
                tasks.lock().unwrap().push(task);
            }
        });
        Proxy { open, to: target }
    }

    fn cut(&self) {
        for task in self.open.lock().unwrap().drain(..) {
            task.abort();
        }
    }

    fn retarget(&self, to: &Path) {
        *self.to.lock().unwrap() = to.to_owned();
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn reconnecting_restores_everything() {
    let bone = base()
        .core_lua(ASK_FIRST)
        .reply(shell("echo approved"))
        .reply(Reply::text("after the steer"))
        .start()
        .await;
    let dir = tempfile::tempdir().unwrap();
    let core_sock = dir.path().join("core.sock");
    let _listener = bone.listen(&core_sock).await;
    let gui_sock = dir.path().join("gui.sock");
    let proxy = Proxy::start(&gui_sock, &core_sock);

    let mut gui = gui_on(&bone, &gui_sock).await;
    let mut tui = bone.tui_sized(100, 30).await;

    gui.send("start a turn");
    gui.wait_state("the question", |g| !g.asks.is_empty()).await;
    let id = session_of(&gui);

    proxy.cut();
    gui.wait_state("the GUI to start reconnecting", |g| {
        g.status
            .as_ref()
            .is_some_and(|s| s.text.contains("reconnecting"))
    })
    .await;
    tui.settle().await;
    tui.inner().open_session(id.clone());
    tui.wait_text("start a turn").await;
    tui.send("steer from tui");
    tui.wait_text("steer from tui").await;

    gui.wait_state("everything to be restored", |g| {
        let c = &g.chats[g.current];
        g.status
            .as_ref()
            .is_some_and(|s| s.text.contains("reconnected"))
            && c.turn.is_some()
            && c.queue.len() == 1
            && !g.asks.is_empty()
            && g.transcript().contains("start a turn")
    })
    .await;
    let state = gui.state();
    assert_eq!(state.chats[state.current].queue[0].text, "steer from tui");

    let ask_id = *gui.state().asks.keys().next().unwrap();
    gui.inner().gui.answer(ask_id, json!("allow"));
    finished(&mut gui, "after the steer").await;
    gui.wait_state("the tool summary and the steer", |g| {
        let t = g.transcript();
        t.contains("Ran echo approved") && t.contains("steer from tui")
    })
    .await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_server_gives_back_the_session() {
    let mut bone = base().reply(Reply::text("first answer")).start().await;
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.sock");
    let task = bone.listen(&first).await;
    let gui_sock = dir.path().join("gui.sock");
    let proxy = Proxy::start(&gui_sock, &first);
    let mut gui = gui_on(&bone, &gui_sock).await;
    gui.send("before the restart");
    finished(&mut gui, "first answer").await;
    let id = session_of(&gui);

    task.abort();
    proxy.cut();
    bone.model.push(Reply::text("after the restart"));
    bone.restart();
    let second = dir.path().join("second.sock");
    let _task = bone.listen(&second).await;
    proxy.retarget(&second);

    gui.wait_state("the GUI to reconnect", |g| {
        g.status
            .as_ref()
            .is_some_and(|s| s.text.contains("reconnected"))
    })
    .await;
    gui.wait_state("the session to come back", |g| {
        g.transcript().contains("first answer")
    })
    .await;
    assert_eq!(session_of(&gui), id);
    assert!(!gui.state().running(), "no turn survives a restart");
    gui.send("and now");
    finished(&mut gui, "after the restart").await;
    let sent = bone.model.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].to_string().contains("before the restart"));
}

const ASYNC_SUBAGENT_TOOL: &str = r#"
bone.tool.register { name = "subagent", run = function(args, ctx)
  local info = assert(bone.session.create({
    title = args.task,
    owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = args.name },
  }))
  assert(bone.queue.add(info.session_id, args.task, "steer"))
  return "started " .. info.session_id
end }
"#;

#[tokio::test(flavor = "multi_thread")]
async fn running_subagents_and_timers_survive_gui_reload_and_reopen() {
    let gate = Gate::new();
    let bone = base()
        .core_lua(ASYNC_SUBAGENT_TOOL)
        .reply(
            Reply::call("subagent", json!({"task": "Audit auth", "name": "alpha"}))
                .and_call("subagent", json!({"task": "Check billing", "name": "beta"}))
                .and_call("subagent", json!({"task": "Inspect logs", "name": "gamma"})),
        )
        .reply(Reply::text("Reply one.").held_by(&gate))
        .reply(Reply::text("Reply two.").held_by(&gate))
        .reply(Reply::text("Reply three.").held_by(&gate))
        .reply(Reply::text("Reply four.").held_by(&gate))
        .start()
        .await;

    let mut gui1 = bone.gui().await;
    gui1.send("launch three");
    gui1.wait_lua(
        "(function() local n = 0 for _, a in ipairs(require('bone.background').rows('agents')) do if a.status == 'running' and a.started_at then n = n + 1 end end return n == 3 end)()",
    )
    .await;
    let parent = session_of(&gui1);
    let parent_started = gui1.eval("tostring(bone.chat.session().turn.started_at)");
    let starts_expr = "(function() local t = {} for _, a in ipairs(require('bone.background').rows('agents')) do t[#t + 1] = a.name .. '=' .. tostring(a.started_at) .. ':' .. tostring(a.status) end table.sort(t) return table.concat(t, ',') end)()";
    let before_starts = gui1.eval(starts_expr);
    let screen = gui1.screen();
    assert!(screen.contains("Agents 3"), "{screen}");

    assert!(gui1.inner().gui.reload_lua());
    gui1.wait_lua(&format!("{starts_expr} == '{before_starts}'"))
        .await;
    assert_eq!(
        gui1.eval("tostring(bone.chat.session().turn.started_at)"),
        parent_started
    );
    let reloaded = gui1.screen();
    assert!(reloaded.contains("Agents 3"), "{reloaded}");

    drop(gui1);

    let mut gui2 = bone.gui().await;
    gui2.wait_lua("#require('bone.chats').jobs() == 3").await;
    gui2.inner().gui.open_session(parent.clone(), true);
    gui2.wait_lua(&format!("{starts_expr} == '{before_starts}'"))
        .await;
    let reopened = gui2
        .wait_until("the GUI tray to paint all three agents", |s| {
            s.contains("Agents 3")
                && s.contains("alpha")
                && s.contains("beta")
                && s.contains("gamma")
        })
        .await;
    assert!(reopened.contains("Agents 3"), "{reopened}");
    assert_eq!(
        gui2.eval("tostring(bone.chat.session().turn.started_at)"),
        parent_started
    );
    assert_eq!(
        gui2.eval(
            "(function() local n = 0 for _, it in ipairs(bone.chat.items({ kind = 'tool' })) do if it.name == 'subagent' then local _, st = require('bone.agents').call_state(it) if st == 'running' then n = n + 1 end end end return n end)()"
        ),
        "3"
    );

    for _ in 0..4 {
        gate.open();
    }
    gui2.wait_lua(
        "(function() local n = 0 for _, a in ipairs(require('bone.background').rows('agents')) do if a.status == 'done' then n = n + 1 end end return n == 3 end)()",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clicking_an_agent_in_the_chat_opens_its_chat() {
    let bone = base()
        .core_lua(ASYNC_SUBAGENT_TOOL)
        .reply(Reply::call(
            "subagent",
            json!({"task": "Audit auth", "name": "alpha"}),
        ))
        .reply(Reply::text("Done here."))
        .reply(Reply::text("Done there."))
        .start()
        .await;

    let mut gui = bone.gui().await;
    gui.send("launch one");
    gui.wait_lua(
        "(function() for _, a in ipairs(require('bone.background').rows('agents')) do if a.status == 'done' then return true end end return false end)()",
    )
    .await;
    let agent = gui.eval("require('bone.background').rows('agents')[1].id");
    gui.click_text("Agent  Audit auth");
    gui.wait_state("the agent's chat to open", |g| {
        g.chats[g.current].session_id() == Some(agent.as_str())
    })
    .await;
}

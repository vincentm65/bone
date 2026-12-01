use std::sync::Arc;

use bone_proto::client::Client;
use bone_proto::methods::*;
use bone_proto::types::{ChatMessage, SessionInfo};
use bone_testkit::{Bone, Gate, Reply, Tui, Value, WAIT, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};

async fn rpc(bone: &Bone) -> Client {
    let (client, _events) = Client::new(bone.server.connect_in_process());
    client.initialize("chat-tests").await.unwrap();
    client
}

async fn sessions(client: &Client) -> Vec<SessionInfo> {
    client.request::<SessionList>(Empty {}).await.unwrap()
}

async fn transcript(client: &Client, id: &str) -> SessionMessagesResult {
    client
        .request::<SessionMessages>(SessionMessagesParams {
            session_id: id.into(),
            tail: None,
        })
        .await
        .unwrap()
}

fn last_user(request: &Value) -> &Value {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .unwrap()
}

struct Feed {
    tx: mpsc::UnboundedSender<Option<String>>,
}

impl Feed {
    fn text(&self, text: &str) {
        self.tx.send(Some(text.into())).unwrap();
    }

    fn finish(&self) {
        self.tx.send(None).unwrap();
    }
}

async fn read_request(sock: &mut TcpStream) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = sock.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..end]).to_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < end + 4 + len {
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        return;
    }
}

async fn streaming_model() -> (String, Feed) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::unbounded_channel::<Option<String>>();
    let rx = Arc::new(Mutex::new(rx));
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let rx = rx.clone();
            tokio::spawn(async move {
                read_request(&mut sock).await;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                let _ = sock.write_all(head.as_bytes()).await;
                let mut rx = rx.lock().await;
                while let Some(Some(text)) = rx.recv().await {
                    let chunk = json!({"choices":[{"delta":{"content": text}}]});
                    if sock
                        .write_all(format!("data: {chunk}\n\n").as_bytes())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let end = json!({"choices":[{"delta":{},"finish_reason":"stop"}]});
                let _ = sock
                    .write_all(format!("data: {end}\n\ndata: [DONE]\n\n").as_bytes())
                    .await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (url, Feed { tx })
}

fn streaming_setup(url: &str) -> bone_testkit::Setup {
    Bone::setup().core_lua(&format!("bone.config.providers.fake.base_url = \"{url}\""))
}

fn saved_sessions(bone: &Bone) -> usize {
    std::fs::read_dir(bone.config_path("sessions"))
        .map(|dir| {
            dir.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
                .count()
        })
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_message_creates_a_session_and_gets_the_reply() {
    let bone = Bone::setup()
        .reply(Reply::text("Hi! Done.").usage(1500, 20))
        .start()
        .await;
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    let screen = tui.wait_text("New session.").await;
    assert!(screen.contains("Message bone…"), "{screen}");
    assert!(sessions(&client).await.is_empty());

    tui.type_text("hello");
    tui.press("alt+enter");
    tui.type_text("there");
    tui.press("enter");
    assert_eq!(tui.prompt_text(), "");
    let screen = tui
        .wait_until("the reply and the usage", |s| {
            s.contains("  Hi! Done.") && s.contains("curr 1.5k") && !s.contains("thinking")
        })
        .await;
    assert!(screen.contains("› hello\n  there"), "{screen}");

    let requests = bone.model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(last_user(&requests[0])["content"], "hello\nthere");
    let all = sessions(&client).await;
    assert_eq!(all.len(), 1);
    assert!(!all[0].incognito);
    assert_eq!(
        std::fs::canonicalize(&all[0].cwd).unwrap(),
        std::fs::canonicalize(bone.work_dir()).unwrap()
    );
    let stored = transcript(&client, &all[0].session_id).await;
    assert!(matches!(
        &stored.messages[..],
        [
            ChatMessage::User { content, .. },
            ChatMessage::Assistant { content: answer, .. },
        ] if content == "hello\nthere" && answer == "Hi! Done."
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_streams_in_with_a_cursor_and_a_thinking_status() {
    let (url, feed) = streaming_model().await;
    let bone = streaming_setup(&url).start().await;
    let mut tui = bone.tui().await;
    tui.send("hello");
    tui.wait_until("the turn to start", |s| {
        s.contains("› hello") && s.contains("thinking")
    })
    .await;
    feed.text("Hi! ");
    tui.wait_text("Hi!▍").await;
    feed.text("Done.");
    tui.wait_text("Hi! Done.▍").await;
    feed.finish();
    let screen = tui
        .wait_until("the turn to finish", |s| {
            s.contains("  Hi! Done.") && !s.contains("▍") && !s.contains("thinking")
        })
        .await;
    assert!(screen.contains("› hello"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_streaming_cursor_marks_only_the_end_of_the_text() {
    let (url, feed) = streaming_model().await;
    let bone = streaming_setup(&url).start().await;
    let mut tui = bone.tui().await;
    tui.send("hello");
    tui.wait_text("thinking").await;
    for (chunk, shown) in [("Intro\n\n```\n```", "Intro"), ("\nNext", "Next▍")] {
        feed.text(chunk);
        tui.wait_until(&format!("{shown:?} with one cursor"), |s| {
            assert!(s.matches('▍').count() <= 1, "{s}");
            s.contains(shown) && s.contains('▍')
        })
        .await;
        tui.settle().await;
        let screen = tui.screen();
        assert_eq!(screen.matches('▍').count(), 1, "{screen}");
    }
    feed.finish();
    tui.wait_gone("▍").await;
}

async fn streamed_draws(tui_lua: &str) -> (i64, i64, i64) {
    let (url, feed) = streaming_model().await;
    let bone = streaming_setup(&url).tui_lua(tui_lua).start().await;
    let mut tui = bone.tui().await;
    tui.send("go");
    feed.text("token-0 ");
    tui.wait_text("token-0").await;
    let before: i64 = tui.eval("RENDERS").parse().unwrap();
    let started = std::time::Instant::now();
    let deltas = 40;
    for n in 1..=deltas {
        feed.text(&format!("token-{n} "));
        tui.settle().await;
        tui.screen();
    }
    tui.wait_text(&format!("token-{deltas}")).await;
    let renders = tui.eval("RENDERS").parse::<i64>().unwrap() - before;
    let windows = 3 + started.elapsed().as_millis() as i64 / 50;
    feed.finish();
    (renders, windows, deltas)
}

const PLAIN_VIEWS: &str = r#"
RENDERS = 0
bone.ui.layout = { "chat" }
bone.ui.views.user = function(item) return { { { item.text, "Normal" } } } end
bone.ui.views.assistant = function(item)
  RENDERS = RENDERS + 1
  return { { { item.text:sub(-12), "Normal" } } }
end
"#;

const COUNTED_VIEWS: &str = r#"
RENDERS = 0
local assistant = bone.ui.views.assistant
bone.ui.views.assistant = function(item, ctx)
  RENDERS = RENDERS + 1
  return assistant(item, ctx)
end
"#;

#[tokio::test(flavor = "multi_thread")]
async fn rapid_streaming_deltas_are_not_drawn_one_by_one() {
    let (renders, windows, deltas) = streamed_draws(PLAIN_VIEWS).await;
    assert!(renders > 0);
    assert!(
        renders <= windows,
        "drew {renders} times for {deltas} deltas in {windows} windows"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "bug: the turn footer (runtime/lua/bone/ui/turn_timing.lua) reads the item it draws, so every delta invalidates the streaming item's cache and the standard UI redraws it for every token"]
async fn the_standard_ui_does_not_draw_every_token_either() {
    let (renders, windows, deltas) = streamed_draws(COUNTED_VIEWS).await;
    assert!(renders > 0);
    assert!(
        renders <= windows,
        "drew {renders} times for {deltas} deltas in {windows} windows"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_session_start_gives_the_text_back() {
    let bone = Bone::setup().start().await;
    std::fs::remove_dir_all(bone.work_dir()).unwrap();
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("keep me");
    let screen = tui.wait_text("cannot create session").await;
    assert!(screen.contains("\u{203a} keep me"), "{screen}");
    assert_eq!(tui.prompt_text(), "keep me");
    assert!(sessions(&client).await.is_empty());
    assert!(bone.model.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_without_a_provider_says_so_in_the_chat() {
    let bone = Bone::setup()
        .no_provider()
        .config_file("settings.json", r#"{ "setup": { "skipped": true } }"#)
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("Connect a model first").await;
    tui.send("hello");
    let screen = tui.wait_text("no model provider is configured").await;
    assert!(screen.contains("\u{203a} hello"), "{screen}");
}

const APPROVALS: &str = r#"
local popups = {}
bone.on("ask/requested", function(ev)
  ASKED = ev.ask_id
  local function answer()
    bone.request("ask/respond", { ask_id = ev.ask_id, answer = "allow" })
    bone.ui.close(popups[ev.ask_id])
  end
  popups[ev.ask_id] = bone.ui.popup({
    lines = { ev.question.title }, keys = { y = answer }, guard = 300,
  })
end)
bone.on("ask/resolved", function(ev)
  if popups[ev.ask_id] then bone.ui.close(popups[ev.ask_id]) end
end)
"#;

const ASK_BEFORE_TOOLS: &str = r#"
bone.hook("tool_call", function(ev)
  local answer = bone.ask({ title = "Allow " .. ev.name .. "?" })
  if answer ~= "allow" then return { deny = "The user denied this tool call." } end
end)
"#;

fn tool_results(request: &Value) -> Vec<String> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_popup_takes_the_keys_and_waits_out_its_guard() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "echo ran-it"})).held_by(&gate))
        .reply(Reply::text("Done."))
        .tui_lua(APPROVALS)
        .core_lua(ASK_BEFORE_TOOLS)
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    tui.type_text("typing");
    gate.open();
    let screen = tui.wait_text("Allow shell?").await;
    assert_eq!(tui.context(), "popup", "{screen}");

    tui.press("y");
    tui.settle().await;
    assert_eq!(tui.context(), "popup");
    assert!(tui.screen().contains("Allow shell?"));
    assert_eq!(bone.model.requests().len(), 1);

    let deadline = tokio::time::Instant::now() + WAIT;
    while tui.context() == "popup" {
        assert!(tokio::time::Instant::now() < deadline, "{}", tui.screen());
        tui.press("y");
        tui.settle().await;
    }
    assert_eq!(tui.prompt_text(), "typing");
    tui.wait_text("Done.").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert!(tool_results(&requests[1])[0].contains("ran-it"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_answered_elsewhere_closes_the_popup() {
    let bone = Bone::setup()
        .reply(Reply::call(
            "write_file",
            json!({"path": "x.txt", "content": "hi"}),
        ))
        .reply(Reply::text("Okay."))
        .tui_lua(APPROVALS)
        .core_lua(ASK_BEFORE_TOOLS)
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.send("write it");
    tui.wait_text("Allow write_file?").await;
    assert_eq!(tui.context(), "popup");
    let ask_id: u64 = tui.eval("ASKED").parse().unwrap();
    let other = rpc(&bone).await;
    assert_eq!(other.request::<AskList>(Empty {}).await.unwrap().len(), 1);
    other
        .request::<AskRespond>(AskRespondParams {
            ask_id,
            answer: json!("deny"),
        })
        .await
        .unwrap();
    tui.wait_gone("Allow write_file?").await;
    assert_eq!(tui.context(), "main");
    tui.wait_text("Okay.").await;
    assert!(!bone.work_path("x.txt").exists());
    let requests = bone.model.requests();
    assert_eq!(
        tool_results(&requests[1]),
        ["The user denied this tool call."]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_cancels_the_turn_then_clears_then_quits() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("late").held_by(&gate))
        .start()
        .await;
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    tui.type_text("draft");
    tui.press("ctrl+c");
    let screen = tui.wait_text("Stopped after").await;
    assert!(!screen.contains("thinking"), "{screen}");
    assert_eq!(tui.prompt_text(), "draft");
    let id = sessions(&client).await[0].session_id.clone();
    assert_eq!(transcript(&client, &id).await.active_turn, None);

    tui.press("ctrl+c");
    assert_eq!(tui.prompt_text(), "");
    assert_eq!(tui.quit(), None);
    tui.press("ctrl+c");
    let screen = tui.screen();
    assert!(screen.contains("Press ctrl+c again to quit"), "{screen}");
    assert_eq!(tui.quit(), None);
    tui.press("ctrl+c");
    assert_eq!(tui.quit(), Some(None));
    assert_eq!(bone.model.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_incognito_chat_creates_an_incognito_session_and_new_leaves_it() {
    let bone = Bone::setup()
        .reply(Reply::text("shh"))
        .reply(Reply::text("public answer"))
        .start()
        .await;
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    let screen = tui.wait_text("New session.").await;
    assert!(!screen.contains("\u{25d0} incognito"), "{screen}");
    tui.send("/incognito");
    tui.wait_text("\u{25d0} incognito").await;
    tui.send("psst");
    tui.wait_text("shh").await;
    let all = sessions(&client).await;
    assert_eq!(all.len(), 1);
    assert!(all[0].incognito);
    assert_eq!(tui.eval("bone.chat.session().incognito"), "true");
    assert_eq!(saved_sessions(&bone), 0);

    tui.send("/new");
    tui.wait_gone("\u{25d0} incognito").await;
    tui.wait_text("New session.").await;
    tui.send("hello");
    tui.wait_text("public answer").await;
    assert_eq!(tui.eval("bone.chat.session().incognito"), "false");
    let all = sessions(&client).await;
    assert_eq!(all.len(), 2);
    assert_eq!(all.iter().filter(|s| s.incognito).count(), 1);
    assert_eq!(saved_sessions(&bone), 1);
    assert_eq!(bone.model.requests().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_opens_the_newest_session_or_the_one_asked_for() {
    let bone = Bone::setup()
        .reply(Reply::text("first answer"))
        .reply(Reply::text("second answer"))
        .start()
        .await;
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    tui.send("first question");
    tui.wait_text("first answer").await;
    tui.send("/new");
    tui.wait_gone("first answer").await;
    tui.send("second question");
    tui.wait_text("second answer").await;
    tui.send("/quit");
    assert_eq!(tui.quit(), Some(None));
    let all = sessions(&client).await;
    assert_eq!(all.len(), 2);
    let first = all
        .iter()
        .find(|s| s.title.as_deref() == Some("first question"))
        .unwrap();

    let mut newest = bone.tui_resuming(None).await;
    let screen = newest.wait_text("second answer").await;
    assert!(screen.contains("\u{203a} second question"), "{screen}");
    assert!(!screen.contains("first question"), "{screen}");

    let mut named = bone.tui_resuming(Some(first.session_id.clone())).await;
    let screen = named.wait_text("first answer").await;
    assert!(screen.contains("\u{203a} first question"), "{screen}");
    assert!(!screen.contains("second"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_from_lua_gets_the_deltas_and_the_answer() {
    let bone = Bone::setup()
        .reply(Reply::text("early answer"))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"PARTS = {}
           bone.model.complete({ prompt = "x" },
             function(d) PARTS[#PARTS + 1] = d.text end,
             function(r) GOT = r.content end)"#,
    );
    tui.wait_lua("GOT ~= nil").await;
    assert_eq!(tui.eval("GOT"), "early answer");
    assert_eq!(tui.eval("table.concat(PARTS)"), "early answer");
    assert_eq!(bone.model.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_and_delete_follow_the_session() {
    let bone = Bone::setup().reply(Reply::text("hi")).start().await;
    let client = rpc(&bone).await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("/rename x");
    tui.wait_text("no messages yet").await;
    tui.send("hello");
    tui.wait_text("  hi").await;
    let id = sessions(&client).await[0].session_id.clone();

    tui.send("/rename Typo hunt");
    tui.wait_text("renamed to Typo hunt").await;
    assert_eq!(
        sessions(&client).await[0].title.as_deref(),
        Some("Typo hunt")
    );
    assert_eq!(tui.eval("bone.chat.session().title"), "Typo hunt");

    client
        .request::<SessionDelete>(SessionRef { session_id: id })
        .await
        .unwrap();
    tui.wait_text("session deleted").await;
    tui.wait_lua("bone.chat.session().new == true").await;
    assert!(sessions(&client).await.is_empty());
}

fn numbered_paragraphs(count: usize) -> String {
    (1..=count)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn visible_lines(screen: &str) -> Vec<u32> {
    screen
        .lines()
        .filter_map(|l| l.trim().strip_prefix("line ")?.parse().ok())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mouse_wheel_scrolls_the_chat_and_the_end_marker_brings_it_back() {
    let bone = Bone::setup()
        .reply(Reply::text(&numbered_paragraphs(30)))
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 12).await;
    tui.send("go");
    let screen = tui.wait_text("Worked for").await;
    assert_eq!(visible_lines(&screen).last(), Some(&30), "{screen}");
    assert!(!screen.contains("[\u{2193} End]"), "{screen}");
    let at = tui.area("chat").unwrap().center();

    tui.wheel(at, true);
    tui.wheel(at, true);
    let screen = tui.screen();
    let up = visible_lines(&screen);
    assert!(!up.is_empty() && *up.last().unwrap() < 30, "{screen}");
    assert!(screen.contains("[\u{2193} End]"), "{screen}");

    tui.wheel(at, true);
    let higher = visible_lines(&tui.screen());
    assert!(higher.last() < up.last(), "{higher:?} {up:?}");

    for _ in 0..3 {
        tui.wheel(at, false);
    }
    let screen = tui.screen();
    assert_eq!(visible_lines(&screen).last(), Some(&30), "{screen}");
    assert!(!screen.contains("[\u{2193} End]"), "{screen}");
}

const SELECTIONS: &str = r#"
COPIED = {}
bone.on("select", function(ev)
  COPIED[#COPIED + 1] = ev.text
  return true
end)
"#;

fn copied(tui: &mut Tui) -> Vec<String> {
    let count: usize = tui.eval("#COPIED").parse().unwrap();
    (1..=count)
        .map(|i| tui.eval(&format!("COPIED[{i}]")))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn dragging_over_chat_text_copies_what_was_covered_once() {
    let bone = Bone::setup()
        .reply(Reply::text("first line\n\nsecond line"))
        .tui_lua(SELECTIONS)
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 12).await;
    tui.send("go");
    tui.wait_text("Worked for").await;
    let (x1, y1) = tui.find_text("first line").unwrap();
    let (x2, y2) = tui.find_text("second line").unwrap();

    tui.click_at(x1 + 7, y1);
    tui.screen();
    assert!(copied(&mut tui).is_empty());

    tui.drag((x1 + 6, y1), (x2 + 5, y2));
    tui.screen();
    tui.screen();
    assert_eq!(copied(&mut tui), ["line\n\nsecond"]);

    tui.type_text("x");
    tui.click_at(x1 + 7, y1);
    tui.screen();
    assert_eq!(copied(&mut tui).len(), 1);
    assert_eq!(tui.prompt_text(), "x");

    tui.drag((x1, y1), (x1 + 4, y1));
    tui.screen();
    assert_eq!(copied(&mut tui), ["line\n\nsecond", "first"]);
}
#[tokio::test(flavor = "multi_thread")]
async fn a_blank_row_separates_the_chat_from_the_prompt() {
    let bone = Bone::setup()
        .reply(Reply::text(&numbered_paragraphs(20)))
        .start()
        .await;
    let mut tui = bone.tui_sized(30, 12).await;
    tui.send("go");
    tui.wait_text("Worked for").await;
    tui.type_text("typing");
    let screen = tui.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let chat = tui.area("chat").unwrap();
    let gap = tui.area("input_gap").unwrap();
    let prompt = tui.area("prompt").unwrap();
    assert_eq!(chat.y + chat.height, gap.y, "{screen}");
    assert_eq!(gap.y + gap.height, prompt.y, "{screen}");
    assert_eq!(gap.height, 1);
    assert_eq!(lines[gap.y as usize], "", "{screen}");
    assert!(
        !lines[gap.y as usize - 1].trim().is_empty(),
        "the chat reaches down to the blank row:\n{screen}"
    );
    let typed = lines.iter().position(|l| l.contains("typing")).unwrap();
    assert!(
        (prompt.y as usize..(prompt.y + prompt.height) as usize).contains(&typed),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_empty_session_hint_is_centered_in_the_chat_beside_a_panel() {
    let bone = Bone::setup().reply(Reply::text("hi")).start().await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"bone.ui.panel.open({ id = "notes", dock = "left", size = 20, lines = { "NOTES" } })"#,
    );
    let hint = "New session. Type a message and press enter.";
    for (width, height) in [(100, 24), (120, 30)] {
        tui.resize(width, height);
        let screen = tui.screen();
        let area = tui.area("chat").unwrap();
        let lines: Vec<&str> = screen.lines().collect();
        let row = lines.iter().position(|l| l.contains(hint)).unwrap();
        assert_eq!(
            row,
            (area.y + (area.height - 2) / 2) as usize,
            "{width}x{height}:\n{screen}"
        );
        let col = lines[row][..lines[row].find(hint).unwrap()].chars().count();
        assert_eq!(
            col,
            area.x as usize + (area.width as usize - hint.len()) / 2,
            "{width}x{height}:\n{screen}"
        );
        assert!(lines[0].contains("NOTES"), "{screen}");
        assert!(!lines[0].contains("New session"), "{screen}");
    }
    tui.send("go");
    tui.wait_gone("New session.").await;
    tui.wait_text("hi").await;
}

const CJK: &str = "\u{65e5}\u{672c}\u{8a9e}";

const TABLE_WIDTHS: &str = r#"(function()
  local md = '| **abcdefghij** | @CJK@ | [link](https://example.com) |\n|---|:---:|---:|\n| z |'
  for _, width in ipairs({ 10, 24, 80 }) do
    local text, bold, header = '', false, false
    for _, row in ipairs(bone.ui.markdown(md, width, '  ')) do
      local n = 0
      for _, s in ipairs(row) do
        n = n + bone.text.width(s[1])
        text = text .. s[1]
        bold = bold or s[2] == 'MdBold'
        header = header or s[2] == 'MdTableHeader'
      end
      assert(n <= width, n .. ' > ' .. width)
    end
    text = text:gsub('%s', ''):gsub('@BAR@', '')
    for ch in ('abcdefghij@CJK@link<https://example.com>z'):gmatch('[%z\1-\127\194-\244][\128-\191]*') do
      local pos = assert(text:find(ch, 1, true), text)
      text = text:sub(1, pos - 1) .. text:sub(pos + #ch)
    end
    assert(text == '', text)
    assert(bold and header)
  end
  return 'ok'
end)()"#;

fn letters(text: &str) -> Vec<char> {
    let mut kept: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    kept.sort();
    kept
}

#[tokio::test(flavor = "multi_thread")]
async fn markdown_tables_wrap_instead_of_clipping() {
    let table = format!(
        "| **abcdefghij** | {CJK} | [link](https://example.com) |\n|---|:---:|---:|\n| z |"
    );
    let bone = Bone::setup().reply(Reply::text(&table)).start().await;
    let mut tui = bone.tui_sized(24, 20).await;
    tui.send("go");
    let screen = tui.wait_text("Worked for").await;
    let table: Vec<&str> = screen
        .lines()
        .skip_while(|l| !l.contains("\u{203a} go"))
        .skip(1)
        .take_while(|l| !l.contains("Worked for"))
        .collect();
    let expected = format!("abcdefghij{CJK}linkhttpsexamplecomz");
    assert_eq!(letters(&table.join("\n")), letters(&expected), "{screen}");
    assert!(table.iter().any(|l| l.contains('\u{2502}')), "{screen}");
    assert!(table.iter().filter(|l| l.contains('\u{2502}')).count() > 3);

    let lua = TABLE_WIDTHS
        .replace("@CJK@", CJK)
        .replace("@BAR@", "\u{2502}");
    assert_eq!(tui.eval(&lua), "ok");
}

fn queued(tui: &mut Tui) -> Vec<(String, String)> {
    tui.eval(
        r#"(function()
          local out = {}
          for _, q in ipairs(bone.chat.items({ kind = 'queued' })) do
            out[#out + 1] = q.text .. '=' .. q.mode
          end
          return table.concat(out, ',')
        end)()"#,
    )
    .split(',')
    .filter(|s| !s.is_empty())
    .map(|s| {
        let (text, mode) = s.split_once('=').unwrap();
        (text.to_owned(), mode.to_owned())
    })
    .collect()
}

fn pair(text: &str, mode: &str) -> (String, String) {
    (text.to_owned(), mode.to_owned())
}

fn user_messages(request: &Value) -> Vec<String> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_during_a_turn_queues_it_and_steering_joins_the_turn() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("one").held_by(&gate))
        .reply(Reply::text("two"))
        .reply(Reply::text("three"))
        .start()
        .await;
    let mut tui = bone.tui_sized(80, 24).await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;

    tui.send("also the README");
    let screen = tui.wait_text("joins this turn").await;
    assert!(screen.contains("\u{25e6} also the README"), "{screen}");
    assert_eq!(tui.prompt_text(), "");
    assert_eq!(queued(&mut tui), [pair("also the README", "steer")]);

    tui.lua("bone.o.queue_mode = 'next'");
    tui.send("later");
    tui.wait_text("next turn").await;
    assert_eq!(
        queued(&mut tui),
        [pair("also the README", "steer"), pair("later", "next")]
    );
    tui.send("/queue");
    tui.wait_text("1. [steer] also the README\n2. [next] later")
        .await;
    assert_eq!(bone.model.requests().len(), 1);

    gate.open();
    let screen = tui
        .wait_until("both messages sent", |s| {
            s.contains("\u{203a} also the README")
                && s.contains("\u{203a} later")
                && s.contains("three")
                && !s.contains("joins this turn")
                && !s.contains("next turn")
        })
        .await;
    assert!(queued(&mut tui).is_empty(), "{screen}");
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(last_user(&requests[1])["content"], "also the README");
    assert_eq!(last_user(&requests[2])["content"], "later");
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_messages_can_be_edited_steered_moved_and_dropped() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("one").held_by(&gate))
        .reply(Reply::text("two"))
        .reply(Reply::text("three"))
        .start()
        .await;
    let mut tui = bone.tui_sized(80, 24).await;
    tui.lua("bone.o.queue_mode = 'next'");
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    tui.send("first");
    tui.send("edit me");
    tui.wait_text("Queue 2").await;
    assert_eq!(
        queued(&mut tui),
        [pair("first", "next"), pair("edit me", "next")]
    );

    tui.press("up");
    assert_eq!(tui.prompt_text(), "edit me");
    tui.type_text(" now");
    tui.press("enter");
    assert_eq!(tui.prompt_text(), "");
    tui.wait_lua("bone.chat.items({ kind = 'queued' })[2].text == 'edit me now'")
        .await;

    tui.press("down");
    tui.press("s");
    tui.wait_lua("bone.chat.items({ kind = 'queued' })[1].mode == 'steer'")
        .await;
    assert_eq!(
        queued(&mut tui),
        [pair("first", "steer"), pair("edit me now", "next")]
    );

    tui.press("shift+down");
    tui.wait_lua("bone.chat.items({ kind = 'queued' })[1].text == 'edit me now'")
        .await;
    assert_eq!(
        queued(&mut tui),
        [pair("edit me now", "next"), pair("first", "steer")]
    );

    tui.press("d");
    tui.wait_lua("#bone.chat.items({ kind = 'queued' }) == 1")
        .await;
    assert_eq!(queued(&mut tui), [pair("edit me now", "next")]);
    tui.press("escape");

    tui.lua("bone.prompt.set('now'); bone.action('queue_steer')");
    tui.wait_lua("#bone.chat.items({ kind = 'queued' }) == 2")
        .await;
    assert_eq!(
        queued(&mut tui),
        [pair("edit me now", "next"), pair("now", "steer")]
    );
    assert_eq!(bone.model.requests().len(), 1);

    gate.open();
    tui.wait_lua("#bone.chat.items({ kind = 'queued' }) == 0")
        .await;
    tui.wait_gone("thinking").await;
    let requests = bone.model.requests();
    let sent = user_messages(requests.last().unwrap());
    assert_eq!(sent, ["go", "now", "edit me now"]);
}

fn compaction_summary(request: &Value) -> &str {
    last_user(request)["content"].as_str().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn compact_summarises_the_session_and_leaves_a_note_in_the_chat() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("SUMMARY-OF-IT"))
        .reply(Reply::text("answer two"))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("/compact");
    tui.wait_text("this session has no messages yet").await;
    assert!(bone.model.requests().is_empty());

    tui.send("go");
    tui.wait_text("answer one").await;
    tui.send("/compact");
    let screen = tui.wait_text("\u{25c7} compacted 2 messages").await;
    assert!(screen.contains("\u{203a} go"), "{screen}");
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert!(compaction_summary(&requests[1]).contains("USER: go\nASSISTANT: answer one"));

    tui.send("more");
    tui.wait_text("answer two").await;
    let requests = bone.model.requests();
    let seen = requests[2].to_string();
    assert!(seen.contains("SUMMARY-OF-IT"), "{seen}");
    let roles: Vec<&str> = requests[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "user"], "{seen}");
    assert_eq!(last_user(&requests[2])["content"], "more");
}

#[tokio::test(flavor = "multi_thread")]
async fn compact_clear_sends_the_full_history_again() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::text("SUMMARY-OF-IT"))
        .reply(Reply::text("answer two"))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("go");
    tui.wait_text("answer one").await;
    tui.send("/compact");
    tui.wait_text("\u{25c7} compacted 2 messages").await;
    tui.send("/compact clear");
    let screen = tui.wait_text("compaction cleared").await;
    assert!(
        screen.contains("the full history is sent again"),
        "{screen}"
    );
    tui.send("more");
    tui.wait_text("answer two").await;
    let requests = bone.model.requests();
    let seen = requests[2].to_string();
    assert!(!seen.contains("SUMMARY-OF-IT"), "{seen}");
    let roles: Vec<&str> = requests[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"], "{seen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_compaction_says_why_and_changes_nothing() {
    let bone = Bone::setup()
        .reply(Reply::text("answer one"))
        .reply(Reply::error(400, "summary refused"))
        .reply(Reply::text("answer two"))
        .start()
        .await;
    let mut tui = bone.tui_sized(120, 24).await;
    tui.send("go");
    tui.wait_text("answer one").await;
    tui.send("/compact");
    let screen = tui.wait_text("compact: the summary failed").await;
    assert!(screen.contains("summary refused"), "{screen}");
    assert!(!screen.contains("\u{25c7}"), "{screen}");
    tui.send("more");
    tui.wait_text("answer two").await;
    let requests = bone.model.requests();
    let roles: Vec<&str> = requests[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn going_over_the_compaction_limit_compacts_before_the_call_and_says_so() {
    let bone = Bone::setup()
        .core_lua("bone.config.compact = { keep = 0, limit = 1 }")
        .reply(Reply::text("SUMMARY-OF-IT"))
        .reply(Reply::text("the answer"))
        .start()
        .await;
    let mut tui = bone.tui_sized(120, 24).await;
    tui.send("go");
    let screen = tui.wait_text("the answer").await;
    assert!(screen.contains("compacted 1 message"), "{screen}");
    assert!(screen.contains("(over compaction limit)"), "{screen}");
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    let handoff = last_user(&requests[1])["content"].as_str().unwrap();
    assert!(handoff.contains("SUMMARY-OF-IT"), "{handoff}");
    assert!(handoff.contains("Working on:\ngo"), "{handoff}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_automatic_compaction_leaves_a_note_and_the_turn_goes_on() {
    let bone = Bone::setup()
        .core_lua("bone.config.compact = { keep = 0, limit = 1 }")
        .reply(Reply::error(400, "summary refused"))
        .reply(Reply::error(400, "summary refused"))
        .reply(Reply::text("the answer"))
        .start()
        .await;
    let mut tui = bone.tui_sized(200, 24).await;
    tui.send("go");
    let screen = tui.wait_text("the answer").await;
    assert!(
        screen.contains("compaction failed (over compaction limit): "),
        "{screen}"
    );
    assert!(screen.contains("summary refused"), "{screen}");
    assert!(screen.contains("context unchanged"), "{screen}");
    let requests = bone.model.requests();
    assert!(requests.len() >= 3);
    assert_eq!(requests[2]["messages"].as_array().unwrap().len(), 2);
    assert_eq!(last_user(&requests[2])["content"], "go");
}

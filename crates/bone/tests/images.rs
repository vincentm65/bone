use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use bone_core::{Core, scripting};
use bone_proto::client::Client;
use bone_proto::methods::*;
use bone_proto::types::ChatMessage;
use bone_server::Server;
use bone_testkit::{Bone, Gate, Reply, Setup, Tui, Value, WAIT, json};
use bone_tui::{Headless, RunOptions};

const SHOT: &str = "screen capture.png";

fn png() -> Vec<u8> {
    bone_media::from_rgba(
        3,
        2,
        &[
            255, 0, 10, 255, 0, 255, 20, 255, 3, 4, 5, 0, 6, 7, 8, 255, 9, 10, 11, 255, 12, 13, 14,
            255,
        ],
    )
    .unwrap()
    .bytes
}

fn vision(supported: bool) -> Setup {
    Bone::setup().core_lua(&format!(
        "bone.config.providers.fake.supports_images = {supported}\nbone.config.compact = {{ keep = 1, auto = false }}"
    ))
}

async fn launch(setup: Setup) -> Bone {
    let bone = setup.start().await;
    std::fs::write(bone.work_path(SHOT), png()).unwrap();
    bone
}

async fn rpc(server: &Server) -> Client {
    let (client, _events) = Client::new(server.connect_in_process());
    client.initialize("image-tests").await.unwrap();
    client
}

async fn session(client: &Client, id: &str) -> SessionMessagesResult {
    client
        .request::<SessionMessages>(SessionMessagesParams {
            session_id: id.into(),
            tail: None,
        })
        .await
        .unwrap()
}

async fn session_id(client: &Client) -> String {
    client.request::<SessionList>(Empty {}).await.unwrap()[0]
        .session_id
        .clone()
}

fn reopened(bone: &Bone) -> Core {
    Core::from_loaded(scripting::load_with(bone.config_dir(), &|_| None).unwrap())
}

fn restarted(bone: &Bone) -> Server {
    Server::new(Arc::new(reopened(bone)))
}

fn last(request: &Value) -> &Value {
    request["messages"].as_array().unwrap().last().unwrap()
}

fn call_ids(request: &Value) -> Vec<String> {
    let messages = request["messages"].as_array().unwrap();
    let assistant = messages
        .iter()
        .rev()
        .find(|m| m["tool_calls"].is_array())
        .unwrap();
    assistant["tool_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

fn assert_image(message: &Value, expected: &[u8], expected_text: Option<&str>) {
    assert_eq!(message["role"], "user");
    let parts = message["content"].as_array().expect("multimodal content");
    let image = parts.iter().find(|p| p["type"] == "image_url").unwrap();
    let data = image["image_url"]["url"]
        .as_str()
        .unwrap()
        .strip_prefix("data:image/png;base64,")
        .unwrap();
    assert_eq!(STANDARD.decode(data).unwrap(), expected);
    if let Some(text) = expected_text {
        assert_eq!(
            parts.iter().find(|p| p["type"] == "text").unwrap()["text"],
            text
        );
    }
}

fn no_lua_error(tui: &mut Tui) {
    let screen = tui.screen();
    assert!(!screen.contains("Lua error"), "{screen}");
}

async fn attach(tui: &mut Tui) {
    tui.attach(SHOT).await;
    no_lua_error(tui);
}

async fn wait_images(tui: &mut Tui, count: usize) {
    tui.wait_images(count).await;
    no_lua_error(tui);
}

async fn queue_until(
    tui: &mut Tui,
    client: &Client,
    id: &str,
    ready: impl Fn(&[QueuedMessage]) -> bool,
) -> Vec<QueuedMessage> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let queue = session(client, id).await.queue;
        let shown = tui.eval("#bone.chat.items({ kind = 'queued' })");
        if ready(&queue) && shown == queue.len().to_string() {
            return queue;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{queue:?}\n{}",
            tui.screen()
        );
        tui.settle().await;
    }
}

async fn requested(tui: &mut Tui, bone: &Bone, count: usize) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while bone.model.requests().len() < count {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {count} model requests; the screen was:\n{}",
            tui.screen()
        );
        tui.settle().await;
    }
}

async fn idle(tui: &mut Tui, client: &Client, id: &str) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while session(client, id).await.active_turn.is_some() {
        assert!(tokio::time::Instant::now() < deadline, "{}", tui.screen());
        tui.settle().await;
    }
}

async fn stdio_tui(bone: &Bone, clipboard: bool) -> (Tui, impl Sized) {
    let binary =
        std::env::var_os("BONE_TEST_BINARY").unwrap_or_else(|| env!("CARGO_BIN_EXE_bone").into());
    let mut cmd = tokio::process::Command::new(&binary);
    cmd.arg("--headless")
        .env("BONE_CONFIG_DIR", bone.config_dir())
        .env_remove("BONE_BASE_URL")
        .env_remove("BONE_MODEL");
    let (conn, child) = bone_proto::client::spawn(cmd).unwrap();
    let ui = Headless::start(
        conn,
        RunOptions {
            clipboard_executable: clipboard.then(|| binary.into()),
            cwd: bone.work_dir().to_string_lossy().into_owned(),
            config_dir: Some(bone.config_dir().to_owned()),
            resume: None,
            reload_core: false,
            reconnect: None,
        },
        100,
        24,
    )
    .await
    .unwrap();
    (Tui::wrap(ui), child)
}

#[tokio::test(flavor = "multi_thread")]
async fn image_only_send_persists_and_survives_restart() {
    let bone = launch(vision(true).reply(Reply::text("I see the screenshot."))).await;
    let png = png();
    let mut tui = bone.tui_sized(100, 24).await;
    attach(&mut tui).await;
    let image = tui.inner().images()[0].clone();
    assert!(tui.screen().contains(SHOT));
    tui.press("enter");
    tui.wait_text("I see the screenshot.").await;
    assert_eq!(tui.image_count(), 0);
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 1);
    assert_image(last(&requests[0]), &png, None);

    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    let stored = session(&client, &id).await;
    let ChatMessage::User {
        content, images, ..
    } = &stored.messages[0]
    else {
        panic!(
            "the first message is not the user's: {:?}",
            stored.messages[0]
        )
    };
    assert!(content.is_empty());
    assert_eq!(images, std::slice::from_ref(&image));
    assert!(images[0].data.is_none());
    let saved = std::fs::read_to_string(bone.config_path(&format!("sessions/{id}.jsonl"))).unwrap();
    assert!(
        !saved.contains(&STANDARD.encode(&png)),
        "pixels leaked into session JSONL"
    );

    let restarted = rpc(&restarted(&bone)).await;
    let data = restarted
        .request::<AttachmentRead>(AttachmentReadParams { id: image.id })
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(data.data).unwrap(), png);
    assert_eq!(session(&restarted, &id).await.messages, stored.messages);
}

#[tokio::test(flavor = "multi_thread")]
async fn slash_attach_multiple_detach_and_failed_send_preserve_draft() {
    let bone = launch(vision(false)).await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("/attach screen capture.png");
    wait_images(&mut tui, 1).await;
    tui.send("/attach \"screen capture.png\"");
    wait_images(&mut tui, 2).await;
    let ids: Vec<_> = tui.inner().images().iter().map(|i| i.id.clone()).collect();
    assert_eq!(ids[0], ids[1]);
    tui.send("/detach 1");
    assert_eq!(tui.image_count(), 1);
    tui.send("explain this error");
    tui.wait_text("does not support images").await;
    assert_eq!(tui.prompt_text(), "explain this error");
    assert_eq!(tui.image_count(), 1);
    assert!(bone.model.requests().is_empty());
    // Esc keeps the draft; ctrl+c clears it, images too, and ctrl+z brings it back.
    tui.press("esc");
    assert_eq!(tui.image_count(), 1);
    tui.press("ctrl+c");
    assert_eq!(tui.image_count(), 0);
    assert_eq!(tui.prompt_text(), "");
    tui.press("ctrl+z");
    assert_eq!(tui.image_count(), 1);
    assert_eq!(tui.prompt_text(), "explain this error");
    tui.press("ctrl+c");
    assert_eq!(tui.image_count(), 0);
    attach(&mut tui).await;
    tui.send("/detach all");
    assert_eq!(tui.image_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_image_edit_reaches_next_model_call() {
    let gate = Gate::new();
    let bone = launch(
        vision(true)
            .reply(Reply::text("First response.").held_by(&gate))
            .reply(Reply::text("Screenshot checked.")),
    )
    .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("first");
    requested(&mut tui, &bone, 1).await;
    attach(&mut tui).await;
    tui.send("check screenshot");
    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    let queued = queue_until(&mut tui, &client, &id, |q| !q.is_empty()).await;
    assert_eq!(queued[0].images.len(), 1);
    tui.press("up");
    assert_eq!(tui.image_count(), 1);
    tui.type_text(" changed");
    tui.press("enter");
    let queued = queue_until(&mut tui, &client, &id, |q| {
        q.first().is_some_and(|m| m.text != "check screenshot")
    })
    .await;
    assert_eq!(queued[0].text, "check screenshot changed");
    assert_eq!(queued[0].images.len(), 1);
    gate.open();
    tui.wait_text("Screenshot checked.").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert_image(last(&requests[1]), &png(), Some("check screenshot changed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn compaction_summarizer_receives_images_and_retains_original_transcript() {
    let bone = launch(
        vision(true)
            .reply(Reply::text("A red and green screenshot."))
            .reply(Reply::text("next answer"))
            .reply(Reply::text("The screenshot showed red and green pixels.")),
    )
    .await;
    let mut tui = bone.tui_sized(100, 24).await;
    attach(&mut tui).await;
    tui.send("look at screenshot");
    tui.wait_text("A red and green screenshot.").await;
    tui.send("next question");
    tui.wait_text("next answer").await;
    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    client
        .request::<SessionCompact>(SessionCompactParams {
            session_id: id.clone(),
            clear: false,
        })
        .await
        .unwrap();
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 3);
    let image_message = requests[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"].is_array())
        .unwrap();
    assert_image(image_message, &png(), None);
    let stored = session(&client, &id).await;
    assert!(
        matches!(&stored.messages[0], ChatMessage::User { images, .. } if images.len() == 1 && images[0].data.is_none())
    );
}

#[cfg(target_os = "linux")]
struct Owner;

#[cfg(target_os = "linux")]
impl Owner {
    fn new() -> Self {
        Owner
    }

    fn put(&self, kind: Option<&str>, data: &[u8]) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut cmd = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let mut cmd = Command::new("wl-copy");
            cmd.args(kind.iter().flat_map(|k| ["--type", k]));
            cmd
        } else {
            let mut cmd = Command::new("xclip");
            cmd.args(["-selection", "clipboard", "-i"]);
            cmd.args(kind.iter().flat_map(|k| ["-t", k]));
            cmd
        };
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        assert!(child.wait().unwrap().success());
    }

    fn set_image(&mut self, png: &[u8], _pixels: &image::RgbaImage) {
        self.put(Some("image/png"), png);
    }

    fn set_text(&mut self, text: &str) {
        self.put(None, text.as_bytes());
    }

    fn clear(&mut self) {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let _ = std::process::Command::new("wl-copy")
                .arg("--clear")
                .status();
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
struct Owner(arboard::Clipboard);

#[cfg(any(target_os = "macos", windows))]
impl Owner {
    fn new() -> Self {
        Owner(arboard::Clipboard::new().unwrap())
    }

    fn set_image(&mut self, _png: &[u8], pixels: &image::RgbaImage) {
        self.0
            .set_image(arboard::ImageData {
                width: pixels.width() as usize,
                height: pixels.height() as usize,
                bytes: std::borrow::Cow::Borrowed(pixels.as_raw()),
            })
            .unwrap();
    }

    fn set_text(&mut self, text: &str) {
        self.0.set_text(text).unwrap();
    }

    fn clear(&mut self) {
        self.0.clear().unwrap();
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires a graphical clipboard; run on an isolated display"]
async fn native_screenshot_paste_reaches_provider_over_stdio() {
    let bone = launch(vision(true).reply(Reply::text("Clipboard screenshot received."))).await;
    let pixels = if let Some(path) = std::env::var_os("BONE_TEST_SCREENSHOT") {
        image::load_from_memory(&std::fs::read(path).unwrap())
            .unwrap()
            .into_rgba8()
    } else {
        image::RgbaImage::from_fn(1920, 1080, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
        })
    };
    let png = bone_media::from_rgba(
        pixels.width() as usize,
        pixels.height() as usize,
        pixels.as_raw(),
    )
    .unwrap()
    .bytes;
    let mut owner = Owner::new();
    owner.set_image(&png, &pixels);
    let (mut tui, _child) = stdio_tui(&bone, true).await;
    tui.press("ctrl+v");
    wait_images(&mut tui, 1).await;
    assert_eq!(tui.inner().images()[0].name, "Screenshot");
    tui.press("enter");
    tui.wait_text("Clipboard screenshot received.").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 1);
    assert_image(last(&requests[0]), &png, None);
    for _ in 0..bone_media::MAX_IMAGES {
        attach(&mut tui).await;
    }
    owner.set_text("clipboard text\nsecond line");
    tui.press("ctrl+v");
    tui.wait_until("the pasted text", |s| {
        s.contains("clipboard text") && s.contains("second line")
    })
    .await;
    assert_eq!(tui.prompt_text(), "clipboard text\nsecond line");
    assert_eq!(tui.image_count(), bone_media::MAX_IMAGES);
    owner.clear();
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_can_upload_read_and_queue_an_image_only_message() {
    let gate = Gate::new();
    let bone = launch(
        vision(true)
            .core_lua(
                r#"
bone.rpc.register("queue_screenshot", function(args, ctx)
    local image = bone.attachments.upload(args.data, "Lua screenshot")
    local saved = bone.attachments.read(image.id)
    assert(saved.data == args.data)
    assert(image.data == nil)
    return bone.queue.add(ctx.session_id, "", "next", { image })
end)
"#,
            )
            .reply(Reply::text("first answer").held_by(&gate))
            .reply(Reply::text("Lua screenshot received.")),
    )
    .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("first message");
    requested(&mut tui, &bone, 1).await;
    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    let queued = client
        .request::<LuaCall>(LuaCallParams {
            name: "queue_screenshot".into(),
            args: json!({ "data": STANDARD.encode(png()) }),
            session_id: Some(id.clone()),
            cwd: None,
        })
        .await
        .unwrap();
    assert!(queued["id"].is_number());
    let stored = session(&client, &id).await;
    assert!(stored.queue[0].text.is_empty());
    assert_eq!(stored.queue[0].images[0].name, "Lua screenshot");
    assert!(stored.queue[0].images[0].data.is_none());
    gate.open();
    tui.wait_text("Lua screenshot received.").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert_image(last(&requests[1]), &png(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_image_capability_failure_is_visible_paused_and_recoverable() {
    let gate = Gate::new();
    let bone = launch(
        vision(true)
            .reply(Reply::text("first complete").held_by(&gate))
            .reply(Reply::text("queue recovered")),
    )
    .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("first message");
    requested(&mut tui, &bone, 1).await;
    attach(&mut tui).await;
    let images = tui.inner().images().to_vec();
    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    client
        .request::<QueueAdd>(QueueAddParams {
            session_id: id.clone(),
            text: "queued image".into(),
            images: images.clone(),
            mode: QueueMode::Next,
        })
        .await
        .unwrap();
    let setting = |value| SettingSet {
        path: "providers.fake.supports_images".into(),
        value,
        session_id: None,
    };
    client
        .request::<SettingsSet>(setting(json!(false)))
        .await
        .unwrap();
    gate.open();
    tui.wait_until("the paused queue", |s| {
        s.contains("Queue paused:") && s.contains("does not support images")
    })
    .await;
    let state = session(&client, &id).await;
    assert!(state.active_turn.is_none());
    assert!(state.queue_paused);
    assert_eq!(state.queue[0].images, images);
    assert_eq!(bone.model.requests().len(), 1);
    let state = reopened(&bone)
        .handle("session/messages", Some(json!({"session_id": id})))
        .await
        .unwrap();
    assert_eq!(state["queue_paused"], true);
    client
        .request::<SettingsSet>(setting(json!(true)))
        .await
        .unwrap();
    client
        .request::<QueueResume>(SessionRef { session_id: id })
        .await
        .unwrap();
    tui.wait_text("queue recovered").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert_image(last(&requests[1]), &png(), Some("queued image"));
}

#[tokio::test(flavor = "multi_thread")]
async fn read_file_images_reach_provider_and_survive_restart_without_source_files() {
    let filename = "image pixels.dat";
    let bone = launch(
        vision(true)
            .reply(Reply::call(
                "read_file",
                json!({"path": filename, "offset": 999}),
            ))
            .reply(Reply::text("File pixels received."))
            .reply(Reply::text("The stored pixels survived restart.")),
    )
    .await;
    let pixels = image::load_from_memory(&png()).unwrap();
    let mut jpeg = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    std::fs::write(bone.work_path(filename), jpeg.get_ref()).unwrap();
    let normalized = bone_media::normalize(jpeg.get_ref()).unwrap().bytes;

    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("first message");
    tui.wait_text("File pixels received.").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    let ids = call_ids(&requests[1]);
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(messages[messages.len() - 2]["role"], "tool");
    assert_eq!(messages[messages.len() - 2]["tool_call_id"], ids[0]);
    assert!(
        messages.last().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(&ids[0])
    );
    assert_image(messages.last().unwrap(), &normalized, None);

    std::fs::remove_file(bone.work_path(filename)).unwrap();
    let client = rpc(&bone.server).await;
    let id = session_id(&client).await;
    let stored = session(&client, &id).await;
    let tool = stored
        .messages
        .iter()
        .find(|m| matches!(m, ChatMessage::Tool { call_id, .. } if call_id == &ids[0]))
        .unwrap();
    assert_eq!(tool.images().len(), 1);
    assert!(tool.images()[0].data.is_none());
    assert_eq!(tool.images()[0].name, filename);

    let restarted = rpc(&restarted(&bone)).await;
    let data = restarted
        .request::<AttachmentRead>(AttachmentReadParams {
            id: tool.images()[0].id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(data.data).unwrap(), normalized);
    assert_eq!(session(&restarted, &id).await.messages, stored.messages);
    restarted
        .request::<TurnStart>(TurnStartParams {
            session_id: id.clone(),
            text: "What did the image show?".into(),
            images: Vec::new(),
        })
        .await
        .unwrap();
    let requests = bone.model.wait_requests(3).await;
    let image_message = requests[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["content"].is_array())
        .unwrap();
    assert_image(image_message, &normalized, None);
    idle(&mut tui, &restarted, &id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn read_file_parallel_images_keep_tool_replies_ordered_over_stdio() {
    let bone = launch(vision(true).work_file("notes.txt", "plain text\n")).await;
    bone.model.push(
        Reply::call("read_file", json!({"path": SHOT}))
            .and_call("read_file", json!({"path": "notes.txt"}))
            .and_call("read_file", json!({"path": bone.work_path(SHOT)})),
    );
    bone.model
        .push(Reply::text("Both images and the text arrived in order."));
    let (mut tui, _child) = stdio_tui(&bone, false).await;
    tui.send("Read both images and the text file.");
    tui.wait_text("Both images and the text arrived in order.")
        .await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    let ids = call_ids(&requests[1]);
    assert_eq!(ids.len(), 3);
    let messages = requests[1]["messages"].as_array().unwrap();
    let start = messages
        .iter()
        .position(|m| m["tool_call_id"] == ids[0])
        .unwrap();
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(messages[start + index]["role"], "tool");
        assert_eq!(messages[start + index]["tool_call_id"], *id);
        assert!(messages[start + index]["content"].is_string());
    }
    assert!(
        messages[start + 1]["content"]
            .as_str()
            .unwrap()
            .contains("plain text")
    );
    assert_eq!(messages.len(), start + 5);
    for (index, id) in [&ids[0], &ids[2]].into_iter().enumerate() {
        let msg = &messages[start + 3 + index];
        assert!(msg["content"][0]["text"].as_str().unwrap().contains(id));
        assert_image(msg, &png(), None);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn read_file_image_errors_are_tool_errors_and_text_only_models_keep_running() {
    for supported in [true, false] {
        let cases: Vec<(&str, &str)> = if supported {
            vec![
                ("corrupt.png", "cannot read image dimensions"),
                ("oversized.png", "20 MiB"),
                ("missing.png", "cannot read"),
            ]
        } else {
            vec![(SHOT, "does not support images")]
        };
        let calls = cases.iter().fold(Reply::default(), |reply, (path, _)| {
            reply.and_call("read_file", json!({"path": path}))
        });
        let bone = launch(
            vision(supported)
                .reply(calls)
                .reply(Reply::text("Tool errors handled; turn still works.")),
        )
        .await;
        std::fs::write(bone.work_path("corrupt.png"), b"\x89PNG\r\n\x1a\ncorrupt").unwrap();
        let oversized = bone.work_path("oversized.png");
        std::fs::write(&oversized, png()).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&oversized)
            .unwrap()
            .set_len(bone_media::MAX_IMAGE_BYTES as u64 + 1)
            .unwrap();
        let mut tui = bone.tui_sized(100, 24).await;
        tui.send("first message");
        tui.wait_text("Tool errors handled; turn still works.")
            .await;
        let requests = bone.model.requests();
        assert_eq!(requests.len(), 2);
        let ids = call_ids(&requests[1]);
        assert_eq!(ids.len(), cases.len());
        let messages = requests[1]["messages"].as_array().unwrap();
        assert!(!messages.iter().any(|m| m["content"].is_array()));
        for (id, (_, error)) in ids.iter().zip(&cases) {
            let result = messages.iter().find(|m| m["tool_call_id"] == *id).unwrap();
            assert!(
                result["content"].as_str().unwrap().contains(error),
                "{result}"
            );
        }
        let client = rpc(&bone.server).await;
        let stored = session(&client, &session_id(&client).await).await;
        let tools: Vec<_> = stored
            .messages
            .iter()
            .filter(|m| matches!(m, ChatMessage::Tool { .. }))
            .collect();
        assert_eq!(tools.len(), cases.len());
        for message in tools {
            if let ChatMessage::Tool {
                is_error, images, ..
            } = message
            {
                assert!(*is_error);
                assert!(images.is_empty());
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn read_file_result_hook_rejection_does_not_deliver_images() {
    let bone = launch(
        vision(true)
            .core_lua(
                r#"
bone.hook("tool_result", function(ev)
    if ev.name == "read_file" then
        assert(#ev.images == 1 and ev.images[1].data == nil)
        return {output = "Image result refused by hook", is_error = true}
    end
end)
"#,
            )
            .reply(Reply::call("read_file", json!({"path": SHOT})))
            .reply(Reply::text("Rejected image stayed out of the request.")),
    )
    .await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.send("first message");
    tui.wait_text("Rejected image stayed out of the request.")
        .await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(
        messages.last().unwrap()["content"],
        "Image result refused by hook"
    );
    assert!(!messages.iter().any(|m| m["content"].is_array()));
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_image_attach_reads_local_files_and_validates() {
    let bone = launch(vision(true)).await;
    let client = rpc(&bone.server).await;
    let call = |path: &str| {
        client.request::<LuaCall>(LuaCallParams {
            name: "image/attach".into(),
            args: json!({ "path": path }),
            session_id: None,
            cwd: None,
        })
    };

    let png_bytes = png();
    let img_path = bone.work_path("chart.png");
    std::fs::write(&img_path, &png_bytes).unwrap();
    let attached = call(img_path.to_str().unwrap()).await.unwrap();
    assert_eq!(attached["name"], "chart.png");
    assert_eq!(attached["width"], 3);
    assert_eq!(attached["height"], 2);
    let id = attached["id"].as_str().unwrap().to_owned();
    let read = client
        .request::<bone_proto::methods::AttachmentRead>(bone_proto::methods::AttachmentReadParams {
            id,
        })
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(read.data).unwrap(), png_bytes);

    // Exercise multi-chunk base64 (> 48 KiB) and varying byte lengths mod 3.
    let mut rgba = vec![0u8; 200 * 200 * 4];
    for (i, b) in rgba.iter_mut().enumerate() {
        *b = ((i * 73 + (i >> 3) * 19) & 0xff) as u8;
    }
    let big_png = bone_media::from_rgba(200, 200, &rgba).unwrap().bytes;
    assert!(big_png.len() > 49_152, "expected multi-chunk PNG");
    let big_path = bone.work_path("big.png");
    std::fs::write(&big_path, &big_png).unwrap();
    let big = call(big_path.to_str().unwrap()).await.unwrap();
    assert_eq!(
        (big["width"].as_u64(), big["height"].as_u64()),
        (Some(200), Some(200))
    );
    let big_read = client
        .request::<bone_proto::methods::AttachmentRead>(bone_proto::methods::AttachmentReadParams {
            id: big["id"].as_str().unwrap().to_owned(),
        })
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(big_read.data).unwrap(), big_png);

    let err = call("chart.png").await.unwrap_err().to_string();
    assert!(err.contains("absolute"), "{err}");

    let missing = bone.work_path("missing.png");
    let err = call(missing.to_str().unwrap())
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("cannot read"), "{err}");

    let bogus = bone.work_path("bogus.png");
    std::fs::write(&bogus, b"not an image").unwrap();
    assert!(call(bogus.to_str().unwrap()).await.is_err());

    let oversized = bone.work_path("huge.png");
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&oversized)
        .unwrap()
        .set_len(bone_media::MAX_IMAGE_BYTES as u64 + 1)
        .unwrap();
    let err = call(oversized.to_str().unwrap())
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("20 MiB"), "{err}");
}

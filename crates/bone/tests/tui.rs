use bone_testkit::{Bone, Reply, eventually, json};

const ASK_POPUP: &str = r#"
bone.o.tool_detail = "rows"
bone.on("ask/requested", function(ev)
  local popup
  local function answer(value)
    return function()
      bone.request("ask/respond", { ask_id = ev.ask_id, answer = value })
      bone.ui.close(popup)
    end
  end
  popup = bone.ui.popup({ lines = { ev.question.title },
    keys = { y = answer("allow"), n = answer("deny") } })
end)
"#;

const ASK_BEFORE_TOOLS: &str = r#"
bone.hook("tool_call", function(ev)
  local answer = bone.ask({ title = "Allow " .. ev.name .. "?" })
  if answer ~= "allow" then return { deny = "The user denied this tool call." } end
end)
"#;

#[tokio::test(flavor = "multi_thread")]
async fn full_turn_with_approval_then_resume() {
    let bone = Bone::setup()
        .reply(
            Reply::call("shell", json!({"command": "echo hello && seq 1 9"}))
                .thinking("I'll run it.")
                .usage(900, 30),
        )
        .reply(Reply::text("## Done\n\n- printed `hello`\n- counted to **9**").usage(1500, 20))
        .reply(Reply::call(
            "write_file",
            json!({"path": "x.txt", "content": "hi"}),
        ))
        .reply(Reply::text("Okay, I won't."))
        .tui_lua(ASK_POPUP)
        .core_lua(ASK_BEFORE_TOOLS)
        .start()
        .await;

    let mut tui = bone.tui().await;
    tui.send("run it");
    tui.wait_until("the approval popup and usage", |s| {
        s.contains("Allow shell?") && s.contains("curr 900")
    })
    .await;
    assert_eq!(tui.context(), "popup");
    tui.press("y");
    let screen = tui
        .wait_until("the turn to finish", |s| {
            s.contains("counted to 9") && !s.contains("working")
        })
        .await;
    assert!(
        screen.contains("shell echo hello") && screen.contains("curr 1.5k"),
        "{screen}"
    );

    tui.send("/quit");
    assert_eq!(tui.quit(), Some(None));
    let mut again = bone.tui_resuming(None).await;
    let screen = again
        .wait_until("the resumed chat", |s| {
            s.contains("counted to 9") && s.contains("curr 1.5k")
        })
        .await;
    assert!(screen.contains("› run it"), "{screen}");
    assert!(screen.contains("shell echo hello && seq 1 9"), "{screen}");

    again.press("ctrl+o");
    again
        .wait_lua("bone.ui.panel.focused() == 'sessions'")
        .await;
    again.lua(
        "local chats, id = require('bone.chats'), bone.chat.session().session_id
         chats.fetch_list(function(all)
           local g = chats.grouped(all, '', {})
           for _, s in ipairs(all) do
             if s.session_id == id then LISTED = g.groups[id] == 2 and s.title == 'run it' end
           end
         end)",
    );
    again.wait_lua("LISTED").await;

    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("make x.txt");
    tui.wait_text("Allow write_file?").await;
    tui.press("n");
    let screen = tui.wait_text("Okay, I won't.").await;
    assert!(screen.contains("✕ write_file x.txt"), "{screen}");
    assert!(
        screen.contains("The user denied this tool call."),
        "{screen}"
    );
    assert!(!bone.work_path("x.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn standard_ui_without_plugins() {
    let bone = Bone::setup()
        .reply(Reply::text("\n\nhi there").thinking("The user said hello.\n"))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("hello");
    let screen = tui.wait_text("hi there").await;
    assert!(
        screen.contains("› hello") && screen.contains("Message bone"),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn init_templates_load() {
    let init = tempfile::tempdir().unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_bone"))
        .arg("--init")
        .env("BONE_CONFIG_DIR", init.path())
        .output()
        .unwrap();
    assert!(out.status.success());
    let read = |name: &str| std::fs::read_to_string(init.path().join(name)).unwrap();
    let bone = Bone::setup()
        .no_provider()
        .core_lua(&read("core.lua"))
        .tui_lua(&read("tui.lua"))
        .env("BONE_BASE_URL", "http://127.0.0.1:9/v1")
        .env("BONE_MODEL", "m")
        .start()
        .await;
    let mut tui = bone.tui().await;
    let screen = tui.wait_text("New session.").await;
    assert!(!screen.to_lowercase().contains("error"), "{screen}");
    tui.send("/where");
    tui.wait_text("new session (not started yet)").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_survive_a_restart() {
    let bone = Bone::setup()
        .tui_lua(
            r#"bone.ui.statusline = function() return { "detail=" .. bone.o.tool_detail } end"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("detail=summary").await;
    tui.press("ctrl+t");
    tui.wait_text("detail=rows").await;
    eventually("settings.json to save the new detail", || {
        bone.read_config("settings.json").contains("\"rows\"")
    })
    .await;
    bone.tui().await.wait_text("detail=rows").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn first_run_setup_adds_a_provider() {
    let bone = Bone::setup()
        .no_provider()
        .config_file(
            "settings.json",
            r#"{ "catalog": { "url": "/nonexistent/catalog" } }"#,
        )
        .reply(Reply::text("ok"))
        .reply(Reply::text("hello from fake"))
        .start()
        .await;

    let mut tui = bone.tui().await;
    tui.wait_text("Welcome to bone").await;
    tui.press("enter enter");
    tui.wait_text("› Model").await;
    tui.press("up enter ctrl+u");
    tui.type_text(bone.model.url());
    tui.press("enter down enter");
    tui.type_text("fake");
    tui.press("enter down enter");
    tui.type_text("sk-test");
    tui.press("enter down down enter");
    tui.wait_text("not reachable").await;
    tui.press("enter");
    tui.wait_until("setup to finish", |s| {
        s.contains("Bone is ready.") && s.contains("local answered")
    })
    .await;
    tui.press("enter");

    let settings: serde_json::Value =
        serde_json::from_str(&bone.read_config("settings.json")).unwrap();
    assert_eq!(settings["provider"], "local");
    assert_eq!(settings["providers"]["local"]["model"], "fake");
    assert!(bone.read_config("secrets.json").contains("sk-test"));
    assert!(!bone.read_config("settings.json").contains("sk-test"));

    tui.press("enter");
    tui.wait_text("hello from fake").await;

    let mut again = bone.tui().await;
    again.wait_lua("require('bone.setup').none == false").await;
    let screen = again.screen();
    assert!(!screen.contains("Welcome to bone"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_ends_a_dismissed_setup() {
    let bone = Bone::setup()
        .config_file("settings.json", r#"{ "setup": { "skipped": true } }"#)
        .start()
        .await;
    bone.tui().await.wait_text("New session.").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn terminal_page_keys_reach_the_program() {
    let bone = Bone::setup()
        .tui_lua(
            r#"local term = require("bone.terminal")
               term.setup()
               bone.on("ready", function() term.open(nil, { cmd = "cat -v" }) end)"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_lua("bone.ui.panel.focused() ~= nil").await;
    tui.press("pagedown");
    tui.wait_text("^[[6~").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn terminal_sgr_release_names_its_button() {
    let bone = Bone::setup()
        .tui_lua(
            r#"local term = require("bone.terminal")
               term.setup()
               bone.on("ready", function()
                 term.open(nil, { cmd = [[printf '\033[?1000h\033[?1006hMOUSE_READY\n'; exec cat -v]] })
               end)"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    let ready = |l: &str| l.trim() == "MOUSE_READY";
    let screen = tui
        .wait_until("the program to turn on mouse reporting", |s| {
            s.lines().any(ready)
        })
        .await;
    let y = screen.lines().position(ready).unwrap();
    tui.click_at(2, y as u16);
    let s = tui
        .wait_until("a press and a release", |s| s.matches("^[[<").count() >= 2)
        .await;
    let press = s.split("^[[<").nth(1).unwrap();
    let at = press.split('M').next().unwrap();
    assert!(at.starts_with("0;"), "{s}");
    assert!(s.contains(&format!("^[[<{at}M^[[<{at}m")), "{s}");
}

use bone_testkit::{Bone, Gate, Reply, Tui, Value, eventually};

fn user_texts(bone: &Bone) -> Vec<String> {
    bone.model
        .requests()
        .iter()
        .map(|request| {
            request["messages"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|m| m["role"] == "user")
                .and_then(|m| m["content"].as_str())
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

fn models_asked(bone: &Bone) -> Vec<String> {
    bone.model
        .requests()
        .iter()
        .map(|request| request["model"].as_str().unwrap().to_owned())
        .collect()
}

fn rows(tui: &mut Tui, area: &str) -> Vec<String> {
    let a = tui.area(area).unwrap();
    tui.screen()
        .lines()
        .skip(a.y as usize)
        .take(a.height as usize)
        .map(str::to_owned)
        .collect()
}

fn last_line(tui: &mut Tui) -> String {
    tui.screen().lines().last().unwrap_or_default().to_owned()
}

fn eval_is(tui: &mut Tui, expr: &str, want: &str) {
    assert_eq!(tui.eval(expr), want, "{expr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn slash_commands_suggest_complete_and_run() {
    let bone = Bone::setup()
        .replies([
            Reply::text("Reply one."),
            Reply::text("Reply two."),
            Reply::text("Reply three."),
        ])
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("hello");
    tui.wait_text("Reply one.").await;

    tui.type_text("/n");
    let screen = tui.wait_text("start a new session").await;
    assert!(screen.contains("/new"), "{screen}");
    assert!(tui.area("above_prompt").is_some());
    tui.press("tab");
    assert_eq!(tui.prompt_text(), "/new ");
    tui.press("enter");
    tui.wait_gone("Reply one.").await;
    assert_eq!(tui.prompt_text(), "");
    assert!(tui.area("above_prompt").is_none());

    tui.send("/hel");
    tui.wait_text("bone / help").await;
    assert_eq!(tui.context(), "popup");
    tui.type_text("sessions");
    let screen = tui
        .wait_until("the /sessions entry", |s| {
            s.contains("/sessions") && s.contains("ctrl+o")
        })
        .await;
    assert!(!screen.contains("/quit"), "{screen}");
    tui.press("escape");
    assert_eq!(tui.context(), "main");

    tui.send("/bogus");
    tui.wait_text("Unknown command /bogus").await;
    assert_eq!(tui.prompt_text(), "/bogus");
    tui.press("ctrl+u");

    tui.type_text("/s");
    tui.wait_text("/sessions").await;
    tui.press("escape");
    tui.wait_gone("/sessions").await;
    tui.press("ctrl+u");

    tui.send("//not a command");
    tui.wait_text("Reply two.").await;
    tui.send("/etc/hosts has a typo");
    tui.wait_text("Reply three.").await;
    assert_eq!(
        user_texts(&bone),
        ["hello", "/not a command", "/etc/hosts has a typo"]
    );
    assert_eq!(
        bone.model.requests()[1]["messages"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "/new started an empty session"
    );

    tui.send("/quit");
    assert_eq!(tui.quit(), Some(None));
}

#[tokio::test(flavor = "multi_thread")]
async fn slash_menu_lists_arguments_without_a_slash() {
    let bone = Bone::setup()
        .tui_lua(
            "bone.cmd.create('zzarg', function() end, { complete = function() return { 'alpha', 'beta' } end })",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.type_text("/zzar");
    tui.wait_text("/zzarg").await;
    tui.type_text("g a");
    let screen = tui.wait_text("› alpha").await;
    assert!(
        !screen.contains("/alpha") && !screen.contains("beta"),
        "{screen}"
    );
    tui.press("tab");
    assert_eq!(tui.prompt_text(), "/zzarg alpha ");
    tui.press("ctrl+u");
    tui.type_text("/zzarg ");
    let screen = tui.wait_text("  beta").await;
    assert!(screen.contains("› alpha"), "{screen}");
    tui.press("ctrl+u");
    tui.lua("bone.cmd.del('zzarg')");
    tui.type_text("/zzar");
    tui.settle().await;
    let screen = tui.screen();
    assert!(!screen.contains("/zzarg"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn slash_menu_scrolls_when_it_overflows() {
    let bone = Bone::setup()
        .tui_lua(
            "for i = 1, 32 do bone.cmd.create('zz' .. i, function() end, { desc = 'generated ' .. i }) end",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.type_text("/");
    let screen = tui.wait_text("› /agents").await;
    assert!(!screen.contains("generated"), "{screen}");
    tui.press("wheeldown wheeldown pagedown pagedown");
    let screen = tui.wait_text("/queue").await;
    assert!(!screen.contains("/agents"), "{screen}");
    tui.press("tab");
    let picked = tui.prompt_text();
    assert!(
        picked.starts_with('/') && picked.ends_with(' ') && picked != "/agents ",
        "{picked:?}"
    );
    assert!(
        screen.contains(&format!("› {picked}")),
        "{picked:?} {screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn slash_menu_pages_through_every_command() {
    let bone = Bone::setup()
        .tui_lua(
            "for i = 1, 32 do bone.cmd.create('zz' .. i, function() end, { desc = 'generated ' .. i }) end",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.type_text("/");
    tui.wait_text("› /agents").await;
    let mut reached = false;
    for _ in 0..20 {
        tui.press("pagedown");
        if tui.screen().contains("generated") {
            reached = true;
            break;
        }
    }
    assert!(reached, "{}", tui.screen());
    tui.press("tab");
    assert!(
        tui.prompt_text().starts_with("/zz"),
        "{:?}",
        tui.prompt_text()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_popups_take_the_keyboard() {
    let bone = Bone::setup()
        .reply(Reply::call(
            "shell",
            serde_json::json!({"command": "sh go.sh"}),
        ))
        .work_file(
            "go.sh",
            "until [ -f go ]; do sleep 0.02; done; printf a.txt",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        "pid = bone.ui.popup({ lines = function(ctx) \
           return bone.ui.box({ 'width ' .. ctx.width, { { 'red', 'DiffDelete' } } }, { title = 'Pick' }) end, \
         keys = { r = function() picked = 'red'; bone.ui.close(pid) end } })",
    );
    assert_eq!(tui.context(), "popup");
    let screen = tui.screen();
    assert!(
        screen.contains("╭ Pick ")
            && screen.contains("│ width 80 │")
            && screen.contains("│ red      │"),
        "{screen}"
    );
    tui.press("x");
    assert_eq!(tui.prompt_text(), "");
    tui.press("r");
    assert_eq!(tui.context(), "main");
    eval_is(&mut tui, "picked", "red");

    tui.lua("pid = bone.ui.popup({ lines = { 'TL' }, row = 0, col = 0, on_key = function(k) last = k; return true end })");
    let screen = tui.screen();
    assert!(screen.starts_with("TL"), "{screen}");
    tui.press("x");
    eval_is(&mut tui, "last", "x");
    assert_eq!(tui.prompt_text(), "");
    tui.lua("bone.ui.close(pid)");
    assert_eq!(tui.context(), "main");

    tui.lua("pid = bone.ui.popup({ lines = { 'BR' }, row = -1, col = -1 })");
    let screen = tui.screen();
    assert!(screen.lines().last().unwrap().ends_with("BR"), "{screen}");
    tui.lua("bone.ui.close(pid)");
    assert!(!tui.screen().contains("BR"));

    tui.send("go");
    tui.wait_text("Running 1 shell command").await;
    tui.lua("bone.ui.popup({ lines = { 'busy' }, keys = {} })");
    assert_eq!(tui.context(), "popup");
    tui.press("ctrl+c");
    tui.wait_text("Stopped after").await;
    std::fs::write(bone.work_path("go"), "").unwrap();
    assert_eq!(bone.model.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_grows_and_history_recalls() {
    let bone = Bone::setup()
        .replies([
            Reply::text("Reply one."),
            Reply::text("Reply two."),
            Reply::text("Reply three."),
        ])
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 12).await;
    tui.wait_text("New session.").await;
    tui.press("o n e ctrl+j t w o ctrl+j t h r e e");
    let screen = tui.screen();
    assert!(screen.contains(" › one\n   two\n   three"), "{screen}");
    assert_eq!(tui.area("prompt").unwrap().height, 5);
    tui.press("enter");
    tui.wait_text("Reply one.").await;
    assert_eq!(user_texts(&bone), ["one\ntwo\nthree"]);
    assert_eq!(tui.area("prompt").unwrap().height, 3);

    tui.press("up");
    assert_eq!(tui.prompt_text(), "one\ntwo\nthree");
    tui.press("down");
    assert_eq!(tui.prompt_text(), "");

    tui.paste("pasted\ntext");
    assert_eq!(tui.prompt_text(), "pasted\ntext");
    tui.press("ctrl+a ctrl+k");
    assert_eq!(tui.prompt_text(), "pasted\n");
    tui.press("escape");
    assert_eq!(tui.prompt_text(), "pasted\n");
    tui.press("ctrl+c");
    assert_eq!(tui.prompt_text(), "");
    tui.press("ctrl+z");
    assert_eq!(tui.prompt_text(), "pasted\n");
    tui.press("ctrl+c");
    assert_eq!(tui.prompt_text(), "");
    tui.type_text("clear me");
    tui.press("ctrl+c");
    assert_eq!(tui.prompt_text(), "");

    let bulk = "x".repeat(501);
    tui.paste(&format!("{bulk}\r\nend"));
    tui.press("left right");
    let screen = tui.screen();
    assert!(screen.contains("[Pasted text #1 +505 chars]"), "{screen}");
    assert!(!screen.contains("xxxxxxxx"), "{screen}");
    assert_eq!(tui.prompt_text(), format!("{bulk}\nend"));
    tui.press("backspace");
    assert_eq!(tui.prompt_text(), "");
    let screen = tui.screen();
    assert!(!screen.contains("Pasted text"), "{screen}");

    tui.send("first");
    tui.wait_text("Reply two.").await;
    tui.send("second");
    tui.wait_text("Reply three.").await;
    tui.press("up up");
    assert_eq!(tui.prompt_text(), "first");
    tui.press("down");
    assert_eq!(tui.prompt_text(), "second");
    assert_eq!(user_texts(&bone), ["one\ntwo\nthree", "first", "second"]);
}

const PROMPT_BOX: &str = r##"
bone.hl.set("InputBackground", { bg = "#202020" })
bone.ui.prompt = {
  border = { style = "rounded", hl = "InputBorder" },
  background = "InputBackground",
  padding = 1,
  prefix = "› ",
  continuation = "· ",
  placeholder = "Message bone…",
  top = { { " bone ", "InputTitle" }, { fill = "─" } },
  bottom = function(ctx)
    local state = ctx.running and "thinking" or (ctx.focused and "ready" or "away")
    return { { fill = "─" }, " " .. state .. " " .. ctx.rows .. "/" .. ctx.height .. " " }
  end,
}
"##;

#[tokio::test(flavor = "multi_thread")]
async fn lua_draws_the_prompt_box_and_rust_keeps_the_text() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("Late.").held_by(&gate))
        .tui_lua(PROMPT_BOX)
        .start()
        .await;
    let mut tui = bone.tui_sized(20, 12).await;
    tui.wait_text("╰─────── ready 1/1 ╯").await;
    assert_eq!(
        rows(&mut tui, "prompt"),
        [
            "╭ bone ────────────╮",
            "│ › Message bone…  │",
            "╰─────── ready 1/1 ╯",
        ]
    );

    tui.type_text("hello world foo");
    assert_eq!(
        rows(&mut tui, "prompt"),
        [
            "╭ bone ────────────╮",
            "│ › hello world fo │",
            "│ · o              │",
            "╰─────── ready 2/2 ╯",
        ]
    );
    assert_eq!(tui.prompt_text(), "hello world foo");
    let prompt = tui.area("prompt").unwrap();
    assert_eq!(tui.cursor(), Some((prompt.x + 5, prompt.y + 2)));

    tui.lua("bone.prompt.select(6, 11)");
    eval_is(&mut tui, "bone.prompt.selection().text", "world");
    assert_eq!(tui.prompt_text(), "hello world foo");

    tui.lua(r#"bone.ui.panel.open({ id = "notes", dock = "top", size = 1, focus = true, lines = { "N" } })"#);
    tui.wait_lua("bone.ui.panel.focused() == 'notes'").await;
    tui.wait_text("away").await;
    tui.click("prompt");
    tui.wait_text("ready").await;
    tui.lua("bone.ui.panel.get('notes'):close()");

    tui.press("ctrl+u");
    tui.send("go");
    tui.wait_text("thinking 1/1").await;
    assert_eq!(rows(&mut tui, "prompt")[2], "╰──── thinking 1/1 ╯");
    gate.open();
    tui.wait_text("Late.").await;

    tui.resize(12, 10);
    tui.lua(r#"bone.ui.prompt = { border = { style = "single", sides = "tb" }, prefix = "> " }"#);
    tui.type_text("hi");
    assert_eq!(
        rows(&mut tui, "prompt"),
        ["────────────", "> hi", "────────────"]
    );
    assert_eq!(tui.prompt_text(), "hi");

    tui.lua(r#"bone.ui.prompt = { top = function(ctx) return ctx.lines .. " line" end }"#);
    assert_eq!(rows(&mut tui, "prompt"), ["1 line", "hi"]);

    tui.lua(r#"bone.ui.prompt = { prefix = ">", continuation = "..: " }"#);
    assert_eq!(rows(&mut tui, "prompt"), [">   hi"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_prompt_box_is_reported_in_health() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    tui.lua(r#"bone.ui.prompt = { border = "wavy" }"#);
    tui.screen();
    tui.send("/health");
    tui.wait_text("not one of rounded").await;
    let screen = tui.screen();
    assert!(
        screen.contains("switched off after errors: prompt"),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn popup_mouse_hits_topmost_without_clicking_through() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        "bottom = bone.ui.popup({row = 1, col = 2, width = 8, height = 3, lines = {'bottom'}})
         top = bone.ui.win({row = 1, col = 2, width = 4, height = 2, lines = {'top'}})
         bone.on('mouse', function(ev) mouse_event = ev end)",
    );
    tui.screen();
    tui.click_at(5, 2);
    eval_is(
        &mut tui,
        "mouse_event.popup == top and not mouse_event.popup_focused",
        "true",
    );
    eval_is(&mut tui, "mouse_event.popup_row", "2");
    eval_is(&mut tui, "mouse_event.popup_col", "4");
    eval_is(&mut tui, "mouse_event.region == nil", "true");

    tui.lua(
        "bone.ui.close(top)
         bone.on('mouse', function(ev)
           if ev.action == 'down' and ev.popup then
             hit = { popup = ev.popup, focused = ev.popup_focused }
             bone.ui.close(ev.popup)
           end
         end)",
    );
    tui.screen();
    tui.click_at(5, 2);
    eval_is(&mut tui, "hit.popup == bottom and hit.focused", "true");
    eval_is(&mut tui, "bone.ui.is_open(bottom)", "false");
    assert_eq!(tui.context(), "main");

    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    let prompt = tui.area("prompt").unwrap();
    tui.lua(&format!(
        "cover = bone.ui.win({{row = {}, col = {}, width = {}, height = {}, lines = {{'cover'}}}})",
        prompt.y, prompt.x, prompt.width, prompt.height
    ));
    tui.screen();
    tui.click("prompt");
    tui.settle().await;
    eval_is(&mut tui, "bone.ui.panel.focused()", "sessions");
    tui.lua("bone.ui.close(cover)");
    tui.screen();
    tui.click("prompt");
    tui.wait_lua("bone.ui.panel.focused() == nil").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn select_and_suggestions_are_lua() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        "pick = bone.ui.select({ 'apple', 'banana', 'cherry' }, { prompt = 'Fruit', \
           on_choice = function(item, i) chosen = tostring(item) .. ':' .. tostring(i) end })",
    );
    assert_eq!(tui.context(), "popup");
    let screen = tui.screen();
    assert!(
        screen.contains("Fruit") && screen.contains("│ apple") && screen.contains("│ cherry"),
        "{screen}"
    );
    tui.type_text("an");
    let screen = tui.screen();
    assert!(
        screen.contains("│ banana") && !screen.contains("apple") && !screen.contains("cherry"),
        "{screen}"
    );
    tui.press("wheeldown enter");
    eval_is(&mut tui, "chosen", "banana:2");
    assert_eq!(tui.context(), "main");

    tui.lua("pick = bone.ui.select({}, { loading = true, on_choice = function(x) chosen = tostring(x) end })");
    assert!(tui.screen().contains("loading…"));
    tui.lua("pick:set_items({ 'later' })");
    let screen = tui.screen();
    assert!(
        screen.contains("│ later") && !screen.contains("loading…"),
        "{screen}"
    );
    tui.press("escape");
    eval_is(&mut tui, "chosen", "nil");
    assert_eq!(tui.context(), "main");

    tui.lua(
        "pick = bone.ui.select({ 'apple', 'banana' }, { on_delete = function(item, i) \
           deleted = item .. ':' .. i; pick:set_items({ 'banana' }) end })",
    );
    tui.press("down delete");
    eval_is(&mut tui, "deleted", "banana:2");
    tui.press("delete");
    eval_is(&mut tui, "deleted", "banana:1");
    assert_eq!(tui.context(), "popup");
    tui.press("escape");

    tui.lua("bone.ui.suggestions = function(ctx) return { '#' .. #ctx.items .. ' ' .. ctx.items[ctx.selected].name } end");
    tui.type_text("/ne");
    let screen = tui.wait_text("#1 new").await;
    assert!(!screen.contains("start a new session"), "{screen}");
    let above = tui.area("above_prompt").unwrap();
    let prompt = tui.area("prompt").unwrap();
    assert!(above.y + above.height <= prompt.y);
    tui.lua("bone.ui.suggestions = nil");
    let screen = tui.screen();
    assert!(
        !screen.contains("#1 new") && !screen.contains("/new "),
        "{screen}"
    );
    assert_eq!(tui.prompt_text(), "/ne");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_menu_and_actions_are_lua() {
    let bone = Bone::setup()
        .reply(Reply::text("Hello back."))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua("bone.ui.suggestions = function(ctx) return { '/' .. ctx.items[1].name } end");
    tui.type_text("/");
    let screen = tui.wait_text("/agents").await;
    assert!(!screen.contains("/attach"), "{screen}");
    tui.press("ctrl+u");
    tui.lua("bone.ui.suggestions = nil");
    tui.type_text("/");
    tui.settle().await;
    let screen = tui.screen();
    assert!(
        !screen.contains("/agents") && !screen.contains("/attach"),
        "{screen}"
    );
    tui.press("escape ctrl+u");

    tui.lua(
        r#"bone.ui.actions.submit = function()
             if bone.prompt.get() == "shout" then bone.notify("HEY") bone.prompt.set("") return true end
             return false
           end"#,
    );
    tui.send("shout");
    tui.wait_text("HEY").await;
    assert_eq!(tui.prompt_text(), "");
    assert!(bone.model.requests().is_empty());
    tui.send("hello");
    tui.wait_text("Hello back.").await;
    assert_eq!(user_texts(&bone), ["hello"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_menu_rests_on_the_prompt_with_few_matches() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(60, 20).await;
    tui.wait_text("New session.").await;
    tui.type_text("/qu");
    let screen = tui.wait_text("/queue").await;
    let lines: Vec<&str> = screen.split('\n').collect();
    let prompt = lines
        .iter()
        .position(|r| r.trim_end().ends_with("› /qu"))
        .expect(&screen);
    let queue = lines
        .iter()
        .position(|r| r.contains("/queue"))
        .expect(&screen);
    let quit = lines
        .iter()
        .position(|r| r.contains("/quit"))
        .expect(&screen);
    assert!(queue < quit && quit < prompt, "{screen}");
    assert!(lines[queue].starts_with("› /queue"), "{screen}");
    assert!(
        !lines[..prompt]
            .iter()
            .any(|r| r.starts_with('╭') || r.starts_with('╰')),
        "{screen}"
    );
    let above = tui.area("above_prompt").unwrap();
    let area = tui.area("prompt").unwrap();
    assert_eq!(above.y + above.height + 1, area.y + 1, "{screen}");
    assert!(above.height >= 2, "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn standard_ui_has_a_three_row_prompt_and_a_running_statusline() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("Late.").held_by(&gate))
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 16).await;
    tui.wait_text("New session.").await;
    let screen = tui.screen();
    assert!(
        last_line(&mut tui).contains("ctx 0 · session 0"),
        "{screen}"
    );
    let lines: Vec<&str> = screen.split('\n').collect();
    let n = lines.len();
    assert!(lines[n - 3].starts_with(" › Message bone"), "{screen}");
    assert_eq!((lines[n - 4], lines[n - 2]), ("", ""), "{screen}");
    let prompt = tui.area("prompt").unwrap();
    assert_eq!((prompt.y as usize, prompt.height), (n - 4, 3));

    tui.send("hello");
    tui.wait_until("the statusline to say thinking", |s| {
        s.lines().last().unwrap_or_default().contains("thinking")
    })
    .await;
    eval_is(
        &mut tui,
        "(function() local o = {} for _, it in ipairs(bone.ui.statusline({ session = { session_id = 'b', running = true, elapsed = 65 }, width = 120 })) do o[#o + 1] = type(it) == 'table' and it[1] or it end return table.concat(o) end)():find('thinking 1m', 1, true) ~= nil",
        "true",
    );
    gate.open();
    tui.wait_until("the turn to end", |s| {
        !s.lines().last().unwrap_or_default().contains("thinking")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_styles_the_prompt_text_and_shows_ghost_text() {
    let bone = Bone::setup()
        .tui_lua(
            r##"
bone.hl.set("Cmd", { fg = "#ff0000", bold = true, italic = true })
bone.hl.set("Ghost", { fg = "#00ff00" })
bone.ui.prompt_highlight = function(ctx)
  seen = ctx.text
  local out = { highlights = {} }
  local s, e = ctx.text:find("^/%w+")
  if s then
    out.highlights[1] = { row = 0, from = s - 1, to = e, hl = "Cmd" }
  end
  if ctx.text == "/he" then out.ghost = "lp"; out.ghost_hl = "Ghost" end
  return out
end
"##,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.type_text("/he");
    tui.wait_until("the ghost text", |s| {
        s.lines().any(|l| l.trim_end().ends_with("› /help"))
    })
    .await;
    eval_is(&mut tui, "seen", "/he");
    assert_eq!(tui.prompt_text(), "/he");
    tui.type_text(" x");
    let screen = tui
        .wait_until("the ghost text to go", |s| {
            s.lines().any(|l| l.trim_end().ends_with("› /he x"))
        })
        .await;
    assert!(!screen.contains("/help x"), "{screen}");
    eval_is(&mut tui, "seen", "/he x");
    assert_eq!(tui.prompt_text(), "/he x");
    let (x, y) = tui.find_text("› /he x").unwrap();
    let fg = |tui: &mut Tui, col: u16| tui.colors(x + 2 + col, y).0;
    assert_eq!([fg(&mut tui, 0), fg(&mut tui, 2)], ["#ff0000", "#ff0000"]);
    assert_ne!(fg(&mut tui, 4), "#ff0000");
    assert_eq!(tui.modifiers(x + 2, y), "BOLD | ITALIC");
    tui.lua("bone.prompt.select({ row = 0, col = 0 }, { row = 0, col = 2 })");
    assert_ne!(fg(&mut tui, 1), "#ff0000");
    assert_eq!(fg(&mut tui, 2), "#ff0000");
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_edits_the_prompt_by_position_range_and_selection() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.type_text("hello world");
    tui.lua(r#"events = {}; bone.on("prompt", function(ev) events[#events + 1] = ev end)"#);
    tui.lua("bone.prompt.set_cursor({ row = 0, col = 5 }); bone.prompt.insert(',')");
    assert_eq!(tui.prompt_text(), "hello, world");
    eval_is(&mut tui, "bone.prompt.cursor().col", "6");
    let screen = tui.screen();
    assert!(screen.contains("› hello, world"), "{screen}");

    tui.lua("bone.prompt.select(7, 12)");
    eval_is(&mut tui, "bone.prompt.selection().text", "world");
    eval_is(&mut tui, "events[#events].selection.start.col", "7");
    tui.type_text("there");
    assert_eq!(tui.prompt_text(), "hello, there");
    eval_is(&mut tui, "bone.prompt.selection()", "nil");

    tui.lua(r#"bone.prompt.set_range({ row = 0, col = 0 }, { row = 0, col = 5 }, "hi\nyou")"#);
    assert_eq!(tui.prompt_text(), "hi\nyou, there");
    eval_is(&mut tui, "bone.prompt.cursor().row", "1");
    eval_is(&mut tui, "bone.prompt.get_range(0, 2)", "hi");
    eval_is(&mut tui, "bone.prompt.offset({ row = 1, col = 0 })", "3");
    eval_is(&mut tui, "bone.prompt.position(4).col", "1");
    eval_is(&mut tui, "#bone.prompt.lines()", "2");
    let screen = tui.screen();
    assert!(screen.contains("› hi\n   you, there"), "{screen}");

    tui.lua("bone.prompt.select({ row = 1, col = 3 }, { row = 1, col = 10 })");
    tui.press("backspace");
    assert_eq!(tui.prompt_text(), "hi\nyou");
    tui.lua("bone.prompt.select(0, 2)");
    tui.press("left");
    assert_eq!(tui.prompt_text(), "hi\nyou");
    eval_is(&mut tui, "bone.prompt.selection()", "nil");

    eval_is(
        &mut tui,
        "tostring(select(2, pcall(bone.prompt.set_cursor, 'x'))):find('prompt position', 1, true) ~= nil",
        "true",
    );
    tui.lua("bone.api.prompt_set('again')");
    eval_is(&mut tui, "bone.prompt.get()", "again");
    assert_eq!(tui.prompt_text(), "again");
}

#[tokio::test(flavor = "multi_thread")]
async fn spinner_frames_and_their_pace_are_lua() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"bone.ui.spinner = { frames = { "A", "B" }, interval = 50 }
           bone.ui.statusline = function(ctx) return { "[" .. ctx.spinner .. "]" } end"#,
    );
    tui.wait_text("[A]").await;
    tui.wait_text("[B]").await;
    tui.wait_text("[A]").await;

    tui.lua("bone.ui.spinner = nil");
    let screen = tui
        .wait_until("the default spinner", |s| {
            let line = s.lines().last().unwrap_or_default();
            line.starts_with('[')
                && line.ends_with(']')
                && !line.contains('A')
                && !line.contains('B')
        })
        .await;
    assert!(last_line(&mut tui).chars().count() == 3, "{screen}");

    tui.lua("bone.ui.spinner = { frames = {} }");
    tui.screen();
    tui.send("/health");
    tui.wait_text("bone.ui.spinner needs frames").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_title_and_what_a_selection_copies_are_lua() {
    let bone = Bone::setup()
        .tui_lua(
            r#"bone.ui.title = function(ctx) return "bone: " .. ctx.title end
               bone.on("select", function(ev) picked = ev.text return ev.text:find("keep") ~= nil end)"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.title().as_deref(), Some("bone: [new session]"));

    for (text, copied) in [("keep this", None), ("other one", Some("other one"))] {
        tui.lua(&format!("bone.notify('{text}')"));
        tui.wait_text(text).await;
        let (x, y) = tui.find_text(text).unwrap();
        tui.drag((x, y), (x + 8, y));
        assert_eq!(tui.clipboard().as_deref(), copied, "{text}");
        eval_is(&mut tui, "picked", text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn help_browser_searches_commands_and_keys() {
    let bone = Bone::setup()
        .tui_lua(
            r#"bone.cmd.create("demo", function() demo_ran = true end, { desc = "A custom plugin command", aliases = { "demonstrate" } })"#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    tui.send("/help");
    let screen = tui.wait_text("bone / help").await;
    assert_eq!(tui.context(), "popup");
    assert!(
        screen.contains("Commands") && screen.contains("Docs"),
        "{screen}"
    );
    tui.type_text("demonstrate plugin");
    let screen = tui
        .wait_until("the demo command", |s| s.contains("aliases: demonstrate"))
        .await;
    assert!(
        screen.contains("/demo") && !screen.contains("/quit"),
        "{screen}"
    );
    tui.press("enter");
    assert_eq!(tui.context(), "main");
    assert_eq!(tui.prompt_text(), "/demo ");
    eval_is(&mut tui, "demo_ran == nil", "true");

    tui.press("ctrl+u");
    tui.type_text("a draft");
    tui.press("f1");
    assert_eq!(tui.context(), "popup");
    tui.press("tab");
    tui.type_text("reasoning");
    let screen = tui
        .wait_until("the reasoning key", |s| s.contains("default shortcut"))
        .await;
    assert!(screen.contains("ctrl+r"), "{screen}");
    tui.press("tab");
    tui.type_text("lua hooks");
    tui.wait_text("› customizing/customizing-core.md").await;
    tui.press("down");
    tui.wait_text("› Hooks ").await;
    tui.press("enter");
    let screen = tui
        .wait_until("the Hooks doc", |s| s.contains("lua.md: Hooks"))
        .await;
    assert!(screen.contains("### Hooks"), "{screen}");
    tui.press("escape");
    assert_eq!(tui.context(), "popup");
    let screen = tui.screen();
    assert!(
        screen.contains("lua hooks") && !screen.contains("### Hooks"),
        "{screen}"
    );
    tui.press("escape");
    assert_eq!(tui.context(), "main");
    assert_eq!(tui.prompt_text(), "a draft");

    tui.press("ctrl+u");
    tui.send("/help");
    tui.wait_text("bone / help").await;
    tui.press("tab");
    tui.type_text("super+v");
    let screen = tui.wait_text("Command+V").await;
    assert!(screen.contains("super+v"), "{screen}");
    tui.press("ctrl+u");
    tui.type_text("ctrl+5");
    tui.wait_text("No matches.").await;
    tui.press("escape");
    assert_eq!(tui.context(), "main");
}

#[tokio::test(flavor = "multi_thread")]
async fn help_browser_opens_docs() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    eval_is(
        &mut tui,
        "(function()
           local names = {}
           for _, d in ipairs(bone._docs) do names[d.name .. '.md'] = true end
           for _, d in ipairs(bone.docs.list()) do
             if d.name:match('^customizing') and not names[d.name] then return false end
           end
           return true
         end)()",
        "true",
    );

    tui.send("/help");
    tui.wait_text("bone / help").await;
    tui.press("tab tab");
    tui.type_text("customizing/customizing-tui");
    tui.wait_text("customizing/customizing-tui").await;
    tui.press("enter");
    let screen = tui
        .wait_until("the TUI customizing doc", |s| {
            s.contains("# Customizing the TUI's look and behavior")
        })
        .await;
    assert!(
        screen.contains("customizing/customizing-tui.md"),
        "{screen}"
    );
    tui.press("escape");
    let screen = tui.screen();
    assert!(
        screen.contains("bone / help") && screen.contains("customizing/customizing-tui"),
        "{screen}"
    );
    tui.press("escape");
    assert_eq!(tui.context(), "main");

    tui.send("/help customizing");
    tui.wait_text("# Customizing bone").await;
    tui.press("escape");
    assert_eq!(tui.context(), "main");

    tui.send("/help hooks");
    let screen = tui
        .wait_until("the Hooks doc", |s| s.contains("lua.md: Hooks"))
        .await;
    assert_eq!(tui.context(), "popup");
    assert!(
        screen.contains("### Hooks") && screen.contains("1-"),
        "{screen}"
    );
    tui.press("pagedown");
    let screen = tui.screen();
    assert!(!screen.contains("### Hooks"), "{screen}");
    tui.press("escape");
    assert_eq!(tui.context(), "main");

    tui.send("/help no-such-thing-anywhere");
    tui.wait_text("no help for no-such-thing-anywhere").await;
    assert_eq!(tui.context(), "main");
}

#[tokio::test(flavor = "multi_thread")]
async fn health_in_a_pager() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    tui.lua("bone.health('mine', function() return 'warn', 'look here' end)");
    tui.send("/health");
    let screen = tui
        .wait_until("the whole report", |s| {
            s.contains("✓ provider: fake at http")
        })
        .await;
    assert_eq!(tui.context(), "popup");
    assert!(
        screen.contains("✓ terminal: TERM=")
            && screen.contains("clipboard:")
            && screen.contains("! mine: look here")
            && screen.contains("all · ↑↓ scroll · esc close"),
        "{screen}"
    );
    tui.press("escape");
    assert_eq!(tui.context(), "main");
    assert!(!tui.screen().contains("✓ provider"));
}

#[tokio::test(flavor = "multi_thread")]
async fn health_shows_the_last_lua_error_in_full() {
    let bone = Bone::setup()
        .reply(Reply::text("Fine."))
        .tui_lua(
            "local function boom() error('kaboom') end\nbone.on('submit', function() boom() end)",
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 40).await;
    tui.wait_text("New session.").await;
    tui.send("x");
    tui.wait_text("Fine.").await;
    tui.send("/health");
    let screen = tui
        .wait_until("the Lua error", |s| {
            s.contains("last error:") && s.contains("✓ core lua")
        })
        .await;
    assert!(
        screen.contains("kaboom") && screen.contains("stack traceback"),
        "the full error, not one line: {screen}"
    );
    assert!(screen.contains("tui.lua:1: in upvalue 'boom'"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn model_command_picks_and_adds_models() {
    let bone = Bone::setup()
        .core_lua(
            r#"
local base = bone.config.providers.fake.base_url
bone.config.provider = "fake"
bone.config.providers.ds = { base_url = base, model = "d1" }
bone.config.providers.extra = { base_url = base, model = "e1" }
bone.rpc.register("t.model_child", function(_, ctx)
  local info = assert(bone.session.create({
    title = "model child",
    owner = { session_id = ctx.session_id, call_id = ctx.call_id, name = "model-child" },
    model = { provider = "ds", model = "d1" },
  }))
  return info.session_id
end)
"#,
        )
        .replies([
            Reply::text("Answer one."),
            Reply::text("Answer two."),
            Reply::text("Answer three."),
            Reply::text("Answer four."),
        ])
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;

    tui.press("alt+m");
    tui.wait_text("fake has one model; /model adds another")
        .await;
    assert!(bone.model.requests().is_empty());

    tui.send("/model");
    let screen = tui.wait_text("Edit providers…").await;
    let at = |row: &str| {
        screen
            .find(row)
            .unwrap_or_else(|| panic!("{row} in {screen}"))
    };
    let order = [
        "│ fake",
        "● fake",
        "│ Other providers",
        "  ds · d1",
        "  extra · e1",
        "Edit providers…",
    ];
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{screen}");
    tui.type_text("q9");
    tui.wait_text("+ add q9").await;
    tui.press("enter");
    tui.wait_text("enter add anyway").await;
    assert!(bone.model.requests().is_empty());
    tui.press("enter");
    tui.wait_text("Saved · Model = fake · q9").await;
    tui.wait_until("the statusline to name the model", |s| {
        s.lines().any(|l| l.starts_with("fake · q9 · "))
    })
    .await;
    tui.send("one");
    tui.wait_text("Answer one.").await;
    assert_eq!(models_asked(&bone), ["q9"]);
    eventually("settings.json to list q9", || {
        let settings: Value =
            serde_json::from_str(&bone.read_config("settings.json")).unwrap_or(Value::Null);
        settings["providers"]["fake"]["models"]
            .as_array()
            .is_some_and(|models| models.iter().any(|m| m == "q9"))
    })
    .await;

    tui.send("/model");
    tui.wait_text("Edit providers…").await;
    tui.type_text("d1");
    tui.press("enter");
    tui.wait_text("Saved · Model = ds · d1").await;
    tui.send("two");
    tui.wait_text("Answer two.").await;
    assert_eq!(models_asked(&bone), ["q9", "d1"]);

    tui.send("/model q7");
    tui.wait_text("Saved · Model = ds · q7").await;
    tui.send("three");
    tui.wait_text("Answer three.").await;
    assert_eq!(models_asked(&bone), ["q9", "d1", "q7"]);
    let settings: Value = serde_json::from_str(&bone.read_config("settings.json")).unwrap();
    assert!(
        settings["providers"]["ds"]["models"].is_null(),
        "{settings}"
    );

    tui.send("/model q8");
    tui.wait_text("Saved · Model = ds · q8").await;
    let main_session = tui.eval("bone.chat.session().session_id");

    tui.lua("bone.rpc.call('t.model_child', {}, function(id, err) child, child_err = id, err end)");
    tui.wait_lua("child ~= nil or child_err ~= nil").await;
    assert_eq!(tui.eval("child_err"), "nil");
    let child_session = tui.eval("child");
    tui.lua(&format!("bone.api.open_session('{child_session}')"));
    tui.wait_lua(&format!(
        "bone.chat.session().session_id == '{child_session}'"
    ))
    .await;

    tui.send("/model");
    tui.wait_text("Edit providers…").await;
    tui.type_text("q10");
    tui.wait_text("+ add q10").await;
    tui.press("enter");
    tui.wait_text("enter add anyway").await;
    tui.press("enter");
    tui.wait_text("model: ds · q10 (this agent only)").await;
    eventually("settings.json to add q10 without the session model", || {
        let settings: Value =
            serde_json::from_str(&bone.read_config("settings.json")).unwrap_or(Value::Null);
        settings["providers"]["ds"]["models"]
            .as_array()
            .is_some_and(|models| {
                models.iter().any(|m| m == "q10") && !models.iter().any(|m| m == "d1")
            })
    })
    .await;

    tui.lua(&format!("bone.api.open_session('{main_session}')"));
    tui.wait_lua(&format!(
        "bone.chat.session().session_id == '{main_session}'"
    ))
    .await;

    tui.send("four");
    tui.wait_text("Answer four.").await;
    assert_eq!(models_asked(&bone), ["q9", "d1", "q7", "q8"]);
    assert_eq!(user_texts(&bone), ["one", "two", "three", "four"]);

    tui.send("/model");
    tui.wait_text("Edit providers…").await;
    tui.type_text("q7");
    tui.wait_text("+ add q7").await;
    tui.press("enter");
    tui.wait_text("enter add anyway").await;
    tui.press("enter");
    tui.wait_text("Saved · Model = ds · q7").await;

    tui.send("/model q8");
    tui.wait_text("Saved · Model = ds · q8").await;
    tui.send("/model");
    tui.wait_text("Edit providers…").await;
    tui.type_text("q7");
    tui.press("delete");
    tui.wait_text("removed q7").await;
    tui.wait_text("+ add q7").await;
    assert_eq!(tui.context(), "popup");
    eventually("settings.json to drop q7", || {
        let settings: Value =
            serde_json::from_str(&bone.read_config("settings.json")).unwrap_or(Value::Null);
        settings["providers"]["ds"]["models"]
            .as_array()
            .is_some_and(|models| !models.iter().any(|m| m == "q7"))
    })
    .await;
}

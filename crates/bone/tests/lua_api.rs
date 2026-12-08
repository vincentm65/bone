use bone_testkit::{Bone, Gate, Reply, Tui, Value, json};

fn last_user(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    let message = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
    match &message["content"] {
        Value::String(text) => text.clone(),
        parts => parts
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect(),
    }
}

fn check(tui: &mut Tui, cases: &[(&str, &str)]) {
    for (expr, want) in cases {
        assert_eq!(&tui.eval(expr), want, "{expr}");
    }
}

fn data(tui: &mut Tui, expr: &str) -> Value {
    let text = tui.eval(&format!("bone.json.encode({expr})"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{expr} gave {text:?}: {e}"))
}

fn lua_error(tui: &mut Tui, code: &str) -> String {
    tui.inner()
        .run_lua("=test", code)
        .expect_err(&format!("{code} should fail"))
}

#[tokio::test(flavor = "multi_thread")]
async fn tui_lua_advertises_its_capabilities() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    for name in [
        "tui.keymaps",
        "tui.local_events",
        "tui.command_specs",
        "tui.dynamic_options",
        "tui.panels",
        "tui.prompt_edit",
        "tui.chat_data",
        "tui.model",
        "tui.rpc",
        "jobs.streaming",
        "plugins.lifecycle",
    ] {
        assert_eq!(
            tui.eval(&format!("bone.has_capability('{name}')")),
            "true",
            "{name}"
        );
        assert_eq!(
            tui.eval(&format!("bone.capabilities['{name}']")),
            "true",
            "{name}"
        );
    }
    check(
        &mut tui,
        &[
            ("bone.has_capability('tui.no_such_feature')", "false"),
            ("bone.api_version", "1"),
            ("bone.api_info().side", "tui"),
            ("bone.api_info().version", "1"),
            ("bone.api_info().os", std::env::consts::OS),
            ("bone.api_info().capabilities['tui.keymaps']", "true"),
        ],
    );
}

const KEYS_AND_EVENTS: &str = r#"
bone.o.tool_preview_lines = 3
bone.keymap.set("f2", "/sessions")
bone.keymap.set("ctrl+g", function() bone.cmd("hello world") end)
bone.keymap.set("a", function() bone.ui.close(pop) end, { context = "popup" })
bone.keymap.del("ctrl+n")
bone.cmd.create("hello", function(c) bone.notify("hi " .. c.args) end, { desc = "greet" })
bone.on("turn/started", function(ev) seen_text = ev.text end)
bone.on("submit", function(ev)
  if ev.text == "skip" then return false end
  return ev.text:upper()
end)
bone.on("ready", function() bone.notify("ready! " .. bone.o.tool_preview_lines) end)
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_tui_lua_maps_keys_adds_commands_and_listens_to_events() {
    let bone = Bone::setup()
        .reply(Reply::text("first answer"))
        .reply(Reply::text("second answer"))
        .tui_lua(KEYS_AND_EVENTS)
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("ready! 3").await;
    assert_eq!(tui.eval("bone.o.tool_preview_lines"), "3");

    tui.press("ctrl+g");
    tui.wait_text("hi world").await;

    tui.type_text("/hel");
    tui.wait_text("greet").await;
    tui.press("escape ctrl+u");

    tui.press("f2");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    tui.press("escape");
    tui.wait_lua("bone.ui.panel.focused() == nil").await;

    tui.lua("pop = bone.ui.popup({ lines = { 'A POPUP' } })");
    tui.wait_text("A POPUP").await;
    assert_eq!(tui.context(), "popup");
    tui.press("a");
    tui.wait_gone("A POPUP").await;
    assert_eq!(tui.context(), "main");

    tui.send("hello");
    tui.wait_text("first answer").await;
    assert_eq!(last_user(&bone.model.requests()[0]), "HELLO");
    assert_eq!(tui.eval("seen_text"), "HELLO");

    tui.press("ctrl+n");
    tui.settle().await;
    let screen = tui.screen();
    assert!(
        screen.contains("HELLO") && screen.contains("first answer"),
        "{screen}"
    );

    tui.send("skip");
    assert_eq!(tui.prompt_text(), "");
    tui.send("next");
    tui.wait_text("second answer").await;
    let requests = bone.model.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(last_user(&requests[1]), "NEXT");
    assert!(!requests[1].to_string().contains("skip"));
}

const OPTIONS: &str = r#"
changes = {}
bone.o.define("plugin_limit", 2, {
  type = "integer",
  desc = "limit for the plugin",
  on_change = function(new, old) changes[#changes + 1] = new .. ":" .. old end,
})
bone.o.define("plugin_mode", "fast", { choices = { "fast", "slow" } })
bad_default = not pcall(function() bone.o.define("bad_default", "x", { type = "integer" }) end)
duplicate = not pcall(function() bone.o.define("plugin_limit", 3) end)
wrong_type = not pcall(function() bone.o.plugin_limit = "x" end)
wrong_choice = not pcall(function() bone.o.plugin_mode = "medium" end)
old_changes, new_changes = 0, 0
bone.o.define("drop_probe", 1, {
  type = "integer",
  on_change = function() old_changes = old_changes + 1 end,
})
bone.o.del("drop_probe")
bone.o.define("drop_probe", 1, {
  type = "integer",
  on_change = function() new_changes = new_changes + 1 end,
})
"#;

#[tokio::test(flavor = "multi_thread")]
async fn dynamic_options_validate_and_report_changes() {
    let bone = Bone::setup().tui_lua(OPTIONS).start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    check(
        &mut tui,
        &[
            ("bone.o.plugin_limit", "2"),
            ("bone.o.get('plugin_limit')", "2"),
            ("bad_default", "true"),
            ("duplicate", "true"),
            ("wrong_type", "true"),
            ("wrong_choice", "true"),
            ("bone.o.plugin_mode", "fast"),
        ],
    );
    assert_eq!(
        data(&mut tui, "bone.o.info('plugin_limit')"),
        json!({"type": "integer", "value": 2, "default": 2, "desc": "limit for the plugin"})
    );
    assert_eq!(
        data(&mut tui, "bone.o.info('plugin_mode').choices"),
        json!(["fast", "slow"])
    );

    tui.lua("bone.o.plugin_limit = 5");
    check(
        &mut tui,
        &[("changes[1]", "5:2"), ("bone.o.get('plugin_limit')", "5")],
    );
    tui.lua("bone.o.plugin_limit = 5");
    assert_eq!(tui.eval("#changes"), "1");
    assert_eq!(
        data(&mut tui, "bone.o.info('plugin_limit')")["default"],
        json!(2)
    );

    tui.lua("bone.o.apply('plugin_limit=9')");
    check(
        &mut tui,
        &[
            ("changes[2]", "9:5"),
            ("bone.o.apply('plugin_limit?')", "plugin_limit=9"),
        ],
    );
    let names = data(&mut tui, "bone.o.names()");
    assert!(names.as_array().unwrap().contains(&json!("plugin_limit")));
    let listed = data(&mut tui, "bone.o.list()");
    assert!(
        listed
            .as_array()
            .unwrap()
            .contains(&json!("plugin_limit=9"))
    );

    tui.lua("bone.o.drop_probe = 2");
    assert_eq!(tui.eval("old_changes .. ':' .. new_changes"), "0:1");
    assert_eq!(tui.eval("bone.o.del('drop_probe')"), "true");
    assert_eq!(tui.eval("bone.o.del('drop_probe')"), "false");
    assert!(lua_error(&mut tui, "bone.o.drop_probe = 3").contains("unknown option"));
    assert!(lua_error(&mut tui, "bone.o.nope = 1").contains("unknown option"));
}

const COMMANDS: &str = r#"
bone.cmd.create("greet", function(ctx)
  seen = {
    raw = ctx.args,
    command = ctx.command,
    argv = #ctx.argv,
    name = ctx.arguments.name,
    count = ctx.arguments.count,
    enabled = ctx.arguments.enabled,
  }
end, {
  desc = "greet someone",
  aliases = { "greetme" },
  args = {
    { name = "name", required = true },
    { name = "count", type = "integer", default = 2 },
    { name = "enabled", type = "boolean", default = false },
  },
  complete = function(ctx)
    return { { value = ctx.token .. "x", desc = "example" } }
  end,
})
local noop = function() end
collision_alias = not pcall(function() bone.cmd.create("other", noop, { aliases = { "greetme" } }) end)
collision_name = not pcall(function() bone.cmd.create("greetme", noop) end)
bone.cmd.create("gone", noop, { aliases = { "goneby" } })
deleted_once = pcall(function() bone.cmd.del("goneby") end)
deleted_alias = deleted_once and not pcall(function() bone.cmd.del("goneby") end)
bone.cmd.create("new", function() bone.notify("my own new") end)
"#;

#[tokio::test(flavor = "multi_thread")]
async fn user_commands_take_aliases_typed_arguments_and_completion() {
    let bone = Bone::setup().tui_lua(COMMANDS).start().await;
    let mut tui = bone.tui_sized(100, 24).await;
    tui.wait_text("New session.").await;
    check(
        &mut tui,
        &[
            ("collision_alias", "true"),
            ("collision_name", "true"),
            ("deleted_alias", "true"),
            ("bone.cmd.find('greetme')", "greet"),
            ("bone.cmd.find('greet')", "greet"),
            ("bone.cmd.find('goneby')", "nil"),
        ],
    );

    let listed = data(&mut tui, "bone.cmd.list()");
    let greet = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "greet")
        .unwrap();
    assert_eq!(
        *greet,
        json!({"name": "greet", "desc": "greet someone", "aliases": ["greetme"], "complete": true})
    );

    tui.type_text("/greetme b");
    tui.press("tab");
    assert_eq!(tui.prompt_text(), "/greetme bx ");
    tui.press("ctrl+u");
    tui.send("/greetme bob 7 true");
    tui.wait_lua("seen ~= nil").await;
    assert_eq!(
        data(&mut tui, "seen"),
        json!({"raw": "bob 7 true", "command": "greet", "argv": 3, "name": "bob", "count": 7, "enabled": true})
    );
    tui.lua("seen = nil");
    tui.send("/greet amy");
    tui.wait_lua("seen ~= nil").await;
    assert_eq!(
        data(&mut tui, "seen"),
        json!({"raw": "amy", "command": "greet", "argv": 1, "name": "amy", "count": 2, "enabled": false})
    );

    tui.send("/help");
    tui.type_text("greetme");
    tui.wait_text("aliases: greetme").await;
    tui.press("escape");

    tui.send("/new");
    tui.wait_text("my own new").await;

    for (code, want) in [
        ("bone.cmd.create('Upper', function() end)", "lowercase"),
        ("bone.keymap.set('hyper+x', 'submit')", "unknown modifier"),
        (
            "bone.keymap.set('x', 'submit', { context = 'nope context' })",
            "invalid context",
        ),
        ("bone.keymap.set('x', 'nope')", "unknown action"),
    ] {
        let error = lua_error(&mut tui, code);
        assert!(error.contains(want), "{code}: {error}");
    }
}

const LOCAL_EVENTS: &str = r#"
events = {}
local function on(name, store)
  bone.on(name, function(ev) _G[store] = ev; events[#events + 1] = name end)
end
on("prompt", "prompt_event")
on("focus_changed", "focus_event")
on("ui/resize", "resize_event")
on("key/pressed", "key_event")
on("text/pasted", "paste_event")
on("popup/opened", "opened_event")
on("popup/updated", "updated_event")
on("panel/closed", "closed_event")
"#;

#[tokio::test(flavor = "multi_thread")]
async fn local_events_report_what_the_ui_does() {
    let bone = Bone::setup().tui_lua(LOCAL_EVENTS).start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;

    tui.lua("bone.keymap.context('phase2'); bone.keymap.focus('phase2')");
    tui.press("z");
    tui.paste("pasted");
    tui.resize(100, 30);
    tui.lua(
        "w = bone.ui.win{ lines = {'one'} }; bone.ui.update(w, { width = 12 }); bone.ui.close(w)",
    );
    check(
        &mut tui,
        &[
            ("key_event.context", "phase2"),
            ("key_event.key", "z"),
            ("paste_event.text", "pasted"),
            ("paste_event.context", "phase2"),
            ("prompt_event.text", "zpasted"),
            ("resize_event.width", "100"),
            ("resize_event.height", "30"),
            ("opened_event.kind", "popup"),
            ("updated_event.id == opened_event.id", "true"),
            ("closed_event.id == opened_event.id", "true"),
            ("focus_event.context", "phase2"),
        ],
    );
    assert_eq!(tui.prompt_text(), "zpasted");
    let events = data(&mut tui, "events");
    let events: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    for name in [
        "prompt",
        "focus_changed",
        "key/pressed",
        "text/pasted",
        "ui/resize",
        "popup/opened",
        "popup/updated",
        "panel/closed",
    ] {
        assert!(events.contains(&name), "{name} missing from {events:?}");
    }

    tui.lua("sizes = {}; bone.on('ui/resize', function(ev) sizes[#sizes + 1] = ev.width .. 'x' .. ev.height end)");
    tui.resize(120, 30);
    tui.resize(120, 30);
    tui.resize(120, 40);
    assert_eq!(data(&mut tui, "sizes"), json!(["120x30", "120x40"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_errors_requests_and_the_prompt() {
    let bone = Bone::setup().reply(Reply::text("hello back")).start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;

    tui.lua("bone.api.exec_lua(\"error('boom')\")");
    tui.wait_text("lua: boom").await;
    let log = tui.eval("table.concat(bone.api.log(20), '\\n')");
    assert!(
        log.contains("boom") && log.contains("stack traceback"),
        "{log}"
    );

    tui.send("hi");
    tui.wait_text("hello back").await;
    tui.lua("bone.request('session/list', {}, function(r, err) listed, listed_err = r, err end)");
    tui.wait_lua("listed ~= nil").await;
    let listed = data(&mut tui, "listed");
    let id = tui.eval("bone.chat.session().session_id");
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["session_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [id.as_str()], "{listed}");

    tui.lua("bone.request('nope/nothing', {}, function(r, err) failed = tostring(r) .. ' ' .. tostring(err) end)");
    tui.wait_lua("failed ~= nil").await;
    let failed = tui.eval("failed");
    assert!(
        failed.starts_with("nil ") && failed.contains("nope/nothing"),
        "{failed}"
    );

    tui.lua("bone.api.prompt_set('from lua'); bone.press('ctrl+e'); bone.press('!')");
    assert_eq!(tui.prompt_text(), "from lua!");
    assert_eq!(tui.eval("bone.prompt.get()"), "from lua!");
    tui.lua("bone.prompt.set('')");
    assert_eq!(tui.prompt_text(), "");
    assert!(lua_error(&mut tui, "error('plain failure')").contains("plain failure"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn system_http_and_defer_run_in_the_background() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    let gate = bone.work_path("gate");
    let slow = format!(
        "while [ ! -e '{}' ]; do sleep 0.01; done; printf slow",
        gate.display()
    );
    tui.lua(&format!(
        "order = {{}}
         bone.system({slow:?}, function(r) order[#order + 1] = r.stdout end)
         bone.system('tr a-z A-Z', {{ stdin = 'fast' }}, function(r) order[#order + 1] = r.stdout end)
         bone.defer(50, function() order[#order + 1] = 'timer' end)
         bone.http({{ url = 'http://127.0.0.1:1/' }}, function(r, err) failed = err ~= nil end)",
    ));
    assert_eq!(tui.eval("#order"), "0");
    tui.wait_lua("#order == 2").await;
    let mut first = [tui.eval("order[1]"), tui.eval("order[2]")];
    first.sort();
    assert_eq!(first, ["FAST", "timer"]);
    std::fs::write(&gate, "").unwrap();
    tui.wait_lua("#order == 3").await;
    assert_eq!(tui.eval("order[3]"), "slow");
    tui.wait_lua("failed ~= nil").await;
    assert_eq!(tui.eval("failed"), "true");
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_reads_turns_items_and_sessions() {
    let bone = Bone::setup()
        .reply(
            Reply::call(
                "shell",
                json!({"command": "while [ ! -e gate ]; do sleep 0.01; done; echo hi"}),
            )
            .and_call("read_file", json!({"path": "missing.txt"})),
        )
        .reply(Reply::text("done"))
        .reply(Reply::error(400, "boom"))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.eval("bone.chat.session().new"), "true");
    assert_eq!(tui.eval("bone.chat.count()"), "0");

    tui.send("go");
    tui.wait_lua("bone.chat.count({ running = true }) == 2")
        .await;
    check(
        &mut tui,
        &[
            ("bone.chat.count({ kind = 'tool', running = true })", "2"),
            ("bone.chat.turns()[1].running", "true"),
            ("bone.chat.turns()[1].outcome", "nil"),
            ("bone.chat.session().running", "true"),
            ("bone.chat.session().new", "false"),
            ("bone.chat.items({ name = 'shell' })[1].done", "false"),
        ],
    );
    std::fs::write(bone.work_path("gate"), "").unwrap();
    tui.wait_text("done").await;
    tui.wait_lua("not bone.chat.session().running").await;
    tui.send("again");
    tui.wait_lua("bone.chat.turns()[2] and bone.chat.turns()[2].outcome ~= nil")
        .await;

    let id = tui.eval("bone.chat.session().session_id");
    let work = std::fs::canonicalize(bone.work_dir()).unwrap();
    let work = work
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    check(
        &mut tui,
        &[
            ("bone.chat.count()", "6"),
            ("bone.chat.count({ kind = 'tool', running = true })", "0"),
            ("bone.chat.count({ kind = 'tool' })", "2"),
            (
                "bone.chat.items({ name = 'read_file' })[1].is_error",
                "true",
            ),
            ("bone.chat.items({ name = 'shell' })[1].is_error", "false"),
            ("bone.chat.count({ error = true })", "2"),
            ("bone.chat.count({ turn = 2 })", "2"),
            ("bone.chat.items({ last = 1 })[1].kind", "notice"),
            (
                "bone.chat.items({ from = 2, to = 3, first = 1 })[1].name",
                "shell",
            ),
            ("bone.chat.item(4).text .. bone.chat.item(4).turn", "done1"),
            ("bone.chat.item(99)", "nil"),
            ("#bone.chat.turns()", "2"),
            (
                "bone.chat.turns()[1].tools .. bone.chat.turns()[1].tool_errors",
                "21",
            ),
            ("bone.chat.turns()[1].outcome", "completed"),
            ("bone.chat.turns()[2].outcome", "failed"),
            (
                "bone.chat.turns()[2].error:find('boom', 1, true) ~= nil",
                "true",
            ),
            (
                "bone.chat.turns()[2].first .. '-' .. bone.chat.turns()[2].last",
                "5-6",
            ),
            ("bone.chat.turns()[2].running", "false"),
            ("bone.chat.turns()[2].text", "again"),
            ("bone.chat.session().cwd", &work),
            ("bone.chat.session().turns", "2"),
            ("bone.chat.session().current", "true"),
            ("bone.chat.session({ session = 'nope' })", "nil"),
            ("bone.chat.count({ session = 'nope' })", "0"),
            (&format!("bone.chat.count({{ session = '{id}' }})"), "6"),
            ("#bone.chat.sessions()", "1"),
            (
                "bone.chat.sessions()[1].session_id == bone.chat.session().session_id",
                "true",
            ),
        ],
    );
    assert!(!id.is_empty());

    tui.lua("bone.chat.items()[1].text = 'changed'");
    assert_eq!(tui.eval("bone.chat.item(1).text"), "go");

    tui.lua("bone.chat.messages(function(m, err) messages, messages_err = m, err end)");
    tui.wait_lua("messages ~= nil").await;
    let roles = data(
        &mut tui,
        "(function() local o = {} for _, m in ipairs(messages) do o[#o + 1] = m.role end return o end)()",
    );
    assert_eq!(
        roles,
        json!(["user", "assistant", "tool", "tool", "assistant", "user"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_changed_by_core_lua_is_reloaded() {
    let bone = Bone::setup()
        .reply(Reply::text("first answer"))
        .core_lua(
            r#"
            bone.rpc.register("t.rewrite", function(args, ctx)
              bone.session.compact(ctx.session_id, { { role = "user", content = args.text } })
              return true
            end)
            bone.rpc.register("t.elsewhere", function(args, ctx)
              local other = bone.session.create({ title = "other" })
              bone.session.append(other.session_id, { role = "user", content = "unrelated" })
              return other.session_id
            end)
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("go");
    tui.wait_text("first answer").await;
    tui.wait_lua("not bone.chat.session().running").await;
    tui.lua("bone.chat.add('note', { text = 'tui only note' })");
    assert_eq!(tui.eval("bone.chat.count({ kind = 'note' })"), "1");

    tui.lua("bone.rpc.call('t.elsewhere', {}, function(r, err) other, other_err = r, err end)");
    tui.wait_lua("other ~= nil or other_err ~= nil").await;
    assert_eq!(tui.eval("other_err"), "nil");
    assert_eq!(tui.eval("bone.chat.count({ kind = 'note' })"), "1");
    assert_eq!(tui.eval("bone.chat.item(1).text"), "go");

    tui.lua("bone.rpc.call('t.rewrite', { text = 'rewritten by core lua' }, function(r, err) rewrite, rewrite_err = r, err end)");
    tui.wait_text("rewritten by core lua").await;
    assert_eq!(tui.eval("rewrite_err"), "nil");
    check(
        &mut tui,
        &[
            ("#bone.chat.items()", "1"),
            ("bone.chat.item(1).text", "rewritten by core lua"),
            ("bone.chat.count({ kind = 'note' })", "0"),
        ],
    );
    let screen = tui.screen();
    assert!(
        !screen.contains("first answer") && !screen.contains("tui only note"),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn tui_lua_calls_the_model_through_the_core() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .core_lua(
            r#"bone.config.provider = "fake"
               bone.config.providers.cheap = { base_url = bone.config.providers.fake.base_url, model = "cheap-model" }"#,
        )
        .reply(Reply::text("Fix typo"))
        .reply(Reply::text("too late").held_by(&gate))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        got, parts = nil, {}
        call = bone.model.complete({ prompt = "name it", system = "short", provider = "cheap" },
          function(d) parts[#parts + 1] = d.text end,
          function(r, err) got = r and r.content or err end)
        "#,
    );
    tui.wait_lua("got ~= nil").await;
    check(
        &mut tui,
        &[("got", "Fix typo"), ("table.concat(parts)", "Fix typo")],
    );
    let request = &bone.model.requests()[0];
    assert_eq!(request["model"], "cheap-model");
    assert_eq!(request["stream"], true);
    assert_eq!(request["messages"][0]["role"], "system");
    assert_eq!(request["messages"][0]["content"], "short");
    assert_eq!(request["messages"][1]["role"], "user");
    assert_eq!(request["messages"][1]["content"], "name it");

    tui.lua(
        r#"
        second = nil
        call2 = bone.model.complete({ prompt = "slow one" }, nil,
          function(r, err) second = r and r.content or ('error: ' .. tostring(err)) end)
        "#,
    );
    tui.wait_requests(&bone, 2).await;
    tui.lua("call2:cancel()");
    tui.wait_lua("second ~= nil").await;
    assert_eq!(tui.eval("second"), "error: cancelled");
    gate.open();
    tui.settle().await;
    assert_eq!(tui.eval("second"), "error: cancelled");
}

#[tokio::test(flavor = "multi_thread")]
async fn tui_lua_calls_core_lua_functions() {
    let bone = Bone::setup()
        .core_lua(
            r#"
            bone.rpc.register("demo.echo", function(args, ctx)
              return "Review " .. args.args
            end)
            bone.rpc.register("demo.where", function(args, ctx)
              return { saved = args.text, nested = args.nested }
            end)
            bone.rpc.register("demo.fail", function() error("it broke") end)
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(
        r#"
        bone.rpc.call("demo.echo", { name = "review", args = "src/x.rs" }, function(text) expanded = text end)
        bone.rpc.call("demo.where", { text = "remember", nested = { n = 3, list = { 1, 2 } } }, function(r) where_ = r end)
        bone.rpc.call("nothing.here", {}, function(r, err) failed = err end)
        bone.rpc.call("demo.fail", {}, function(r, err) broke = err end)
        "#,
    );
    tui.wait_lua("expanded ~= nil and where_ ~= nil and failed ~= nil and broke ~= nil")
        .await;
    assert_eq!(tui.eval("expanded"), "Review src/x.rs");
    assert_eq!(
        data(&mut tui, "where_"),
        json!({"saved": "remember", "nested": {"n": 3, "list": [1, 2]}})
    );
    assert!(tui.eval("failed").contains("no function nothing.here"));
    assert!(tui.eval("broke").contains("it broke"));
}

fn lines(screen: &str) -> Vec<&str> {
    screen
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

const LONG_USER_VIEW: &str = r#"
bone.ui.views.user = function(item)
  local out = {}
  for i = 1, 12 do out[i] = { { "user line " .. i, "Normal" } } end
  return out
end
"#;

const CLICKS_AND_SCROLL: &str = r#"
bone.ui.layout = { "chat" }
bone.ui.views.assistant = function(item)
  return { { { "reply " .. item.index, "Normal" } } }
end
clicks = {}
bone.on("select", function(ev) selected = ev.text end)
bone.on("mouse", function(ev)
  clicks[#clicks + 1] = ev
  return ev.button == "right" or ev.index == 2
end)
"#;

#[tokio::test(flavor = "multi_thread")]
async fn lua_sees_clicks_on_chat_items_and_scrolls_the_chat() {
    let bone = Bone::setup()
        .reply(Reply::text("ok"))
        .tui_lua(&format!("{LONG_USER_VIEW}\n{CLICKS_AND_SCROLL}"))
        .start()
        .await;
    let mut tui = bone.tui_sized(30, 6).await;
    tui.wait_text("New session.").await;
    tui.send("go");
    let screen = tui.wait_text("reply 2").await;
    assert!(screen.ends_with("reply 2"), "{screen}");

    assert_eq!(data(&mut tui, "bone.chat.view()")["rows"], json!(13));
    check(
        &mut tui,
        &[
            ("bone.chat.view().follow", "true"),
            (
                "bone.chat.view().first .. '-' .. bone.chat.view().last",
                "1-2",
            ),
        ],
    );
    assert_eq!(
        data(&mut tui, "bone.chat.at(0, 5)"),
        json!({"index": 2, "line": 1})
    );
    assert_eq!(
        data(&mut tui, "bone.chat.at(0, 4)"),
        json!({"index": 1, "line": 12})
    );

    tui.click_at(0, 5);
    assert_eq!(
        data(
            &mut tui,
            "{ clicks[1].action, clicks[1].button, clicks[1].index, clicks[1].line, clicks[1].y, clicks[2].action }"
        ),
        json!(["down", "left", 2, 1, 5, "up"])
    );
    tui.click_at(0, 1);
    assert_eq!(
        data(
            &mut tui,
            "{ clicks[3].index, clicks[3].line, clicks[3].region }"
        ),
        json!([1, 9, "chat"])
    );

    let row = tui.screen().lines().nth(1).unwrap().to_owned();
    tui.lua("selected = nil");
    tui.click_at(0, 1);
    tui.screen();
    assert_eq!(tui.eval("selected"), "nil");
    tui.drag((0, 1), (8, 1));
    tui.screen();
    let selected = tui.eval("selected");
    assert!(
        !selected.is_empty() && selected != "nil" && row.starts_with(&selected),
        "{selected:?} from {row:?}"
    );

    let top = tui.screen().lines().next().unwrap().to_owned();
    tui.lua("selected = nil");
    tui.drag((0, 0), (8, 0));
    tui.screen();
    let selected = tui.eval("selected");
    assert!(
        !selected.is_empty() && selected != "nil" && top.starts_with(&selected),
        "{selected:?} from {top:?}"
    );

    tui.lua("selected = nil");
    tui.drag((0, 5), (5, 5));
    tui.screen();
    assert_eq!(tui.eval("selected"), "nil");

    assert_eq!(tui.eval("bone.chat.scroll_to(1)"), "true");
    let screen = tui.screen();
    assert!(screen.starts_with("user line 1\n"), "{screen}");
    assert_eq!(tui.eval("bone.chat.view().follow"), "false");
    tui.lua("bone.chat.scroll(3)");
    assert!(tui.screen().starts_with("user line 4\n"));
    tui.lua("bone.chat.scroll('bottom')");
    assert!(tui.screen().ends_with("reply 2"));
    assert_eq!(tui.eval("bone.chat.view().follow"), "true");
    assert_eq!(tui.eval("bone.chat.scroll_to(9)"), "false");
}

const END_REGION: &str = r#"
bone.ui.layout = { "chat", "gap" }
bone.ui.regions.gap = { size = 1, render = function()
  return bone.chat.view().follow and {} or { "END" }
end }
"#;

#[tokio::test(flavor = "multi_thread")]
async fn regions_see_the_chat_back_at_its_end() {
    let bone = Bone::setup()
        .reply(Reply::text("ok"))
        .tui_lua(&format!("{LONG_USER_VIEW}\n{END_REGION}"))
        .start()
        .await;
    let mut tui = bone.tui_sized(30, 6).await;
    tui.wait_text("New session.").await;
    tui.send("go");
    let screen = tui.wait_text("ok").await;
    assert!(!screen.contains("END"), "{screen}");

    tui.lua("bone.chat.scroll(-3)");
    tui.wait_text("END").await;
    tui.lua("bone.chat.scroll(3)");
    let screen = tui.wait_gone("END").await;
    assert!(screen.contains("ok"), "{screen}");

    tui.wheel((5, 2), true);
    tui.wait_text("END").await;
    for _ in 0..4 {
        tui.wheel((5, 2), false);
    }
    tui.wait_gone("END").await;
    assert_eq!(tui.eval("bone.chat.view().follow"), "true");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_keeps_its_scroll_while_another_session_is_open() {
    let bone = Bone::setup()
        .reply(Reply::text("first"))
        .reply(Reply::text("second"))
        .tui_lua(LONG_USER_VIEW)
        .start()
        .await;
    let mut other = bone.tui_sized(40, 12).await;
    other.wait_text("New session.").await;
    other.send("go");
    other.wait_text("first").await;
    let first = other.eval("bone.chat.session().session_id");

    let mut tui = bone.tui_sized(40, 12).await;
    tui.wait_text("New session.").await;
    tui.send("go");
    tui.wait_text("second").await;
    let second = tui.eval("bone.chat.session().session_id");
    tui.lua("bone.chat.scroll(-3)");
    tui.screen();
    let scrolled = data(&mut tui, "bone.chat.view()");
    assert_eq!(scrolled["follow"], json!(false), "{scrolled}");

    tui.lua(&format!("bone.api.open_session('{first}')"));
    tui.wait_text("first").await;
    tui.lua(&format!("bone.api.open_session('{second}')"));
    tui.wait_lua(&format!("bone.chat.session().session_id == '{second}'"))
        .await;
    tui.screen();
    let back = data(&mut tui, "bone.chat.view()");
    assert_eq!(
        (&back["top"], &back["follow"]),
        (&scrolled["top"], &scrolled["follow"]),
        "{back}"
    );
}

const OWN_ITEMS: &str = r#"
bone.ui.layout = { "chat" }
bone.ui.views.user = function(item) return { { { "> " .. item.text, "Normal" } } } end
bone.ui.views.assistant = function(item) return { { { item.text, "Normal" } } } end
bone.ui.views.build = function(item, ctx)
  return { { { (item.ok and "✓ " or "… ") .. item.text .. " after " .. (ctx.prev and ctx.prev.kind or "-"), "Normal" } } }
end
"#;

#[tokio::test(flavor = "multi_thread")]
async fn lua_adds_its_own_items_to_the_chat() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(Reply::text("hello").held_by(&gate))
        .tui_lua(OWN_ITEMS)
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 6).await;
    tui.wait_text("New session.").await;
    tui.send("go");
    tui.wait_requests(&bone, 1).await;
    tui.wait_text("> go").await;
    assert_eq!(
        tui.eval("bone.chat.add('build', { text = 'building' })"),
        "build-1"
    );
    gate.open();
    let screen = tui.wait_text("hello").await;
    assert_eq!(
        lines(&screen),
        ["> go", "… building after user", "hello"],
        "{screen}"
    );
    tui.wait_lua("not bone.chat.session().running").await;
    assert_eq!(
        lines(&tui.screen()),
        ["> go", "… building after user", "hello"]
    );

    assert_eq!(
        tui.eval("bone.chat.update('build-1', { ok = true, text = 'built' })"),
        "true"
    );
    let screen = tui.wait_text("✓ built after user").await;
    assert_eq!(lines(&screen), ["> go", "✓ built after user", "hello"]);
    assert_eq!(
        data(
            &mut tui,
            "(function() local i = bone.chat.items({ kind = 'build' })[1] return { i.id, i.kind, i.index, i.ok } end)()"
        ),
        json!(["build-1", "build", 2, true])
    );

    assert_eq!(tui.eval("bone.chat.remove('build-1')"), "true");
    let screen = tui.wait_gone("built").await;
    assert_eq!(lines(&screen), ["> go", "hello"]);
    assert_eq!(tui.eval("bone.chat.update('build-1', {})"), "false");
    assert_eq!(tui.eval("bone.chat.remove('build-1')"), "false");
    let error = lua_error(&mut tui, "bone.chat.add('tool', {})");
    assert!(error.contains("not a built-in kind"), "{error}");
    tui.lua("bone.chat.add('note', { text = 'plain note' })");
    tui.wait_text("plain note").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_items_around_an_item() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(
            Reply::call("shell", json!({"command": "echo a"}))
                .and_call("shell", json!({"command": "echo b"})),
        )
        .reply(Reply::call("shell", json!({"command": "echo c"})).held_by(&gate))
        .reply(Reply::text("all done"))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("go");
    tui.wait_requests(&bone, 2).await;
    tui.wait_lua("bone.chat.count({ kind = 'tool', running = false }) == 2")
        .await;
    tui.lua("bone.chat.add('note', { text = 'between' })");
    gate.open();
    tui.wait_text("all done").await;
    assert_eq!(tui.eval("bone.chat.count({ kind = 'tool' })"), "3");

    for (query, want) in [
        ("{ around = 2, kind = 'tool' }", json!([2, 3])),
        ("{ around = 5, kind = 'tool' }", json!([5])),
        (
            "{ around = 5, kind = { 'tool', 'note' } }",
            json!([2, 3, 4, 5]),
        ),
        ("{ around = 1, kind = 'tool' }", json!({})),
    ] {
        let got = data(
            &mut tui,
            &format!(
                "(function() local o = {{}} for _, i in ipairs(bone.chat.items({query})) do o[#o + 1] = i.index end return o end)()"
            ),
        );
        assert_eq!(got, want, "{query}");
    }
}

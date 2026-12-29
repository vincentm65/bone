use bone_testkit::{Bone, Gate, Reply, Tui, json};

const BLANK: &str = r#"
local actions = {}
for k, v in pairs(bone.ui.actions) do actions[k] = v end
bone.ui.clear()
for k, v in pairs(actions) do bone.ui.actions[k] = v end
bone.ui.divider = function() return {} end
"#;

const GATED_SCRIPT: &str = "until [ -f go ]; do sleep 0.02; done; printf a.txt";

fn group_exists(tui: &mut Tui, name: &str) -> String {
    tui.eval(&format!(
        "(function() for _, n in ipairs(bone.hl.names()) do if n == '{name}' then return true end end return false end)()"
    ))
}

fn lines(screen: &str) -> Vec<&str> {
    screen.lines().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_library_replaces_the_defaults() {
    let bone = Bone::setup()
        .reply(Reply::text("answered"))
        .config_file("library", "x\n")
        .config_file(
            "libraries/x/tui/defaults.lua",
            r#"bone.keymap.set("enter", "submit")"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    let shown = tui.eval("bone.o.show_reasoning");
    tui.press("ctrl+r");
    tui.settle().await;
    assert_eq!(tui.eval("bone.o.show_reasoning"), shown);
    tui.send("x");
    tui.wait_text("answered").await;
    assert_eq!(bone.model.requests().len(), 1);

    let standard = Bone::start().await;
    let mut tui = standard.tui().await;
    tui.wait_text("New session.").await;
    let shown = tui.eval("bone.o.show_reasoning");
    tui.press("ctrl+r");
    assert_ne!(tui.eval("bone.o.show_reasoning"), shown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_library_module_extends_a_builtin_module() {
    let bone = Bone::setup()
        .config_file("library", "mine\n")
        .config_file(
            "libraries/mine/tui/defaults.lua",
            "bone.builtin(\"tui/defaults.lua\")\n",
        )
        .config_file(
            "libraries/mine/lua/bone/ui/layout.lua",
            r#"
            local M = bone.builtin("bone.ui.layout")
            local setup = M.setup
            function M.setup(opts)
              setup(opts)
              bone.ui.regions.top = function() return { "MINE" } end
            end
            return M
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 10).await;
    let screen = tui.wait_text("MINE").await;
    assert!(screen.contains(" › Message bone"), "{screen}");
    let e = tui.eval_err(r#"bone.builtin("bone.nope")"#);
    assert!(e.contains("no built-in runtime file"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_draws_the_statusline_and_divider_and_a_broken_one_is_reported() {
    let bone = Bone::setup()
        .tui_lua(
            r#"
            bone.ui.statusline = function(ctx)
              return { { "<" .. ctx.title .. ">", "Accent" }, "%=", tostring(ctx.popup) }
            end
            bone.ui.layout = nil
            bone.ui.divider = function(ctx)
              return { "[", tostring(ctx.width), "]", { fill = "=" } }
            end
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 10).await;
    let screen = tui.wait_text("<[new session]>").await;
    assert!(
        screen.contains("<[new session]>                      nil"),
        "{screen}"
    );
    assert!(screen.contains("[40]====="), "{screen}");
    tui.resize(80, 10);
    tui.press("ctrl+o");
    tui.wait_text("panel").await;
    tui.press("escape");

    tui.lua("bone.ui.statusline = function() error('bad bar') end");
    let screen = tui.wait_gone("<[new session]>").await;
    let log = tui.eval("table.concat(bone.api.log(20), '\\n')");
    assert!(
        log.contains("bad bar") && log.contains("redefined"),
        "{log}\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_tool_views_and_highlights() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "sh go.sh"})))
        .reply(Reply::text("finished"))
        .work_file("go.sh", GATED_SCRIPT)
        .tui_lua(
            r#"
            bone.o.tool_detail = "rows"
            bone.ui.tool_views.shell = function(ev)
              if not ev.done then return { title = "running " .. ev.arguments.command } end
              return {
                title = { { "ran ", "ToolName" }, { ev.arguments.command, "ToolPath" } },
                lines = { "out: " .. ev.output },
              }
            end
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 14).await;
    tui.send("go");
    tui.wait_text("◌ running sh go.sh").await;
    std::fs::write(bone.work_path("go"), "").unwrap();
    let screen = tui.wait_text("finished").await;
    assert!(
        screen.contains("    ran sh go.sh\n    out: a.txt"),
        "{screen}"
    );

    assert_eq!(tui.eval("bone.api.colors_name()"), "black");
    tui.lua("bone.hl.set('ToolPath', { fg = '#010203', bold = true })");
    assert_eq!(tui.eval("bone.hl.get('ToolPath').fg"), "#010203");
    tui.lua("bone.hl.set('Mine', { fg = 'red', underline = true, strikethrough = true })");
    assert_eq!(tui.eval("bone.hl.get('Mine').underline"), "true");
    assert_eq!(tui.eval("bone.hl.get('Mine').strikethrough"), "true");
    tui.lua("bone.colorscheme('graphite')");
    assert_eq!(tui.eval("bone.api.colors_name()"), "graphite");
    assert_eq!(tui.eval("bone.hl.get('ToolPath').fg"), "#010203");
    assert_eq!(tui.eval("bone.hl.get('Mine').strikethrough"), "true");
    let e = tui.eval_err("bone.colorscheme('nope')");
    assert!(e.contains("no colorscheme named nope"), "{e}");
    assert_eq!(tui.eval("bone.api.colors_name()"), "graphite");
}

#[tokio::test(flavor = "multi_thread")]
async fn colorschemes_replace_only_their_own_groups() {
    let bone = Bone::setup()
        .config_file(
            "plugins/todo/tui.lua",
            "bone.hl.set('TodoDone', { link = 'Dim', strikethrough = true })",
        )
        .tui_lua("bone.colorscheme('black')")
        .config_file(
            "colors/mine.lua",
            "bone.colorscheme('black')\nbone.hl.set('Dim', { fg = '#0a0b0c' })",
        )
        .config_file(
            "colors/broken.lua",
            "bone.hl.set('Only', { fg = 'red' })\nerror('boom')",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.eval("bone.hl.get('TodoDone').strikethrough"), "true");
    assert_eq!(
        tui.eval("bone.hl.get('TodoDone').fg"),
        tui.eval("bone.hl.get('Dim').fg")
    );

    tui.lua("bone.colorscheme('mine')");
    assert_eq!(tui.eval("bone.api.colors_name()"), "mine");
    assert_eq!(tui.eval("bone.hl.get('TodoDone').fg"), "#0a0b0c");
    assert_eq!(group_exists(&mut tui, "PopupBorder"), "true");
    assert_eq!(group_exists(&mut tui, "Dim"), "true");

    let e = tui.eval_err("bone.colorscheme('broken')");
    assert!(e.contains("boom"), "{e}");
    assert_eq!(tui.eval("bone.api.colors_name()"), "mine");
    tui.lua("bone.hl.set('After', { fg = 'blue' })");
    tui.lua("bone.colorscheme('graphite')");
    assert_eq!(group_exists(&mut tui, "Only"), "false");
    assert_eq!(tui.eval("bone.hl.get('After').fg"), "blue");
    assert_eq!(tui.eval("bone.hl.get('TodoDone').fg"), "#8a8a8a");
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_load_with_modules_and_colors() {
    let bone = Bone::setup()
        .config_file(
            "plugins/demo/lua/demo/init.lua",
            "return { hi = function() return 'from module' end }",
        )
        .config_file(
            "plugins/demo/colors/demo.lua",
            "bone.hl.set('Normal', { fg = '#123456' })",
        )
        .config_file(
            "plugins/demo/tui.lua",
            "bone.cmd.create('demo', function() bone.notify(require('demo').hi()) end)",
        )
        .config_file("plugins/_off/tui.lua", "error('should not load')")
        .tui_lua("bone.cmd.create('demo2', function() bone.cmd('demo') end)")
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("/demo2");
    tui.wait_text("from module").await;
    assert_eq!(tui.eval("table.concat(bone.plugins, ',')"), "demo");
    tui.lua("bone.colorscheme('demo')");
    assert_eq!(tui.eval("bone.hl.get('Normal').fg"), "#123456");
    let log = tui.eval("table.concat(bone.api.log(50), '\\n')");
    assert!(!log.contains("should not load"), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_names_that_leave_the_plugins_folder_load_nothing() {
    let bone = Bone::setup()
        .config_file("outside/tui.lua", "LEAKED = true")
        .start()
        .await;
    let outside = bone.config_path("outside");
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.send("/plugins load ../outside");
    tui.wait_text("no plugin ../outside in the plugins folder")
        .await;
    tui.send(&format!("/plugins load {}", outside.display()));
    let shown = outside.display().to_string();
    tui.wait_text(&format!("no plugin {}", &shown[..3])).await;
    assert_eq!(tui.eval("tostring(LEAKED)"), "nil");
    assert_eq!(tui.eval("table.concat(bone.plugins, ',')"), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn views_are_lua_and_can_be_replaced() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "sh go.sh"})).thinking("pondering"))
        .reply(Reply::text("# Done"))
        .work_file("go.sh", GATED_SCRIPT)
        .tui_lua(
            r#"
            bone.ui.layout = nil
            bone.ui.regions.thinking = nil
            bone.ui.prompt = { prefix = "› " }
            bone.ui.views.reasoning = function(item, ctx)
              if ctx.region == "chat" then return nil end
              return { { { "∴ " .. item.text, "Reasoning" } } }
            end
            bone.ui.views.user = function(item, ctx)
              return { { { "you: " .. item.text, "UserMessage" } } }
            end
            bone.ui.views.assistant = function(item, ctx)
              return bone.ui.markdown(item.text, ctx.width, "")
            end
            bone.ui.regions.above_prompt = {
              size = "auto", max = 2,
              render = function(ctx)
                if #bone.chat.items({ kind = "assistant" }) > 0 then return nil end
                local r = bone.chat.items({ kind = "reasoning", last = 1 })[1]
                if not r then return nil end
                return bone.ui.render(r, ctx.width)
              end,
            }
            bone.ui.regions.right = {
              size = 12,
              render = function(ctx)
                return { "side " .. ctx.height, { { fill = ".", hl = "Dim" } } }
              end,
            }
            bone.ui.regions.top = function(ctx)
              return { "== " .. (ctx.session and ctx.session.title or "?") .. " ==" }
            end
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 14).await;
    tui.send("hello");
    let screen = tui.wait_text("∴ pondering").await;
    let rows = lines(&screen);
    assert_eq!(rows[0], "== hello ==", "{screen}");
    assert!(
        rows[1].starts_with("you: hello") && rows[1].ends_with("│side 9"),
        "{screen}"
    );
    assert!(rows[2].ends_with("│............"), "{screen}");
    assert!(
        !rows[1..12]
            .iter()
            .any(|r| r.contains("pondering") && !r.starts_with("∴")),
        "{screen}"
    );
    let above = rows
        .iter()
        .position(|r| r.starts_with("∴ pondering"))
        .expect(&screen);
    assert!(rows[above + 1].starts_with("›"), "{screen}");

    std::fs::write(bone.work_path("go"), "").unwrap();
    let screen = tui
        .wait_until("the answer without the reasoning", |s| {
            s.contains("\nDone") && !s.contains("∴")
        })
        .await;
    assert!(!screen.contains("# Done"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_view_is_reported_and_drawn_plainly() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "sh go.sh"})))
        .work_file("go.sh", GATED_SCRIPT)
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 14).await;
    tui.send("hello");
    tui.wait_text("Running sh go.sh").await;
    tui.lua("bone.ui.views.notice = function() error('bad view') end");
    tui.press("ctrl+c");
    let screen = tui.wait_text("! cancelled").await;
    std::fs::write(bone.work_path("go"), "").unwrap();
    let log = tui.eval("table.concat(bone.api.log(20), '\\n')");
    assert!(log.contains("bad view"), "{log}\n{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_lua_views_rust_draws_plain_text() {
    let bone = Bone::setup()
        .reply(Reply::text("\n\n# Title\n- item\n").thinking("hmm\n"))
        .tui_lua(BLANK)
        .start()
        .await;
    let mut tui = bone.tui_sized(40, 12).await;
    tui.send("hello **world**");
    let screen = tui.wait_text("- item").await;
    assert!(
        screen.starts_with("> hello **world**\n\n# Title\n- item\n\n"),
        "{screen}"
    );
    tui.lua("bone.ui.views.reasoning = function(item) return { '~ ' .. item.text } end");
    let screen = tui.wait_text("~ hmm").await;
    assert!(
        screen.starts_with("> hello **world**\n~ hmm\n\n# Title"),
        "{screen}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blank_slate_draws_only_text() {
    let bone = Bone::setup().tui_lua(BLANK).start().await;
    let mut tui = bone.tui_sized(30, 6).await;
    tui.settle().await;
    assert!(tui.screen().trim().is_empty());
    tui.type_text("hi");
    tui.press("alt+enter");
    tui.type_text("you");
    assert_eq!(tui.screen(), "\n\n\n\nhi\nyou");

    tui.lua("bone.ui.prompt = { prefix = '> ', placeholder = { { 'say', 'Dim' } } }");
    let screen = tui.screen();
    assert!(screen.ends_with("> hi\n  you"), "{screen}");
    tui.press("ctrl+u backspace ctrl+u");
    let screen = tui.screen();
    assert!(screen.ends_with("> say"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn markdown_and_terminal_are_not_built_in_without_plugins() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    let none = tui.eval(
        r#"(function()
            local removed = { md = true, term = true, terminal = true }
            for _, c in ipairs(bone.cmd.list()) do
              if removed[c.name] then return false end
              for _, alias in ipairs(c.aliases) do
                if removed[alias] then return false end
              end
            end
            return true
          end)()"#,
    );
    assert_eq!(none, "true");
    for key in ["ctrl+]", "ctrl+5"] {
        tui.press(key);
        tui.settle().await;
        assert_eq!(tui.context(), "main", "{key}");
        let names: Vec<String> = tui.areas().into_iter().map(|(n, _)| n).collect();
        assert!(
            !names.iter().any(|n| n.starts_with("panel:")),
            "{key}: {names:?}"
        );
    }
    assert_eq!(tui.eval("require('bone.help').markdown == nil"), "true");
    assert_eq!(tui.eval("not pcall(require, 'bone.ui.terminal')"), "true");
    assert_eq!(
        tui.eval("not pcall(bone.builtin, 'bone.ui.terminal')"),
        "true"
    );
}

const DEMO_PLUGIN: &str = r#"
local m = require("demo.mod")
loads = (loads or 0) + 1
cur = bone.plugin.current().name
bone.keymap.set("f5", function()
  f5_hits = (f5_hits or 0) + 1
  bone.notify("demo f5 " .. m.v)
end)
bone.keymap.set("f6", function() bone.ui.panel.open({ id = "late", lines = { "late" } }) end)
bone.cmd.create("demo", function() end, { desc = "demo" })
bone.on("prompt", function() demo_prompt = (demo_prompt or 0) + 1 end)
bone.o.define("demo_level", 1)
bone.keymap.context("demo-ctx")
bone.ui.panel.open({ id = "demo", lines = { "demo panel" } })
bone.job.start("sleep 30", { on_exit = function() demo_job_exit = true end })
local st = bone.plugin.state()
st.count = (st.count or 0) + 1
bone.plugin.on_shutdown(function() shutdowns = (shutdowns or 0) + 1 end)
"#;

#[tokio::test(flavor = "multi_thread")]
async fn plugins_own_what_they_create_and_unload_cleanly() {
    let bone = Bone::setup()
        .config_file("plugins/corepart/core.lua", "COREPART = true")
        .tui_lua(
            r#"
            bone.keymap.set("f8", function() bone.notify("user f8") end)
            unloaded = {}
            bone.on("plugin/unloaded", function(ev) unloaded[#unloaded + 1] = ev.name end)
            "#,
        )
        .start()
        .await;
    bone.write_config("plugins/demo/lua/demo/mod.lua", "return { v = 1 }");
    bone.write_config("plugins/demo/tui.lua", DEMO_PLUGIN);
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;

    tui.send("/plugins load demo");
    tui.wait_lua("loads == 1").await;
    assert_eq!(tui.eval("cur .. loads"), "demo1");
    tui.press("f6 f5");
    tui.wait_text("demo f5 1").await;
    assert_eq!(tui.eval("#bone.ui.panel.list()"), "2");
    assert_eq!(tui.eval("bone.cmd.find('demo') ~= nil"), "true");

    tui.send("/plugins unload demo");
    tui.wait_lua("shutdowns == 1").await;
    assert_eq!(tui.eval("#bone.ui.panel.list()"), "0");
    assert_eq!(tui.eval("bone.cmd.find('demo') == nil"), "true");
    assert_eq!(tui.eval("pcall(bone.o.get, 'demo_level')"), "false");
    assert_eq!(tui.eval("pcall(bone.keymap.focus, 'demo-ctx')"), "false");
    assert_eq!(tui.eval("package.loaded['demo.mod']"), "nil");
    assert_eq!(tui.eval("unloaded[1]"), "demo");
    tui.wait_lua("bone.job.list()[1].running == false").await;
    assert_eq!(tui.eval("demo_job_exit"), "nil");
    tui.lua("demo_prompt = 0");
    tui.type_text("x");
    tui.press("backspace");
    assert_eq!(tui.eval("demo_prompt"), "0");
    tui.press("f5");
    tui.settle().await;
    assert_eq!(tui.eval("f5_hits"), "1");
    tui.press("f8");
    tui.wait_text("user f8").await;
    let saved: serde_json::Value =
        serde_json::from_str(&bone.read_config("state/tui/demo.json")).unwrap();
    assert_eq!(saved["count"], 1);

    bone.write_config("plugins/demo/lua/demo/mod.lua", "return { v = 2 }");
    tui.send("/plugins reload demo");
    tui.wait_text("not loaded").await;
    tui.send("/plugins load demo");
    tui.wait_lua("loads == 2").await;
    tui.press("f5");
    tui.wait_text("demo f5 2").await;
    tui.send("/plugins reload demo");
    tui.wait_lua("loads == 3").await;
    assert_eq!(tui.eval("shutdowns .. ':' .. loads"), "2:3");
    assert!(
        tui.eval("bone.inspect(bone.plugin.list())")
            .contains("demo")
    );
    let saved: serde_json::Value =
        serde_json::from_str(&bone.read_config("state/tui/demo.json")).unwrap();
    assert_eq!(saved["count"], 2);

    tui.shutdown();
    assert_eq!(tui.eval("shutdowns"), "3");
    let saved: serde_json::Value =
        serde_json::from_str(&bone.read_config("state/tui/demo.json")).unwrap();
    assert_eq!(saved["count"], 3);

    tui.send("/plugins unload nope");
    tui.wait_text("no plugin nope").await;

    tui.send("/plugins list");
    let screen = tui.wait_text("corepart (tui loaded, core loaded)").await;
    assert!(screen.contains("demo (tui loaded)"), "{screen}");
    tui.send("/plugins reload corepart");
    tui.wait_text("corepart: tui and core reloaded").await;
    tui.send("/plugins reload demo");
    tui.wait_text("demo: tui reloaded").await;
    tui.send("/plugins reload");
    tui.wait_text("core configuration reloaded").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn views_redraw_when_chat_data_they_read_changes() {
    let gate = Gate::new();
    let bone = Bone::setup()
        .reply(
            Reply::call("shell", json!({"command": "sh go.sh"}))
                .and_call("shell", json!({"command": "sh go.sh"}))
                .held_by(&gate),
        )
        .reply(Reply::text("finished"))
        .work_file("go.sh", GATED_SCRIPT)
        .tui_lua(
            r#"
            renders = 0
            bone.ui.views.user = function(item)
              renders = renders + 1
              local n = #bone.chat.items({ kind = "tool", from = item.index })
              return { { { "you: " .. item.text .. " [" .. n .. " tools]", "Normal" } } }
            end
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 20).await;
    tui.send("go");
    tui.wait_text("you: go [0 tools]").await;
    gate.open();
    tui.wait_text("you: go [2 tools]").await;
    std::fs::write(bone.work_path("go"), "").unwrap();
    tui.wait_text("finished").await;
    let before = tui.eval("renders");
    tui.screen();
    tui.screen();
    assert_eq!(tui.eval("renders"), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn views_can_ask_to_be_drawn_again() {
    let bone = Bone::setup()
        .reply(Reply::text("ok"))
        .tui_lua(
            r#"
            ticks = 0
            bone.ui.views.user = function(item)
              ticks = ticks + 1
              bone.chat.refresh_in(1)
              return { { { "tick " .. ticks, "Normal" } } }
            end
            "#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 10).await;
    tui.send("go");
    tui.wait_text("tick 1").await;
    tui.wait_text("tick 2").await;

    let e = tui.eval_err("bone.chat.refresh_in(10)");
    assert!(e.contains("only works inside a chat view"), "{e}");
    tui.lua("bone.ui.views.user = function(i) return { { { 'plain', 'Normal' } } } end");
    tui.wait_text("plain").await;
    tui.lua("bone.chat.redraw(1) bone.chat.redraw()");
    tui.wait_text("plain").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reload_reruns_the_defaults_and_keeps_option_values() {
    let bone = Bone::setup()
        .tui_lua(r#"bone.o.define("my_opt", 1, { type = "integer" })"#)
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    tui.lua(r#"bone.o.my_opt = 5 bone.o.queue_mode = "next""#);
    assert_ne!(tui.eval("bone.ui.actions.dismiss()"), "EDITED");

    bone.write_config("library", "x\n");
    bone.write_config(
        "libraries/x/lua/bone/menu.lua",
        "bone.ui.actions.dismiss = function() return 'EDITED' end",
    );
    assert!(tui.reload());
    let log = tui.eval("table.concat(bone.api.log(5), '\\n')");
    assert!(log.contains("Lua configuration reloaded"), "{log}");

    assert_eq!(tui.eval("bone.ui.actions.dismiss()"), "EDITED");
    assert_eq!(tui.eval("bone.o.my_opt"), "5");
    assert_eq!(tui.eval("bone.o.queue_mode"), "next");
    assert_eq!(tui.eval("type(bone.ui.divider)"), "function");
    tui.wait_text("New session.").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reload_starts_a_fresh_lua_state() {
    let bone = Bone::setup()
        .reply(Reply::text("answered"))
        .tui_lua(
            r##"
            bone.keymap.set("f5", "/hello")
            bone.cmd.create("hello", function() bone.notify("hi") end)
            bone.on("submit", function() return false end)
            bone.hl.set("UserMessage", { fg = "#123456" })
            bone.ui.views.custom_kind = function() return {} end
            fresh = (fresh or 0) + 1
            bone.plugin.on_shutdown(function()
              local f = io.open(bone.config_dir .. "/shut-down", "w")
              f:write("x")
              f:close()
            end)
            "##,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.eval("bone.cmd.find('hello') ~= nil"), "true");
    assert_eq!(tui.eval("bone.hl.get('UserMessage').fg"), "#123456");
    assert!(!bone.config_path("shut-down").exists());

    bone.write_config("tui.lua", "");
    assert!(tui.reload());
    assert!(bone.config_path("shut-down").exists(), "shutdown hooks ran");
    assert_eq!(tui.eval("fresh"), "nil");
    assert_eq!(tui.eval("bone.cmd.find('hello') ~= nil"), "false");
    assert_ne!(tui.eval("bone.hl.get('UserMessage').fg"), "#123456");
    tui.press("f5");
    tui.settle().await;
    assert_eq!(tui.prompt_text(), "");
    tui.send("go");
    tui.wait_text("answered").await;
    assert_eq!(bone.model.requests().len(), 1);
    assert_eq!(tui.eval("type(bone.ui.views.user)"), "function");
    assert_eq!(
        tui.eval(
            "bone.ui.views.custom_kind == nil and bone.ui.views.reasoning ~= nil and bone.ui.regions.chat_empty ~= nil and bone.ui.layout ~= nil"
        ),
        "true"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn code_blocks_are_colored_by_their_language() {
    let bone = Bone::start().await;
    let mut tui = bone.tui().await;
    tui.lua(
        r#"function groups(lang, code)
          local out = {}
          for _, row in ipairs(bone.ui.markdown('```' .. lang .. '\n' .. code .. '\n```', 80)) do
            for i = 3, #row do
              if row[i][2] ~= 'MdCodeBlock' then out[#out + 1] = row[i][2]:gsub('MdCode', '') .. '=' .. row[i][1] end
            end
          end
          return table.concat(out, ' ')
        end"#,
    );
    for (lang, code, want) in [
        (
            "rust",
            "fn f<'a>(x: &'a str) { 'c' } // hi",
            "Keyword=fn String='c' Comment=// hi",
        ),
        (
            "c",
            "/* one\\ntwo */ return 42;",
            "Comment=/* one Comment=two */ Keyword=return Number=42",
        ),
        (
            "python",
            "x = \\\"\\\"\\\"a\\nb\\\"\\\"\\\"\\nprint(x)",
            "String=\"\"\"a String=b\"\"\" Function=print",
        ),
        ("json", "{ \\\"a\\\": true }", "Type=\"a\" Keyword=true"),
        ("diff", "+new\\n-old", "DiffAdd=+new DiffDelete=-old"),
        ("bash", "ls -l", "ShellProgram=ls ShellFlag=-l"),
        ("nope", "return 42", ""),
        ("", "return 42", ""),
    ] {
        assert_eq!(
            tui.eval(&format!("groups(\"{lang}\", \"{code}\")")),
            want,
            "{lang}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn clicking_a_link_opens_all_of_it() {
    let long =
        "https://example.com/a/very/long/path/that/keeps/going/until/it/wraps/at/the/edge.html";
    let bone = Bone::setup()
        .reply(Reply::text(&format!(
            "See {long}. Or [the guide](https://example.com/guide) now. Or https://b.io/xy or https://b.io/x."
        )))
        .start()
        .await;
    let mut tui = bone.tui_sized(60, 20).await;
    tui.lua(
        "os.getenv = function() end
         bone.job.start = function(cmd) opened = cmd[#cmd] end",
    );
    tui.send("go");
    tui.wait_text("Worked for").await;
    for (text, want) in [
        ("example.com/a/very", long),
        ("edge.html", long),
        ("the guide", "https://example.com/guide"),
        ("io/x.", "https://b.io/x"),
        ("See", "nil"),
    ] {
        tui.lua("opened = nil");
        tui.click_text(text);
        tui.settle().await;
        assert_eq!(tui.eval("tostring(opened)"), want, "{}", tui.screen());
    }
}

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bone_core::Core;
use bone_core::scripting;
use bone_gui::{GuiOptions, Headless};
use bone_proto::methods::{
    MessageCompletedParams, ToolOutputParams, ToolStartedParams, TurnFinishedParams,
};
use bone_proto::types::{ChatMessage, ToolCall, TurnOutcome};
use bone_server::Server;

async fn gui(config: &Path, work: &Path) -> Headless {
    std::fs::write(
        config.join("core.lua"),
        r#"bone.config.providers.fake = { base_url = "http://127.0.0.1:9", model = "fake" }"#,
    )
    .unwrap();
    if !config.join("gui-library").exists() && !config.join("library").exists() {
        std::fs::write(config.join("gui-library"), "standard\n").unwrap();
    }
    let loaded = scripting::load_with(config, &|_| None).unwrap();
    let server = Server::new(Arc::new(Core::from_loaded(loaded)));
    let opts = GuiOptions {
        cwd: work.to_string_lossy().into_owned(),
        reconnect: None,
        config_dir: Some(config.to_owned()),
    };
    Headless::start(server.connect_in_process(), opts, 1000.0, 700.0)
        .await
        .unwrap()
}

async fn until(g: &mut Headless, mut done: impl FnMut(&mut Headless) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        g.frame();
        if done(g) || tokio::time::Instant::now() >= deadline {
            return;
        }
        g.settle(Duration::from_millis(20)).await;
    }
}

fn shows(g: &Headless, text: &str) -> bool {
    g.painted.iter().any(|(t, _)| t == text)
}

#[tokio::test(flavor = "multi_thread")]
async fn composer_contains_input_at_each_wrap() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.resize(400.0, 700.0);
    for chars in (1..=100).chain((0..100).rev()) {
        g.gui
            .run_lua("t", &format!("bone.prompt.set(string.rep('a', {chars}))"))
            .unwrap();
        g.frame();
        g.frame();
        g.gui
            .run_lua(
                "t",
                r#"
          local card = assert(bone.gui.rect('prompt'))
          local input = assert(bone.gui.rect('composer-input'))
          local attach = assert(bone.gui.rect('composer-attach'))
          assert(input.y >= card.y + 10, 'input overflows the top of the card')
          assert(input.y + input.h <= card.y + card.h - 10, 'input overflows the bottom of the card')
          assert(attach.y >= input.y + input.h, 'the toolbar is not under the text')
          assert(attach.y + attach.h <= card.y + card.h, 'the toolbar overflows the card')
          if not first_height then first_height = card.h end
          if card.h > first_height then grew = true end
        "#,
            )
            .unwrap_or_else(|e| panic!("{chars} characters: {e}"));
    }
    assert_eq!(g.gui.eval("tostring(grew)").unwrap(), "true");
    assert_eq!(
        g.gui
            .eval("tostring(bone.gui.rect('prompt').h == first_height)")
            .unwrap(),
        "true"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn narrow_new_session_scales_its_welcome_and_composer() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    for width in [200.0, 120.0, 80.0, 40.0] {
        g.resize(width, 700.0);
        for _ in 0..3 {
            g.frame();
        }
        let geometry = g
            .gui
            .eval("(function() local p=bone.gui.rect('prompt'); local i=bone.gui.rect('composer-input'); return table.concat({p.x,p.w,i.x,i.w},',') end)()")
            .unwrap();
        let values: Vec<f32> = geometry.split(',').map(|v| v.parse().unwrap()).collect();
        assert!(
            values[0] >= 0.0 && values[0] + values[1] <= width,
            "{width}: {geometry}"
        );
        assert!(
            values[2] >= values[0] && values[2] + values[3] <= values[0] + values[1],
            "{width}: {geometry}"
        );
        assert!(values[3] > 0.0, "{width}: input collapsed: {geometry}");
        let title = g
            .painted
            .iter()
            .find(|(text, _)| text.contains("Welcome"))
            .map(|(_, rect)| *rect)
            .expect("new-session welcome is painted");
        assert!(
            title.min.x >= 0.0 && title.max.x <= width,
            "{width}: {title:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_chat_shows_plugin_blocks_and_the_next_greeting() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.resize(1000.0, 900.0);
    g.gui
        .run_lua(
            "t",
            r#"
        bone.ui.new_chat.broken = function() error("no") end
        bone.ui.new_chat.demo = function(ctx)
          return { { { "■ ■", "Normal" } }, {}, { "7 tokens in " .. (ctx.width > 40 and "wide" or "narrow") } }
        end
        bone.ui.new_chat.drawn = function(ctx)
          return { node = { text = ctx.width_px > 500 and "drawn wide" or "drawn narrow" }, height = 20 }
        end
        bone.ui.new_chat.tall = function() return { node = { text = "too tall" }, height = 5000 } end
        greetings = require("bone.nodes.window").greetings
      "#,
        )
        .unwrap();
    let shows = |g: &Headless, text: &str| g.painted.iter().any(|(t, _)| t.contains(text));
    g.frame();
    g.frame();
    assert!(shows(&g, "Welcome"));
    assert!(shows(&g, "7 tokens in wide"));
    assert!(shows(&g, "drawn wide"));
    assert!(!shows(&g, "too tall"));
    assert!(!shows(&g, "Review my"));
    g.gui
        .run_lua(
            "t",
            "real = bone.chat.session bone.chat.session = function() return { items = 1, current = true } end bone.gui.invalidate()",
        )
        .unwrap();
    g.frame();
    assert!(!shows(&g, "7 tokens"));
    g.gui
        .run_lua("t", "bone.chat.session = real bone.gui.invalidate()")
        .unwrap();
    g.frame();
    let next = g.gui.eval("greetings[2]").unwrap();
    assert!(shows(&g, &next), "{next}");
    assert!(!shows(&g, "Welcome"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_bar_pieces_do_not_overlap_when_the_window_is_narrow() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
        local usage = require("bone.usage")
        usage.of = function()
          return { model = "claude-sonnet-4-5-20250929", curr = 12000,
                   input = 40000, output = 2000, cached = 32000 }
        end
        local composer = require("bone.nodes.composer")
        bone.gui.view(function(ctx)
          return { width = ctx.width, direction = "column",
            composer.node({ session = { session_id = "s", running = true }, width = ctx.width }) }
        end)
      "#,
        )
        .unwrap();
    for width in [1000.0, 700.0, 520.0, 420.0, 360.0, 300.0, 240.0, 180.0] {
        g.resize(width, 700.0);
        for _ in 0..3 {
            g.frame();
        }
        let texts: Vec<(&String, bone_gui::Rect)> = g
            .painted
            .iter()
            .filter(|(text, _)| text.chars().any(char::is_alphanumeric))
            .map(|(text, rect)| (text, *rect))
            .collect();
        assert!(texts.len() >= 2, "{width}: the bar is not drawn: {texts:?}");
        for (i, (text, rect)) in texts.iter().enumerate() {
            assert!(
                rect.min.x >= -0.5 && rect.max.x <= width + 0.5,
                "{width}: {text:?} is out of the window: {rect:?}"
            );
            for (other, other_rect) in &texts[i + 1..] {
                let apart = rect.max.x <= other_rect.min.x + 0.5
                    || other_rect.max.x <= rect.min.x + 0.5
                    || rect.max.y <= other_rect.min.y + 0.5
                    || other_rect.max.y <= rect.min.y + 0.5;
                assert!(
                    apart,
                    "{width}: {text:?} and {other:?} are painted over each other: \
                     {rect:?} and {other_rect:?}"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn translucent_picker_does_not_stack_backgrounds() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      assert(bone.o.opacity == 0.9)
      local info = bone.gui.window_info
      bone.gui.window_info = function() return { opacity = 0.5 } end
      local sidebar = require('bone.desktop.sidebar')
      sidebar.open()
      local root = require('bone.nodes.window').view({ width = 1000, height = 700 })
      bone.gui.window_info = info
      local function walk(node, f)
        if type(node) ~= 'table' then return nil end
        local hit = f(node)
        if hit then return hit end
        for _, child in ipairs(node) do
          local found = walk(child, f)
          if found then return found end
        end
      end
      -- Docks and the sidebar sit inside the root, not at a fixed index.
      local main = walk(root, function(n)
        if n.overflow == 'hidden' and type(n.bg) == 'string' and n.bg:match('^#') then return n end
      end)
      assert(root.bg == nil, 'root must not cover the translucent canvas')
      assert(main and main.border == nil, 'no chat outline')
      local side = walk(main, function(n)
        if n.id == 'sessions-card' then return n end
      end)
      assert(side, 'the sidebar sits on the chat, not on the canvas')
      assert(main.bg:match('^#%x%x%x%x%x%x$'), 'chat stays opaque')
    "##,
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_chats_keeps_each_scroll_position() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    let fill = |chat: &mut bone_gui::ChatBuffer, name: &str| {
        for i in 0..40 {
            let turn = i as u64 + 1;
            chat.turn_started(turn, &format!("{name} user {i}"));
            chat.message_completed(&MessageCompletedParams {
                session_id: name.into(),
                turn_id: turn,
                message: ChatMessage::Assistant {
                    content: format!("{name} reply {i}"),
                    reasoning: String::new(),
                    tool_calls: vec![],
                    reasoning_state: None,
                },
                usage: None,
            });
            chat.turn_finished(&TurnFinishedParams {
                session_id: name.into(),
                turn_id: turn,
                outcome: TurnOutcome::Completed,
                timing: None,
            });
        }
    };
    fill(&mut g.gui.chats[0], "one");
    g.gui.chats.push(bone_gui::ChatBuffer::new(None));
    fill(&mut g.gui.chats[1], "two");
    g.gui.view.invalidate();
    for _ in 0..4 {
        g.frame();
    }

    g.gui.run_lua("t", "bone.gui.scroll('chat', 200)").unwrap();
    g.frame();
    let first = g.gui.eval("bone.gui.scroll_info('chat').offset").unwrap();
    assert!(first.parse::<f32>().unwrap() > 0.0);

    g.gui.show_chat(1);
    g.frame();
    g.gui.run_lua("t", "bone.gui.scroll('chat', 100)").unwrap();
    g.frame();
    let second = g.gui.eval("bone.gui.scroll_info('chat').offset").unwrap();
    assert!(second.parse::<f32>().unwrap() > 0.0);

    g.gui.show_chat(0);
    g.frame();
    let restored = g.gui.eval("bone.gui.scroll_info('chat').offset").unwrap();
    assert_eq!(restored, first);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_chat_draws_beside_the_one_on_screen() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui.chats.push(bone_gui::ChatBuffer::new(None));
    g.gui
        .run_lua(
            "t",
            r##"
      bone.ui.views.probe = function(item)
        return { lines = { item.text .. " in " .. bone.chat.session().chat } }
      end
      bone.chat.add('probe', { text = 'first' })
      local nodes = require('bone.nodes')
      bone.gui.view(function(ctx)
        return { direction = "row",
          nodes.chat({ chat = 0, width = 0, grow = 1 }),
          nodes.chat({ chat = 1, width = 0, grow = 1 }),
        }
      end)
    "##,
        )
        .unwrap();
    g.gui.show_chat(1);
    g.gui
        .run_lua("t", "bone.chat.add('probe', { text = 'second' })")
        .unwrap();
    g.gui.show_chat(0);
    for _ in 0..3 {
        g.frame();
    }
    let at = |g: &Headless, s: &str| (g.painted.iter()).find(|(t, _)| t.contains(s)).map(|p| p.1);
    let (a, b) = (
        at(&g, "first in 0").unwrap(),
        at(&g, "second in 1").unwrap(),
    );
    assert!(a.min.x < b.min.x);
    g.gui
        .run_lua("t", "assert(bone.gui.scroll_info('chat:1'))")
        .unwrap();

    g.gui.show_chat(1);
    g.gui
        .run_lua(
            "t",
            "assert(bone.gui.scroll_info('chat:1') == nil and bone.gui.scroll_info('chat:0'))",
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(at(&g, "first in 0").is_some() && at(&g, "second in 1").is_some());
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn tiled_composers_stay_put_when_focus_changes() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui.chats.push(bone_gui::ChatBuffer::new(None));
    g.gui.chats[1].turn_started(1, "running");
    g.gui
        .run_lua(
            "t",
            r#"
      local window = require('bone.nodes.window')
      bone.gui.view(function(ctx)
        local root = { direction = 'row' }
        for n = 0, 1 do
          root[#root + 1] = window.column(ctx, { chat = n, width = ctx.width / 2,
            on_focus = function() bone.api.open_session(tostring(n)) end })
        end
        return root
      end)
      function geometry(n)
        local here = bone.chat.session().chat == n
        local input = bone.gui.rect('composer-input' .. (here and '' or n))
        local bar = bone.gui.rect(here and 'prompt' or ('prompt:' .. n))
        return table.concat({ input.x, input.y, input.w, input.h, bar.x, bar.y, bar.w, bar.h }, ',')
      end
    "#,
        )
        .unwrap();
    for draft in ["", "first line\nsecond line", &"wrapped draft ".repeat(150)] {
        g.gui.show_chat(0);
        g.gui
            .run_lua(
                "t",
                &format!("bone.prompt.set({})", serde_json::to_string(draft).unwrap()),
            )
            .unwrap();
        for _ in 0..3 {
            g.frame();
        }
        let before = [
            g.gui.eval("geometry(0)").unwrap(),
            g.gui.eval("geometry(1)").unwrap(),
        ];
        g.gui.show_chat(1);
        for _ in 0..3 {
            g.frame();
            assert_eq!(g.gui.eval("geometry(0)").unwrap(), before[0]);
            assert_eq!(g.gui.eval("geometry(1)").unwrap(), before[1]);
        }
        let x = g.gui.eval("(function() local r = bone.gui.rect('composer-input0'); return r.x + r.w / 2 end)()").unwrap().parse().unwrap();
        let y = g.gui.eval("(function() local r = bone.gui.rect('composer-input0'); return r.y + r.h / 2 end)()").unwrap().parse().unwrap();
        g.click_at(x, y);
        for _ in 0..3 {
            g.frame();
        }
        assert_eq!(g.gui.eval("bone.chat.session().chat").unwrap(), "0");
        assert_eq!(g.gui.eval("bone.prompt.get()").unwrap(), draft);
        g.text("x");
        g.frame();
        assert!(g.gui.eval("bone.prompt.get()").unwrap().contains('x'));
    }
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn scroll_follow_and_input() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui.run_lua("t", r##"
      bone.gui.view(function(ctx)
        return { direction = "column", bg = "#111",
          { id = "list", overflow = "scroll", follow = true, grow = 1, gap = 4,
            { height = 400, bg = "#333", on_click = function(p) clicked = p.x end, on_hover = function(b) hovered = b end, cursor = "pointer" },
            { height = 400, bg = "#444", on_scroll = function(d) end },
          },
          { input = true, placeholder = "Message", padding = 8, bg = "#222", radius = 8 },
        }
      end)
    "##).unwrap();
    g.frame();
    g.frame();
    g.gui.run_lua("t", "local i = bone.gui.scroll_info('list'); assert(i and i.max > 0 and i.offset == i.max, vim and '' or tostring(i and i.offset)..'/'..tostring(i and i.max))").unwrap();
    g.gui
        .run_lua("t", "bone.gui.scroll('list', 'top')")
        .unwrap();
    g.frame();
    g.gui
        .run_lua("t", "assert(bone.gui.scroll_info('list').offset == 0)")
        .unwrap();
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn scrollbar_drag_holds_position_while_following_content_grows() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      count = 100
      bone.gui.view(function()
        return {
          { id = "chat", grow = 1, follow = true,
            list = { count = count, estimate = 30, key = "chat", item = function()
              return { height = 30, { text = "line" } }
            end } },
        }
      end)
    "##,
        )
        .unwrap();
    for _ in 0..4 {
        g.frame();
    }
    let before: f32 = g
        .gui
        .eval("bone.gui.scroll_info('chat').offset")
        .unwrap()
        .parse()
        .unwrap();

    g.button_at(996.0, 650.0, true);
    g.frame();
    g.gui
        .run_lua("t", "count = 110; bone.gui.invalidate()")
        .unwrap();
    g.frame();

    let held: f32 = g
        .gui
        .eval("bone.gui.scroll_info('chat').offset")
        .unwrap()
        .parse()
        .unwrap();
    let max: f32 = g
        .gui
        .eval("bone.gui.scroll_info('chat').max")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        held, before,
        "content growth moved an active scrollbar drag"
    );
    assert!(max > held, "the fixture did not grow");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_makes_only_the_items_in_view() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      made = 0
      builds = 0
      bone.gui.view(function(ctx)
        builds = builds + 1
        return { bg = "#111",
          { id = "chat", grow = 1, follow = true,
            list = { count = 10000, estimate = 40, key = "a", item = function(i)
              made = made + 1
              return { padding = 8, { text = "item " .. i } }
            end } },
        }
      end)
    "##,
        )
        .unwrap();
    for _ in 0..8 {
        g.frame();
    }
    g.gui
        .run_lua("t", "assert(made < 200, 'made ' .. made)")
        .unwrap();
    g.gui
        .run_lua("t", "local i = bone.gui.scroll_info('chat'); assert(i.max > 100000 and i.offset == i.max, i.offset .. '/' .. i.max)")
        .unwrap();
    g.settle(Duration::from_millis(100)).await;
    g.gui.run_lua("t", "builds0, made0 = builds, made").unwrap();
    for _ in 0..5 {
        g.frame();
    }
    g.gui
        .run_lua(
            "t",
            "assert(builds == builds0 and made == made0, builds .. ' ' .. made)",
        )
        .unwrap();
    g.gui
        .run_lua("t", "bone.gui.scroll('chat', 'top'); bone.gui.invalidate()")
        .unwrap();
    for _ in 0..4 {
        g.frame();
    }
    g.gui
        .run_lua("t", "assert(bone.gui.scroll_info('chat').offset == 0)")
        .unwrap();
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_nodes_library_draws_the_chat() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::write(config.path().join("gui-library"), "standard\n").unwrap();
    let mut g = gui(config.path(), work.path()).await;
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
    g.frame();
    g.send("hello there");
    let hello = |g: &Headless| {
        (g.painted.iter())
            .find(|(t, r)| t.contains("hello there") && r.min.y > 60.0)
            .map(|p| p.1)
    };
    let hint = |g: &Headless| {
        (g.painted.iter())
            .find(|(t, _)| {
                t.contains("Ask bone") || t.contains("this turn") || t.contains("next turn")
            })
            .map(|p| p.1)
    };
    until(&mut g, |g| {
        hello(g)
            .zip(hint(g))
            .is_some_and(|(m, h)| m.max.y < h.min.y && m.min.x > 500.0)
            && g.gui.eval("bone.chat.session().items >= 1").unwrap() == "true"
    })
    .await;
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
    g.gui
        .run_lua(
            "t",
            "local s = bone.chat.session(); assert(s.items >= 1, s.items); \
             local i = bone.gui.scroll_info('chat'); assert(i, 'no chat list')",
        )
        .unwrap();
    let (hello, hint) = (
        hello(&g).expect("the message is painted"),
        hint(&g).expect("the composer is painted"),
    );
    assert!(hello.max.y < hint.min.y, "{hello:?} {hint:?}");
    assert!(hello.min.x > 500.0, "{hello:?}");

    g.gui.run_lua("t", "bone.ui.sessions()").unwrap();
    for _ in 0..4 {
        g.frame();
    }
    let chats = (g.painted.iter()).find(|(t, _)| t == "Processes");
    assert!(chats.expect("the sidebar is painted").1.min.x < 200.0);
    g.gui
        .run_lua("t", "bone.ui.panel.focus(nil); bone.prompt.set('/he')")
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    let menu = (g.painted.iter()).find(|(t, _)| t.contains("/help"));
    assert!(menu.expect("the menu is painted").1.max.y < hint.min.y);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_view_paints_where_the_tree_puts_things() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      bone.gui.view(function(ctx)
        return { direction = "column",
          { grow = 1, padding = 10, { text = "top left" } },
          { height = 50, bg = "#336699", direction = "row", justify = "end", padding = 5,
            { text = "bottom right" } },
        }
      end)
    "##,
        )
        .unwrap();
    g.frame();
    g.frame();
    let find = |s: &str| g.painted.iter().find(|(t, _)| t == s).map(|(_, r)| *r);
    let top = find("top left").expect("top text painted");
    let bottom = find("bottom right").expect("bottom text painted");
    assert!(
        (top.min.x - 10.0).abs() < 1.0 && (top.min.y - 10.0).abs() < 1.0,
        "{top:?}"
    );
    assert!((bottom.max.x - 995.0).abs() < 3.0, "{bottom:?}");
    assert!(bottom.min.y > 650.0, "{bottom:?}");
    assert!(
        g.boxes
            .iter()
            .any(|b| (b.height() - 50.0).abs() < 0.5 && b.width() > 990.0)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_from_the_core_is_a_modal_dialog() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    let ev = bone_proto::client::Event {
        method: "ask/requested".into(),
        params: Some(serde_json::json!({
            "ask_id": 7,
            "question": { "text": "Allow shell?", "options": ["allow", "deny"] },
        })),
    };
    g.gui.handle_event(&ev);
    for _ in 0..4 {
        g.frame();
    }
    let text = |g: &bone_gui::Headless, s: &str| g.painted.iter().any(|(t, _)| t == s);
    assert!(
        text(&g, "Allow shell?") && text(&g, "allow") && text(&g, "deny"),
        "{:?}",
        g.painted
    );
    assert!(
        g.boxes
            .iter()
            .any(|b| b.width() >= 999.0 && b.height() >= 699.0)
    );
    assert!(
        !g.boxes
            .iter()
            .any(|b| b.width() < 30.0 && b.height() < 30.0 && b.width() > 0.0),
        "{:?}",
        g.boxes
    );
    let ev = bone_proto::client::Event {
        method: "ask/resolved".into(),
        params: Some(serde_json::json!({ "ask_id": 7 })),
    };
    g.gui.handle_event(&ev);
    for _ in 0..3 {
        g.frame();
    }
    assert!(!text(&g, "Allow shell?"), "closed when answered elsewhere");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_modal_takes_keys_before_a_focused_panel() {
    use bone_gui::{Key, Modifiers};
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
      panel_keys, pastes, modal_keys = {}, {}, {}
      shortcuts, clicks = 0, 0
      bone.keymap.set('ctrl+g', function() shortcuts = shortcuts + 1 end, { context = 'panel' })
      bone.ui.panel.open({ id = 'terminal', dock = 'bottom', focusable = true,
        lines = { 'terminal' }, on_key = function(k)
          if k == 'ctrl+g' then return false end
          panel_keys[#panel_keys + 1] = k
          return true
        end })
      bone.ui.panel.focus('terminal')
      bone.on('paste', function(ev) pastes[#pastes + 1] = ev.text end)
      modal = false
      bone.gui.view(function()
        if not modal then return { text = 'terminal' } end
        if modal == 'empty' then return { block_input = true, text = 'Empty modal' } end
        return { block_input = true,
          { id = 'dialog', autofocus = true, key_guard = 150,
            on_key = function(k)
              modal_keys[#modal_keys + 1] = k
              return k == 'left' or k == 'enter'
            end,
            { text = 'Modal dialog' } },
          { id = 'other', text = 'Other', on_click = function() clicks = clicks + 1 end },
        }
      end)
    "#,
        )
        .unwrap();
    g.frame();
    g.frame();
    g.text("x");
    g.key(Key::ArrowLeft, Modifiers::NONE);
    g.paste("panel paste");
    g.frame();
    assert_eq!(
        g.gui.eval("table.concat(panel_keys, ',')").unwrap(),
        "x,left"
    );
    assert_eq!(g.gui.eval("pastes[1]").unwrap(), "panel paste");

    g.gui
        .run_lua("t", "modal = true; bone.gui.invalidate()")
        .unwrap();
    g.frame();
    g.frame();
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "dialog");
    assert_eq!(g.gui.eval("bone.ui.panel.focused()").unwrap(), "terminal");
    g.text("g");
    g.key(Key::Enter, Modifiers::NONE);
    g.paste("guarded paste");
    g.frame();
    assert_eq!(g.gui.eval("#modal_keys").unwrap(), "0", "opening guard");
    assert_eq!(g.gui.eval("#panel_keys").unwrap(), "2");
    assert_eq!(g.gui.eval("#pastes").unwrap(), "1");

    tokio::time::sleep(Duration::from_millis(200)).await;
    g.text("z");
    g.key(Key::ArrowLeft, Modifiers::NONE);
    g.key(Key::Enter, Modifiers::NONE);
    g.paste("modal paste");
    g.frame();
    assert_eq!(
        g.gui.eval("table.concat(modal_keys, ',')").unwrap(),
        "z,left,enter"
    );
    assert_eq!(g.gui.eval("#panel_keys").unwrap(), "2");
    assert_eq!(g.gui.eval("#pastes").unwrap(), "1");
    assert_eq!(g.gui.draft, "", "the prompt is also untouched");

    g.key(Key::ArrowRight, Modifiers::NONE);
    g.key(Key::Backspace, Modifiers::NONE);
    g.key(Key::Escape, Modifiers::NONE);
    g.key(Key::Tab, Modifiers::NONE);
    g.frame();
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "other");
    g.key(Key::Enter, Modifiers::NONE);
    g.key(Key::ArrowUp, Modifiers::NONE);
    g.frame();
    assert_eq!(g.gui.eval("clicks").unwrap(), "1");
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "dialog");
    assert_eq!(g.gui.eval("#panel_keys").unwrap(), "2");

    g.key(Key::G, Modifiers::CTRL);
    g.frame();
    assert_eq!(g.gui.eval("shortcuts").unwrap(), "1");

    g.gui
        .run_lua("t", "modal = 'empty'; bone.gui.invalidate()")
        .unwrap();
    g.frame();
    g.frame();
    assert_eq!(g.gui.eval("tostring(bone.gui.focused())").unwrap(), "nil");
    g.text("empty");
    for key in [Key::ArrowLeft, Key::Enter, Key::Tab, Key::Escape] {
        g.key(key, Modifiers::NONE);
    }
    g.paste("empty modal paste");
    g.frame();
    assert_eq!(g.gui.eval("#panel_keys").unwrap(), "2");
    assert_eq!(g.gui.eval("#pastes").unwrap(), "1");

    g.gui
        .run_lua("t", "modal = false; bone.gui.invalidate()")
        .unwrap();
    g.frame();
    g.frame();
    g.text("y");
    g.key(Key::ArrowRight, Modifiers::NONE);
    g.paste("panel again");
    g.frame();
    assert_eq!(
        g.gui.eval("table.concat(panel_keys, ',')").unwrap(),
        "x,left,y,right"
    );
    assert_eq!(g.gui.eval("pastes[2]").unwrap(), "panel again");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modal_text_field_edits_before_a_focused_panel() {
    use bone_gui::{Key, Modifiers};
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
      panel_keys, pastes, value = {}, {}, ''
      bone.ui.panel.open({ id = 'terminal', dock = 'bottom', focusable = true,
        lines = { 'terminal' }, on_key = function(k)
          panel_keys[#panel_keys + 1] = k
          return true
        end })
      bone.ui.panel.focus('terminal')
      bone.on('paste', function(ev) pastes[#pastes + 1] = ev.text end)
      bone.gui.view(function()
        return { block_input = true,
          { id = 'search', width = 300, height = 40, text_input = {
            focus = true, on_change = function(text) value = text end,
          } },
        }
      end)
    "#,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    g.text("abc");
    g.frame();
    g.key(Key::ArrowLeft, Modifiers::NONE);
    g.frame();
    g.key(Key::Backspace, Modifiers::NONE);
    g.frame();
    g.paste("X");
    g.frame();
    assert_eq!(g.gui.eval("value").unwrap(), "aXc");
    assert_eq!(g.gui.eval("#panel_keys").unwrap(), "0");
    assert_eq!(g.gui.eval("#pastes").unwrap(), "0");
    assert_eq!(g.gui.eval("bone.ui.panel.focused()").unwrap(), "terminal");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clicked_text_field_in_a_popup_keeps_its_editing_keys() {
    use bone_gui::{Key, Modifiers};
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    g.gui
        .run_lua(
            "t",
            r#"
      value, dialog_keys = '', {}
      local function on_key(k)
        if bone.gui.focused() == 'field' then return false end
        dialog_keys[#dialog_keys + 1] = k
        return true
      end
      bone.ui.popup({ width = 40, height = 12, on_key = on_key, node = function()
        return { id = 'dialog', autofocus = true, focus = {}, on_key = on_key,
          { text = 'A question' },
          { id = 'field', width = 300, height = 40, on_key = on_key, text_input = {
            value = value, on_change = function(text) value = text end,
          } },
        }
      end })
    "#,
        )
        .unwrap();
    until(&mut g, |g| {
        g.gui
            .eval("tostring(bone.gui.rect('field') ~= nil)")
            .unwrap()
            == "true"
    })
    .await;
    assert_eq!(
        g.gui.eval("tostring(bone.gui.focused())").unwrap(),
        "dialog"
    );
    let at = g
        .gui
        .eval("(function() local r = bone.gui.rect('field') return (r.x + r.w / 2) .. ',' .. (r.y + r.h / 2) end)()")
        .unwrap();
    let (x, y) = at.split_once(',').expect("the field");
    g.click_at(x.parse().unwrap(), y.parse().unwrap());
    for _ in 0..3 {
        g.frame();
    }
    g.text("abc");
    g.frame();
    g.key(Key::ArrowLeft, Modifiers::NONE);
    g.frame();
    g.key(Key::Backspace, Modifiers::NONE);
    g.frame();
    assert_eq!(g.gui.eval("value").unwrap(), "ac");
    assert_eq!(g.gui.eval("table.concat(dialog_keys, ',')").unwrap(), "");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sidebar_rows_take_clicks_on_their_text() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    g.gui.run_lua("t", "bone.ui.sessions()").unwrap();
    until(&mut g, |g| {
        g.gui
            .eval("tostring(bone.gui.focused()) == 'sidebar-search' and bone.gui.rect('sidebar-new') ~= nil")
            .unwrap()
            == "true"
    })
    .await;
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "sidebar-search");
    let at = g
        .gui
        .eval("(function() local r = bone.gui.rect('sidebar-new') return r and (r.x + r.w / 2) .. ',' .. (r.y + r.h / 2) end)()")
        .unwrap();
    let (x, y) = at.split_once(',').expect("the new chat button");
    g.click_at(x.parse().unwrap(), y.parse().unwrap());
    for _ in 0..3 {
        g.frame();
    }
    assert_eq!(
        g.gui.eval("tostring(bone.gui.focused())").unwrap(),
        "nil",
        "the click reached the row"
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn dragging_survives_rebuilds_and_releases_outside_the_node() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      moves, releases, order = {}, {}, {}
      bone.gui.view(function()
        return { padding = 40,
          { id = 'area', grow = 1,
            { id = 'title', width = 300, height = 28, bg = '#333',
              { text = 'Drag this title' },
              on_press = function() bone.gui.invalidate() end,
              on_drag = function(p)
                moves[#moves + 1] = p
                order[#order + 1] = 'drag'
                bone.gui.invalidate()
              end,
              on_release = function(p)
                releases[#releases + 1] = p
                order[#order + 1] = 'release'
                bone.gui.invalidate()
              end,
            },
            #moves > 0 and { position = 'absolute', left = 400, top = 100,
              width = 200, height = 200, border = 2, border_color = '#48f', z = 20 } or nil,
          },
        }
      end)
    "##,
        )
        .unwrap();
    g.frame();
    g.frame();
    g.button_at(100.0, 50.0, true);
    g.frame();
    for x in [500.0, 550.0, 600.0] {
        g.hover_at(x, 200.0);
        g.frame();
        g.frame();
    }
    g.button_at(620.0, 220.0, false);
    g.frame();
    g.frame();
    g.gui
        .run_lua(
            "t",
            r##"
      local r = assert(bone.gui.rect('area'))
      assert(r.x == 40 and r.y == 40)
      assert(#moves == 4 and moves[1].x == 500 and moves[3].x == 600 and moves[3].y == 200)
      assert(moves[4].x == 620 and moves[4].y == 220)
      assert(#releases == 1 and releases[1].x == 580 and releases[1].y == 180)
      assert(table.concat(order, ',') == 'drag,drag,drag,drag,release')
      moves, releases, order = {}, {}, {}
    "##,
        )
        .unwrap();
    g.button_at(100.0, 50.0, true);
    g.frame();
    g.button_at(620.0, 220.0, false);
    g.frame();
    g.frame();
    g.gui
        .run_lua(
            "t",
            r##"
      assert(#moves == 1 and moves[1].x == 620 and moves[1].y == 220)
      assert(#releases == 1 and table.concat(order, ',') == 'drag,release')
      moves, releases, order = {}, {}, {}
    "##,
        )
        .unwrap();
    g.button_at(100.0, 50.0, true);
    g.frame();
    g.button_at(101.0, 51.0, false);
    g.frame();
    g.frame();
    g.gui
        .run_lua("t", "assert(#moves == 0 and #releases == 1)")
        .unwrap();
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn states_restyle_a_node_and_press_events_fire() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      ev = {}
      bone.gui.view(function()
        return { bg = "#101010", padding = 20,
          { width = 100, height = 50, bg = "#222222", cursor = "pointer",
            hover = { bg = "#334455" }, active = { bg = "#553344" }, focus = { bg = "#335544" },
            on_press = function() ev[#ev + 1] = "press" end,
            on_release = function() ev[#ev + 1] = "release" end },
        }
      end)
    "##,
        )
        .unwrap();
    let fill = |g: &bone_gui::Headless| {
        g.fills
            .iter()
            .find(|(r, _)| (r.width() - 100.0).abs() < 0.5 && (r.height() - 50.0).abs() < 0.5)
            .map(|(_, c)| *c)
    };
    g.frame();
    g.frame();
    assert_eq!(fill(&g), Some([0x22, 0x22, 0x22, 0xff]));
    g.hover_at(60.0, 40.0);
    g.frame();
    g.frame();
    assert_eq!(fill(&g), Some([0x33, 0x44, 0x55, 0xff]), "hover");
    g.button_at(60.0, 40.0, true);
    g.frame();
    g.frame();
    assert_eq!(fill(&g), Some([0x55, 0x33, 0x44, 0xff]), "pressed");
    g.button_at(60.0, 40.0, false);
    g.frame();
    g.frame();
    assert_eq!(
        fill(&g),
        Some([0x33, 0x55, 0x44, 0xff]),
        "focused after the click"
    );
    assert_eq!(
        g.gui.eval("table.concat(ev, ',')").unwrap(),
        "press,release"
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn popups_are_nodes_in_a_look_lua_sets() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    g.gui
        .run_lua(
            "t",
            r##"
      require("bone.nodes.popups").chrome.bg = "#aa0000"
      win = bone.ui.popup({ lines = { "a window", { { "with ", "Normal" }, { "groups", "Accent" } } }, width = 20 })
    "##,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(
        g.painted.iter().any(|(t, _)| t == "a window"),
        "{:?}",
        g.painted
    );
    let red = g.fills.iter().find(|(_, c)| *c == [0xaa, 0, 0, 0xff]);
    let (rect, _) = red.expect("the card is Lua's color");
    assert!(rect.width() > 100.0 && rect.height() > 20.0, "{rect:?}");
    g.gui.run_lua("t", "bone.ui.close(win)").unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(!g.painted.iter().any(|(t, _)| t == "a window"));
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_asks_for_more_room_is_wider_than_the_composer() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.resize(1600.0, 900.0);
    for _ in 0..3 {
        g.frame();
    }
    let widths = |g: &mut Headless, spec: &str| -> (f32, f32) {
        g.gui
            .run_lua(
                "t",
                &format!(
                    "win = bone.ui.popup({{ {spec} node = function() return {{ id = 'probe', grow = 1 }} end }})"
                ),
            )
            .unwrap();
        for _ in 0..3 {
            g.frame();
        }
        let got = g
            .gui
            .eval("bone.gui.rect('probe').w .. ',' .. bone.gui.rect('prompt').w")
            .unwrap();
        g.gui.run_lua("t", "bone.ui.close(win)").unwrap();
        g.frame();
        let (a, b) = got.split_once(',').unwrap();
        (a.parse().unwrap(), b.parse().unwrap())
    };
    let pad = 2.0 * (14.0 + 1.0);
    let (dialog, prompt) = widths(&mut g, "");
    assert_eq!(dialog, prompt - pad, "a dialog is the composer's width");
    let (small, prompt) = widths(&mut g, "width = 40, height = 10,");
    assert_eq!(small, prompt - pad, "a small window is still a dialog");
    let (wide, prompt) = widths(&mut g, "width = 10000, height = 10000,");
    assert!(
        prompt < wide && wide == 1600.0 - pad,
        "{wide} beside {prompt}"
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_node_draws_a_picture_from_a_file() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let png = bone_media::from_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
    let path = work.path().join("p.png");
    std::fs::write(&path, &png.bytes).unwrap();
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            &format!(
                r##"
      bone.gui.view(function()
        return {{ bg = "#101010", padding = 10, direction = "column",
          {{ width = 80, radius = 6, image = {{ path = {}, width = 2, height = 1, fit = "contain" }} }},
        }}
      end)
    "##,
                serde_json::to_string(&path.display().to_string()).unwrap()
            ),
        )
        .unwrap();
    let key = format!("file:{}", path.display());
    g.wait_for(Duration::from_secs(5), |gui| gui.image_shown(&key))
        .await
        .unwrap();
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_view_shows_the_fallback() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            "bone.gui.view(function() return { direction = 'diagonal' } end)",
        )
        .unwrap();
    g.frame();
    g.frame();
    assert!(
        g.painted.iter().any(|(t, _)| t.contains("no working view")),
        "{:?}",
        g.painted
    );
    assert!(
        g.painted.iter().any(|(t, _)| t.contains("diagonal")),
        "the error is shown"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn slots_take_a_plugins_nodes_and_drops_are_events() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      bone.gui.slots.add("statusbar.right", { id = "clock", order = 2, node = function() return { text = "slot-two" } end })
      bone.gui.slots.add("statusbar.right", { id = "early", order = 1, node = { text = "slot-one" } })
      bone.gui.slots.add("window.overlay", { node = function() return { position = "absolute", left = 10, top = 10, text = "overlay-slot" } end })
      bone.gui.slots.add("chat.top", { node = { text = "above-chat" } })
      bone.gui.slots.add("broken", { id = "b", node = function() error("boom") end })
      dropped = nil
      bone.on("drop", function(ev) dropped = ev.paths[1] end)
    "##,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    let at = |g: &Headless, s: &str| g.painted.iter().find(|(t, _)| t == s).map(|(_, r)| *r);
    let (one, two) = (
        at(&g, "slot-one").expect("first slot"),
        at(&g, "slot-two").expect("second slot"),
    );
    assert!(one.min.x < two.min.x, "ordered: {one:?} {two:?}");
    assert!(at(&g, "overlay-slot").is_some() && at(&g, "above-chat").is_some());
    assert_eq!(
        g.gui.eval("#bone.gui.slots.nodes('broken')").unwrap(),
        "0",
        "a failing slot is skipped"
    );
    assert_eq!(
        g.gui
            .eval("table.concat(bone.gui.slots.list('statusbar.right'), ',')")
            .unwrap(),
        "early,clock"
    );
    g.gui
        .run_lua("t", "bone.gui.slots.remove('statusbar.right', 'clock')")
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(at(&g, "slot-two").is_none(), "removed");
    g.drop_file(work.path().join("x.txt"));
    g.frame();
    assert!(g.gui.eval("dropped").unwrap().ends_with("x.txt"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_input_edits_natively_and_tells_lua() {
    use bone_gui::{Key, Modifiers};
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      changes, sent = {}, nil
      bone.gui.view(function()
        return { bg = "#101010", padding = 20, direction = "column", gap = 10,
          { id = "search", width = 300, bg = "#222", padding = 8, radius = 6,
            text_input = { placeholder = "Search", on_change = function(t) changes[#changes + 1] = t end,
              on_submit = function(t) sent = t end } },
          { id = "notes", width = 300, bg = "#222", padding = 8, text_input = { multiline = true, value = "first line", max_rows = 4 } },
        }
      end)
    "##,
        )
        .unwrap();
    g.frame();
    g.frame();
    let hint = (g.painted.iter())
        .find(|(t, _)| t == "Search")
        .expect("the hint")
        .1;
    g.click_at(hint.center().x, hint.center().y);
    g.frame();
    g.text("hello");
    g.frame();
    g.frame();
    assert_eq!(
        g.gui.eval("bone.gui.input_text('search')").unwrap(),
        "hello"
    );
    assert_eq!(g.gui.eval("changes[#changes]").unwrap(), "hello");
    g.key(Key::Enter, Modifiers::NONE);
    g.frame();
    g.frame();
    assert_eq!(g.gui.eval("sent").unwrap(), "hello", "enter sent it");
    assert_eq!(g.gui.draft, "", "the prompt was left alone");
    g.gui
        .run_lua("t", "bone.gui.set_input_text('search', 'from lua')")
        .unwrap();
    g.frame();
    g.frame();
    assert_eq!(
        g.gui.eval("bone.gui.input_text('search')").unwrap(),
        "from lua"
    );
    assert_eq!(
        g.gui.eval("bone.gui.input_text('notes')").unwrap(),
        "first line"
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn clicking_away_blurs_a_text_input() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      bone.gui.view(function()
        return { bg = "#101010", padding = 20, direction = "column", gap = 10,
          { id = "field", width = 300, bg = "#222", padding = 8, text_input = { placeholder = "Name" } },
          { id = "away", width = 300, height = 80, bg = "#333" },
        }
      end)
    "##,
        )
        .unwrap();
    g.frame();
    g.frame();
    let hint = (g.painted.iter())
        .find(|(t, _)| t == "Name")
        .expect("the hint")
        .1;
    g.click_at(hint.center().x, hint.center().y);
    g.frame();
    g.frame();
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "field");
    g.text("ab");
    g.frame();
    assert_eq!(g.gui.eval("bone.gui.input_text('field')").unwrap(), "ab");
    let away = g.gui.eval("(function() local r = bone.gui.rect('away') return r.x + r.w / 2 .. ' ' .. r.y + r.h / 2 end)()").unwrap();
    let (x, y) = away.split_once(' ').unwrap();
    g.click_at(x.parse().unwrap(), y.parse().unwrap());
    g.frame();
    g.frame();
    assert_eq!(
        g.gui.eval("tostring(bone.gui.focused())").unwrap(),
        "nil",
        "the click away took it"
    );
    g.text("cd");
    g.frame();
    assert_eq!(
        g.gui.eval("bone.gui.input_text('field')").unwrap(),
        "ab",
        "typing went elsewhere"
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_in_the_sidebar_searches() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    g.gui.run_lua("t", "bone.ui.sessions()").unwrap();
    until(&mut g, |g| {
        g.gui.eval("tostring(bone.gui.focused())").unwrap() == "sidebar-search"
    })
    .await;
    g.text("zzz");
    until(&mut g, |g| {
        shows(g, "No matching chats")
            && g.gui.eval("bone.gui.input_text('sidebar-search')").unwrap() == "zzz"
    })
    .await;
    assert_eq!(
        g.gui.eval("bone.gui.input_text('sidebar-search')").unwrap(),
        "zzz"
    );
    assert!(
        g.painted.iter().any(|(t, _)| t == "No matching chats"),
        "{:?}",
        g.painted
    );
    assert_eq!(g.gui.draft, "", "not the prompt");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_canvas_is_drawn_by_lua() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      still_draws, live_draws, seen_w = 0, 0, nil
      local draw = bone.gui.draw
      bone.gui.view(function()
        return { bg = "#101010", padding = 20, direction = "column", gap = 10,
          { width = 200, height = 100, canvas = { draw = function(ctx)
              still_draws = still_draws + 1
              seen_w = ctx.width
              return { draw.rect{ x = 10, y = 10, w = 50, h = 30, fill = "#336699", radius = 4 },
                       draw.circle{ x = 100, y = 50, r = 20, fill = "#aa3333" },
                       draw.line{ x1 = 0, y1 = 0, x2 = 199, y2 = 99, color = "#ffffff", width = 2 },
                       draw.text{ x = 5, y = 90, text = "canvas-text", size = 12, color = "#eeeeee" } }
            end } },
          { width = 50, height = 20, canvas = { fps = 60, draw = function(ctx)
              live_draws = live_draws + 1
              return { draw.rect{ x = 0, y = 0, w = 10 + (ctx.time * 10) % 30, h = 5, fill = "#ffcc00" } }
            end } },
          { width = 50, height = 20, canvas = { draw = function() error("bad shape") end } },
        }
      end)
    "##,
        )
        .unwrap();
    for _ in 0..6 {
        g.frame();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        g.painted.iter().any(|(t, _)| t == "canvas-text"),
        "{:?}",
        g.painted
    );
    let blue = (g.fills.iter())
        .find(|(_, c)| *c == [0x33, 0x66, 0x99, 0xff])
        .expect("the rect");
    assert!(
        (blue.0.min.x - 30.0).abs() < 0.5 && (blue.0.width() - 50.0).abs() < 0.5,
        "{:?}",
        blue.0
    );
    assert_eq!(g.gui.eval("seen_w").unwrap(), "200");
    let before = g.gui.eval("still_draws").unwrap();
    for _ in 0..4 {
        g.frame();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(
        g.gui.eval("still_draws").unwrap(),
        before,
        "a still canvas is not drawn again"
    );
    let live = g.gui.eval("live_draws").unwrap().parse::<u32>().unwrap();
    assert!(live >= 3, "a 60 fps canvas is drawn again: {live}");
    let errors = g
        .gui
        .lua_errors()
        .iter()
        .filter(|e| e.contains("bad shape"))
        .count();
    assert_eq!(errors, 1, "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn endless_delays_and_tiny_frame_rates_do_not_panic() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
      bone.gui.view(function()
        return { focusable = true, autofocus = true, key_guard = math.huge,
          { width = 50, height = 20, canvas = { fps = 1e-30, draw = function() return {} end } },
          { text = "still here" } }
      end)
      bone.gui.invalidate(math.huge)
    "#,
        )
        .unwrap();
    g.frame();
    g.frame();
    assert!(shows(&g, "still here"), "{:?}", g.painted);
}

fn start_tool(g: &mut Headless, name: &str) {
    g.gui.chats[0].turn_started(1, "go");
    g.gui.chats[0].tool_started(&ToolStartedParams {
        session_id: "s".into(),
        turn_id: 1,
        call: ToolCall {
            id: "c1".into(),
            name: name.into(),
            arguments: "{}".into(),
        },
        started_at: None,
        generation_ms: None,
    });
}

fn tool_output(g: &mut Headless, text: &str) {
    g.gui.chats[0].tool_output(&ToolOutputParams {
        session_id: "s".into(),
        turn_id: 1,
        call_id: "c1".into(),
        text: text.into(),
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_calls_icon_stays_while_its_output_streams() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      local draw = bone.gui.draw
      bone.ui.views.tool = function()
        return { node = { width = 120, height = 16, canvas = { draw = function()
          return { draw.text{ x = 0, y = 12, text = "running-mark", size = 12, color = "#eeeeee" } }
        end } } }
      end
    "##,
        )
        .unwrap();
    start_tool(&mut g, "shell");
    g.gui.view.invalidate();
    g.frame();
    let shown = |g: &Headless| g.painted.iter().any(|(t, _)| t == "running-mark");
    assert!(shown(&g), "{:?}", g.painted);
    for i in 0..3 {
        tool_output(&mut g, &format!("line {i}\n"));
        g.gui.view.invalidate();
        g.frame();
        assert!(shown(&g), "output {i}: {:?}", g.painted);
    }
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_lua_tool_shows_what_it_emits() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua("t", r#"bone.o.tool_detail = "rows""#)
        .unwrap();
    start_tool(&mut g, "build");
    tool_output(&mut g, "compiling b\n");
    g.gui.view.invalidate();
    g.frame();
    assert!(shows(&g, "compiling b"), "{:?}", g.painted);
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn lua_registers_font_families() {
    let font = [
        "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/TTF/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/TTF/DejaVuSerif.ttf",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).exists());
    let Some(font) = font else {
        return;
    };
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            &format!(
                r##"
      bone.gui.font("serif", "{font}")
      bone.gui.view(function()
        return {{ bg = "#101010", padding = 10, direction = "column",
          {{ text = "plain sans", size = 20 }},
          {{ text = "plain sans", size = 20, font = "serif" }},
          {{ text = "unknown family", size = 20, font = "nonesuch" }},
        }}
      end)
    "##
            ),
        )
        .unwrap();
    for _ in 0..4 {
        g.frame();
    }
    let widths: Vec<f32> = g
        .painted
        .iter()
        .filter(|(t, _)| t == "plain sans")
        .map(|(_, r)| r.width())
        .collect();
    assert_eq!(widths.len(), 2, "{:?}", g.painted);
    assert!(
        (widths[0] - widths[1]).abs() > 0.5,
        "the serif face is wider or narrower: {widths:?}"
    );
    assert!(
        g.gui.status.as_ref().is_none_or(|s| !s.error),
        "{:?}",
        g.gui.status
    );
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn transitions_fade_what_changes() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r##"
      bone.gui.view(function()
        return { bg = "#101010", padding = 20,
          { width = 100, height = 50, bg = "#000000", hover = { bg = "#c8c8c8" },
            transition = { duration = 300, easing = "linear" } },
        }
      end)
    "##,
        )
        .unwrap();
    let fill = |g: &Headless| {
        g.fills
            .iter()
            .find(|(r, _)| (r.width() - 100.0).abs() < 0.5 && (r.height() - 50.0).abs() < 0.5)
            .map(|(_, c)| c[0])
    };
    g.frame();
    g.frame();
    assert_eq!(fill(&g), Some(0), "at rest");
    g.hover_at(60.0, 40.0);
    g.frame();
    tokio::time::sleep(Duration::from_millis(120)).await;
    g.frame();
    let mid = fill(&g).expect("painted");
    assert!(mid > 20 && mid < 190, "part way: {mid}");
    assert_eq!(g.repaint, Duration::ZERO, "follows the monitor");
    until(&mut g, |g| fill(g) == Some(0xc8)).await;
    assert_eq!(fill(&g), Some(0xc8), "arrived");
    until(&mut g, |g| !g.repaint.is_zero()).await;
    assert!(!g.repaint.is_zero(), "rests once it arrived");
    g.hover_at(500.0, 500.0);
    g.frame();
    until(&mut g, |g| fill(g) == Some(0)).await;
    assert_eq!(fill(&g), Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn elements_dock_as_nodes_and_take_clicks() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.frame();
    g.gui
        .run_lua(
            "t",
            r##"
      pressed = nil
      bone.ui.panel.open({ id = "els", dock = "right", size = 36, title = "Elements", view = function()
        return { kind = "column",
          { kind = "checklist", items = { { text = "first step", state = "done" }, { text = "next step", state = "active" } } },
          { kind = "list", items = { { text = "an entry", detail = "2m", on = true } } },
          { kind = "row", { kind = "badge", text = "new" }, { kind = "meter", value = 0.5, label = "half" },
            { kind = "button", label = "Press me", on_press = function() pressed = true end } },
          { kind = "diff", rows = { { sign = "+", text = "added line" } } },
          { kind = "field", label = "Name", value = "", empty = "none" },
          { kind = "tabs", names = { "One", "Two" }, current = 1, on_select = function() end },
          { kind = "code", text = "x = 1" }, { kind = "divider" }, { kind = "spinner" },
          { kind = "hints", text = "enter press" },
        }
      end })
    "##,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
    for text in [
        "first step",
        "an entry",
        "Press me",
        "added line",
        "Name",
        "One",
    ] {
        assert!(
            g.painted.iter().any(|(t, _)| t.contains(text)),
            "{text} not painted: {:?}",
            g.painted
        );
    }
    let (_, rect) = g
        .painted
        .iter()
        .find(|(t, _)| t == "Press me")
        .cloned()
        .unwrap();
    g.click_at(rect.center().x, rect.center().y);
    for _ in 0..2 {
        g.frame();
    }
    assert_eq!(g.gui.eval("pressed").unwrap(), "true");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

fn caret_lit(g: &Headless) -> bool {
    let Some(i) =
        (g.fills.iter()).position(|(r, _)| (r.width() - 1.5).abs() < 0.01 && r.height() > 8.0)
    else {
        return false;
    };
    let (r, clip) = (g.fills[i].0, g.fill_clips[i]);
    assert!(
        r.intersect(clip).width() >= 1.0,
        "the caret is clipped away: {r:?} cut to {clip:?}"
    );
    true
}

async fn caret_becomes(g: &mut Headless, lit: bool) -> bool {
    until(g, |g| caret_lit(g) == lit).await;
    caret_lit(g) == lit
}

#[tokio::test(flavor = "multi_thread")]
async fn the_prompt_caret_blinks() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.resize(600.0, 700.0);

    assert!(caret_becomes(&mut g, true).await, "no caret in the prompt");
    assert!(
        g.repaint < Duration::from_secs(1),
        "the window sleeps while the caret is showing"
    );
    assert!(
        caret_becomes(&mut g, false).await,
        "the caret never goes away"
    );
    assert!(
        caret_becomes(&mut g, true).await,
        "the caret does not come back"
    );
    assert!(caret_becomes(&mut g, false).await);
    g.text("h");
    g.frame();
    assert!(caret_lit(&g), "typing did not relight the caret");
    g.set_focused(false);
    g.frame();
    assert!(!caret_lit(&g), "an unfocused window still shows a caret");
    g.set_focused(true);
    g.frame();
    assert!(caret_lit(&g), "the caret does not come back with the focus");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_waiting_for_you_shows_whatever_asked() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    for _ in 0..3 {
        g.frame();
    }
    let has = |g: &mut bone_gui::Headless, id: &str| {
        g.gui
            .eval(&format!("tostring(bone.gui.rect('{id}') ~= nil)"))
            .unwrap()
            == "true"
    };
    assert!(has(&mut g, "header-sidebar"), "the header is drawn");
    assert!(!has(&mut g, "header-attention"));

    let event = |method: &str, params: serde_json::Value| bone_proto::client::Event {
        method: method.into(),
        params: Some(params),
    };
    g.gui.handle_event(&event(
        "ask/requested",
        serde_json::json!({ "ask_id": 41, "session_id": "s-other",
            "question": { "kind": "some_plugin_prompt", "text": "Pick one" } }),
    ));
    for _ in 0..3 {
        g.frame();
    }
    assert!(has(&mut g, "header-attention"), "a dot on the chats button");
    assert_eq!(
        g.gui
            .eval("require('bone.chats').state('s-other')")
            .unwrap(),
        "waiting"
    );
    g.gui
        .run_lua(
            "t",
            r#"
        local widgets = require("bone.nodes.widgets")
        local node = widgets.status_dot("waiting")
        local function ops(t)
          local out = node.canvas.draw({ time = t, width = node.width, height = node.height })
          assert(#out == 1, "just a dot")
          local c = out[1].fill
          assert(type(c) == "string" and c:match("^#%x%x%x%x%x%x%x%x$"), tostring(c))
          return out
        end
        local a, b = ops(0.1), ops(0.8)
        assert(a[1].fill ~= b[1].fill, "the dot pulses")
        assert(node.width == 6 and node.margin == nil, "the dot's own size")
        assert(#widgets.status_dot("unread").canvas.draw({ time = 0 }) == 1)
        assert(widgets.status_dot(nil) == nil)
      "#,
        )
        .unwrap();

    g.gui
        .run_lua(
            "t",
            r#"
        local composer = require("bone.nodes.composer")
        normal_view = bone.gui.view
        bone.gui.view(function(ctx)
          return { width = ctx.width, direction = "column",
            composer.node({ session = { session_id = "s-other", running = true }, width = ctx.width }) }
        end)
      "#,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    let painted = |g: &bone_gui::Headless, s: &str| g.painted.iter().any(|(t, _)| t.contains(s));
    assert!(painted(&g, "Waiting for you"), "{:?}", g.painted);
    assert!(!painted(&g, "Working"), "{:?}", g.painted);

    g.gui
        .handle_event(&event("ask/resolved", serde_json::json!({ "ask_id": 41 })));
    for _ in 0..3 {
        g.frame();
    }
    assert!(
        painted(&g, "Working") && !painted(&g, "Waiting for you"),
        "{:?}",
        g.painted
    );
    assert_eq!(
        g.gui
            .eval("tostring(require('bone.chats').state('s-other'))")
            .unwrap(),
        "nil"
    );

    g.gui
        .run_lua("t", "bone.gui.view(require('bone.nodes.window').view)")
        .unwrap();
    g.gui.handle_event(&event(
        "turn/finished",
        serde_json::json!({ "session_id": "s-other", "turn_id": 1, "outcome": { "status": "completed" } }),
    ));
    for _ in 0..3 {
        g.frame();
    }
    assert_eq!(
        g.gui
            .eval("tostring(require('bone.chats').state('s-other'))")
            .unwrap(),
        "unread"
    );
    assert!(has(&mut g, "header-attention"));
    g.gui
        .run_lua("t", "require('bone.chats').seen('s-other')")
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(!has(&mut g, "header-attention"));

    g.gui
        .run_lua("t", "require('bone.desktop.sidebar').open()")
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert!(has(&mut g, "sessions-list"));
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_and_redo_work_in_composer_and_inline_fields() {
    use bone_gui::{Key, Modifiers};
    let cmd = if cfg!(target_os = "macos") {
        Modifiers {
            logo: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers::CTRL
    };
    let cmd_shift = Modifiers { shift: true, ..cmd };

    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
      bone.keymap.set("ctrl+z", "undo")
      bone.keymap.set("ctrl+y", "redo")
    "#,
        )
        .unwrap();
    g.frame();

    for c in ["h", "e", "l", "l", "o"] {
        g.text(c);
        g.frame();
    }
    assert_eq!(g.gui.draft, "hello");

    g.key(Key::Char('a'), cmd);
    g.frame();
    g.key(Key::Backspace, Modifiers::NONE);
    g.frame();
    assert_eq!(g.gui.draft, "");

    g.key(Key::Char('z'), cmd);
    g.frame();
    assert_eq!(g.gui.draft, "hello");

    g.key(Key::Char('z'), cmd);
    g.frame();
    assert_eq!(g.gui.draft, "");

    g.key(Key::Char('z'), cmd_shift);
    g.frame();
    assert_eq!(g.gui.draft, "hello");

    g.paste(" world");
    g.frame();
    assert_eq!(g.gui.draft, "hello world");

    g.key(Key::Char('z'), cmd);
    g.frame();
    assert_eq!(g.gui.draft, "hello");

    g.gui
        .run_lua(
            "t",
            r#"
      field_val = ""
      bone.gui.view(function()
        return {
          block_input = true,
          { id = "inline", width = 300, height = 40, text_input = {
            focus = true,
            on_change = function(v) field_val = v end,
          } },
        }
      end)
    "#,
        )
        .unwrap();
    for _ in 0..3 {
        g.frame();
    }
    assert_eq!(g.gui.eval("bone.gui.focused()").unwrap(), "inline");

    for c in ["a", "b", "c"] {
        g.text(c);
        g.frame();
    }
    assert_eq!(g.gui.eval("field_val").unwrap(), "abc");

    g.key(Key::Char('a'), cmd);
    g.frame();
    g.key(Key::Backspace, Modifiers::NONE);
    g.frame();
    assert_eq!(g.gui.eval("field_val").unwrap(), "");

    g.key(Key::Char('z'), cmd);
    g.frame();
    assert_eq!(g.gui.eval("field_val").unwrap(), "abc");
    assert_eq!(g.gui.draft, "hello", "composer draft stays untouched");

    g.key(Key::Char('z'), cmd_shift);
    g.frame();
    assert_eq!(g.gui.eval("field_val").unwrap(), "");
    assert!(g.gui.lua_errors().is_empty(), "{:?}", g.gui.lua_errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebar_right_click_opens_context_menu() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
      local chats = require("bone.chats")
      chats.fetch_list = function(cb)
        cb({ { session_id = "s-test", title = "Test chat", created_at = os.time(), cwd = "/tmp" } })
      end
      require("bone.desktop.sidebar").open()
    "#,
        )
        .unwrap();
    let has = |g: &mut Headless, id: &str| {
        g.gui
            .eval(&format!("bone.gui.rect({id:?}) ~= nil"))
            .unwrap()
            == "true"
    };
    let row_id = "sidebar-row:s-test";
    until(&mut g, |g| has(g, row_id)).await;
    let rect_str = g
        .gui
        .eval(&format!(
            "string.format('%.1f,%.1f', bone.gui.rect({row_id:?}).x + bone.gui.rect({row_id:?}).w * 0.5, bone.gui.rect({row_id:?}).y + bone.gui.rect({row_id:?}).h * 0.5)"
        ))
        .unwrap();
    let (xs, ys) = rect_str.split_once(',').unwrap();
    let (x, y): (f32, f32) = (xs.parse().unwrap(), ys.parse().unwrap());
    g.right_click_at(x, y);
    for _ in 0..4 {
        g.frame();
    }
    assert!(
        g.gui.lua_errors().is_empty(),
        "lua errors after right-click: {:?}",
        g.gui.lua_errors()
    );
    assert!(
        has(&mut g, "sidebar-context"),
        "context menu should open on right-click; painted: {:?}",
        g.painted.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    g.gui
        .run_lua("t", "bone.request = function(m) asked = m end")
        .unwrap();
    for label in ["Delete", "Delete for good?"] {
        let r = (g.painted.iter()).find(|(t, _)| t == label).expect(label).1;
        g.click_at(r.center().x, r.center().y);
        for _ in 0..4 {
            g.frame();
        }
    }
    assert_eq!(
        g.gui.eval("asked").unwrap(),
        "session/delete",
        "the second click deletes"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn picker_right_click_offers_delete() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"bone.ui.select({ "alpha", "beta" }, { footer = "name a model to add · del remove",
              on_delete = function(it) gone = it end })"#,
        )
        .unwrap();
    until(&mut g, |g| shows(g, "beta")).await;
    assert!(!shows(&g, "Remove"), "no button before a right-click");
    let r = (g.painted.iter()).find(|(t, _)| t == "beta").unwrap().1;
    g.right_click_at(r.center().x, r.center().y);
    until(&mut g, |g| shows(g, "Remove")).await;
    let r = (g.painted.iter()).find(|(t, _)| t == "Remove").unwrap().1;
    g.click_at(r.center().x, r.center().y);
    until(&mut g, |g| g.gui.eval("gone").unwrap() == "beta").await;
    assert_eq!(g.gui.eval("gone").unwrap(), "beta", "its button removes it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_composer_sends_from_the_same_place_and_stops_beside_it() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
        bone.action = function(name) acted = name end
        local composer = require("bone.nodes.composer")
        bone.gui.view(function(ctx)
          return { width = ctx.width, direction = "column",
            composer.node({ session = { session_id = "s", running = running }, width = ctx.width }) }
        end)
        bone.prompt.set("steer")
      "#,
        )
        .unwrap();
    let send = |g: &mut Headless| {
        g.frame();
        g.frame();
        g.gui
            .eval("(function() local r = bone.gui.rect('composer-send') return (r.x + r.w / 2) .. ',' .. (r.y + r.h / 2) end)()")
            .unwrap()
    };
    let idle = send(&mut g);
    g.gui
        .run_lua("t", "running = true bone.gui.invalidate()")
        .unwrap();
    let running = send(&mut g);
    assert_eq!(idle, running);
    let apart = "(function() local a, b = bone.gui.rect('composer-stop'), bone.gui.rect('composer-send') return tostring(a.x + a.w <= b.x) end)()";
    assert_eq!(g.gui.eval(apart).unwrap(), "true");
    let (x, y) = running.split_once(',').unwrap();
    g.click_at(x.parse().unwrap(), y.parse().unwrap());
    g.frame();
    assert_eq!(g.gui.eval("tostring(acted)").unwrap(), "submit");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_narrow_composer_shrinks_the_effort_slider_before_the_text() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut g = gui(config.path(), work.path()).await;
    g.gui
        .run_lua(
            "t",
            r#"
        require("bone.usage").of = function()
          return { provider = "p", model = "claude-opus-5-6", curr = 12000, limit = 100000, effort = "medium" }
        end
        require("bone.nodes.statusbar").elapsed = function() return 65000 end
        local composer = require("bone.nodes.composer")
        bone.gui.view(function(ctx)
          return { width = room, direction = "column",
            composer.node({ session = { session_id = "s", running = running }, width = room }) }
        end)
      "#,
        )
        .unwrap();
    for (running, room, track) in [
        (false, 760, 92),
        (false, 536, 92),
        (false, 450, 52),
        (false, 420, 0),
        (true, 760, 92),
        (true, 650, 52),
        (true, 600, 0),
        (true, 536, 0),
    ] {
        g.gui
            .run_lua(
                "t",
                &format!("running, room = {running}, {room} bone.gui.invalidate()"),
            )
            .unwrap();
        g.frame();
        g.frame();
        assert!(
            g.painted.iter().any(|(t, _)| t == "medium"),
            "{running} {room}"
        );
        let width = g
            .gui
            .eval("(function() local r = bone.gui.rect('reasoning-track') return r and math.floor(r.w + 0.5) or 0 end)()")
            .unwrap();
        assert_eq!(width, track.to_string(), "{running} {room}");
    }
}

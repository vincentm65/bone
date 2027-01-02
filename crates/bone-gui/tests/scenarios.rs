use bone_gui::{Key, Modifiers};
use bone_testkit::{Bone, Reply, Value, json};

fn sorted_everywhere(v: &Value) -> bool {
    match v {
        Value::Object(o) => o.keys().is_sorted() && o.values().all(sorted_everywhere),
        Value::Array(a) => a.iter().all(sorted_everywhere),
        _ => true,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_schemas_reach_the_model_with_sorted_keys() {
    let keys: Vec<_> = json!({"b": 1, "a": 2})
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(keys, ["b", "a"], "this build should keep JSON key order");
    let bone = Bone::setup().reply(Reply::text("ok")).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("ok").await;
    let sent = bone.model.requests();
    let tools = sent[0]["tools"].as_array().expect("tools in the request");
    assert!(tools.len() > 1, "{tools:?}");
    for tool in tools {
        let schema = &tool["function"]["parameters"];
        assert!(schema.is_object(), "{tool}");
        assert!(sorted_everywhere(schema), "unsorted schema: {schema}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_gets_a_streamed_reply() {
    let bone = Bone::setup()
        .reply(Reply::text("hi from the model").thinking("say hi"))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("hi from the model").await;
    let sent = bone.model.requests();
    assert_eq!(sent.len(), 1);
    let last = sent[0]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["role"], "user");
    assert!(last["content"].to_string().contains("hello"), "{last}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shown_panel_hides_reopens_and_deletes_itself_from_its_buttons() {
    let bone = Bone::setup().reply(Reply::text("hi")).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("hi").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-disk/view.lua",
        "local body = 'body here' return { title = 'Disk', view = function() return { kind = 'column', \
         { kind = 'text', text = body }, { kind = 'list', items = { { text = 'videos' } }, \
         on_press = function() body = 'videos picked' end } } end }",
    );
    bone.write_config(
        "plugins/tmp-disk/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    gui.lua("bone.plugin.load('tmp-disk')");
    gui.wait_text("body here").await;
    gui.click_text("−");
    gui.wait_gone("body here").await;
    gui.click_text("Disk");
    gui.wait_text("body here").await;
    gui.click_text("videos");
    gui.wait_text("videos picked").await;
    let text = std::fs::read_to_string(bone.config_path("plugins/tmp-disk/panel.txt")).unwrap();
    assert!(text.starts_with("videos picked\n"), "{text}");
    gui.click_text("×");
    gui.wait_gone("videos picked").await;
    assert!(!bone.config_path("plugins/tmp-disk").exists());
    assert_eq!(gui.state().lua_errors().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inline_panel_is_drawn_in_the_answer_and_again_when_the_chat_reopens() {
    let answer = "Before it.\n\n~/.bone/plugins/tmp-sizes\n\nAfter it.";
    let bone = Bone::setup().reply(Reply::text(answer)).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("After it.").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-sizes/view.lua",
        "local picked = 'none' return { inline = true, every = 1, run = 'echo x', \
         view = function(ctx) return { kind = 'column', \
         { kind = 'text', text = #ctx.past >= 2 and 'ran again' or 'ran once' }, \
         { kind = 'list', items = { { text = 'videos' } }, \
         on_press = function(_, item) picked = item.text end }, \
         { kind = 'text', text = 'picked ' .. picked } } end }",
    );
    bone.write_config(
        "plugins/tmp-sizes/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    gui.lua("bone.plugin.load('tmp-sizes')");
    gui.wait_text("picked none").await;
    gui.wait_text("ran again").await;
    gui.click_text("videos");
    gui.wait_text("picked videos").await;
    gui.wait_gone("tmp-sizes").await;
    assert_eq!(gui.state().lua_errors().len(), 0);

    let mut again = bone.gui().await;
    again.lua(&format!("bone.api.open_session('{chat}')"));
    again.wait_text("picked none").await;
    again.wait_text("After it.").await;
    assert_eq!(again.state().lua_errors().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shown_panel_takes_what_is_typed_into_its_field() {
    let bone = Bone::setup().reply(Reply::text("hi")).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("hi").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-price/view.lua",
        "local price = 3 return { title = 'Cost', view = function() return { kind = 'column', \
         { kind = 'field', label = 'Price', value = price, on_change = function(n) price = n end }, \
         { kind = 'text', text = 'twice is ' .. price * 2 } } end }",
    );
    bone.write_config(
        "plugins/tmp-price/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    gui.lua("bone.plugin.load('tmp-price')");
    gui.wait_text("twice is 6").await;
    gui.click_text("Price");
    gui.wait_lua("bone.gui.focused() ~= nil").await;
    let field = gui.eval("bone.gui.focused()");
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_lua("bone.gui.focused() == nil").await;
    let at = |axis: &str, size: &str| {
        format!(
            "(function() local r = bone.gui.rect('{field}') return r.{axis} + r.{size} / 2 end)()"
        )
    };
    let (x, y) = (gui.eval(&at("x", "w")), gui.eval(&at("y", "h")));
    gui.lua("bone.ui.panel.get('tmp-price'):focus()");
    gui.wait_lua("bone.ui.panel.focused() == 'tmp-price'").await;
    gui.click_at(x.parse().unwrap(), y.parse().unwrap());
    gui.wait_lua(&format!("bone.gui.focused() == '{field}'"))
        .await;
    gui.wait_lua("bone.ui.panel.focused() == nil").await;
    gui.key(Key::End, Modifiers::NONE);
    gui.key(Key::Backspace, Modifiers::NONE);
    gui.type_text("7");
    gui.wait_text("twice is 14").await;
    gui.key(Key::Char('a'), Modifiers::COMMAND);
    gui.type_text("12000");
    gui.wait_text("twice is 24000").await;
    assert_eq!(
        gui.eval(&format!("bone.gui.input_text('{field}')")),
        "12000"
    );
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_lua(&format!("bone.gui.input_text('{field}') == '12,000'"))
        .await;
    assert_eq!(gui.state().draft, "", "the prompt was left alone");
    assert_eq!(gui.state().lua_errors().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panel_in_the_answer_takes_what_is_typed_into_its_fields() {
    let answer = "Before it.\n\n~/.bone/plugins/tmp-price\n\nAfter it.";
    let bone = Bone::setup().reply(Reply::text(answer)).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("After it.").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-price/view.lua",
        "local name, price = '', 3 return { inline = true, view = function() return { kind = 'column', \
         { kind = 'field', label = 'Name', value = name, on_change = function(s) name = s end }, \
         { kind = 'field', label = 'Price', value = price, on_change = function(n) price = n end }, \
         { kind = 'text', text = 'twice is ' .. price * 2 .. ' for ' .. (name == '' and 'nobody' or name) } } end }",
    );
    bone.write_config(
        "plugins/tmp-price/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    gui.lua("bone.plugin.load('tmp-price')");
    gui.wait_text("twice is 6 for nobody").await;
    gui.click_text("Name");
    gui.wait_lua("bone.gui.focused() == 'inline:tmp-price:field:Name'")
        .await;
    gui.type_text("jq");
    gui.wait_text("for jq").await;
    gui.key(Key::Tab, Modifiers::NONE);
    gui.wait_lua("bone.gui.focused() == 'inline:tmp-price:field:Price'")
        .await;
    gui.key(Key::Char('a'), Modifiers::COMMAND);
    gui.type_text("12000");
    gui.wait_text("twice is 24000 for jq").await;
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_lua("bone.gui.input_text('inline:tmp-price:field:Price') == '12,000'")
        .await;
    assert_eq!(gui.state().draft, "", "the prompt was left alone");
    gui.click_text("Name");
    gui.wait_lua("bone.gui.focused() == 'inline:tmp-price:field:Name'")
        .await;
    gui.key(Key::Escape, Modifiers::NONE);
    gui.wait_lua("bone.gui.focused() == nil").await;
    gui.wait_text("twice is 24000 for jq").await;
    gui.type_text("back");
    gui.wait_state("the prompt to take the typing", |g| g.draft == "back")
        .await;
    assert_eq!(gui.state().lua_errors().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_leaves_the_open_sidebar_and_shown_panels_on_screen() {
    let answer = "Before it.\n\n~/.bone/plugins/tmp-sizes\n\nAfter it.";
    let bone = Bone::setup().reply(Reply::text(answer)).start().await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("After it.").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    bone.write_config(
        "plugins/tmp-sizes/view.lua",
        "return { inline = true, run = 'echo x', view = function(_, out) \
         return { kind = 'text', text = 'read ' .. out:match('%w+') } end }",
    );
    bone.write_config(
        "plugins/tmp-sizes/ui.lua",
        &format!("require('bone.show')('{chat}')"),
    );
    gui.lua("bone.plugin.load('tmp-sizes')");
    gui.wait_text("read x").await;

    for width in [1200.0, 560.0] {
        gui.resize(width, 800.0);
        gui.settle().await;
        if gui.eval("tostring(require('bone.desktop.sidebar').is_open())") == "false" {
            gui.lua("bone.ui.sessions()");
        }
        let row = format!("bone.gui.rect('sidebar-row:{chat}') ~= nil");
        gui.wait_lua(&row).await;
        assert!(gui.inner().gui.reload_lua());
        let screen = gui.screen();
        assert!(screen.contains("read x"), "{screen}");
        assert_eq!(gui.eval(&row), "true", "at {width}: {screen}");
        gui.settle().await;
        assert_eq!(gui.eval(&row), "true", "at {width}, once settled");
    }
    gui.lua("require('bone.desktop.sidebar').close()");
    assert!(gui.inner().gui.reload_lua());
    gui.settle().await;
    assert_eq!(
        gui.eval("tostring(require('bone.desktop.sidebar').is_open())"),
        "false"
    );
    assert_eq!(gui.state().lua_errors().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panel_in_the_answer_runs_its_command_only_while_the_answer_is_on_screen() {
    let long = format!("{}Second end.", "line\n\n".repeat(200));
    let bone = Bone::setup()
        .reply(Reply::text("~/.bone/plugins/tmp-poll\n\nThe end."))
        .reply(Reply::text(&long))
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.send("hello");
    gui.wait_text("The end.").await;
    gui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = gui.eval("bone.chat.session().session_id");
    for (name, place) in [("tmp-poll", "inline = true"), ("tmp-clock", "dock = 'top'")] {
        bone.write_config(
            &format!("plugins/{name}/view.lua"),
            &format!(
                "return {{ {place}, every = 1, run = 'echo x', view = function(ctx) \
                 return {{ kind = 'text', text = #ctx.past .. ' runs' }} end }}"
            ),
        );
        bone.write_config(
            &format!("plugins/{name}/ui.lua"),
            &format!("require('bone.show')('{chat}')"),
        );
        gui.lua(&format!("bone.plugin.load('{name}')"));
    }
    let runs = |name: &str| {
        std::fs::read_to_string(bone.config_path(&format!("plugins/{name}/panel.txt")))
            .ok()
            .and_then(|text| text.split(' ').next()?.parse::<usize>().ok())
            .unwrap_or(0)
    };
    gui.wait_until("two runs", |_| runs("tmp-poll") >= 2).await;

    gui.send("more");
    gui.wait_text("Second end.").await;
    let (away, clock) = (runs("tmp-poll"), runs("tmp-clock"));
    gui.wait_until("four more ticks", |_| runs("tmp-clock") >= clock + 4)
        .await;
    assert!(runs("tmp-poll") <= away + 1, "it stops while off screen");

    let away = runs("tmp-poll");
    gui.lua("bone.chat.scroll('top')");
    gui.wait_until("two runs once back", |_| runs("tmp-poll") >= away + 2)
        .await;
}

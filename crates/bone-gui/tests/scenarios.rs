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
         { kind = 'text', text = body }, { kind = 'bars', items = { { text = 'videos', value = 3 } }, \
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

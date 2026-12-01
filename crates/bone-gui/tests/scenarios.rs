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

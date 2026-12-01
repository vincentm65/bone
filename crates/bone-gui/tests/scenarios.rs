use bone_testkit::{Bone, Reply};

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

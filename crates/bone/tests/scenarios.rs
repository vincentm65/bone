use bone_testkit::{Bone, Reply, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_shows_its_output() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "echo hello"})))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.send("run it");
    tui.wait_text("Done.").await;
    assert_eq!(bone.model.requests().len(), 2);
}

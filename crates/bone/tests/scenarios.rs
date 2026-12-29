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

#[tokio::test(flavor = "multi_thread")]
async fn a_panel_in_the_answer_takes_what_is_typed_into_its_fields() {
    let answer = "Before it.\n\n~/.bone/plugins/tmp-price\n\nAfter it.";
    let bone = Bone::setup().reply(Reply::text(answer)).start().await;
    let mut tui = bone.tui().await;
    tui.send("hello");
    tui.wait_text("After it.").await;
    tui.wait_lua("bone.chat.session().session_id ~= nil").await;
    let chat = tui.eval("bone.chat.session().session_id");
    let chat_area = tui.area("chat");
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
    tui.lua("bone.plugin.load('tmp-price')");
    tui.wait_text("twice is 6 for nobody").await;
    assert_eq!(
        format!("{:?}", tui.area("chat")),
        format!("{chat_area:?}"),
        "the chat keeps its room"
    );

    tui.click_text("Name");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "tmp-price");
    tui.type_text("jq");
    tui.wait_text("for jq").await;
    tui.wait_text("jq▏").await;
    tui.paste(" and\nmore");
    tui.wait_text("for jq and more").await;
    tui.press("tab");
    tui.press("backspace");
    tui.type_text("37");
    tui.wait_text("twice is 74").await;
    assert_eq!(tui.prompt_text(), "", "the prompt was left alone");
    tui.press("enter");
    tui.wait_gone("▏").await;
    assert_eq!(tui.eval("tostring(bone.ui.panel.focused())"), "nil");
    tui.type_text("back");
    assert_eq!(tui.prompt_text(), "back");

    tui.press("f6");
    assert_eq!(tui.eval("bone.ui.panel.focused()"), "tmp-price");
    tui.press("enter");
    tui.type_text("0");
    tui.wait_text("twice is 740").await;
    tui.press("esc");
    tui.wait_gone("▏").await;
    assert_eq!(tui.eval("tostring(bone.ui.panel.focused())"), "nil");
    assert_eq!(tui.prompt_text(), "back");
}

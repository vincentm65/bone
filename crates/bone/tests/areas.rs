use bone_testkit::Bone;

fn names(areas: &[(String, bone_testkit::Area)]) -> Vec<&str> {
    areas.iter().map(|(n, _)| n.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_standard_ui_names_its_areas() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(120, 30).await;
    tui.wait_text("New session.").await;
    let areas = tui.areas();
    assert_eq!(names(&areas), ["chat", "input_gap", "prompt", "statusline"]);

    tui.type_text("/");
    tui.wait_text("/compact").await;
    assert!(names(&tui.areas()).contains(&"above_prompt"));
    tui.press("escape ctrl+u");

    tui.press("ctrl+o");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
    let sidebar = tui.area("panel:sessions").unwrap();
    let chat = tui.area("chat").unwrap();
    assert_eq!((sidebar.x, sidebar.y), (0, 0));
    assert_eq!(chat.x, sidebar.width + 1);

    tui.click("prompt");
    tui.wait_lua("bone.ui.panel.focused() == nil").await;
    assert_eq!(tui.context(), "main");

    tui.click("panel:sessions");
    tui.wait_lua("bone.ui.panel.focused() == 'sessions'").await;
}

use bone_gui::{Key, Modifiers};
use bone_testkit::{Bone, Gui, Value, json};

fn button(g: &mut Gui) -> (f32, f32) {
    let at = g.eval(
        "(function() local r = bone.gui.rect('composer-model'); return r.x + r.w / 2 .. ',' .. r.y + r.h / 2 end)()",
    );
    let (x, y) = at.split_once(',').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

fn status_error(g: &bone_gui::Gui, text: &str) -> bool {
    g.status
        .as_ref()
        .is_some_and(|s| s.error && s.text.contains(text))
}

fn status_ok(g: &bone_gui::Gui, text: &str) -> bool {
    g.status
        .as_ref()
        .is_some_and(|s| !s.error && s.text.contains(text))
}

#[tokio::test(flavor = "multi_thread")]
async fn models_switch_from_keys_wheel_picker_and_command() {
    let bone = Bone::setup()
        .no_provider()
        .config_file("gui-library", "standard\n")
        .core_lua(
            r#"bone.config.providers.alpha = { base_url = "http://127.0.0.1:9/v1", model = "a1", models = { "a1", "a2", "a3" } }
bone.config.providers.beta = { base_url = "http://127.0.0.1:9/v1", model = "b1" }
bone.config.provider = "alpha""#,
        )
        .start()
        .await;
    let settings = || -> Value {
        serde_json::from_str(&bone.read_config("settings.json")).unwrap_or_default()
    };
    let alpha = || settings()["providers"]["alpha"].clone();
    let mut g = bone.gui().await;
    g.wait_lua("bone.gui.rect('composer-model') ~= nil").await;

    let next_model = if cfg!(target_os = "macos") {
        Modifiers {
            logo: true,
            shift: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers::ALT
    };
    g.key(Key::Char('m'), next_model);
    g.wait_until("alt+m to pick a2", |_| alpha()["model"] == "a2")
        .await;
    g.wait_state("a2 in use", |g| status_ok(g, "a2")).await;

    let (x, y) = button(&mut g);
    g.inner().hover_at(x, y);
    g.inner().wheel(0.0, -60.0);
    g.wait_until("wheel down to pick a3", |_| alpha()["model"] == "a3")
        .await;
    g.wait_state("a3 in use", |g| status_ok(g, "a3")).await;
    g.inner().hover_at(x, y);
    g.inner().wheel(0.0, 60.0);
    g.wait_until("wheel up to pick a2", |_| alpha()["model"] == "a2")
        .await;
    g.wait_state("a2 in use again", |g| status_ok(g, "a2"))
        .await;

    let (x, y) = button(&mut g);
    g.click_at(x, y);
    g.wait_text("● a2").await;
    g.type_text("a9");
    g.wait_text("+ add a9").await;
    g.key(Key::Enter, Modifiers::NONE);
    let added = json!({ "model": "a9", "models": ["a1", "a2", "a3", "a9"] });
    g.wait_until("a9 to be added", |_| alpha() == added).await;
    g.wait_state("a9 in use", |g| status_ok(g, "a9")).await;

    g.lua("bone.cmd('/model rm a2')");
    let removed = json!(["a1", "a3", "a9"]);
    g.wait_until("a2 to be removed", |_| alpha()["models"] == removed)
        .await;
    g.wait_state("the removal", |g| status_ok(g, "removed a2"))
        .await;
    g.lua("bone.cmd('/model rm a9')");
    g.wait_state("the in-use error", |g| status_error(g, "a9 is in use"))
        .await;
    assert_eq!(alpha()["models"], removed);
    g.lua("bone.cmd('/model a5')");
    let used = json!({ "model": "a5", "models": ["a1", "a3", "a9", "a5"] });
    g.wait_until("a5 to be used", |_| alpha() == used).await;
    g.wait_state("a5 in use", |g| status_ok(g, "a5")).await;

    let (x, y) = button(&mut g);
    g.click_at(x, y);
    g.wait_text("● a5").await;
    g.type_text("b1");
    g.wait_until("the beta match", |s| {
        s.contains("beta · b1") && !s.contains("● a5")
    })
    .await;
    g.key(Key::Enter, Modifiers::NONE);
    g.wait_until("beta to be the provider", |_| {
        settings()["provider"] == "beta"
    })
    .await;
}

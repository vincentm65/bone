use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bone_core::Core;
use bone_core::scripting;
use bone_gui::{GuiOptions, Headless, Key, Modifiers};
use bone_server::Server;

fn settings(config: &Path) -> serde_json::Value {
    std::fs::read_to_string(config.join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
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
    g.painted.iter().any(|(t, _)| t.contains(text))
}

fn status_error(g: &Headless, text: &str) -> bool {
    (g.gui.status.as_ref()).is_some_and(|s| s.error && s.text.contains(text))
}

fn button(g: &mut Headless) -> (f32, f32) {
    let at = g
        .gui
        .eval("(function() local r = bone.gui.rect('composer-model'); return r.x + r.w / 2 .. ',' .. r.y + r.h / 2 end)()")
        .unwrap();
    let (x, y) = at.split_once(',').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn models_switch_from_keys_wheel_picker_and_command() {
    let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let config = config.path();
    std::fs::write(config.join("gui-library"), "standard\n").unwrap();
    std::fs::write(
        config.join("core.lua"),
        r#"bone.config.providers.alpha = { base_url = "http://127.0.0.1:9/v1", model = "a1", models = { "a1", "a2", "a3" } }
bone.config.providers.beta = { base_url = "http://127.0.0.1:9/v1", model = "b1" }
bone.config.provider = "alpha""#,
    )
    .unwrap();
    let loaded = scripting::load_with(config, &|_| None).unwrap();
    let server = Server::new(Arc::new(Core::from_loaded(loaded)));
    let opts = GuiOptions {
        cwd: work.path().to_string_lossy().into_owned(),
        reconnect: None,
        config_dir: Some(config.to_owned()),
    };
    let mut g = Headless::start(server.connect_in_process(), opts, 1000.0, 700.0)
        .await
        .unwrap();
    let alpha = |config: &Path| settings(config)["providers"]["alpha"].clone();
    until(&mut g, |g| {
        g.gui
            .eval("bone.gui.rect('composer-model') ~= nil")
            .unwrap()
            == "true"
    })
    .await;

    g.key(
        Key::Char('m'),
        Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
    );
    until(&mut g, |_| alpha(config)["model"] == "a2").await;
    assert_eq!(alpha(config)["model"], "a2", "alt+m");

    let (x, y) = button(&mut g);
    g.hover_at(x, y);
    g.wheel(0.0, -60.0);
    until(&mut g, |_| alpha(config)["model"] == "a3").await;
    assert_eq!(alpha(config)["model"], "a3", "wheel down");
    g.hover_at(x, y);
    g.wheel(0.0, 60.0);
    until(&mut g, |_| alpha(config)["model"] == "a2").await;
    assert_eq!(alpha(config)["model"], "a2", "wheel up");

    let (x, y) = button(&mut g);
    g.click_at(x, y);
    until(&mut g, |g| shows(g, "● a2")).await;
    g.text("a9");
    until(&mut g, |g| shows(g, "+ add a9")).await;
    g.key(Key::Enter, Modifiers::NONE);
    let added = serde_json::json!({ "model": "a9", "models": ["a1", "a2", "a3", "a9"] });
    until(&mut g, |_| alpha(config) == added).await;
    assert_eq!(alpha(config), added);

    g.gui.run_lua("t", "bone.cmd('/model rm a2')").unwrap();
    let removed = serde_json::json!(["a1", "a3", "a9"]);
    until(&mut g, |_| alpha(config)["models"] == removed).await;
    g.gui.run_lua("t", "bone.cmd('/model rm a9')").unwrap();
    until(&mut g, |g| status_error(g, "a9 is in use")).await;
    assert!(status_error(&g, "a9 is in use"), "{:?}", g.gui.status);
    assert_eq!(alpha(config)["models"], removed);
    g.gui.run_lua("t", "bone.cmd('/model a5')").unwrap();
    let used = serde_json::json!({ "model": "a5", "models": ["a1", "a3", "a9", "a5"] });
    until(&mut g, |_| alpha(config) == used).await;
    assert_eq!(alpha(config), used);

    let (x, y) = button(&mut g);
    g.click_at(x, y);
    until(&mut g, |g| shows(g, "● a5")).await;
    g.text("b1");
    until(&mut g, |g| shows(g, "beta · b1") && !shows(g, "● a5")).await;
    g.key(Key::Enter, Modifiers::NONE);
    until(&mut g, |_| settings(config)["provider"] == "beta").await;
    assert_eq!(settings(config)["provider"], "beta");
}

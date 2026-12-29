use bone_gui::{Key, Modifiers};
use bone_testkit::{Bone, json};

#[tokio::test(flavor = "multi_thread")]
async fn local_packages_can_be_checked_in_the_desktop_app() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("catalog.json"), "[]").unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file("plugins/old_a/gui.lua", "")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .config_file("plugins/old_b/gui.lua", "")
        .config_file("plugins/old_b/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua("require('bone.catalog').open()");
    gui.wait_text("old_a").await;
    gui.click_text("old_a");
    gui.click_text("old_b");
    gui.click_text("old_b");
    gui.wait_text("2 selected").await;
    gui.type_text("x");
    gui.wait_text("remove 2 packages?").await;
    gui.type_text("y");
    gui.wait_text("removed 2 packages").await;
    assert!(!bone.config_path("plugins/old_a").exists());
    assert!(!bone.config_path("plugins/old_b").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_a_local_gui_library_uses_it() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("catalog.json"), "[]").unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file(
            "libraries/mine/gui/defaults.lua",
            "bone.builtin('gui/defaults.lua')\nmine_loaded = true",
        )
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua("require('bone.catalog').open()");
    gui.wait_text("GUIs").await;
    gui.key(Key::Tab, Modifiers::NONE);
    gui.wait_text("mine").await;
    gui.click_text("mine");
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_until("mine to be the GUI library", |_| {
        bone.read_config("gui-library").trim() == "mine"
    })
    .await;
    gui.wait_text("Lua configuration reloaded").await;
    assert_eq!(gui.eval("mine_loaded"), "true");
    assert!(gui.state().lua_errors().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_turns_on_a_local_plugin_that_is_off() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("catalog.json"), "[]").unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() }, "plugins": { "disabled": ["old_a"] } })
                .to_string(),
        )
        .config_file("plugins/old_a/gui.lua", "old_a_loaded = true")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let mut gui = bone.gui().await;
    gui.lua("require('bone.catalog').open()");
    gui.wait_text("old_a").await;
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_text("old_a turned on").await;
    assert!(!bone.read_config("settings.json").contains("old_a"));
    assert_eq!(gui.eval("old_a_loaded"), "true");
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_with_a_local_and_an_available_package_installs_only_the_available_one() {
    let src = tempfile::tempdir().unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file("plugins/old_a/gui.lua", "")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let package = src.path().join("plugins/demo");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("gui.lua"), "demo_loaded = true").unwrap();
    std::fs::write(package.join("manifest.json"), r#"{ "version": "1.0.0" }"#).unwrap();
    let mut gui = bone.gui().await;
    gui.lua(&format!(
        r#"local src = {src:?}
           local files = {{}}
           for _, p in ipairs({{ "manifest.json", "gui.lua" }}) do
             local f = io.open(src .. "/plugins/demo/" .. p, "rb")
             local t = f:read("*a")
             f:close()
             files[#files + 1] = {{ path = p, sha256 = bone.sha256(t) }}
           end
           bone.fs.write(src .. "/catalog.json", bone.json.encode({{ {{ name = "demo", version = "1.0.0", description = "demo package", files = files }} }}))"#,
        src = src.path().display().to_string(),
    ));
    gui.lua("require('bone.catalog').open()");
    gui.wait_text("demo").await;
    gui.click_text("old_a");
    gui.click_text("demo");
    gui.click_text("demo");
    gui.wait_text("2 selected").await;
    gui.key(Key::Enter, Modifiers::NONE);
    gui.wait_text("install 1 selected package?").await;
    gui.type_text("y");
    gui.wait_text("installed 1 package").await;
    assert!(bone.config_path("plugins/demo/gui.lua").is_file());
    assert!(bone.config_path("plugins/old_a/gui.lua").is_file());
}

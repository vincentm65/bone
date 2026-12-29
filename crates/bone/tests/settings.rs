use bone_proto::client::Client;
use bone_proto::methods::{SettingSet, SettingsSet};
use bone_testkit::{Bone, Reply, Tui, Value, json};

fn saved(bone: &Bone) -> Value {
    serde_json::from_str(&bone.read_config("settings.json")).unwrap_or(Value::Null)
}

async fn other_client(bone: &Bone) -> Client {
    let (client, _events) = Client::new(bone.server.connect_in_process());
    client.initialize("settings-tests").await.unwrap();
    client
}

async fn set_setting(client: &Client, path: &str, value: Value) {
    client
        .request::<SettingsSet>(SettingSet {
            path: path.into(),
            value,
            session_id: None,
        })
        .await
        .unwrap();
}

async fn until(tui: &mut Tui, what: &str, check: impl Fn() -> bool) {
    tui.wait_until(what, |_| check()).await;
}

fn select(tui: &mut Tui, label: &str) {
    for _ in 0..60 {
        if tui.screen().contains(&format!("› {label}")) {
            return;
        }
        tui.press("down");
    }
    panic!("no row {label}:\n{}", tui.screen());
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_settings_apply_before_tui_lua_and_keys_save_them() {
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            r#"{ "tui": { "tool_detail": "full", "show_reasoning": true, "prompt_max_height": 7, "nope": 1 } }"#,
        )
        .tui_lua("bone.o.prompt_max_height = 4")
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("settings.json tui.nope: unknown option: nope")
        .await;
    assert_eq!(tui.eval("bone.o.tool_detail"), "full");
    assert_eq!(tui.eval("bone.o.show_reasoning"), "true");
    assert_eq!(tui.eval("bone.o.prompt_max_height"), "4");
    assert_eq!(tui.eval("bone.settings.get('tui.tool_detail')"), "full");

    tui.press("ctrl+t");
    until(&mut tui, "settings.json to save the new detail", || {
        saved(&bone)["tui"]["tool_detail"] == "summary"
    })
    .await;
    tui.wait_lua("bone.o.tool_detail == 'summary'").await;

    tui.lua("seen = nil bone.on('settings/changed', function(ev) seen = ev.path end)");
    let other = other_client(&bone).await;
    set_setting(&other, "tui.tool_detail", json!("rows")).await;
    tui.wait_lua("bone.o.tool_detail == 'rows' and seen == 'tui.tool_detail'")
        .await;
    assert_eq!(tui.eval("bone.settings.get('tui.tool_detail')"), "rows");
    assert_eq!(saved(&bone)["tui"]["tool_detail"], "rows");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_setting_changed_elsewhere_applies_once_and_leaves_overrides_alone() {
    let bone = Bone::setup()
        .config_file("settings.json", r#"{ "tui": { "prompt_max_height": 7 } }"#)
        .tui_lua(
            "bone.o.prompt_max_height = 4
             changes = 0
             bone.on('settings/changed', function() changes = changes + 1 end)",
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    let other = other_client(&bone).await;

    set_setting(&other, "model", json!("new")).await;
    tui.wait_lua("changes == 1").await;
    assert_eq!(tui.eval("bone.o.prompt_max_height"), "4");

    set_setting(&other, "tui.prompt_max_height", json!(8)).await;
    tui.wait_lua("bone.o.prompt_max_height == 8").await;
    assert_eq!(tui.eval("changes"), "2");
}

#[tokio::test(flavor = "multi_thread")]
async fn options_with_choices_take_only_those() {
    let bone = Bone::setup()
        .tui_lua(
            r#"R = {}
               R.full = pcall(function() bone.o.tool_detail = 'full' end)
               R.bogus = select(2, pcall(function() bone.o.tool_detail = 'bogus' end))
               R.apply = select(2, pcall(function() bone.o.apply('tool_detail=bogus') end))
               R.choices = table.concat(bone.o.info('tool_detail').choices, ',')
               R.define = select(2, pcall(function()
                 bone.o.define('x_choice', 'a', { choices = { 'b' } })
               end))"#,
        )
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.eval("R.full"), "true");
    assert_eq!(tui.eval("bone.o.tool_detail"), "full");
    let bogus = tui.eval("R.bogus");
    assert!(
        bogus.contains("tool_detail must be one of: summary, rows, full"),
        "{bogus}"
    );
    let apply = tui.eval("R.apply");
    assert!(apply.contains("must be one of"), "{apply}");
    assert_eq!(tui.eval("R.choices"), "summary,rows,full");
    let define = tui.eval("R.define");
    assert!(define.contains("not one of its choices"), "{define}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_switched_off_in_settings_are_listed_not_loaded() {
    let bone = Bone::setup()
        .config_file("settings.json", r#"{ "plugins": { "disabled": ["off"] } }"#)
        .config_file("plugins/kept/tui.lua", "ran_kept = true")
        .config_file("plugins/off/tui.lua", "ran_off = true")
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.wait_text("New session.").await;
    assert_eq!(tui.eval("ran_kept"), "true");
    assert_eq!(tui.eval("ran_off"), "nil");
    tui.send("/plugins");
    let screen = tui.wait_text("off").await;
    assert!(screen.contains("kept    ● on    tui"), "{screen}");
    assert!(screen.contains("off     ○ off   tui"), "{screen}");
    tui.lua("bone.plugin.load('off')");
    assert_eq!(tui.eval("ran_off"), "true");
}

fn providers_setup() -> bone_testkit::Setup {
    Bone::setup()
        .core_lua(
            r#"bone.config.provider = "fake"
               bone.config.providers.ds = { base_url = "http://127.0.0.1:9/v1", model = "d1" }"#,
        )
        .config_file(
            "settings.json",
            r#"{ "providers": { "extra": { "base_url": "http://127.0.0.1:9/v1", "model": "e1" } } }"#,
        )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_providers_page_uses_edits_resets_adds_and_deletes() {
    let bone = providers_setup().start().await;
    let other = other_client(&bone).await;
    other
        .request::<bone_proto::methods::SecretsSet>(bone_proto::methods::SecretSet {
            provider: "extra".into(),
            key: Some("sk-extra".into()),
        })
        .await
        .unwrap();
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;
    tui.send("/config");
    tui.wait_text("Settings").await;
    tui.press("tab");
    let screen = tui.wait_text("› ds").await;
    assert!(
        screen.contains("fake     fake") && screen.contains("● in use"),
        "{screen}"
    );
    tui.press("enter");
    until(&mut tui, "the provider choice to save", || {
        saved(&bone)["provider"] == "ds"
    })
    .await;
    tui.wait_text("d1 · ctx").await;
    tui.press("e");
    tui.wait_text("Reasoning effort").await;
    tui.press("enter ctrl+u");
    tui.type_text("auto");
    tui.press("enter");
    until(&mut tui, "the model to save", || {
        saved(&bone)["providers"]["ds"]["model"] == "auto"
    })
    .await;
    tui.press("down down down down enter");
    until(&mut tui, "the reasoning effort to save", || {
        saved(&bone)["providers"]["ds"]["reasoning_effort"] == "low"
    })
    .await;
    tui.press("down enter");
    until(&mut tui, "images to switch off", || {
        saved(&bone)["providers"]["ds"]["supports_images"] == false
    })
    .await;
    tui.press("down enter");
    until(&mut tui, "stream usage to switch off", || {
        saved(&bone)["providers"]["ds"]["stream_usage"] == false
    })
    .await;
    tui.press("down enter");
    tui.type_text("sk-9");
    tui.press("enter");
    until(&mut tui, "the key to be stored", || {
        bone.read_config("secrets.json").contains("sk-9")
    })
    .await;
    assert!(!tui.screen().contains("sk-9"));
    assert!(!bone.read_config("settings.json").contains("sk-9"));

    tui.press("up up up up up up up r");
    until(&mut tui, "the model to reset", || {
        saved(&bone)["providers"]["ds"]["model"].is_null()
    })
    .await;
    assert_eq!(saved(&bone)["providers"]["ds"]["reasoning_effort"], "low");
    tui.press("escape d");
    tui.wait_text("is defined in core.lua or by a plugin").await;

    tui.press("a");
    tui.wait_text("› new provider").await;
    tui.press("enter");
    tui.type_text("mine");
    tui.press("enter down enter");
    tui.type_text("http://h/v1");
    tui.press("enter down enter");
    tui.type_text("m1");
    tui.press("enter down down enter");
    tui.type_text("sk-new");
    tui.press("enter down down enter");
    until(&mut tui, "the new provider to save", || {
        saved(&bone)["providers"]["mine"] == json!({ "base_url": "http://h/v1", "model": "m1" })
    })
    .await;
    until(&mut tui, "the new key to be stored", || {
        bone.read_config("secrets.json").contains("sk-new")
    })
    .await;

    tui.press("escape");
    tui.wait_text("› ds").await;
    select(&mut tui, "extra");
    tui.press("d");
    tui.wait_text("delete extra and its saved key?").await;
    tui.press("y");
    until(&mut tui, "the provider and its key to go", || {
        saved(&bone)["providers"]["extra"].is_null()
            && !bone.read_config("secrets.json").contains("sk-extra")
    })
    .await;
    assert_eq!(saved(&bone)["providers"]["mine"]["model"], "m1");
    assert!(bone.read_config("secrets.json").contains("sk-new"));
    let screen = tui.wait_text("deleted extra").await;
    assert!(!screen.contains("e1"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_compaction_limit_saves_numbers_and_resets_when_emptied() {
    let bone = Bone::start().await;
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;
    tui.send("/config");
    tui.wait_text("Settings").await;
    tui.press("tab");
    tui.wait_text("› fake").await;
    tui.press("e");
    tui.wait_text("Reasoning effort").await;
    select(&mut tui, "Compaction limit");

    tui.press("enter ctrl+u");
    tui.type_text("0");
    tui.press("enter");
    until(&mut tui, "the limit to save as a number", || {
        saved(&bone)["providers"]["fake"]["compact_limit"] == json!(0)
    })
    .await;

    tui.press("enter ctrl+u enter");
    until(&mut tui, "an empty limit to reset", || {
        saved(&bone)["providers"]["fake"]["compact_limit"].is_null()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_general_page_pages_edits_validates_and_saves_options() {
    let bone = Bone::setup()
        .tui_lua("for i = 1, 12 do bone.o.define('test_' .. i, i) end")
        .config_file(
            "plugins/guard/core.lua",
            "bone.hook('tool_call', function() end)",
        )
        .core_lua("bone.hook('system', function() end, { priority = 5 })")
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;
    tui.send("/config");
    let screen = tui.wait_text("1–10 of").await;
    for tab in [" General ", " Providers ", " Plugins"] {
        assert!(screen.contains(tab), "{tab} in {screen}");
    }
    tui.press("down down down down down down down down down");
    assert!(tui.screen().contains("1–10 of"));
    tui.press("down");
    assert!(tui.screen().contains("2–11 of"));
    tui.press("up up up up up up up up up up");
    assert!(tui.screen().contains("1–10 of"));

    select(&mut tui, "show reasoning");
    tui.press("enter");
    until(&mut tui, "show reasoning to save", || {
        saved(&bone)["tui"]["show_reasoning"] == json!(true)
    })
    .await;
    assert_eq!(tui.eval("bone.o.show_reasoning"), "true");
    select(&mut tui, "tool detail");
    tui.press("enter");
    until(&mut tui, "tool detail to save", || {
        saved(&bone)["tui"]["tool_detail"] == "rows"
    })
    .await;

    for _ in 0..30 {
        tui.press("up");
    }
    select(&mut tui, "prompt max height");
    tui.press("enter ctrl+u");
    tui.type_text("x");
    tui.press("enter");
    tui.wait_text("must be a whole number").await;
    tui.press("enter ctrl+u");
    tui.type_text("7");
    tui.press("enter");
    until(&mut tui, "the height to save", || {
        saved(&bone)["tui"]["prompt_max_height"] == json!(7)
    })
    .await;
    assert_eq!(tui.eval("bone.o.prompt_max_height"), "7");

    tui.press("shift+tab");
    tui.wait_text("MESSAGE").await;
    for _ in 0..14 {
        tui.press("down");
    }
    let screen = tui.wait_text("TOOL_CALL").await;
    assert!(screen.find("SYSTEM") < screen.find("TOOL_CALL"), "{screen}");
    assert!(screen.contains("priority 5"), "{screen}");
    if cfg!(target_os = "linux") {
        assert!(screen.contains("plugins/guard/core.lua:1"), "{screen}");
    }
}

async fn plugin_loaded(client: &Client, name: &str) -> Option<bool> {
    client
        .request::<bone_proto::methods::PluginList>(bone_proto::methods::Empty {})
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.name == name)
        .map(|p| p.loaded)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_plugins_page_switches_plugins_and_edits_their_settings() {
    let bone = Bone::setup()
        .config_file("plugins/corepart/core.lua", "COREPART = true")
        .config_file(
            "plugins/webby/manifest.json",
            r#"{ "title": "Webby", "settings": [
                 { "key": "n", "label": "Results", "type": "integer", "default": 5, "min": 1, "max": 10 } ] }"#,
        )
        .start()
        .await;
    let other = other_client(&bone).await;
    assert_eq!(plugin_loaded(&other, "corepart").await, Some(true));
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;
    tui.send("/config");
    tui.wait_text("General").await;
    tui.press("tab tab");
    tui.wait_text("corepart    ● on    tui + core").await;
    select(&mut tui, "corepart");
    tui.press("space");
    until(&mut tui, "the plugin to be switched off", || {
        saved(&bone)["plugins"]["disabled"] == json!(["corepart"])
    })
    .await;
    let deadline = tokio::time::Instant::now() + bone_testkit::WAIT;
    while plugin_loaded(&other, "corepart").await != Some(false) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "corepart was not unloaded"
        );
        tui.settle().await;
    }

    tui.press("tab tab tab");
    select(&mut tui, "Compaction");
    tui.press("enter");
    let screen = tui.wait_text("Settings › General › Compaction").await;
    assert!(screen.contains("Turns kept in full"), "{screen}");
    tui.press("tab right escape");
    tui.wait_text("› Compaction").await;

    tui.press("shift+tab shift+tab shift+tab");
    select(&mut tui, "Webby");
    tui.press("enter");
    let screen = tui.wait_text("Settings › Plugins › Webby").await;
    assert!(screen.contains("Results"), "{screen}");
    assert!(saved(&bone)["webby"].is_null());
    tui.press("enter ctrl+u");
    tui.type_text("12");
    tui.press("enter");
    tui.wait_text("between 1 and 10").await;
    tui.press("enter ctrl+u");
    tui.type_text("7");
    tui.press("enter");
    until(&mut tui, "the plugin setting to save", || {
        saved(&bone)["webby"]["n"] == json!(7)
    })
    .await;
    tui.press("r");
    until(&mut tui, "the plugin setting to reset", || {
        saved(&bone)["webby"]["n"].is_null()
    })
    .await;
    tui.press("escape");
    tui.wait_text("› Webby").await;
    tui.press("escape");
    tui.wait_gone(" Providers ").await;

    for target in ["webby", "Webby"] {
        tui.lua(&format!("require('bone.config').open('{target}')"));
        tui.wait_text("Settings › Plugins › Webby").await;
        tui.press("escape");
        tui.wait_text("› Webby").await;
        tui.press("escape");
        tui.wait_gone(" Providers ").await;
    }
}

fn offered(request: &Value) -> Vec<String> {
    request["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["function"]["name"].as_str().map(String::from))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tools_page_takes_a_tool_away_from_the_model() {
    let bone = Bone::setup()
        .reply(Reply::call("read_file", json!({"path": "x"})))
        .reply(Reply::text("all done here"))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 34).await;
    tui.wait_text("New session.").await;
    tui.send("/config");
    tui.wait_text("General").await;
    tui.press("shift+tab shift+tab");
    tui.wait_text("read_file").await;
    select(&mut tui, "read_file");
    tui.press("space");
    tui.wait_text("read_file off").await;
    until(&mut tui, "the tool to be switched off", || {
        saved(&bone)["tools"]["disabled"] == json!(["read_file"])
    })
    .await;
    tui.press("escape");
    tui.wait_gone(" Providers ").await;

    tui.send("read it");
    tui.wait_text("all done here").await;
    let requests = bone.model.wait_requests(2).await;
    let tools = offered(&requests[0]);
    assert!(tools.contains(&"shell".to_string()), "{tools:?}");
    assert!(!tools.contains(&"read_file".to_string()), "{tools:?}");
    assert!(
        requests[1]
            .to_string()
            .contains("the user turned the read_file tool off"),
        "{}",
        requests[1]
    );
}

fn write_package(src: &std::path::Path, name: &str, lua: &str) {
    let pkg = src.join("plugins").join(name);
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("tui.lua"), lua).unwrap();
    std::fs::write(
        pkg.join("manifest.json"),
        format!(r#"{{ "version": "1.0.0", "description": "{name} package" }}"#),
    )
    .unwrap();
}

fn publish(tui: &mut Tui, src: &std::path::Path, names: &[&str]) {
    let names = names
        .iter()
        .map(|n| format!("{n:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    tui.lua(&format!(
        r#"local src = {src:?}
           local function file(name, p)
             local f = io.open(src .. "/plugins/" .. name .. "/" .. p, "rb")
             local t = f:read("*a")
             f:close()
             return t
           end
           local index = {{}}
           for _, name in ipairs({{ {names} }}) do
             local files = {{}}
             for _, p in ipairs({{ "manifest.json", "tui.lua" }}) do
               files[#files + 1] = {{ path = p, sha256 = bone.sha256(file(name, p)) }}
             end
             index[#index + 1] = {{ name = name, version = "1.0.0", description = name .. " package", files = files }}
           end
           bone.fs.write(src .. "/catalog.json", bone.json.encode(index))"#,
        src = src.display().to_string(),
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalog_installs_updates_and_removes_packages() {
    let src = tempfile::tempdir().unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    write_package(src.path(), "demo", "demo_loaded = (demo_loaded or 0) + 1");
    publish(&mut tui, src.path(), &["demo"]);
    tui.send("/catalog");
    let screen = tui.wait_text("demo").await;
    assert!(screen.contains("Available"), "{screen}");
    tui.press("enter");
    tui.wait_text("install demo? Its Lua runs with your permissions.")
        .await;
    tui.press("y");
    let installed = bone.config_path("plugins/demo");
    until(&mut tui, "demo to be installed", || {
        installed.join("tui.lua").is_file() && installed.join("manifest.json").is_file()
    })
    .await;
    let screen = tui.wait_text("demo installed").await;
    assert!(screen.contains("Installed"), "{screen}");
    assert_eq!(tui.eval("demo_loaded"), "1");

    write_package(src.path(), "demo_two", "demo_two_loaded = true");
    publish(&mut tui, src.path(), &["demo", "demo_two"]);
    tui.press("u");
    tui.wait_text("demo_two").await;
    tui.press("space a enter");
    tui.wait_text("install 2 selected packages?").await;
    tui.press("y");
    tui.wait_text("installed 1, reinstalled 1 packages").await;
    assert!(bone.config_path("plugins/demo_two/tui.lua").is_file());
    assert_eq!(tui.eval("demo_two_loaded"), "true");
    assert_eq!(tui.eval("demo_loaded"), "2");

    std::fs::write(installed.join("tui.lua"), "-- edited").unwrap();
    tui.press("u");
    tui.wait_text("Updates: 1").await;
    std::fs::write(src.path().join("plugins/demo/tui.lua"), "tampered = true").unwrap();
    tui.press("enter y");
    tui.wait_text("demo/tui.lua does not match the catalog")
        .await;
    assert_eq!(
        std::fs::read_to_string(installed.join("tui.lua")).unwrap(),
        "-- edited"
    );

    tui.press("x");
    tui.wait_text("remove demo?").await;
    tui.press("y");
    until(&mut tui, "demo to be removed", || !installed.exists()).await;
    let backed_up = std::fs::read_dir(bone.config_path("plugins-backup"))
        .unwrap()
        .flatten()
        .any(|e| e.path().join("demo").is_dir());
    assert!(backed_up);
    tui.press("escape");
    tui.wait_text("New session.").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local_packages_are_checked_and_removed_together() {
    let src = tempfile::tempdir().unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file("plugins/old_a/tui.lua", "old_a_loaded = true")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .config_file("plugins/old_b/tui.lua", "old_b_loaded = true")
        .config_file("plugins/old_b/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    write_package(src.path(), "demo", "demo_loaded = true");
    publish(&mut tui, src.path(), &["demo"]);
    tui.send("/catalog");
    tui.wait_text("old_b").await;
    tui.press("space down space");
    tui.wait_text("Selected: 2").await;
    tui.press("x");
    tui.wait_text("remove 2 packages?").await;
    tui.press("y");
    until(&mut tui, "both local plugins to be removed", || {
        !bone.config_path("plugins/old_a").exists() && !bone.config_path("plugins/old_b").exists()
    })
    .await;
    tui.wait_text("removed 2 packages").await;
    let screen = tui.wait_text("Selected: 0").await;
    assert!(!screen.contains("[x]"), "{screen}");
    let backed_up = std::fs::read_dir(bone.config_path("plugins-backup"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("old_a").is_dir() || e.path().join("old_b").is_dir())
        .count();
    assert_eq!(backed_up, 2);
    tui.press("escape");
    tui.wait_text("New session.").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_on_a_local_library_uses_it() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("catalog.json"), "[]").unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file(
            "libraries/mine/tui/defaults.lua",
            r#"bone.builtin("tui/defaults.lua")"#,
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    tui.send("/catalog");
    tui.wait_text("Plugins").await;
    tui.press("tab");
    tui.wait_text("mine").await;
    tui.press("enter");
    until(&mut tui, "mine to be in use", || {
        std::fs::read_to_string(bone.config_path("library")).is_ok_and(|s| s.trim() == "mine")
    })
    .await;
    tui.wait_text("Using TUI library: mine").await;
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
        .config_file("plugins/old_a/tui.lua", "old_a_loaded = true")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    tui.send("/catalog");
    tui.wait_text("old_a").await;
    tui.press("enter");
    tui.wait_text("old_a turned on").await;
    assert!(saved(&bone)["plugins"]["disabled"].is_null());
    assert_eq!(tui.eval("old_a_loaded"), "true");
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_with_a_local_and_an_available_package_installs_only_the_available_one() {
    let src = tempfile::tempdir().unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .config_file("plugins/old_a/tui.lua", "old_a_loaded = true")
        .config_file("plugins/old_a/manifest.json", r#"{ "version": "1.0.0" }"#)
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    write_package(src.path(), "demo", "demo_loaded = true");
    publish(&mut tui, src.path(), &["demo"]);
    tui.send("/catalog");
    tui.wait_text("demo").await;
    tui.press("space down space");
    tui.wait_text("Selected: 2").await;
    tui.press("enter");
    tui.wait_text("install 1 selected package?").await;
    tui.press("y");
    tui.wait_text("installed 1 package").await;
    assert!(bone.config_path("plugins/demo/tui.lua").is_file());
    assert!(bone.config_path("plugins/old_a/tui.lua").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_finds_what_is_ready_and_fails_fast() {
    let src = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    for (name, sh, cmd) in [
        (
            "claude",
            "case $1 in --version) echo '9.9.9 (Claude Code)';; auth) echo '{\"loggedIn\": false}';; esac",
            "@echo off\r\nif \"%1\"==\"--version\" echo 9.9.9 Claude Code\r\nif \"%1\"==\"auth\" echo {\"loggedIn\": false}",
        ),
        ("codex", "echo 'codex-cli 1.2.3'", "@echo codex-cli 1.2.3"),
    ] {
        let path = bin.path().join(if cfg!(windows) {
            format!("{name}.cmd")
        } else {
            name.to_string()
        });
        let script = if cfg!(windows) {
            format!("{cmd}\r\n")
        } else {
            format!("#!/bin/sh\n{sh}\n")
        };
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            &path,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
        )
        .unwrap();
    }
    let status = if cfg!(windows) {
        "& %s auth status"
    } else {
        "%s auth status"
    };
    std::fs::write(bin.path().join("auth.json"), "{}").unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 40).await;
    tui.wait_text("New session.").await;
    tui.lua(&format!(
        r#"local d = require('bone.detect')
           d.dirs = {{ {bin:?} }}
           d.clis = {{
             {{ command = "claude", preset = "claude_code", status = {status:?} }},
             {{ command = "codex", preset = "codex", auth = {bin:?} .. "/auth.json" }},
           }}
           d.servers = {{ {{ name = "mine", title = "My server", base_url = {url:?} }} }}
           d.getenv = function(k) if k == "DEEPSEEK_API_KEY" then return "sk-x" end end
           require('bone.setup').open()"#,
        bin = bin.path().display().to_string(),
        url = bone.model.url(),
    ));
    tui.wait_text("Ready on this machine").await;
    let screen = tui.wait_gone("looking for CLIs").await;
    let order = [
        "Claude Code",
        "● not signed in",
        "Codex",
        "● signed in",
        "v9.9.9",
        "‹ bone's agent loop ›",
        "v1.2.3",
        "My server",
        "DeepSeek",
        "● key found",
        "$DEEPSEEK_API_KEY",
        "On this machine",
        "Hosted",
        "OpenRouter",
        "OpenAI",
    ]
    .map(|text| {
        screen
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {screen}"))
    });
    assert!(order.is_sorted(), "{screen}");
    assert_eq!(screen.matches("DeepSeek").count(), 1, "{screen}");
    assert_eq!(screen.matches("OpenRouter").count(), 1, "{screen}");

    tui.press("enter");
    tui.wait_text("not signed in. Run `claude auth login`")
        .await;
    tui.press("down right");
    tui.wait_text("Codex's own loop").await;

    tui.press("down enter");
    let screen = tui.wait_text("› Model").await;
    assert!(screen.contains(bone.model.url()), "{screen}");
    tui.press("enter");
    tui.type_text("m");
    tui.press("enter up enter ctrl+u");
    tui.type_text("http://127.0.0.1:1/v1");
    tui.press("enter down down down down enter");
    tui.wait_text("Continue again to save it").await;
    tui.press("enter");
    tui.wait_text("Finish (no plugins)").await;
    tui.press("enter");
    let screen = tui.wait_text("Not working yet").await;
    assert!(
        screen.contains("mine did not answer: nothing answered at 127.0.0.1:1"),
        "{screen}"
    );
    assert!(bone.model.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn setup_adds_a_provider_its_key_and_packages() {
    let src = tempfile::tempdir().unwrap();
    let bone = Bone::setup()
        .config_file(
            "settings.json",
            &json!({ "catalog": { "url": src.path() } }).to_string(),
        )
        .reply(Reply::text("ok"))
        .start()
        .await;
    let mut tui = bone.tui_sized(100, 30).await;
    tui.wait_text("New session.").await;
    write_package(src.path(), "demo", "demo_loaded = true");
    write_package(src.path(), "extra", "extra_loaded = true");
    publish(&mut tui, src.path(), &["extra", "demo"]);
    tui.lua(&format!(
        r#"local path = {:?} .. "/catalog.json"
           local f = io.open(path, "rb")
           local index = bone.json.decode(f:read("*a"))
           f:close()
           index[2].recommended = true
           bone.fs.write(path, bone.json.encode(index))"#,
        src.path().display().to_string()
    ));
    tui.lua(
        "local d = require('bone.detect') d.clis, d.servers, d.getenv = {}, {}, function() end",
    );
    tui.lua("require('bone.setup').open()");
    tui.wait_text("Choose a provider").await;
    tui.press("enter");
    let screen = tui.wait_text("› Model").await;
    assert!(screen.contains("http://localhost:8080/v1"), "{screen}");
    tui.press("up enter ctrl+u");
    tui.type_text("http://127.0.0.1:1/v1");
    tui.press("enter down");
    tui.wait_text("not reachable").await;
    tui.press("down down down enter");
    tui.wait_text("nothing answered at 127.0.0.1:1").await;
    tui.press("up up up enter ctrl+u");
    tui.type_text("fake");
    tui.press("enter down enter");
    tui.type_text("sk-1");
    tui.press("enter");
    let screen = tui.screen();
    assert!(
        screen.contains("•••• (4 characters)") && !screen.contains("sk-1"),
        "{screen}"
    );
    tui.press("down down enter");
    tui.wait_text("Continue again to save it").await;
    assert!(saved(&bone)["providers"]["local"].is_null());

    tui.press("up up up up enter ctrl+u");
    tui.type_text(bone.model.url());
    tui.press("enter down down down down enter");
    let screen = tui.wait_text("the recommended plugins are checked").await;
    let order = [
        "Install 1 and finish",
        "Recommended",
        "[✓] demo",
        "More",
        "[ ] extra",
    ]
    .map(|text| {
        screen
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {screen}"))
    });
    assert!(order.is_sorted(), "{screen}");
    tui.press("down space down space up up enter");
    let screen = tui.wait_text("You're all set").await;
    assert!(
        screen.contains("local · fake") && screen.contains("Plugins    extra"),
        "{screen}"
    );
    assert!(bone.config_path("plugins/extra/tui.lua").is_file());
    assert!(!bone.config_path("plugins/demo").exists());
    let settings = saved(&bone);
    assert_eq!(settings["provider"], "local");
    assert_eq!(
        settings["providers"]["local"],
        json!({ "base_url": bone.model.url(), "model": "fake" })
    );
    assert!(bone.read_config("secrets.json").contains("sk-1"));
    assert!(!bone.read_config("settings.json").contains("sk-1"));
    let checks = bone.model.requests();
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0]["model"], "fake");

    tui.press("enter");
    tui.wait_gone("You're all set").await;
    assert_eq!(tui.prompt_text(), "Explain this project");
}

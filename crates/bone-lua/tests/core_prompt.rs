use bone_lua::{Side, new_state, run_runtime};
use mlua::Lua;
use std::path::Path;

const BASE: &str = "You are bone, a coding assistant working in the user's terminal. Use the tools\nto inspect files, make changes and run commands. Read files before editing\nthem. Keep changes minimal and focused, and keep answers concise.\n";

fn core(dir: &Path) -> Lua {
    let lua = new_state(Side::Core, Some(dir)).expect("state");
    lua.load("bone.config = bone.config or {}; bone.rpc = { register = function() end }; bone.hook = function() end; bone.queue = { add = function() end }; bone.attachments = { upload = function() return 'ref' end }")
        .exec()
        .expect("stubs");
    run_runtime(&lua, "core/defaults.lua").expect("defaults");
    lua
}

fn prompt(lua: &Lua, client: &str) -> String {
    lua.load(format!(
        "return bone.config.system_prompt({{ cwd = '/w', session_id = 's', client = {client} }})"
    ))
    .eval::<String>()
    .expect("system_prompt")
}

#[test]
fn prompt_follows_the_client() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    let tui = prompt(&lua, "'bone-tui'");
    let gui = prompt(&lua, "'bone-gui'");
    assert!(tui.starts_with(BASE));
    assert!(tui.contains("The user is in bone's terminal app (TUI)."));
    assert!(tui.contains("# Changing bone itself"));
    assert!(!tui.contains("# Showing images"));
    assert!(gui.starts_with(BASE));
    assert!(gui.contains("The user is in bone's desktop app (GUI)."));
    assert!(gui.contains("# Changing bone itself"));
    assert!(gui.contains("\n# Showing images\n"));
    assert_eq!(prompt(&lua, "'bone-headless'"), BASE);
    assert_eq!(prompt(&lua, "nil"), BASE);
    lua.load("local base = bone.config.system_prompt; bone.config.system_prompt = function(ctx) return '[' .. base(ctx) .. ']' end")
        .exec()
        .expect("wrap");
    assert_eq!(prompt(&lua, "'bone-tui'"), format!("[{tui}]"));
    assert_eq!(prompt(&lua, "'bone-headless'"), format!("[{BASE}]"));
    lua.load(r#"local real = bone.builtin; bone.builtin = function(name) if name == "tui/prompt.lua" then error('no built-in runtime file for "bone.customizing_prompt"', 0) end return real(name) end"#)
        .exec()
        .expect("nested miss");
    let err = lua
        .load("return bone.config.system_prompt({ client = 'bone-tui' })")
        .eval::<String>()
        .expect_err("rethrown");
    assert!(err.to_string().contains("bone.customizing_prompt"));
}

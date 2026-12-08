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
fn one_prompt_for_every_client() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    let full = prompt(&lua, "'bone-gui'");
    assert!(full.starts_with(BASE));
    assert!(full.contains("# Changing bone itself"));
    assert!(full.contains("docs/customizing.md"));
    assert!(full.contains("\n# Showing images\n"));
    for client in ["'bone-tui'", "'bone-headless'", "nil"] {
        assert_eq!(prompt(&lua, client), full, "client {client}");
    }
    lua.load("local base = bone.config.system_prompt; bone.config.system_prompt = function(ctx) return '[' .. base(ctx) .. ']' end")
        .exec()
        .expect("wrap");
    assert_eq!(prompt(&lua, "'bone-tui'"), format!("[{full}]"));
}

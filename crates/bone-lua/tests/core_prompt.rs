use bone_lua::{Side, new_state, run_runtime};
use mlua::Lua;
use std::path::Path;

const BASE: &str = "You are bone, a coding agent working in a software repository. Use the tools to inspect files,\nmake changes and run commands. Be concise.\n";

fn core(dir: &Path) -> Lua {
    let lua = new_state(Side::Core, Some(dir)).expect("state");
    lua.load("bone.config = bone.config or {}; bone.rpc = { register = function() end }; bone.hooked = {}; bone.hook = function(point, fn) bone.hooked[point] = bone.hooked[point] or {}; table.insert(bone.hooked[point], fn) end; bone.queue = { add = function() end }; bone.attachments = { upload = function() return 'ref' end }")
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

fn hook(lua: &Lua, point: &str, ev: &str) -> String {
    lua.load(format!(
        "local r = bone.hooked['{point}'][1]({ev}) or {{}}; return tostring(r.retry)"
    ))
    .eval::<String>()
    .expect("hook")
}

#[test]
fn failed_calls_are_retried_only_when_the_failure_can_pass() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    for (ev, want) in [
        (
            "{ attempt = 1, error = 'request failed: connection refused' }",
            "2000",
        ),
        (
            "{ attempt = 3, error = 'HTTP 429: slow', response = { status = 429, headers = { ['retry-after'] = '60' } } }",
            "30000",
        ),
        (
            "{ attempt = 6, error = 'HTTP 503: busy', response = { status = 503 } }",
            "nil",
        ),
        (
            "{ attempt = 1, error = 'HTTP 401: no key', response = { status = 401 } }",
            "nil",
        ),
    ] {
        assert_eq!(hook(&lua, "request_error", ev), want, "{ev}");
    }
}

#[test]
fn one_prompt_for_every_client() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    let full = prompt(&lua, "'bone-gui'");
    assert!(full.starts_with(BASE));
    assert!(full.contains("Stop as soon as the change is verified"));
    assert!(full.contains("\n- To make a lasting change to bone"));
    assert!(full.contains("docs/customizing.md"));
    assert!(full.contains("\nTo show an image, save a PNG"));
    assert!(full.contains("\n- When the user wants to see, watch or use something, put it in this chat as a chart, diagram, live view\n  or form, instead of printing numbers once or giving them a command to run: docs/show.md"));
    assert!(full.ends_with("This chat's ID is s.\n"));
    for client in ["'bone-tui'", "'bone-headless'", "nil"] {
        assert_eq!(prompt(&lua, client), full, "client {client}");
    }
    lua.load("local base = bone.config.system_prompt; bone.config.system_prompt = function(ctx) return '[' .. base(ctx) .. ']' end")
        .exec()
        .expect("wrap");
    assert_eq!(prompt(&lua, "'bone-tui'"), format!("[{full}]"));
}

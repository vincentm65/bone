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
        "local r = bone.hooked['{point}'][1]({ev}) or {{}}; return tostring(r.retry or r.continue)"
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
        ("{ attempt = 2, error = 'stream error: reset' }", "4000"),
        (
            "{ attempt = 3, error = 'HTTP 503: busy', response = { status = 503 } }",
            "8000",
        ),
        (
            "{ attempt = 5, error = 'HTTP 429: slow down', response = { status = 429 } }",
            "20000",
        ),
        ("{ attempt = 1, error = 'HTTP 408: timeout' }", "2000"),
        (
            "{ attempt = 1, error = 'provider error: {\"code\":502}' }",
            "2000",
        ),
        (
            "{ attempt = 1, error = 'provider error: Overloaded' }",
            "2000",
        ),
        (
            "{ attempt = 6, error = 'HTTP 503: busy', response = { status = 503 } }",
            "nil",
        ),
        (
            "{ attempt = 1, error = 'HTTP 400: bad request', response = { status = 400 } }",
            "nil",
        ),
        (
            "{ attempt = 1, error = 'HTTP 401: no key', response = { status = 401 } }",
            "nil",
        ),
        (
            "{ attempt = 1, error = 'provider error: model not found' }",
            "nil",
        ),
        (
            "{ attempt = 1, error = 'no model provider is configured: run /setup' }",
            "nil",
        ),
    ] {
        assert_eq!(hook(&lua, "request_error", ev), want, "{ev}");
    }
    lua.load("bone.config.request_retries = 0")
        .exec()
        .expect("off");
    assert_eq!(
        hook(
            &lua,
            "request_error",
            "{ attempt = 1, error = 'request failed: x' }"
        ),
        "nil"
    );
}

#[test]
fn an_empty_reply_is_continued_twice_a_turn() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    for (ev, want) in [
        ("{ content = '', continued = 0 }", "Continue."),
        ("{ content = ' \\n', continued = 1 }", "Continue."),
        ("{ content = '', continued = 2 }", "nil"),
        ("{ content = 'Done.', continued = 0 }", "nil"),
        ("{ content = '', continued = 0, ended = 'length' }", "nil"),
    ] {
        assert_eq!(hook(&lua, "settle", ev), want, "{ev}");
    }
}

#[test]
fn one_prompt_for_every_client() {
    let dir = tempfile::tempdir().expect("dir");
    let lua = core(dir.path());
    let full = prompt(&lua, "'bone-gui'");
    assert!(full.starts_with(BASE));
    assert!(full.contains("Stop as soon as the change is verified"));
    assert!(full.contains("\nIf asked to change bone itself"));
    assert!(full.contains("docs/customizing.md"));
    assert!(full.contains("\nTo show an image, save a PNG"));
    for client in ["'bone-tui'", "'bone-headless'", "nil"] {
        assert_eq!(prompt(&lua, client), full, "client {client}");
    }
    lua.load("local base = bone.config.system_prompt; bone.config.system_prompt = function(ctx) return '[' .. base(ctx) .. ']' end")
        .exec()
        .expect("wrap");
    assert_eq!(prompt(&lua, "'bone-tui'"), format!("[{full}]"));
}

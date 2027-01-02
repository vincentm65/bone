pub mod sources;
pub mod sys;
pub mod wait;

use std::path::{Path, PathBuf};

use mlua::{ExternalResult, Function, Lua, LuaSerdeExt, MultiValue, Table, Value};

include!(concat!(env!("OUT_DIR"), "/runtime_files.rs"));

macro_rules! docs_files {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../../docs/", $path)))),*]
    };
}

pub const DOCS: &[(&str, &str)] = docs_files![
    "customizing.md",
    "customizing/customizing-tui.md",
    "customizing/customizing-gui.md",
    "customizing/customizing-panels.md",
    "customizing/customizing-popups.md",
    "customizing/customizing-chat.md",
    "customizing/customizing-core.md",
    "customizing/customizing-plugins.md",
    "show.md",
    "show/system-monitor.lua",
    "show/inbox.lua",
    "show/log.lua",
    "show/calculator.lua",
    "show/quiz.lua",
    "show/progress.lua",
    "show/bars.lua",
    "show/calendar.lua",
    "show/heatmap.lua",
    "show/flowchart.lua",
    "lua.md",
    "architecture.md",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Core,
    Tui,
    Gui,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Core => "core",
            Side::Tui => "tui",
            Side::Gui => "gui",
        }
    }
}

pub const API_VERSION: u32 = 1;

pub const GIT_COMMIT: &str = env!("BONE_GIT_COMMIT");
pub const SOURCE_DIR: &str = env!("BONE_SOURCE_DIR");

static CORE_CAPABILITIES: &[&str] = &[
    "lua",
    "json",
    "modules",
    "fs",
    "core.config",
    "core.tools",
    "core.hooks",
    "core.providers",
    "core.jobs",
    "core.http_stream",
    "core.ask",
    "core.health",
    "core.ready",
    "core.reload",
    "core.hooks.system",
    "core.hooks.context",
    "core.hooks.errors",
    "core.hooks.stream",
    "core.hooks.session",
    "core.hooks.settle",
    "core.hooks.compact",
    "core.hooks.tools",
    "core.hooks.response",
    "core.session_write",
    "core.session_cancel",
    "core.queue",
    "core.model",
    "core.mcp",
    "core.rpc",
    "core.emit",
    "plugins.state",
    "docs",
];

static TUI_CAPABILITIES: &[&str] = &[
    "lua",
    "json",
    "modules",
    "fs",
    "tui.keymaps",
    "tui.input",
    "tui.commands",
    "tui.events",
    "tui.local_events",
    "tui.command_specs",
    "tui.dynamic_options",
    "tui.options",
    "tui.request",
    "tui.prompt",
    "tui.prompt_edit",
    "tui.chat_data",
    "tui.chat",
    "tui.windows",
    "tui.panels",
    "tui.regions",
    "tui.views",
    "tui.pickers",
    "tui.themes",
    "tui.jobs",
    "jobs.streaming",
    "tui.model",
    "tui.rpc",
    "plugins.state",
    "docs",
    "plugins.lifecycle",
    "tui.session",
    "ui.options",
    "ui.events",
    "ui.commands",
    "ui.keymaps",
    "ui.themes",
    "ui.chat_data",
    "ui.views",
    "ui.request",
    "ui.layout",
    "ui.windows",
    "ui.panels",
    "ui.input",
    "ui.prompt",
    "ui.jobs",
    "ui.plugins",
    "ui.session",
    "ui.local_events",
    "ui.command_specs",
    "ui.dynamic_options",
    "ui.pickers",
    "ui.elements",
    "ui.model",
    "ui.rpc",
    "ui.restart",
];

static GUI_CAPABILITIES: &[&str] = &[
    "lua",
    "json",
    "modules",
    "fs",
    "plugins.state",
    "docs",
    "ui.options",
    "ui.events",
    "ui.commands",
    "ui.keymaps",
    "ui.themes",
    "ui.chat_data",
    "ui.views",
    "ui.request",
    "ui.windows",
    "ui.input",
    "ui.prompt",
    "ui.jobs",
    "ui.plugins",
    "ui.session",
    "ui.local_events",
    "ui.command_specs",
    "ui.dynamic_options",
    "ui.pickers",
    "ui.elements",
    "ui.model",
    "ui.rpc",
    "ui.restart",
    "jobs.streaming",
    "plugins.lifecycle",
    "gui.nodes",
    "gui.window",
    "gui.notifications",
    "gui.dialogs",
    "gui.window_nodes",
];

pub fn capabilities(side: Side) -> &'static [&'static str] {
    match side {
        Side::Core => CORE_CAPABILITIES,
        Side::Tui => TUI_CAPABILITIES,
        Side::Gui => GUI_CAPABILITIES,
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SAVES: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let id = SAVES.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}.{id}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if private { 0o600 } else { 0o666 });
    #[cfg(not(unix))]
    let _ = private;
    let saved = options
        .open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, bytes))
        .and_then(|()| std::fs::rename(&tmp, path));
    if saved.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    saved
}

fn capability_table(lua: &Lua, side: Side) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, capabilities(side).len())?;
    for name in capabilities(side) {
        table.set(*name, true)?;
    }
    Ok(table)
}

pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BONE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    sys::home_dir().unwrap_or_else(|| ".".into()).join(".bone")
}

pub fn plugins(config_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(config_dir.join("plugins")) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter(|p| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(['.', '_']))
        })
        .collect();
    dirs.sort();
    dirs
}

pub fn collect_lua_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !entry.file_name().to_string_lossy().starts_with('.') {
                collect_lua_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "lua") {
            out.push(path);
        }
    }
}

pub fn run_user_plugins_each(
    lua: &Lua,
    config_dir: &Path,
    file: &str,
    skip: &dyn Fn(&str) -> bool,
) -> mlua::Result<Vec<(String, mlua::Error)>> {
    let mut failed = Vec::new();
    for plugin in plugins(config_dir) {
        let name = plugin_name(&plugin);
        if skip(&name) {
            continue;
        }
        set_loading(lua, Some(&plugin))?;
        let r = run_file(lua, &plugin.join(file));
        set_loading(lua, None)?;
        if let Err(e) = r {
            failed.push((name, e));
        }
    }
    Ok(failed)
}

pub fn plugin_name(dir: &Path) -> String {
    dir.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn set_loading(lua: &Lua, plugin: Option<&Path>) -> mlua::Result<()> {
    let bone: Table = lua.globals().get("bone")?;
    match plugin {
        Some(dir) => {
            let t = lua.create_table()?;
            t.set("name", plugin_name(dir))?;
            t.set("dir", dir.to_string_lossy().as_ref())?;
            bone.set("_loading", t)
        }
        None => bone.set("_loading", Value::Nil),
    }
}

fn valid_state_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn state_path(config_dir: &Path, side: Side, name: &str) -> PathBuf {
    config_dir
        .join("state")
        .join(side.name())
        .join(format!("{name}.json"))
}

fn install_state(
    lua: &Lua,
    bone: &Table,
    side: Side,
    config_dir: Option<&Path>,
) -> mlua::Result<()> {
    let state = lua.create_table()?;
    let memory = lua.create_table()?;
    let check = |name: &str| -> mlua::Result<()> {
        if valid_state_name(name) {
            Ok(())
        } else {
            Err(mlua::Error::runtime(format!(
                "invalid state name {name:?} (letters, digits, _, - and .)"
            )))
        }
    };
    let dir = config_dir.map(Path::to_owned);
    let mem = memory.clone();
    state.set(
        "load",
        lua.create_function(move |lua, name: String| {
            check(&name)?;
            let text: Option<String> = match &dir {
                None => mem.get(name.as_str())?,
                Some(d) => match std::fs::read_to_string(state_path(d, side, &name)) {
                    Ok(t) => Some(t),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => return Err(mlua::Error::runtime(format!("state {name}: {e}"))),
                },
            };
            match text {
                None => Ok(Value::Table(lua.create_table()?)),
                Some(t) => {
                    let v: serde_json::Value = serde_json::from_str(&t)
                        .map_err(|e| mlua::Error::runtime(format!("state {name}: {e}")))?;
                    to_lua(lua, &v)
                }
            }
        })?,
    )?;
    let dir = config_dir.map(Path::to_owned);
    state.set(
        "save",
        lua.create_function(move |_, (name, value): (String, Value)| {
            check(&name)?;
            let text =
                serde_json::to_string_pretty(&from_lua(&value)?).map_err(mlua::Error::external)?;
            let Some(d) = &dir else {
                return memory.set(name, text);
            };
            let path = state_path(d, side, &name);
            write_atomic(&path, text.as_bytes(), false)
                .map_err(|e| mlua::Error::runtime(format!("state {name}: {e}")))
        })?,
    )?;
    bone.set("state", state)
}

pub fn new_state(side: Side, config_dir: Option<&Path>) -> mlua::Result<Lua> {
    let lua = Lua::new();
    #[cfg(target_os = "android")]
    lua.load("jit.off()").exec()?;
    let os: Table = lua.globals().get("os")?;
    os.set(
        "getenv",
        lua.create_function(|_, name: String| Ok(std::env::var(name).ok()))?,
    )?;
    let bone = lua.create_table()?;
    bone.set("side", side.name())?;
    bone.set("version", env!("CARGO_PKG_VERSION"))?;
    let build = lua.create_table()?;
    build.set("commit", GIT_COMMIT)?;
    build.set("source", SOURCE_DIR)?;
    build.set(
        "exe",
        (sys::current_exe().ok()).map(|p| p.to_string_lossy().into_owned()),
    )?;
    build.set(
        "args",
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )?;
    bone.set("build", build)?;
    bone.set("api_version", API_VERSION)?;
    bone.set("capabilities", capability_table(&lua, side)?)?;
    bone.set(
        "has_capability",
        lua.create_function(
            move |_, name: String| Ok(capabilities(side).contains(&name.as_str())),
        )?,
    )?;
    bone.set(
        "api_info",
        lua.create_function(move |lua, ()| {
            let info = lua.create_table()?;
            info.set("version", API_VERSION)?;
            info.set("side", side.name())?;
            info.set("os", std::env::consts::OS)?;
            info.set("capabilities", capability_table(lua, side)?)?;
            Ok(info)
        })?,
    )?;
    if let Some(dir) = config_dir {
        bone.set("config_dir", dir.to_string_lossy().as_ref())?;
    }
    lua.globals().set("bone", &bone)?;
    install_state(&lua, &bone, side, config_dir)?;
    let fs = lua.create_table()?;
    fs.set(
        "list",
        lua.create_function(|lua, dir: String| {
            let dir = expand_home(&dir);
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    return mlua::IntoLuaMulti::into_lua_multi(
                        (Value::Nil, format!("{}: {e}", dir.display())),
                        lua,
                    );
                }
            };
            let mut list: Vec<(String, bool, Option<u64>, Option<u64>)> = entries
                .flatten()
                .map(|e| {
                    let metadata = e.metadata().ok();
                    let modified = metadata
                        .as_ref()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs());
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        e.path().is_dir(),
                        metadata.as_ref().map(std::fs::Metadata::len),
                        modified,
                    )
                })
                .collect();
            list.sort();
            let out = lua.create_table()?;
            for (name, is_dir, size, modified) in list {
                let t = lua.create_table()?;
                t.set("name", name)?;
                t.set("type", if is_dir { "dir" } else { "file" })?;
                if let Some(size) = size {
                    t.set("size", size)?;
                }
                if let Some(modified) = modified {
                    t.set("modified", modified)?;
                }
                out.push(t)?;
            }
            mlua::IntoLuaMulti::into_lua_multi(out, lua)
        })?,
    )?;
    fs.set(
        "mkdir",
        lua.create_function(|lua, dir: String| {
            let r = std::fs::create_dir_all(expand_home(&dir));
            fs_result(lua, r.map_err(|e| format!("{dir}: {e}")))
        })?,
    )?;
    fs.set(
        "remove_tree",
        lua.create_function(|lua, dir: String| {
            let r = std::fs::remove_dir_all(expand_home(&dir));
            fs_result(lua, r.map_err(|e| format!("{dir}: {e}")))
        })?,
    )?;
    fs.set(
        "write",
        lua.create_function(|lua, (path, text): (String, mlua::String)| {
            let r = write_atomic(&expand_home(&path), &text.as_bytes(), false);
            fs_result(lua, r.map_err(|e| format!("{path}: {e}")))
        })?,
    )?;
    bone.set("fs", fs)?;
    bone.set(
        "sha256",
        lua.create_function(|_, text: mlua::String| {
            Ok(
                ring::digest::digest(&ring::digest::SHA256, &text.as_bytes())
                    .as_ref()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
            )
        })?,
    )?;
    if let Some(dir) = config_dir.map(Path::to_owned) {
        bone.set(
            "ui_libraries",
            lua.create_function(move |lua, ()| {
                let out = lua.create_table()?;
                let tui = tui_library(&dir).unwrap_or_else(|| "standard".into());
                let gui = library(&dir, Side::Gui).unwrap_or_else(|| "standard".into());
                out.set("tui", tui)?;
                out.set("gui", gui)?;
                let mine = lua.create_table()?;
                for name in tui_libraries(&dir) {
                    let lib = dir.join("libraries").join(&name);
                    let t = lua.create_table()?;
                    t.set("tui", lib.join("tui").is_dir())?;
                    t.set("gui", lib.join("gui").is_dir())?;
                    t.set("name", name)?;
                    mine.push(t)?;
                }
                out.set("mine", mine)?;
                out.set("dir", dir.join("libraries").to_string_lossy().as_ref())?;
                Ok(out)
            })?,
        )?;
    }
    let docs = lua.create_table()?;
    docs.set(
        "list",
        lua.create_function(|lua, ()| {
            let out = lua.create_table()?;
            for (name, src) in DOCS.iter().filter(|(name, _)| name.ends_with(".md")) {
                let entry = lua.create_table()?;
                entry.set("name", *name)?;
                entry.set(
                    "desc",
                    src.lines().find(|l| !l.trim().is_empty()).unwrap_or(""),
                )?;
                out.push(entry)?;
            }
            Ok(out)
        })?,
    )?;
    docs.set(
        "read",
        lua.create_function(
            |lua, name: String| match DOCS.iter().find(|(p, _)| *p == name) {
                Some((_, src)) => {
                    mlua::IntoLuaMulti::into_lua_multi(Value::String(lua.create_string(src)?), lua)
                }
                None => {
                    let mut known: Vec<&str> = DOCS.iter().map(|(p, _)| *p).collect();
                    known.sort();
                    mlua::IntoLuaMulti::into_lua_multi(
                        (
                            Value::Nil,
                            format!("no guide {name:?} (available: {})", known.join(", ")),
                        ),
                        lua,
                    )
                }
            },
        )?,
    )?;
    bone.set("docs", docs)?;

    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, v: Value| {
            Ok(lua.from_value::<serde_json::Value>(v)?.to_string())
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, s: String| {
            to_lua(lua, &serde_json::from_str(&s).into_lua_err()?)
        })?,
    )?;
    json.set("null", lua.null())?;
    bone.set("json", json)?;

    setup_require(&lua, side, config_dir)?;
    let util: Table = lua.load("return require('bone.util')").eval()?;
    bone.set("inspect", util.get::<Function>("inspect")?)?;
    bone.set("util", util)?;
    Ok(lua)
}

pub fn to_lua(lua: &Lua, v: &serde_json::Value) -> mlua::Result<Value> {
    Ok(match v {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(b) => Value::Boolean(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Integer(i),
            None => Value::Number(n.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(s) => Value::String(lua.create_string(s)?),
        serde_json::Value::Array(a) => {
            let t = lua.create_table_with_capacity(a.len(), 0)?;
            for (i, v) in a.iter().enumerate() {
                t.raw_set(i + 1, to_lua(lua, v)?)?;
            }
            t.set_metatable(Some(lua.array_metatable()))?;
            Value::Table(t)
        }
        serde_json::Value::Object(o) => {
            let t = lua.create_table_with_capacity(0, o.len())?;
            for (k, v) in o {
                t.raw_set(k.as_str(), to_lua(lua, v)?)?;
            }
            Value::Table(t)
        }
    })
}

pub fn from_lua(v: &Value) -> mlua::Result<serde_json::Value> {
    walk(v, 0)
}

fn walk(v: &Value, depth: u32) -> mlua::Result<serde_json::Value> {
    if depth > 128 {
        return Err(mlua::Error::runtime(
            "table nests too deeply (does it contain itself?)",
        ));
    }
    Ok(match v {
        Value::Nil => serde_json::Value::Null,
        Value::Boolean(b) => serde_json::Value::Bool(*b),
        Value::Integer(i) => serde_json::Value::from(*i),
        Value::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                serde_json::Value::from(*n as i64)
            } else {
                serde_json::Value::from(*n)
            }
        }
        Value::String(s) => serde_json::Value::String(s.to_str()?.to_owned()),
        Value::Table(t) => {
            let len = t.raw_len();
            let count = t.clone().pairs::<Value, Value>().count();
            let marked = || matches!(serde_json::to_value(t), Ok(serde_json::Value::Array(_)));
            if len == count && (len > 0 || marked()) {
                let mut a = Vec::with_capacity(len);
                for i in 1..=len {
                    a.push(walk(&t.raw_get::<Value>(i)?, depth + 1)?);
                }
                serde_json::Value::Array(a)
            } else {
                let mut o = serde_json::Map::new();
                for pair in t.clone().pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    let key = match k {
                        Value::String(s) => s.to_str()?.to_owned(),
                        Value::Integer(i) => i.to_string(),
                        other => {
                            return Err(mlua::Error::runtime(format!(
                                "cannot use a {} as a JSON key",
                                other.type_name()
                            )));
                        }
                    };
                    o.insert(key, walk(&v, depth + 1)?);
                }
                serde_json::Value::Object(o)
            }
        }
        Value::LightUserData(u) if u.0.is_null() => serde_json::Value::Null,
        other => {
            return Err(mlua::Error::runtime(format!(
                "cannot convert a {} to JSON",
                other.type_name()
            )));
        }
    })
}

fn runtime_source(rel: &str) -> Option<(String, String)> {
    builtin_source(rel).map(|src| (src.to_owned(), format!("runtime/{rel}")))
}

pub fn tui_library(config_dir: &Path) -> Option<String> {
    let name = std::fs::read_to_string(config_dir.join("library")).ok()?;
    let name = name.trim();
    (!name.is_empty() && name != "standard").then(|| name.to_owned())
}

pub fn gui_library(config_dir: &Path) -> Option<String> {
    let name = std::fs::read_to_string(config_dir.join("gui-library")).ok()?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

pub fn set_gui_library(config_dir: &Path, name: &str) -> Result<(), String> {
    let known = ["standard", "bare"].contains(&name)
        || config_dir.join("libraries").join(name).join("gui").is_dir();
    if !known {
        return Err(format!("no GUI library named {name}"));
    }
    let path = config_dir.join("gui-library");
    std::fs::write(&path, format!("{name}\n")).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn library(config_dir: &Path, side: Side) -> Option<String> {
    if side == Side::Gui
        && let Some(name) = gui_library(config_dir)
    {
        return (name != "standard").then_some(name);
    }
    let name = tui_library(config_dir)?;
    match side {
        Side::Tui => Some(name),
        Side::Gui if name == "bare" => Some(name),
        Side::Gui
            if config_dir
                .join("libraries")
                .join(&name)
                .join("gui")
                .is_dir() =>
        {
            Some(name)
        }
        Side::Gui | Side::Core => None,
    }
}

pub fn tui_runtime_source(config_dir: Option<&Path>, rel: &str) -> Option<(String, String)> {
    frontend_runtime_source(config_dir, Side::Tui, rel)
}

pub fn frontend_runtime_source(
    config_dir: Option<&Path>,
    side: Side,
    rel: &str,
) -> Option<(String, String)> {
    if let Some(dir) = config_dir
        && let Some(name) = library(dir, side)
    {
        let path = dir.join("libraries").join(name).join(rel);
        if let Ok(src) = std::fs::read_to_string(&path) {
            return Some((src, path.to_string_lossy().into_owned()));
        }
    }
    runtime_source(rel)
}

pub fn tui_libraries(config_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(config_dir.join("libraries"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && n != "standard" && n != "bare")
        .collect();
    names.sort();
    names
}

pub fn library_entry(app: &str, base: &str) -> String {
    let file = if base == "bare" { "bare" } else { "defaults" };
    format!("bone.builtin(\"{app}/{file}.lua\")\n")
}

pub fn create_tui_library(
    config_dir: &Path,
    name: &str,
    base: &str,
    side: Side,
) -> Result<PathBuf, String> {
    let valid = !name.starts_with('.')
        && !["", "bare", "standard"].contains(&name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    if !valid {
        return Err(format!("bad library name {name:?}"));
    }
    if !["", "bare"].contains(&base) {
        return Err(format!("no library to start from named {base}"));
    }
    let root = config_dir.join("libraries");
    let dest = root.join(name);
    if dest.exists() {
        return Err(format!("{} already exists", dest.display()));
    }
    let tmp = root.join(format!(".{name}.tmp"));
    let make = || -> std::io::Result<()> {
        let _ = std::fs::remove_dir_all(&tmp);
        let app = if side == Side::Gui { "gui" } else { "tui" };
        std::fs::create_dir_all(tmp.join(app))?;
        std::fs::write(tmp.join(app).join("defaults.lua"), library_entry(app, base))?;
        std::fs::rename(&tmp, &dest)
    };
    make().map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp);
        format!("{}: {e}", dest.display())
    })?;
    Ok(dest)
}

fn files_under(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if let Ok(rel) = path.strip_prefix(root) {
                let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
                out.push(parts.join("/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn remove_empty_dirs(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_empty_dirs(&path);
            let _ = std::fs::remove_dir(&path);
        }
    }
}

pub fn delete_tui_library(config_dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !tui_libraries(config_dir).iter().any(|n| n == name) {
        return Err(format!("{name} is not one of your libraries"));
    }
    if tui_library(config_dir).as_deref() == Some(name)
        || gui_library(config_dir).as_deref() == Some(name)
    {
        return Err(format!("{name} is in use; switch to another first"));
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let root = config_dir.join("libraries");
    let to = root.join(format!(".deleted-{name}-{secs}"));
    std::fs::rename(root.join(name), &to).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

pub fn set_tui_library(config_dir: &Path, name: &str) -> Result<(), String> {
    let path = config_dir.join("library");
    let r = match name {
        "standard" => match std::fs::remove_file(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        },
        "bare" => std::fs::write(&path, "bare\n"),
        _ if tui_libraries(config_dir).iter().any(|n| n == name) => {
            std::fs::write(&path, format!("{name}\n"))
        }
        _ => return Err(format!("no library named {name}")),
    };
    r.map_err(|e| format!("{}: {e}", path.display()))
}

const BUILTIN_README: &str = "\
# bone's built-in files, to read

These are copies of the Lua files built into bone (its `runtime/` folder),
rewritten at every start so they always match the bone in use. bone never
loads them: editing them changes nothing, and the edit is lost at the next
start. To change something, see `../customizing.md`: changes go in a UI
library of your own, starting from `bone.builtin(...)`.
";

pub fn write_docs(config_dir: &Path) -> std::io::Result<()> {
    let builtin = config_dir.join("docs").join("builtin");
    let docs = DOCS
        .iter()
        .map(|(name, src)| (config_dir.join("docs").join(name), *src));
    let runtime = RUNTIME.iter().map(|(rel, src)| (builtin.join(rel), *src));
    let readme = std::iter::once((builtin.join("README.md"), BUILTIN_README));
    for (path, src) in docs.chain(runtime).chain(readme) {
        if std::fs::read_to_string(&path).is_ok_and(|old| old == src) {
            continue;
        }
        std::fs::create_dir_all(path.parent().expect("a file's directory"))?;
        std::fs::write(&path, src)?;
    }
    for rel in files_under(&builtin) {
        if rel != "README.md" && builtin_source(&rel).is_none() {
            let _ = std::fs::remove_file(builtin.join(&rel));
        }
    }
    remove_empty_dirs(&builtin);
    Ok(())
}

pub fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), sys::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn fs_result(lua: &Lua, r: Result<(), String>) -> mlua::Result<mlua::MultiValue> {
    match r {
        Ok(()) => mlua::IntoLuaMulti::into_lua_multi(true, lua),
        Err(e) => mlua::IntoLuaMulti::into_lua_multi((Value::Nil, e), lua),
    }
}

pub fn builtin_source(rel: &str) -> Option<&'static str> {
    RUNTIME.iter().find(|(p, _)| *p == rel).map(|(_, src)| *src)
}

pub fn run_runtime(lua: &Lua, rel: &str) -> mlua::Result<()> {
    let (src, name) = runtime_source(rel)
        .ok_or_else(|| mlua::Error::runtime(format!("missing runtime file {rel}")))?;
    lua.load(src).set_name(format!("@{name}")).exec()
}

pub fn run_file(lua: &Lua, path: &Path) -> mlua::Result<bool> {
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => {
            return Err(mlua::Error::external(format!(
                "cannot read {}: {e}",
                path.display()
            )));
        }
    };
    lua.load(src)
        .set_name(format!("@{}", path.display()))
        .exec()?;
    Ok(true)
}

fn setup_require(lua: &Lua, side: Side, config_dir: Option<&Path>) -> mlua::Result<()> {
    let package: Table = lua.globals().get("package")?;
    let mut path: String = package.get("path")?;
    if let Some(dir) = config_dir {
        let mut prefix = String::new();
        let mut names: Vec<String> = Vec::new();
        for root in std::iter::once(dir.to_owned()).chain(plugins(dir)) {
            let d = root.join("lua");
            let d = d.to_string_lossy();
            prefix.push_str(&format!("{d}/?.lua;{d}/?/init.lua;"));
            if root != dir {
                names.push(
                    root.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        path = format!("{prefix}{path}");
        lua.globals().get::<Table>("bone")?.set("plugins", names)?;
    } else {
        lua.globals()
            .get::<Table>("bone")?
            .set("plugins", lua.create_table()?)?;
    }
    let absolute: Vec<&str> = path
        .split(';')
        .filter(|entry| Path::new(entry).is_absolute())
        .collect();
    package.set("path", absolute.join(";"))?;
    let dir = config_dir.map(Path::to_owned);
    let searcher = lua.create_function(move |lua, name: String| {
        let rel = name.replace('.', "/");
        for candidate in [format!("lua/{rel}.lua"), format!("lua/{rel}/init.lua")] {
            let found = match side {
                Side::Tui | Side::Gui => frontend_runtime_source(dir.as_deref(), side, &candidate),
                _ => runtime_source(&candidate),
            };
            if let Some((src, chunk_name)) = found {
                let f = lua
                    .load(src)
                    .set_name(format!("@{chunk_name}"))
                    .into_function()?;
                return Ok(Value::Function(f));
            }
        }
        Ok(Value::String(lua.create_string(format!(
            "\n\tno runtime module '{name}'"
        ))?))
    })?;
    let builtin = lua.create_function(|lua, name: String| {
        let candidates = if name.contains('/') {
            vec![name.clone()]
        } else {
            let rel = name.replace('.', "/");
            vec![format!("lua/{rel}.lua"), format!("lua/{rel}/init.lua")]
        };
        let Some((rel, src)) = candidates
            .iter()
            .find_map(|c| builtin_source(c).map(|s| (c.clone(), s)))
        else {
            return Err(mlua::Error::runtime(format!(
                "no built-in runtime file for {name:?}"
            )));
        };
        lua.load(src)
            .set_name(format!("@runtime/{rel} (built-in)"))
            .call::<MultiValue>(name)
    })?;
    lua.globals()
        .get::<Table>("bone")?
        .set("builtin", builtin)?;
    let list: Table = package
        .get("loaders")
        .or_else(|_| package.get("searchers"))?;
    for i in (2..=list.raw_len()).rev() {
        list.raw_set(i + 1, list.raw_get::<Value>(i)?)?;
    }
    list.raw_set(2, searcher)?;
    Ok(())
}

pub fn short_error(e: &mlua::Error) -> String {
    let full = e.to_string();
    let first = full.lines().next().unwrap_or("").trim();
    first
        .strip_prefix("runtime error: ")
        .unwrap_or(first)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_helpers() {
        let lua = new_state(Side::Tui, None).unwrap();
        let out: String = lua
            .load(r#"return bone.json.encode(bone.json.decode('{"a":[1,2,{"b":null}],"c":1.5,"d":{}}'))"#)
            .eval()
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v, serde_json::json!({"a": [1, 2, {}], "c": 1.5, "d": {}}));
        let null: String = lua
            .load("return bone.json.encode({ x = bone.json.null })")
            .eval()
            .unwrap();
        assert_eq!(null, r#"{"x":null}"#);
        let lists: Value = lua
            .load(
                r#"local t = bone.json.decode('{"a":[],"b":{},"c":[1],"d":[[]],"g":[]}')
                table.remove(t.c)
                t.e, t.f, t.g.k = {}, { "x" }, 1
                return t"#,
            )
            .eval()
            .unwrap();
        assert_eq!(
            from_lua(&lists).unwrap(),
            serde_json::json!({ "a": [], "b": {}, "c": [], "d": [[]], "e": {}, "f": ["x"], "g": { "k": 1 } })
        );
        let encoded: String = lua
            .load(r#"return bone.json.encode(bone.json.decode('{"a":[],"b":{}}'))"#)
            .eval()
            .unwrap();
        let encoded: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(encoded, serde_json::json!({ "a": [], "b": {} }));
        let hash: String = lua.load(r#"return bone.sha256("abc")"#).eval().unwrap();
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let s: String = lua
            .load(r#"return bone.inspect({1, "x", k = {true}})"#)
            .eval()
            .unwrap();
        assert_eq!(s, "{\n  1,\n  \"x\",\n  k = {\n    true\n  }\n}");
        let parts: Vec<String> = lua
            .load(r#"return bone.util.split("a.b..c", ".")"#)
            .eval()
            .unwrap();
        assert_eq!(parts, ["a", "b", "", "c"]);
        assert_eq!(
            lua.load("return bone.side").eval::<String>().unwrap(),
            "tui"
        );
    }

    #[test]
    fn fs_list_includes_file_metadata() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.txt"), b"abc").unwrap();
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        let lua = new_state(Side::Tui, None).unwrap();
        let path = dir.path().to_string_lossy();
        let (name, size, modified, kind): (String, u64, u64, String) = lua
            .load(format!(
                "local x = bone.fs.list({path:?}); return x[2].name, x[2].size, x[2].modified, x[2].type"
            ))
            .eval()
            .unwrap();
        assert_eq!(name, "note.txt");
        assert_eq!(size, 3);
        assert!(modified > 0);
        assert_eq!(kind, "file");
    }

    #[test]
    fn state_persists_per_side_and_plugins_know_their_name() {
        let dir = tempfile::tempdir().unwrap();
        let lua = new_state(Side::Core, Some(dir.path())).unwrap();
        lua.load(r#"bone.state.save("x", { a = 1, list = { "b" } })"#)
            .exec()
            .unwrap();
        let text = std::fs::read_to_string(dir.path().join("state/core/x.json")).unwrap();
        assert!(text.contains("\"a\": 1"), "{text}");
        let a: i64 = lua.load("return bone.state.load('x').a").eval().unwrap();
        assert_eq!(a, 1);
        let empty: bool = lua
            .load("return next(bone.state.load('missing')) == nil")
            .eval()
            .unwrap();
        assert!(empty);
        assert!(lua.load("bone.state.save('../x', {})").exec().is_err());
        let tui = new_state(Side::Tui, Some(dir.path())).unwrap();
        let own: Value = tui.load("return bone.state.load('x').a").eval().unwrap();
        assert!(own.is_nil());
        let mem = new_state(Side::Tui, None).unwrap();
        let v: i64 = mem
            .load("bone.state.save('y', { n = 3 }); return bone.state.load('y').n")
            .eval()
            .unwrap();
        assert_eq!(v, 3);

        std::fs::create_dir_all(dir.path().join("plugins/p1")).unwrap();
        std::fs::write(
            dir.path().join("plugins/p1/core.lua"),
            "seen = bone._loading.name",
        )
        .unwrap();
        assert!(
            run_user_plugins_each(&lua, dir.path(), "core.lua", &|_| false)
                .unwrap()
                .is_empty()
        );
        let seen: String = lua.load("return seen").eval().unwrap();
        assert_eq!(seen, "p1");
        let after: Value = lua.load("return bone._loading").eval().unwrap();
        assert!(after.is_nil());
    }

    #[test]
    fn require_finds_user_modules_but_builtins_stay_built_in() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("lua/my")).unwrap();
        std::fs::write(dir.path().join("lua/my/mod.lua"), "return { x = 1 }").unwrap();
        std::fs::create_dir_all(dir.path().join("lua/bone")).unwrap();
        std::fs::write(
            dir.path().join("lua/bone/util.lua"),
            "return { inspect = function() return 'mine' end }",
        )
        .unwrap();
        let lua = new_state(Side::Core, Some(dir.path())).unwrap();
        assert_eq!(
            lua.load("return require('my.mod').x")
                .eval::<i64>()
                .unwrap(),
            1
        );
        assert_eq!(
            lua.load("return bone.inspect(1)").eval::<String>().unwrap(),
            "1"
        );
        let err = lua.load("require('nope.nothing')").exec().unwrap_err();
        assert!(
            err.to_string().contains("no runtime module 'nope.nothing'"),
            "{err}"
        );
    }

    #[test]
    fn package_path_has_no_cwd_relative_entries() {
        let dir = tempfile::tempdir().unwrap();
        for lua in [
            new_state(Side::Tui, None).unwrap(),
            new_state(Side::Core, Some(dir.path())).unwrap(),
            new_state(Side::Core, Some(Path::new("relative-config"))).unwrap(),
        ] {
            let path: String = lua.load("return package.path").eval().unwrap();
            assert!(!path.is_empty());
            for entry in path.split(';').filter(|entry| !entry.is_empty()) {
                assert!(
                    Path::new(entry).is_absolute(),
                    "relative package.path entry {entry:?} in {path:?}"
                );
            }
        }
    }
}

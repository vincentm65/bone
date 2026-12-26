use std::path::{Path, PathBuf};

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Table, Value};
use serde_json::{Value as Json, json};

use super::{Host, Owned, args, drop_callback, err, fire, json as ret_json, ret, store_callback};
use crate::keymap::Context;
use crate::keys::{self, Key};

#[derive(Debug, Clone)]
pub struct Plugin {
    pub name: String,
    pub dir: PathBuf,
    pub loaded: bool,
    pub error: Option<String>,
    modules: Vec<String>,
    pub fingerprint: u64,
}

impl Plugin {
    pub fn info(&self) -> Json {
        let (core, frontends) = parts(&self.dir);
        json!({
            "name": self.name,
            "dir": self.dir.to_string_lossy(),
            "loaded": self.loaded,
            "error": self.error,
            "core": core,
            "frontends": frontends,
        })
    }
}

pub fn parts(dir: &Path) -> (bool, Vec<&'static str>) {
    let has = |f: &str| dir.join(f).is_file();
    let shared = has("ui.lua");
    let frontends = [("tui", "tui.lua"), ("gui", "gui.lua")]
        .into_iter()
        .filter(|(_, f)| shared || has(f))
        .map(|(side, _)| side)
        .collect();
    (has("core.lua"), frontends)
}

pub struct PluginStore<'a> {
    pub plugins: &'a mut Vec<Plugin>,
    pub shutdown_hooks: &'a mut Vec<(Option<String>, u64)>,
    pub carry_hooks: &'a mut Vec<super::handover::CarryHook>,
}

pub(super) fn dispatch<H: Host>(
    h: &mut H,
    lua: &Lua,
    op: &str,
    a: MultiValue,
) -> Result<mlua::Result<MultiValue>, MultiValue> {
    Ok(match op {
        "plugin_current" => {
            let Some(name) = h.owners().owner.clone() else {
                return Ok(ret(lua, Value::Nil));
            };
            let info = plugin(h, &name)
                .map(|p| p.info())
                .unwrap_or_else(|| json!({ "name": name }));
            ret_json(lua, &info)
        }
        "plugin_list" => {
            let list: Vec<Json> = h.plugin_store().plugins.iter().map(Plugin::info).collect();
            ret_json(lua, &Json::Array(list))
        }
        "plugin_load" | "plugin_unload" | "plugin_reload" => (|| {
            let name: String = args(lua, a)?;
            if h.owners().owner.as_deref() == Some(name.as_str()) && op != "plugin_load" {
                return Err(err(format!(
                    "plugin {name} cannot unload itself while it runs"
                )));
            }
            h.plugin_files_changing();
            match op {
                "plugin_load" => load_plugin_by_name(h, &name),
                "plugin_unload" => unload_plugin(h, &name),
                _ => reload_plugin(h, &name),
            }
            .map_err(err)?;
            ret(lua, ())
        })(),
        "plugin_on_shutdown" => args::<Function>(lua, a).and_then(|f| {
            let cb = store_callback(h, lua, f)?;
            let owner = h.owners().owner.clone();
            h.plugin_store().shutdown_hooks.push((owner, cb));
            ret(lua, ())
        }),
        _ => return Err(a),
    })
}

pub fn core_reload_result(
    h: &mut impl Host,
    r: Result<bone_proto::methods::ReloadResult, impl std::fmt::Display>,
) {
    match r {
        Ok(r) if r.warnings.is_empty() => h.info("core configuration reloaded".into()),
        Ok(r) => h.info(format!(
            "core configuration reloaded: {}",
            r.warnings.join("; ")
        )),
        Err(e) => h.error(format!(
            "core reload failed, kept the previous configuration: {e}"
        )),
    }
}

pub fn plugin<'a, H: Host>(h: &'a mut H, name: &str) -> Option<&'a Plugin> {
    h.plugin_store().plugins.iter().find(|p| p.name == name)
}

fn loaded_modules(lua: &Lua) -> mlua::Result<Vec<String>> {
    let loaded: Table = lua.globals().get::<Table>("package")?.get("loaded")?;
    loaded
        .pairs::<Value, Value>()
        .filter_map(|p| match p {
            Ok((Value::String(k), _)) => Some(Ok(k.to_string_lossy())),
            Ok(_) => None,
            Err(e) => Some(Err(e)),
        })
        .collect()
}

pub fn api_call<H: Host>(h: &mut H, op: &str, args: impl IntoLuaMulti) -> mlua::Result<MultiValue> {
    h.with_api(|lua| {
        let api: Function = lua.globals().get::<Table>("bone")?.get("_api")?;
        let mut all = MultiValue::new();
        all.push_back(Value::String(lua.create_string(op)?));
        all.extend(args.into_lua_multi(lua)?);
        api.call::<MultiValue>(all)
    })
}

pub fn release_callbacks<H: Host>(h: &mut H, ids: &[u64]) {
    if ids.is_empty() {
        return;
    }
    let _ = h.with_api(|lua| {
        for id in ids {
            drop_callback(lua, *id)?;
        }
        Ok(())
    });
}

fn plugin_dir<H: Host>(h: &H, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    let dir = h.config_dir()?.join("plugins").join(name);
    dir.is_dir().then_some(dir)
}

pub fn register_plugin<H: Host>(h: &mut H, name: &str, dir: &Path) {
    let plugins = &mut *h.plugin_store().plugins;
    if !plugins.iter().any(|p| p.name == name) {
        plugins.push(Plugin {
            name: name.to_owned(),
            dir: dir.to_owned(),
            loaded: false,
            error: None,
            modules: Vec::new(),
            fingerprint: 0,
        });
    }
}

pub fn load_plugin<H: Host>(h: &mut H, name: &str, dir: &Path) {
    register_plugin(h, name, dir);
    let lua_dir = dir.join("lua");
    let _ = h.with_api(|lua| {
        let package: Table = lua.globals().get("package")?;
        let path: String = package.get("path")?;
        let d = lua_dir.to_string_lossy();
        let entry = format!("{d}/?.lua;{d}/?/init.lua;");
        if lua_dir.is_absolute() && !path.contains(&entry) {
            package.set("path", format!("{entry}{path}"))?;
        }
        Ok(())
    });
    let before = h.with_api(loaded_modules).unwrap_or_default();
    let fingerprint = super::handover::fingerprint(dir);
    let prev = h.owners().owner.replace(name.to_owned());
    let mut error = None;
    for file in h.config_files().iter().map(|f| dir.join(f)) {
        if let Err(e) = h.with_api(|lua| bone_lua::run_file(lua, &file)) {
            h.lua_error(&file.display().to_string(), &e);
            error = Some(bone_lua::short_error(&e));
            break;
        }
    }
    *h.owners().owner = prev;
    let after = h.with_api(loaded_modules).unwrap_or_default();
    if error.is_none()
        && let Ok(text) = std::fs::read_to_string(dir.join("README.md"))
    {
        let _ = h.with_api(|lua| {
            let doc = lua.create_table()?;
            doc.set("name", name)?;
            doc.set("text", text)?;
            doc.set("plugin", name)?;
            lua.globals()
                .get::<Table>("bone")?
                .get::<Table>("_docs")?
                .push(doc)
        });
        h.owners()
            .owned
            .entry(name.to_owned())
            .or_default()
            .push(Owned::Doc);
    }
    let p = h
        .plugin_store()
        .plugins
        .iter_mut()
        .find(|p| p.name == name)
        .expect("plugin entry");
    p.loaded = true;
    p.error = error;
    p.fingerprint = fingerprint;
    p.modules = after.into_iter().filter(|m| !before.contains(m)).collect();
    let info = p.info();
    fire(h, "plugin/loaded", info);
    h.changed();
}

pub fn load_plugin_by_name<H: Host>(h: &mut H, name: &str) -> Result<(), String> {
    if plugin(h, name).is_some_and(|p| p.loaded) {
        return Err(format!("plugin {name} is already loaded"));
    }
    let dir =
        plugin_dir(h, name).ok_or_else(|| format!("no plugin {name} in the plugins folder"))?;
    load_plugin(h, name, &dir);
    Ok(())
}

pub fn unload_plugin<H: Host>(h: &mut H, name: &str) -> Result<(), String> {
    if !plugin(h, name).is_some_and(|p| p.loaded) {
        return Err(format!("plugin {name} is not loaded"));
    }
    run_shutdown(h, Some(name));
    for what in h.owners().owned.remove(name).unwrap_or_default() {
        remove_owned(h, name, what);
    }
    let keys: Vec<(Context, Vec<Key>)> = (h.keymap_store().owner.iter())
        .filter(|(_, o)| o.as_str() == name)
        .map(|(k, _)| k.clone())
        .collect();
    for (ctx, seq) in keys {
        let key = seq.iter().map(keys::format).collect::<Vec<_>>().join(" ");
        let opts = h.with_api(|lua| {
            let t = lua.create_table()?;
            t.set("context", ctx.name())?;
            Ok(t)
        });
        if let Ok(opts) = opts {
            let _ = api_call(h, "keymap_del", (key, opts));
        }
        h.keymap_store().owner.remove(&(ctx, seq));
    }
    let modules = (h.plugin_store().plugins.iter_mut())
        .find(|p| p.name == name)
        .map(|p| std::mem::take(&mut p.modules))
        .unwrap_or_default();
    let _ = h.with_api(|lua| {
        let loaded: Table = lua.globals().get::<Table>("package")?.get("loaded")?;
        for m in &modules {
            loaded.set(m.as_str(), Value::Nil)?;
        }
        Ok(())
    });
    (h.plugin_store().carry_hooks).retain(|(o, _, _)| o.as_deref() != Some(name));
    let gone: Vec<u64> = (h.owners().callback_owner.iter())
        .filter(|(_, o)| o.as_str() == name)
        .map(|(cb, _)| *cb)
        .collect();
    release_callbacks(h, &gone);
    h.owners().callback_owner.retain(|_, o| o != name);
    let p = (h.plugin_store().plugins.iter_mut())
        .find(|p| p.name == name)
        .expect("loaded plugin");
    p.loaded = false;
    let info = p.info();
    fire(h, "plugin/unloaded", info);
    h.changed();
    Ok(())
}

pub fn reload_plugin<H: Host>(h: &mut H, name: &str) -> Result<(), String> {
    unload_plugin(h, name)?;
    load_plugin_by_name(h, name)
}

fn remove_owned<H: Host>(h: &mut H, plugin: &str, what: Owned) {
    let r = match what {
        Owned::Command(name, cb) => {
            if h.user_commands().get(&name).map(|c| c.callback) == Some(cb) {
                api_call(h, "command_del", name).map(drop)
            } else {
                Ok(())
            }
        }
        Owned::Autocmd(id) => api_call(h, "off", id).map(drop),
        Owned::Panel(id, seq) => {
            let ours =
                super::panels::panel(h.panel_store().panels, &id).is_some_and(|p| p.seq == seq);
            if ours {
                api_call(h, "panel_close", id).map(drop)
            } else {
                Ok(())
            }
        }
        Owned::Popup(id) => api_call(h, "popup_close", id).map(drop),
        Owned::Job(id) => {
            let cbs = h.cancel_job(id);
            release_callbacks(h, &cbs);
            Ok(())
        }
        Owned::Option(name) => {
            let ours = (h.option_store().dynamic.get(&name))
                .is_some_and(|o| o.owner.as_deref() == Some(plugin));
            if ours {
                api_call(h, "opt_del", name).map(drop)
            } else {
                Ok(())
            }
        }
        Owned::Doc => h.with_api(|lua| {
            let docs: Table = lua.globals().get::<Table>("bone")?.get("_docs")?;
            for i in (1..=docs.raw_len()).rev() {
                let owner: Option<String> = docs.get::<Table>(i)?.get("plugin")?;
                if owner.as_deref() == Some(plugin) {
                    docs.raw_remove(i)?;
                }
            }
            Ok(())
        }),
        Owned::Raw(id) => api_call(h, "keymap_raw_del", id).map(drop),
        Owned::Context(ctx) => {
            if h.keymap_store().keymaps.has_context(&ctx) {
                api_call(h, "keymap_context_del", ctx.name().to_owned()).map(drop)
            } else {
                Ok(())
            }
        }
    };
    if let Err(e) = r {
        h.lua_error("unloading a plugin", &e);
    }
}

pub fn run_shutdown<H: Host>(h: &mut H, owner: Option<&str>) {
    let mut hooks: Vec<(Option<String>, u64)> = Vec::new();
    h.plugin_store().shutdown_hooks.retain(|(o, cb)| {
        let run = owner.is_none() || o.as_deref() == owner;
        if run {
            hooks.push((o.clone(), *cb));
        }
        !run
    });
    if owner.is_none() {
        let order: Vec<String> = (h.plugin_store().plugins.iter())
            .map(|p| p.name.clone())
            .collect();
        hooks.sort_by_key(|(o, _)| match o {
            None => usize::MAX,
            Some(o) => order.len() - order.iter().position(|n| n == o).unwrap_or(0),
        });
    }
    for (_, cb) in &hooks {
        h.call_callback(*cb, "shutdown", |_| Ok(Value::Nil));
    }
    let ids: Vec<u64> = hooks.iter().map(|h| h.1).collect();
    release_callbacks(h, &ids);
    save_plugin_states(h, owner);
}

pub fn save_plugin_states<H: Host>(h: &mut H, owner: Option<&str>) {
    let owner = owner.map(str::to_owned);
    let r = h.with_api(|lua| {
        let bone: Table = lua.globals().get("bone")?;
        match bone.get::<Option<Function>>("_save_states")? {
            Some(f) => f.call::<()>(owner),
            None => Ok(()),
        }
    });
    if let Err(e) = r {
        h.lua_error("saving plugin state", &e);
    }
}

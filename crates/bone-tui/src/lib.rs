mod app;
mod chat;
mod clipboard;
mod headless;
mod keys;
mod layout;
mod lua;
mod panel;
mod plugins;
mod render;
mod selection;

mod stats;
mod terminal;
mod theme;
mod ui;

use bone_ui::{composer, editor, keymap, options, text};

#[cfg(test)]
mod tests;

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bone_proto::Connection;
use bone_proto::client::{Client, EventStream as ServerEvents};
use bone_proto::methods::{Empty, SettingsGet};
use crossterm::event::{
    Event, EventStream, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio::time::sleep_until;

use crate::app::App;
#[doc(hidden)]
pub use crate::clipboard::run_clipboard_helper;
pub use crate::headless::Headless;

const FRAME: Duration = Duration::from_millis(16);
const LUA_RELOAD_POLL: Duration = Duration::from_millis(250);

pub struct RunOptions {
    pub clipboard_executable: Option<PathBuf>,
    pub cwd: String,
    pub config_dir: Option<PathBuf>,
    pub resume: Option<Option<String>>,
    pub reload_core: bool,
    pub reconnect: Option<PathBuf>,
}

type Connected = (
    App,
    ServerEvents,
    mpsc::UnboundedReceiver<app::AppEvent>,
    Option<Option<String>>,
);

async fn connect(conn: Connection, name: &str, opts: RunOptions) -> io::Result<Connected> {
    let (client, events) = Client::new(conn);
    client
        .initialize(name)
        .await
        .map_err(|e| io::Error::other(format!("cannot connect to the bone server: {e}")))?;
    let (tx, rx) = mpsc::unbounded_channel();
    let settings = client
        .request::<SettingsGet>(Empty {})
        .await
        .unwrap_or_default();
    let mut app = App::new(Arc::new(client), tx, opts.cwd, opts.config_dir);
    app.reload_core = opts.reload_core;
    app.clipboard_executable = opts.clipboard_executable;
    app.settings = settings;
    app.load_user_config();
    Ok((app, events, rx, opts.resume))
}

pub async fn run(conn: Connection, opts: RunOptions) -> io::Result<Option<String>> {
    let reconnect_to = opts.reconnect.clone();
    let (mut app, mut server_events, mut rx, resume) = connect(conn, "bone-tui", opts).await?;
    let mut retry = None;
    app.exec_lua(r#"require("bone.update").check()"#);
    let mut lua_poll = tokio::time::interval(LUA_RELOAD_POLL);
    lua_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut watching = true;
    let mut lua_pending = None;
    let mut lua_state = lua_snapshot(app.config_dir.as_deref());
    if let Some(id) = resume {
        app.resume(id);
    }

    let mut term = terminal::enter()?;
    let mut mouse = app.options.mouse;
    terminal::set_mouse(mouse)?;
    crossterm::execute!(
        std::io::stdout(),
        crossterm::cursor::SetCursorStyle::SteadyBar
    )?;
    let mut input = EventStream::new();
    let mut last_draw = Instant::now() - FRAME;

    while app.quit.is_none() {
        if apply_reload(&mut app) {
            lua_pending = None;
            lua_state = lua_snapshot(app.config_dir.as_deref());
        }
        let draw_at = if app.dirty {
            Some((last_draw + FRAME).max(Instant::now()))
        } else if app.animating() {
            Some(last_draw + Duration::from_millis(app.spinner.interval_ms.max(16)))
        } else {
            None
        };
        let expiry = app
            .chat_expiry
            .into_iter()
            .chain(app.ui_expiry)
            .min()
            .map(|e| e.max(last_draw + FRAME));
        let draw_at = match (draw_at, expiry) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let timeout_at = app.key_sequence_deadline();
        tokio::select! {
            biased;
            ev = rx.recv() => {
                if let Some(ev) = ev {
                    stats::event(|| app.apply(ev));
                }
            }
            ev = input.next() => match ev {
                Some(Ok(ev)) => stats::event(|| handle_input(&mut app, ev)),
                Some(Err(e)) => return Err(e),
                None => break,
            },
            ev = server_events.recv(), if retry.is_none() => match ev {
                Some(ev) => stats::event(|| app.handle_server(ev)),
                None => match &reconnect_to {
                    Some(path) => {
                        app.server_lost();
                        retry = Some(Box::pin(bone_proto::client::reconnect(path.clone(), "bone-tui")));
                    }
                    None => app.server_closed(),
                },
            },
            r = async { retry.as_mut().unwrap().await }, if retry.is_some() => {
                retry = None;
                server_events = r.events;
                app.reconnected(r.client, r.settings, r.asks);
            }
            _ = sleep_until(timeout_at.unwrap_or_else(Instant::now).into()), if timeout_at.is_some() => {
                app.expire_key_sequence();
            }
            _ = sleep_until(draw_at.unwrap_or_else(Instant::now).into()), if draw_at.is_some() => {
                stats::begin();
                term.draw_frame(|f| render::draw(f, &mut app))?;
                stats::finish();
                app.dirty = std::mem::take(&mut app.redraw);
                if let Some(title) = app.ui_title()
                    && app.title.as_ref() != Some(&title)
                {
                    crossterm::execute!(std::io::stdout(), crossterm::terminal::SetTitle(&title))?;
                    app.title = Some(title);
                }
                if let Some(seq) = app.clipboard.take().and_then(|t| selection::copy(&t)) {
                    crossterm::execute!(std::io::stdout(), crossterm::style::Print(seq))?;
                }
                if app.options.mouse != mouse {
                    mouse = app.options.mouse;
                    terminal::set_mouse(mouse)?;
                }
                last_draw = Instant::now();
            }
            _ = lua_poll.tick(), if app.config_dir.is_some() => {
                if !app.options.autoreload {
                    watching = false;
                    continue;
                }
                if !watching {
                    watching = true;
                    lua_pending = None;
                    lua_state = lua_snapshot(app.config_dir.as_deref());
                    continue;
                }
                if std::mem::take(&mut app.rewatch) {
                    lua_pending = None;
                    lua_state = lua_snapshot(app.config_dir.as_deref());
                    continue;
                }
                let next = lua_snapshot(app.config_dir.as_deref());
                let Some(changed) = settle(&mut lua_state, &mut lua_pending, next) else {
                    continue;
                };
                if changed.core && app.reload_core {
                    app.reload_core_config();
                }
                if changed.tui {
                    app.reload_user_config();
                }
            }
        }
    }
    app.shutdown();
    drop(term);
    Ok(app.quit.flatten())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LuaSources {
    tui: u64,
    core: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Changed {
    tui: bool,
    core: bool,
}

fn settle(
    state: &mut LuaSources,
    pending: &mut Option<LuaSources>,
    next: LuaSources,
) -> Option<Changed> {
    if next == *state {
        *pending = None;
        return None;
    }
    if *pending != Some(next) {
        *pending = Some(next);
        return None;
    }
    let changed = Changed {
        tui: next.tui != state.tui,
        core: next.core != state.core,
    };
    *state = next;
    *pending = None;
    Some(changed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watched {
    Tui,
    Core,
    Both,
    Gui,
}

fn side_of(rel: &Path) -> Watched {
    let parts: Vec<&str> = rel.iter().filter_map(|p| p.to_str()).collect();
    let parts = match parts.as_slice() {
        ["plugins", _, rest @ ..] => rest,
        all => all,
    };
    match parts {
        ["ui.lua"]
        | ["tui.lua"]
        | ["ui", ..]
        | ["tui", ..]
        | ["colors", ..]
        | ["library"]
        | ["libraries", ..] => Watched::Tui,
        ["gui.lua"] | ["gui", ..] => Watched::Gui,
        ["core.lua"] | ["core", ..] => Watched::Core,
        _ => Watched::Both,
    }
}

fn lua_snapshot(dir: Option<&Path>) -> LuaSources {
    let Some(dir) = dir else {
        return LuaSources { tui: 0, core: 0 };
    };
    let mut files = Vec::new();
    for name in ["ui.lua", "tui.lua", "core.lua", "library"] {
        let path = dir.join(name);
        if path.is_file() {
            files.push(path);
        }
    }
    for sub in ["lua", "colors"] {
        bone_lua::collect_lua_files(&dir.join(sub), &mut files);
    }
    if let Some(name) = bone_lua::tui_library(dir) {
        bone_lua::collect_lua_files(&dir.join("libraries").join(name), &mut files);
    }
    for plugin in bone_lua::plugins(dir) {
        bone_lua::collect_lua_files(&plugin, &mut files);
    }
    files.sort();
    let mut tui = DefaultHasher::new();
    let mut core = DefaultHasher::new();
    for path in &files {
        let side = side_of(path.strip_prefix(dir).unwrap_or(path));
        if matches!(side, Watched::Tui | Watched::Both) {
            hash_file(path, &mut tui);
        }
        if matches!(side, Watched::Core | Watched::Both) {
            hash_file(path, &mut core);
        }
    }
    LuaSources {
        tui: tui.finish(),
        core: core.finish(),
    }
}

fn hash_file(path: &Path, h: &mut DefaultHasher) {
    path.hash(h);
    if let Ok(meta) = fs::metadata(path) {
        meta.len().hash(h);
        meta.modified().ok().hash(h);
    }
}

fn button_name(b: MouseButton) -> &'static str {
    match b {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
    }
}

fn apply_reload(app: &mut App) -> bool {
    if !std::mem::take(&mut app.reload_requested) {
        return false;
    }
    let prev = app.library_prev.take();
    if !app.reload_user_config()
        && let (Some(prev), Some(dir)) = (prev, app.config_dir.clone())
    {
        let _ = bone_lua::set_tui_library(&dir, &prev);
    }
    true
}

fn handle_input(app: &mut App, ev: Event) {
    let mut events = vec![ev];
    if cfg!(windows)
        && matches!(&events[0], Event::Key(k) if k.code == KeyCode::Enter && k.kind == KeyEventKind::Press)
    {
        while let Ok(true) = crossterm::event::poll(Duration::ZERO) {
            let Ok(ev) = crossterm::event::read() else {
                break;
            };
            events.push(ev);
        }
    }
    if let Some(text) = paste_text(&events) {
        app.paste(&text);
        events.retain(|ev| !matches!(ev, Event::Key(_)));
    }
    for ev in events {
        handle_terminal(app, ev);
    }
}

fn paste_text(events: &[Event]) -> Option<String> {
    let mut text = String::new();
    let mut presses = 0;
    for ev in events {
        let Event::Key(k) = ev else {
            continue;
        };
        if k.kind == KeyEventKind::Release {
            continue;
        }
        if k.modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && k.modifiers.difference(KeyModifiers::SHIFT)
                != KeyModifiers::CONTROL | KeyModifiers::ALT
        {
            return None;
        }
        presses += 1;
        match k.code {
            KeyCode::Char(c) => text.push(c),
            KeyCode::Enter => text.push('\r'),
            KeyCode::Tab => text.push('\t'),
            _ => return None,
        }
    }
    (text.contains('\r') && presses > 1).then_some(text)
}

fn handle_terminal(app: &mut App, ev: Event) {
    match ev {
        Event::Key(k) if k.kind != KeyEventKind::Release => app.handle_key(keys::from_event(k)),
        Event::Paste(text) => app.paste(&text),
        Event::Mouse(m) => {
            let at = (m.column, m.row);
            let code = match m.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    let up = m.kind == MouseEventKind::ScrollUp;
                    if app.mouse("wheel", if up { "up" } else { "down" }, at)
                        || app.panel_wheel(at, up)
                        || app.chat_wheel(at, up)
                    {
                        return;
                    }
                    if up {
                        keys::KeyCode::WheelUp
                    } else {
                        keys::KeyCode::WheelDown
                    }
                }
                MouseEventKind::Down(b) => {
                    app.mouse("down", button_name(b), at);
                    return;
                }
                MouseEventKind::Drag(b) => {
                    app.mouse("drag", button_name(b), at);
                    return;
                }
                MouseEventKind::Up(b) => {
                    app.mouse("up", button_name(b), at);
                    return;
                }
                MouseEventKind::Moved => {
                    app.mouse("move", "", at);
                    return;
                }
                _ => return,
            };
            app.handle_key(keys::Key::new(code, keys::mods(m.modifiers)));
        }
        Event::Resize(width, height) => app.resize(width, height),
        _ => {}
    }
}

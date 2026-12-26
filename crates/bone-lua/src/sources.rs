use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;

use crate::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watched {
    Ui,
    Tui,
    Core,
    Both,
    Gui,
}

pub fn side_of(rel: &Path) -> Watched {
    let parts: Vec<&str> = rel.iter().filter_map(|p| p.to_str()).collect();
    let parts = match parts.as_slice() {
        ["plugins", _, rest @ ..] => rest,
        all => all,
    };
    match parts {
        ["tui.lua"] | ["tui", ..] => Watched::Tui,
        ["ui.lua"] | ["ui", ..] | ["colors", ..] | ["library"] | ["libraries", ..] => Watched::Ui,
        ["gui.lua"] | ["gui-library"] | ["gui", ..] => Watched::Gui,
        ["core.lua"] | ["core", ..] => Watched::Core,
        _ => Watched::Both,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub ui: u64,
    pub core: u64,
}

pub fn snapshot(dir: &Path, side: Side) -> Snapshot {
    let mut files = Vec::new();
    let names: &[&str] = match side {
        Side::Tui => &["ui.lua", "tui.lua", "core.lua", "library"],
        Side::Gui => &["ui.lua", "gui.lua", "core.lua", "library", "gui-library"],
        Side::Core => &["core.lua"],
    };
    for name in names {
        let path = dir.join(name);
        if path.is_file() {
            files.push(path);
        }
    }
    crate::collect_lua_files(&dir.join("lua"), &mut files);
    if side != Side::Core {
        crate::collect_lua_files(&dir.join("colors"), &mut files);
        if let Some(name) = crate::library(dir, side) {
            crate::collect_lua_files(&dir.join("libraries").join(name), &mut files);
        }
    }
    for plugin in crate::plugins(dir) {
        crate::collect_lua_files(&plugin, &mut files);
    }
    files.sort();
    let mut ui = DefaultHasher::new();
    let mut core = DefaultHasher::new();
    for path in &files {
        let watched = side_of(path.strip_prefix(dir).unwrap_or(path));
        if side != Side::Core && matches!(watched, Watched::Both | Watched::Ui)
            || side == Side::Tui && watched == Watched::Tui
            || side == Side::Gui && watched == Watched::Gui
        {
            hash_file(path, &mut ui);
        }
        if matches!(watched, Watched::Core | Watched::Both) {
            hash_file(path, &mut core);
        }
    }
    Snapshot {
        ui: ui.finish(),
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

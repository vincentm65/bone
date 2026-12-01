use std::path::Path;

use crate::{Changed, LuaSources, Watched, lua_snapshot, settle, side_of};

#[test]
fn files_belong_to_the_side_that_loads_them() {
    let side = |p: &str| side_of(Path::new(p));
    assert_eq!(side("tui.lua"), Watched::Tui);
    assert_eq!(side("colors/black.lua"), Watched::Tui);
    assert_eq!(side("libraries/mine/tui/defaults.lua"), Watched::Tui);
    assert_eq!(side("plugins/git/tui.lua"), Watched::Tui);
    assert_eq!(side("plugins/git/colors/x.lua"), Watched::Tui);
    assert_eq!(side("core.lua"), Watched::Core);
    assert_eq!(side("plugins/git/core.lua"), Watched::Core);
    assert_eq!(side("lua/mine.lua"), Watched::Both);
    assert_eq!(side("lua/tui/x.lua"), Watched::Both);
    assert_eq!(side("plugins/git/lua/git.lua"), Watched::Both);
}

#[test]
fn the_snapshot_changes_only_for_the_side_that_loads_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let write = |rel: &str, text: &str| {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("tui.lua", "");
    write("core.lua", "");
    let base = lua_snapshot(Some(d), None);

    write("plugins/p/core.lua", "-- core");
    let after_core = lua_snapshot(Some(d), None);
    assert_ne!(after_core.core, base.core);
    assert_eq!(after_core.tui, base.tui);

    write("plugins/p/tui.lua", "-- tui");
    let after_tui = lua_snapshot(Some(d), None);
    assert_ne!(after_tui.tui, after_core.tui);
    assert_eq!(after_tui.core, after_core.core);

    write("lua/shared.lua", "-- both");
    let after_both = lua_snapshot(Some(d), None);
    assert_ne!(after_both.tui, after_tui.tui);
    assert_ne!(after_both.core, after_tui.core);

    write("plugins/p/.git/hooks/x.lua", "");
    assert_eq!(lua_snapshot(Some(d), None), after_both);

    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("tui.lua"), "").unwrap();
    let with_project = lua_snapshot(Some(d), Some(project.path()));
    assert_ne!(with_project.tui, after_both.tui);
    assert_eq!(with_project.core, after_both.core);
}

#[test]
fn a_change_reloads_only_once_it_has_settled() {
    let at = |tui, core| LuaSources { tui, core };
    let mut state = at(1, 1);
    let mut pending = None;
    assert_eq!(settle(&mut state, &mut pending, at(1, 1)), None);
    assert_eq!(settle(&mut state, &mut pending, at(2, 1)), None);
    assert_eq!(settle(&mut state, &mut pending, at(3, 1)), None);
    assert_eq!(
        settle(&mut state, &mut pending, at(3, 1)),
        Some(Changed {
            tui: true,
            core: false
        })
    );
    assert_eq!(state, at(3, 1));
    assert_eq!(settle(&mut state, &mut pending, at(3, 2)), None);
    assert_eq!(settle(&mut state, &mut pending, at(3, 1)), None);
    assert_eq!(pending, None);
}

use std::path::Path;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{Changed, LuaSources, lua_snapshot, paste_text, settle};
use bone_lua::sources::{Watched, side_of};

#[test]
fn files_belong_to_the_side_that_loads_them() {
    let side = |p: &str| side_of(Path::new(p));
    assert_eq!(side("tui.lua"), Watched::Tui);
    assert_eq!(side("colors/black.lua"), Watched::Ui);
    assert_eq!(side("libraries/mine/tui/defaults.lua"), Watched::Ui);
    assert_eq!(side("plugins/git/tui.lua"), Watched::Tui);
    assert_eq!(side("plugins/git/colors/x.lua"), Watched::Ui);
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
    let base = lua_snapshot(Some(d));

    write("plugins/p/core.lua", "-- core");
    let after_core = lua_snapshot(Some(d));
    assert_ne!(after_core.core, base.core);
    assert_eq!(after_core.tui, base.tui);

    write("plugins/p/tui.lua", "-- tui");
    let after_tui = lua_snapshot(Some(d));
    assert_ne!(after_tui.tui, after_core.tui);
    assert_eq!(after_tui.core, after_core.core);

    write("lua/shared.lua", "-- both");
    let after_both = lua_snapshot(Some(d));
    assert_ne!(after_both.tui, after_tui.tui);
    assert_ne!(after_both.core, after_tui.core);

    write("plugins/p/.git/hooks/x.lua", "");
    assert_eq!(lua_snapshot(Some(d)), after_both);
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

#[test]
fn paste_text_turns_a_burst_with_enter_into_pasted_lines() {
    use KeyCode::{Char, Enter, Esc};
    let press = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let release = |code| {
        Event::Key(KeyEvent::new_with_kind(
            code,
            KeyModifiers::NONE,
            KeyEventKind::Release,
        ))
    };
    let cases: Vec<(Vec<Event>, Option<&str>)> = vec![
        (vec![press(Char('a'))], None),
        (vec![press(Enter), release(Enter)], None),
        (vec![press(Enter), press(Esc)], None),
        (
            vec![press(Enter), Event::FocusGained, press(Char('b'))],
            Some("\rb"),
        ),
        (
            vec![
                press(Char('a')),
                press(Enter),
                release(Enter),
                press(Char('b')),
            ],
            Some("a\rb"),
        ),
        (vec![press(Enter), press(Char('x'))], Some("\rx")),
        (
            vec![
                press(Enter),
                Event::Key(KeyEvent::new(Char('c'), KeyModifiers::CONTROL)),
            ],
            None,
        ),
        (
            vec![
                press(Enter),
                Event::Key(KeyEvent::new(Char('x'), KeyModifiers::ALT)),
            ],
            None,
        ),
        (
            vec![
                press(Enter),
                Event::Key(KeyEvent::new(
                    Char('@'),
                    KeyModifiers::CONTROL | KeyModifiers::ALT,
                )),
            ],
            Some("\r@"),
        ),
        (
            vec![
                press(Enter),
                Event::Key(KeyEvent::new(
                    Char('Ł'),
                    KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT,
                )),
            ],
            Some("\rŁ"),
        ),
    ];
    for (events, want) in cases {
        assert_eq!(paste_text(&events).as_deref(), want, "{events:?}");
    }
}

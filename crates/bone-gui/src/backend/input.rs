use std::path::PathBuf;

use super::geom::{Pos, Rect, Vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        ctrl: false,
        alt: false,
        shift: false,
        logo: false,
    };
    pub const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    pub const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    pub const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    pub const COMMAND: Modifiers = Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Modifiers::NONE
    };

    pub fn command(&self) -> bool {
        if cfg!(target_os = "macos") {
            self.logo
        } else {
            self.ctrl
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    Escape,
    Tab,
    Backspace,
    Enter,
    Space,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    Char(char),
}

#[allow(non_upper_case_globals)]
impl Key {
    pub const G: Key = Key::Char('g');
    pub const K: Key = Key::Char('k');
    pub const O: Key = Key::Char('o');
    pub const W: Key = Key::Char('w');
    pub const Num5: Key = Key::Char('5');
    pub const CloseBracket: Key = Key::Char(']');
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Primary,
    Secondary,
    Middle,
    Back,
    Forward,
}

impl Button {
    pub fn name(self) -> &'static str {
        match self {
            Button::Primary => "left",
            Button::Secondary => "right",
            Button::Middle => "middle",
            Button::Back => "back",
            Button::Forward => "forward",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelUnit {
    Point,
    Line,
    Page,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Key {
        key: Key,
        pressed: bool,
        repeat: bool,
        mods: Modifiers,
    },
    Text(String),
    Preedit(String),
    Paste(String),
    PointerMoved(Pos),
    PointerButton {
        pos: Pos,
        button: Button,
        pressed: bool,
        mods: Modifiers,
    },
    PointerGone,
    Wheel {
        delta: Vec2,
        unit: WheelUnit,
        mods: Modifiers,
    },
    DroppedFile(PathBuf),
}

#[derive(Clone, Debug)]
pub struct FrameInput {
    pub events: Vec<Event>,
    pub screen: Rect,
    pub focused: bool,
    pub fullscreen: bool,
    pub maximized: bool,
    pub mods: Modifiers,
    pub time: std::time::Instant,
}

impl FrameInput {
    pub fn new(screen: Rect) -> Self {
        FrameInput {
            events: Vec::new(),
            screen,
            focused: true,
            fullscreen: false,
            maximized: false,
            mods: Modifiers::NONE,
            time: std::time::Instant::now(),
        }
    }
}

pub fn bone_key(key: Key, m: Modifiers) -> bone_ui::keys::Key {
    use bone_ui::keys::{KeyCode, KeyModifiers};
    let code = match key {
        Key::ArrowDown => KeyCode::Down,
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::ArrowUp => KeyCode::Up,
        Key::Escape => KeyCode::Esc,
        Key::Tab => KeyCode::Tab,
        Key::Backspace => KeyCode::Backspace,
        Key::Enter => KeyCode::Enter,
        Key::Space => KeyCode::Char(' '),
        Key::Insert => KeyCode::Insert,
        Key::Delete => KeyCode::Delete,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::F(n) => KeyCode::F(n),
        Key::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
    };
    let mut mods = KeyModifiers::NONE;
    for (on, flag) in [
        (m.ctrl, KeyModifiers::CONTROL),
        (m.alt, KeyModifiers::ALT),
        (m.shift, KeyModifiers::SHIFT),
        (m.logo, KeyModifiers::SUPER),
    ] {
        if on {
            mods |= flag;
        }
    }
    bone_ui::keys::Key::new(code, mods)
}

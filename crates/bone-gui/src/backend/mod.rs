pub mod draw;
pub mod geom;
pub mod gpui;
pub mod input;
pub mod interact;
pub mod text;

use std::time::Duration;

pub use draw::{DrawList, Picture, Shape};
pub use geom::{Pos, Rect, Vec2, pos, vec2};
pub use input::{Button, Event, FrameInput, Key, Modifiers};
pub use text::{Family, FontSet, FontsApplied, RunStyle, Shaped, Shaper};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Default,
    None,
    PointingHand,
    Text,
    VerticalText,
    Grab,
    Grabbing,
    Move,
    AllScroll,
    NotAllowed,
    NoDrop,
    Wait,
    Progress,
    Crosshair,
    Cell,
    Help,
    Copy,
    Alias,
    ZoomIn,
    ZoomOut,
    ResizeHorizontal,
    ResizeVertical,
    ResizeNeSw,
    ResizeNwSe,
    ResizeColumn,
    ResizeRow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowCmd {
    Size(Vec2),
    Fullscreen(bool),
    Maximized(bool),
    Minimized(bool),
    TitlebarDoubleClick,
}

#[derive(Debug, Default)]
pub struct FrameOutput {
    pub draw: DrawList,
    pub cursor: Cursor,
    pub repaint_after: Option<Duration>,
    pub copy: Option<String>,
    pub ime: Option<Rect>,
    pub title: Option<String>,
    pub close: bool,
    pub window: Vec<WindowCmd>,
    pub controls: Vec<(crate::node::WindowControl, Rect)>,
}

impl FrameOutput {
    pub fn repaint_after(&mut self, after: Duration) {
        self.repaint_after = Some(self.repaint_after.map_or(after, |d| d.min(after)));
    }

    pub fn repaint(&mut self) {
        self.repaint_after(Duration::ZERO);
    }
}

pub trait Backend {
    fn shaper(&self) -> &dyn Shaper;
    fn set_fonts(&mut self, fonts: &FontSet) -> FontsApplied;
}

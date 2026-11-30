use ratatui::layout::Rect;

pub use bone_ui::layout::{BufferId, Window, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub area: Rect,
}

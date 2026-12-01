use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::geom::{Pos, Rect, Vec2};
use super::text::Shaped;
use crate::node::{Corners, Gradient, Rgba};

pub struct Picture {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Picture {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            rgba,
        }
    }

    pub fn size(&self) -> Vec2 {
        Vec2 {
            x: self.width as f32,
            y: self.height as f32,
        }
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {}x{})", self.id, self.width, self.height)
    }
}

#[derive(Clone, Debug)]
pub enum Shape {
    Rect {
        rect: Rect,
        corners: Corners,
        fill: Rgba,
    },
    Stroke {
        rect: Rect,
        corners: Corners,
        width: f32,
        color: Rgba,
        outside: bool,
    },
    Shadow {
        rect: Rect,
        corners: Corners,
        offset: Vec2,
        blur: f32,
        spread: f32,
        color: Rgba,
    },
    Gradient {
        rect: Rect,
        corners: Corners,
        gradient: Gradient,
    },
    Text {
        at: Pos,
        text: Arc<Shaped>,
        color: Option<Rgba>,
    },
    Image {
        rect: Rect,
        uv: Rect,
        corners: Corners,
        picture: Arc<Picture>,
    },
    Circle {
        center: Pos,
        radius: f32,
        fill: Option<Rgba>,
        stroke: Option<(f32, Rgba)>,
    },
    Path {
        points: Vec<Pos>,
        closed: bool,
        stroke: Option<(f32, Rgba)>,
        fill: Option<Rgba>,
    },
}

impl Shape {
    pub fn translate(self, by: Vec2) -> Shape {
        match self {
            Shape::Rect {
                rect,
                corners,
                fill,
            } => Shape::Rect {
                rect: rect.translate(by),
                corners,
                fill,
            },
            Shape::Stroke {
                rect,
                corners,
                width,
                color,
                outside,
            } => Shape::Stroke {
                rect: rect.translate(by),
                corners,
                width,
                color,
                outside,
            },
            Shape::Shadow {
                rect,
                corners,
                offset,
                blur,
                spread,
                color,
            } => Shape::Shadow {
                rect: rect.translate(by),
                corners,
                offset,
                blur,
                spread,
                color,
            },
            Shape::Gradient {
                rect,
                corners,
                gradient,
            } => Shape::Gradient {
                rect: rect.translate(by),
                corners,
                gradient,
            },
            Shape::Text { at, text, color } => Shape::Text {
                at: at + by,
                text,
                color,
            },
            Shape::Image {
                rect,
                uv,
                corners,
                picture,
            } => Shape::Image {
                rect: rect.translate(by),
                uv,
                corners,
                picture,
            },
            Shape::Circle {
                center,
                radius,
                fill,
                stroke,
            } => Shape::Circle {
                center: center + by,
                radius,
                fill,
                stroke,
            },
            Shape::Path {
                points,
                closed,
                stroke,
                fill,
            } => Shape::Path {
                points: points.into_iter().map(|p| p + by).collect(),
                closed,
                stroke,
                fill,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub shape: Shape,
    pub clip: Rect,
    pub opacity: f32,
}

#[derive(Default, Debug)]
pub struct DrawList {
    pub items: Vec<Item>,
}

impl DrawList {
    pub fn push(&mut self, shape: Shape, clip: Rect, opacity: f32) {
        if opacity <= 0.0 || !clip.is_positive() {
            return;
        }
        self.items.push(Item {
            shape,
            clip,
            opacity,
        });
    }
}

pub fn faded(c: Rgba, opacity: f32) -> Rgba {
    if opacity >= 1.0 {
        return c;
    }
    Rgba(c.0, c.1, c.2, (f32::from(c.3) * opacity).round() as u8)
}

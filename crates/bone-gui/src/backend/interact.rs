use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::geom::{Pos, Rect, Vec2};
use super::input::{Button, Event, FrameInput, Modifiers};

const DRAG_DISTANCE: f32 = 6.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(300);
const MAX_CLICK: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Hover,
    Click,
    Drag,
}

impl Sense {
    fn clicks(self) -> bool {
        self != Sense::Hover
    }
}

#[derive(Clone, Debug)]
struct Hit {
    key: String,
    rect: Rect,
    sense: Sense,
}

#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub button: Button,
}

#[derive(Clone, Debug, Default)]
pub struct Response {
    pub hovered: bool,
    pub contains_pointer: bool,
    pub pressed_on: bool,
    pub clicked: bool,
    pub double_clicked: bool,
    pub secondary_clicked: bool,
    pub middle_clicked: bool,
    pub press_started: bool,
    pub dragged: bool,
    pub drag_released: bool,
    pub pointer: Option<Pos>,
}

#[derive(Default)]
pub struct Pointer {
    pub pos: Option<Pos>,
    pub delta: Vec2,
    pub mods: Modifiers,
    down: HashMap<Button, (Pos, Instant)>,
    captured: HashMap<Button, String>,
    pub pressed: Vec<Press>,
    pub released: Vec<Press>,
    clicks: Vec<(Button, String, Pos)>,
    double: Option<String>,
    last_click: Option<(Instant, Pos, String)>,
    dragging: bool,
    drag_ended: bool,
    prev: Vec<Hit>,
    hits: Vec<Hit>,
    top: Option<String>,
}

impl Pointer {
    pub fn begin(&mut self, input: &FrameInput) {
        self.prev = std::mem::take(&mut self.hits);
        self.pressed.clear();
        self.released.clear();
        self.clicks.clear();
        self.double = None;
        self.drag_ended = false;
        self.delta = Vec2::ZERO;
        self.mods = input.mods;
        self.captured.retain(|b, _| self.down.contains_key(b));
        for ev in &input.events {
            match ev {
                Event::PointerMoved(p) => {
                    if let Some(old) = self.pos {
                        self.delta = self.delta + (*p - old);
                    }
                    self.pos = Some(*p);
                    if let Some((origin, _)) = self.down.get(&Button::Primary)
                        && origin.distance(*p) > DRAG_DISTANCE
                    {
                        self.dragging = true;
                    }
                }
                Event::PointerGone => self.pos = None,
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    mods,
                } => {
                    self.pos = Some(*pos);
                    self.mods = *mods;
                    let press = Press { button: *button };
                    if *pressed {
                        self.down.insert(*button, (*pos, input.time));
                        if *button == Button::Primary {
                            self.dragging = false;
                        }
                        if let Some(top) = self.top_at(*pos, true) {
                            self.captured.insert(*button, top);
                        } else {
                            self.captured.remove(button);
                        }
                        self.pressed.push(press);
                    } else {
                        let held = self.down.remove(button);
                        self.released.push(press);
                        if *button == Button::Primary && self.dragging {
                            self.drag_ended = true;
                        }
                        let quick = held.is_some_and(|(_, at)| input.time.duration_since(at) < MAX_CLICK);
                        let still = !(*button == Button::Primary && self.dragging);
                        if let (true, true, Some(key)) =
                            (quick, still, self.captured.get(button).cloned())
                            && self.top_at(*pos, true).as_deref() == Some(key.as_str())
                        {
                            if *button == Button::Primary {
                                if let Some((at, p, k)) = &self.last_click
                                    && *k == key
                                    && input.time.duration_since(*at) < DOUBLE_CLICK
                                    && p.distance(*pos) < DRAG_DISTANCE
                                {
                                    self.double = Some(key.clone());
                                    self.last_click = None;
                                } else {
                                    self.last_click = Some((input.time, *pos, key.clone()));
                                }
                            }
                            self.clicks.push((*button, key, *pos));
                        }
                    }
                }
                _ => {}
            }
        }
        self.top = self.pos.and_then(|p| self.top_at(p, false));
    }

    fn top_at(&self, p: Pos, clicks: bool) -> Option<String> {
        (self.prev.iter().rev())
            .find(|h| h.rect.contains(p) && (!clicks || h.sense.clicks()))
            .map(|h| h.key.clone())
    }

    pub fn is_down(&self, button: Button) -> bool {
        self.down.contains_key(&button)
    }

    pub fn primary_pressed(&self) -> bool {
        self.pressed.iter().any(|p| p.button == Button::Primary)
    }

    pub fn primary_released(&self) -> bool {
        self.released.iter().any(|p| p.button == Button::Primary)
    }

    pub fn sense(&mut self, key: &str, rect: Rect, sense: Sense) -> Response {
        self.hits.push(Hit {
            key: key.to_owned(),
            rect,
            sense,
        });
        let contains = self.pos.is_some_and(|p| rect.contains(p));
        let captured = |b: Button| self.captured.get(&b).is_some_and(|k| k == key);
        let mine = captured(Button::Primary);
        let busy = (self.captured.get(&Button::Primary)).is_some_and(|k| k != key)
            && self.is_down(Button::Primary);
        let hovered = contains
            && !busy
            && match &self.top {
                Some(top) => top == key,
                None => !self.prev.iter().any(|h| h.key == key),
            };
        let clicked = |b: Button| {
            sense.clicks() && (self.clicks.iter()).any(|(button, k, _)| *button == b && k == key)
        };
        let pressed_on = sense.clicks()
            && mine
            && (self.is_down(Button::Primary) || self.primary_released());
        let dragging = sense == Sense::Drag && mine && self.dragging;
        Response {
            hovered: hovered || (pressed_on && self.is_down(Button::Primary)),
            contains_pointer: contains,
            pressed_on,
            press_started: sense.clicks()
                && mine
                && self.primary_pressed(),
            clicked: clicked(Button::Primary),
            double_clicked: sense.clicks() && self.double.as_deref() == Some(key),
            secondary_clicked: clicked(Button::Secondary),
            middle_clicked: clicked(Button::Middle),
            dragged: dragging && self.is_down(Button::Primary),
            drag_released: sense == Sense::Drag && mine && self.drag_ended,
            pointer: if mine || hovered { self.pos } else { None },
        }
    }
}

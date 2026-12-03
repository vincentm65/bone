use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bone_proto::Connection;

use crate::backend::text::{
    Family, FixedShaper, FontSet, FontsApplied, Job, Shaped, Shaper, fixed_layout_by,
};
use crate::backend::{
    Backend, Button, DrawList, Event, FrameInput, Key, Modifiers, Rect, Shape, pos, vec2,
};
use crate::{Gui, GuiOptions};

#[derive(Default)]
struct NoWindowShaper {
    families: HashMap<String, HashMap<char, f32>>,
}

impl Shaper for NoWindowShaper {
    fn shape(&self, job: Job) -> Arc<Shaped> {
        let (size, rows) = fixed_layout_by(&job, |style, c| match &style.family {
            Family::Named(name) => self.families.get(name)?.get(&c).copied(),
            _ => None,
        });
        Arc::new(Shaped {
            text: job.text.clone(),
            size,
            rows,
            handle: Box::new(job),
        })
    }

    fn row_height(&self, family: &Family, size: f32) -> f32 {
        FixedShaper.row_height(family, size)
    }

    fn mono_cell(&self, size: f32) -> (f32, f32) {
        FixedShaper.mono_cell(size)
    }
}

fn advances(bytes: &[u8]) -> Option<HashMap<char, f32>> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    let em = f32::from(face.units_per_em());
    let mut out = HashMap::new();
    for c in (' '..='~').chain('\u{a0}'..='\u{17f}') {
        if let Some(adv) = face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)) {
            out.insert(c, f32::from(adv) / em);
        }
    }
    Some(out)
}

#[derive(Default)]
struct NoWindow {
    shaper: NoWindowShaper,
}

impl Backend for NoWindow {
    fn shaper(&self) -> &dyn Shaper {
        &self.shaper
    }

    fn set_fonts(&mut self, set: &FontSet) -> FontsApplied {
        let read = |p: &str| crate::fonts::read(p).and_then(|b| advances(&b));
        let mut errors = Vec::new();
        let mut faces = [false; 3];
        if let Some(p) = &set.mono
            && read(p).is_none()
        {
            errors.push(p.clone());
        }
        for (i, p) in set.sans.iter().enumerate() {
            let Some(p) = p else { continue };
            match read(p) {
                Some(_) => faces[i] = true,
                None => errors.push(p.clone()),
            }
        }
        self.shaper.families.clear();
        for (name, p) in &set.families {
            match read(p) {
                Some(adv) => {
                    self.shaper.families.insert(name.clone(), adv);
                }
                None => errors.push(p.clone()),
            }
        }
        FontsApplied {
            faces: (faces[1], faces[2]),
            errors,
        }
    }
}

pub struct Headless {
    pub gui: Gui,
    pub copied: Option<String>,
    pub repaint: Duration,
    pub painted: Vec<(String, Rect)>,
    /// Where each image was drawn in the last frame.
    pub pictures: Vec<Rect>,
    pub boxes: Vec<Rect>,
    pub fills: Vec<(Rect, [u8; 4])>,
    pub fill_clips: Vec<Rect>,
    pub draw: DrawList,
    size: (f32, f32),
    events: Vec<Event>,
    mods: Modifiers,
    focused: bool,
    pub ui_secs: f64,
    backend: NoWindow,
}

impl Headless {
    pub async fn start(
        conn: Connection,
        opts: GuiOptions,
        width: f32,
        height: f32,
    ) -> Result<Self, String> {
        Ok(Headless {
            gui: Gui::connect(conn, opts).await?,
            copied: None,
            repaint: Duration::MAX,
            painted: Vec::new(),
            pictures: Vec::new(),
            boxes: Vec::new(),
            fills: Vec::new(),
            fill_clips: Vec::new(),
            draw: DrawList::default(),
            size: (width, height),
            events: Vec::new(),
            mods: Modifiers::NONE,
            focused: true,
            ui_secs: 0.0,
            backend: NoWindow::default(),
        })
    }

    pub fn frame(&mut self) {
        let mut input = FrameInput::new(Rect::from_min_size(
            pos(0.0, 0.0),
            vec2(self.size.0, self.size.1),
        ));
        input.events = std::mem::take(&mut self.events);
        input.focused = self.focused;
        input.mods = self.mods;
        let started = std::time::Instant::now();
        let out = self.gui.frame(input, &mut self.backend);
        self.ui_secs = started.elapsed().as_secs_f64();
        self.painted.clear();
        self.pictures.clear();
        self.boxes.clear();
        self.fills.clear();
        self.fill_clips.clear();
        for item in &out.draw.items {
            match &item.shape {
                Shape::Text { at, text, .. } => {
                    self.painted.push((text.text.clone(), text.rect_at(*at)));
                }
                Shape::Image { rect, .. } => self.pictures.push(*rect),
                Shape::Rect { rect, fill, .. } if fill.3 > 0 => {
                    self.boxes.push(*rect);
                    self.fills.push((*rect, [fill.0, fill.1, fill.2, fill.3]));
                    self.fill_clips.push(item.clip);
                }
                _ => {}
            }
        }
        self.draw = out.draw;
        self.repaint = out.repaint_after.unwrap_or(Duration::MAX);
        if let Some(t) = out.copy {
            self.copied = Some(t);
        }
    }

    pub async fn settle(&mut self, quiet: Duration) {
        while let Ok(true) = tokio::time::timeout(quiet, self.gui.next()).await {}
        self.frame();
    }

    pub async fn wait_for(
        &mut self,
        timeout: Duration,
        pred: impl Fn(&Gui) -> bool,
    ) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            self.frame();
            if pred(&self.gui) {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(self.gui.transcript());
            }
            self.settle(Duration::from_millis(20)).await;
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.size = (width, height);
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.events.push(Event::Key {
                key,
                pressed,
                repeat: false,
                mods: modifiers,
            });
        }
    }

    pub fn click(&mut self, x: u16, y: u16) {
        let (col, row) = self.gui.view.cell.expect("a frame was drawn");
        self.click_at((f32::from(x) + 0.5) * col, (f32::from(y) + 0.5) * row);
    }

    pub fn hover_at(&mut self, x: f32, y: f32) {
        self.events.push(Event::PointerMoved(pos(x, y)));
    }

    pub fn button_at(&mut self, x: f32, y: f32, pressed: bool) {
        let p = pos(x, y);
        self.events.push(Event::PointerMoved(p));
        self.events.push(Event::PointerButton {
            pos: p,
            button: Button::Primary,
            pressed,
            mods: Modifiers::NONE,
        });
    }

    pub fn click_at(&mut self, x: f32, y: f32) {
        self.button_at(x, y, true);
        self.button_at(x, y, false);
    }

    pub fn right_click_at(&mut self, x: f32, y: f32) {
        let p = pos(x, y);
        self.events.push(Event::PointerMoved(p));
        self.events.push(Event::PointerButton {
            pos: p,
            button: Button::Secondary,
            pressed: true,
            mods: Modifiers::NONE,
        });
        self.events.push(Event::PointerButton {
            pos: p,
            button: Button::Secondary,
            pressed: false,
            mods: Modifiers::NONE,
        });
    }

    pub fn drop_file(&mut self, path: PathBuf) {
        self.events.push(Event::DroppedFile(path));
    }

    pub fn paste(&mut self, text: &str) {
        self.events.push(Event::Paste(text.to_owned()));
    }

    pub fn text(&mut self, text: &str) {
        self.events.push(Event::Text(text.to_owned()));
    }

    pub fn wheel(&mut self, dx: f32, dy: f32) {
        self.events.push(Event::Wheel {
            delta: vec2(dx, dy),
            unit: crate::backend::input::WheelUnit::Point,
            mods: Modifiers::NONE,
        });
    }

    pub fn event(&mut self, ev: Event) {
        self.events.push(ev);
    }

    pub fn send(&mut self, text: &str) {
        self.gui.draft = text.to_owned();
        self.gui.submit();
    }
}

mod edit;
mod focus;
mod list;
mod ops;
mod paint;
mod popups;
mod shapes;

pub(crate) use list::{ChatMove, ListState};
pub(crate) use ops::{dispatch, window_spec};
pub(crate) use popups::cell_size;

use crate::node::Sink;
use list::{Windows, set_totals};
use std::collections::HashMap;
use std::rc::Rc;

use bone_ui::lua::Host;
use mlua::Value;

use crate::backend::input::{Event, FrameInput, Modifiers};
use crate::backend::interact::Pointer;
use crate::backend::text::{Family, Job, RunStyle, Shaper};
use crate::backend::{FrameOutput, Rect as Area, Shape, pos};

use crate::Gui;
use crate::flex::{self, Metrics, Placed, Rect, Size};
use crate::node::{self, Colors, GroupStyle, Input, Kind, Node, Overflow, Rgba, Text, TextStyle};
use crate::view::color;
use bone_ui::style::Modifier;

#[derive(Clone, Debug, Default)]
pub(crate) struct Scroll {
    pub offset: f32,
    pub max: f32,
    pub viewport: f32,
    pub target: Option<Target>,
    pub held: bool,
    pub dragging: bool,
    pub grab: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Target {
    To(f32),
    End,
}

#[derive(Clone, Debug)]
pub(crate) struct Hit {
    pub(in crate::nodeview) rect: Area,
    pub(in crate::nodeview) scroll: Option<String>,
    pub(in crate::nodeview) sideways: bool,
    pub(in crate::nodeview) on_scroll: Option<u64>,
    pub(in crate::nodeview) scope: Option<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct Focusable {
    pub key: String,
    pub on_key: Option<u64>,
    pub click: Option<u64>,
    pub scope: Option<usize>,
    pub autofocus: bool,
    pub key_guard: f32,
}

pub(crate) struct InputBuf {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
    measure: Rc<str>,
    pub(in crate::nodeview) pushed: Option<String>,
}

impl Default for InputBuf {
    fn default() -> Self {
        InputBuf {
            text: String::new(),
            anchor: 0,
            cursor: 0,
            measure: Rc::from(""),
            pushed: None,
        }
    }
}

pub(in crate::nodeview) fn remember_text(buf: &mut InputBuf, text: String) {
    if buf.measure.as_ref() != text.as_str() {
        buf.measure = Rc::from(text.as_str());
    }
    buf.text = text;
}

pub(in crate::nodeview) fn push_text(buf: &mut InputBuf, text: String) {
    buf.pushed = Some(text.clone());
    if buf.text != text {
        let n = text.chars().count();
        remember_text(buf, text);
        (buf.anchor, buf.cursor) = (n, n);
    }
}

pub(in crate::nodeview) struct Tween {
    pub(in crate::nodeview) from: [f32; 4],
    pub(in crate::nodeview) to: [f32; 4],
    pub(in crate::nodeview) at: std::time::Instant,
}

#[derive(Clone, Debug)]
pub(in crate::nodeview) struct HeightTween {
    from: f32,
    to: f32,
    at: std::time::Instant,
    width: f32,
    duration_ms: f32,
    easing: node::Easing,
    seen: bool,
}

impl HeightTween {
    fn progress(&self, now: std::time::Instant) -> f32 {
        let span = (self.duration_ms / 1000.0).max(0.001);
        now.saturating_duration_since(self.at).as_secs_f32() / span
    }

    fn at(&self, now: std::time::Instant) -> f32 {
        let k = self.easing.at(self.progress(now));
        self.from + (self.to - self.from) * k
    }

    fn moving(&self, now: std::time::Instant) -> bool {
        self.progress(now) < 1.0 && (self.to - self.from).abs() > 0.5
    }
}

#[derive(Default)]
pub struct Bound {
    pub(crate) func: Option<u64>,
    pub(crate) fallback: Option<u64>,
    pub(crate) error: Option<String>,
    pub(crate) window_nodes: HashMap<String, u64>,
    pub(crate) extra_fonts: Vec<(String, String)>,
    pub(crate) canvases: crate::canvas::Canvases,
    tree: Option<Node>,
    pub(crate) sink: Option<Sink>,
    pub(in crate::nodeview) prev_sink: Option<mlua::Table>,
}

pub type FontWant = (String, f32, [String; 3], Vec<(String, String)>);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseTaken {
    #[default]
    No,
    Whole,
    Rest,
}

#[derive(Default)]
pub struct ViewState {
    pub(crate) bound: Bound,
    pub dirty: bool,
    pub(crate) handled: bool,
    pub(crate) scroll: HashMap<String, Scroll>,
    pub(crate) lists: HashMap<String, ListState>,
    pub(crate) hits: Vec<Hit>,
    pub cell: Option<(f32, f32)>,
    pub screen_cols: u16,
    pub screen_size: (u16, u16),
    pub fonts: Option<FontWant>,
    pub faces: (bool, bool),
    pub hover: std::collections::HashSet<String>,
    pub pressed: std::collections::HashSet<String>,
    pub focused: Option<String>,
    pub(crate) focus_visible: bool,
    pub(crate) focusables: Vec<Focusable>,
    /// How many of `focusables` come before the composer (the node with id
    /// `prompt`), where tab's ring has the prompt itself; None: first.
    pub(crate) prompt_at: Option<usize>,
    pub(crate) trap: Option<usize>,
    pub(in crate::nodeview) autofocused: std::collections::HashSet<String>,
    pub(crate) input_keys: HashMap<String, u64>,
    pub(crate) guard_until: Option<std::time::Instant>,
    pub(crate) inputs: HashMap<String, InputBuf>,
    pub(in crate::nodeview) tweens: HashMap<String, Tween>,
    pub(in crate::nodeview) heights: HashMap<String, HeightTween>,
    pub(in crate::nodeview) heights_moved: bool,
    pub input_focus: Option<String>,
    pub(in crate::nodeview) focus_request: Option<String>,
    pub(in crate::nodeview) focused_once: std::collections::HashSet<String>,
    pub size: (f32, f32),
    pub(crate) area: Option<Area>,
    pub(crate) leaves: Vec<(String, Area)>,
    rev: u64,
    pub(crate) wake: Option<std::time::Instant>,
    pub(crate) mouse_held: Option<(&'static str, (u16, u16))>,
    pub(crate) mouse_taken: MouseTaken,
    pub(crate) mouse_seen: Option<crate::backend::Pos>,
    pub(crate) pointer: Pointer,
    pub(crate) mono_cell: Option<(f32, f32)>,
    pub(crate) preedit: String,
    pub(crate) edits: HashMap<String, crate::nodeview::edit::EditState>,
    pub(crate) text_selection: Option<TextSelection>,
    pub(crate) selection_text: Option<String>,
    /// Every selectable text run seen while the selection was made, in
    /// document order, so a selection survives its ends scrolling out of view.
    pub(crate) selection_seen: Vec<TextRun>,
    /// Where each of last frame's visible runs is in `selection_seen`.
    pub(crate) selection_seen_at: Vec<usize>,
    /// The vertical scroll area the selection started in, for autoscroll:
    /// its id, its rect and its offset as of the last frame.
    pub(crate) selection_scroll: Option<(String, Area, f32)>,
    pub(crate) tooltip_since: Option<(String, std::time::Instant)>,
    pub(crate) wheel_rest: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextEndpoint {
    pub key: String,
    pub index: usize,
}

pub(crate) type TextRun = (
    String,
    crate::backend::Pos,
    std::sync::Arc<crate::backend::Shaped>,
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextSelection {
    pub anchor: TextEndpoint,
    pub head: TextEndpoint,
    pub selecting: bool,
    pub ranges: HashMap<String, (usize, usize)>,
}

impl ViewState {
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn focused_node(&self) -> Option<&Focusable> {
        let id = self.focused.as_ref()?;
        self.focusables.iter().find(|f| &f.key == id)
    }
    pub(crate) fn sink_table(&self) -> Option<mlua::Table> {
        self.bound.sink.as_ref().map(|s| s.table.clone())
    }

    pub(crate) fn unbind(&mut self) -> Bound {
        for st in self.lists.values_mut() {
            st.drop_nodes();
        }
        self.dirty = true;
        std::mem::take(&mut self.bound)
    }

    pub(crate) fn transcript(&self) -> String {
        let Some(st) = self.lists.get("chat") else {
            return String::new();
        };
        let mut index: Vec<usize> = st.nodes.keys().copied().collect();
        index.sort_unstable();
        let mut lines = Vec::new();
        for i in index {
            if let Some(n) = st.nodes.get(&i) {
                node_text(n, &mut lines);
            }
        }
        lines.join("\n")
    }
}

#[derive(Clone)]
pub(in crate::nodeview) enum Arg {
    Text(String),
    Bool(bool),
    Pos { x: f32, y: f32 },
    Scroll { dy: f32, dx: f32, mods: Modifiers },
}

pub(crate) struct Fx<'a> {
    pub input: &'a FrameInput,
    pub shaper: &'a dyn Shaper,
    pub out: &'a mut FrameOutput,
    pub typed: Vec<Event>,
    pub opacity: f32,
    pub offset: crate::backend::Vec2,
}

impl Fx<'_> {
    pub fn paint(&mut self, shape: Shape, clip: Area) {
        if self.offset == crate::backend::Vec2::ZERO {
            self.out.draw.push(shape, clip, self.opacity);
        } else {
            let by = self.offset;
            self.out
                .draw
                .push(shape.translate(by), clip.translate(by), self.opacity);
        }
    }
}

pub(in crate::nodeview) fn needs_key(p: &Placed) -> bool {
    let s = &p.node.style;
    let h = &p.node.handlers;
    h.any()
        || s.cursor.is_some()
        || s.hover.is_some()
        || s.group_hover.is_some()
        || s.active.is_some()
        || s.focus.is_some()
        || s.focusable == Some(true)
        || s.tooltip.is_some()
        || s.role.is_some()
        || s.transition.is_some()
        || s.block_input
        || s.autofocus
        || matches!(
            p.node.kind,
            Kind::Canvas(_) | Kind::TextInput(_) | Kind::Input(_)
        )
        || matches!(&p.node.kind, Kind::Text(t) if !t.selectable)
}

impl Colors for Gui {
    fn group(&self, name: &str, bg: bool) -> Option<Rgba> {
        let s = self.lua.theme.hl(name);
        if bg { s.bg } else { s.fg }.and_then(color)
    }

    fn style(&self, name: &str) -> GroupStyle {
        let s = self.lua.theme.hl(name);
        let m = s.add_modifier;
        GroupStyle {
            fg: s.fg.and_then(color),
            bold: m.contains(Modifier::BOLD),
            italic: m.contains(Modifier::ITALIC),
            underline: m.contains(Modifier::UNDERLINED),
            dim: m.contains(Modifier::DIM),
        }
    }
}

pub(in crate::nodeview) struct Fonts<'a> {
    pub(in crate::nodeview) shaper: &'a dyn Shaper,
    faces: (bool, bool),
    draft: Rc<str>,
    texts: HashMap<String, Rc<str>>,
    registered: Vec<String>,
    heights: std::cell::RefCell<HashMap<String, HeightTween>>,
    now: std::time::Instant,
    pub(in crate::nodeview) heights_moving: bool,
}

fn brighter(c: Rgba) -> Rgba {
    let up = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * 0.35).round() as u8;
    Rgba(up(c.0), up(c.1), up(c.2), c.3)
}

impl Fonts<'_> {
    pub(in crate::nodeview) fn family(&self, s: &TextStyle) -> Family {
        let (has_bold, has_italic) = self.faces;
        if let Some(name) = s
            .family
            .as_deref()
            .filter(|n| self.registered.iter().any(|r| r == n))
        {
            Family::Named(name.into())
        } else if s.mono {
            Family::Mono
        } else if s.bold && has_bold {
            Family::SansBold
        } else if s.italic && has_italic {
            Family::SansItalic
        } else if s.medium {
            Family::SansMedium
        } else {
            Family::Sans
        }
    }

    pub(in crate::nodeview) fn run_style(&self, st: &TextStyle) -> RunStyle {
        let family = self.family(st);
        let mut color = st.color;
        if st.bold && !st.mono && !self.faces.0 {
            color = brighter(color);
        }
        RunStyle {
            italic: st.italic && family != Family::SansItalic,
            strike: st.strike,
            line_height: st.line_height,
            letter_spacing: st.letter_spacing,
            ..RunStyle::plain(family, st.size, color)
        }
    }

    pub(in crate::nodeview) fn job(&self, t: &Text, width: Option<f32>) -> Job {
        let mut job = Job {
            text: String::new(),
            runs: Vec::new(),
            wrap: width.map(|w| w.max(1.0)),
            ellipsis: t.ellipsis && width.is_some(),
            align: t.align,
            box_width: None,
        };
        for s in &t.spans {
            let mut style = self.run_style(&s.style);
            if s.dim {
                style.color.3 = (f32::from(style.color.3) * 0.6).round() as u8;
            }
            style.strike |= s.strike;
            style.underline = s.underline;
            style.background = s.bg;
            if s.bg.is_some() {
                style.pad = crate::backend::text::CHIP_PAD;
            }
            job.append(&s.text, style);
        }
        job
    }

    pub(in crate::nodeview) fn field_style(&self, st: &TextStyle) -> RunStyle {
        RunStyle::plain(self.family(st), st.size, st.color)
    }

    fn rows(&self, text: &str, style: &TextStyle, max_width: Option<f32>) -> (usize, f32) {
        let st = self.field_style(style);
        let line = self.shaper.row_height(&st.family, st.size);
        let job = Job::simple(format!("{text} "), st, max_width.map(|w| w.max(1.0)));
        (self.shaper.shape(job).rows.len().max(1), line)
    }
}

impl Metrics for Fonts<'_> {
    fn shown_height(&self, key: &str, natural: f32, _tr: &node::Transition) -> f32 {
        let mut heights = self.heights.borrow_mut();
        match heights.get_mut(key) {
            Some(t) => {
                t.seen = true;
                t.at(self.now)
            }
            None => natural,
        }
    }

    fn settle_height(&self, key: &str, width: f32, natural: f32, tr: &node::Transition) {
        let now = self.now;
        let fresh = HeightTween {
            from: natural,
            to: natural,
            at: now,
            width,
            duration_ms: tr.duration_ms,
            easing: tr.easing,
            seen: true,
        };
        let mut heights = self.heights.borrow_mut();
        match heights.get_mut(key) {
            None => {
                heights.insert(key.to_owned(), fresh);
            }
            Some(t) if (t.width - width).abs() > 0.5 => *t = fresh,
            Some(t) => {
                t.seen = true;
                if (t.to - natural).abs() > 0.5 {
                    *t = HeightTween {
                        from: t.at(now),
                        ..fresh
                    };
                }
            }
        }
    }

    fn text(&self, t: &Text, max_width: Option<f32>) -> Size {
        let _span = crate::profile::Span::start("text-measure");
        let g = self.shaper.shape(self.job(t, max_width));
        Size {
            w: g.size.x.ceil() + 1.0,
            h: g.size.y,
        }
    }

    fn text_input(&self, t: &node::TextInput, max_width: Option<f32>) -> Size {
        let (rows, line) = if t.multiline {
            let text = if t.read_only {
                t.value.as_deref().unwrap_or("")
            } else {
                self.texts.get(&t.id).map_or("", |s| s.as_ref())
            };
            let (rows, line) = self.rows(text, &t.text, max_width);
            (
                rows.clamp(t.min_rows.max(1), t.max_rows.max(t.min_rows).max(1)),
                line,
            )
        } else {
            let st = self.field_style(&t.text);
            (1, self.shaper.row_height(&st.family, st.size))
        };
        Size {
            w: max_width.unwrap_or(0.0),
            h: rows as f32 * line,
        }
    }

    fn input(&self, i: &Input, max_width: Option<f32>) -> Size {
        let (rows, line) = self.rows(&self.draft, &i.text, max_width);
        let rows = rows.clamp(i.min_rows.max(1), i.max_rows.max(i.min_rows).max(1));
        Size {
            w: max_width.unwrap_or(0.0),
            h: rows as f32 * line,
        }
    }
}

fn apply_scroll(
    p: &mut Placed,
    state: &mut HashMap<String, Scroll>,
    used: &mut std::collections::HashSet<String>,
) {
    if let (Overflow::Scroll, Some(content), Some(id)) =
        (p.node.style.overflow, p.content, &p.node.id)
    {
        used.insert(id.clone());
        let s = state.entry(id.clone()).or_default();
        let sideways = p.node.style.direction == crate::node::Direction::Row;
        let viewport = if sideways { p.inner.w } else { p.inner.h };
        let max = (content - viewport).max(0.0);
        let at_end = s.offset >= s.max - 1.0;
        let target = s.target.take();
        s.held = matches!(target, Some(Target::To(_)));
        s.offset = match target {
            Some(Target::To(y)) => y,
            Some(Target::End) => max,
            None if p.node.style.follow && at_end && !s.dragging => max,
            None => s.offset,
        }
        .clamp(0.0, max);
        (s.max, s.viewport) = (max, viewport);
        let by = -s.offset;
        let (dx, dy) = if sideways { (by, 0.0) } else { (0.0, by) };
        for c in &mut p.children {
            shift(c, dx, dy);
        }
    }
    for c in &mut p.children {
        apply_scroll(c, state, used);
    }
}

pub(crate) fn node_text(n: &Node, out: &mut Vec<String>) {
    if let Kind::Text(t) = &n.kind {
        let s: String = t.spans.iter().map(|s| s.text.as_str()).collect();
        if !s.trim().is_empty() {
            out.push(s);
        }
    }
    for c in &n.children {
        node_text(c, out);
    }
}

fn shift(p: &mut Placed, dx: f32, dy: f32) {
    p.rect.x += dx;
    p.rect.y += dy;
    p.inner.x += dx;
    p.inner.y += dy;
    for c in &mut p.children {
        shift(c, dx, dy);
    }
}

#[derive(Default)]
pub(in crate::nodeview) struct Frame {
    pub(in crate::nodeview) events: Vec<(u64, Arg)>,
    pub(in crate::nodeview) hits: Vec<Hit>,
    pub(in crate::nodeview) hover: std::collections::HashSet<String>,
    pub(in crate::nodeview) group_hover: bool,
    pub(in crate::nodeview) pressed: std::collections::HashSet<String>,
    pub(in crate::nodeview) tweened: std::collections::HashSet<String>,
    pub(in crate::nodeview) input_focus: Option<String>,
    pub(in crate::nodeview) input_pressed: bool,
    pub(in crate::nodeview) leaves: Vec<(String, Area)>,
    pub(in crate::nodeview) focusables: Vec<Focusable>,
    pub(in crate::nodeview) prompt_at: Option<usize>,
    pub(in crate::nodeview) input_keys: HashMap<String, u64>,
    pub(in crate::nodeview) scopes: Vec<usize>,
    pub(in crate::nodeview) scope_count: usize,
    pub(in crate::nodeview) trap: Option<usize>,
    pub(in crate::nodeview) press_focus: Option<String>,
    pub(in crate::nodeview) tooltip: Option<(String, String)>,
    pub(in crate::nodeview) texts: Vec<TextRun>,
}

impl Gui {
    pub(crate) fn view_ui(&mut self, fx: &mut Fx) -> bool {
        let _view = crate::profile::Span::start("view");
        let Some(cb) = self.view.bound.func.or(self.view.bound.fallback) else {
            return false;
        };
        let no_view = self.view.bound.func.is_none();
        let area = fx.input.screen;
        let (w, h) = (area.width(), area.height());
        let vs = &mut self.view;
        if vs.size != (w, h) {
            vs.size = (w, h);
            vs.dirty = true;
        }
        let vs = &mut self.view;
        if vs.rev != self.lua.opts_rev + self.lua.views_rev {
            vs.rev = self.lua.opts_rev + self.lua.views_rev;
            vs.dirty = true;
        }
        let now = std::time::Instant::now();
        if vs.wake.is_some_and(|at| at <= now) {
            vs.wake = None;
            vs.dirty = true;
        }
        if let Some(at) = vs.wake {
            fx.out.repaint_after(at.saturating_duration_since(now));
        }
        for at in [&mut self.lua.ui_expiry, &mut self.lua.chat_expiry] {
            let Some(t) = *at else { continue };
            if t <= now {
                *at = None;
                self.view.dirty = true;
            } else {
                fx.out.repaint_after(t - now);
            }
        }
        if fx
            .input
            .events
            .iter()
            .any(|e| !matches!(e, Event::PointerMoved(_) | Event::Wheel { .. }))
        {
            self.view.dirty = true;
        }
        self.wheel(fx);

        let base = TextStyle {
            color: self
                .group("Normal", false)
                .unwrap_or(TextStyle::default().color),
            ..TextStyle::default()
        };
        let rebuilt = self.view.dirty || self.view.bound.tree.is_none();
        let sink = match (&self.view.bound.sink, self.lua.state.as_ref()) {
            (Some(s), _) if !rebuilt => s.clone(),
            (old, Some(lua)) => match lua.create_table() {
                Ok(t) => Sink::new(t, old.as_ref().map_or(0, |s| s.next.get())).with_viewport(w, h),
                Err(_) => return false,
            },
            _ => return false,
        };
        if rebuilt {
            self.view.bound.prev_sink = (self.view.bound.sink.take()).map(|s| s.table);
            list::carry_kept(&self.view.lists, self.view.bound.prev_sink.as_ref(), &sink);
            self.view.bound.canvases.clear();
            self.prompt.marks_for = None;
        }
        self.view.bound.sink = Some(sink.clone());
        let _build = crate::profile::Span::start(if rebuilt { "build" } else { "build-skip" });
        let mut tree = match self.view.bound.tree.take() {
            Some(t) if !rebuilt => t,
            _ => {
                self.view.dirty = false;
                let first = if no_view {
                    Err("no view is set: bone.gui.view(fn)".to_owned())
                } else {
                    self.build_tree(cb, w, h, None, &base, &sink)
                };
                match first {
                    Ok(tree) => {
                        self.view.bound.error = None;
                        tree
                    }
                    Err(e) => {
                        if !no_view && self.view.bound.error.as_deref() != Some(&e) {
                            self.error(format!("gui view: {e}"));
                            self.view.bound.error = Some(e.clone());
                        }
                        let fallback = match self.view.bound.fallback {
                            Some(fb) => self.build_tree(fb, w, h, Some(&e), &base, &sink),
                            None => return false,
                        };
                        match fallback {
                            Ok(tree) => tree,
                            Err(_) => return false,
                        }
                    }
                }
            }
        };
        drop(_build);

        let mut lists = std::mem::take(&mut self.view.lists);
        let mut scroll = std::mem::take(&mut self.view.scroll);
        let mut used_scroll = std::collections::HashSet::new();
        set_totals(&mut tree, &mut lists);
        if self.draft_rc.as_ref() != self.draft.as_str() {
            self.draft_rc = Rc::from(self.draft.as_str());
        }
        let now = std::time::Instant::now();
        let fonts = Fonts {
            shaper: fx.shaper,
            faces: self.view.faces,
            draft: Rc::clone(&self.draft_rc),
            registered: (self.view.bound.extra_fonts.iter())
                .map(|(n, _)| n.clone())
                .collect(),
            texts: (self.view.inputs.iter())
                .map(|(k, b)| (k.clone(), Rc::clone(&b.measure)))
                .collect(),
            heights_moving: self.view.heights_moved
                || self.view.heights.values().any(|t| t.moving(now)),
            heights: std::cell::RefCell::new(std::mem::take(&mut self.view.heights)),
            now,
        };
        let mut frame = Frame::default();
        let mut windows = Windows::new();
        {
            let _place = crate::profile::Span::start("place");
            let mut placed = flex::place(
                &tree,
                Rect {
                    x: area.min.x,
                    y: area.min.y,
                    w,
                    h,
                },
                &fonts,
            );
            apply_scroll(&mut placed, &mut scroll, &mut used_scroll);
            drop(_place);
            let _realize = crate::profile::Span::start("realize");
            let again = self.realize(
                &placed,
                &fonts,
                &base,
                &sink,
                rebuilt,
                &mut lists,
                &mut scroll,
                &mut windows,
            );
            if again {
                fx.out.repaint();
            }
            if let Some(at) = self.view.wake {
                fx.out.repaint_after(at.saturating_duration_since(now));
            }
            drop(_realize);
            let _item_place = crate::profile::Span::start("item-place");
            let placed_lists: HashMap<String, (usize, Vec<Placed>)> = windows
                .iter()
                .map(|(id, win)| {
                    let items = win
                        .nodes
                        .iter()
                        .zip(&win.rects)
                        .map(|(n, r)| {
                            let mut item = flex::place(n, *r, &fonts);
                            apply_scroll(&mut item, &mut scroll, &mut used_scroll);
                            item
                        })
                        .collect();
                    (id.clone(), (win.first, items))
                })
                .collect();
            drop(_item_place);
            scroll.retain(|k, _| used_scroll.contains(k) || !k.starts_with("md:"));
            self.view.scroll = scroll;
            let _paint = crate::profile::Span::start("paint");
            self.paint(
                fx,
                &fonts,
                &placed,
                area,
                0,
                None,
                &placed_lists,
                &mut frame,
                None,
            );
            drop(_paint);
        }
        self.select_text(fx, &frame.texts, &frame.hits);
        self.tooltip(fx, frame.tooltip.take());
        self.window_units(fx, area, std::mem::take(&mut frame.leaves));
        for (id, win) in windows {
            if let Some(st) = lists.get_mut(&id) {
                st.nodes = (win.first..).zip(win.nodes).collect();
            }
        }
        self.view.lists = lists;
        self.view.bound.tree = Some(tree);
        self.view.hover = frame.hover;
        self.view.pressed = frame.pressed;
        let used = std::mem::take(&mut frame.tweened);
        self.view.tweens.retain(|k, _| used.contains(k));
        let mut heights = fonts.heights.take();
        heights.retain(|_, t| std::mem::replace(&mut t.seen, false));
        self.view.heights_moved = heights.values().any(|t| t.moving(now));
        if self.view.heights_moved {
            fx.out.repaint_after(std::time::Duration::from_millis(16));
        }
        self.view.heights = heights;
        self.view.hits = frame.hits;
        self.view.input_keys = std::mem::take(&mut frame.input_keys);
        if let Some(id) = &self.view.input_focus
            && (frame.input_focus.as_ref() != Some(id)
                || (self.view.pointer.primary_pressed() && !frame.input_pressed))
        {
            self.view.input_focus = None;
            self.view.invalidate();
        }
        self.view.prompt_at = frame.prompt_at;
        self.settle_focus(fx, frame.focusables, frame.trap, frame.press_focus);
        if !frame.events.is_empty() {
            self.view.dirty = true;
            self.view.handled = true;
        }
        self.call_handlers(frame.events);
        true
    }

    fn build_tree(
        &mut self,
        cb: u64,
        w: f32,
        h: f32,
        error: Option<&str>,
        base: &TextStyle,
        sink: &Sink,
    ) -> Result<Node, String> {
        let (cw, ch) = (self.view.cell)
            .or(self.view.mono_cell)
            .unwrap_or((8.0, 16.0));
        let root = Host::call_callback(self, cb, "gui view", |lua| {
            let ctx = lua.create_table()?;
            ctx.set("width", w)?;
            ctx.set("height", h)?;
            let cell = lua.create_table()?;
            cell.set("w", cw)?;
            cell.set("h", ch)?;
            ctx.set("cell", cell)?;
            if let Some(e) = error {
                ctx.set("error", e)?;
            }
            Ok(Value::Table(ctx))
        });
        match root {
            Some(Value::Table(t)) => node::parse(&t, &*self, base, sink),
            Some(other) => Err(format!(
                "the view returned a {}, not a node table",
                other.type_name()
            )),
            None => Err(self
                .lua
                .lua_errors
                .last()
                .cloned()
                .unwrap_or_else(|| "the view raised an error".into())),
        }
    }

    pub(crate) fn no_view_ui(&mut self, fx: &mut Fx) {
        let why = match &self.view.bound.error {
            Some(e) => format!("The view failed: {e}"),
            None => "No view: set one with bone.gui.view(fn).".to_owned(),
        };
        let color = self
            .group("Normal", false)
            .unwrap_or(TextStyle::default().color);
        let job = Job::simple(why, RunStyle::plain(Family::Sans, 14.0, color), None);
        let text = fx.shaper.shape(job);
        let screen = fx.input.screen;
        fx.paint(
            Shape::Text {
                at: pos(screen.min.x + 24.0, screen.min.y + 24.0),
                text,
                color: None,
            },
            screen,
        );
    }

    pub(crate) fn scroll_view_chat(&mut self, b: bone_ui::keymap::Builtin) {
        use bone_ui::keymap::Builtin::*;
        let line_px = self.number_option("scroll_line", 20.0).max(1.0);
        let Some(s) = self.view.scroll.get_mut("chat") else {
            return;
        };
        let line = line_px;
        s.offset = match b {
            ScrollUp => s.offset - 3.0 * line,
            ScrollDown => s.offset + 3.0 * line,
            PageUp => s.offset - s.viewport * 0.9,
            PageDown => s.offset + s.viewport * 0.9,
            ScrollTop => 0.0,
            _ => s.max,
        }
        .clamp(0.0, s.max);
        s.target = None;
        self.view.invalidate();
    }
}

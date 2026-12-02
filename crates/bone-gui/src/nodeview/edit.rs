use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bone_ui::editor::EditHistory;
use bone_ui::keymap::{Action, Builtin, Context};
use bone_ui::lua::Host;

use crate::backend::input::{Event, Key, Modifiers, bone_key};
use crate::backend::interact::Sense;
use crate::backend::text::{Job, RunStyle, Shaped};
use crate::backend::{Cursor, Rect, Shape, pos, vec2};
use crate::node::{Corners, Rgba};

use super::Fx;

const MAX_HISTORY: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldSnapshot {
    text: String,
    cursor: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FieldHistory {
    undo: VecDeque<FieldSnapshot>,
    redo: VecDeque<FieldSnapshot>,
    typing_run: bool,
}

impl FieldHistory {
    fn push(stack: &mut VecDeque<FieldSnapshot>, snap: FieldSnapshot) {
        if stack.len() >= MAX_HISTORY {
            stack.pop_front();
        }
        stack.push_back(snap);
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct EditState {
    pub scroll: f32,
    pub selecting: bool,
    pub caret_at: Option<Instant>,
    pub history: FieldHistory,
    pub last_text: Option<String>,
}

const CARET_PERIOD: u64 = 1000;
const CARET_ON: u64 = 500;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Field {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
    history: FieldHistory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

impl Field {
    pub fn new(text: String, anchor: usize, cursor: usize) -> Self {
        let n = text.chars().count();
        Field {
            text,
            anchor: anchor.min(n),
            cursor: cursor.min(n),
            history: FieldHistory::default(),
        }
    }

    fn snapshot(&self) -> FieldSnapshot {
        FieldSnapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        }
    }

    fn restore(&mut self, snap: FieldSnapshot) {
        self.text = snap.text;
        self.cursor = snap.cursor.min(self.len());
        self.anchor = self.cursor;
        self.history.typing_run = false;
    }

    fn push_undo(&mut self) {
        let snap = self.snapshot();
        FieldHistory::push(&mut self.history.undo, snap);
        self.history.redo.clear();
    }

    pub fn break_typing(&mut self) {
        self.history.typing_run = false;
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.history.undo.pop_back() else {
            return false;
        };
        let cur = self.snapshot();
        FieldHistory::push(&mut self.history.redo, cur);
        self.restore(snap);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.history.redo.pop_back() else {
            return false;
        };
        let cur = self.snapshot();
        FieldHistory::push(&mut self.history.undo, cur);
        self.restore(snap);
        true
    }

    fn export_history(&self) -> EditHistory {
        EditHistory {
            undo: self
                .history
                .undo
                .iter()
                .map(|s| (s.text.clone(), s.cursor))
                .collect(),
            redo: self
                .history
                .redo
                .iter()
                .map(|s| (s.text.clone(), s.cursor))
                .collect(),
            typing_run: self.history.typing_run,
        }
    }

    fn import_history(&mut self, history: EditHistory) {
        let decode = |items: Vec<(String, usize)>| {
            let mut stack = VecDeque::new();
            for (text, cursor) in items {
                FieldHistory::push(&mut stack, FieldSnapshot { text, cursor });
            }
            stack
        };
        self.history = FieldHistory {
            undo: decode(history.undo),
            redo: decode(history.redo),
            typing_run: history.typing_run,
        };
    }

    fn chars(&self) -> Vec<char> {
        self.text.chars().collect()
    }

    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.anchor != self.cursor)
            .then(|| (self.anchor.min(self.cursor), self.anchor.max(self.cursor)))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        Some(self.text.chars().skip(a).take(b - a).collect())
    }

    fn byte(&self, at: usize) -> usize {
        self.text
            .char_indices()
            .nth(at)
            .map_or(self.text.len(), |(i, _)| i)
    }

    fn replace_raw(&mut self, a: usize, b: usize, with: &str) {
        let (a, b) = (a.min(b), a.max(b));
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, with);
        self.cursor = a + with.chars().count();
        self.anchor = self.cursor;
    }

    pub fn replace(&mut self, a: usize, b: usize, with: &str) {
        let (a, b) = (a.min(b), a.max(b));
        if a == b && with.is_empty() {
            self.cursor = a;
            self.anchor = a;
            self.history.typing_run = false;
            return;
        }
        self.push_undo();
        self.history.typing_run = false;
        self.replace_raw(a, b, with);
    }

    pub fn insert_char(&mut self, c: char) {
        if c == '\r' {
            return;
        }
        let had_sel = self.selection().is_some();
        if had_sel || !self.history.typing_run || c == '\n' {
            self.push_undo();
        } else {
            self.history.redo.clear();
        }
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        let mut buf = [0u8; 4];
        self.replace_raw(a, b, c.encode_utf8(&mut buf));
        self.history.typing_run = !c.is_whitespace() && c != '\n';
    }

    pub fn insert_typing(&mut self, s: &str) {
        for c in s.chars() {
            self.insert_char(c);
        }
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| *c != '\r').collect();
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        if a == b && s.is_empty() {
            return;
        }
        self.replace(a, b, &s);
    }

    fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.replace(a, b, "");
                true
            }
            None => false,
        }
    }

    fn word_back(&self, from: usize) -> usize {
        let chars = self.chars();
        let mut i = from;
        while i > 0 && class(chars[i - 1]) == Class::Space {
            i -= 1;
        }
        if i > 0 {
            let c = class(chars[i - 1]);
            while i > 0 && class(chars[i - 1]) == c {
                i -= 1;
            }
        }
        i
    }

    fn word_forward(&self, from: usize) -> usize {
        let chars = self.chars();
        let mut i = from;
        if i < chars.len() {
            let start = class(chars[i]);
            while i < chars.len() && class(chars[i]) == start && start != Class::Space {
                i += 1;
            }
        }
        while i < chars.len() && class(chars[i]) == Class::Space {
            i += 1;
        }
        i
    }

    fn line_start(&self, from: usize) -> usize {
        let chars = self.chars();
        let mut i = from.min(chars.len());
        while i > 0 && chars[i - 1] != '\n' {
            i -= 1;
        }
        i
    }

    fn line_end(&self, from: usize) -> usize {
        let chars = self.chars();
        let mut i = from.min(chars.len());
        while i < chars.len() && chars[i] != '\n' {
            i += 1;
        }
        i
    }

    pub fn word_at(&self, at: usize) -> (usize, usize) {
        let chars = self.chars();
        if chars.is_empty() {
            return (0, 0);
        }
        let at = at.min(chars.len() - 1);
        let c = class(chars[at]);
        let (mut a, mut b) = (at, at + 1);
        while a > 0 && class(chars[a - 1]) == c {
            a -= 1;
        }
        while b < chars.len() && class(chars[b]) == c {
            b += 1;
        }
        (a, b)
    }

    fn go(&mut self, to: usize, extend: bool) {
        self.cursor = to.min(self.len());
        if !extend {
            self.anchor = self.cursor;
        }
        self.break_typing();
    }
}

pub(crate) struct Look<'a> {
    pub style: RunStyle,
    pub placeholder: &'a str,
    pub placeholder_color: Rgba,
    pub selection: Rgba,
    pub cursor: Rgba,
    pub password: bool,
    pub multiline: bool,
    pub read_only: bool,
    pub enter_newline: bool,
    pub marks: Vec<(usize, usize, RunStyle)>,
    pub ghost: Option<(String, Rgba)>,
}

#[derive(Default)]
pub(crate) struct Outcome {
    pub changed: bool,
    pub submitted: bool,
    pub escaped: bool,
    pub tabbed: Option<bool>,
    pub pressed: bool,
    pub clicked: bool,
    pub moved: bool,
}

impl crate::Gui {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::nodeview) fn field_ui(
        &mut self,
        fx: &mut Fx,
        key: &str,
        area: Rect,
        clip: Rect,
        f: &mut Field,
        focused: bool,
        look: &Look,
    ) -> Outcome {
        let mut out = Outcome::default();
        let before = (f.anchor, f.cursor);
        if key.is_empty() {
            if self.prompt.synced_draft == f.text {
                f.import_history(self.prompt.buffer.export_history());
            } else {
                self.prompt.reset_buffer(&f.text);
            }
        } else {
            let state = self.view.edits.entry(key.to_owned()).or_default();
            if state.last_text.as_deref() == Some(&f.text) {
                f.history = std::mem::take(&mut state.history);
            } else {
                state.history = FieldHistory::default();
                state.last_text = Some(f.text.clone());
            }
        }
        if focused {
            for ev in std::mem::take(&mut fx.typed) {
                self.field_event(fx, f, ev, look, &mut out);
            }
        }
        let visible = area.intersect(clip);
        let resp = if look.read_only {
            Default::default()
        } else {
            (self.view.pointer).sense(&format!("field:{key}"), visible, Sense::Drag)
        };
        if resp.hovered {
            fx.out.cursor = Cursor::Text;
        }
        let preedit = if focused && !look.password {
            self.view.preedit.clone()
        } else {
            String::new()
        };
        let shaped = self.field_shape(fx, f, look, area.width(), &preedit);
        let state = self.view.edits.entry(key.to_owned()).or_default();
        let origin = |state: &EditState| {
            if look.multiline {
                pos(area.min.x, area.min.y - state.scroll)
            } else {
                pos(area.min.x - state.scroll, area.min.y)
            }
        };
        if let (true, Some(p)) = (resp.press_started, resp.pointer) {
            let at = shaped.index_at(pos(p.x, p.y) - origin(state).to_vec2());
            let shift = self.view.pointer.mods.shift;
            f.go(at, shift);
            state.selecting = true;
            out.pressed = true;
        }
        if resp.double_clicked
            && let Some(p) = resp.pointer
        {
            let at = shaped.index_at(pos(p.x, p.y) - origin(state).to_vec2());
            let (a, b) = f.word_at(at);
            (f.anchor, f.cursor) = (a, b);
            f.break_typing();
            state.selecting = false;
        } else if state.selecting
            && let Some(p) = self.view.pointer.pos
        {
            let at = shaped.index_at(pos(p.x, p.y) - origin(state).to_vec2());
            f.go(at, true);
            if !self.view.pointer.is_down(crate::backend::Button::Primary) {
                state.selecting = false;
            }
        }
        out.clicked = resp.clicked;
        out.moved = (f.anchor, f.cursor) != before;
        let (c, line) = shaped.cursor_pos(f.cursor.min(shaped.char_count()));
        if look.multiline {
            let h = area.height();
            if c.y - state.scroll < 0.0 {
                state.scroll = c.y;
            } else if c.y + line - state.scroll > h {
                state.scroll = c.y + line - h;
            }
            state.scroll = state.scroll.clamp(0.0, (shaped.size.y - h).max(0.0));
        } else {
            let w = area.width() - 2.0;
            if c.x - state.scroll < 0.0 {
                state.scroll = c.x;
            } else if c.x - state.scroll > w {
                state.scroll = c.x - w;
            }
            state.scroll = state.scroll.clamp(0.0, (shaped.size.x - w).max(0.0));
        }
        let at = origin(state);
        let inside = visible;
        if let Some((a, b)) = f.selection() {
            for r in shaped.range_rects(a, b) {
                fx.paint(
                    Shape::Rect {
                        rect: r.translate(at.to_vec2()),
                        corners: Corners::default(),
                        fill: look.selection,
                    },
                    inside,
                );
            }
        }
        if f.text.is_empty() && preedit.is_empty() {
            let mut st = look.style.clone();
            st.color = look.placeholder_color;
            let hint = fx.shaper.shape(Job::simple(
                look.placeholder.to_owned(),
                st,
                Some(area.width().max(1.0)),
            ));
            fx.paint(
                Shape::Text {
                    at: area.min,
                    text: hint,
                    color: None,
                },
                inside,
            );
        } else {
            fx.paint(
                Shape::Text {
                    at,
                    text: shaped.clone(),
                    color: None,
                },
                inside,
            );
        }
        if focused {
            let shown = f.cursor + preedit.chars().count();
            let (c, line) = shaped.cursor_pos(shown.min(shaped.char_count()));
            let lead = if c.x < 0.5 { -1.5 } else { 0.0 };
            let caret = Rect::from_min_size(at + c.to_vec2() + vec2(lead, 0.0), vec2(1.5, line));
            if let Some((ghost, color)) = &look.ghost
                && !ghost.is_empty()
                && f.selection().is_none()
                && f.text.chars().nth(f.cursor).is_none_or(|c| c == '\n')
            {
                let mut st = look.style.clone();
                st.color = *color;
                let line_text = ghost.lines().next().unwrap_or_default().to_owned();
                let g = fx.shaper.shape(Job::simple(line_text, st, None));
                fx.paint(
                    Shape::Text {
                        at: caret.min,
                        text: g,
                        color: None,
                    },
                    inside,
                );
            }
            let typing = out.changed || out.moved || out.pressed || !preedit.is_empty();
            let blind = !fx.input.focused;
            if typing || blind {
                state.caret_at = None;
            }
            let lit = if blind {
                false
            } else {
                let now = Instant::now();
                let since = now - *state.caret_at.get_or_insert(now);
                let phase = since.as_millis() as u64 % CARET_PERIOD;
                let edge = if phase < CARET_ON {
                    CARET_ON
                } else {
                    CARET_PERIOD
                };
                fx.out.repaint_after(Duration::from_millis(edge - phase));
                phase < CARET_ON
            };
            if lit {
                let room = Rect::from_min_max(inside.min - vec2(1.5, 0.0), inside.max);
                fx.paint(
                    Shape::Rect {
                        rect: caret,
                        corners: Corners::default(),
                        fill: look.cursor,
                    },
                    room.intersect(clip),
                );
            }
            fx.out.ime = Some(caret);
        } else {
            state.caret_at = None;
        }
        if key.is_empty() {
            if out.changed || out.moved || out.pressed {
                self.prompt
                    .buffer
                    .sync_state(&f.text, f.anchor, f.cursor, f.export_history());
                self.prompt.synced_draft = f.text.clone();
            }
        } else if let Some(state) = self.view.edits.get_mut(key) {
            state.history = std::mem::take(&mut f.history);
            state.last_text = Some(f.text.clone());
        }
        out
    }

    pub(crate) fn undo_focused_field(&mut self) -> bool {
        self.edit_focused_field(Field::undo)
    }

    pub(crate) fn redo_focused_field(&mut self) -> bool {
        self.edit_focused_field(Field::redo)
    }

    fn edit_focused_field(&mut self, op: impl FnOnce(&mut Field) -> bool) -> bool {
        let Some(id) = self.view.input_focus.clone() else {
            return false;
        };
        let Some(buf) = self.view.inputs.get(&id) else {
            return false;
        };
        let mut f = Field::new(buf.text.clone(), buf.anchor, buf.cursor);
        {
            let state = self.view.edits.entry(id.clone()).or_default();
            if state.last_text.as_deref() == Some(&f.text) {
                f.history = std::mem::take(&mut state.history);
            } else {
                state.history = FieldHistory::default();
            }
        }
        let changed = op(&mut f);
        if let Some(state) = self.view.edits.get_mut(&id) {
            state.history = std::mem::take(&mut f.history);
            state.last_text = Some(f.text.clone());
        }
        if changed {
            if let Some(buf) = self.view.inputs.get_mut(&id) {
                (buf.anchor, buf.cursor) = (f.anchor, f.cursor);
                super::remember_text(buf, f.text);
            }
            self.view.invalidate();
        }
        changed
    }

    fn field_shape(
        &self,
        fx: &Fx,
        f: &Field,
        look: &Look,
        width: f32,
        preedit: &str,
    ) -> Arc<Shaped> {
        let text: String = if look.password {
            "•".repeat(f.len())
        } else {
            f.text.clone()
        };
        let cursor = f.cursor.min(text.chars().count());
        let mut job = Job {
            text: String::new(),
            runs: Vec::new(),
            wrap: look.multiline.then_some(width.max(1.0)),
            ellipsis: false,
            align: crate::node::TextAlign::Left,
            box_width: None,
        };
        let chars: Vec<char> = text.chars().collect();
        let mut style_of: Vec<usize> = vec![usize::MAX; chars.len()];
        for (k, (a, b, _)) in look.marks.iter().enumerate() {
            let (a, b) = ((*a).min(chars.len()), (*b).min(chars.len()));
            if a < b {
                style_of[a..b].fill(k);
            }
        }
        let style = |k: usize| {
            if k == usize::MAX {
                look.style.clone()
            } else {
                look.marks[k].2.clone()
            }
        };
        let mut i = 0;
        while i <= chars.len() {
            if i == cursor && !preedit.is_empty() {
                let mut st = look.style.clone();
                st.underline = true;
                job.append(preedit, st);
            }
            if i == chars.len() {
                break;
            }
            let k = style_of[i];
            let mut j = i;
            while j < chars.len()
                && style_of[j] == k
                && !(j > i && j == cursor && !preedit.is_empty())
            {
                j += 1;
            }
            let run: String = chars[i..j].iter().collect();
            job.append(&run, style(k));
            i = j;
        }
        if job.runs.is_empty() {
            job.append("", look.style.clone());
        }
        fx.shaper.shape(job)
    }

    fn field_event(
        &mut self,
        fx: &mut Fx,
        f: &mut Field,
        ev: Event,
        look: &Look,
        out: &mut Outcome,
    ) {
        let edit = !look.read_only;
        match ev {
            Event::Text(t) if edit => {
                if !look.multiline && t.contains('\n') {
                    f.insert_typing(&t.replace('\n', " "));
                } else {
                    f.insert_typing(&t);
                }
                self.view.preedit.clear();
                out.changed = true;
            }
            Event::Paste(t) if edit => {
                let t = if look.multiline {
                    t
                } else {
                    t.replace('\n', " ")
                };
                f.insert(&t);
                out.changed = true;
            }
            Event::Preedit(t) => self.view.preedit = t,
            Event::Key {
                key,
                pressed: true,
                mods,
                ..
            } => self.field_key(fx, f, key, mods, look, out),
            _ => {}
        }
    }

    fn field_key(
        &mut self,
        fx: &mut Fx,
        f: &mut Field,
        key: Key,
        m: Modifiers,
        look: &Look,
        out: &mut Outcome,
    ) {
        let edit = !look.read_only;
        let word = m.ctrl || m.alt;
        let shift = m.shift;
        match key {
            Key::ArrowLeft => {
                let to = match (f.selection(), shift, word) {
                    (Some((a, _)), false, false) => a,
                    (_, _, true) => f.word_back(f.cursor),
                    _ => f.cursor.saturating_sub(1),
                };
                f.go(to, shift);
            }
            Key::ArrowRight => {
                let to = match (f.selection(), shift, word) {
                    (Some((_, b)), false, false) => b,
                    (_, _, true) => f.word_forward(f.cursor),
                    _ => f.cursor + 1,
                };
                f.go(to, shift);
            }
            Key::ArrowUp | Key::ArrowDown if look.multiline => {
                let start = f.line_start(f.cursor);
                let col = f.cursor - start;
                let to = if key == Key::ArrowUp {
                    if start == 0 {
                        0
                    } else {
                        let prev = f.line_start(start - 1);
                        (prev + col).min(start - 1)
                    }
                } else {
                    let end = f.line_end(f.cursor);
                    if end >= f.len() {
                        f.len()
                    } else {
                        let next = end + 1;
                        (next + col).min(f.line_end(next))
                    }
                };
                f.go(to, shift);
            }
            Key::Home => {
                let to = if m.ctrl { 0 } else { f.line_start(f.cursor) };
                f.go(to, shift);
            }
            Key::End => {
                let to = if m.ctrl {
                    f.len()
                } else {
                    f.line_end(f.cursor)
                };
                f.go(to, shift);
            }
            Key::Backspace if edit => {
                if f.delete_selection() {
                    out.changed = true;
                } else if f.cursor > 0 {
                    let from = if word {
                        f.word_back(f.cursor)
                    } else {
                        f.cursor - 1
                    };
                    f.replace(from, f.cursor, "");
                    out.changed = true;
                }
            }
            Key::Delete if edit => {
                if f.delete_selection() {
                    out.changed = true;
                } else if f.cursor < f.len() {
                    let to = if word {
                        f.word_forward(f.cursor)
                    } else {
                        f.cursor + 1
                    };
                    f.replace(f.cursor, to, "");
                    out.changed = true;
                }
            }
            Key::Enter => {
                let newline = look.multiline
                    && if look.enter_newline {
                        !m.command()
                    } else {
                        shift
                    };
                if newline && edit {
                    f.insert("\n");
                    out.changed = true;
                } else if !look.multiline || m.command() {
                    out.submitted = true;
                }
            }
            Key::Escape => out.escaped = true,
            Key::Tab => out.tabbed = Some(!shift),
            Key::Char('a') if m.command() => {
                (f.anchor, f.cursor) = (0, f.len());
                f.break_typing();
            }
            Key::Char('c') if m.command() && !look.password => {
                if let Some(t) = f.selected_text() {
                    fx.out.copy = Some(t);
                }
            }
            Key::Char('x') if m.command() && !look.password && edit => {
                if let Some(t) = f.selected_text() {
                    fx.out.copy = Some(t);
                    f.delete_selection();
                    out.changed = true;
                }
            }
            Key::Char('z' | 'Z') if m.command() && !m.alt && edit => {
                let changed = if m.shift { f.redo() } else { f.undo() };
                if changed {
                    out.changed = true;
                }
            }
            Key::Char('y' | 'Y')
                if m.ctrl && !cfg!(target_os = "macos") && !m.shift && !m.alt && edit =>
            {
                if f.redo() {
                    out.changed = true;
                }
            }
            _ if edit => {
                let ctx = if self.view.trap.is_some() && self.context() != Context::Popup {
                    Context::Main
                } else {
                    self.context()
                };
                match self.lua.keymaps.lookup(&ctx, &[bone_key(key, m)]).action {
                    Some(Action::Builtin(Builtin::Undo)) if f.undo() => out.changed = true,
                    Some(Action::Builtin(Builtin::Redo)) if f.redo() => out.changed = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_undo_groups_typing_and_clears_redo_on_new_edit() {
        let mut f = Field::default();
        for ch in ["h", "e", "l", "l", "o"] {
            f.insert_typing(ch);
        }
        assert_eq!(f.text, "hello");
        assert_eq!(f.cursor, 5);

        assert!(f.undo());
        assert_eq!(f.text, "");
        assert_eq!(f.cursor, 0);
        assert!(!f.undo());

        assert!(f.redo());
        assert_eq!(f.text, "hello");
        assert_eq!(f.cursor, 5);
        assert!(!f.redo());

        f.insert_typing(" ");
        f.insert_typing("world");
        assert_eq!(f.text, "hello world");
        assert!(f.undo());
        assert_eq!(f.text, "hello ");

        f.insert_typing("!");
        assert!(!f.redo());
        assert_eq!(f.text, "hello !");
    }

    #[test]
    fn field_select_all_delete_paste_and_cursor_restore() {
        let mut f = Field::default();
        f.insert_typing("hello");
        (f.anchor, f.cursor) = (0, f.len());
        f.break_typing();
        assert!(f.delete_selection());
        assert_eq!(f.text, "");

        assert!(f.undo());
        assert_eq!(f.text, "hello");
        assert_eq!(f.cursor, 5);
        assert_eq!(f.selection(), None);

        f.go(2, false);
        f.insert("XYZ");
        assert_eq!(f.text, "heXYZllo");
        assert!(f.undo());
        assert_eq!(f.text, "hello");
        assert_eq!(f.cursor, 2);

        for i in 0..250 {
            f.insert(&format!("x{i}"));
        }
        let mut count = 0;
        while f.undo() {
            count += 1;
        }
        assert_eq!(count, MAX_HISTORY);
    }
}

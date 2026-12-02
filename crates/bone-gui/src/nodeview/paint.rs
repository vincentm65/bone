use std::collections::HashMap;

use bone_ui::lua::Host;

use crate::Gui;
use crate::backend::interact::Sense;
use crate::backend::text::Job;
use crate::backend::{Button, Rect, Shape, pos, vec2};
use crate::flex::Placed;
use crate::node::{self, Colors, Corners, Input, Kind, Overflow, Rgba, ScrollbarShow, TextAlign};

use super::edit::{Field, Look};
use super::shapes::{cursor_icon, draw_border};
use super::{
    Arg, Focusable, Fonts, Frame, Fx, Hit, TextEndpoint, TextRun, TextSelection, Tween, needs_key,
};

const SELECTION: Rgba = Rgba(0x2a, 0x3f, 0x55, 0xff);

impl Gui {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        &mut self,
        fx: &mut Fx,
        fonts: &Fonts,
        p: &Placed,
        clip: Rect,
        path: u64,
        listed: Option<&str>,
        lists: &HashMap<String, (usize, Vec<Placed>)>,
        frame: &mut Frame,
        tint: Option<Rgba>,
    ) {
        let r = Rect::from(p.rect);
        let s = &p.node.style;
        let h = &p.node.handlers;
        let key = if let Some(id) = listed {
            id.to_owned()
        } else if let Some(id) = &p.node.id {
            id.clone()
        } else if needs_key(p) {
            format!("@{path:x}")
        } else {
            String::new()
        };
        let outer_clip = clip;
        let eased = s.transition.is_some_and(|t| t.height);
        let clip = if s.clips() || eased {
            clip.intersect(r)
        } else {
            clip
        };
        if s.block_input {
            frame.scope_count += 1;
            frame.scopes.push(frame.scope_count);
            frame.trap = Some(frame.scope_count);
        }

        let visible = r.intersect(clip);
        if s.block_input && visible.is_positive() {
            self.view
                .pointer
                .sense(&format!("block:{key}"), visible, Sense::Drag);
            // A blocking layer (modal, dropdown, context menu) intercepts pointer
            // input from everything painted underneath it, so drop any underlying
            // tooltip or hover state before painting its children.
            frame.tooltip = None;
            frame.hover.clear();
        }
        if let Some(id) = p.node.id.as_deref() {
            frame.leaves.push((id.to_owned(), r));
        }
        if let Some(area) = s.window_control
            && visible.is_positive()
        {
            fx.out.controls.push((area, visible));
        }
        let (mut hovered, mut pressed, mut sensed, mut direct_hover, mut by_child) =
            (false, false, false, false, false);
        let styled = s.hover.is_some() || s.active.is_some() || s.focus.is_some();
        let input = matches!(p.node.kind, Kind::TextInput(_));
        if let (true, Some(f)) = (input, h.key) {
            frame.input_keys.insert(key.clone(), f);
        }
        let wants_focus =
            !input && (s.focusable == Some(true) || h.key.is_some() || s.focus.is_some());
        let focusable = !input && s.focusable.unwrap_or(wants_focus || h.click.is_some());
        if focusable && visible.is_positive() {
            frame.focusables.push(Focusable {
                key: key.clone(),
                on_key: h.key,
                click: h.click,
                scope: frame.scopes.last().copied(),
                autofocus: s.autofocus,
                key_guard: s.key_guard,
            });
        }
        // The composer: its prompt takes its place in tab's ring here, before
        // the controls inside it.
        if p.node.id.as_deref() == Some("prompt") && visible.is_positive() {
            frame.prompt_at = Some(frame.focusables.len());
        }
        let focused = self.view.focused.as_deref() == Some(&key);
        if (h.any() || s.cursor.is_some() || styled || s.tooltip.is_some() || wants_focus)
            && visible.is_positive()
        {
            let sense = if h.drag.is_some() {
                Sense::Drag
            } else if h.clicks() || wants_focus || s.active.is_some() {
                Sense::Click
            } else {
                Sense::Hover
            };
            let resp = self
                .view
                .pointer
                .sense(&format!("node:{key}"), visible, sense);
            sensed = true;
            let pointer = &self.view.pointer;
            direct_hover = resp.hovered;
            by_child = !direct_hover && self.view.hover.contains(&key) && resp.contains_pointer;
            hovered = direct_hover || by_child;
            let quiet = self.view.mouse_taken != super::MouseTaken::No;
            pressed = resp.pressed_on && pointer.is_down(Button::Primary) && !quiet;
            if hovered {
                if let Some(icon) = s.cursor.as_deref().and_then(cursor_icon) {
                    fx.out.cursor = icon;
                }
                if direct_hover {
                    frame.hover.insert(key.clone());
                }
                if wants_focus && pointer.primary_pressed() {
                    frame.press_focus = Some(key.clone());
                }
                if let Some(tip) = &s.tooltip {
                    frame.tooltip = Some((key.clone(), tip.clone()));
                }
            }
            let at_pointer = |q: Option<crate::backend::Pos>| {
                q.map_or(Arg::Pos { x: 0.0, y: 0.0 }, |q| Arg::Pos {
                    x: q.x - r.min.x,
                    y: q.y - r.min.y,
                })
            };
            let pos = at_pointer(pointer.pos);
            let was = self.view.pressed.contains(&key) && !quiet;
            let clicked = resp.clicked && !quiet;
            if pressed {
                frame.pressed.insert(key.clone());
                if let (Some(f), false) = (h.press, was) {
                    frame.events.push((f, pos.clone()));
                }
            } else if (was || clicked)
                && let (Some(f), false) = (h.press, was)
            {
                frame.events.push((f, pos.clone()));
            }
            if let (Some(f), true) = (h.drag, (resp.dragged || resp.drag_released) && !quiet)
                && pointer.delta != crate::backend::Vec2::ZERO
                && let Some(q) = pointer.pos
            {
                frame.events.push((f, Arg::Pos { x: q.x, y: q.y }));
            }
            if !pressed
                && (was || clicked)
                && let Some(f) = h.release
            {
                frame.events.push((f, pos.clone()));
            }
            let at = at_pointer(resp.pointer);
            if let (Some(f), true) = (h.click, clicked) {
                frame.events.push((f, at.clone()));
            }
            if let (Some(f), true) = (h.double_click, resp.double_clicked && !quiet) {
                frame.events.push((f, at.clone()));
            }
            if let (Some(f), true) = (h.secondary, resp.secondary_clicked && !quiet) {
                frame.events.push((f, at.clone()));
            }
            if let (Some(f), true) = (h.middle, resp.middle_clicked && !quiet) {
                frame.events.push((f, at));
            }
        }

        let hover_before = frame.hover.len();
        let group = frame.group_hover;
        if sensed {
            frame.group_hover = hovered;
        }

        let mut bg = s.bg;
        let mut gradient = s.gradient.as_ref();
        let mut border_color = s.border_color;
        let mut shadows = &s.shadows;
        let mut opacity = s.opacity;
        let mut tint = tint;
        for state in [
            group.then_some(&s.group_hover),
            hovered.then_some(&s.hover),
            focused.then_some(&s.focus),
            pressed.then_some(&s.active),
        ]
        .into_iter()
        .flatten()
        .flatten()
        {
            if state.bg.is_some() || state.gradient.is_some() {
                (bg, gradient) = (state.bg, state.gradient.as_ref());
            }
            border_color = state.border_color.or(border_color);
            shadows = state.shadows.as_ref().unwrap_or(shadows);
            opacity = state.opacity.or(opacity);
            tint = state.color.or(tint);
        }
        let own_border = border_color.is_some();
        let mut bg_rgba = bg;
        if let Some(tr) = s.transition {
            bg_rgba = self.fade_color(fx, frame, &key, "bg", bg, &tr);
            border_color = self.fade_color(fx, frame, &key, "border", border_color, &tr);
            let o = self.fade(
                fx,
                frame,
                &key,
                "opacity",
                [opacity.unwrap_or(1.0), 0.0, 0.0, 0.0],
                &tr,
            );
            opacity = Some(o[0]);
        }
        let bg = bg_rgba;
        let previous_opacity = fx.opacity;
        if let Some(o) = opacity {
            fx.opacity = previous_opacity * o.clamp(0.0, 1.0);
        }
        let previous_offset = fx.offset;
        if let Some(tr) = s
            .transition
            .filter(|t| t.enter && t.enter_offset != (0.0, 0.0))
        {
            let o = self.fade(fx, frame, &key, "offset", [0.0; 4], &tr);
            fx.offset = previous_offset + vec2(o[0], o[1]);
        }

        let corners = s.radius;
        for sh in shadows {
            fx.paint(
                Shape::Shadow {
                    rect: r,
                    corners,
                    offset: vec2(sh.dx, sh.dy),
                    blur: sh.blur.max(0.0),
                    spread: sh.spread.max(0.0),
                    color: sh.color,
                },
                outer_clip,
            );
        }
        if let Some(g) = gradient {
            fx.paint(
                Shape::Gradient {
                    rect: r,
                    corners,
                    gradient: g.clone(),
                },
                clip,
            );
        } else if let Some(bg) = bg {
            fx.paint(
                Shape::Rect {
                    rect: r,
                    corners,
                    fill: bg,
                },
                clip,
            );
        }
        if (s.border.top > 0.0
            || s.border.right > 0.0
            || s.border.bottom > 0.0
            || s.border.left > 0.0)
            && (border_color.is_some() || !own_border)
        {
            let c = border_color.unwrap_or(Rgba(0xa0, 0xa0, 0xa0, 0xff));
            draw_border(fx, clip, r, corners, s.border, s.border_style, c);
        }
        if let Some(o) = s.outline {
            fx.paint(
                Shape::Stroke {
                    rect: r.expand(o.offset),
                    corners,
                    width: o.width,
                    color: o.color,
                    outside: true,
                },
                outer_clip,
            );
        }
        if focused && self.view.focus_visible && s.focus.is_none() {
            let c = (self.group("FocusRing", false))
                .or_else(|| self.group("Accent", false))
                .unwrap_or(Rgba(0xc8, 0xdc, 0xf5, 0xff));
            fx.paint(
                Shape::Stroke {
                    rect: r.expand(2.0),
                    corners,
                    width: 2.0,
                    color: c,
                    outside: true,
                },
                outer_clip,
            );
        }
        if (s.overflow == Overflow::Scroll || h.scroll.is_some()) && visible.is_positive() {
            frame.hits.push(Hit {
                rect: visible,
                scroll: (s.overflow == Overflow::Scroll)
                    .then(|| p.node.id.clone())
                    .flatten(),
                sideways: s.direction == crate::node::Direction::Row,
                on_scroll: h.scroll,
                scope: frame.scopes.last().copied(),
            });
        }

        let pad = &s.padding;
        let inner = Rect::from_min_max(
            r.min + vec2(pad.left + s.border.left, pad.top + s.border.top),
            r.max - vec2(pad.right + s.border.right, pad.bottom + s.border.bottom),
        );
        match &p.node.kind {
            Kind::Text(t)
                if clip.intersects(
                    inner.expand(t.shadow.map_or(0.0, |s| s.dx.abs().max(s.dy.abs()))),
                ) =>
            {
                let width = (t.wrap || t.ellipsis).then_some(inner.width());
                let _span = crate::profile::Span::start("text-paint");
                let mut job = fonts.job(t, width);
                if t.align != TextAlign::Left {
                    job.box_width = Some(inner.width());
                }
                let galley = fonts.shaper.shape(job);
                drop(_span);
                let text_clip = if galley.size.x > inner.width() + 0.5 {
                    Rect::from_min_max(
                        pos(inner.min.x.max(clip.min.x), clip.min.y),
                        pos(inner.max.x.min(clip.max.x), clip.max.y),
                    )
                } else {
                    clip
                };
                let at = inner.min;
                if t.selectable && !t.ellipsis && clip.intersects(inner) {
                    let k = if key.is_empty() {
                        format!("@{path:x}")
                    } else {
                        key.clone()
                    };
                    if let Some(sel) = &self.view.text_selection
                        && let Some(&(a, b)) = sel.ranges.get(&k)
                        && a < b
                    {
                        let color = self.group("TextSelection", true).unwrap_or(SELECTION);
                        for rr in galley.range_rects(a, b) {
                            fx.paint(
                                Shape::Rect {
                                    rect: rr.translate(at.to_vec2()),
                                    corners: Corners::default(),
                                    fill: color,
                                },
                                text_clip,
                            );
                        }
                    }
                    frame.texts.push((k, at, galley.clone()));
                }
                if let Some(sh) = t.shadow {
                    fx.paint(
                        Shape::Text {
                            at: at + vec2(sh.dx, sh.dy),
                            text: galley.clone(),
                            color: Some(sh.color),
                        },
                        text_clip,
                    );
                }
                fx.paint(
                    Shape::Text {
                        at,
                        text: galley,
                        color: tint,
                    },
                    text_clip,
                );
            }
            Kind::Text(_) => {}
            Kind::Input(i) => self.input_ui(fx, fonts, i, inner, clip, frame),
            Kind::TextInput(t) => self.text_input_ui(fx, fonts, t, inner, clip, frame),
            Kind::Canvas(c) => {
                if visible.is_positive() && self.canvas_ui(fx, clip, r, &key, c.draw, c.fps) {
                    fx.out
                        .repaint_after(std::time::Duration::from_secs_f32(1.0 / c.fps));
                }
            }
            Kind::Image(i) => {
                if visible.is_positive() {
                    self.image_ui(fx, clip, inner, corners, i);
                }
            }
            Kind::Box => {
                for (n, c) in p.children.iter().enumerate() {
                    let child = path
                        .wrapping_mul(0x517cc1b727220a95)
                        .wrapping_add(n as u64 + 1);
                    self.paint(fx, fonts, c, clip, child, None, lists, frame, tint);
                }
                if let (Overflow::Scroll, Some(id)) = (s.overflow, &p.node.id) {
                    self.scrollbar(fx, clip, id, p);
                }
            }
            Kind::List(l) => {
                if let Some(id) = &p.node.id {
                    if let Some((first, items)) = lists.get(id) {
                        for (n, c) in items.iter().enumerate() {
                            let at = path
                                .wrapping_mul(0x517cc1b727220a95)
                                .wrapping_add((first + n) as u64 + 1);
                            let key = format!("{id}:{}/{}", l.key, first + n);
                            self.paint(fx, fonts, c, clip, at, Some(&key), lists, frame, tint);
                        }
                    }
                    self.scrollbar(fx, clip, id, p);
                }
            }
        }
        fx.opacity = previous_opacity;
        fx.offset = previous_offset;
        frame.group_hover = group;
        if sensed && !direct_hover {
            if frame.hover.len() > hover_before {
                hovered = true;
                frame.hover.insert(key.clone());
                if !by_child {
                    fx.out.repaint();
                }
            } else if by_child {
                hovered = false;
                fx.out.repaint();
            }
        }
        if let (Some(f), true) = (h.hover, sensed) {
            let was = self.view.hover.contains(&key);
            if hovered != was {
                frame.events.push((f, Arg::Bool(hovered)));
            }
        }
        if s.block_input {
            frame.scopes.pop();
        }
    }

    fn fade(
        &mut self,
        fx: &mut Fx,
        frame: &mut Frame,
        key: &str,
        prop: &str,
        value: [f32; 4],
        tr: &node::Transition,
    ) -> [f32; 4] {
        let id = format!("{key}#{prop}");
        frame.tweened.insert(id.clone());
        let now = std::time::Instant::now();
        let start = match prop {
            "opacity" if tr.enter => Some([0.0; 4]),
            "offset" if tr.enter => Some([tr.enter_offset.0, tr.enter_offset.1, 0.0, 0.0]),
            _ => None,
        };
        let (from, at) = match start {
            Some(from) => {
                let frame = std::time::Duration::from_millis(16);
                (from, now.checked_sub(frame).unwrap_or(now))
            }
            None => (value, now),
        };
        let tween = self.view.tweens.entry(id).or_insert(Tween {
            from,
            to: value,
            at,
        });
        let progress = |t: &Tween| {
            let span = (tr.duration_ms / 1000.0).max(0.001);
            tr.easing.at(now.duration_since(t.at).as_secs_f32() / span)
        };
        let mix =
            |t: &Tween, k: f32| std::array::from_fn(|i| t.from[i] + (t.to[i] - t.from[i]) * k);
        if tween.to != value {
            tween.from = mix(tween, progress(tween));
            tween.to = value;
            tween.at = now;
        }
        let k = progress(tween);
        if k < 1.0 {
            fx.out.repaint_after(std::time::Duration::from_millis(16));
        }
        mix(tween, k)
    }

    fn fade_color(
        &mut self,
        fx: &mut Fx,
        frame: &mut Frame,
        key: &str,
        prop: &str,
        color: Option<Rgba>,
        tr: &node::Transition,
    ) -> Option<Rgba> {
        let id = format!("{key}#{prop}");
        let seen = self.view.tweens.contains_key(&id);
        let target = match (color, seen) {
            (Some(c), _) => {
                let a = c.3 as f32 / 255.0;
                [c.0 as f32 * a, c.1 as f32 * a, c.2 as f32 * a, c.3 as f32]
            }
            (None, true) => [0.0; 4],
            (None, false) => return None,
        };
        let v = self.fade(fx, frame, key, prop, target, tr);
        if v[3] <= 0.5 {
            return None;
        }
        let a = v[3] / 255.0;
        let channel = |x: f32| (x / a).round().clamp(0.0, 255.0) as u8;
        Some(Rgba(
            channel(v[0]),
            channel(v[1]),
            channel(v[2]),
            v[3].round() as u8,
        ))
    }

    fn scrollbar(&mut self, fx: &mut Fx, clip: Rect, id: &str, p: &Placed) {
        let style = p.node.style.scrollbar;
        let Some(s) = self.view.scroll.get(id).filter(|s| s.max > 0.0) else {
            return;
        };
        let rect = Rect::from(p.rect);
        let dragging = s.grab.is_some();
        match style.show {
            ScrollbarShow::Hidden => return,
            ScrollbarShow::Hover => {
                if !dragging && !self.view.pointer.pos.is_some_and(|q| rect.contains(q)) {
                    return;
                }
            }
            ScrollbarShow::Auto => {}
        }
        let view = Rect::from(p.inner);
        let sideways = p.node.style.direction == crate::node::Direction::Row;
        let (max, viewport) = (s.max, s.viewport);
        let total = viewport + max;
        let (lo, span) = if sideways {
            (view.min.x, view.width())
        } else {
            (view.min.y, view.height())
        };
        let len = (span * viewport / total).max(24.0);
        let room = (span - len).max(1.0);
        let thumb_at = |offset: f32| lo + room * (offset / max);
        let bar_at = |start: f32| {
            if sideways {
                Rect::from_min_size(
                    pos(start, view.max.y - style.width - style.inset),
                    vec2(len, style.width),
                )
            } else {
                Rect::from_min_size(
                    pos(rect.max.x - style.width - style.inset, start),
                    vec2(style.width, len),
                )
            }
        };
        let mut offset = s.offset;
        let grab = style.width.max(12.0);
        let track = if sideways {
            Rect::from_min_max(pos(view.min.x, view.max.y - grab), view.max)
        } else {
            Rect::from_min_max(
                pos(rect.max.x - grab - style.inset, view.min.y),
                pos(rect.max.x - style.inset, view.max.y),
            )
        };
        let resp = (self.view.pointer).sense(
            &format!("scrollbar:{id}"),
            track.intersect(clip),
            Sense::Drag,
        );
        let along = |q: crate::backend::Pos| if sideways { q.x } else { q.y };
        let mut held = s.grab;
        if resp.press_started
            && let Some(q) = resp.pointer
        {
            let start = thumb_at(offset);
            let hold = if (start..=start + len).contains(&along(q)) {
                along(q) - start
            } else {
                len / 2.0
            };
            let offset_at_pointer = ((along(q) - hold - lo) / room * max).clamp(0.0, max);
            held = Some([along(q), offset_at_pointer, max, room]);
            offset = offset_at_pointer;
        }
        if let Some([start_pos, start_offset, start_max, start_room]) = held {
            if let Some(q) = self.view.pointer.pos {
                offset = (start_offset + (along(q) - start_pos) / start_room.max(1.0) * start_max)
                    .clamp(0.0, max);
            }
            if !self.view.pointer.is_down(Button::Primary) {
                held = None;
            }
        }
        let changed = self.view.scroll.get(id).is_some_and(|s| offset != s.offset);
        if let Some(s) = self.view.scroll.get_mut(id) {
            if changed {
                s.offset = offset;
                s.target = None;
            }
            s.grab = held;
            s.dragging = held.is_some();
        }
        if changed {
            fx.out.repaint();
        }
        let corners = Corners {
            tl: style.radius,
            tr: style.radius,
            br: style.radius,
            bl: style.radius,
        };
        fx.paint(
            Shape::Rect {
                rect: bar_at(thumb_at(offset)),
                corners,
                fill: style.color,
            },
            clip,
        );
    }

    fn text_input_ui(
        &mut self,
        fx: &mut Fx,
        fonts: &Fonts,
        t: &node::TextInput,
        area: Rect,
        clip: Rect,
        frame: &mut Frame,
    ) {
        if !clip.intersects(area) {
            return;
        }
        let key = t.id.clone();
        let vs = &mut self.view;
        let buf = vs.inputs.entry(key.clone()).or_default();
        if let Some(v) = t.value.as_ref().filter(|v| buf.pushed.as_ref() != Some(*v)) {
            super::push_text(buf, v.clone());
        }
        if vs.focus_request.as_deref() == Some(&key)
            || (t.focus && vs.focused_once.insert(key.clone()))
        {
            (vs.focus_request, vs.focused) = (None, None);
            vs.input_focus = Some(key.clone());
            if t.select {
                let n = buf.text.chars().count();
                (buf.anchor, buf.cursor) = (0, n);
            }
        }
        let has_keys = vs.input_focus.as_deref() == Some(&key);
        let mut field = Field::new(std::mem::take(&mut buf.text), buf.anchor, buf.cursor);
        let look = Look {
            style: fonts.field_style(&t.text),
            placeholder: &t.placeholder,
            placeholder_color: self
                .group("Placeholder", false)
                .unwrap_or(Rgba(0x66, 0x66, 0x66, 0xff)),
            selection: self.group("TextSelection", true).unwrap_or(SELECTION),
            cursor: (self.group("Cursor", false))
                .or_else(|| self.group("Normal", false))
                .unwrap_or(t.text.color),
            password: t.password,
            multiline: t.multiline,
            read_only: t.read_only,
            enter_newline: true,
            marks: Vec::new(),
            ghost: None,
        };
        let out = self.field_ui(fx, &key, area, clip, &mut field, has_keys, &look);
        let vs = &mut self.view;
        if out.pressed {
            frame.press_focus = None;
            frame.input_pressed = true;
            vs.input_focus = Some(key.clone());
            vs.focused = None;
        }
        let mut has_keys = vs.input_focus.as_deref() == Some(&key);
        if out.escaped || (out.submitted && !t.multiline) {
            vs.input_focus = None;
            has_keys = false;
        }
        if let Some(forward) = out.tabbed {
            vs.input_focus = None;
            has_keys = false;
            vs.move_focus(forward);
        }
        if has_keys {
            frame.input_focus = Some(key.clone());
        }
        if let (true, Some(f)) = (out.changed, t.on_change) {
            frame.events.push((f, Arg::Text(field.text.clone())));
        }
        if let (true, Some(f)) = (out.submitted, t.on_submit) {
            frame.events.push((f, Arg::Text(field.text.clone())));
        }
        if let Some(buf) = self.view.inputs.get_mut(&key) {
            (buf.anchor, buf.cursor) = (field.anchor, field.cursor);
            super::remember_text(buf, field.text);
        }
    }

    pub(crate) fn image_ui(
        &self,
        fx: &mut Fx,
        clip: Rect,
        area: Rect,
        corners: Corners,
        i: &node::Image,
    ) {
        use crate::node::Fit;
        use crate::preview::Pixels;
        match self.pixels(&i.source) {
            Pixels::Loading => {}
            Pixels::Failed(e) => {
                let st = crate::backend::RunStyle::plain(
                    crate::backend::Family::Sans,
                    12.0,
                    Rgba(0x99, 0x99, 0x99, 0xff),
                );
                let text = fx.shaper.shape(Job::simple(e, st, None));
                let at = area.center() - text.size * 0.5;
                fx.paint(
                    Shape::Text {
                        at,
                        text,
                        color: None,
                    },
                    clip,
                );
            }
            Pixels::Ready(picture) => {
                let size = picture.size();
                let scale_to = |target: crate::backend::Vec2, cover: bool| {
                    let k = (target.x / size.x, target.y / size.y);
                    let k = if cover { k.0.max(k.1) } else { k.0.min(k.1) };
                    size * k
                };
                let whole = Rect::from_min_max(pos(0.0, 0.0), pos(1.0, 1.0));
                let (rect, uv) = match i.fit {
                    Fit::Fill => (area, whole),
                    Fit::Contain => (
                        Rect::from_center_size(area.center(), scale_to(area.size(), false)),
                        whole,
                    ),
                    Fit::None => (Rect::from_center_size(area.center(), size), whole),
                    Fit::Cover => {
                        let drawn = scale_to(area.size(), true);
                        let (kx, ky) = (area.width() / drawn.x, area.height() / drawn.y);
                        let uv = Rect::from_center_size(pos(0.5, 0.5), vec2(kx, ky));
                        (area, uv)
                    }
                };
                fx.paint(
                    Shape::Image {
                        rect,
                        uv,
                        corners,
                        picture,
                    },
                    clip,
                );
            }
        }
    }

    fn input_ui(
        &mut self,
        fx: &mut Fx,
        fonts: &Fonts,
        i: &Input,
        area: Rect,
        clip: Rect,
        frame: &mut Frame,
    ) {
        if !clip.intersects(area) {
            return;
        }
        let style = fonts.field_style(&i.text);
        let hint = (self.group("Placeholder", false)).unwrap_or(Rgba(0x66, 0x66, 0x66, 0xff));
        let cols = self
            .view
            .cell
            .map_or(80, |(w, _)| (area.width() / w) as u16);
        let marks = self.prompt_marks(cols);
        let mut starts = vec![0];
        for line in self.draft.split('\n') {
            starts.push(starts.last().copied().unwrap_or(0) + line.chars().count() + 1);
        }
        let styled = (marks.ranges.iter())
            .filter_map(|m| {
                let start = *starts.get(m.row)?;
                let len = starts.get(m.row + 1).map_or(0, |e| e - start - 1);
                let (a, b) = (m.from.min(len), m.to.min(len));
                Some((start + a, start + b, self.mark_style(&m.hl, &style)))
            })
            .collect();
        let ghost = (marks.ghost.clone()).map(|g| {
            let color = self.group(&marks.ghost_hl, false).unwrap_or(hint);
            (g, color)
        });
        let look = Look {
            style: style.clone(),
            placeholder: &i.placeholder,
            placeholder_color: hint,
            selection: self.group("TextSelection", true).unwrap_or(SELECTION),
            cursor: (self.group("Cursor", false))
                .or_else(|| self.group("Normal", false))
                .unwrap_or(i.text.color),
            password: false,
            multiline: true,
            read_only: false,
            enter_newline: false,
            marks: styled,
            ghost,
        };
        let has_keys = self.view.focused_node().is_none() && self.view.input_focus.is_none();
        let mut field = Field::new(
            std::mem::take(&mut self.draft),
            self.prompt.anchor,
            self.prompt.cursor,
        );
        let out = self.field_ui(fx, "", area, clip, &mut field, has_keys, &look);
        self.draft = field.text;
        (self.prompt.anchor, self.prompt.cursor) = (field.anchor, field.cursor);
        if out.pressed {
            frame.press_focus = None;
            frame.input_pressed = true;
            self.view.input_focus = None;
        }
        if out.clicked && self.focused_panel().is_some() {
            let _ = bone_ui::lua::panels::focus_panel(self, None);
        }
        self.prompt_changed();
        if !self.marks_fresh() {
            fx.out.repaint();
        }
    }
}

impl Gui {
    fn mark_style(&self, hl: &str, base: &crate::backend::RunStyle) -> crate::backend::RunStyle {
        let s = self.style(hl);
        crate::backend::RunStyle {
            color: s.fg.unwrap_or(base.color),
            background: self.group(hl, true),
            italic: s.italic,
            underline: s.underline,
            ..base.clone()
        }
    }

    pub(in crate::nodeview) fn select_text(
        &mut self,
        fx: &mut Fx,
        texts: &[TextRun],
        hits: &[Hit],
    ) {
        let pointer = &self.view.pointer;
        let down = pointer.is_down(Button::Primary);
        if pointer.primary_pressed() {
            let had_selection = self.view.text_selection.take().is_some();
            if self.view.selection_text.take().is_some() || had_selection {
                fx.out.repaint();
            }
            self.view.selection_seen.clear();
            self.view.selection_seen_at.clear();
            self.view.selection_scroll = None;
            if let Some(p) = pointer.pos
                && self.view.mouse_taken == super::MouseTaken::No
                && let Some((k, at, t)) = texts
                    .iter()
                    .rev()
                    .find(|(_, at, t)| t.rect_at(*at).contains(p))
            {
                let i = t.index_at(pos(p.x - at.x, p.y - at.y));
                let ep = TextEndpoint {
                    key: k.clone(),
                    index: i,
                };
                self.view.text_selection = Some(TextSelection {
                    anchor: ep.clone(),
                    head: ep,
                    selecting: down,
                    ranges: HashMap::new(),
                });
                self.view.selection_seen = texts.to_vec();
                self.view.selection_scroll = (hits.iter().rev())
                    .filter(|h| !h.sideways && h.rect.contains(p))
                    .find_map(|h| {
                        let id = h.scroll.clone()?;
                        let offset = self.view.scroll.get(&id).map_or(0.0, |s| s.offset);
                        Some((id, h.rect, offset))
                    });
            }
            return;
        }
        let Some(p) = pointer.pos else {
            if !down && let Some(sel) = &mut self.view.text_selection {
                sel.selecting = false;
                self.view.selection_seen = Vec::new();
                self.view.selection_scroll = None;
            }
            return;
        };
        let Some(mut sel) = self.view.text_selection.take() else {
            return;
        };
        if sel.selecting {
            let mut p = p;
            let mut after = true;
            let texts_in: Vec<TextRun>;
            let mut hit_texts = texts;
            if let Some((id, rect, last)) = self.view.selection_scroll.clone() {
                // The area as laid out this frame (the window may have moved it).
                let rect = (hits.iter())
                    .find(|h| !h.sideways && h.scroll.as_deref() == Some(id.as_str()))
                    .map_or(rect, |h| h.rect);
                let past = if p.y < rect.min.y {
                    p.y - rect.min.y
                } else if p.y > rect.max.y {
                    p.y - rect.max.y
                } else {
                    0.0
                };
                if down
                    && past != 0.0
                    && let Some(s) = self.view.scroll.get_mut(&id)
                {
                    let speed = (past.abs() / 3.0 + 4.0).min(60.0);
                    let to = (s.offset + speed * past.signum()).clamp(0.0, s.max);
                    if to != s.offset {
                        s.offset = to;
                        s.target = None;
                        fx.out.repaint();
                    }
                    fx.out.repaint_after(std::time::Duration::from_millis(16));
                }
                // Runs new to the selection come in where the area moved:
                // after the known ones when it scrolled down (a jump to the
                // end too), before them when it scrolled up; when it did not
                // move, by where the pointer is.
                let offset = self.view.scroll.get(&id).map_or(last, |s| s.offset);
                after = if offset != last {
                    offset > last
                } else {
                    p.y >= (rect.min.y + rect.max.y) / 2.0
                };
                self.view.selection_scroll = Some((id, rect, offset));
                p.y =
                    p.y.clamp(rect.min.y + 1.0, (rect.max.y - 1.0).max(rect.min.y + 1.0));
                // Only the area's own runs can take the head; none showing
                // (a tall image, say) leaves it where it is.
                texts_in = (texts.iter())
                    .filter(|(_, at, t)| t.rect_at(*at).intersects(rect))
                    .cloned()
                    .collect();
                hit_texts = &texts_in;
            }
            merge_seen(
                &mut self.view.selection_seen,
                &mut self.view.selection_seen_at,
                texts,
                after,
            );
            if let Some((idx, char_idx)) = hit_test_text(hit_texts, p) {
                let head = TextEndpoint {
                    key: hit_texts[idx].0.clone(),
                    index: char_idx,
                };
                if let Some((ranges, text)) =
                    compute_text_selection(&self.view.selection_seen, &sel.anchor, &head)
                {
                    let changed = sel.head != head || sel.ranges != ranges;
                    sel.head = head;
                    sel.ranges = ranges;
                    self.view.selection_text = text;
                    if changed {
                        fx.out.repaint();
                    }
                }
            }
            if !down {
                sel.selecting = false;
                self.view.selection_seen = Vec::new();
                self.view.selection_scroll = None;
            }
        }
        self.view.text_selection = Some(sel);
    }

    pub(crate) fn selected_text(&self) -> Option<String> {
        self.view.text_selection.as_ref()?;
        self.view.selection_text.clone()
    }

    pub(in crate::nodeview) fn tooltip(&mut self, fx: &mut Fx, tip: Option<(String, String)>) {
        const DELAY: std::time::Duration = std::time::Duration::from_millis(500);
        let Some((key, text)) = tip else {
            self.view.tooltip_since = None;
            return;
        };
        let now = std::time::Instant::now();
        let since = match &self.view.tooltip_since {
            Some((k, at)) if *k == key && self.view.pointer.delta == crate::backend::Vec2::ZERO => {
                *at
            }
            Some((k, at)) if *k == key => *at,
            _ => {
                self.view.tooltip_since = Some((key, now));
                now
            }
        };
        if now.duration_since(since) < DELAY {
            fx.out.repaint_after(DELAY - now.duration_since(since));
            return;
        }
        let Some(p) = self.view.pointer.pos else {
            return;
        };
        let fg = self
            .group("Normal", false)
            .unwrap_or(Rgba(0xee, 0xee, 0xee, 0xff));
        let bg = (self.group("Panel", true))
            .or_else(|| self.group("Normal", true))
            .unwrap_or(Rgba(0x26, 0x26, 0x26, 0xff));
        let rule = self
            .group("WinSeparator", false)
            .unwrap_or(Rgba(0x2c, 0x2c, 0x2c, 0xff));
        let st = crate::backend::RunStyle::plain(crate::backend::Family::Sans, 13.0, fg);
        let shaped = fx.shaper.shape(Job::simple(text, st, Some(320.0)));
        let screen = fx.input.screen;
        let size = shaped.size + vec2(16.0, 10.0);
        let at = tooltip_position(screen, p, size);
        let card = Rect::from_min_size(at, size);
        let r = Corners {
            tl: 6.0,
            tr: 6.0,
            br: 6.0,
            bl: 6.0,
        };
        let opacity = std::mem::replace(&mut fx.opacity, 1.0);
        fx.paint(
            Shape::Shadow {
                rect: card,
                corners: r,
                offset: vec2(0.0, 4.0),
                blur: 12.0,
                spread: 0.0,
                color: Rgba(0, 0, 0, 90),
            },
            screen,
        );
        fx.paint(
            Shape::Rect {
                rect: card,
                corners: r,
                fill: bg,
            },
            screen,
        );
        fx.paint(
            Shape::Stroke {
                rect: card,
                corners: r,
                width: 1.0,
                color: rule,
                outside: false,
            },
            screen,
        );
        fx.paint(
            Shape::Text {
                at: at + vec2(8.0, 5.0),
                text: shaped,
                color: None,
            },
            screen,
        );
        fx.opacity = opacity;
    }
}

fn char_slice(s: &str, lo: usize, hi: usize) -> &str {
    if lo >= hi {
        return "";
    }
    let mut indices = s.char_indices().map(|(i, _)| i);
    let start = indices.nth(lo).unwrap_or(s.len());
    let end = indices.nth(hi - lo - 1).unwrap_or(s.len());
    &s[start..end]
}

fn hit_test_text(
    texts: &[(
        String,
        crate::backend::Pos,
        std::sync::Arc<crate::backend::Shaped>,
    )],
    p: crate::backend::Pos,
) -> Option<(usize, usize)> {
    if texts.is_empty() {
        return None;
    }
    if let Some((idx, (_, at, t))) = texts
        .iter()
        .enumerate()
        .rev()
        .find(|(_, (_, at, t))| t.rect_at(*at).contains(p))
    {
        return Some((idx, t.index_at(pos(p.x - at.x, p.y - at.y))));
    }
    let horiz_dist = |rect: Rect| -> f32 {
        if p.x < rect.min.x {
            rect.min.x - p.x
        } else if p.x > rect.max.x {
            p.x - rect.max.x
        } else {
            0.0
        }
    };
    if let Some((idx, (_, at, t))) = texts
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, (_, at, t))| {
            let rect = t.rect_at(*at);
            p.y >= rect.min.y && p.y <= rect.max.y
        })
        .min_by(|(_, (_, a_at, a_t)), (_, (_, b_at, b_t))| {
            let da = horiz_dist(a_t.rect_at(*a_at));
            let db = horiz_dist(b_t.rect_at(*b_at));
            da.total_cmp(&db)
        })
    {
        return Some((idx, t.index_at(pos(p.x - at.x, p.y - at.y))));
    }
    let (idx, (_, at, t)) =
        texts
            .iter()
            .enumerate()
            .min_by(|(_, (_, a_at, a_t)), (_, (_, b_at, b_t))| {
                let ra = a_t.rect_at(*a_at);
                let rb = b_t.rect_at(*b_at);
                let dya = if p.y < ra.min.y {
                    ra.min.y - p.y
                } else {
                    p.y - ra.max.y
                };
                let dyb = if p.y < rb.min.y {
                    rb.min.y - p.y
                } else {
                    p.y - rb.max.y
                };
                dya.total_cmp(&dyb)
                    .then_with(|| horiz_dist(ra).total_cmp(&horiz_dist(rb)))
            })?;
    let rect = t.rect_at(*at);
    let char_idx = if p.y < rect.min.y { 0 } else { t.char_count() };
    Some((idx, char_idx))
}

/// Merges this frame's visible text runs into the runs seen so far while
/// selecting, keeping document order. Runs that are no longer visible keep
/// their place. New runs that overlap nothing go after the known runs when
/// `after` (the area scrolled down), else before them. `at` is where each of
/// last frame's visible runs is in `seen`: while the same runs are shown
/// (most frames of a drag), they are refreshed in place, without going over
/// the whole document.
fn merge_seen(seen: &mut Vec<TextRun>, at: &mut Vec<usize>, visible: &[TextRun], after: bool) {
    let same = at.len() == visible.len()
        && (at.iter().zip(visible)).all(|(&i, v)| seen.get(i).is_some_and(|s| s.0 == v.0));
    if same {
        for (&i, v) in at.iter().zip(visible) {
            seen[i] = v.clone();
        }
        return;
    }
    merge_runs(seen, visible, after);
    let index: HashMap<&str, usize> = (seen.iter().enumerate())
        .map(|(i, (k, ..))| (k.as_str(), i))
        .collect();
    *at = (visible.iter())
        .filter_map(|v| index.get(v.0.as_str()).copied())
        .collect();
}

fn merge_runs(seen: &mut Vec<TextRun>, visible: &[TextRun], after: bool) {
    let index: HashMap<&str, usize> = (seen.iter().enumerate())
        .map(|(i, (k, ..))| (k.as_str(), i))
        .collect();
    let shown: std::collections::HashSet<&str> = visible.iter().map(|(k, ..)| k.as_str()).collect();
    let hidden = |r: &&TextRun| !shown.contains(r.0.as_str());
    let mut out: Vec<TextRun> = Vec::with_capacity(seen.len() + visible.len());
    let mut pending: Vec<&TextRun> = Vec::new();
    let mut cursor = 0;
    for v in visible {
        match index.get(v.0.as_str()) {
            Some(&j) if j >= cursor => {
                out.extend(seen[cursor..j].iter().filter(hidden).cloned());
                out.extend(pending.drain(..).cloned());
                out.push(v.clone());
                cursor = j + 1;
            }
            _ => pending.push(v),
        }
    }
    let rest: Vec<TextRun> = seen[cursor..].iter().filter(hidden).cloned().collect();
    if after {
        out.extend(rest);
        out.extend(pending.into_iter().cloned());
    } else {
        out.extend(pending.into_iter().cloned());
        out.extend(rest);
    }
    *seen = out;
}

type SelectionRanges = HashMap<String, (usize, usize)>;

fn compute_text_selection(
    texts: &[(
        String,
        crate::backend::Pos,
        std::sync::Arc<crate::backend::Shaped>,
    )],
    anchor: &TextEndpoint,
    head: &TextEndpoint,
) -> Option<(SelectionRanges, Option<String>)> {
    let ia = texts.iter().position(|(k, ..)| *k == anchor.key)?;
    let ih = texts.iter().position(|(k, ..)| *k == head.key)?;
    let mut ranges = HashMap::new();
    let text = if ia == ih {
        let t = &texts[ia].2;
        let len = t.char_count();
        let a = anchor.index.min(len);
        let b = head.index.min(len);
        let (lo, hi) = (a.min(b), a.max(b));
        if lo < hi {
            ranges.insert(anchor.key.clone(), (lo, hi));
            Some(char_slice(&t.text, lo, hi).to_owned())
        } else {
            None
        }
    } else {
        let (start_idx, start_char, end_idx, end_char) = if ia < ih {
            (ia, anchor.index, ih, head.index)
        } else {
            (ih, head.index, ia, anchor.index)
        };
        let mut parts: Vec<&str> = Vec::new();
        for (idx, (k, _, t)) in texts.iter().enumerate().take(end_idx + 1).skip(start_idx) {
            let len = t.char_count();
            let (lo, hi) = if idx == start_idx {
                (start_char.min(len), len)
            } else if idx == end_idx {
                (0, end_char.min(len))
            } else {
                (0, len)
            };
            if lo < hi {
                ranges.insert(k.clone(), (lo, hi));
            }
            if lo < hi {
                parts.push(char_slice(&t.text, lo, hi));
            }
        }
        while parts.first().is_some_and(|s| s.is_empty()) {
            parts.remove(0);
        }
        while parts.last().is_some_and(|s| s.is_empty()) {
            parts.pop();
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    };
    Some((ranges, text))
}

pub(in crate::nodeview) fn tooltip_position(
    screen: Rect,
    pointer: crate::backend::Pos,
    size: crate::backend::Vec2,
) -> crate::backend::Pos {
    const MARGIN: f32 = 8.0;
    const GAP_ABOVE: f32 = 8.0;
    const GAP_BELOW: f32 = 18.0;
    let min_x = screen.min.x + MARGIN;
    let max_x = (screen.max.x - MARGIN - size.x).max(min_x);
    let x = pointer.x.clamp(min_x, max_x);
    let min_y = screen.min.y + MARGIN;
    let max_y = (screen.max.y - MARGIN - size.y).max(min_y);
    let mut y = pointer.y - size.y - GAP_ABOVE;
    if y < min_y {
        y = pointer.y + GAP_BELOW;
    }
    let y = y.clamp(min_y, max_y);
    pos(x, y)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use bone_core::Core;
    use bone_core::scripting;
    use bone_server::Server;

    use super::*;
    use crate::backend::input::{Event, Key, Modifiers};
    use crate::backend::text::{Family, FixedShaper, Job, RunStyle, Shaper};
    use crate::node::Rgba;
    use crate::{GuiOptions, Headless};

    async fn test_gui(config: &Path, work: &Path) -> Headless {
        std::fs::write(
            config.join("core.lua"),
            r#"bone.config.providers.fake = { base_url = "http://127.0.0.1:9", model = "fake" }"#,
        )
        .unwrap();
        std::fs::write(config.join("gui-library"), "standard\n").unwrap();
        let loaded = scripting::load_with(config, &|_| None).unwrap();
        let server = Server::new(Arc::new(Core::from_loaded(loaded)));
        let opts = GuiOptions {
            cwd: work.to_string_lossy().into_owned(),
            reconnect: None,
            config_dir: Some(config.to_owned()),
        };
        Headless::start(server.connect_in_process(), opts, 800.0, 600.0)
            .await
            .unwrap()
    }

    #[test]
    fn tooltip_places_above_pointer_and_clamps_all_edges() {
        let screen = Rect::from_min_max(pos(0.0, 0.0), pos(800.0, 600.0));
        let size = vec2(120.0, 32.0);

        // Default: above pointer with gap, inside bounds.
        let p = pos(400.0, 300.0);
        let at = tooltip_position(screen, p, size);
        assert_eq!(at, pos(400.0, 260.0));
        assert!(at.y + size.y < p.y);

        // Near top edge: flips below pointer.
        let p_top = pos(400.0, 20.0);
        let at_top = tooltip_position(screen, p_top, size);
        assert_eq!(at_top, pos(400.0, 38.0));
        assert!(at_top.y > p_top.y);

        // Near left edge: clamped to left margin.
        let at_left = tooltip_position(screen, pos(2.0, 300.0), size);
        assert_eq!(at_left.x, 8.0);

        // Near right edge: clamped to right margin.
        let at_right = tooltip_position(screen, pos(790.0, 300.0), size);
        assert_eq!(at_right.x, 800.0 - 8.0 - 120.0);

        // Tiny screen near top: flips below then clamps to bottom margin.
        let tiny = Rect::from_min_max(pos(0.0, 0.0), pos(200.0, 60.0));
        let at_tiny = tooltip_position(tiny, pos(100.0, 10.0), size);
        assert!(at_tiny.x >= 8.0 && at_tiny.x + size.x <= 200.0 - 8.0);
        assert!(at_tiny.y >= 8.0 && at_tiny.y + size.y <= 60.0 - 8.0);
    }

    #[test]
    fn selection_keeps_runs_scrolled_out_of_view() {
        let st = RunStyle::plain(Family::Mono, 10.0, Rgba(0xff, 0xff, 0xff, 0xff));
        let run = |k: &str, s: &str| {
            (
                k.to_owned(),
                pos(0.0, 0.0),
                FixedShaper.shape(Job::simple(s.to_owned(), st.clone(), None)),
            )
        };
        let keys = |v: &[TextRun]| v.iter().map(|(k, ..)| k.clone()).collect::<Vec<_>>();
        // Scrolling down: earlier runs stay first, new ones follow.
        let mut seen = vec![run("s", "side"), run("c3", "three"), run("c4", "four")];
        let mut at = Vec::new();
        merge_seen(
            &mut seen,
            &mut at,
            &[run("s", "side"), run("c4", "four"), run("c5", "")],
            true,
        );
        assert_eq!(keys(&seen), ["s", "c3", "c4", "c5"]);
        assert_eq!(at, [0, 2, 3]);
        // The same runs again (text grown while streaming): refreshed in place.
        merge_seen(
            &mut seen,
            &mut at,
            &[run("s", "side"), run("c4", "four!"), run("c5", "")],
            true,
        );
        assert_eq!(keys(&seen), ["s", "c3", "c4", "c5"]);
        assert_eq!(seen[2].2.text, "four!");
        // Scrolling back up past the start: new runs go before the overlap.
        merge_seen(
            &mut seen,
            &mut at,
            &[run("s", "side"), run("c1", "one"), run("c3", "three")],
            false,
        );
        assert_eq!(keys(&seen), ["s", "c1", "c3", "c4", "c5"]);
        // The anchor (c1) is off screen now but the selection still resolves,
        // and the empty middle run adds no blank line.
        merge_seen(&mut seen, &mut at, &[run("c5", ""), run("c6", "six")], true);
        let (ranges, text) = compute_text_selection(
            &seen,
            &TextEndpoint {
                key: "c1".to_owned(),
                index: 0,
            },
            &TextEndpoint {
                key: "c6".to_owned(),
                index: 2,
            },
        )
        .unwrap();
        assert_eq!(text.as_deref(), Some("one\nthree\nfour!\nsi"));
        assert_eq!(ranges.get("c3"), Some(&(0, 5)));
        assert!(!ranges.contains_key("c5"));
    }

    #[test]
    fn compute_and_hit_test_multi_block_selection() {
        let st = RunStyle::plain(Family::Mono, 10.0, Rgba(0xff, 0xff, 0xff, 0xff));
        let shaped = |s: &str| FixedShaper.shape(Job::simple(s.to_owned(), st.clone(), None));
        let texts = vec![
            ("b0".to_owned(), pos(10.0, 10.0), shaped("alpha")),
            ("b1".to_owned(), pos(10.0, 40.0), shaped("beta")),
            ("b2".to_owned(), pos(10.0, 70.0), shaped("gamma")),
        ];

        // Forward multi-block selection.
        let (ranges, text) = compute_text_selection(
            &texts,
            &TextEndpoint {
                key: "b0".to_owned(),
                index: 2,
            },
            &TextEndpoint {
                key: "b2".to_owned(),
                index: 3,
            },
        )
        .unwrap();
        assert_eq!(ranges.get("b0"), Some(&(2, 5)));
        assert_eq!(ranges.get("b1"), Some(&(0, 4)));
        assert_eq!(ranges.get("b2"), Some(&(0, 3)));
        assert_eq!(text.as_deref(), Some("pha\nbeta\ngam"));

        // Backward multi-block selection produces identical ranges and text.
        let (back_ranges, back_text) = compute_text_selection(
            &texts,
            &TextEndpoint {
                key: "b2".to_owned(),
                index: 3,
            },
            &TextEndpoint {
                key: "b0".to_owned(),
                index: 2,
            },
        )
        .unwrap();
        assert_eq!(back_ranges, ranges);
        assert_eq!(back_text, text);

        // Single-block selection.
        let (single_ranges, single_text) = compute_text_selection(
            &texts,
            &TextEndpoint {
                key: "b1".to_owned(),
                index: 1,
            },
            &TextEndpoint {
                key: "b1".to_owned(),
                index: 3,
            },
        )
        .unwrap();
        assert_eq!(single_ranges.len(), 1);
        assert_eq!(single_ranges.get("b1"), Some(&(1, 3)));
        assert_eq!(single_text.as_deref(), Some("et"));

        // Hit-testing above first block clamps to (0, 0).
        assert_eq!(hit_test_text(&texts, pos(25.0, 0.0)), Some((0, 0)));
        // Hit-testing below last block clamps to (2, 5).
        assert_eq!(hit_test_text(&texts, pos(25.0, 120.0)), Some((2, 5)));
        // Hit-testing in gap closer to b1 bottom clamps to end of b1.
        assert_eq!(hit_test_text(&texts, pos(25.0, 56.0)), Some((1, 4)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pointer_gone_dirties_frame_and_clears_hover() {
        let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut g = test_gui(config.path(), work.path()).await;
        g.gui
            .run_lua(
                "t",
                r#"
                hover_events = {}
                builds = 0
                bone.gui.view(function()
                    builds = builds + 1
                    return {
                        id = 'root',
                        direction = 'column',
                        {
                            id = 'row',
                            width = 200,
                            height = 40,
                            bg = '#111111',
                            hover = { bg = '#222222' },
                            on_hover = function(h)
                                hover_events[#hover_events + 1] = h
                            end,
                        },
                        {
                            id = 'plain_row',
                            width = 200,
                            height = 40,
                            bg = '#111111',
                            hover = { bg = '#333333' },
                        },
                    }
                end)
                "#,
            )
            .unwrap();
        g.frame();
        g.frame();

        g.hover_at(50.0, 20.0);
        g.frame();
        assert!(g.gui.view.hover.contains("row"));
        assert!(g.fills.iter().any(|(_, c)| *c == [0x22, 0x22, 0x22, 0xff]));
        assert_eq!(
            g.gui.eval("tostring(hover_events[#hover_events])").unwrap(),
            "true"
        );

        // Hover plain_row (no on_hover callback) so only style hover is active.
        g.hover_at(50.0, 60.0);
        g.frame();
        assert!(g.gui.view.hover.contains("plain_row"));
        assert!(!g.gui.view.hover.contains("row"));
        assert!(g.fills.iter().any(|(_, c)| *c == [0x33, 0x33, 0x33, 0xff]));

        // PointerGone must dirty/rebuild the frame and clear hover state cleanly.
        let builds_before: i64 = g.gui.eval("tostring(builds)").unwrap().parse().unwrap();
        g.gui.view.dirty = false;
        g.event(Event::PointerGone);
        g.frame();
        let builds_after: i64 = g.gui.eval("tostring(builds)").unwrap().parse().unwrap();
        assert!(builds_after > builds_before);
        assert!(g.gui.view.hover.is_empty());
        assert!(!g.fills.iter().any(|(_, c)| *c == [0x33, 0x33, 0x33, 0xff]));
        assert_eq!(
            g.gui.eval("tostring(hover_events[#hover_events])").unwrap(),
            "false"
        );
        // Re-check next frame to confirm hover stays cleared.
        g.frame();
        assert!(g.gui.view.hover.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn multi_block_text_selection_forward_backward_and_clear() {
        let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut g = test_gui(config.path(), work.path()).await;
        g.gui
            .run_lua(
                "t",
                r#"
                bone.gui.view(function()
                    return {
                        direction = 'column',
                        gap = 12,
                        padding = 10,
                        { id = 't1', text = 'hello', font = 'mono', size = 14, selectable = true },
                        { id = 't2', text = 'middle', font = 'mono', size = 14, selectable = true },
                        { id = 't3', text = 'world', font = 'mono', size = 14, selectable = true },
                    }
                end)
                "#,
            )
            .unwrap();
        g.frame();
        g.frame();

        let r1 = g.painted.iter().find(|(t, _)| t == "hello").unwrap().1;
        let r2 = g.painted.iter().find(|(t, _)| t == "middle").unwrap().1;
        let r3 = g.painted.iter().find(|(t, _)| t == "world").unwrap().1;
        let char_w = r1.width() / 5.0;

        // Single-block drag inside t2.
        g.button_at(r2.min.x + char_w * 1.0, r2.center().y, true);
        g.frame();
        g.hover_at(r2.min.x + char_w * 4.0, r2.center().y);
        g.frame();
        g.button_at(r2.min.x + char_w * 4.0, r2.center().y, false);
        g.frame();
        assert_eq!(g.gui.selected_text().as_deref(), Some("idd"));

        // Clicking outside clears selection.
        g.click_at(700.0, 500.0);
        g.frame();
        assert_eq!(g.gui.selected_text(), None);

        // Forward downward drag from t1 ("llo") across t2 ("middle") to t3 ("wo").
        g.button_at(r1.min.x + char_w * 2.0, r1.center().y, true);
        g.frame();
        g.hover_at(r3.min.x + char_w * 2.0, r3.center().y);
        g.frame();
        g.button_at(r3.min.x + char_w * 2.0, r3.center().y, false);
        g.frame();
        assert_eq!(g.gui.selected_text().as_deref(), Some("llo\nmiddle\nwo"));
        // All 3 blocks should have selection highlight rects painted.
        let sel_fills: Vec<Rect> = g
            .fills
            .iter()
            .filter(|(rect, _)| {
                rect.height() > 10.0
                    && rect.height() < 30.0
                    && (rect.intersects(r1) || rect.intersects(r2) || rect.intersects(r3))
            })
            .map(|(rect, _)| *rect)
            .collect();
        assert!(sel_fills.iter().any(|f| f.intersects(r1)));
        assert!(sel_fills.iter().any(|f| f.intersects(r2)));
        assert!(sel_fills.iter().any(|f| f.intersects(r3)));

        // Copy via Ctrl+C copies the newline-joined text.
        g.key(Key::Char('c'), Modifiers::CTRL);
        g.frame();
        assert_eq!(g.copied.as_deref(), Some("llo\nmiddle\nwo"));

        // Backward upward drag from t3 ("wor") across t2 ("middle") to t1 ("hello").
        g.button_at(r3.min.x + char_w * 3.0, r3.center().y, true);
        g.frame();
        g.hover_at(r1.min.x, 0.0);
        g.frame();
        g.button_at(r1.min.x, 0.0, false);
        g.frame();
        assert_eq!(g.gui.selected_text().as_deref(), Some("hello\nmiddle\nwor"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn headless_tooltip_renders_above_pointer_and_stays_in_bounds() {
        let (config, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut g = test_gui(config.path(), work.path()).await;
        g.gui
            .run_lua(
                "t",
                r#"
                bone.gui.view(function()
                    return {
                        id = 'target',
                        width = 160,
                        height = 40,
                        margin = { 200, 0, 0, 200 },
                        tooltip = 'Helpful tip',
                    }
                end)
                "#,
            )
            .unwrap();
        g.frame();
        g.hover_at(250.0, 220.0);
        g.frame();
        // Fast-forward tooltip_since without sleeping so the tooltip paints on next frame.
        g.gui.view.tooltip_since =
            Some(("target".to_owned(), Instant::now() - Duration::from_secs(1)));
        g.frame();
        let tip_rect = g
            .painted
            .iter()
            .find(|(t, _)| t == "Helpful tip")
            .map(|(_, r)| *r)
            .expect("tooltip text should be painted");
        assert!(
            tip_rect.max.y < 220.0,
            "tooltip should sit above pointer: {tip_rect:?}"
        );
        assert!(tip_rect.min.x >= 8.0 && tip_rect.max.x <= 800.0 - 8.0);
        assert!(tip_rect.min.y >= 8.0 && tip_rect.max.y <= 600.0 - 8.0);
    }
}

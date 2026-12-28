use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::data::Dep;

use bone_proto::client::Event;
use bone_proto::methods::{
    MessageCompleted, MessageCompletedParams, MessageDelta, MessageDeltaParams, QueueChanged,
    QueueMode, QueuedMessage, SessionChanged, ToolFinished, ToolFinishedParams, ToolOutput,
    ToolOutputParams, ToolStarted, ToolStartedParams, TurnFinished, TurnFinishedParams,
    TurnStarted, TurnSteered,
};
use bone_proto::types::{
    ChatMessage, DeltaKind, ImageAttachment, SessionInfo, ToolCall, ToolTiming, TurnId,
    TurnOutcome, TurnTiming, Usage,
};
use serde_json::{Value, json};

use crate::text::{clean, truncate};

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    User(
        String,
        Vec<bone_proto::types::ImageAttachment>,
        Option<String>,
    ),
    Assistant {
        text: String,
        reasoning: String,
        streaming: bool,
    },
    Tool {
        call: ToolCall,
        output: Option<(String, bool)>,
    },
    Notice {
        text: String,
        error: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    User,
    Reasoning,
    Assistant,
    Tool,
    Notice,
    Queued,
    Lua,
}

const LUA_BASE: usize = 1 << 40;
const QUEUE_BASE: usize = 1 << 41;

#[derive(Debug, Clone)]
pub struct LuaItem {
    pub id: String,
    pub kind: String,
    pub data: serde_json::Map<String, Value>,
    after: Option<usize>,
    rev: u64,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::User => "user",
            Part::Reasoning => "reasoning",
            Part::Assistant => "assistant",
            Part::Tool => "tool",
            Part::Notice => "notice",
            Part::Queued => "queued",
            Part::Lua => "lua",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Item {
    pub entry: usize,
    pub part: Part,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Debug, Clone, Copy)]
pub struct RunningTurn {
    pub turn_id: TurnId,
    pub started: Instant,
    pub started_at: u64,
}

impl RunningTurn {
    pub fn at(turn_id: TurnId, started_at: Option<u64>) -> Self {
        let now_ms = unix_ms();
        let started_at = started_at.unwrap_or(now_ms);
        let age = Duration::from_millis(now_ms.saturating_sub(started_at));
        let started = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
        RunningTurn {
            turn_id,
            started,
            started_at,
        }
    }

    pub fn elapsed(&self) -> Duration {
        let wall = unix_ms().saturating_sub(self.started_at);
        let mono = self.started.elapsed().as_millis() as u64;
        Duration::from_millis(wall.max(mono))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderKey {
    pub width: usize,
    pub rev: u64,
    pub generation: (u64, u64),
    pub prev: Option<Part>,
}

pub struct ChatBuffer<L> {
    pub session: Option<SessionInfo>,
    pub incognito: bool,
    pub entries: Vec<Entry>,
    pub turn: Option<RunningTurn>,
    pub starting: bool,
    pub queue: Vec<QueuedMessage>,
    pub queue_paused: bool,
    pub loading: Option<String>,
    pub omitted_turns: usize,
    commands: Vec<(usize, String)>,
    queue_rev: u64,
    pub outcomes: HashMap<usize, TurnOutcome>,
    pub turn_times: HashMap<usize, TurnTiming>,
    ids: Vec<usize>,
    next_id: usize,
    revs: Vec<u64>,
    next_rev: u64,
    cache: HashMap<Item, Cached<L>>,
    item_order: RefCell<Option<Rc<[Item]>>>,
    lua_items: Vec<Option<LuaItem>>,
    tool_meta: HashMap<String, ToolMeta>,
    message_usage: HashMap<usize, Usage>,
    pub(crate) deps_at: Option<u64>,
}

const LIVE_MAX: usize = 64 * 1024;
const STREAM_EVERY: std::time::Duration = std::time::Duration::from_millis(16);

#[derive(Debug, Default, Clone)]
struct ToolMeta {
    started_at: Option<u64>,
    duration_ms: Option<u64>,
    generation_ms: Option<u64>,
    live: String,
}

struct Cached<L> {
    key: RenderKey,
    lines: Vec<L>,
    deps: Vec<Dep>,
    expires: Option<Instant>,
    stream_until: Option<Instant>,
    checked: u64,
    stale: bool,
}

impl<L> Default for ChatBuffer<L> {
    fn default() -> Self {
        ChatBuffer {
            session: None,
            incognito: false,
            entries: Vec::new(),
            turn: None,
            starting: false,
            queue: Vec::new(),
            queue_paused: false,
            loading: None,
            omitted_turns: 0,
            commands: Vec::new(),
            queue_rev: 0,
            outcomes: HashMap::new(),
            turn_times: HashMap::new(),
            ids: Vec::new(),
            next_id: 0,
            revs: Vec::new(),
            next_rev: 0,
            cache: HashMap::new(),
            item_order: RefCell::new(None),
            lua_items: Vec::new(),
            tool_meta: HashMap::new(),
            message_usage: HashMap::new(),
            deps_at: None,
        }
    }
}

impl<L> ChatBuffer<L> {
    pub fn new(session: Option<SessionInfo>) -> Self {
        ChatBuffer {
            session,
            ..Default::default()
        }
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.session_id.as_str())
    }

    pub fn title(&self) -> String {
        match &self.session {
            None if self.incognito => "[incognito]".into(),
            None => "[new session]".into(),
            Some(s) => s.title.clone().unwrap_or_else(|| "[untitled]".into()),
        }
    }

    fn push(&mut self, e: Entry) {
        self.invalidate_items();
        self.entries.push(e);
        self.next_id += 1;
        self.ids.push(self.next_id);
        self.next_rev += 1;
        self.revs.push(self.next_rev);
    }

    fn pop(&mut self) {
        self.invalidate_items();
        self.entries.pop();
        self.revs.pop();
        if let Some(id) = self.ids.pop() {
            self.cache.retain(|item, _| item.entry != id);
        }
    }

    fn position(&self, id: usize) -> Option<usize> {
        self.ids.binary_search(&id).ok()
    }

    fn touch(&mut self, i: usize) {
        self.next_rev += 1;
        self.revs[i] = self.next_rev;
    }

    fn invalidate_items(&mut self) {
        *self.item_order.borrow_mut() = None;
    }

    pub fn load(
        &mut self,
        info: SessionInfo,
        messages: &[ChatMessage],
        active_turn: Option<TurnId>,
    ) {
        self.session = Some(info);
        self.loading = None;
        self.omitted_turns = 0;
        self.entries.clear();
        self.ids.clear();
        self.revs.clear();
        self.cache.clear();
        self.invalidate_items();
        self.lua_items.clear();
        self.tool_meta.clear();
        self.message_usage.clear();
        self.outcomes.clear();
        self.turn_times.clear();
        for m in messages {
            match m {
                ChatMessage::System { .. } => {}
                ChatMessage::User {
                    content,
                    images,
                    source,
                } => self.push(Entry::User(content.clone(), images.clone(), source.clone())),
                ChatMessage::Assistant { .. } => self.add_assistant_message(m),
                ChatMessage::Tool {
                    call_id,
                    content,
                    is_error,
                    ..
                } => self.set_tool_output(call_id, content.clone(), *is_error),
            }
        }
        let started_at = self
            .session
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .map(|a| a.started_at);
        self.turn = active_turn.map(|turn_id| RunningTurn::at(turn_id, started_at));
    }

    pub fn set_times(
        &mut self,
        tools: &BTreeMap<String, ToolTiming>,
        turns: &BTreeMap<usize, TurnTiming>,
    ) {
        self.turn_times.extend(turns);
        for (call_id, t) in tools {
            let meta = self.tool_meta.entry(call_id.clone()).or_default();
            meta.started_at = Some(t.started_at);
            meta.duration_ms = Some(t.duration_ms);
            meta.generation_ms = t.generation_ms;
        }
    }

    pub fn set_active_tools(&mut self, tools: &BTreeMap<String, u64>) {
        for (call_id, &started_at) in tools {
            let meta = self.tool_meta.entry(call_id.clone()).or_default();
            meta.started_at = Some(started_at);
        }
    }

    pub fn turn_started(&mut self, turn_id: TurnId, text: &str) {
        self.turn_started_with_images(turn_id, text, Vec::new(), None, None);
    }

    pub fn turn_started_with_images(
        &mut self,
        turn_id: TurnId,
        text: &str,
        images: Vec<bone_proto::types::ImageAttachment>,
        source: Option<String>,
        started_at: Option<u64>,
    ) {
        if self.session.as_ref().is_some_and(|s| s.title.is_none()) {
            let title = text
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or_else(|| images.first().map(|i| i.name.as_str()).unwrap_or(""))
                .trim();
            self.session.as_mut().unwrap().title = Some(truncate(title, 80));
        }
        self.push(Entry::User(text.to_owned(), images, source));
        self.turn = Some(RunningTurn::at(turn_id, started_at));
    }

    pub fn delta(&mut self, d: &MessageDeltaParams) {
        let existing = self.entries.len().checked_sub(1);
        let before = existing.map(|i| self.entry_parts(i));
        let i = match self.entries.last() {
            Some(Entry::Assistant {
                streaming: true, ..
            }) => self.entries.len() - 1,
            _ => {
                self.push(Entry::Assistant {
                    text: String::new(),
                    reasoning: String::new(),
                    streaming: true,
                });
                self.entries.len() - 1
            }
        };
        if let Entry::Assistant {
            text, reasoning, ..
        } = &mut self.entries[i]
        {
            match d.kind {
                DeltaKind::Text => text.push_str(&d.text),
                DeltaKind::Reasoning => reasoning.push_str(&d.text),
            }
        }
        self.touch(i);
        if before.is_some_and(|parts| parts != self.entry_parts(i)) {
            self.invalidate_items();
        }
    }

    pub fn message_completed(&mut self, m: &MessageCompletedParams) {
        if let Some(Entry::Assistant {
            streaming: true, ..
        }) = self.entries.last()
        {
            self.pop();
        }
        let first = self.entries.len();
        self.add_assistant_message(&m.message);
        if let Some(u) = m.usage
            && let Some(&id) = self.ids.get(first)
        {
            self.message_usage.insert(id, u);
        }
    }

    fn add_assistant_message(&mut self, m: &ChatMessage) {
        let ChatMessage::Assistant {
            content,
            reasoning,
            tool_calls,
            ..
        } = m
        else {
            return;
        };
        if !content.trim().is_empty() || !reasoning.trim().is_empty() {
            self.push(Entry::Assistant {
                text: content.clone(),
                reasoning: reasoning.clone(),
                streaming: false,
            });
        }
        for call in tool_calls {
            self.push(Entry::Tool {
                call: call.clone(),
                output: None,
            });
        }
    }

    pub fn tool_started(&mut self, t: &ToolStartedParams) {
        if t.started_at.is_some() {
            let meta = self.tool_meta.entry(t.call.id.clone()).or_default();
            meta.started_at = t.started_at;
            meta.generation_ms = t.generation_ms;
            self.touch_tool(&t.call.id);
        }
        let known = self
            .entries
            .iter()
            .any(|e| matches!(e, Entry::Tool { call, .. } if call.id == t.call.id));
        if !known {
            self.push(Entry::Tool {
                call: t.call.clone(),
                output: None,
            });
        }
    }

    pub fn tool_output(&mut self, t: &ToolOutputParams) {
        let live = &mut self.tool_meta.entry(t.call_id.clone()).or_default().live;
        live.push_str(&t.text);
        if live.len() > LIVE_MAX {
            let mut cut = live.len() - LIVE_MAX;
            while !live.is_char_boundary(cut) {
                cut += 1;
            }
            live.drain(..cut);
        }
        self.touch_tool(&t.call_id);
    }

    fn touch_tool(&mut self, call_id: &str) {
        if let Some(i) = self
            .entries
            .iter()
            .rposition(|e| matches!(e, Entry::Tool { call, .. } if call.id == call_id))
        {
            self.touch(i);
        }
    }

    pub fn tool_finished(&mut self, t: &ToolFinishedParams) {
        if t.duration_ms.is_some() {
            self.tool_meta
                .entry(t.call_id.clone())
                .or_default()
                .duration_ms = t.duration_ms;
        }
        self.set_tool_output(&t.call_id, t.output.clone(), t.is_error);
    }

    fn set_tool_output(&mut self, call_id: &str, out: String, is_error: bool) {
        let found = self
            .entries
            .iter()
            .rposition(|e| matches!(e, Entry::Tool { call, .. } if call.id == call_id));
        if let Some(i) = found {
            if let Entry::Tool { output, .. } = &mut self.entries[i] {
                *output = Some((out, is_error));
            }
            self.touch(i);
        }
    }

    pub fn turn_finished(&mut self, t: &TurnFinishedParams) {
        if self.turn.is_none_or(|r| r.turn_id == t.turn_id) {
            self.turn = None;
            self.starting = false;
        }
        if let Some(i) = self.entries.iter().rposition(|e| {
            matches!(
                e,
                Entry::Assistant {
                    streaming: true,
                    ..
                }
            )
        }) {
            let before = self.entry_parts(i);
            if let Entry::Assistant { streaming, .. } = &mut self.entries[i] {
                *streaming = false;
            }
            self.touch(i);
            if before != self.entry_parts(i) {
                self.invalidate_items();
            }
        }
        if let Some(user) = self
            .entries
            .iter()
            .rposition(|e| matches!(e, Entry::User(..)))
        {
            self.outcomes.insert(self.ids[user], t.outcome.clone());
            self.touch(user);
        }
        if let Some(timing) = t.timing {
            let users = self.entries.iter().filter(|e| matches!(e, Entry::User(..)));
            let turn = self.omitted_turns + users.count();
            self.turn_times.insert(turn, timing);
        }
        match &t.outcome {
            TurnOutcome::Completed => {}
            TurnOutcome::Cancelled => self.push(Entry::Notice {
                text: "cancelled".into(),
                error: false,
            }),
            TurnOutcome::Failed { message } => self.push(Entry::Notice {
                text: format!("error: {message}"),
                error: true,
            }),
        }
    }

    pub fn steered_with_images(
        &mut self,
        text: &str,
        images: Vec<bone_proto::types::ImageAttachment>,
        source: Option<String>,
    ) {
        self.push(Entry::User(text.to_owned(), images, source));
    }

    pub fn set_queue(&mut self, queue: Vec<QueuedMessage>, paused: bool) {
        if queue != self.queue || paused != self.queue_paused {
            self.invalidate_items();
            self.queue = queue;
            self.queue_paused = paused;
            self.next_rev += 1;
            self.queue_rev = self.next_rev;
        }
    }

    pub fn notice(&mut self, text: String, error: bool) {
        self.push(Entry::Notice { text, error });
    }

    pub fn remember_command(&mut self, text: &str) {
        let users = self.entries.iter().filter(|e| matches!(e, Entry::User(..)));
        let at = self.omitted_turns + users.count() + self.queue.len();
        self.commands.push((at, text.to_owned()));
    }

    pub fn recall(&self) -> Vec<(&str, &[ImageAttachment])> {
        let sent = self.entries.iter().filter_map(|e| match e {
            Entry::User(text, images, source) => Some((text, images, source.is_none())),
            _ => None,
        });
        let queued = (self.queue.iter()).map(|q| (&q.text, &q.images, q.source.is_none()));
        let mut commands = self.commands.iter().peekable();
        let mut out: Vec<(&str, &[ImageAttachment])> = Vec::new();
        for (n, (text, images, mine)) in (self.omitted_turns..).zip(sent.chain(queued)) {
            while let Some((_, c)) = commands.next_if(|(at, _)| *at <= n) {
                out.push((c, &[]));
            }
            if mine {
                out.push((text, images));
            }
        }
        for (_, c) in commands {
            out.push((c, &[]));
        }
        out.dedup();
        out
    }

    pub fn items(&self) -> Rc<[Item]> {
        if let Some(items) = self.item_order.borrow().as_ref().cloned() {
            return items;
        }
        let items: Rc<[Item]> = self.build_items().into();
        *self.item_order.borrow_mut() = Some(Rc::clone(&items));
        items
    }

    fn build_items(&self) -> Vec<Item> {
        let mut out = Vec::new();
        let mut lua: Vec<(usize, usize)> = self
            .lua_items
            .iter()
            .enumerate()
            .filter_map(|(slot, l)| l.as_ref().map(|l| (l.after.unwrap_or(0), slot)))
            .collect();
        lua.sort();
        let mut lua = lua.into_iter().peekable();
        let mut add_lua = |next: Option<usize>, out: &mut Vec<Item>| {
            while let Some(&(after, slot)) = lua.peek() {
                if next.is_some_and(|n| after >= n) {
                    break;
                }
                out.push(Item {
                    entry: LUA_BASE + slot,
                    part: Part::Lua,
                });
                lua.next();
            }
        };
        add_lua(self.ids.first().copied(), &mut out);
        for (i, e) in self.entries.iter().enumerate() {
            let entry = self.ids[i];
            let mut add = |part| out.push(Item { entry, part });
            match e {
                Entry::User(..) => add(Part::User),
                Entry::Assistant {
                    text,
                    reasoning,
                    streaming,
                } => {
                    if !reasoning.trim().is_empty() {
                        add(Part::Reasoning);
                    }
                    if !text.trim().is_empty() || (*streaming && reasoning.trim().is_empty()) {
                        add(Part::Assistant);
                    }
                }
                Entry::Tool { .. } => add(Part::Tool),
                Entry::Notice { .. } => add(Part::Notice),
            }
            add_lua(self.ids.get(i + 1).copied(), &mut out);
        }
        let mine = (0..self.queue.len()).filter(|&i| self.queue[i].source.is_none());
        out.extend(mine.map(|i| Item {
            entry: QUEUE_BASE + i,
            part: Part::Queued,
        }));
        out
    }

    fn entry_parts(&self, i: usize) -> [Option<Part>; 2] {
        let mut parts = [None; 2];
        let mut n = 0;
        let mut add = |part| {
            parts[n] = Some(part);
            n += 1;
        };
        match &self.entries[i] {
            Entry::User(..) => add(Part::User),
            Entry::Assistant {
                text,
                reasoning,
                streaming,
            } => {
                if !reasoning.trim().is_empty() {
                    add(Part::Reasoning);
                }
                if !text.trim().is_empty() || (*streaming && reasoning.trim().is_empty()) {
                    add(Part::Assistant);
                }
            }
            Entry::Tool { .. } => add(Part::Tool),
            Entry::Notice { .. } => add(Part::Notice),
        }
        parts
    }

    pub fn item_status(&self, item: Item) -> (Option<std::borrow::Cow<'_, str>>, bool, bool) {
        let at = self.position(item.entry);
        match at.map(|at| &self.entries[at]) {
            _ if matches!(item.part, Part::Lua | Part::Queued) => {
                let d = self.item_fields(item, 0, false);
                let running = d["streaming"].as_bool().unwrap_or(false)
                    || (d["kind"] == "tool" && d["done"] == false);
                let error = d["is_error"].as_bool().unwrap_or(false)
                    || (d["kind"] == "notice" && d["error"] == true);
                let name = d["name"].as_str().map(|n| n.to_owned().into());
                (name, running, error)
            }
            Some(Entry::Tool { call, output }) => (
                Some(call.name.as_str().into()),
                output.is_none(),
                output.as_ref().is_some_and(|o| o.1),
            ),
            Some(Entry::Assistant { streaming, .. }) => (None, *streaming, false),
            Some(Entry::Notice { error, .. }) => (None, false, *error),
            Some(Entry::User(..)) | None => (None, false, false),
        }
    }

    pub fn item_data(&self, item: Item, index: usize, full: bool) -> Value {
        let mut d = self.item_fields(item, index, full);
        d["key"] = json!(match item.part {
            Part::Lua => d["id"].as_str().unwrap_or_default().to_owned(),
            Part::Queued => format!("q{}", d["id"]),
            _ => format!("e{}", item.entry),
        });
        d
    }

    fn item_fields(&self, item: Item, index: usize, full: bool) -> Value {
        if let Some(l) = self.lua_item(&item).filter(|_| item.part == Part::Lua) {
            let mut d = Value::Object(l.data.clone());
            d["kind"] = json!(l.kind);
            d["index"] = json!(index);
            d["id"] = json!(l.id);
            return d;
        }
        let kind = item.part.name();
        if item.part == Part::Queued {
            let position = item.entry - QUEUE_BASE;
            let q = &self.queue[position];
            let mode = match q.mode {
                QueueMode::Steer => "steer",
                QueueMode::Next => "next",
            };
            return json!({ "kind": kind, "index": index, "id": q.id, "text": edges(&q.text), "mode": mode, "position": position + 1, "images": q.images });
        }
        let Some(at) = self.position(item.entry) else {
            return json!({ "kind": kind, "index": index });
        };
        match (&self.entries[at], item.part) {
            (Entry::User(text, images, source), _) => {
                json!({ "kind": kind, "index": index, "text": edges(text), "images": images, "source": source })
            }
            (
                Entry::Assistant {
                    reasoning,
                    streaming,
                    ..
                },
                Part::Reasoning,
            ) => {
                json!({ "kind": kind, "index": index, "text": edges(reasoning), "streaming": streaming })
            }
            (
                Entry::Assistant {
                    text, streaming, ..
                },
                _,
            ) => {
                let mut d = json!({ "kind": kind, "index": index, "text": edges(text), "streaming": streaming });
                if let Some(u) = self.message_usage.get(&item.entry) {
                    d["usage"] = json!({ "input": u.input_tokens, "output": u.output_tokens });
                }
                d
            }
            (Entry::Tool { call, output }, _) => {
                let args: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
                let meta = self.tool_meta.get(&call.id);
                let mut d = json!({
                    "kind": kind,
                    "index": index,
                    "id": call.id,
                    "name": call.name,
                    "arguments": args,
                    "is_error": output.as_ref().is_some_and(|o| o.1),
                    "done": output.is_some(),
                    "started_at": meta.and_then(|m| m.started_at),
                    "duration_ms": meta.and_then(|m| m.duration_ms),
                    "generation_ms": meta.and_then(|m| m.generation_ms),
                });
                if full {
                    d["raw_arguments"] = json!(clean(&call.arguments));
                    d["output"] = json!(output.as_ref().map(|o| clean(&o.0)));
                    d["live"] = json!(meta.map(|m| clean(&m.live)).filter(|l| !l.is_empty()));
                }
                if let Some(u) = self.message_usage.get(&item.entry) {
                    d["usage"] = json!({ "input": u.input_tokens, "output": u.output_tokens });
                }
                d
            }
            (Entry::Notice { text, error }, _) => {
                json!({ "kind": kind, "index": index, "text": edges(text), "error": error })
            }
        }
    }

    pub fn rev(&self) -> u64 {
        self.next_rev
    }

    pub fn item_rev(&self, item: &Item) -> u64 {
        if item.part == Part::Lua {
            return self.lua_item(item).map_or(0, |l| l.rev);
        }
        match item.part {
            Part::Queued => self.queue_rev,
            _ => self.position(item.entry).map_or(0, |at| self.revs[at]),
        }
    }

    fn lua_item(&self, item: &Item) -> Option<&LuaItem> {
        self.lua_items
            .get(item.entry.checked_sub(LUA_BASE)?)?
            .as_ref()
    }

    pub fn kind_name<'a>(&'a self, item: &Item) -> &'a str {
        match self.lua_item(item) {
            Some(l) if item.part == Part::Lua => &l.kind,
            _ => item.part.name(),
        }
    }

    pub fn add_lua(&mut self, id: String, kind: String, data: serde_json::Map<String, Value>) {
        self.invalidate_items();
        self.next_rev += 1;
        self.lua_items.push(Some(LuaItem {
            id,
            kind,
            data,
            after: self.ids.last().copied(),
            rev: self.next_rev,
        }));
    }

    pub fn update_lua(&mut self, id: &str, fields: serde_json::Map<String, Value>) -> bool {
        if !self.lua_items.iter().flatten().any(|l| l.id == id) {
            return false;
        }
        self.next_rev += 1;
        let rev = self.next_rev;
        let Some(l) = self.lua_items.iter_mut().flatten().find(|l| l.id == id) else {
            return false;
        };
        for (k, v) in fields {
            if v.is_null() {
                l.data.remove(&k);
            } else {
                l.data.insert(k, v);
            }
        }
        l.rev = rev;
        true
    }

    pub fn remove_lua(&mut self, id: &str) -> bool {
        let Some(slot) = self
            .lua_items
            .iter()
            .position(|l| l.as_ref().is_some_and(|l| l.id == id))
        else {
            return false;
        };
        self.invalidate_items();
        self.lua_items[slot] = None;
        while let Some(None) = self.lua_items.last() {
            self.lua_items.pop();
        }
        self.next_rev += 1;
        self.cache.remove(&Item {
            entry: LUA_BASE + slot,
            part: Part::Lua,
        });
        true
    }

    pub fn unchecked_deps(&self, data: u64) -> Vec<(Item, Vec<Dep>)> {
        self.cache
            .iter()
            .filter(|(_, c)| !c.stale && !c.deps.is_empty() && c.checked != data)
            .map(|(item, c)| (*item, c.deps.clone()))
            .collect()
    }

    pub fn mark_checked(&mut self, item: Item, data: u64) {
        if let Some(c) = self.cache.get_mut(&item) {
            c.checked = data;
        }
    }

    pub fn invalidate(&mut self, item: Item) {
        if let Some(c) = self.cache.get_mut(&item) {
            c.stale = true;
        }
    }

    pub fn redraw(&mut self, index: Option<usize>) {
        match index {
            Some(i) => {
                if let Some(item) = i.checked_sub(1).and_then(|i| self.items().get(i).copied()) {
                    self.invalidate(item);
                }
            }
            None => self.cache.values_mut().for_each(|c| c.stale = true),
        }
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    pub fn next_expiry(&self) -> Option<Instant> {
        self.cache.values().filter_map(|c| c.expires).min()
    }

    pub fn next_stream_expiry_after(&self, now: Instant) -> Option<Instant> {
        self.cache
            .iter()
            .filter_map(|(item, c)| {
                (!c.stale && c.key.rev != self.item_rev(item))
                    .then_some(c.stream_until)
                    .flatten()
                    .filter(|at| *at > now)
            })
            .min()
    }

    pub fn streaming_redraw_deferred(&self, now: Instant) -> bool {
        let Some(item) = self
            .items()
            .iter()
            .rev()
            .copied()
            .find(|item| self.item_status(*item).1)
        else {
            return false;
        };
        self.cache.get(&item).is_some_and(|c| {
            !c.stale
                && c.key.rev != self.item_rev(&item)
                && c.stream_until.is_some_and(|at| at > now)
        })
    }

    pub fn next_expiry_after(&self, now: Instant) -> Option<Instant> {
        self.cache
            .values()
            .filter_map(|c| c.expires)
            .filter(|at| *at > now)
            .min()
    }

    fn stale_key_with(
        &self,
        items: &[Item],
        index: usize,
        width: usize,
        generation: (u64, u64),
        now: Instant,
        defer_streaming: bool,
    ) -> Option<RenderKey> {
        let item = items.get(index)?;
        let key = RenderKey {
            width,
            rev: self.item_rev(item),
            generation,
            prev: index.checked_sub(1).map(|p| items[p].part),
        };
        let fresh = self.cache.get(item).is_some_and(|c| {
            if c.stale {
                false
            } else if c.key == key {
                c.expires.is_none_or(|e| e > now)
            } else {
                defer_streaming
                    && self.item_status(*item).1
                    && c.key.width == key.width
                    && c.key.generation == key.generation
                    && c.key.prev == key.prev
                    && c.expires.is_none_or(|at| at > now)
                    && c.stream_until.is_some_and(|at| at > now)
            }
        });
        (!fresh).then_some(key)
    }

    pub fn stale_key(
        &self,
        items: &[Item],
        index: usize,
        width: usize,
        generation: (u64, u64),
        now: Instant,
    ) -> Option<RenderKey> {
        self.stale_key_with(items, index, width, generation, now, false)
    }

    pub fn stale_streaming(
        &self,
        width: usize,
        generation: (u64, u64),
        now: Instant,
    ) -> Vec<(Item, usize, RenderKey)> {
        let items = self.items();
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                self.stale_key_with(&items, i, width, generation, now, true)
                    .map(|key| (*item, i + 1, key))
            })
            .collect()
    }

    pub fn stale(
        &self,
        width: usize,
        generation: (u64, u64),
        now: Instant,
    ) -> Vec<(Item, usize, RenderKey)> {
        let items = self.items();
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                self.stale_key(&items, i, width, generation, now)
                    .map(|key| (*item, i + 1, key))
            })
            .collect()
    }

    pub fn store(
        &mut self,
        item: Item,
        key: RenderKey,
        lines: Vec<L>,
        deps: Vec<Dep>,
        expires: Option<Instant>,
        checked: u64,
    ) {
        let stream_until = self
            .item_status(item)
            .1
            .then(|| Instant::now() + STREAM_EVERY);
        self.cache.insert(
            item,
            Cached {
                key,
                lines,
                deps,
                expires,
                stream_until,
                checked,
                stale: false,
            },
        );
    }

    pub fn cached_rows(&self, item: &Item) -> Option<usize> {
        self.cache.get(item).map(|c| c.lines.len())
    }

    pub fn rows(&self) -> impl Iterator<Item = &L> {
        let items = self.items().to_vec();
        items
            .into_iter()
            .filter_map(move |item| self.cache.get(&item))
            .flat_map(|c| c.lines.iter())
    }

    pub fn item_rows(&self) -> Vec<(usize, usize, usize)> {
        let mut row = 0;
        let mut out = Vec::new();
        for (n, item) in self.items().iter().enumerate() {
            if let Some(c) = self.cache.get(item) {
                out.push((n + 1, row, c.lines.len()));
                row += c.lines.len();
            }
        }
        out
    }

    pub fn item_at_row(&self, row: usize) -> Option<(usize, usize)> {
        self.item_rows()
            .into_iter()
            .find(|&(_, start, len)| row >= start && row < start + len)
            .map(|(index, start, _)| (index, row - start + 1))
    }

    pub fn row_count(&self) -> usize {
        self.items()
            .iter()
            .filter_map(|i| self.cache.get(i))
            .map(|c| c.lines.len())
            .sum()
    }
}

pub fn find_chat<L>(chats: &[ChatBuffer<L>], id: &str) -> Option<usize> {
    (chats
        .iter()
        .position(|c| c.session_id() == Some(id) || c.loading.as_deref() == Some(id)))
    .or_else(|| id.parse().ok().filter(|&b| b < chats.len()))
}

pub fn apply_event<'a, L: 'a>(
    ev: &Event,
    chat: impl FnOnce(&str) -> Option<&'a mut ChatBuffer<L>>,
) -> bool {
    macro_rules! on {
        ($n:ty, |$c:ident, $p:ident| $body:expr) => {
            if let Some(Ok($p)) = ev.parse::<$n>() {
                if let Some($c) = chat(&$p.session_id) {
                    $body;
                }
                return true;
            }
        };
    }
    on!(TurnStarted, |c, p| c.turn_started_with_images(
        p.turn_id,
        &p.text,
        p.images.clone(),
        p.source.clone(),
        p.started_at
    ));
    on!(MessageDelta, |c, p| c.delta(&p));
    on!(MessageCompleted, |c, p| c.message_completed(&p));
    on!(ToolStarted, |c, p| c.tool_started(&p));
    on!(ToolFinished, |c, p| c.tool_finished(&p));
    on!(ToolOutput, |c, p| c.tool_output(&p));
    on!(TurnSteered, |c, p| c.steered_with_images(
        &p.text,
        p.images.clone(),
        p.source.clone()
    ));
    on!(TurnFinished, |c, p| c.turn_finished(&p));
    on!(SessionChanged, |c, p| c.session = Some(p));
    on!(QueueChanged, |c, p| {
        c.set_queue(p.items, p.paused);
        if let Some(error) = p.error {
            let notice = if p.paused {
                format!("Queue paused: {error}. /queue to inspect or resume.")
            } else {
                error
            };
            c.notice(notice, true);
        }
    });
    false
}

pub fn bare_text(data: &Value) -> String {
    let s = |k: &str| data[k].as_str().unwrap_or("").to_owned();
    match data["kind"].as_str().unwrap_or("") {
        "reasoning" => String::new(),
        "user" => format!("> {}", s("text")),
        "tool" => {
            let mut t = format!("{} {}", s("name"), s("raw_arguments"));
            if let Some(out) = data["output"].as_str() {
                t.push('\n');
                t.push_str(out);
            }
            t
        }
        "notice" => format!("! {}", s("text")),
        "queued" => format!("(queued) {}", s("text")),
        _ => s("text"),
    }
}

fn edges(s: &str) -> String {
    let s = clean(s);
    let start = s
        .char_indices()
        .take_while(|(_, c)| c.is_whitespace())
        .filter(|(_, c)| *c == '\n')
        .last()
        .map_or(0, |(i, _)| i + 1);
    s[start..].trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Chat = ChatBuffer<()>;

    fn call(id: &str, args: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: "shell".into(),
            arguments: args.into(),
        }
    }

    #[test]
    fn items_and_data() {
        let mut c = Chat::new(None);
        c.turn_started(1, "hi");
        let parts = |c: &Chat| c.items().iter().map(|i| i.part.name()).collect::<Vec<_>>();
        c.delta(&MessageDeltaParams {
            session_id: "s".into(),
            turn_id: 1,
            kind: DeltaKind::Text,
            text: String::new(),
        });
        assert_eq!(parts(&c), ["user", "assistant"]);
        c.delta(&MessageDeltaParams {
            session_id: "s".into(),
            turn_id: 1,
            kind: DeltaKind::Reasoning,
            text: "think".into(),
        });
        assert_eq!(parts(&c), ["user", "reasoning"]);
        c.message_completed(&MessageCompletedParams {
            session_id: "s".into(),
            turn_id: 1,
            message: ChatMessage::Assistant {
                content: "**Hello!**".into(),
                reasoning: "think".into(),
                tool_calls: vec![call("c1", r#"{"command":"ls"}"#)],
                reasoning_state: None,
            },
            usage: Some(Usage {
                input_tokens: 5,
                output_tokens: 2,
                context_tokens: None,
                cached_tokens: None,
            }),
        });
        assert_eq!(parts(&c), ["user", "reasoning", "assistant", "tool"]);
        let items = c.items();
        let tool = c.item_data(items[3], 4, true);
        assert_eq!(
            (
                tool["name"].as_str(),
                tool["arguments"]["command"].as_str(),
                tool["done"].as_bool()
            ),
            (Some("shell"), Some("ls"), Some(false))
        );
        c.tool_finished(&ToolFinishedParams {
            session_id: "s".into(),
            turn_id: 1,
            call_id: "c1".into(),
            output: "a\x1b[31mb\x1b[0m\tc".into(),
            is_error: false,
            duration_ms: None,
        });
        assert_eq!(c.item_data(items[3], 4, true)["output"], "ab\tc");
    }

    #[test]
    fn entries_keep_their_ids_while_a_message_streams() {
        let mut c = Chat::new(None);
        c.turn_started(1, "go");
        c.add_lua("note-1".into(), "note".into(), Default::default());
        c.delta(&MessageDeltaParams {
            session_id: "s".into(),
            turn_id: 1,
            kind: DeltaKind::Text,
            text: "hi".into(),
        });
        let keys = |c: &Chat| -> Vec<String> {
            c.items()
                .iter()
                .enumerate()
                .map(|(n, i)| {
                    c.item_data(*i, n + 1, false)["key"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect()
        };
        assert_eq!(keys(&c), ["e1", "note-1", "e2"]);
        c.message_completed(&MessageCompletedParams {
            session_id: "s".into(),
            turn_id: 1,
            message: ChatMessage::Assistant {
                content: "hi".into(),
                reasoning: String::new(),
                tool_calls: vec![],
                reasoning_state: None,
            },
            usage: Some(Usage {
                input_tokens: 5,
                output_tokens: 1,
                context_tokens: None,
                cached_tokens: None,
            }),
        });
        assert_eq!(keys(&c), ["e1", "note-1", "e3"]);
        assert_eq!(c.item_data(c.items()[2], 3, false)["usage"]["input"], 5);
        let timing = Some(TurnTiming {
            started_at: 1,
            duration_ms: 2,
        });
        let before = c.item_rev(&c.items()[0]);
        c.turn_finished(&TurnFinishedParams {
            session_id: "s".into(),
            turn_id: 1,
            outcome: TurnOutcome::Completed,
            timing,
        });
        assert!(c.outcomes.contains_key(&1));
        assert_eq!(c.turn_times.get(&1).copied(), timing);
        assert_ne!(c.item_rev(&c.items()[0]), before);
    }

    #[test]
    fn redraw_marks_stale_without_dropping_cached_rows() {
        let mut c = Chat::new(None);
        c.turn_started(1, "first");
        c.notice("second".into(), false);
        let now = Instant::now();
        for (item, _, key) in c.stale(40, (0, 0), now) {
            c.store(item, key, vec![(), ()], Vec::new(), None, 0);
        }
        assert_eq!(c.row_count(), 4);
        assert_eq!(c.item_at_row(2), Some((2, 1)));
        assert!(c.stale(40, (0, 0), now).is_empty());

        c.redraw(Some(1));
        assert_eq!(c.row_count(), 4);
        assert_eq!(c.item_at_row(2), Some((2, 1)));
        assert_eq!(c.stale(40, (0, 0), now).len(), 1);

        c.redraw(None);
        assert_eq!(c.row_count(), 4);
        assert_eq!(c.item_at_row(2), Some((2, 1)));
        assert_eq!(c.stale(40, (0, 0), now).len(), 2);

        c.clear_cache();
        assert_eq!(c.row_count(), 0);
    }
}

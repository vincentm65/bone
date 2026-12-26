mod backend;
mod canvas;
mod chats;
mod flex;
mod fonts;
mod headless;
mod images;
mod keys;
mod lua;
mod native;
mod node;
mod nodeview;
mod preview;
mod profile;
mod prompt;
mod system;
mod view;
mod window;

pub use profile::{enable as enable_profile, report as profile_report, reset as profile_reset};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use bone_proto::Connection;
use bone_proto::Method;
use bone_proto::client::{Client, Event, EventStream};
use bone_proto::methods::{
    AskList, AskRequested, AskRequestedParams, AskResolved, AskRespond, AskRespondParams,
    CoreReload, Empty, ProcessChanged, QueueAdd, QueueAddParams, QueueMode, ReloadParams,
    SessionCreate, SessionCreateParams, SessionDeleted, SessionMessages, SessionMessagesParams,
    SessionUpdated, SettingsChanged, SettingsGet,
};
use bone_proto::types::ImageAttachment;
use bone_ui::chat::RunningTurn;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

pub use crate::backend::Rect;
pub use crate::backend::input::{Button, Event as InputEvent, Key, Modifiers};
pub use crate::headless::Headless;
pub use crate::native::{request_window, run, run_with};

pub type ChatBuffer = bone_ui::chat::ChatBuffer<()>;

#[derive(Clone)]
pub struct GuiOptions {
    pub cwd: String,
    pub reconnect: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
}

enum Msg {
    Apply(Box<dyn FnOnce(&mut Gui) + Send>),
    Event(Event),
    Lost,
    Reconnected(Box<bone_proto::client::Reconnected>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

impl Status {
    pub fn new(text: String, error: bool) -> Self {
        Status {
            text,
            error,
            at: Instant::now(),
        }
    }
}

type Draft = (String, Vec<ImageAttachment>, Vec<(String, String)>);

pub struct Gui {
    client: Arc<Client>,
    rt: Handle,
    tx: mpsc::UnboundedSender<Msg>,
    rx: mpsc::UnboundedReceiver<Msg>,
    repaint: Arc<OnceLock<Waker>>,
    opts: GuiOptions,
    pub chats: Vec<ChatBuffer>,
    pub current: usize,
    shown_at: Instant,
    earlier: std::collections::HashSet<usize>,
    pub asks: BTreeMap<u64, AskRequestedParams>,
    pub settings: Value,
    pub draft: String,
    pub images: Vec<ImageAttachment>,
    image_reads: usize,
    draft_epoch: u64,
    pub(crate) processes: bone_ui::lua::processes::Processes,
    pub(crate) prompt: crate::prompt::PromptState,
    pub(crate) library_prev: Option<String>,
    pub(crate) gui_library_prev: Option<Option<String>>,
    drafts: std::collections::HashMap<usize, Draft>,
    pub status: Option<Status>,
    pub closed: bool,
    pub renderer: Option<String>,
    pub transparent: bool,
    pub titlebar: Option<Titlebar>,
    pub window_info: Value,
    pub window_title: Option<String>,
    viewport: Vec<crate::backend::WindowCmd>,
    pub lua: crate::lua::LuaSide,
    pub view: crate::nodeview::ViewState,
    draft_rc: Rc<str>,
    pub(crate) next_callback: u64,
    pub(crate) handover: bone_ui::lua::handover::Handover,
    pub(crate) reload_panels: Option<Vec<String>>,
    reload_core: bool,
    config_hash: Option<bone_lua::sources::Snapshot>,
    config_checking: bool,
    was_focused: bool,
    previews: crate::preview::Previews,
}

impl Gui {
    pub async fn connect(conn: Connection, opts: GuiOptions) -> Result<Gui, String> {
        let (client, events) = Client::new(conn);
        client
            .initialize("bone-gui")
            .await
            .map_err(|e| format!("cannot connect: {e}"))?;
        let settings = client
            .request::<SettingsGet>(Empty {})
            .await
            .map_err(|e| e.to_string())?;
        let asks = client
            .request::<AskList>(Empty {})
            .await
            .map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::unbounded_channel();
        let mut gui = Gui {
            client: Arc::new(client),
            rt: Handle::current(),
            tx,
            rx,
            repaint: Arc::new(OnceLock::new()),
            opts,
            chats: vec![ChatBuffer::new(None)],
            current: 0,
            asks: asks.into_iter().map(|a| (a.ask_id, a)).collect(),
            settings,
            draft: String::new(),
            images: Vec::new(),
            image_reads: 0,
            draft_epoch: 0,
            shown_at: Instant::now(),
            earlier: Default::default(),
            processes: Default::default(),
            prompt: Default::default(),
            library_prev: None,
            gui_library_prev: None,
            drafts: Default::default(),
            status: None,
            closed: false,
            renderer: None,
            transparent: false,
            titlebar: None,
            window_info: Value::Null,
            window_title: None,
            viewport: Vec::new(),
            lua: Default::default(),
            view: Default::default(),
            previews: Default::default(),
            draft_rc: Rc::from(""),
            next_callback: 0,
            handover: Default::default(),
            reload_panels: None,
            reload_core: false,
            config_hash: None,
            config_checking: false,
            was_focused: false,
        };
        gui.forward(events);
        gui.load_lua();
        Ok(gui)
    }

    fn forward(&self, mut events: EventStream) {
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        self.rt.spawn(async move {
            while let Some(ev) = events.recv().await {
                if tx.send(Msg::Event(ev)).is_err() {
                    return;
                }
                wake(&repaint);
            }
            let _ = tx.send(Msg::Lost);
            wake(&repaint);
        });
    }

    fn request<M: Method>(
        &self,
        params: M::Params,
        done: impl FnOnce(&mut Gui, Result<M::Result, String>) + Send + 'static,
    ) where
        M::Params: Send + 'static,
        M::Result: Send + 'static,
    {
        let reply = self.client.request::<M>(params);
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        self.rt.spawn(async move {
            let r = reply.await.map_err(|e| e.to_string());
            let _ = tx.send(Msg::Apply(Box::new(move |gui| done(gui, r))));
            wake(&repaint);
        });
    }

    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
            changed = true;
        }
        changed
    }

    pub(crate) fn set_waker(&self, wake: Waker) {
        let _ = self.repaint.set(wake);
    }

    pub async fn next(&mut self) -> bool {
        match self.rx.recv().await {
            Some(msg) => {
                self.handle(msg);
                true
            }
            None => false,
        }
    }

    fn handle(&mut self, msg: Msg) {
        self.view.invalidate();
        match msg {
            Msg::Apply(f) => f(self),
            Msg::Event(ev) => self.handle_event(&ev),
            Msg::Lost => self.lost(),
            Msg::Reconnected(r) => self.reconnected(*r),
        }
    }

    pub fn handle_event(&mut self, ev: &Event) {
        self.apply_event(ev);
        let data = ev.params.clone().unwrap_or(Value::Null);
        self.fire_event(&ev.method, data);
    }

    fn apply_event(&mut self, ev: &Event) {
        let chats = &mut self.chats;
        if bone_ui::chat::apply_event(ev, |id| {
            chats.iter_mut().find(|c| c.session_id() == Some(id))
        }) {
            return;
        }
        if let Some(Ok(p)) = ev.parse::<ProcessChanged>() {
            bone_ui::lua::processes::changed(self, &p);
        } else if let Some(Ok(p)) = ev.parse::<AskRequested>() {
            self.asks.insert(p.ask_id, p);
        } else if let Some(Ok(p)) = ev.parse::<AskResolved>() {
            self.asks.remove(&p.ask_id);
        } else if let Some(Ok(p)) = ev.parse::<SettingsChanged>() {
            let previous = std::mem::replace(&mut self.settings, p.settings);
            self.apply_gui_settings(Some(&previous["gui"]));
        } else if let Some(Ok(p)) = ev.parse::<SessionUpdated>() {
            if p.session_id.is_empty() {
                self.reload_all();
            } else {
                self.reload(&p.session_id);
            }
        } else if let Some(Ok(p)) = ev.parse::<SessionDeleted>() {
            self.session_deleted(&p.session_id);
        }
    }

    fn chat_of(&self, session_id: &str) -> Option<usize> {
        self.chats
            .iter()
            .position(|c| c.session_id() == Some(session_id))
    }

    pub fn new_chat(&mut self, incognito: bool) {
        let untouched = |c: &ChatBuffer| {
            c.session.is_none() && c.entries.is_empty() && c.loading.is_none() && !c.starting
        };
        let mut buf = self.current;
        if !untouched(&self.chats[buf]) {
            buf = match (self.chats.iter().enumerate())
                .rev()
                .find(|(_, c)| untouched(c) && c.incognito == incognito)
            {
                Some((i, _)) => i,
                None => {
                    self.chats.push(ChatBuffer::new(None));
                    self.chats.len() - 1
                }
            };
        }
        self.chats[buf].incognito = incognito;
        self.show_chat(buf);
        if incognito {
            self.info("incognito: this chat is not saved anywhere".into());
        }
    }

    fn load(&self, buf: usize, session_id: String) {
        let partial = self.chats.get(buf).is_some_and(|c| c.omitted_turns > 0);
        let tail = partial.then_some(chats::TAIL);
        self.request::<SessionMessages>(
            SessionMessagesParams { session_id, tail },
            move |gui, r| match r {
                Ok(r) => gui.apply_messages(buf, r),
                Err(e) => {
                    if let Some(c) = gui.chats.get_mut(buf) {
                        c.notice(format!("cannot load session: {e}"), true);
                    }
                }
            },
        );
    }

    fn reload(&self, session_id: &str) {
        if let Some(buf) = self.chat_of(session_id) {
            self.load(buf, session_id.to_owned());
        }
    }

    fn reload_all(&self) {
        for (buf, c) in self.chats.iter().enumerate() {
            if let Some(id) = c.session_id() {
                self.load(buf, id.to_owned());
            }
        }
    }

    fn session_deleted(&mut self, id: &str) {
        if self.processes.session.as_deref() == Some(id) {
            bone_ui::lua::processes::clear(self);
        }
        if let Some(buf) = self.chat_of(id) {
            self.chats[buf] = ChatBuffer::new(None);
            if buf == self.current {
                self.show_chat(buf);
            }
        }
    }

    pub fn submit(&mut self) {
        self.submit_as(None);
    }

    pub fn submit_as(&mut self, mode: Option<QueueMode>) {
        let text = self.expanded().trim().to_owned();
        if text.is_empty() && self.images.is_empty() {
            return;
        }
        if self.image_reads > 0 {
            return self.error("an image is still being read".into());
        }
        let images = self.images.clone();
        let Some(text) = bone_ui::lua::fire_submit(self, &text, &images) else {
            self.clear_draft();
            self.prompt_changed();
            return;
        };
        if text.trim().is_empty() && self.images.is_empty() {
            return;
        }
        let mode = mode.unwrap_or_else(|| bone_ui::options::queue_mode(&self.lua.dynamic_options));
        let images = std::mem::take(&mut self.images);
        (self.prompt.history_pos, self.prompt.saved) = (None, None);
        self.clear_draft();
        let buf = self.current;
        self.chats[buf].starting = true;
        match self.chats[buf].session_id().map(str::to_owned) {
            Some(session_id) => self.queue(buf, session_id, text, images, mode),
            None => {
                let params = SessionCreateParams {
                    cwd: Some(self.opts.cwd.clone()),
                    incognito: self.chats[buf].incognito,
                };
                self.request::<SessionCreate>(params, move |gui, r| match r {
                    Ok(info) => {
                        let session_id = info.session_id.clone();
                        if let Some(c) = gui.chats.get_mut(buf) {
                            c.session = Some(info);
                        }
                        if buf == gui.current {
                            bone_ui::lua::processes::request(gui, session_id.clone());
                        }
                        gui.queue(buf, session_id, text, images, mode);
                    }
                    Err(e) => gui.unsent(buf, text, images, e),
                });
            }
        }
    }

    fn queue(
        &self,
        buf: usize,
        session_id: String,
        text: String,
        images: Vec<ImageAttachment>,
        mode: QueueMode,
    ) {
        let params = QueueAddParams {
            session_id,
            text: text.clone(),
            mode,
            images: images.clone(),
        };
        self.request::<QueueAdd>(params, move |gui, r| match r {
            Ok(r) => {
                if let Some(c) = gui.chats.get_mut(buf).filter(|c| c.starting) {
                    c.starting = false;
                    if let Some(turn_id) = r.turn_id {
                        c.turn.get_or_insert_with(|| RunningTurn::at(turn_id, None));
                    }
                }
            }
            Err(e) => gui.unsent(buf, text, images, e),
        });
    }

    pub(crate) fn clear_draft(&mut self) {
        self.draft.clear();
        self.images.clear();
        self.draft_epoch += 1;
        self.prompt.pastes.clear();
        self.prompt.reset_buffer("");
        self.cursor_to_end();
    }

    pub(crate) fn dismiss_draft(&mut self) {
        let mut t = self.buffer();
        t.clear_undoable();
        self.set_buffer(&t);
        self.images.clear();
        self.draft_epoch += 1;
    }

    fn unsent(&mut self, buf: usize, mut text: String, images: Vec<ImageAttachment>, e: String) {
        if let Some(c) = self.chats.get_mut(buf) {
            c.starting = false;
        }
        let (draft, imgs) = if buf == self.current {
            (&mut self.draft, &mut self.images)
        } else {
            let d = self.drafts.entry(buf).or_default();
            (&mut d.0, &mut d.1)
        };
        if !draft.is_empty() {
            text = format!("{text}\n{draft}");
        }
        *draft = text;
        imgs.splice(0..0, images);
        if buf == self.current {
            self.cursor_to_end();
            self.prompt_changed();
        }
        self.error(format!("not sent: {e}"));
    }

    pub fn answer(&self, ask_id: u64, answer: Value) {
        self.request::<AskRespond>(AskRespondParams { ask_id, answer }, |gui, r| {
            if let Err(e) = r {
                gui.error(format!("cannot answer: {e}"));
            }
        });
    }

    fn lost(&mut self) {
        let Some(path) = self.opts.reconnect.clone() else {
            self.closed = true;
            return self.error("the bone server closed the connection".into());
        };
        self.error("lost the bone server; reconnecting…".into());
        self.fire_event("server/disconnected", serde_json::json!({}));
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        self.rt.spawn(async move {
            let r = bone_proto::client::reconnect(path, "bone-gui").await;
            let _ = tx.send(Msg::Reconnected(Box::new(r)));
            wake(&repaint);
        });
    }

    fn reconnected(&mut self, r: bone_proto::client::Reconnected) {
        self.client = Arc::new(r.client);
        self.settings = r.settings;
        self.asks = r.asks.into_iter().map(|a| (a.ask_id, a)).collect();
        self.reload_all();
        bone_ui::lua::processes::clear(self);
        let current = self.chats[self.current].session_id().map(str::to_owned);
        bone_ui::lua::processes::follow(self, current);
        self.forward(r.events);
        self.info("reconnected to the bone server".into());
        self.fire_event("server/reconnected", serde_json::json!({}));
    }

    pub fn info(&mut self, text: String) {
        self.status = Some(Status::new(text, false));
    }

    pub fn error(&mut self, text: String) {
        self.status = Some(Status::new(text, true));
    }

    pub fn transcript(&self) -> String {
        self.view.transcript()
    }

    pub fn title(&self) -> String {
        self.chats[self.current].title()
    }

    pub fn running(&self) -> bool {
        let c = &self.chats[self.current];
        c.turn.is_some() || c.starting
    }

    pub fn lua_errors(&self) -> &[String] {
        &self.lua.lua_errors
    }

    pub(crate) fn note_focus(&mut self, focused: bool) {
        let gained = focused && !self.was_focused;
        self.was_focused = focused;
        if gained {
            self.check_config();
        }
    }

    fn check_config(&mut self) {
        if self.config_checking {
            return;
        }
        let Some(dir) = self.opts.config_dir.clone() else {
            return;
        };
        self.config_checking = true;
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        self.rt.spawn(async move {
            let hash = tokio::task::spawn_blocking(move || crate::lua::lua_sources(&dir))
                .await
                .ok();
            let _ = tx.send(Msg::Apply(Box::new(move |gui: &mut Gui| {
                gui.config_checking = false;
                if let Some(hash) = hash {
                    gui.config_seen(hash);
                }
            })));
            wake(&repaint);
        });
    }

    fn config_seen(&mut self, hash: bone_lua::sources::Snapshot) {
        let Some(prev) = self.config_hash.replace(hash) else {
            return;
        };
        if !self.lua.options.autoreload {
            return;
        }
        if self.reload_core && prev.core != hash.core {
            self.request::<CoreReload>(
                ReloadParams { if_changed: true },
                bone_ui::lua::plugins::core_reload_result,
            );
        }
        if prev.ui != hash.ui {
            self.reload_lua();
        }
    }

    pub(crate) fn watch_config(&self) {
        let Some(dir) = self.opts.config_dir.clone() else {
            return;
        };
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        self.rt.spawn(async move {
            let mut last = None;
            let mut pending = None;
            let mut tick = tokio::time::interval(CONFIG_POLL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let dir = dir.clone();
                let Ok(hash) =
                    tokio::task::spawn_blocking(move || crate::lua::lua_sources(&dir)).await
                else {
                    continue;
                };
                let stable = pending.replace(hash) == Some(hash);
                if last == Some(hash) || (last.is_some() && !stable) {
                    continue;
                }
                last = Some(hash);
                let seen = Box::new(move |gui: &mut Gui| gui.config_seen(hash));
                if tx.send(Msg::Apply(seen)).is_err() {
                    return;
                }
                wake(&repaint);
            }
        });
    }
}

const CONFIG_POLL: std::time::Duration = std::time::Duration::from_millis(250);

pub(crate) type Waker = Box<dyn Fn() + Send + Sync>;

fn wake(repaint: &OnceLock<Waker>) {
    if let Some(wake) = repaint.get() {
        wake();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Titlebar {
    Mac,
    Windows,
}

impl Titlebar {
    pub fn native() -> Option<Titlebar> {
        if cfg!(target_os = "macos") {
            Some(Titlebar::Mac)
        } else if cfg!(windows) {
            Some(Titlebar::Windows)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Titlebar::Mac => "mac",
            Titlebar::Windows => "windows",
        }
    }
}

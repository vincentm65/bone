use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use bone_proto::methods::{QueueMode, QueuedMessage};
use bone_proto::types::{
    ActiveTurnInfo, ChatMessage, SessionId, SessionInfo, SessionOwner, ToolCall, ToolTiming,
    TurnId, TurnTiming,
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::index::Index;

const TITLE_CHARS: usize = 80;
const MAX_LOADED: usize = 4;

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub(crate) enum Record {
    Session(Header),
    Message(ChatMessage),
    Compact(Vec<ChatMessage>),
    Summary(Option<Summary>),
    Usage(UsageRecord),
    Model(Pin),
    Cwd(String),
    Title(String),
    Pinned(bool),
    Archived(bool),
    Turn(TurnEnd),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TurnEnd {
    pub messages: usize,
    pub turn: usize,
    #[serde(flatten)]
    pub timing: TurnTiming,
}

pub type Pin = (Option<String>, String);

#[derive(Serialize, Deserialize)]
pub(crate) struct Line {
    #[serde(flatten)]
    pub record: Record,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<ToolTiming>,
}

#[derive(Deserialize)]
struct TimingOf {
    timing: Option<ToolTiming>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub turn_id: TurnId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub through: usize,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standing: Vec<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Header {
    pub session_id: SessionId,
    pub cwd: String,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<SessionOwner>,
}

pub struct Session {
    pub info: SessionInfo,
    pub messages: Vec<ChatMessage>,
    pub summary: Option<Summary>,
    pub chars_per_token: Option<f64>,
    pub replays_reasoning: bool,
    pub tool_chars: usize,
    pub compacting: bool,
    pub generation: u64,
    pub active: Option<ActiveTurn>,
    pub last_outcome: Option<(TurnId, bone_proto::types::TurnOutcome)>,
    pub safe_point: bool,
    pub queue: Vec<QueuedMessage>,
    pub queue_paused: bool,
    pub(crate) turn_rt: Option<(TurnId, Arc<crate::runtime::Runtime>)>,
    pub model: Option<Pin>,
    pub tool_times: BTreeMap<String, ToolTiming>,
    pub turn_ends: Vec<TurnEnd>,
    pub client: Option<String>,
    moves: Vec<Move>,
    next_turn: TurnId,
    file: Option<File>,
    path: PathBuf,
    index: Option<Arc<Index>>,
    queue_path: PathBuf,
    queue_dirty: Cell<bool>,
}

struct Move {
    at: usize,
    from: String,
    to: String,
}

fn moved(moves: &mut Vec<Move>, at: usize, from: &str, to: String) {
    let from = match moves.last() {
        Some(last) if last.at == at => moves.pop().unwrap().from,
        _ => from.to_owned(),
    };
    if from != to {
        moves.push(Move { at, from, to });
    }
}

static QUEUE_ID: AtomicU64 = AtomicU64::new(0);

fn queue_id() -> u64 {
    let clock = SystemTime::now().duration_since(UNIX_EPOCH);
    QUEUE_ID.fetch_max(clock.map_or(0, |d| d.as_micros() as u64), Ordering::Relaxed);
    QUEUE_ID.fetch_add(1, Ordering::Relaxed) + 1
}

pub struct ActiveTurn {
    pub turn_id: TurnId,
    pub cancel: CancellationToken,
    pub closing: bool,
    pub after_cancel: usize,
    pub began_at: u64,
    pub started_at: Option<u64>,
    pub step: Option<String>,
    pub call: Option<ToolCall>,
    pub tokens: u64,
    pub active_tools: BTreeMap<String, u64>,
}

impl Session {
    pub fn active_info(&self) -> Option<ActiveTurnInfo> {
        let a = self.active.as_ref()?;
        Some(ActiveTurnInfo {
            turn_id: a.turn_id,
            started_at: a.started_at.unwrap_or(a.began_at),
            step: a.step.clone(),
            call: a.call.clone(),
            tokens: a.tokens,
        })
    }

    pub fn info_with_active(&self) -> SessionInfo {
        let mut info = self.info.clone();
        info.active = self.active_info();
        info
    }
    pub(crate) fn set_replays_reasoning(&mut self, replays_reasoning: bool) {
        if self.replays_reasoning != replays_reasoning {
            self.chars_per_token = None;
            self.replays_reasoning = replays_reasoning;
        }
    }
    fn write(&mut self, record: Record, timing: Option<ToolTiming>) -> std::io::Result<()> {
        (self.file.as_mut()).map_or(Ok(()), |f| write_line(f, record, timing))
    }

    fn sync(&self) -> std::io::Result<()> {
        self.file.as_ref().map_or(Ok(()), File::sync_data)
    }

    pub fn push(&mut self, msg: ChatMessage) -> std::io::Result<()> {
        if self.info.title.is_none() {
            self.info.title = title_of(&msg);
        }
        let written = self.write(Record::Message(msg.clone()), None);
        self.messages.push(msg);
        self.reindex();
        written
    }

    pub fn push_timed(&mut self, msg: ChatMessage, timing: ToolTiming) -> std::io::Result<()> {
        if let ChatMessage::Tool { call_id, .. } = &msg {
            self.tool_times.insert(call_id.clone(), timing);
        }
        let written = self.write(Record::Message(msg.clone()), Some(timing));
        self.messages.push(msg);
        self.reindex();
        written
    }

    pub fn turn_ended(&mut self, timing: TurnTiming) -> std::io::Result<()> {
        let turn = (self.messages.iter())
            .filter(|m| matches!(m, ChatMessage::User { .. }))
            .count();
        let end = TurnEnd {
            messages: self.messages.len(),
            turn,
            timing,
        };
        self.turn_ends.push(end.clone());
        let written = self.write(Record::Turn(end), None);
        self.reindex();
        written
    }

    pub fn usage(&mut self, usage: UsageRecord) -> std::io::Result<()> {
        let written = self.write(Record::Usage(usage), None);
        self.reindex();
        written
    }

    pub fn pin(&mut self, model: Pin) -> std::io::Result<()> {
        self.model = Some(model.clone());
        self.write(Record::Model(model), None)
    }

    pub fn set(
        &mut self,
        title: Option<&str>,
        pinned: Option<bool>,
        archived: Option<bool>,
    ) -> std::io::Result<bool> {
        let mut records = Vec::new();
        if let Some(t) = title.filter(|t| self.info.title.as_deref() != Some(t)) {
            records.push(Record::Title(t.to_owned()));
        }
        records.extend((pinned.filter(|&p| p != self.info.pinned)).map(Record::Pinned));
        records.extend((archived.filter(|&a| a != self.info.archived)).map(Record::Archived));
        for r in &records {
            self.write(r.clone(), None)?;
            apply(&mut self.info, r);
        }
        let changed = !records.is_empty();
        if changed {
            self.reindex();
        }
        Ok(changed)
    }

    pub fn cd(&mut self, cwd: String) -> std::io::Result<()> {
        self.write(Record::Cwd(cwd.clone()), None)?;
        self.sync()?;
        moved(
            &mut self.moves,
            self.messages.len(),
            &self.info.cwd,
            cwd.clone(),
        );
        self.info.cwd = cwd;
        self.reindex();
        Ok(())
    }

    fn reindex(&self) {
        if let Some(index) = &self.index
            && let Err(e) = index.sync(&self.info.session_id, &self.path)
        {
            eprintln!("bone: session index: {e}");
        }
    }

    pub fn enqueue_with_images(
        &mut self,
        text: String,
        mode: QueueMode,
        images: Vec<bone_proto::types::ImageAttachment>,
        source: Option<String>,
    ) -> u64 {
        let id = queue_id();
        self.queue.push(QueuedMessage {
            id,
            text,
            mode,
            created_at: now(),
            images,
            source,
        });
        id
    }

    pub fn take_steer(&mut self) -> Vec<QueuedMessage> {
        let (steer, rest) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(|q| q.mode == QueueMode::Steer);
        self.queue = rest;
        steer
    }

    pub fn has_steer(&self) -> bool {
        self.queue.iter().any(|q| q.mode == QueueMode::Steer)
    }

    pub fn save_queue(&self) -> std::io::Result<()> {
        if self.info.incognito {
            return Ok(());
        }
        self.queue_dirty.set(true);
        if self.queue.is_empty() {
            match std::fs::remove_file(&self.queue_path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else {
            let tmp = self.queue_path.with_extension("json.tmp");
            let text = serde_json::to_vec(&self.queue).map_err(std::io::Error::other)?;
            let mut f = File::create(&tmp)?;
            f.write_all(&text)?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.queue_path)?;
        }
        self.queue_dirty.set(false);
        Ok(())
    }

    pub fn compact(&mut self, messages: Vec<ChatMessage>) -> std::io::Result<()> {
        let written = self
            .write(Record::Compact(messages.clone()), None)
            .and_then(|()| self.sync());
        let kept = same_start(&self.messages, &messages);
        self.turn_ends.retain(|t| t.messages <= kept);
        self.messages = messages;
        self.summary = None;
        self.moves.clear();
        self.generation += 1;
        self.reindex();
        written
    }

    pub fn summarize(&mut self, summary: Option<Summary>) -> std::io::Result<()> {
        let written = self
            .write(Record::Summary(summary.clone()), None)
            .and_then(|()| self.sync());
        self.summary = summary;
        written
    }

    pub fn context(&self) -> Vec<ChatMessage> {
        let summary = (self.summary.as_ref()).filter(|s| s.through <= self.messages.len());
        let through = summary.map_or(0, |s| s.through);
        let mut tail = self.messages[through..].to_vec();
        for m in self.moves.iter().filter(|m| m.at >= through) {
            let user = tail[m.at - through..].iter_mut().find_map(|msg| match msg {
                ChatMessage::User { content, .. } => Some(content),
                _ => None,
            });
            if let Some(content) = user {
                *content = format!(
                    "[The working directory changed from {from} to {to}. Relative paths \
                     earlier in this conversation were in {from}.]\n\n{content}",
                    from = m.from,
                    to = m.to,
                );
            }
        }
        let messages = match summary {
            Some(sum) => {
                let mut out = vec![crate::compact::context_message(
                    &sum.text,
                    &self.messages[..sum.through],
                    &sum.standing,
                    sum.through < self.messages.len(),
                )];
                out.extend(tail);
                out
            }
            None => tail,
        };
        crate::transcript::repair(messages)
    }

    pub fn writable(&self) -> bool {
        self.active.is_none() || self.safe_point
    }

    pub fn next_turn_id(&mut self) -> TurnId {
        self.next_turn += 1;
        self.next_turn
    }
}

pub type SessionHandle = Arc<Mutex<Session>>;

pub struct SessionStore {
    dir: PathBuf,
    loaded: Mutex<HashMap<SessionId, (SessionHandle, u64)>>,
    tick: AtomicU64,
    loading: Mutex<()>,
    index: Option<Arc<Index>>,
    usage_log: PathBuf,
    usage_lock: Mutex<()>,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("no such session: {0}")]
    NotFound(String),
    #[error("session storage: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt session file {0}: {1}")]
    Corrupt(PathBuf, String),
}

impl SessionStore {
    pub fn new(data_dir: &Path) -> Self {
        let index = match Index::open(&data_dir.join("index.db")) {
            Ok(i) => Some(Arc::new(i)),
            Err(e) => {
                eprintln!("bone: session index unavailable: {e}");
                None
            }
        };
        SessionStore {
            dir: data_dir.join("sessions"),
            loaded: Mutex::new(HashMap::new()),
            tick: Default::default(),
            loading: Mutex::new(()),
            index,
            usage_log: data_dir.join("usage.jsonl"),
            usage_lock: Mutex::new(()),
        }
    }

    pub fn create(&self, cwd: String) -> Result<SessionHandle, SessionError> {
        self.create_with(cwd, None, &[], None, None, false)
    }

    pub(crate) fn create_with(
        &self,
        cwd: String,
        owner: Option<SessionOwner>,
        messages: &[ChatMessage],
        summary: Option<Summary>,
        model: Option<Pin>,
        incognito: bool,
    ) -> Result<SessionHandle, SessionError> {
        let header = Header {
            session_id: uuid::Uuid::now_v7().to_string(),
            cwd,
            created_at: now(),
            parent: None,
            owner,
        };
        let info = SessionInfo {
            session_id: header.session_id.clone(),
            cwd: header.cwd.clone(),
            created_at: header.created_at,
            title: messages.iter().find_map(title_of),
            parent: header.parent.clone(),
            owner: header.owner.clone(),
            incognito,
            ..Default::default()
        };
        let file = if incognito {
            None
        } else {
            std::fs::create_dir_all(&self.dir)?;
            let path = self.path(&header.session_id);
            let mut file = OpenOptions::new()
                .create_new(true)
                .append(true)
                .open(&path)?;
            write_record(&mut file, Record::Session(header))?;
            for m in messages {
                write_record(&mut file, Record::Message(m.clone()))?;
            }
            if summary.is_some() {
                write_record(&mut file, Record::Summary(summary.clone()))?;
            }
            if let Some(model) = &model {
                write_record(&mut file, Record::Model(model.clone()))?;
            }
            Some(file)
        };
        let users = messages
            .iter()
            .filter(|m| matches!(m, ChatMessage::User { .. }))
            .count();
        let id = info.session_id.clone();
        let session = self.open(info, messages.to_vec(), summary, model, users, file);
        session.lock().unwrap().reindex();
        Ok(self.keep(&id, session))
    }

    pub fn get(&self, id: &str) -> Result<SessionHandle, SessionError> {
        if let Some(s) = self.held(id) {
            return Ok(s);
        }
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(SessionError::NotFound(id.to_owned()));
        }
        let _loading = self.loading.lock().unwrap();
        if let Some(s) = self.held(id) {
            return Ok(s);
        }
        let path = self.path(id);
        let Loaded {
            info,
            messages,
            summary,
            good_len,
            users,
            model,
            tool_times,
            turn_ends,
            moves,
        } = match read_file(&path, usize::MAX) {
            Ok(r) => r,
            Err(SessionError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SessionError::NotFound(id.to_owned()));
            }
            Err(e) => return Err(e),
        };
        if std::fs::metadata(&path)?.len() > good_len {
            OpenOptions::new()
                .write(true)
                .open(&path)?
                .set_len(good_len)?;
        }
        let file = OpenOptions::new().append(true).open(&path)?;
        let session = self.open(info, messages, summary, model, users, Some(file));
        session.lock().unwrap().tool_times = tool_times;
        session.lock().unwrap().turn_ends = turn_ends;
        session.lock().unwrap().moves = moves;
        Ok(self.keep(id, session))
    }

    fn held(&self, id: &str) -> Option<SessionHandle> {
        let mut loaded = self.loaded.lock().unwrap();
        let (s, used) = loaded.get_mut(id)?;
        *used = self.tick.fetch_add(1, Ordering::Relaxed);
        Some(s.clone())
    }

    fn open(
        &self,
        info: SessionInfo,
        messages: Vec<ChatMessage>,
        summary: Option<Summary>,
        model: Option<Pin>,
        users: usize,
        file: Option<File>,
    ) -> SessionHandle {
        let path = self.path(&info.session_id);
        let queue_path = self.queue_path(&info.session_id);
        let saved: Vec<QueuedMessage> = match info.incognito {
            true => Vec::new(),
            false => std::fs::read_to_string(&queue_path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
        };
        let index = (!info.incognito).then(|| self.index.clone()).flatten();
        let last = saved.iter().map(|q| q.id).max().unwrap_or(0);
        QUEUE_ID.fetch_max(last, Ordering::Relaxed);
        Arc::new(Mutex::new(Session {
            queue_path,
            queue_dirty: Cell::new(false),
            queue_paused: !saved.is_empty(),
            queue: saved,
            turn_rt: None,
            info,
            messages,
            summary,
            chars_per_token: None,
            replays_reasoning: false,
            tool_chars: 0,
            compacting: false,
            generation: 0,
            active: None,
            last_outcome: None,
            safe_point: false,
            model,
            tool_times: BTreeMap::new(),
            turn_ends: Vec::new(),
            client: None,
            moves: Vec::new(),
            next_turn: users as TurnId,
            file,
            path,
            index,
        }))
    }

    fn keep(&self, id: &str, session: SessionHandle) -> SessionHandle {
        let mut loaded = self.loaded.lock().unwrap();
        let used = self.tick.fetch_add(1, Ordering::Relaxed);
        let session = loaded
            .entry(id.to_owned())
            .or_insert((session, used))
            .0
            .clone();
        while loaded.len() > MAX_LOADED {
            let idle = (loaded.iter())
                .filter(|(_, (s, _))| {
                    Arc::strong_count(s) == 1
                        && s.try_lock().is_ok_and(|s| {
                            !s.info.incognito
                                && s.active.is_none()
                                && s.queue.is_empty()
                                && !s.queue_dirty.get()
                                && !s.compacting
                        })
                })
                .min_by_key(|(_, (_, used))| *used)
                .map(|(id, _)| id.clone());
            let Some(idle) = idle else { break };
            loaded.remove(&idle);
        }
        session
    }

    pub fn delete(&self, id: &str) -> Result<(), SessionError> {
        let incognito = match self.get(id) {
            Ok(s) => s.lock().unwrap().info.incognito,
            Err(SessionError::Corrupt(..)) => false,
            Err(SessionError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidData => false,
            Err(e) => return Err(e),
        };
        self.loaded.lock().unwrap().remove(id);
        if incognito {
            return Ok(());
        }
        std::fs::remove_file(self.path(id))?;
        let _ = std::fs::remove_file(self.queue_path(id));
        if let Some(index) = &self.index {
            let _ = index.remove(id);
        }
        Ok(())
    }

    pub fn record_usage(&self, session: Option<&str>, mut usage: UsageRecord) {
        if let Some(s) = session.and_then(|id| self.get(id).ok()) {
            let mut s = s.lock().unwrap();
            usage.turn_id = s.active.as_ref().map_or(0, |a| a.turn_id);
            let _ = s.usage(usage);
            return;
        }
        let _guard = self.usage_lock.lock().unwrap();
        let written = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.usage_log)
            .and_then(|mut f| write_record(&mut f, Record::Usage(usage)));
        if written.is_ok()
            && let Some(index) = &self.index
            && let Err(e) = index.sync("", &self.usage_log)
        {
            eprintln!("bone: session index: {e}");
        }
    }

    pub fn index(&self) -> Option<&Arc<Index>> {
        self.index.as_ref()
    }

    pub fn catch_up(&self) -> bool {
        let Some(index) = &self.index else {
            return false;
        };
        let files = self.files();
        let mut grew = false;
        for (id, path) in &files {
            match index.sync(id, path) {
                Ok(g) => grew |= g,
                Err(e) => eprintln!("bone: session index: {id}: {e}"),
            }
        }
        let ids: Vec<String> = files.into_iter().map(|(id, _)| id).collect();
        let _ = index.retain(&ids);
        if self.usage_log.exists() {
            let _guard = self.usage_lock.lock().unwrap();
            let _ = index.sync("", &self.usage_log);
        }
        grew
    }

    fn files(&self) -> Vec<(SessionId, PathBuf)> {
        let entries = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        (entries.map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
            .collect()
    }

    fn queue_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.queue.json"))
    }

    pub fn active(&self) -> Vec<SessionId> {
        let sessions: Vec<_> = self
            .loaded
            .lock()
            .unwrap()
            .iter()
            .map(|(id, (session, _))| (id.clone(), session.clone()))
            .collect();
        sessions
            .into_iter()
            .filter_map(|(id, session)| session.lock().unwrap().active.is_some().then_some(id))
            .collect()
    }
    pub fn list(&self) -> Result<Vec<SessionInfo>, SessionError> {
        let loaded = self.loaded.lock().unwrap().clone();
        let index = self.index.as_ref();
        let mut indexed = index.and_then(|i| i.sessions().ok()).unwrap_or_default();
        let mut out: Vec<SessionInfo> = (self.files().into_iter())
            .filter_map(|(id, path)| match loaded.get(&id) {
                Some((s, _)) => Some(s.lock().unwrap().info_with_active()),
                None => (indexed.remove(&id)).or_else(|| read_file(&path, 1).ok().map(|l| l.info)),
            })
            .collect();
        out.extend((loaded.values()).filter_map(|(s, _)| {
            let s = s.lock().unwrap();
            s.info.incognito.then(|| s.info_with_active())
        }));
        out.sort_by(|a, b| b.session_id.cmp(&a.session_id));
        Ok(out)
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.jsonl"))
    }
}

struct Loaded {
    info: SessionInfo,
    messages: Vec<ChatMessage>,
    summary: Option<Summary>,
    good_len: u64,
    users: usize,
    model: Option<Pin>,
    tool_times: BTreeMap<String, ToolTiming>,
    turn_ends: Vec<TurnEnd>,
    moves: Vec<Move>,
}

fn read_file(path: &Path, max_user: usize) -> Result<Loaded, SessionError> {
    let corrupt = |why: String| SessionError::Corrupt(path.to_owned(), why);
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let header = match serde_json::from_str::<Record>(&line) {
        Ok(Record::Session(h)) => h,
        _ => return Err(corrupt("missing session header".into())),
    };
    let mut loaded = Loaded {
        info: SessionInfo {
            session_id: header.session_id,
            cwd: header.cwd,
            created_at: header.created_at,
            title: None,
            parent: header.parent,
            owner: header.owner,
            ..Default::default()
        },
        messages: Vec::new(),
        summary: None,
        good_len: line.len() as u64,
        users: 0,
        model: None,
        tool_times: BTreeMap::new(),
        turn_ends: Vec::new(),
        moves: Vec::new(),
    };
    let mut buf = Vec::new();
    for n in 2.. {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        loaded.good_len += buf.len() as u64;
        let line = String::from_utf8_lossy(&buf);
        match serde_json::from_str::<Record>(&line) {
            Ok(Record::Usage(_)) => {}
            Ok(r @ (Record::Title(_) | Record::Pinned(_) | Record::Archived(_))) => {
                apply(&mut loaded.info, &r)
            }
            Ok(Record::Message(msg)) => {
                if loaded.info.title.is_none() {
                    loaded.info.title = title_of(&msg);
                }
                let is_user = matches!(msg, ChatMessage::User { .. });
                if let ChatMessage::Tool { call_id, .. } = &msg
                    && line.contains("\"timing\"")
                    && let Ok(TimingOf { timing: Some(t) }) = serde_json::from_str(&line)
                {
                    loaded.tool_times.insert(call_id.clone(), t);
                }
                loaded.messages.push(msg);
                if is_user {
                    loaded.users += 1;
                    if loaded.users >= max_user {
                        break;
                    }
                }
            }
            Ok(Record::Turn(end)) => loaded.turn_ends.push(end),
            Ok(Record::Compact(messages)) => {
                let kept = same_start(&loaded.messages, &messages);
                loaded.turn_ends.retain(|t| t.messages <= kept);
                loaded.messages = messages;
                loaded.summary = None;
                loaded.moves.clear();
            }
            Ok(Record::Cwd(cwd)) => {
                let at = loaded.messages.len();
                moved(&mut loaded.moves, at, &loaded.info.cwd, cwd.clone());
                loaded.info.cwd = cwd;
            }
            Ok(Record::Summary(summary)) => loaded.summary = summary,
            Ok(Record::Model(model)) => loaded.model = Some(model),
            Ok(Record::Session(_)) => return Err(corrupt(format!("second header at line {n}"))),
            Err(e) => {
                eprintln!("bone: {}: skipped damaged line {n}: {e}", path.display());
                loaded.users += 1;
            }
        }
    }
    Ok(loaded)
}

fn same_start(a: &[ChatMessage], b: &[ChatMessage]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

fn apply(info: &mut SessionInfo, record: &Record) {
    match record {
        Record::Title(t) => info.title = Some(t.clone()),
        Record::Pinned(p) => info.pinned = *p,
        Record::Archived(a) => info.archived = *a,
        _ => {}
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn write_record(file: &mut File, record: Record) -> std::io::Result<()> {
    write_line(file, record, None)
}

fn write_line(file: &mut File, record: Record, timing: Option<ToolTiming>) -> std::io::Result<()> {
    let line = Line {
        record,
        at: Some(now()),
        timing,
    };
    let mut line = serde_json::to_vec(&line).map_err(std::io::Error::other)?;
    line.push(b'\n');
    file.write_all(&line)
}

pub(crate) fn title_of(msg: &ChatMessage) -> Option<String> {
    let ChatMessage::User {
        content, images, ..
    } = msg
    else {
        return None;
    };
    let line = content
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .or_else(|| images.first().map(|i| i.name.as_str()))?;
    Some(match line.char_indices().nth(TITLE_CHARS) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_persist_reload_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let a = store.create("/work".into()).unwrap();
        let id = a.lock().unwrap().info.session_id.clone();
        {
            let mut s = a.lock().unwrap();
            s.push(ChatMessage::User {
                content: "\n  fix the bug  \nplease".into(),
                images: Vec::new(),
                source: None,
            })
            .unwrap();
            s.push(ChatMessage::Assistant {
                content: "done".into(),
                reasoning: String::new(),
                tool_calls: vec![],
                reasoning_state: None,
            })
            .unwrap();
        }
        let b = store.create("/other".into()).unwrap();
        let b_id = b.lock().unwrap().info.session_id.clone();

        let fresh = SessionStore::new(dir.path());
        let listed = fresh.list().unwrap();
        assert_eq!(
            listed.iter().map(|i| &i.session_id).collect::<Vec<_>>(),
            vec![&b_id, &id]
        );
        assert_eq!(listed[1].title.as_deref(), Some("fix the bug"));

        let loaded = fresh.get(&id).unwrap();
        let s = loaded.lock().unwrap();
        assert_eq!(s.info.cwd, "/work");
        assert_eq!(s.messages.len(), 2);
        assert!(Arc::ptr_eq(&loaded, &fresh.get(&id).unwrap()));
    }

    #[test]
    fn summaries_survive_reloads_and_seeded_creation() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let a = store.create("/work".into()).unwrap();
        let id = a.lock().unwrap().info.session_id.clone();
        let user = |t: &str| ChatMessage::User {
            content: t.into(),
            images: Vec::new(),
            source: None,
        };
        {
            let mut s = a.lock().unwrap();
            for t in ["q1", "q2", "q3"] {
                s.push(user(t)).unwrap();
            }
            s.summarize(Some(Summary {
                through: 2,
                text: "S".into(),
                ..Default::default()
            }))
            .unwrap();
            let covered = s.messages[..2].to_vec();
            assert_eq!(
                s.context(),
                vec![
                    crate::compact::context_message("S", &covered, &[], true),
                    user("q3"),
                ]
            );
        }

        let fresh = SessionStore::new(dir.path());
        let loaded = fresh.get(&id).unwrap();
        assert_eq!(loaded.lock().unwrap().messages.len(), 3);
        assert_eq!(loaded.lock().unwrap().context().len(), 2);

        let seeded = {
            let s = loaded.lock().unwrap();
            fresh
                .create_with(
                    s.info.cwd.clone(),
                    None,
                    &s.messages,
                    s.summary.clone(),
                    None,
                    false,
                )
                .unwrap()
        };
        assert_eq!(seeded.lock().unwrap().context().len(), 2);
        assert_eq!(seeded.lock().unwrap().info.parent, None);

        let mut s = loaded.lock().unwrap();
        s.summarize(None).unwrap();
        assert_eq!(s.context().len(), 3);
        s.summarize(Some(Summary {
            through: 1,
            text: "T".into(),
            ..Default::default()
        }))
        .unwrap();
        s.compact(vec![user("restart")]).unwrap();
        assert_eq!(s.context(), vec![user("restart")]);
        drop(s);
        let again = SessionStore::new(dir.path()).get(&id).unwrap();
        assert_eq!(again.lock().unwrap().summary, None);
    }

    #[test]
    fn seeded_creation_persists_summary_model_and_turn_ids() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let messages = vec![
            ChatMessage::User {
                content: "first".into(),
                images: Vec::new(),
                source: None,
            },
            ChatMessage::Assistant {
                content: "reply".into(),
                reasoning: String::new(),
                tool_calls: vec![],
                reasoning_state: None,
            },
            ChatMessage::User {
                content: "second".into(),
                images: Vec::new(),
                source: None,
            },
        ];
        let summary = Some(Summary {
            through: 2,
            text: "earlier exchange".into(),
            ..Default::default()
        });
        let model: Pin = (Some("provider".into()), "model".into());
        let seeded = store
            .create_with(
                "/work".into(),
                None,
                &messages,
                summary.clone(),
                Some(model.clone()),
                false,
            )
            .unwrap();
        let id = {
            let mut s = seeded.lock().unwrap();
            assert_eq!(s.info.parent, None);
            assert_eq!(s.info.title.as_deref(), Some("first"));
            assert_eq!(s.messages, messages);
            assert_eq!(s.summary, summary);
            assert_eq!(s.model, Some(model.clone()));
            assert_eq!(s.next_turn_id(), 3);
            s.info.session_id.clone()
        };
        let fresh = SessionStore::new(dir.path());
        let loaded = fresh.get(&id).unwrap();
        let mut s = loaded.lock().unwrap();
        assert_eq!(s.info.parent, None);
        assert_eq!(s.messages, messages);
        assert_eq!(s.summary, summary);
        assert_eq!(s.model, Some(model));
        assert_eq!(s.context().len(), 2);
        assert_eq!(s.next_turn_id(), 3);
    }

    #[test]
    fn legacy_parent_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let session = store.create("/work".into()).unwrap();
        let id = session.lock().unwrap().info.session_id.clone();
        let parent = uuid::Uuid::now_v7().to_string();
        let mut header: serde_json::Value =
            serde_json::from_str(std::fs::read_to_string(store.path(&id)).unwrap().trim()).unwrap();
        header["data"]["parent"] = serde_json::json!(parent);
        std::fs::write(store.path(&id), format!("{header}\n")).unwrap();
        let fresh = SessionStore::new(dir.path());
        assert_eq!(
            fresh.get(&id).unwrap().lock().unwrap().info.parent,
            Some(parent)
        );
    }

    #[test]
    fn recovers_from_torn_tail() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let s = store.create("/w".into()).unwrap();
        let id = s.lock().unwrap().info.session_id.clone();
        s.lock()
            .unwrap()
            .push(ChatMessage::User {
                content: "hi".into(),
                images: Vec::new(),
                source: None,
            })
            .unwrap();
        let path = dir.path().join(format!("sessions/{id}.jsonl"));
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{\"kind\":\"mess")
            .unwrap();

        let fresh = SessionStore::new(dir.path());
        let s = fresh.get(&id).unwrap();
        s.lock()
            .unwrap()
            .push(ChatMessage::User {
                content: "again".into(),
                images: Vec::new(),
                source: None,
            })
            .unwrap();
        let again = SessionStore::new(dir.path()).get(&id).unwrap();
        assert_eq!(again.lock().unwrap().messages.len(), 2);
    }

    #[test]
    fn a_damaged_line_mid_file_is_skipped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let s = store.create("/w".into()).unwrap();
        let id = s.lock().unwrap().info.session_id.clone();
        let user = |t: &str| ChatMessage::User {
            content: t.into(),
            images: Vec::new(),
            source: None,
        };
        s.lock().unwrap().push(user("one")).unwrap();
        let path = dir.path().join(format!("sessions/{id}.jsonl"));
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"\xff\xfe\0{\"kind\":\"mess\n")
            .unwrap();
        s.lock().unwrap().push(user("two")).unwrap();
        drop(s);
        let len = std::fs::metadata(&path).unwrap().len();

        let fresh = SessionStore::new(dir.path());
        let s = fresh.get(&id).unwrap();
        assert_eq!(s.lock().unwrap().messages, [user("one"), user("two")]);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        s.lock().unwrap().push(user("three")).unwrap();
        drop(s);
        let again = SessionStore::new(dir.path());
        assert_eq!(again.get(&id).unwrap().lock().unwrap().messages.len(), 3);
        assert_eq!(
            rows(&again, "SELECT count(*) FROM messages"),
            [[serde_json::json!(3)]]
        );
    }

    #[test]
    fn rejects_unknown_and_path_like_ids() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        for id in ["../../etc/passwd", "0190a1b2-0000-7000-8000-000000000000"] {
            assert!(
                matches!(store.get(id), Err(SessionError::NotFound(_))),
                "{id}"
            );
        }
    }

    fn rows(store: &SessionStore, sql: &str) -> Vec<Vec<serde_json::Value>> {
        let out = store
            .index()
            .unwrap()
            .query(sql, &serde_json::Value::Null)
            .unwrap();
        serde_json::from_value(out["rows"].clone()).unwrap()
    }

    #[test]
    fn the_index_follows_the_files_and_rebuilds_from_them() {
        use bone_proto::types::ToolCall;
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let s = store.create("/w".into()).unwrap();
        let id = s.lock().unwrap().info.session_id.clone();
        {
            let mut s = s.lock().unwrap();
            s.push(ChatMessage::User {
                content: "find the walrus".into(),
                images: Vec::new(),
                source: None,
            })
            .unwrap();
            s.push(ChatMessage::Assistant {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "shell".into(),
                        arguments: "{}".into(),
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "edit_file".into(),
                        arguments: "{}".into(),
                    },
                ],
                reasoning_state: None,
            })
            .unwrap();
            s.usage(UsageRecord {
                turn_id: 1,
                provider: Some("main".into()),
                model: "m1".into(),
                input_tokens: 100,
                output_tokens: 7,
                context_tokens: None,
                cached_tokens: None,
                source: None,
            })
            .unwrap();
            for (call, err) in [("a", false), ("b", true)] {
                s.push(ChatMessage::Tool {
                    images: Vec::new(),
                    call_id: call.into(),
                    content: "out".into(),
                    is_error: err,
                })
                .unwrap();
            }
            s.push(ChatMessage::Assistant {
                content: "the walrus is in the attic".into(),
                reasoning: String::new(),
                tool_calls: vec![],
                reasoning_state: None,
            })
            .unwrap();
        }
        (s.lock().unwrap().set(Some("Walrus hunt"), Some(true), None)).unwrap();
        let summary = "SELECT coalesce(renamed, title), messages FROM sessions";
        let tools = "SELECT name, is_error FROM tool_calls ORDER BY name";
        let usage = "SELECT model, input_tokens, output_tokens FROM usage";
        let search = "SELECT role, seq FROM search WHERE search MATCH 'walrus' ORDER BY seq";
        let check = |store: &SessionStore| {
            assert_eq!(rows(store, summary), [[json!("Walrus hunt"), json!(5)]]);
            assert_eq!(
                rows(store, tools),
                [[json!("edit_file"), json!(1)], [json!("shell"), json!(0)]]
            );
            assert_eq!(rows(store, usage), [[json!("m1"), json!(100), json!(7)]]);
            assert_eq!(
                rows(store, search),
                [[json!("user"), json!(1)], [json!("assistant"), json!(5)]]
            );
        };
        check(&store);

        drop(store);
        drop(s);
        for f in ["index.db", "index.db-wal", "index.db-shm"] {
            let _ = std::fs::remove_file(dir.path().join(f));
        }
        let store = SessionStore::new(dir.path());
        store.catch_up();
        check(&store);

        let path = store.path(&id);
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"kind":"message","data":{"role":"user","content":"x"}"#)
            .unwrap();
        store.catch_up();
        assert_eq!(rows(&store, "SELECT messages FROM sessions"), [[json!(5)]]);
        std::fs::remove_file(&path).unwrap();
        store.catch_up();
        assert!(rows(&store, "SELECT * FROM sessions").is_empty());
        assert!(rows(&store, "SELECT * FROM usage").is_empty());
    }

    #[test]
    fn queries_are_read_only_and_take_parameters() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        store.create("/a".into()).unwrap();
        store.create("/b".into()).unwrap();
        let index = store.index().unwrap();
        index
            .query("DELETE FROM sessions", &serde_json::Value::Null)
            .unwrap_err();
        let out = index
            .query("SELECT count(*) FROM sessions", &serde_json::Value::Null)
            .unwrap();
        assert_eq!(out["rows"], json!([[2]]));
        let out = index
            .query("SELECT cwd FROM sessions WHERE cwd = ?1", &json!(["/b"]))
            .unwrap();
        assert_eq!(out["rows"], json!([["/b"]]));
        let out = index
            .query(
                "SELECT count(*) AS n FROM sessions WHERE cwd != :cwd",
                &json!({"cwd": "/b"}),
            )
            .unwrap();
        assert_eq!(
            out,
            json!({"columns": ["n"], "rows": [[1]], "truncated": false})
        );
        assert!(index.query("SELEC nope", &serde_json::Value::Null).is_err());
    }

    #[test]
    fn incognito_sessions_never_reach_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        store.create("/plain".into()).unwrap();
        let s = (store.create_with("/w".into(), None, &[], None, None, true)).unwrap();
        let id = s.lock().unwrap().info.session_id.clone();
        {
            let mut s = s.lock().unwrap();
            assert!(s.info.incognito);
            let user = ChatMessage::User {
                content: "secret question".into(),
                images: Vec::new(),
                source: None,
            };
            let reply: ChatMessage = serde_json::from_value(
                serde_json::json!({ "role": "assistant", "content": "secret reply" }),
            )
            .unwrap();
            s.push(user.clone()).unwrap();
            s.push(reply).unwrap();
            s.set(Some("secret title"), Some(true), None).unwrap();
            s.cd("/secret-dir".into()).unwrap();
            s.pin((Some("p".into()), "secret-model".into())).unwrap();
            s.summarize(Some(Summary {
                through: 1,
                text: "secret summary".into(),
                ..Default::default()
            }))
            .unwrap();
            s.compact(vec![user]).unwrap();
            s.enqueue_with_images("secret queued".into(), QueueMode::Next, Vec::new(), None);
            s.save_queue().unwrap();
            assert_eq!(s.messages.len(), 1);
            assert_eq!(s.info.title.as_deref(), Some("secret title"));
        }
        for _ in 0..MAX_LOADED + 4 {
            store.create("/more".into()).unwrap();
        }
        store.catch_up();
        assert!(store.get(&id).is_ok());
        let listed = store.list().unwrap();
        assert!(listed.iter().any(|i| i.session_id == id && i.incognito));
        assert!(!store.index().unwrap().sessions().unwrap().contains_key(&id));
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out)
                } else {
                    out.push(p)
                }
            }
        }
        let mut files = Vec::new();
        walk(dir.path(), &mut files);
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("secret"), "{} has the chat", f.display());
            assert!(!text.contains(&id), "{} has its id", f.display());
        }
        store.delete(&id).unwrap();
        assert!(store.get(&id).is_err());
        assert!(!store.list().unwrap().iter().any(|i| i.session_id == id));
    }

    #[test]
    fn files_from_before_timestamps_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let id = uuid::Uuid::now_v7().to_string();
        std::fs::create_dir_all(dir.path().join("sessions")).unwrap();
        std::fs::write(
            store.path(&id),
            format!(
                "{{\"kind\":\"session\",\"data\":{{\"session_id\":\"{id}\",\"cwd\":\"/w\",\"created_at\":5}}}}\n\
                 {{\"kind\":\"message\",\"data\":{{\"role\":\"user\",\"content\":\"old\"}}}}\n"
            ),
        )
        .unwrap();
        let s = store.get(&id).unwrap();
        assert_eq!(s.lock().unwrap().messages.len(), 1);
        store.catch_up();
        let out = rows(&store, "SELECT updated_at, messages FROM sessions");
        assert_eq!(out, [[serde_json::json!(5), serde_json::json!(1)]]);
    }

    #[test]
    fn idle_sessions_past_the_cap_are_dropped_and_load_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let held = store.create("/held".into()).unwrap();
        let first = store.create("/first".into()).unwrap();
        let first_id = first.lock().unwrap().info.session_id.clone();
        first
            .lock()
            .unwrap()
            .push(ChatMessage::User {
                content: "kept on disk".into(),
                images: Vec::new(),
                source: None,
            })
            .unwrap();
        drop(first);
        for _ in 0..MAX_LOADED + 4 {
            store.create("/more".into()).unwrap();
        }
        let loaded = store.loaded.lock().unwrap();
        assert_eq!(loaded.len(), MAX_LOADED);
        assert!(loaded.contains_key(&held.lock().unwrap().info.session_id));
        assert!(!loaded.contains_key(&first_id));
        drop(loaded);
        let again = store.get(&first_id).unwrap();
        assert_eq!(again.lock().unwrap().messages.len(), 1);
    }

    #[test]
    fn concurrent_loads_keep_what_the_first_appends() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let user = |text: String| ChatMessage::User {
            content: text,
            images: Vec::new(),
            source: None,
        };
        let id = {
            let s = store.create("/w".into()).unwrap();
            let mut s = s.lock().unwrap();
            for i in 0..200 {
                s.push(user(format!("seed {i}"))).unwrap();
            }
            s.info.session_id.clone()
        };
        for n in 0..500 {
            store.loaded.lock().unwrap().clear();
            let gate = std::sync::Barrier::new(2);
            let in_memory = std::thread::scope(|scope| {
                let first = scope.spawn(|| {
                    gate.wait();
                    let s = store.get(&id).unwrap();
                    let mut s = s.lock().unwrap();
                    s.push(user(format!("turn {n}"))).unwrap();
                    s.messages.len()
                });
                scope.spawn(|| {
                    gate.wait();
                    store.get(&id).unwrap();
                });
                first.join().unwrap()
            });
            let on_disk = read_file(&store.path(&id), usize::MAX).unwrap();
            assert_eq!(
                on_disk.messages.len(),
                in_memory,
                "append {n} was cut off the file"
            );
        }
    }
}

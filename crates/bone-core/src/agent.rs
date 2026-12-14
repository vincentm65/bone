use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bone_proto::methods::{
    MessageCompleted, MessageCompletedParams, MessageDelta, MessageDeltaParams, ProcessChanged,
    ProcessChangedParams, ProcessChunk, SessionCompactFailed, SessionCompactFailedParams,
    ToolFinished, ToolFinishedParams, ToolOutput, ToolOutputParams, ToolStarted, ToolStartedParams,
    TurnFinished, TurnFinishedParams, TurnStarted, TurnStartedParams, TurnSteered,
};
use bone_proto::types::{
    ChatMessage, DeltaKind, ReasoningState, ToolCall, ToolTiming, TurnId, TurnOutcome, TurnTiming,
    Usage,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::Inner;
use crate::config::CoreConfig;
use crate::provider::{Completion, CompletionRequest, Delta, ProviderError};
use crate::runtime::Runtime;
use crate::session::{SessionHandle, UsageRecord};
use crate::tools::{ProcessView, ToolContext, ToolSpec, parse_args};

const TOOL_CANCEL_GRACE: Duration = Duration::from_millis(500);
const TURN_END_CANCEL_GRACE: Duration = Duration::from_secs(1);

const CANCELLED: &str = "Cancelled by the user before this tool call ran.";

const MCP_WAIT: Duration = Duration::from_secs(10);
const MAX_PARALLEL: usize = 8;
pub(crate) const MAX_RETRIES: u32 = 5;
const STREAM_BATCH: Duration = Duration::from_millis(50);
pub(crate) const MAX_SETTLE: u32 = 100;

#[derive(PartialEq)]
enum Compaction {
    Done,
    Failed,
    Refused,
}

type Request = (
    Vec<ChatMessage>,
    Vec<ToolSpec>,
    Option<String>,
    Option<String>,
    Option<String>,
);

enum Stop {
    Cancelled,
    Failed(String),
}

enum Refused {
    Denied(String),
    Cancelled,
}

struct Turn<'a> {
    inner: &'a Inner,
    rt: Arc<Runtime>,
    pin: crate::session::Pin,
    session: &'a SessionHandle,
    session_id: String,
    turn_id: TurnId,
    cwd: PathBuf,
    cancel: &'a CancellationToken,
    stream: Option<StreamHooks>,
}

type StopReply = Option<(u64, String)>;

struct StreamHooks {
    tx: tokio::sync::mpsc::UnboundedSender<(u64, DeltaKind, String)>,
    stop: tokio::sync::watch::Receiver<StopReply>,
}

pub(crate) async fn run_turn(
    inner: Arc<Inner>,
    session: SessionHandle,
    turn_id: TurnId,
    text: String,
    images: Vec<bone_proto::types::ImageAttachment>,
    source: Option<String>,
    cancel: CancellationToken,
) {
    let (session_id, cwd) = {
        let s = session.lock().unwrap();
        (s.info.session_id.clone(), PathBuf::from(&s.info.cwd))
    };
    let mut turn = None;
    let drive = std::panic::AssertUnwindSafe(async {
        inner.settings_from_disk().await;
        let rt = inner.runtime_for(&session.lock().unwrap());
        let pin = {
            let mut s = session.lock().unwrap();
            s.turn_rt = Some((turn_id, rt.clone()));
            match s.model.clone() {
                Some(pin) => pin,
                None => {
                    let pin = rt.model_of(None, &Value::Null);
                    let _ = s.pin(pin.clone());
                    pin
                }
            }
        };
        let stream = rt
            .scripting
            .clone()
            .filter(|s| s.has_hook("stream"))
            .map(|s| stream_hooks(s, session_id.clone(), turn_id));
        let turn = turn.insert(Turn {
            rt,
            pin,
            inner: &inner,
            session: &session,
            session_id: session_id.clone(),
            turn_id,
            cwd,
            cancel: &cancel,
            stream,
        });
        turn.drive(text, images, source).await
    });
    let outcome = match futures_util::FutureExt::catch_unwind(drive).await {
        Ok(Ok(())) => TurnOutcome::Completed,
        Ok(Err(Stop::Cancelled)) => TurnOutcome::Cancelled,
        Ok(Err(Stop::Failed(message))) => TurnOutcome::Failed { message },
        Err(p) => {
            let why = (p.downcast_ref::<&str>().map(|s| s.to_string()))
                .or_else(|| p.downcast_ref::<String>().cloned());
            let message = format!("internal error: {}", why.unwrap_or_default());
            TurnOutcome::Failed { message }
        }
    };
    let (resumed, timing) = {
        let mut s = session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.safe_point = false;
        s.last_outcome = Some((turn_id, outcome.clone()));
        let active = s.active.take_if(|a| a.turn_id == turn_id);
        let timing = (active.as_ref().and_then(|a| a.started_at)).map(|started_at| TurnTiming {
            started_at,
            duration_ms: unix_ms().saturating_sub(started_at),
        });
        if let Some(t) = timing {
            let _ = s.turn_ended(t);
        }
        (active.is_some_and(|a| a.after_cancel > 0), timing)
    };
    let cancelled = matches!(outcome, TurnOutcome::Cancelled);
    let ev = json!({ "session_id": session_id, "turn_id": turn_id, "outcome": outcome });
    if let Some(s) = turn
        .as_ref()
        .and_then(|t| t.rt.scripting.as_deref())
        .filter(|s| s.has_hook("turn_end"))
    {
        if cancelled {
            if tokio::time::timeout(TURN_END_CANCEL_GRACE, s.hooks("turn_end", ev))
                .await
                .is_err()
            {
                s.cancel_session(&session_id);
            }
        } else {
            let _ = s.hooks("turn_end", ev).await;
        }
    }
    (session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .turn_rt)
        .take_if(|(t, _)| *t == turn_id);
    inner.emit::<TurnFinished>(TurnFinishedParams {
        session_id,
        turn_id,
        outcome,
        timing,
    });
    inner.after_turn(&session, cancelled && !resumed);
}

impl Turn<'_> {
    async fn hooks(&self, name: &str, event: Value) -> Result<Option<Value>, Refused> {
        let Some(s) = self.rt.scripting.as_deref().filter(|s| s.has_hook(name)) else {
            return Ok(None);
        };
        let Ok(out) = self.or_cancel(s.hooks(name, event)).await else {
            s.cancel_session(&self.session_id);
            return Err(Refused::Cancelled);
        };
        match out.deny {
            Some(why) => Err(Refused::Denied(why)),
            None => Ok(Some(out.event)),
        }
    }

    fn has_hook(&self, name: &str) -> bool {
        self.rt
            .scripting
            .as_deref()
            .is_some_and(|s| s.has_hook(name))
    }

    async fn safe_hooks(&self, name: &str, event: Value) -> Result<Option<Value>, Stop> {
        self.session.lock().unwrap().safe_point = true;
        let r = self.turn_hooks(name, event).await;
        self.session.lock().unwrap().safe_point = false;
        r
    }

    fn compact_config(&self) -> crate::config::CompactConfig {
        let mut cfg = self.inner.compact_config();
        cfg.limit = self.rt.compact_limit(self.pin.0.as_deref(), cfg.limit);
        cfg
    }

    async fn compact_in_place(
        &self,
        system: &ChatMessage,
        reason: &str,
    ) -> Result<Compaction, Stop> {
        let mut messages = vec![system.clone()];
        messages.extend(self.session.lock().unwrap().context());
        let prefix = match self.request(messages).await {
            Ok((messages, tools, None, None, _)) => {
                Some(crate::compact::Prefix { messages, tools })
            }
            Err(Stop::Cancelled) => return Err(Stop::Cancelled),
            _ => None,
        };
        self.compact(reason, prefix).await
    }

    fn over_limit(&self, system: Option<&ChatMessage>, limit: u64) -> bool {
        let s = self.session.lock().unwrap();
        let mut all: Vec<ChatMessage> = system.into_iter().cloned().collect();
        all.extend(s.context());
        crate::compact::tokens(&s, &all) > limit
    }

    async fn request(&self, mut messages: Vec<ChatMessage>) -> Result<Request, Stop> {
        if self.has_hook("context") {
            let ev = json!({ "session_id": self.session_id, "messages": messages });
            if let Some(ev) = self.safe_hooks("context", ev).await? {
                messages = messages_from_lua(&ev["messages"], &messages).map_err(|e| {
                    Stop::Failed(format!("context hook returned bad messages: {e}"))
                })?;
            }
        }
        let mut tools = self.rt.offered_tools(&self.inner.mcp);
        let (mut provider, mut model, mut effort) = (None, None, None);
        let ev = self.has_hook("request").then(|| {
            json!({
                "session_id": self.session_id,
                "messages": messages,
                "tools": tools,
            })
        });
        if let Some(ev) = ev
            && let Some(ev) = self.safe_hooks("request", ev).await?
        {
            provider = ev["provider"].as_str().map(str::to_owned);
            model = ev["model"].as_str().map(str::to_owned);
            effort = ev["reasoning_effort"].as_str().map(str::to_owned);
            messages = messages_from_lua(&ev["messages"], &messages)
                .map_err(|e| Stop::Failed(format!("request hook returned bad messages: {e}")))?;
            tools = serde_json::from_value(list(&ev["tools"]))
                .map_err(|e| Stop::Failed(format!("request hook returned bad tools: {e}")))?;
        }
        for t in &mut tools {
            sort_keys(&mut t.parameters);
        }
        Ok((messages, tools, provider, model, effort))
    }

    async fn compact(
        &self,
        reason: &str,
        prefix: Option<crate::compact::Prefix>,
    ) -> Result<Compaction, Stop> {
        let r = self
            .or_cancel(self.inner.compact(self.session, reason, prefix))
            .await?;
        Ok(match r {
            Ok(_) => Compaction::Done,
            Err(e) if e.refused => Compaction::Refused,
            Err(e) => {
                self.inner
                    .emit::<SessionCompactFailed>(SessionCompactFailedParams {
                        session_id: self.session_id.clone(),
                        reason: reason.into(),
                        error: e.message,
                    });
                Compaction::Failed
            }
        })
    }

    async fn or_cancel<T>(&self, f: impl Future<Output = T>) -> Result<T, Stop> {
        tokio::select! {
            r = f => Ok(r),
            _ = self.cancel.cancelled() => Err(Stop::Cancelled),
        }
    }

    async fn turn_hooks(&self, name: &str, event: Value) -> Result<Option<Value>, Stop> {
        self.hooks(name, event).await.map_err(|r| match r {
            Refused::Denied(why) => Stop::Failed(why),
            Refused::Cancelled => Stop::Cancelled,
        })
    }

    async fn drive(
        &self,
        text: String,
        mut images: Vec<bone_proto::types::ImageAttachment>,
        source: Option<String>,
    ) -> Result<(), Stop> {
        let ev = json!({ "session_id": self.session_id, "cwd": self.cwd.to_string_lossy(), "text": text, "images": images, "source": source });
        let text = match self.safe_hooks("turn_start", ev).await? {
            Some(ev) => {
                if let Some(v) = ev.get("images") {
                    images =
                        serde_json::from_value(list(v)).map_err(|e| Stop::Failed(e.to_string()))?;
                }
                ev["text"].as_str().map(str::to_owned).unwrap_or(text)
            }
            None => text,
        };
        self.inner
            .validate_input(&self.session.lock().unwrap(), &text, &mut images)
            .map_err(|e| Stop::Failed(e.message))?;
        self.record(ChatMessage::User {
            content: text.clone(),
            images: images.clone(),
            source: source.clone(),
        })?;
        let started_at = unix_ms();
        if let Some(a) =
            (self.session.lock().unwrap().active.as_mut()).filter(|a| a.turn_id == self.turn_id)
        {
            a.started_at = Some(started_at);
        }
        if !self.inner.mcp.is_empty() {
            self.inner.mcp.ensure_ready(MCP_WAIT).await;
        }
        self.inner.emit::<TurnStarted>(TurnStartedParams {
            session_id: self.session_id.clone(),
            turn_id: self.turn_id,
            text,
            images,
            source,
            started_at: Some(started_at),
        });

        let dynamic = match &self.rt.scripting {
            Some(s) if s.has_system_prompt_fn() && self.rt.config.system_prompt.is_none() => {
                let cwd = self.cwd.to_string_lossy();
                let client = self.session.lock().unwrap().client.clone();
                let prompt = s.system_prompt(&cwd, &self.session_id, client.as_deref());
                let Ok(r) = self.or_cancel(prompt).await else {
                    s.cancel_session(&self.session_id);
                    return Err(Stop::Cancelled);
                };
                Some(r.map_err(Stop::Failed)?)
            }
            _ => None,
        };
        let mut system = system_prompt(&self.rt.config, dynamic.as_deref(), &self.cwd);
        let ev = json!({ "session_id": self.session_id, "cwd": self.cwd.to_string_lossy(), "prompt": system });
        if let Some(ev) = self.safe_hooks("system", ev).await?
            && let Some(p) = ev["prompt"].as_str()
        {
            system = p.to_owned();
        }
        let mut overflowed = false;
        let mut futile = false;
        let mut retried_empty = false;
        let mut continued = 0u32;
        let mut reply_no = 0u64;
        'call: loop {
            self.take_steer()?;
            let system = ChatMessage::System {
                content: system.clone(),
            };
            let compact = self.compact_config();
            let mut checked = None;
            if let Some(limit) = compact.limit {
                let provider = self.rt.pinned(&self.pin).map_err(Stop::Failed)?;
                self.session
                    .lock()
                    .unwrap()
                    .set_replays_reasoning(provider.replays_reasoning());
                let (over, all) = {
                    let s = self.session.lock().unwrap();
                    let mut all = vec![system.clone()];
                    all.extend(s.context());
                    let over = crate::compact::tokens(&s, &all) > limit
                        && crate::compact::can_compact(&s, compact.keep);
                    (over, all)
                };
                if over && !futile {
                    futile = match self.compact_in_place(&system, "limit").await? {
                        Compaction::Done => self.over_limit(Some(&system), limit),
                        Compaction::Refused => true,
                        Compaction::Failed => false,
                    };
                } else {
                    checked = Some(all);
                }
            }
            let messages = checked.unwrap_or_else(|| {
                let mut all = vec![system.clone()];
                all.extend(self.session.lock().unwrap().context());
                all
            });
            let (messages, tools, use_provider, use_model, effort) = self.request(messages).await?;

            let tool_chars = crate::compact::tool_chars(&tools);
            self.session.lock().unwrap().tool_chars = tool_chars;
            let mut attempt = 0;
            let mut served = self.pin.clone();
            let mut provider = if use_provider.is_some() || use_model.is_some() || effort.is_some()
            {
                let mut options = use_model
                    .as_ref()
                    .map(|model| json!({ "model": model }))
                    .unwrap_or(Value::Null);
                if let Some(name) = use_provider.as_deref() {
                    served = self.rt.model_of(Some(name), &options);
                } else if let Some(model) = use_model {
                    served.1 = model;
                }
                if let Some(effort) = effort {
                    options = json!({ "model": served.1, "reasoning_effort": effort });
                }
                self.rt
                    .provider_for(served.0.as_deref(), &options)
                    .map_err(|why| Stop::Failed(format!("request hook: {why}")))?
            } else {
                self.rt.pinned(&served).map_err(Stop::Failed)?
            };
            let has_images = messages.iter().any(|m| !m.images().is_empty());
            let messages = self
                .inner
                .attachments
                .hydrate(messages)
                .map_err(Stop::Failed)?;
            let mut writing_from;
            let (completion, ended) = loop {
                if !self.rt.supports_images(served.0.as_deref(), has_images) {
                    return Err(Stop::Failed(
                        "this model does not support images; select a vision model".into(),
                    ));
                }
                attempt += 1;
                reply_no += 1;
                writing_from = std::time::Instant::now();
                let mut text = String::new();
                let mut reasoning = String::new();
                let mut last_step: Option<&'static str> = None;
                let result = {
                    let mut on_delta = |d: Delta| {
                        let (kind, chunk, step) = match d {
                            Delta::Text(t) => {
                                text.push_str(&t);
                                (DeltaKind::Text, t, "writing")
                            }
                            Delta::Reasoning(t) => {
                                reasoning.push_str(&t);
                                writing_from = std::time::Instant::now();
                                (DeltaKind::Reasoning, t, "thinking")
                            }
                        };
                        if last_step != Some(step) {
                            last_step = Some(step);
                            if let Some(a) = (self.session.lock().unwrap().active.as_mut())
                                .filter(|a| a.turn_id == self.turn_id)
                            {
                                a.step = Some(step.to_owned());
                                a.call = None;
                            }
                        }
                        if let Some(s) = &self.stream {
                            let _ = s.tx.send((reply_no, kind, chunk.clone()));
                        }
                        self.inner.emit::<MessageDelta>(MessageDeltaParams {
                            session_id: self.session_id.clone(),
                            turn_id: self.turn_id,
                            kind,
                            text: chunk,
                        });
                    };
                    let req = CompletionRequest {
                        session_id: &self.session_id,
                        messages: &messages,
                        tools: &tools,
                        depth: 0,
                    };
                    let stop = self.stream.as_ref().map(|s| s.stop.clone());
                    self.or_cancel(async {
                        tokio::select! {
                            r = provider.complete(req, &mut on_delta) => r,
                            why = stopped(stop, reply_no) => Err(ProviderError::new(
                                format!("response incomplete: {why}"),
                            ).ended("stopped")),
                        }
                    })
                    .await
                    .ok()
                };
                match result {
                    Some(Ok(c)) => break (c, None),
                    Some(Err(e))
                        if text.is_empty()
                            && reasoning.is_empty()
                            && !overflowed
                            && compact.auto
                            && crate::compact::is_overflow(&e.0)
                            && self.compact("overflow", None).await? == Compaction::Done =>
                    {
                        overflowed = true;
                        continue 'call;
                    }
                    Some(Err(e))
                        if text.is_empty() && reasoning.is_empty() && attempt <= MAX_RETRIES =>
                    {
                        let ev = json!({
                            "session_id": self.session_id,
                            "error": e.0,
                            "response": e.1,
                            "attempt": attempt,
                            "model": served.1,
                        });
                        let ev = self.safe_hooks("request_error", ev).await?;
                        let Some(ms) = ev.as_ref().and_then(|ev| ev["retry"].as_u64()) else {
                            return Err(Stop::Failed(e.0));
                        };
                        if let Some(name) = ev.as_ref().and_then(|ev| ev["provider"].as_str()) {
                            provider =
                                self.rt
                                    .provider_for(Some(name), &Value::Null)
                                    .map_err(|why| {
                                        Stop::Failed(format!("request_error hook: {why}"))
                                    })?;
                            served = (
                                Some(name.to_owned()),
                                self.rt
                                    .models
                                    .get(name)
                                    .map(|p| p.model.clone())
                                    .unwrap_or_default(),
                            );
                        }
                        self.or_cancel(tokio::time::sleep(Duration::from_millis(ms)))
                            .await?;
                    }
                    Some(Err(e)) if e.2.is_some() => {
                        let partial = Completion {
                            content: text,
                            reasoning,
                            ..Default::default()
                        };
                        break (partial, e.2.map(|kind| (kind, e.0)));
                    }
                    interrupted => {
                        if !text.is_empty() || !reasoning.is_empty() {
                            self.complete_message(text, reasoning, Vec::new(), None, None)?;
                        }
                        return Err(match interrupted {
                            Some(Err(e)) => Stop::Failed(e.0),
                            _ => Stop::Cancelled,
                        });
                    }
                }
            };

            let replays_reasoning = provider.replays_reasoning();
            let sent_chars = crate::compact::chars(&messages, replays_reasoning) + tool_chars;
            self.session
                .lock()
                .unwrap()
                .set_replays_reasoning(replays_reasoning);
            if let Some(u) = completion.usage {
                let context_tokens = u.context_tokens.unwrap_or(u.input_tokens);
                {
                    let mut s = self.session.lock().unwrap();
                    if context_tokens > 0 && sent_chars > 0 {
                        s.chars_per_token = Some(sent_chars as f64 / context_tokens as f64);
                    }
                    if let Some(a) = s.active.as_mut().filter(|a| a.turn_id == self.turn_id) {
                        a.tokens = a.tokens.saturating_add(u.input_tokens + u.output_tokens);
                    }
                    let record = UsageRecord {
                        turn_id: self.turn_id,
                        provider: served.0.clone(),
                        model: served.1.clone(),
                        input_tokens: u.input_tokens,
                        output_tokens: u.output_tokens,
                        context_tokens: u.context_tokens,
                        cached_tokens: u.cached_tokens,
                        source: None,
                    };
                    let _ = s.usage(record);
                }
            }
            let generation_ms = writing_from.elapsed().as_millis() as u64;
            let (mut content, mut reasoning, mut calls) = (
                completion.content,
                completion.reasoning,
                completion.tool_calls,
            );
            let ended_as = ended.as_ref().map(|(kind, _)| *kind);
            let ev = json!({ "session_id": self.session_id, "content": content, "reasoning": reasoning, "tool_calls": calls, "usage": completion.usage, "response": completion.response, "ended": ended_as });
            if let Some(ev) = self.turn_hooks("message", ev).await? {
                content = ev["content"].as_str().unwrap_or_default().to_owned();
                reasoning = ev["reasoning"].as_str().unwrap_or_default().to_owned();
                calls = serde_json::from_value(list(&ev["tool_calls"])).map_err(|e| {
                    Stop::Failed(format!("message hook returned bad tool_calls: {e}"))
                })?;
            }
            overflowed = false;
            let retry =
                !retried_empty && ended.is_none() && calls.is_empty() && content.trim().is_empty();
            retried_empty = retry;
            let reply =
                (!retry && calls.is_empty() && self.has_hook("settle")).then(|| content.clone());
            self.complete_message(
                content,
                reasoning,
                calls.clone(),
                completion.usage,
                completion.reasoning_state.filter(|_| !retry),
            )?;
            if retry {
                continue;
            }
            if calls.is_empty() {
                let compact = self.compact_config();
                if let Some(limit) = compact.limit {
                    let can = !futile && self.over_limit(None, limit) && {
                        let s = self.session.lock().unwrap();
                        crate::compact::can_compact(&s, compact.keep)
                    };
                    if can {
                        futile =
                            self.compact_in_place(&system, "limit").await? == Compaction::Refused;
                    }
                }
                if let Some(reply) = reply
                    && continued < MAX_SETTLE
                    && !self.session.lock().unwrap().has_steer()
                    && self.settle(reply, continued, ended_as).await?
                {
                    continued += 1;
                    continue;
                }
                let mut s = self.session.lock().unwrap();
                if s.has_steer() {
                    continue;
                }
                if let Some((_, why)) = ended {
                    return Err(Stop::Failed(why));
                }
                if let Some(a) = &mut s.active {
                    a.closing = true;
                }
                return Ok(());
            }

            let mut i = 0;
            while i < calls.len() {
                if self.cancel.is_cancelled() {
                    for skipped in &calls[i..] {
                        self.tool_end(skipped, CANCELLED, true, 0);
                        self.record(ChatMessage::Tool {
                            call_id: skipped.id.clone(),
                            content: CANCELLED.into(),
                            images: Vec::new(),
                            is_error: true,
                        })?;
                    }
                    return Err(Stop::Cancelled);
                }
                let mut end = i + 1;
                if self.rt.config.parallel_tools && self.parallel(&calls[i]) {
                    let subagents = calls[i].name == "subagent";
                    while end < calls.len()
                        && self.parallel(&calls[end])
                        && (calls[end].name == "subagent") == subagents
                        && (subagents || end - i < MAX_PARALLEL)
                    {
                        end += 1;
                    }
                }
                let batch = &calls[i..end];
                let started_at = unix_ms();
                let generated = |n: usize| (i + n == 0).then_some(generation_ms);
                if let Some(a) = (self.session.lock().unwrap().active.as_mut())
                    .filter(|a| a.turn_id == self.turn_id)
                {
                    if let Some(last) = batch.last() {
                        a.step = Some(last.name.clone());
                        a.call = Some(last.clone());
                    }
                    for call in batch {
                        a.active_tools.insert(call.id.clone(), started_at);
                    }
                }
                for (n, call) in batch.iter().enumerate() {
                    self.inner.emit::<ToolStarted>(ToolStartedParams {
                        session_id: self.session_id.clone(),
                        turn_id: self.turn_id,
                        call: call.clone(),
                        started_at: Some(started_at),
                        generation_ms: generated(n),
                    });
                }
                let results = futures_util::future::join_all(batch.iter().map(|call| async move {
                    let began = std::time::Instant::now();
                    let (output, is_error, images) = self.run_tool(call).await;
                    let duration_ms = began.elapsed().as_millis() as u64;
                    if let Some(a) = (self.session.lock().unwrap().active.as_mut())
                        .filter(|a| a.turn_id == self.turn_id)
                    {
                        a.active_tools.remove(&call.id);
                    }
                    self.inner.emit::<ToolFinished>(ToolFinishedParams {
                        session_id: self.session_id.clone(),
                        turn_id: self.turn_id,
                        call_id: call.id.clone(),
                        output: output.clone(),
                        is_error,
                        duration_ms: Some(duration_ms),
                    });
                    self.tool_end(call, &output, is_error, duration_ms);
                    (output, is_error, images, duration_ms)
                }))
                .await;
                if let Some(a) = (self.session.lock().unwrap().active.as_mut())
                    .filter(|a| a.turn_id == self.turn_id)
                {
                    a.call = None;
                }
                for (n, (call, (output, is_error, images, duration_ms))) in
                    batch.iter().zip(results).enumerate()
                {
                    let msg = ChatMessage::Tool {
                        call_id: call.id.clone(),
                        content: output,
                        images,
                        is_error,
                    };
                    let timing = ToolTiming {
                        started_at,
                        duration_ms,
                        generation_ms: generated(n),
                    };
                    self.session
                        .lock()
                        .unwrap()
                        .push_timed(msg, timing)
                        .map_err(|e| Stop::Failed(format!("cannot save session: {e}")))?;
                }
                i = end;
            }
            if self.cancel.is_cancelled() {
                return Err(Stop::Cancelled);
            }
        }
    }

    async fn settle(
        &self,
        content: String,
        continued: u32,
        ended: Option<&str>,
    ) -> Result<bool, Stop> {
        let ev = json!({
            "session_id": self.session_id,
            "turn_id": self.turn_id,
            "content": content,
            "continued": continued,
            "ended": ended,
        });
        let Some(ev) = self.safe_hooks("settle", ev).await? else {
            return Ok(false);
        };
        let Some(text) = ev["continue"].as_str().filter(|t| !t.trim().is_empty()) else {
            return Ok(false);
        };
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let source = ev["source"].as_str().unwrap_or("settle");
        self.session.lock().unwrap().enqueue_with_images(
            text.to_owned(),
            bone_proto::methods::QueueMode::Steer,
            Vec::new(),
            Some(source.to_owned()),
        );
        Ok(true)
    }

    fn tool_end(&self, call: &ToolCall, output: &str, is_error: bool, duration_ms: u64) {
        let Some(s) = (self.rt.scripting.as_deref()).filter(|s| s.has_hook("tool_end")) else {
            return;
        };
        let arguments =
            parse_args(&call.arguments).unwrap_or_else(|_| Value::String(call.arguments.clone()));
        s.fire(
            "tool_end",
            json!({
                "session_id": self.session_id,
                "turn_id": self.turn_id,
                "id": call.id,
                "name": call.name,
                "arguments": arguments,
                "output": output,
                "is_error": is_error,
                "duration_ms": duration_ms,
            }),
        );
    }

    fn take_steer(&self) -> Result<(), Stop> {
        let queued = {
            let mut s = self.session.lock().unwrap();
            let steer = s.take_steer();
            if !steer.is_empty() {
                self.inner.emit_queue(&s, None);
            }
            steer
        };
        for q in queued {
            self.record(ChatMessage::User {
                content: q.text.clone(),
                images: q.images.clone(),
                source: q.source.clone(),
            })?;
            self.inner.emit::<TurnSteered>(TurnStartedParams {
                session_id: self.session_id.clone(),
                turn_id: self.turn_id,
                text: q.text,
                images: q.images,
                source: q.source,
                started_at: None,
            });
        }
        Ok(())
    }

    fn complete_message(
        &self,
        content: String,
        reasoning: String,
        tool_calls: Vec<ToolCall>,
        usage: Option<Usage>,
        reasoning_state: Option<ReasoningState>,
    ) -> Result<(), Stop> {
        let message = ChatMessage::Assistant {
            content,
            reasoning,
            tool_calls,
            reasoning_state,
        };
        self.record(message.clone())?;
        self.inner.emit::<MessageCompleted>(MessageCompletedParams {
            session_id: self.session_id.clone(),
            turn_id: self.turn_id,
            message,
            usage,
        });
        Ok(())
    }

    fn record(&self, msg: ChatMessage) -> Result<(), Stop> {
        self.session
            .lock()
            .unwrap()
            .push(msg)
            .map_err(|e| Stop::Failed(format!("cannot save session: {e}")))
    }

    fn parallel(&self, call: &ToolCall) -> bool {
        match self.rt.tools.get(&call.name) {
            Some(t) => t.parallel(),
            None => self
                .inner
                .mcp
                .tool(&call.name)
                .is_some_and(|t| t.parallel()),
        }
    }

    async fn run_tool(
        &self,
        call: &ToolCall,
    ) -> (String, bool, Vec<bone_proto::types::ImageAttachment>) {
        let tool = self
            .rt
            .tools
            .get(&call.name)
            .cloned()
            .or_else(|| self.inner.mcp.tool(&call.name));
        let Some(tool) = tool else {
            let names: Vec<_> = self
                .rt
                .tools
                .specs()
                .iter()
                .map(|s| s.name.as_str())
                .collect();
            return (
                format!(
                    "Unknown tool {:?}. Available: {}",
                    call.name,
                    names.join(", ")
                ),
                true,
                Vec::new(),
            );
        };
        let mut args = match parse_args(&call.arguments) {
            Ok(a) => a,
            Err(e) => return (e, true, Vec::new()),
        };
        let mut ev = json!({
            "session_id": self.session_id,
            "cwd": self.cwd.to_string_lossy(),
            "id": call.id,
            "name": call.name,
            "arguments": args,
        });
        if self.rt.tools.get(&call.name).is_none()
            && let Some(mcp) = self.inner.mcp.describe(&call.name)
        {
            ev["mcp"] = mcp;
        }
        match self.hooks("tool_call", ev).await {
            Ok(Some(ev)) => args = ev["arguments"].clone(),
            Ok(None) => {}
            Err(Refused::Denied(why)) => return (why, true, Vec::new()),
            Err(Refused::Cancelled) => return (CANCELLED.into(), true, Vec::new()),
        }

        let watch = (self.rt.scripting.clone())
            .filter(|s| s.has_hook("tool_output"))
            .map(|s| {
                let ev = json!({ "session_id": self.session_id, "turn_id": self.turn_id, "id": call.id, "name": call.name });
                Arc::new(OutputHook::new(s, ev))
            });
        let output: crate::tools::OutputSink = {
            let events = self.inner.events.clone();
            let (session_id, turn_id, call_id) =
                (self.session_id.clone(), self.turn_id, call.id.clone());
            let watch = watch.clone();
            Arc::new(move |text: &str| {
                if let Some(w) = &watch {
                    w.push(text);
                }
                let _ = events.send(crate::Event::new::<ToolOutput>(ToolOutputParams {
                    session_id: session_id.clone(),
                    turn_id,
                    call_id: call_id.clone(),
                    text: text.to_owned(),
                }));
            })
        };
        let processes = {
            let events = self.inner.events.clone();
            let session_id = self.session_id.clone();
            let scripting = self.rt.scripting.clone();
            Arc::new(move |mut view: ProcessView, version: u64| {
                if view.terminal
                    && !view.running
                    && let Some(s) = &scripting
                {
                    s.fire(
                        "process_exit",
                        json!({
                            "session_id": session_id,
                            "id": view.id,
                            "command": view.command,
                            "state": view.state.name(),
                            "code": view.code,
                            "signal": view.signal,
                            "error": view.error,
                            "elapsed_ms": view.elapsed_ms,
                            "output": view.ending.take().unwrap_or_default(),
                        }),
                    );
                }
                let chunk = view
                    .chunk
                    .take()
                    .map(|(offset, data)| ProcessChunk { offset, data });
                let _ = events.send(crate::Event::new::<ProcessChanged>(ProcessChangedParams {
                    session_id: session_id.clone(),
                    version,
                    process: crate::process_snapshot(&session_id, view),
                    chunk,
                }));
            })
        };
        let ctx = ToolContext {
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            call_id: call.id.clone(),
            cancel: self.cancel.clone(),
            jobs: self.inner.jobs.clone(),
            output: Some(output),
            processes: Some(processes),
        };
        let hook_args = args.clone();
        let grace = async {
            self.cancel.cancelled().await;
            tokio::time::sleep(TOOL_CANCEL_GRACE).await;
        };
        let result = tokio::select! {
            biased;
            r = tool.call_with_images(args, &ctx) => r,
            _ = grace => {
                if let Some(w) = &watch {
                    w.flush();
                }
                if let Some(s) = self.rt.scripting.as_deref() {
                    s.cancel_session(&self.session_id);
                }
                return ("Cancelled by the user while running.".into(), true, Vec::new());
            }
        };
        if let Some(w) = &watch {
            w.flush();
        }
        let (output, is_error, images) = match result.and_then(|response| {
            let mut images = response
                .images
                .iter()
                .map(|(bytes, name)| self.inner.attachments.upload_bytes(bytes, name))
                .collect::<Result<Vec<_>, _>>()?;
            if !images.is_empty() {
                self.inner
                    .validate_input(&self.session.lock().unwrap(), &response.output, &mut images)
                    .map_err(|e| e.message)?;
            }
            Ok((response.output, images))
        }) {
            Ok((output, images)) => (output, false, images),
            Err(output) => (output, true, Vec::new()),
        };
        let ev = json!({
            "session_id": self.session_id,
            "id": call.id,
            "name": call.name,
            "arguments": hook_args,
            "output": output,
            "is_error": is_error,
            "images": images,
        });
        let (output, is_error) = match self.hooks("tool_result", ev).await {
            Ok(Some(ev)) => (
                ev["output"].as_str().map(str::to_owned).unwrap_or(output),
                ev["is_error"].as_bool().unwrap_or(is_error),
            ),
            Ok(None) | Err(Refused::Cancelled) => (output, is_error),
            Err(Refused::Denied(why)) => (why, true),
        };
        (output, is_error, if is_error { Vec::new() } else { images })
    }
}

fn stream_hooks(
    scripting: Arc<crate::scripting::Scripting>,
    session_id: String,
    turn_id: TurnId,
) -> StreamHooks {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, DeltaKind, String)>();
    let (stop_tx, stop) = tokio::sync::watch::channel(None);
    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut batch = vec![first];
            tokio::time::sleep(STREAM_BATCH).await;
            while let Ok(d) = rx.try_recv() {
                batch.push(d);
            }
            for group in batch.chunk_by(|a, b| a.0 == b.0) {
                let reply = group[0].0;
                let (mut text, mut reasoning) = (String::new(), String::new());
                for (_, kind, chunk) in group {
                    match kind {
                        DeltaKind::Text => text.push_str(chunk),
                        DeltaKind::Reasoning => reasoning.push_str(chunk),
                    }
                }
                let ev = json!({ "session_id": session_id, "turn_id": turn_id, "reply": reply, "text": text, "reasoning": reasoning });
                let out = scripting.hooks("stream", ev).await;
                if let Some(why) = out.event["stop"].as_str() {
                    let _ = stop_tx.send(Some((reply, why.to_owned())));
                }
            }
        }
    });
    StreamHooks { tx, stop }
}

async fn stopped(stop: Option<tokio::sync::watch::Receiver<StopReply>>, reply: u64) -> String {
    if let Some(mut stop) = stop
        && let Ok(v) = stop
            .wait_for(|v| v.as_ref().is_some_and(|(r, _)| *r == reply))
            .await
    {
        return v.as_ref().map_or_else(String::new, |(_, why)| why.clone());
    }
    std::future::pending().await
}

struct OutputHook {
    scripting: Arc<crate::scripting::Scripting>,
    event: Value,
    pending: std::sync::Mutex<(String, std::time::Instant)>,
}

impl OutputHook {
    fn new(scripting: Arc<crate::scripting::Scripting>, event: Value) -> Self {
        let stale = std::time::Instant::now()
            .checked_sub(STREAM_BATCH)
            .unwrap_or_else(std::time::Instant::now);
        Self {
            scripting,
            event,
            pending: std::sync::Mutex::new((String::new(), stale)),
        }
    }

    fn push(&self, text: &str) {
        let mut p = self.pending.lock().unwrap();
        p.0.push_str(text);
        if p.1.elapsed() >= STREAM_BATCH {
            self.send(&mut p);
        }
    }

    fn flush(&self) {
        self.send(&mut self.pending.lock().unwrap());
    }

    fn send(&self, p: &mut (String, std::time::Instant)) {
        p.1 = std::time::Instant::now();
        if p.0.is_empty() {
            return;
        }
        let mut ev = self.event.clone();
        ev["text"] = Value::String(std::mem::take(&mut p.0));
        self.scripting.fire("tool_output", ev);
    }
}

fn sort_keys(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.sort_keys();
            o.values_mut().for_each(sort_keys);
        }
        Value::Array(a) => a.iter_mut().for_each(sort_keys),
        _ => {}
    }
}

pub(crate) fn list(v: &Value) -> Value {
    match v {
        Value::Object(o) if o.is_empty() => Value::Array(Vec::new()),
        v => v.clone(),
    }
}

fn system_prompt(config: &CoreConfig, dynamic: Option<&str>, cwd: &Path) -> String {
    let base = dynamic
        .or(config.system_prompt.as_deref())
        .unwrap_or_default();
    format!(
        "{base}\n\nWorking directory: {cwd}\nDate: {date}",
        cwd = cwd.display(),
        date = today()
    )
    .trim_start()
    .to_owned()
}

fn today() -> String {
    let secs = (unix_ms() / 1000) as i64;
    #[cfg(unix)]
    let secs = {
        let t = secs as libc::time_t;
        // SAFETY: all zeros is a valid libc::tm (integers and a null zone pointer).
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: t and tm are live locals; localtime_r writes only into tm.
        let local = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
        secs + if local { tm.tm_gmtoff as i64 } else { 0 }
    };
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn messages_from_lua(v: &Value, before: &[ChatMessage]) -> Result<Vec<ChatMessage>, String> {
    let mut messages = list(v)
        .as_array()
        .ok_or("messages must be a list")?
        .iter()
        .map(crate::runtime::message)
        .collect::<Result<Vec<_>, _>>()?;
    let key = |i: &Value| i.get("id").or(i.get("signature")).cloned();
    let saved: Vec<&Value> = before.iter().flat_map(reasoning_items).collect();
    for m in &mut messages {
        let ChatMessage::Assistant {
            reasoning_state: Some(s),
            ..
        } = m
        else {
            continue;
        };
        for item in &mut s.items {
            if let Some(o) = saved
                .iter()
                .find(|o| key(o).is_some() && key(o) == key(item))
            {
                *item = (*o).clone();
            }
        }
    }
    Ok(messages)
}

fn reasoning_items(m: &ChatMessage) -> &[Value] {
    match m {
        ChatMessage::Assistant {
            reasoning_state: Some(s),
            ..
        } => &s.items,
        _ => &[],
    }
}

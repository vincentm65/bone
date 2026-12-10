mod anthropic;
mod openai;
mod openai_responses;
pub(crate) mod sse;

pub(crate) use openai::http_client;

pub(crate) fn fallback_call_id(n: usize) -> String {
    let id = uuid::Uuid::now_v7().simple().to_string();
    format!("call_{n}_{}", &id[20..])
}

use std::sync::Arc;

use bone_proto::types::{ChatMessage, ProviderApi, ReasoningState, ToolCall, Usage};
use futures_util::future::BoxFuture;

use crate::tools::ToolSpec;

pub struct CompletionRequest<'a> {
    pub session_id: &'a str,
    pub messages: &'a [ChatMessage],
    pub tools: &'a [ToolSpec],
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Text(String),
    Reasoning(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completion {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    pub reasoning_state: Option<ReasoningState>,
    pub response: Option<HttpResponse>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ProviderError(
    pub String,
    pub Option<HttpResponse>,
    pub Option<&'static str>,
);

impl ProviderError {
    pub fn new(message: String) -> Self {
        Self(message, None, None)
    }

    pub fn ended(self, kind: &'static str) -> Self {
        Self(self.0, self.1, Some(kind))
    }
}

pub type DeltaSink<'a> = &'a mut (dyn FnMut(Delta) + Send);

pub trait Provider: Send + Sync {
    fn replays_reasoning(&self) -> bool {
        false
    }

    fn complete<'a>(
        &'a self,
        req: CompletionRequest<'a>,
        on_delta: DeltaSink<'a>,
    ) -> BoxFuture<'a, Result<Completion, ProviderError>>;
}

pub struct Unconfigured;

impl Provider for Unconfigured {
    fn complete<'a>(
        &'a self,
        _req: CompletionRequest<'a>,
        _on_delta: DeltaSink<'a>,
    ) -> BoxFuture<'a, Result<Completion, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::new(
                "no model provider is configured: run /setup (or add one to core.lua)".into(),
            ))
        })
    }
}

pub fn api(p: &crate::config::ProviderConfig) -> ProviderApi {
    if let Some(api) = p.api {
        return api;
    }
    let host = reqwest::Url::parse(&p.base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    match host.as_deref() {
        Some("api.anthropic.com") => ProviderApi::Anthropic,
        Some("api.openai.com") => ProviderApi::Responses,
        None if p.base_url.is_empty() && p.model.starts_with("claude-") => ProviderApi::Anthropic,
        _ => ProviderApi::Completions,
    }
}

pub fn base_url(p: &crate::config::ProviderConfig) -> &str {
    match p.base_url.trim_end_matches('/') {
        "" if api(p) == ProviderApi::Anthropic => anthropic::DEFAULT_URL,
        url => url,
    }
}

pub fn unconfigured(p: &crate::config::ProviderConfig) -> bool {
    p.kind.is_none() && base_url(p).is_empty()
}

pub fn built_in(p: crate::config::ProviderConfig) -> Arc<dyn Provider> {
    Arc::new(BuiltIn {
        http: http_client(),
        config: p,
    })
}

pub(crate) struct BuiltIn {
    pub http: reqwest::Client,
    pub config: crate::config::ProviderConfig,
}

impl Provider for BuiltIn {
    fn replays_reasoning(&self) -> bool {
        match api(&self.config) {
            ProviderApi::Completions => self.config.replay_reasoning != Some(false),
            ProviderApi::Responses => false,
            ProviderApi::Anthropic => true,
        }
    }

    fn complete<'a>(
        &'a self,
        req: CompletionRequest<'a>,
        on_delta: DeltaSink<'a>,
    ) -> BoxFuture<'a, Result<Completion, ProviderError>> {
        let (http, config) = (&self.http, &self.config);
        Box::pin(async move {
            openai::check_images(config, req.messages)?;
            match api(config) {
                ProviderApi::Completions => openai::stream(http, config, req, on_delta).await,
                ProviderApi::Responses => {
                    openai_responses::stream(http, config, req, on_delta).await
                }
                ProviderApi::Anthropic => anthropic::stream(http, config, req, on_delta).await,
            }
        })
    }
}

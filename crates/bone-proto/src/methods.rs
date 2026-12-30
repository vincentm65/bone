use serde::{Deserialize, Serialize, de::DeserializeOwned};

use std::collections::BTreeMap;

use crate::types::{
    AskId, ChatMessage, DeltaKind, SessionId, SessionInfo, ToolCall, ToolTiming, TurnId,
    TurnOutcome, TurnTiming, Usage,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    Running,
    Exited,
    Cancelled,
    TimedOut,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub session_id: SessionId,
    pub id: String,
    pub command: String,
    pub state: ProcessState,
    pub running: bool,
    pub pid: Option<u32>,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub tail: String,
    pub output_bytes: u64,
    pub truncated: bool,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub error: Option<String>,
    #[serde(default)]
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessesResult {
    pub version: u64,
    pub processes: Vec<ProcessSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessChunk {
    pub offset: u64,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessChangedParams {
    pub session_id: SessionId,
    pub version: u64,
    pub process: ProcessSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk: Option<ProcessChunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessReadParams {
    pub session_id: SessionId,
    pub id: String,
    #[serde(default)]
    pub from: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessOutput {
    pub offset: u64,
    pub data: String,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessResizeParams {
    pub session_id: SessionId,
    pub id: String,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessRef {
    pub session_id: SessionId,
    pub id: String,
}

pub trait Method: 'static {
    const METHOD: &'static str;
    type Params: Serialize + DeserializeOwned + Send + 'static;
    type Result: Serialize + DeserializeOwned + Send + 'static;
}

pub trait Notification {
    const METHOD: &'static str;
    type Params: Serialize + DeserializeOwned + Send + 'static;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}

macro_rules! method {
    ($(#[$doc:meta])* $ty:ident, $name:literal, $params:ty => $result:ty) => {
        $(#[$doc])*
        pub enum $ty {}
        impl Method for $ty {
            const METHOD: &'static str = $name;
            type Params = $params;
            type Result = $result;
        }
    };
}

macro_rules! notification {
    ($(#[$doc:meta])* $ty:ident, $name:literal, $params:ty) => {
        $(#[$doc])*
        pub enum $ty {}
        impl Notification for $ty {
            const METHOD: &'static str = $name;
            type Params = $params;
        }
    };
}

pub const METHODS: &[&str] = &[
    Initialize::METHOD,
    Shutdown::METHOD,
    CoreStop::METHOD,
    Echo::METHOD,
    SessionCreate::METHOD,
    SessionList::METHOD,
    SessionActive::METHOD,
    SessionMessages::METHOD,
    SessionSet::METHOD,
    SessionCd::METHOD,
    SessionDelete::METHOD,
    SessionCompact::METHOD,
    AttachmentUpload::METHOD,
    AttachmentRead::METHOD,
    TurnStart::METHOD,
    TurnCancel::METHOD,
    TurnSteer::METHOD,
    QueueAdd::METHOD,
    QueueRemove::METHOD,
    QueueUpdate::METHOD,
    QueueMove::METHOD,
    QueueClear::METHOD,
    QueueResume::METHOD,
    AskRespond::METHOD,
    AskList::METHOD,
    HealthCheck::METHOD,
    CoreReload::METHOD,
    PluginList::METHOD,
    PluginLoad::METHOD,
    PluginUnload::METHOD,
    PluginReload::METHOD,
    ModelList::METHOD,
    ModelUse::METHOD,
    ModelComplete::METHOD,
    ModelCancel::METHOD,
    McpList::METHOD,
    McpReconnect::METHOD,
    McpAuth::METHOD,
    McpAuthCode::METHOD,
    McpSignOut::METHOD,
    LuaCall::METHOD,
    StoreQuery::METHOD,
    SettingsGet::METHOD,
    SettingsSet::METHOD,
    SettingsReset::METHOD,
    SecretsSet::METHOD,
    SecretsList::METHOD,
    ProcessesGet::METHOD,
    ProcessesList::METHOD,
    ProcessCancel::METHOD,
    ProcessRead::METHOD,
    ProcessResize::METHOD,
];

pub const NOTIFICATIONS: &[&str] = &[
    Echoed::METHOD,
    TurnStarted::METHOD,
    MessageDelta::METHOD,
    MessageCompleted::METHOD,
    ToolStarted::METHOD,
    ToolFinished::METHOD,
    ToolOutput::METHOD,
    AskRequested::METHOD,
    AskResolved::METHOD,
    TurnFinished::METHOD,
    TurnSteered::METHOD,
    QueueChanged::METHOD,
    CoreReloaded::METHOD,
    SessionUpdated::METHOD,
    SessionCompacted::METHOD,
    SessionDeleted::METHOD,
    SessionCreated::METHOD,
    SessionChanged::METHOD,
    ModelDeltaEvent::METHOD,
    ModelCompleted::METHOD,
    SettingsChanged::METHOD,
    ProcessChanged::METHOD,
    LuaEvent::METHOD,
];

method!(
    Initialize, "initialize", InitializeParams => InitializeResult
);
method!(
    Shutdown, "shutdown", Empty => ()
);
method!(
    CoreStop, "core/stop", Empty => StopResult
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopResult {
    pub stopping: bool,
}

method!(
    ProcessesGet, "processes/get", SessionRef => ProcessesResult
);
method!(
    ProcessesList, "processes/list", Empty => ProcessesResult
);
method!(
    ProcessCancel, "process/cancel", ProcessRef => ()
);
method!(
    ProcessRead, "process/read", ProcessReadParams => ProcessOutput
);
method!(
    ProcessResize, "process/resize", ProcessResizeParams => ()
);
method!(
    Echo, "echo", EchoParams => EchoParams
);
notification!(Echoed, "echoed", EchoParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeParams {
    pub protocol_version: u32,
    pub client_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeResult {
    pub protocol_version: u32,
    pub server_name: String,
    pub server_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EchoParams {
    pub text: String,
}

method!(
    SessionCreate, "session/create", SessionCreateParams => SessionInfo
);
method!(
    SessionList, "session/list", Empty => Vec<SessionInfo>
);
method!(
    SessionActive, "session/active", Empty => Vec<SessionId>
);
method!(
    SessionMessages, "session/messages", SessionMessagesParams => SessionMessagesResult
);

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMessagesParams {
    pub session_id: SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCreateParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incognito: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRef {
    pub session_id: SessionId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMessagesResult {
    pub info: SessionInfo,
    pub messages: Vec<ChatMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_turn: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_paused: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted_turns: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tool_times: BTreeMap<String, ToolTiming>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub turn_times: BTreeMap<usize, TurnTiming>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub active_tools: BTreeMap<String, u64>,
}

method!(
    SessionSet, "session/set", SessionSetParams => SessionInfo
);
method!(
    SessionDelete, "session/delete", SessionRef => ()
);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSetParams {
    pub session_id: SessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

method!(
    SessionCd, "session/cd", SessionCdParams => SessionInfo
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCdParams {
    pub session_id: SessionId,
    pub cwd: String,
}

method!(
    SessionCompact, "session/compact", SessionCompactParams => SessionCompactedParams
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCompactParams {
    pub session_id: SessionId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCompactedParams {
    pub session_id: SessionId,
    pub messages: usize,
    pub tokens_before: u64,
    pub tokens_after: u64,
    pub reason: String,
}

method!(
    TurnStart, "turn/start", TurnStartParams => TurnStartResult
);
method!(
    TurnCancel, "turn/cancel", SessionRef => ()
);
method!(
    TurnSteer, "turn/steer", TurnSteerParams => ()
);

method!(
    QueueAdd, "queue/add", QueueAddParams => QueueAddResult
);
method!(
    QueueRemove, "queue/remove", QueueItemRef => ()
);
method!(
    QueueUpdate, "queue/update", QueueUpdateParams => ()
);
method!(
    QueueMove, "queue/move", QueueMoveParams => ()
);
method!(
    QueueClear, "queue/clear", SessionRef => ()
);
method!(
    QueueResume, "queue/resume", SessionRef => ()
);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueMode {
    #[default]
    Steer,
    Next,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: u64,
    pub text: String,
    pub mode: QueueMode,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ImageAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueAddParams {
    pub session_id: SessionId,
    pub text: String,
    #[serde(default)]
    pub mode: QueueMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ImageAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueAddResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<TurnId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItemRef {
    pub session_id: SessionId,
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueUpdateParams {
    pub session_id: SessionId,
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<QueueMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<crate::types::ImageAttachment>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueMoveParams {
    pub session_id: SessionId,
    pub id: u64,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueChangedParams {
    pub session_id: SessionId,
    pub items: Vec<QueuedMessage>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

method!(
    AskRespond, "ask/respond", AskRespondParams => ()
);

method!(
    AskList, "ask/list", Empty => Vec<AskRequestedParams>
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStartParams {
    pub session_id: SessionId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ImageAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnSteerParams {
    pub session_id: SessionId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ImageAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStartResult {
    pub turn_id: TurnId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRespondParams {
    pub ask_id: AskId,
    pub answer: serde_json::Value,
}

method!(
    HealthCheck, "health/check", Empty => Vec<HealthItem>
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthItem {
    pub name: String,
    pub status: HealthStatus,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Warn,
    Error,
}

method!(
    SettingsGet, "settings/get", Empty => serde_json::Value
);
method!(
    SettingsSet, "settings/set", SettingSet => serde_json::Value
);
method!(
    SettingsReset, "settings/reset", SettingPath => serde_json::Value
);

method!(
    SecretsSet, "secrets/set", SecretSet => Vec<String>
);
method!(
    SecretsList, "secrets/list", Empty => Vec<String>
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSet {
    pub provider: String,
    #[serde(default)]
    pub key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingSet {
    pub path: String,
    pub value: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingPath {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsChangedParams {
    pub path: String,
    pub value: serde_json::Value,
    pub settings: serde_json::Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReloadParams {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub if_changed: bool,
}

method!(
    CoreReload, "core/reload", ReloadParams => ReloadResult
);
method!(
    PluginList, "plugin/list", Empty => Vec<PluginInfo>
);
method!(
    PluginLoad, "plugin/load", PluginRef => ReloadResult
);
method!(
    PluginUnload, "plugin/unload", PluginRef => ReloadResult
);
method!(
    PluginReload, "plugin/reload", PluginRef => ReloadResult
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRef {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub core: bool,
    pub loaded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReloadResult {
    pub plugins: Vec<PluginInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

method!(
    ModelList, "model/list", MaybeSession => Vec<ModelInfo>
);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaybeSession {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}
method!(
    ModelUse, "model/use", ModelUseParams => serde_json::Value
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUseParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub model: String,
}

method!(
    ModelComplete, "model/complete", ModelCompleteParams => ModelRequest
);
method!(
    ModelCancel, "model/cancel", ModelRequest => ()
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_images: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_limit: Option<u64>,
    pub name: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub current: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default = "yes")]
    pub stream_usage: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_reasoning: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "crate::types::ProviderApi::is_completions"
    )]
    pub api: crate::types::ProviderApi,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub api_auto: bool,
    #[serde(default)]
    pub has_key: bool,
    #[serde(default)]
    pub added: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCompleteParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub messages: Vec<ChatMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub options: serde_json::Value,
    #[serde(default)]
    pub stream: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub request_id: u64,
}

method!(
    McpList, "mcp/list", Empty => Vec<McpServerInfo>
);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub name: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lazy: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed_in: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_info: Vec<McpToolInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRef {
    pub name: String,
}

method!(
    McpReconnect, "mcp/reconnect", McpRef => Empty
);

method!(
    McpAuth, "mcp/auth", McpRef => McpAuthStart
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpAuthStart {
    pub url: String,
    pub redirect_uri: String,
}

method!(
    McpAuthCode, "mcp/auth_code", McpAuthCodeParams => Empty
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpAuthCodeParams {
    pub name: String,
    pub code: String,
}

method!(
    McpSignOut, "mcp/sign_out", McpRef => Empty
);

method!(
    LuaCall, "lua/call", LuaCallParams => serde_json::Value
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LuaCallParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub args: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

notification!(LuaEvent, "lua/event", LuaEventParams);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LuaEventParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

notification!(TurnStarted, "turn/started", TurnStartedParams);
notification!(MessageDelta, "message/delta", MessageDeltaParams);
notification!(
    MessageCompleted,
    "message/completed",
    MessageCompletedParams
);
notification!(ToolStarted, "tool/started", ToolStartedParams);
notification!(ToolFinished, "tool/finished", ToolFinishedParams);
notification!(ToolOutput, "tool/output", ToolOutputParams);
notification!(AskRequested, "ask/requested", AskRequestedParams);
notification!(AskResolved, "ask/resolved", AskResolvedParams);
notification!(TurnFinished, "turn/finished", TurnFinishedParams);
notification!(QueueChanged, "queue/changed", QueueChangedParams);
notification!(TurnSteered, "turn/steered", TurnStartedParams);
notification!(SettingsChanged, "settings/changed", SettingsChangedParams);
notification!(CoreReloaded, "core/reloaded", ReloadResult);
notification!(ProcessChanged, "process/changed", ProcessChangedParams);
notification!(SessionCreated, "session/created", SessionInfo);
notification!(SessionChanged, "session/changed", SessionInfo);
notification!(SessionDeleted, "session/deleted", SessionRef);
notification!(
    SessionCompacted,
    "session/compacted",
    SessionCompactedParams
);
notification!(
    SessionCompactFailed,
    "session/compact_failed",
    SessionCompactFailedParams
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCompactFailedParams {
    pub session_id: SessionId,
    pub reason: String,
    pub error: String,
}
notification!(ModelDeltaEvent, "model/delta", ModelDeltaParams);
notification!(ModelCompleted, "model/completed", ModelCompletedParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDeltaParams {
    pub request_id: u64,
    pub kind: DeltaKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCompletedParams {
    pub request_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<ChatMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

notification!(SessionUpdated, "session/updated", SessionUpdatedParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionUpdatedParams {
    pub session_id: SessionId,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStartedParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ImageAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDeltaParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub kind: DeltaKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageCompletedParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub message: ChatMessage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStartedParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub call: ToolCall,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolFinishedParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub call_id: String,
    pub output: String,
    pub is_error: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutputParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub call_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRequestedParams {
    pub ask_id: AskId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    pub question: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskResolvedParams {
    pub ask_id: AskId,
    #[serde(default)]
    pub answer: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFinishedParams {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub outcome: TurnOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<TurnTiming>,
}

method!(
    StoreQuery, "store/query", StoreQueryParams => StoreQueryResult
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreQueryParams {
    pub sql: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<serde_json::Value>>,
    #[serde(default)]
    pub truncated: bool,
}

method!(
    AttachmentUpload, "attachment/upload", AttachmentUploadParams => crate::types::ImageAttachment
);
method!(
    AttachmentRead, "attachment/read", AttachmentReadParams => AttachmentReadResult
);
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentUploadParams {
    pub data: String,
    #[serde(default)]
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentReadParams {
    pub id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentReadResult {
    pub data: String,
}

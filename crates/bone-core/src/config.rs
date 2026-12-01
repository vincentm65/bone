use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct CoreConfig {
    pub provider: ProviderConfig,
    #[serde(default)]
    pub system_prompt: Option<String>,
    pub data_dir: PathBuf,
    #[serde(default = "default_true")]
    pub parallel_tools: bool,
    #[serde(default)]
    pub compact: CompactConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompactConfig {
    pub keep: usize,
    pub auto: bool,
    pub limit: Option<u64>,
    pub provider: Option<String>,
    pub prompt: Option<String>,
}

impl Default for CompactConfig {
    fn default() -> Self {
        CompactConfig {
            keep: 0,
            auto: true,
            limit: None,
            provider: None,
            prompt: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub supports_images: Option<bool>,
    #[serde(default)]
    pub compact_limit: Option<u64>,
    #[serde(default)]
    pub base_url: String,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(skip)]
    pub options: serde_json::Value,
    pub model: String,
    #[serde(default, deserialize_with = "string_list")]
    pub models: Vec<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default = "default_true")]
    pub stream_usage: bool,
    #[serde(default)]
    pub replay_reasoning: Option<bool>,
    #[serde(default)]
    pub api: Option<bone_proto::types::ProviderApi>,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub body: serde_json::Value,
}

impl ProviderConfig {
    pub fn effort(&self) -> Option<&str> {
        self.reasoning_effort
            .as_deref()
            .filter(|e| !e.is_empty() && *e != "default")
    }
}

impl Default for ProviderConfig {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({ "model": "" })).expect("defaults deserialize")
    }
}

fn default_true() -> bool {
    true
}

fn string_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    use serde::de::Error;
    match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => Ok(Vec::new()),
        serde_json::Value::Object(o) if o.is_empty() => Ok(Vec::new()),
        v => serde_json::from_value(v)
            .map_err(|_| D::Error::custom("models is a list of model names")),
    }
}

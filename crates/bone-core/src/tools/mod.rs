mod edit_file;
mod read_file;
mod shell;
mod write_file;

pub use shell::kill_all_jobs;
pub(crate) use shell::{ProcessRegistry, ProcessState, ProcessView, trim_front};

use std::path::{Component, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

pub struct ToolContext {
    pub cwd: PathBuf,
    pub session_id: String,
    pub call_id: String,
    pub cancel: CancellationToken,
    pub(crate) jobs: Arc<ProcessRegistry>,
    pub output: Option<OutputSink>,
    pub(crate) processes: Option<ProcessUpdateSink>,
}

pub type OutputSink = Arc<dyn Fn(&str) + Send + Sync>;

pub(crate) type ProcessUpdateSink = Arc<dyn Fn(ProcessView, u64) + Send + Sync>;

impl ToolContext {
    pub fn resolve(&self, path: &str) -> PathBuf {
        let path = match (path.strip_prefix('~'), bone_lua::sys::home_dir()) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
                home.join(rest.trim_start_matches(['/', '\\']))
            }
            _ => PathBuf::from(path),
        };
        let mut out = PathBuf::new();
        for part in self.cwd.join(path).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                part => out.push(part),
            }
        }
        out
    }
}

const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub(crate) fn decode_legacy(bytes: &[u8]) -> Option<String> {
    if matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..])
        || bytes.utf8_chunks().any(|c| !c.valid().is_ascii())
    {
        return None;
    }
    Some(
        bytes
            .iter()
            .map(|&b| match b {
                0x80..=0x9f => CP1252[usize::from(b - 0x80)],
                _ => char::from(b),
            })
            .collect(),
    )
}

pub(crate) fn encode_legacy(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| match CP1252.iter().position(|&x| x == c) {
            Some(i) => Some(0x80 + i as u8),
            None => u8::try_from(c).ok().filter(|b| !(0x80..=0x9f).contains(b)),
        })
        .collect()
}

pub(crate) enum Encoding {
    Utf8,
    Utf16 { big_endian: bool },
    Cp1252,
}

pub(crate) fn decode_utf16(bytes: &[u8]) -> Option<(String, Encoding)> {
    let big_endian = match bytes {
        [0xFF, 0xFE, ..] => false,
        [0xFE, 0xFF, ..] => true,
        _ => return None,
    };
    let (pairs, rest) = bytes[2..].as_chunks::<2>();
    let order = [u16::from_le_bytes, u16::from_be_bytes][usize::from(big_endian)];
    let text = char::decode_utf16(pairs.iter().map(|&p| order(p)))
        .collect::<Result<String, _>>()
        .ok()?;
    rest.is_empty()
        .then_some((text, Encoding::Utf16 { big_endian }))
}

pub(crate) fn encode_utf16(text: &str, big_endian: bool) -> Vec<u8> {
    let bom = [[0xFF, 0xFE], [0xFE, 0xFF]][usize::from(big_endian)];
    let order = [u16::to_le_bytes, u16::to_be_bytes][usize::from(big_endian)];
    bom.into_iter()
        .chain(text.encode_utf16().flat_map(order))
        .collect()
}

pub type ToolResult = Result<String, String>;

pub struct ToolResponse {
    pub output: String,
    pub images: Vec<(Vec<u8>, String)>,
}

impl From<String> for ToolResponse {
    fn from(output: String) -> Self {
        Self {
            output,
            images: Vec::new(),
        }
    }
}

pub const MAX_PARALLEL: usize = 8;

pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;
    fn call<'a>(&'a self, args: Value, ctx: &'a ToolContext) -> BoxFuture<'a, ToolResult>;
    fn call_with_images<'a>(
        &'a self,
        args: Value,
        ctx: &'a ToolContext,
    ) -> BoxFuture<'a, Result<ToolResponse, String>> {
        Box::pin(async move { self.call(args, ctx).await.map(Into::into) })
    }
    fn parallel(&self) -> Option<usize> {
        None
    }
}

#[derive(Clone)]
pub struct Registry {
    tools: Vec<Arc<dyn Tool>>,
    specs: Vec<ToolSpec>,
}

impl Registry {
    pub fn empty() -> Self {
        Registry {
            tools: Vec::new(),
            specs: Vec::new(),
        }
    }

    pub fn builtin() -> Self {
        let mut r = Self::empty();
        r.register(Arc::new(read_file::ReadFile::new()));
        r.register(Arc::new(write_file::WriteFile::new()));
        r.register(Arc::new(edit_file::EditFile::new()));
        r.register(Arc::new(shell::Shell::new()));
        r
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        let name = tool.spec().name.clone();
        if let Some(i) = self.tools.iter().position(|t| t.spec().name == name) {
            self.specs[i] = tool.spec().clone();
            self.tools[i] = tool;
        } else {
            self.specs.push(tool.spec().clone());
            self.tools.push(tool);
        }
    }

    pub fn specs(&self) -> &[ToolSpec] {
        &self.specs
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.spec().name == name)
    }
}

pub fn parse_args(raw: &str) -> Result<Value, String> {
    if raw.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_str(raw).map_err(|e| {
        if e.is_eof() {
            format!(
                "the arguments were cut off after {} bytes, likely at the output token limit; \
                 send less at once, e.g. fewer or smaller edits",
                raw.len()
            )
        } else {
            format!(
                "the arguments are not valid JSON ({e}); inside strings, write newlines as \\n \
                 and escape quotes"
            )
        }
    })
}

fn typed_args<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| format!("invalid arguments: {e}"))
}

fn truncate_middle(s: &str, head: usize, tail: usize) -> String {
    if s.len() <= head + tail {
        return s.to_owned();
    }
    let mut h = head;
    while !s.is_char_boundary(h) {
        h -= 1;
    }
    let mut t = s.len() - tail;
    while !s.is_char_boundary(t) {
        t += 1;
    }
    format!(
        "{}\n\n[... {} bytes omitted ...]\n\n{}",
        &s[..h],
        t - h,
        &s[t..]
    )
}

#[cfg(test)]
mod tests;

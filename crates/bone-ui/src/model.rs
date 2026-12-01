use mlua::{Table, Value};
use serde_json::Value as Json;

use crate::text::{sanitize, truncate, width};

const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PromptSpec {
    pub prefix: Vec<Item>,
    pub continuation: Option<Vec<Item>>,
    pub placeholder: Vec<Item>,
    pub border: Option<Border>,
    pub background: Option<String>,
    pub pad_rows: u16,
    pub pad_cols: u16,
    pub min_rows: usize,
    pub max_rows: Option<usize>,
    pub has_top: bool,
    pub has_bottom: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Border {
    pub chars: [char; 6],
    pub hl: String,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

const BORDERS: [(&str, &str); 5] = [
    ("rounded", "╭╮╰╯─│"),
    ("single", "┌┐└┘─│"),
    ("double", "╔╗╚╝═║"),
    ("thick", "┏┓┗┛━┃"),
    ("ascii", "++++-|"),
];

pub fn border_of(v: Value) -> mlua::Result<Option<Border>> {
    let (style, hl, sides) = match v {
        Value::Nil | Value::Boolean(false) => return Ok(None),
        Value::Boolean(true) => ("rounded".to_owned(), None, None),
        Value::String(s) => (s.to_str()?.to_owned(), None, None),
        Value::Table(t) => (
            t.get::<Option<String>>("chars")?
                .or(t.get::<Option<String>>("style")?)
                .unwrap_or_else(|| "rounded".into()),
            t.get::<Option<String>>("hl")?,
            t.get::<Option<String>>("sides")?,
        ),
        other => {
            return Err(mlua::Error::runtime(format!(
                "border is a style name or a table, not {}",
                other.type_name()
            )));
        }
    };
    let chars = BORDERS
        .iter()
        .find(|(name, _)| *name == style)
        .map_or(style.as_str(), |(_, c)| c);
    let chars: Vec<char> = chars.chars().collect();
    let chars: [char; 6] = chars.try_into().map_err(|_| {
        mlua::Error::runtime(format!(
            "border style {style:?} is not one of rounded, single, double, thick, ascii, or 6 characters"
        ))
    })?;
    let sides = sides.unwrap_or_else(|| "tblr".into());
    Ok(Some(Border {
        chars,
        hl: hl.unwrap_or_else(|| "PromptBorder".into()),
        top: sides.contains('t'),
        bottom: sides.contains('b'),
        left: sides.contains('l'),
        right: sides.contains('r'),
    }))
}

#[derive(Debug, Clone)]
pub struct Mark {
    pub row: usize,
    pub from: usize,
    pub to: usize,
    pub hl: String,
}

#[derive(Debug, Clone, Default)]
pub struct PromptMarks {
    pub ranges: Vec<Mark>,
    pub ghost: Option<String>,
    pub ghost_hl: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    Auto,
    Fill,
    Cells(u16),
    Percent(u16),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LayoutNode {
    Leaf {
        name: String,
        size: Size,
    },
    Split {
        rows: bool,
        sep: Option<String>,
        size: Size,
        children: Vec<LayoutNode>,
    },
}

impl LayoutNode {
    pub fn leaf(name: &str, size: Option<Size>) -> Self {
        let default = if ["chat", "panel"].contains(&name.split(':').next().unwrap_or(name)) {
            Size::Fill
        } else {
            Size::Auto
        };
        LayoutNode::Leaf {
            name: name.to_owned(),
            size: size.unwrap_or(default),
        }
    }

    pub fn size(&self) -> Size {
        match self {
            LayoutNode::Leaf { size, .. } | LayoutNode::Split { size, .. } => *size,
        }
    }

    pub fn contains(&self, leaf: &str) -> bool {
        match self {
            LayoutNode::Leaf { name, .. } => name == leaf,
            LayoutNode::Split { children, .. } => children.iter().any(|c| c.contains(leaf)),
        }
    }
}

fn parse_size(v: Value) -> mlua::Result<Option<Size>> {
    Ok(match v {
        Value::Nil => None,
        Value::Integer(n) => Some(Size::Cells(n.clamp(0, u16::MAX as i64) as u16)),
        Value::Number(n) => Some(Size::Cells(n.max(0.0) as u16)),
        Value::String(s) => {
            let s = s.to_str()?.to_owned();
            match s.as_str() {
                "auto" => Some(Size::Auto),
                "fill" => Some(Size::Fill),
                p if p.ends_with('%') => Some(Size::Percent(
                    p[..p.len() - 1]
                        .trim()
                        .parse::<u16>()
                        .map_err(|_| mlua::Error::runtime(format!("bad size {s:?}")))?
                        .min(100),
                )),
                _ => return Err(mlua::Error::runtime(format!("bad size {s:?}"))),
            }
        }
        other => {
            return Err(mlua::Error::runtime(format!(
                "a size is a number, \"auto\", \"fill\" or \"N%\", not {}",
                other.type_name()
            )));
        }
    })
}

pub fn layout_children(t: &Table) -> mlua::Result<Vec<LayoutNode>> {
    t.sequence_values::<Value>()
        .map(|v| layout_node(v?))
        .collect()
}

fn layout_node(v: Value) -> mlua::Result<LayoutNode> {
    match v {
        Value::String(s) => Ok(LayoutNode::leaf(&s.to_str()?, None)),
        Value::Table(t) => {
            let size = parse_size(t.get("size")?)?;
            for (key, rows) in [("rows", true), ("cols", false)] {
                if let Some(children) = t.get::<Option<Table>>(key)? {
                    return Ok(LayoutNode::Split {
                        rows,
                        sep: t.get("sep")?,
                        size: size.unwrap_or(Size::Fill),
                        children: layout_children(&children)?,
                    });
                }
            }
            if let Some(id) = t.get::<Option<String>>("panel")? {
                return Ok(LayoutNode::leaf(&format!("panel:{id}"), size));
            }
            let name: Option<String> = match t.get::<Option<String>>(1)? {
                Some(n) => Some(n),
                None => t.get("name")?,
            };
            match name {
                Some(n) => Ok(LayoutNode::leaf(&n, size)),
                None => Err(mlua::Error::runtime(
                    "a layout entry is a name, { name, size = … }, { rows = {…} } or { cols = {…} }",
                )),
            }
        }
        other => Err(mlua::Error::runtime(format!(
            "a layout entry is a name or a table, not {}",
            other.type_name()
        ))),
    }
}

#[derive(Debug, Clone)]
pub struct Spinner {
    pub frames: Vec<String>,
    pub interval_ms: u64,
}

impl Default for Spinner {
    fn default() -> Self {
        Spinner {
            frames: SPINNER.iter().map(|c| c.to_string()).collect(),
            interval_ms: 100,
        }
    }
}

impl Spinner {
    pub fn frame(&self) -> String {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis()) as u64;
        let n = self.frames.len().max(1) as u64;
        self.frames
            .get(((ms / self.interval_ms.max(1)) % n) as usize)
            .cloned()
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Text(String, String),
    Fill(String, String),
}

pub fn layout_items(items: &[Item], width_cols: usize) -> Vec<(String, &str)> {
    let text_w: usize = items
        .iter()
        .map(|i| match i {
            Item::Text(t, _) => width(t),
            Item::Fill(..) => 0,
        })
        .sum();
    let fills = items.iter().filter(|i| matches!(i, Item::Fill(..))).count();
    let spare = width_cols.saturating_sub(text_w);
    let mut spans = Vec::new();
    let mut used = 0;
    let mut fill_i = 0;
    for (i, item) in items.iter().enumerate() {
        if used >= width_cols {
            break;
        }
        match item {
            Item::Text(t, hl) => {
                let room = width_cols - used;
                let more = items[i + 1..]
                    .iter()
                    .any(|i| matches!(i, Item::Text(t, _) if width(t) > 0));
                let t = if width(t) > room || (width(t) == room && more) {
                    truncate(&format!("{t}…"), room)
                } else {
                    t.clone()
                };
                used += width(&t);
                spans.push((t, hl.as_str()));
            }
            Item::Fill(ch, hl) => {
                let n = spare / fills + usize::from(fill_i < spare % fills);
                fill_i += 1;
                let n = n.min(width_cols - used);
                used += n;
                let ch = ch.chars().next().unwrap_or(' ');
                spans.push((ch.to_string().repeat(n), hl.as_str()));
            }
        }
    }
    spans
}

pub fn line_of(lua: &mlua::Lua, v: Value, ctx: &Json, hl: &str) -> mlua::Result<Vec<Item>> {
    match v {
        Value::Function(f) => parse_items(f.call::<Value>(bone_lua::to_lua(lua, ctx)?)?, hl),
        v => parse_items(v, hl),
    }
}

pub fn parse_items(v: Value, default_hl: &str) -> mlua::Result<Vec<Item>> {
    let text = |s: &str| sanitize(s).replace('\n', " ");
    let t = match v {
        Value::String(s) => return Ok(vec![Item::Text(text(&s.to_str()?), default_hl.into())]),
        Value::Nil => return Ok(Vec::new()),
        Value::Table(t) => t,
        other => {
            return Err(mlua::Error::runtime(format!(
                "a line is a string or a list, not {}",
                other.type_name()
            )));
        }
    };
    let mut out = Vec::new();
    for item in t.sequence_values::<Value>() {
        out.push(match item? {
            Value::String(s) if s.to_str()?.as_ref() == "%=" => {
                Item::Fill(" ".into(), default_hl.into())
            }
            Value::String(s) => Item::Text(text(&s.to_str()?), default_hl.into()),
            Value::Integer(i) => Item::Text(i.to_string(), default_hl.into()),
            Value::Number(n) => Item::Text(n.to_string(), default_hl.into()),
            Value::Table(it) => {
                let hl = it
                    .get::<Option<String>>("hl")?
                    .or(it.get::<Option<String>>(2)?)
                    .unwrap_or_else(|| default_hl.into());
                match it.get::<Option<String>>("fill")? {
                    Some(fill) => Item::Fill(fill, hl),
                    None => {
                        let t = it
                            .get::<Option<String>>("text")?
                            .or(it.get::<Option<String>>(1)?)
                            .unwrap_or_default();
                        Item::Text(text(&t), hl)
                    }
                }
            }
            other => {
                return Err(mlua::Error::runtime(format!(
                    "bad item: {}",
                    other.type_name()
                )));
            }
        });
    }
    Ok(out)
}

pub fn items_width(items: &[Item]) -> usize {
    items
        .iter()
        .map(|i| match i {
            Item::Text(t, _) => width(t),
            Item::Fill(..) => 0,
        })
        .sum()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineCopy {
    pub skip: usize,
    pub lead: String,
    pub join: Option<String>,
}

pub type CopyLine = (Vec<Item>, Option<LineCopy>);

pub fn parse_lines(v: Value) -> mlua::Result<Option<Vec<Vec<Item>>>> {
    Ok(parse_lines_copy(v)?.map(|lines| lines.into_iter().map(|(l, _)| l).collect()))
}

pub fn parse_lines_copy(v: Value) -> mlua::Result<Option<Vec<CopyLine>>> {
    let copy = |c: mlua::Table| -> mlua::Result<_> {
        Ok(LineCopy {
            skip: c.get::<Option<usize>>("skip")?.unwrap_or(0),
            lead: c.get::<Option<String>>("lead")?.unwrap_or_default(),
            join: c.get("join")?,
        })
    };
    match v {
        Value::Nil => Ok(None),
        Value::Table(t) => t
            .sequence_values::<Value>()
            .map(|l| {
                let l = l?;
                let c = match &l {
                    Value::Table(t) => t.get::<Option<mlua::Table>>("copy")?.map(copy),
                    _ => None,
                };
                Ok((parse_items(l, "Normal")?, c.transpose()?))
            })
            .collect::<mlua::Result<_>>()
            .map(Some),
        other => Err(mlua::Error::runtime(format!(
            "expected a list of lines or nil, not {}",
            other.type_name()
        ))),
    }
}

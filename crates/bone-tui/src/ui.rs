use ratatui::text::{Line, Span};
use serde_json::Value as Json;

pub use bone_ui::model::*;

use crate::app::App;
use crate::chat::bare;
use crate::editor::TextBuffer;
use crate::layout::BufferId;
use crate::theme::Theme;

pub fn render_items(items: &[Item], width_cols: usize, theme: &Theme) -> Line<'static> {
    let spans: Vec<Span<'static>> = bone_ui::model::layout_items(items, width_cols)
        .into_iter()
        .map(|(t, hl)| Span::styled(t, theme.hl(hl)))
        .collect();
    Line::from(spans)
}

impl App {
    pub fn read_spinner(&mut self) -> Spinner {
        bone_ui::lua::ui::read_spinner(self)
    }

    pub fn ui_title(&mut self) -> Option<String> {
        bone_ui::lua::ui::ui_title(self)
    }

    pub fn statusline_ctx(&mut self, width_cols: u16, buf: BufferId) -> Json {
        bone_ui::lua::ui::statusline_ctx(self, width_cols, buf)
    }

    pub fn layout(&mut self) -> LayoutNode {
        bone_ui::lua::ui::layout(self)
    }

    pub fn ui_defined(&self, name: &str) -> bool {
        bone_ui::lua::ui::ui_defined(self, name)
    }

    pub fn prompt_spec(&mut self, ctx: &Json) -> PromptSpec {
        bone_ui::lua::ui::prompt_spec(self, ctx)
    }

    pub fn prompt_edge(&mut self, edge: &str, ctx: &Json, hl: &str) -> Vec<Item> {
        bone_ui::lua::ui::prompt_edge(self, edge, ctx, hl)
    }

    pub fn prompt_highlight(&mut self, ctx: &Json) -> PromptMarks {
        bone_ui::lua::ui::prompt_highlight(self, ctx)
    }

    pub fn prompt_ctx(&mut self, width_cols: u16, buf: BufferId, text: &TextBuffer) -> Json {
        bone_ui::lua::ui::prompt_ctx(self, width_cols, buf, text)
    }

    pub fn ui_items(&mut self, name: &str, ctx: Json, default_hl: &str) -> Option<Vec<Item>> {
        bone_ui::lua::ui::ui_items(self, name, ctx, default_hl)
    }

    pub fn render_chat(
        &mut self,
        buf: BufferId,
        width_cols: usize,
        view: bone_ui::lua::ChatView,
    ) -> usize {
        bone_ui::lua::render_chat(
            self,
            buf,
            width_cols,
            view,
            &|app: &App, items, copy, width| (render_items(items, width, &app.theme), copy),
            &|data, width, first| bare(data, width, first),
        )
    }

    pub fn region_sized(
        &mut self,
        name: &str,
        width_cols: u16,
        height: u16,
        rows: bool,
        exact: bool,
    ) -> Option<(u16, Vec<Line<'static>>)> {
        let (size, lines) =
            bone_ui::lua::ui::region_sized(self, name, width_cols, height, rows, exact)?;
        let w = if rows { width_cols } else { size } as usize;
        Some((
            size,
            lines
                .iter()
                .map(|l| render_items(l, w, &self.theme))
                .collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_fill_and_truncate() {
        let t = Theme::default();
        let items = vec![
            Item::Text("ab".into(), "Normal".into()),
            Item::Fill("-".into(), "Dim".into()),
            Item::Text("cd".into(), "Normal".into()),
        ];
        assert_eq!(render_items(&items, 8, &t).to_string(), "ab----cd");
        assert_eq!(render_items(&items, 3, &t).to_string(), "ab…");
        let long = vec![Item::Text("abcdef".into(), "Normal".into())];
        assert_eq!(render_items(&long, 4, &t).to_string(), "abc…");
    }
}

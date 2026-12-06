use std::collections::VecDeque;

use mlua::{Lua, Table};

pub type Pos = (usize, usize);

pub fn pos_out(lua: &Lua, (row, col): Pos) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("row", row)?;
    t.set("col", col)?;
    Ok(t)
}

const MAX_HISTORY: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    lines: Vec<String>,
    row: usize,
    col: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditHistory {
    pub undo: Vec<(String, usize)>,
    pub redo: Vec<(String, usize)>,
    pub typing_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBuffer {
    lines: Vec<String>,
    row: usize,
    col: usize,
    anchor: Option<Pos>,
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
    typing_run: bool,
}

impl Default for TextBuffer {
    fn default() -> Self {
        TextBuffer {
            lines: vec![String::new()],
            row: 0,
            col: 0,
            anchor: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            typing_run: false,
        }
    }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

impl TextBuffer {
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn without_history(&self) -> TextBuffer {
        TextBuffer {
            lines: self.lines.clone(),
            row: self.row,
            col: self.col,
            anchor: self.anchor,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            typing_run: false,
        }
    }

    pub fn clear_undoable(&mut self) {
        if self.is_empty() {
            self.anchor = None;
            return;
        }
        let last = self.lines.len() - 1;
        let end = (last, char_len(&self.lines[last]));
        self.replace_range((0, 0), end, "");
    }

    pub fn set_text(&mut self, text: &str) {
        self.set_text_raw(text);
        self.undo.clear();
        self.redo.clear();
        self.typing_run = false;
    }

    fn set_text_raw(&mut self, text: &str) {
        self.lines = text.split('\n').map(str::to_owned).collect();
        self.row = self.lines.len() - 1;
        self.col = char_len(&self.lines[self.row]);
        self.anchor = None;
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            lines: self.lines.clone(),
            row: self.row,
            col: self.col,
        }
    }

    fn restore(&mut self, snap: Snapshot) {
        self.lines = snap.lines;
        self.row = snap.row;
        self.col = snap.col;
        self.anchor = None;
        self.typing_run = false;
    }

    fn push_stack(stack: &mut VecDeque<Snapshot>, snap: Snapshot) {
        if stack.len() >= MAX_HISTORY {
            stack.pop_front();
        }
        stack.push_back(snap);
    }

    fn push_undo(&mut self) {
        let snap = self.snapshot();
        Self::push_stack(&mut self.undo, snap);
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo.pop_back() else {
            return false;
        };
        let cur = self.snapshot();
        Self::push_stack(&mut self.redo, cur);
        self.restore(snap);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo.pop_back() else {
            return false;
        };
        let cur = self.snapshot();
        Self::push_stack(&mut self.undo, cur);
        self.restore(snap);
        true
    }

    pub fn export_history(&self) -> EditHistory {
        let encode = |stack: &VecDeque<Snapshot>| {
            stack
                .iter()
                .map(|s| (s.lines.join("\n"), offset_in(&s.lines, (s.row, s.col))))
                .collect()
        };
        EditHistory {
            undo: encode(&self.undo),
            redo: encode(&self.redo),
            typing_run: self.typing_run,
        }
    }

    pub fn import_history(&mut self, history: EditHistory) {
        let decode = |items: Vec<(String, usize)>| {
            let mut stack = VecDeque::new();
            for (text, cursor) in items {
                let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
                let (row, col) = pos_in(&lines, cursor);
                Self::push_stack(&mut stack, Snapshot { lines, row, col });
            }
            stack
        };
        self.undo = decode(history.undo);
        self.redo = decode(history.redo);
        self.typing_run = history.typing_run;
    }

    pub fn sync_state(&mut self, text: &str, anchor: usize, cursor: usize, history: EditHistory) {
        self.set_text_raw(text);
        let (a, c) = (self.position(anchor), self.position(cursor));
        if a == c {
            self.row = c.0;
            self.col = c.1;
            self.anchor = None;
        } else {
            self.anchor = Some(a);
            self.row = c.0;
            self.col = c.1;
        }
        self.import_history(history);
    }

    pub fn clamp(&self, (row, col): Pos) -> Pos {
        let row = row.min(self.lines.len() - 1);
        (row, col.min(char_len(&self.lines[row])))
    }

    pub fn offset(&self, pos: Pos) -> usize {
        offset_in(&self.lines, self.clamp(pos))
    }

    pub fn position(&self, offset: usize) -> Pos {
        pos_in(&self.lines, offset)
    }

    pub fn set_cursor(&mut self, pos: Pos) {
        (self.row, self.col) = self.clamp(pos);
        self.typing_run = false;
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.clamp(self.anchor?);
        let cursor = (self.row, self.col);
        match anchor.cmp(&cursor) {
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Less => Some((anchor, cursor)),
            std::cmp::Ordering::Greater => Some((cursor, anchor)),
        }
    }

    pub fn select(&mut self, anchor: Pos, cursor: Pos) {
        self.anchor = Some(self.clamp(anchor));
        self.set_cursor(cursor);
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
        self.typing_run = false;
    }

    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.replace_range(a, b, "");
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    fn delete_selection_raw(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                let (a_off, b_off) = (self.offset(a), self.offset(b));
                let (a_off, b_off) = (a_off.min(b_off), a_off.max(b_off));
                self.replace_range_offsets(a_off, b_off, "");
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    pub fn range_text(&self, a: Pos, b: Pos) -> String {
        let (a, b) = (self.offset(a), self.offset(b));
        let (a, b) = (a.min(b), a.max(b));
        self.text().chars().skip(a).take(b - a).collect()
    }

    pub fn replace_range(&mut self, a: Pos, b: Pos, with: &str) {
        let (a_off, b_off) = (self.offset(a), self.offset(b));
        let (a_off, b_off) = (a_off.min(b_off), a_off.max(b_off));
        let with: String = with.chars().filter(|&c| c != '\r').collect();
        if a_off == b_off && with.is_empty() {
            self.anchor = None;
            self.set_cursor(self.position(a_off));
            return;
        }
        self.push_undo();
        self.typing_run = false;
        self.replace_range_offsets(a_off, b_off, &with);
    }

    fn replace_range_offsets(&mut self, a: usize, b: usize, with: &str) {
        let text = self.text();
        let mut chars = text.chars();
        let mut out: String = chars.by_ref().take(a).collect();
        out.push_str(with);
        out.extend(chars.skip(b - a));
        self.set_text_raw(&out);
        let at = self.position(a + char_len(with));
        (self.row, self.col) = at;
    }

    pub fn clear(&mut self) {
        if !self.is_empty() {
            self.push_undo();
        }
        self.typing_run = false;
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
        self.anchor = None;
    }

    fn line(&self) -> &str {
        &self.lines[self.row]
    }

    pub fn insert_char(&mut self, c: char) {
        if c == '\n' {
            return self.newline();
        }
        let had_sel = self.selection().is_some();
        if had_sel || !self.typing_run {
            self.push_undo();
        } else {
            self.redo.clear();
        }
        if had_sel {
            self.delete_selection_raw();
        } else {
            self.anchor = None;
        }
        let at = byte_at(self.line(), self.col);
        self.lines[self.row].insert(at, c);
        self.col += 1;
        self.typing_run = !c.is_whitespace();
    }

    pub fn insert_str(&mut self, s: &str) {
        let clean: String = s.chars().filter(|&c| c != '\r').collect();
        if clean.is_empty() {
            return;
        }
        self.push_undo();
        self.typing_run = false;
        self.delete_selection_raw();
        for c in clean.chars() {
            if c == '\n' {
                self.newline_raw();
            } else {
                let at = byte_at(self.line(), self.col);
                self.lines[self.row].insert(at, c);
                self.col += 1;
            }
        }
    }

    pub fn newline(&mut self) {
        self.push_undo();
        self.typing_run = false;
        self.delete_selection_raw();
        self.newline_raw();
    }

    fn newline_raw(&mut self) {
        let at = byte_at(self.line(), self.col);
        let rest = self.lines[self.row].split_off(at);
        self.lines.insert(self.row + 1, rest);
        self.row += 1;
        self.col = 0;
    }

    pub fn backspace(&mut self) {
        self.anchor = None;
        self.typing_run = false;
        if self.col > 0 {
            self.push_undo();
            self.col -= 1;
            let at = byte_at(self.line(), self.col);
            self.lines[self.row].remove(at);
        } else if self.row > 0 {
            self.push_undo();
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = char_len(self.line());
            self.lines[self.row].push_str(&line);
        }
    }

    pub fn delete(&mut self) {
        self.anchor = None;
        self.typing_run = false;
        if self.col < char_len(self.line()) {
            self.push_undo();
            let at = byte_at(self.line(), self.col);
            self.lines[self.row].remove(at);
        } else if self.row + 1 < self.lines.len() {
            self.push_undo();
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
    }

    pub fn delete_word_back(&mut self) {
        if self.col == 0 {
            return self.backspace();
        }
        self.push_undo();
        self.typing_run = false;
        self.anchor = None;
        let start = self.word_back_col();
        let line = &mut self.lines[self.row];
        let (a, b) = (byte_at(line, start), byte_at(line, self.col));
        line.replace_range(a..b, "");
        self.col = start;
    }

    pub fn delete_to_line_end(&mut self) {
        self.anchor = None;
        self.typing_run = false;
        let at = byte_at(self.line(), self.col);
        if at == self.lines[self.row].len() {
            return self.delete();
        }
        self.push_undo();
        self.lines[self.row].truncate(at);
    }

    pub fn delete_to_line_start(&mut self) {
        self.anchor = None;
        self.typing_run = false;
        if self.col == 0 {
            return;
        }
        self.push_undo();
        let at = byte_at(self.line(), self.col);
        self.lines[self.row].replace_range(..at, "");
        self.col = 0;
    }

    pub fn left(&mut self) {
        self.col = self.col.saturating_sub(1);
        self.typing_run = false;
    }

    pub fn right(&mut self) {
        self.col = (self.col + 1).min(char_len(self.line()));
        self.typing_run = false;
    }

    pub fn up(&mut self) -> bool {
        self.typing_run = false;
        if self.row == 0 {
            return false;
        }
        self.row -= 1;
        self.col = self.col.min(char_len(self.line()));
        true
    }

    pub fn down(&mut self) -> bool {
        self.typing_run = false;
        if self.row + 1 >= self.lines.len() {
            return false;
        }
        self.row += 1;
        self.col = self.col.min(char_len(self.line()));
        true
    }

    pub fn line_start(&mut self) {
        self.col = 0;
        self.typing_run = false;
    }

    pub fn line_end(&mut self) {
        self.col = char_len(self.line());
        self.typing_run = false;
    }

    pub fn word_forward(&mut self) {
        self.typing_run = false;
        let chars: Vec<char> = self.line().chars().collect();
        let mut i = self.col;
        if i >= chars.len() {
            if self.down() {
                self.col = 0;
            }
            return;
        }
        let start = class(chars[i]);
        while i < chars.len() && class(chars[i]) == start && start != Class::Space {
            i += 1;
        }
        while i < chars.len() && class(chars[i]) == Class::Space {
            i += 1;
        }
        self.col = i;
    }

    pub fn word_back(&mut self) {
        self.typing_run = false;
        if self.col == 0 {
            if self.up() {
                self.line_end();
            }
            return;
        }
        self.col = self.word_back_col();
    }

    fn word_back_col(&self) -> usize {
        let chars: Vec<char> = self.line().chars().collect();
        let mut i = self.col;
        while i > 0 && class(chars[i - 1]) == Class::Space {
            i -= 1;
        }
        if i > 0 {
            let c = class(chars[i - 1]);
            while i > 0 && class(chars[i - 1]) == c {
                i -= 1;
            }
        }
        i
    }
}

fn offset_in(lines: &[String], (row, col): Pos) -> usize {
    let row = row.min(lines.len().saturating_sub(1));
    let col = col.min(char_len(&lines[row]));
    lines[..row].iter().map(|l| char_len(l) + 1).sum::<usize>() + col
}

fn pos_in(lines: &[String], mut offset: usize) -> Pos {
    for (i, l) in lines.iter().enumerate() {
        let n = char_len(l);
        if offset <= n {
            return (i, offset);
        }
        offset -= n + 1;
    }
    let last = lines.len() - 1;
    (last, char_len(&lines[last]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits() {
        let mut t = TextBuffer::default();
        t.insert_str("héllo wörld\r\nsecond");
        assert_eq!(t.lines(), ["héllo wörld", "second"]);
        assert_eq!(t.cursor(), (1, 6));
        t.backspace();
        t.line_start();
        t.backspace();
        assert_eq!(t.text(), "héllo wörldsecon");
        t.delete_word_back();
        assert_eq!(t.text(), "héllo secon");
        t.line_end();
        t.delete_word_back();
        assert_eq!(t.text(), "héllo ");
        t.delete_to_line_start();
        assert!(t.is_empty());
    }

    #[test]
    fn positions_ranges_and_selection() {
        let mut t = TextBuffer::default();
        t.set_text("ab\ncdé\n");
        assert_eq!(t.offset((1, 2)), 5);
        assert_eq!(t.position(5), (1, 2));
        assert_eq!(t.position(99), (2, 0));
        assert_eq!(t.clamp((9, 9)), (2, 0));
        assert_eq!(t.range_text((1, 3), (0, 1)), "b\ncdé");
        t.replace_range((0, 1), (1, 1), "X\r\nY");
        assert_eq!(t.text(), "aX\nYdé\n");
        assert_eq!(t.cursor(), (1, 1));
        t.select((0, 0), (0, 2));
        assert_eq!(t.selection(), Some(((0, 0), (0, 2))));
        t.insert_char('z');
        assert_eq!(t.text(), "z\nYdé\n");
        assert_eq!(t.selection(), None);
        t.select((1, 3), (1, 1));
        assert_eq!(t.selection(), Some(((1, 1), (1, 3))));
        assert!(t.delete_selection());
        assert_eq!(t.text(), "z\nY\n");
        assert!(!t.delete_selection());
    }

    #[test]
    fn motions_and_kill_to_end() {
        let mut t = TextBuffer::default();
        t.set_text("foo.bar  baz");
        t.line_start();
        t.word_forward();
        assert_eq!(t.cursor().1, 3);
        t.word_forward();
        assert_eq!(t.cursor().1, 4);
        t.word_forward();
        assert_eq!(t.cursor().1, 9);
        t.word_back();
        assert_eq!(t.cursor().1, 4);
        t.delete_to_line_end();
        assert_eq!(t.text(), "foo.");
        t.insert_str("\nnext");
        t.up();
        t.line_end();
        t.delete_to_line_end();
        assert_eq!(t.text(), "foo.next");
    }

    #[test]
    fn clear_undoable_keeps_history() {
        let mut t = TextBuffer::default();
        for c in "one\ntwo".chars() {
            t.insert_char(c);
        }
        t.clear_undoable();
        assert!(t.is_empty());
        assert!(t.undo());
        assert_eq!(t.text(), "one\ntwo");
        assert!(t.redo());
        assert!(t.is_empty());
        assert!(t.without_history().export_history().undo.is_empty());
    }

    #[test]
    fn undo_groups_typing_runs_and_redo_clears_on_edit() {
        let mut t = TextBuffer::default();
        for c in "hello".chars() {
            t.insert_char(c);
        }
        assert_eq!(t.text(), "hello");
        assert_eq!(t.cursor(), (0, 5));

        assert!(t.undo());
        assert_eq!(t.text(), "");
        assert_eq!(t.cursor(), (0, 0));
        assert!(!t.undo());

        assert!(t.redo());
        assert_eq!(t.text(), "hello");
        assert_eq!(t.cursor(), (0, 5));
        assert!(!t.redo());

        t.insert_char(' ');
        for c in "world".chars() {
            t.insert_char(c);
        }
        assert_eq!(t.text(), "hello world");
        assert!(t.undo());
        assert_eq!(t.text(), "hello ");
        assert_eq!(t.cursor(), (0, 6));

        t.insert_char('!');
        assert!(!t.redo(), "new edit clears redo stack");
        assert_eq!(t.text(), "hello !");
    }

    #[test]
    fn select_all_delete_undo_and_distinct_operations() {
        let mut t = TextBuffer::default();
        for c in "hello".chars() {
            t.insert_char(c);
        }
        t.select((0, 0), (0, 5));
        assert!(t.delete_selection());
        assert_eq!(t.text(), "");
        assert_eq!(t.selection(), None);

        assert!(t.undo());
        assert_eq!(t.text(), "hello");
        assert_eq!(t.cursor(), (0, 5));
        assert_eq!(t.selection(), None);

        assert!(t.undo());
        assert_eq!(t.text(), "");

        assert!(t.redo());
        assert_eq!(t.text(), "hello");
        assert!(t.redo());
        assert_eq!(t.text(), "");

        t.insert_str("paste one\ntwo");
        assert_eq!(t.text(), "paste one\ntwo");
        t.backspace();
        assert_eq!(t.text(), "paste one\ntw");
        t.delete_word_back();
        assert_eq!(t.text(), "paste one\n");
        t.clear();
        assert!(t.is_empty());

        assert!(t.undo());
        assert_eq!(t.text(), "paste one\n");
        assert!(t.undo());
        assert_eq!(t.text(), "paste one\ntw");
        assert!(t.undo());
        assert_eq!(t.text(), "paste one\ntwo");
        assert!(t.undo());
        assert_eq!(t.text(), "");
    }

    #[test]
    fn undo_cursor_restoration_and_history_cap() {
        let mut t = TextBuffer::default();
        for c in "abcd".chars() {
            t.insert_char(c);
        }
        t.set_cursor((0, 2));
        t.insert_char('X');
        assert_eq!(t.text(), "abXcd");
        assert_eq!(t.cursor(), (0, 3));
        assert!(t.undo());
        assert_eq!(t.text(), "abcd");
        assert_eq!(t.cursor(), (0, 2));

        t.set_text("reset");
        assert!(!t.undo(), "set_text resets history");

        for i in 0..250 {
            t.insert_char('\n');
            t.insert_char(char::from(b'a' + (i % 26) as u8));
        }
        let mut count = 0;
        while t.undo() {
            count += 1;
        }
        assert_eq!(count, MAX_HISTORY);
    }
}

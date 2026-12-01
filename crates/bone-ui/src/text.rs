use unicode_width::UnicodeWidthChar;

const TAB_WIDTH: usize = 4;

const VS16: char = '\u{FE0F}';

pub fn invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

pub fn sanitize(s: &str) -> String {
    sanitize_at(s, 0)
}

pub fn sanitize_at(s: &str, mut col: usize) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_escape(&mut chars),
            '\n' => {
                out.push('\n');
                col = 0;
            }
            '\t' => {
                let n = TAB_WIDTH - col % TAB_WIDTH;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\r' | VS16 => {}
            c if c.is_control() || invisible(c) => {}
            c => {
                out.push(c);
                col += c.width().unwrap_or(0);
            }
        }
    }
    out
}

pub fn glyph(c: char, col: usize) -> (char, usize) {
    match c {
        '\t' => (' ', TAB_WIDTH - col % TAB_WIDTH),
        VS16 => (c, 0),
        c if c.is_control() || invisible(c) => (c, 0),
        c => (c, 1),
    }
}

pub fn glyph_width(c: char, col: usize) -> usize {
    let (g, n) = glyph(c, col);
    g.width().unwrap_or(0) * n
}

pub(crate) fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
        Some(']' | 'P' | '_' | '^' | 'X') => {
            while let Some(c) = chars.next_if(|&c| c != '\n') {
                if c == '\x07' {
                    break;
                }
                if c == '\x1b' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
        }
        Some('(' | ')' | '*' | '+' | '#' | '%') => {
            chars.next();
        }
        _ => {}
    }
}

pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_escape(&mut chars),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub type Groups = Vec<(String, String)>;

pub fn wrap_groups(
    spans: &[(String, String)],
    first: &[(String, String)],
    rest: &[(String, String)],
    width: usize,
) -> Vec<(Groups, Option<String>)> {
    let styled: Vec<(char, &str)> = spans
        .iter()
        .flat_map(|(t, g)| {
            sanitize(t)
                .chars()
                .filter(|c| *c != '\n')
                .map(|c| (c, g.as_str()))
                .collect::<Vec<_>>()
        })
        .collect();
    let chars: Vec<char> = styled.iter().map(|(c, _)| *c).collect();
    let prefix_w = |p: &[(String, String)]| p.iter().map(|(t, _)| self::width(t)).sum::<usize>();
    let body = width
        .saturating_sub(prefix_w(first).max(prefix_w(rest)))
        .max(1);
    let ranges = wrap_ranges(&chars, body);
    ranges
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let join = (i > 0).then(|| chars[ranges[i - 1].end..r.start].iter().collect());
            let mut body: Groups = Vec::new();
            for &(c, g) in &styled[r.clone()] {
                match body.last_mut() {
                    Some((t, last)) if last == g => t.push(c),
                    _ => body.push((c.to_string(), g.to_owned())),
                }
            }
            let mut out: Groups = if i == 0 {
                first.to_vec()
            } else {
                rest.to_vec()
            };
            out.extend(body);
            (out, join)
        })
        .collect()
}

pub fn clip_groups(spans: &[(String, String)], width: usize) -> Groups {
    let total: usize = spans.iter().map(|(t, _)| self::width(&sanitize(t))).sum();
    if total <= width {
        return spans.to_vec();
    }
    let mut out = Vec::new();
    let mut used = 0;
    for (t, g) in spans {
        let t = sanitize(t);
        let w = self::width(&t);
        if used + w < width {
            used += w;
            out.push((t, g.clone()));
        } else {
            out.push((
                truncate(&t, (width - used).min(w.saturating_sub(1))),
                g.clone(),
            ));
            break;
        }
    }
    out
}

pub fn width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

pub fn wrap(line: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    wrap_ranges(&chars, width)
        .into_iter()
        .map(|r| chars[r].iter().collect())
        .collect()
}

pub fn wrap_ranges(chars: &[char], width: usize) -> Vec<std::ops::Range<usize>> {
    let width = width.max(1);
    let cw = |c: char| c.width().unwrap_or(0);
    let trimmed = |start: usize, mut end: usize| {
        while end > start && chars[end - 1] == ' ' {
            end -= 1;
        }
        start..end
    };
    let mut rows = Vec::new();
    let mut start = 0;
    let mut cur_w = 0;
    let mut last_space: Option<usize> = None;
    for (i, &c) in chars.iter().enumerate() {
        let w = cw(c);
        if c == ' ' && cur_w + w > width {
            rows.push(trimmed(start, i));
            start = i + 1;
            cur_w = 0;
            last_space = None;
            continue;
        }
        while cur_w + w > width && i > start {
            match last_space.take().filter(|&sp| sp >= start) {
                Some(sp) => {
                    rows.push(trimmed(start, sp));
                    start = sp + 1;
                    cur_w = chars[start..i].iter().map(|&c| cw(c)).sum();
                }
                None => {
                    rows.push(start..i);
                    start = i;
                    cur_w = 0;
                }
            }
        }
        cur_w += w;
        if c == ' ' {
            last_space = Some(i);
        }
    }
    rows.push(start..chars.len());
    rows
}

pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_escapes_and_controls() {
        assert_eq!(sanitize("\x1b[31mred\x1b[0m\r\n"), "red\n");
        assert_eq!(sanitize("\x1b]0;title\x07ok\x1b]8;;u\x1b\\x"), "okx");
        assert_eq!(sanitize("a\tb\x00\x08"), "a   b");
        assert_eq!(sanitize("  1\tx"), "  1 x");
    }

    #[test]
    fn wrap_breaks_on_spaces_and_long_words() {
        assert_eq!(wrap("hello big world", 9), vec!["hello big", "world"]);
        assert_eq!(wrap("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), vec![""]);
        assert_eq!(wrap("ab 日本語", 4), vec!["ab", "日本", "語"]);
    }

    #[test]
    fn grouped_wrap_and_clip() {
        let g = |t: &str, h: &str| (t.to_owned(), h.to_owned());
        let rows = wrap_groups(
            &[g("aa ", "A"), g("bbb cc", "B")],
            &[g("> ", "P")],
            &[g("  ", "P")],
            8,
        );
        assert_eq!(
            rows,
            vec![
                (vec![g("> ", "P"), g("aa ", "A"), g("bbb", "B")], None),
                (vec![g("  ", "P"), g("cc", "B")], Some(" ".into()))
            ]
        );
        let rows = wrap_groups(&[g("x", "P")], &[g("> ", "P")], &[], 8);
        assert_eq!(rows, vec![(vec![g("> ", "P"), g("x", "P")], None)]);
        assert_eq!(
            clip_groups(&[g("abc", "A"), g("def", "B")], 4),
            vec![g("abc", "A"), g("…", "B")]
        );
        assert_eq!(clean("a\x1b[31mb\tc\x07"), "ab\tc");
    }

    #[test]
    fn wrapped_rows_and_joins_give_back_the_text() {
        let g = |t: &str| (t.to_owned(), "A".to_owned());
        for text in ["ab   cd", "a  b c   dddddd  e", "x    "] {
            let mut back = String::new();
            for (row, join) in wrap_groups(&[g(text)], &[g("> ")], &[g("  ")], 5) {
                back += join.as_deref().unwrap_or("");
                back.extend(row.into_iter().skip(1).map(|(t, _)| t));
            }
            assert_eq!(back.trim_end(), text.trim_end(), "{text:?}");
        }
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
    }
}

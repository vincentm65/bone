use std::io::{self, BufWriter, Stdout};

use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement,
};
use crossterm::{execute, queue};
use ratatui::Terminal;
use ratatui::backend::{ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::Color;

type Backend = Anchored<CrosstermBackend<BufWriter<Stdout>>>;

pub struct Anchored<B> {
    inner: B,
    sync: bool,
    began: bool,
    visible: Option<bool>,
    want_visible: Option<bool>,
    at: Option<Position>,
}

impl<B: ratatui::backend::Backend + io::Write> Anchored<B> {
    fn new(inner: B, sync: bool) -> Self {
        Self {
            inner,
            sync,
            began: false,
            visible: None,
            want_visible: None,
            at: None,
        }
    }

    fn begin(&mut self) -> io::Result<()> {
        if self.sync && !self.began {
            queue!(self.inner, BeginSynchronizedUpdate)?;
            self.began = true;
        }
        if self.visible != Some(false) {
            self.inner.hide_cursor()?;
            self.visible = Some(false);
        }
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        if self.began {
            self.began = false;
            execute!(self.inner, EndSynchronizedUpdate)?;
        }
        Ok(())
    }
}

fn plain(symbol: &str) -> bool {
    let mut chars = symbol.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return false;
    };
    matches!(c,
        ' '..='~' | '\u{A0}'..='\u{AC}' | '\u{AE}'..='\u{24F}'
        | '\u{2010}'..='\u{2027}' | '\u{2500}'..='\u{259F}' | '\u{2800}'..='\u{28FF}')
}

impl<B: ratatui::backend::Backend + io::Write> ratatui::backend::Backend for Anchored<B> {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let mut content = content.peekable();
        if content.peek().is_none() {
            return Ok(());
        }
        self.begin()?;
        self.at = None;
        let mut run = Vec::new();
        for cell in content {
            let plain = plain(cell.2.symbol());
            run.push(cell);
            if !plain {
                self.inner.draw(run.drain(..))?;
            }
        }
        self.inner.draw(run.into_iter())
    }
    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.at = None;
        self.inner.append_lines(n)
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.want_visible = Some(false);
        Ok(())
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.want_visible = Some(true);
        Ok(())
    }
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position()
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        if self.at == Some(position) {
            return Ok(());
        }
        self.at = Some(position);
        self.inner.set_cursor_position(position)
    }
    fn clear(&mut self) -> io::Result<()> {
        self.begin()?;
        self.at = None;
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.begin()?;
        self.at = None;
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> io::Result<Size> {
        self.inner.size()
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size()
    }
    fn flush(&mut self) -> io::Result<()> {
        if let Some(want) = self.want_visible.take()
            && self.visible != Some(want)
        {
            if want {
                self.inner.show_cursor()?;
            } else {
                self.inner.hide_cursor()?;
            }
            self.visible = Some(want);
        }
        ratatui::backend::Backend::flush(&mut self.inner)
    }
}

impl<B: io::Write> io::Write for Anchored<B> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub struct Guard {
    terminal: Terminal<Backend>,
    enhanced: bool,
    truecolor: bool,
}

impl std::ops::Deref for Guard {
    type Target = Terminal<Backend>;
    fn deref(&self) -> &Self::Target {
        &self.terminal
    }
}

impl std::ops::DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.terminal
    }
}

fn xterm256(r: u8, g: u8, b: u8) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let nearest = |v: u8| (0..6).min_by_key(|&i| LEVELS[i].abs_diff(v)).unwrap_or(0);
    let (ri, gi, bi) = (nearest(r), nearest(g), nearest(b));
    let cube = [LEVELS[ri], LEVELS[gi], LEVELS[bi]];
    let mean = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let step = ((mean.saturating_sub(8) + 5) / 10).min(23);
    let grey = 8 + 10 * step as u8;
    let dist = |c: [u8; 3]| -> i32 {
        [r, g, b]
            .into_iter()
            .zip(c)
            .map(|(a, b)| (i32::from(a) - i32::from(b)).pow(2))
            .sum()
    };
    if dist([grey; 3]) < dist(cube) {
        232 + step as u8
    } else {
        16 + 36 * ri as u8 + 6 * gi as u8 + bi as u8
    }
}

pub fn enter() -> io::Result<Guard> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore(true);
        hook(info);
    }));
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, EnableBracketedPaste)?;
    let enhanced = supports_keyboard_enhancement().unwrap_or(false);
    if enhanced {
        execute!(
            out,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
    }
    let out = BufWriter::with_capacity(256 * 1024, out);
    let sync = std::env::var_os("TMUX").is_none();
    let mut terminal = Terminal::new(Anchored::new(CrosstermBackend::new(out), sync))?;
    terminal.clear()?;
    terminal.backend_mut().end()?;
    let truecolor = matches!(
        std::env::var("COLORTERM").as_deref(),
        Ok("truecolor" | "24bit")
    ) || std::env::var("TERM_PROGRAM").as_deref() != Ok("Apple_Terminal");
    Ok(Guard {
        terminal,
        enhanced,
        truecolor,
    })
}

impl Guard {
    pub fn draw_frame(&mut self, render: impl FnOnce(&mut ratatui::Frame)) -> io::Result<()> {
        self.terminal.draw(|f| {
            render(f);
            widen(f.buffer_mut());
            if !self.truecolor {
                for cell in &mut f.buffer_mut().content {
                    for color in [&mut cell.fg, &mut cell.bg] {
                        if let Color::Rgb(r, g, b) = *color {
                            *color = Color::Indexed(xterm256(r, g, b));
                        }
                    }
                }
            }
        })?;
        crate::stats::mark("draw");
        self.terminal.backend_mut().end()
    }
}

fn wide_now(c: char) -> bool {
    matches!(c,
        '\u{261D}' | '\u{2630}'..='\u{2637}' | '\u{268A}'..='\u{268F}' | '\u{26F9}'
        | '\u{270C}'..='\u{270D}' | '\u{31E4}'..='\u{31E5}' | '\u{3248}'..='\u{324F}'
        | '\u{1F3CB}'..='\u{1F3CC}' | '\u{1F574}'..='\u{1F575}' | '\u{1F590}' | '\u{1F6D8}'
        | '\u{1FA89}'..='\u{1FA8F}' | '\u{1FABE}' | '\u{1FAC6}'..='\u{1FACD}'
        | '\u{1FADC}'..='\u{1FADF}' | '\u{1FAE9}'..='\u{1FAEF}')
}

fn widen(buf: &mut ratatui::buffer::Buffer) {
    let area = buf.area;
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            let mut chars = buf[(x, y)].symbol().chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                x += 1;
                continue;
            };
            if wide_now(c) {
                let room = x + 1 < area.right() && buf[(x + 1, y)].symbol() == " ";
                if room {
                    buf[(x + 1, y)].set_skip(true);
                    x += 1;
                } else {
                    buf[(x, y)].set_char('□');
                }
            }
            x += 1;
        }
    }
}

pub fn set_mouse(on: bool) -> io::Result<()> {
    let seq = if on {
        "\x1b[?1000h\x1b[?1002h\x1b[?1006h"
    } else {
        "\x1b[?1006l\x1b[?1002l\x1b[?1000l"
    };
    execute!(io::stdout(), crossterm::style::Print(seq))
}

fn restore(enhanced: bool) {
    let mut out = io::stdout();
    if enhanced {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(
        out,
        crossterm::style::Print("\x1b[?1006l\x1b[?1002l\x1b[?1000l"),
        DisableBracketedPaste,
        crossterm::cursor::SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    );
    let _ = disable_raw_mode();
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore(self.enhanced);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_maps_to_the_nearest_xterm256_index() {
        let cases: [((u8, u8, u8), u8); 9] = [
            ((0, 0, 0), 16),
            ((8, 8, 8), 232),
            ((128, 128, 128), 244),
            ((122, 162, 247), 111),
            ((255, 0, 0), 196),
            ((0, 255, 0), 46),
            ((0, 0, 255), 21),
            ((255, 255, 255), 231),
            ((238, 238, 238), 255),
        ];
        for ((r, g, b), want) in cases {
            assert_eq!(xterm256(r, g, b), want, "#{r:02x}{g:02x}{b:02x}");
        }
    }
}

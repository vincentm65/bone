use std::io;
use std::time::{Duration, Instant};

use bone_proto::Connection;
use bone_proto::client::EventStream;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

use crate::RunOptions;
use crate::app::{App, AppEvent};
use crate::keys;

pub struct Headless {
    app: App,
    rx: mpsc::UnboundedReceiver<AppEvent>,
    events: EventStream,
    terminal: Terminal<TestBackend>,
}

impl Headless {
    pub async fn start(
        conn: Connection,
        opts: RunOptions,
        width: u16,
        height: u16,
    ) -> io::Result<Self> {
        let (mut app, events, rx, resume) = crate::connect(conn, "bone-headless", opts).await?;
        if let Some(id) = resume {
            app.resume(id);
        }
        let terminal = Terminal::new(TestBackend::new(width, height))?;
        Ok(Headless {
            app,
            rx,
            events,
            terminal,
        })
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let key = if c == '\n' {
                keys::parse("enter").unwrap()
            } else {
                keys::Key::char(c)
            };
            self.app.handle_key(key);
        }
    }

    pub fn press(&mut self, names: &str) -> Result<(), String> {
        for name in names.split_whitespace() {
            self.app.handle_key(keys::parse(name)?);
        }
        Ok(())
    }

    pub fn run_lua(&mut self, name: &str, code: &str) -> Result<(), String> {
        self.app
            .with_api(|lua| lua.load(code).set_name(name).exec())
            .map_err(|e| e.to_string())
    }

    pub fn eval(&mut self, expr: &str) -> Result<String, String> {
        self.app
            .with_api(|lua| {
                lua.load(format!("return tostring({expr})"))
                    .eval::<String>()
            })
            .map_err(|e| e.to_string())
    }

    pub fn click(&mut self, x: u16, y: u16) {
        self.app.mouse("down", "left", (x, y));
        self.app.mouse("up", "left", (x, y));
    }

    pub fn paste(&mut self, text: &str) {
        self.app.paste(text);
    }

    pub fn images(&self) -> &[bone_proto::types::ImageAttachment] {
        self.app.prompt_images()
    }

    pub fn prompt_text(&self) -> String {
        self.app.prompt_text()
    }

    pub fn attach_file(&mut self, path: std::path::PathBuf) {
        self.app.attach_file(path);
    }

    pub fn open_session(&mut self, id: String) {
        self.app.open_session(id, true);
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.app.resize(width, height);
    }

    pub async fn settle(&mut self, quiet: Duration) {
        loop {
            let timeout_at = self.app.key_sequence_deadline();
            tokio::select! {
                Some(ev) = self.rx.recv() => crate::stats::event(|| self.app.apply(ev)),
                Some(ev) = self.events.recv() => crate::stats::event(|| self.app.handle_server(ev)),
                _ = tokio::time::sleep_until(timeout_at.unwrap_or_else(Instant::now).into()), if timeout_at.is_some() => {
                    self.app.expire_key_sequence();
                }
                _ = tokio::time::sleep(quiet) => return,
            }
        }
    }

    pub async fn wait_for(
        &mut self,
        timeout: Duration,
        pred: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let screen = self.screen();
            if pred(&screen) {
                return Ok(screen);
            }
            if Instant::now() >= deadline {
                return Err(screen);
            }
            self.settle(Duration::from_millis(20)).await;
        }
    }

    pub fn screen(&mut self) -> String {
        let app = &mut self.app;
        crate::stats::begin();
        self.terminal
            .draw(|f| crate::render::draw(f, app))
            .expect("in-memory draw");
        crate::stats::finish();
        let buf = self.terminal.backend().buffer();
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn context(&self) -> String {
        self.app.context().name().to_owned()
    }

    pub fn quit(&self) -> Option<Option<String>> {
        self.app.quit.clone()
    }
}

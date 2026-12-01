use std::time::Duration;

use bone_gui::{Headless, Key, Modifiers};

use crate::{Bone, WAIT};

pub struct Gui {
    ui: Headless,
}

impl Gui {
    pub(crate) async fn start(bone: &Bone, width: f32, height: f32) -> Gui {
        let opts = bone.gui_options(None);
        let ui = Headless::start(bone.server.connect_in_process(), opts, width, height)
            .await
            .unwrap();
        Gui::adopt(ui)
    }

    pub fn adopt(mut ui: Headless) -> Gui {
        ui.frame();
        let errors = ui.gui.lua_errors();
        assert!(errors.is_empty(), "the GUI's Lua failed: {errors:?}");
        Gui { ui }
    }

    pub fn inner(&mut self) -> &mut Headless {
        &mut self.ui
    }

    pub fn state(&self) -> &bone_gui::Gui {
        &self.ui.gui
    }

    pub fn send(&mut self, text: &str) {
        self.ui.send(text);
    }

    pub fn type_text(&mut self, text: &str) {
        self.ui.text(text);
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.ui.key(key, modifiers);
    }

    pub fn paste(&mut self, text: &str) {
        self.ui.paste(text);
    }

    pub fn lua(&mut self, code: &str) {
        self.ui
            .gui
            .run_lua("=test", code)
            .unwrap_or_else(|e| panic!("lua failed: {e}\n{code}"));
    }

    pub fn eval(&mut self, expr: &str) -> String {
        self.ui
            .gui
            .eval(expr)
            .unwrap_or_else(|e| panic!("eval {expr:?} failed: {e}"))
    }

    pub fn screen(&mut self) -> String {
        self.ui.frame();
        let mut texts: Vec<_> = self.ui.painted.iter().collect();
        texts.sort_by(|a, b| {
            (a.1.min.y, a.1.min.x)
                .partial_cmp(&(b.1.min.y, b.1.min.x))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        texts
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn transcript(&self) -> String {
        self.ui.gui.transcript()
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.ui.resize(width, height);
    }

    pub async fn settle(&mut self) {
        self.ui.settle(Duration::from_millis(20)).await;
    }

    pub async fn wait_until(&mut self, what: &str, pred: impl Fn(&str) -> bool) -> String {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let screen = self.screen();
            if pred(&screen) {
                return screen;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("timed out waiting for {what}; the screen was:\n{screen}");
            }
            self.settle().await;
        }
    }

    pub async fn wait_state(&mut self, what: &str, pred: impl Fn(&bone_gui::Gui) -> bool) {
        if let Err(transcript) = self.ui.wait_for(WAIT, pred).await {
            panic!("timed out waiting for {what}; the transcript was:\n{transcript}");
        }
    }

    pub async fn wait_text(&mut self, text: &str) -> String {
        self.wait_until(&format!("{text:?} on screen"), |s| s.contains(text))
            .await
    }

    pub async fn wait_gone(&mut self, text: &str) -> String {
        self.wait_until(&format!("{text:?} to leave the screen"), |s| {
            !s.contains(text)
        })
        .await
    }

    pub async fn wait_lua(&mut self, expr: &str) {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            match self.ui.gui.eval(expr) {
                Ok(v) if v == "true" => return,
                Ok(_) => {}
                Err(e) => panic!("eval {expr:?} failed: {e}"),
            }
            if tokio::time::Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {expr}; the screen was:\n{}",
                    self.screen()
                );
            }
            self.settle().await;
        }
    }

    pub fn find_text(&mut self, text: &str) -> Option<(f32, f32)> {
        self.ui.frame();
        self.ui
            .painted
            .iter()
            .find(|(t, _)| t.contains(text))
            .map(|(_, r)| (r.center().x, r.center().y))
    }

    pub fn click_text(&mut self, text: &str) {
        let Some((x, y)) = self.find_text(text) else {
            let screen = self.screen();
            panic!("{text:?} is not on screen:\n{screen}");
        };
        self.ui.click_at(x, y);
    }

    pub fn click_at(&mut self, x: f32, y: f32) {
        self.ui.click_at(x, y);
    }
}

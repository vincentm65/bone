use std::time::Duration;

use bone_tui::{Headless, RunOptions};

use crate::{Bone, WAIT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Area {
    pub fn center(&self) -> (u16, u16) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

pub struct Tui {
    ui: Headless,
}

const GEOMETRY: &str = "(function()
  local out = {}
  local seen = {}
  for _, l in ipairs(bone.ui.geometry().leaves) do
    seen[l.name] = true
    out[#out + 1] = table.concat({ l.name, l.x, l.y, l.width, l.height }, ' ')
  end
  for _, p in ipairs(bone.ui.panel.list()) do
    local name = 'panel:' .. p.id
    if p.visible and not seen[name] and (p.width or 0) > 0 and (p.height or 0) > 0 then
      out[#out + 1] = table.concat({ name, p.col, p.row, p.width, p.height }, ' ')
    end
  end
  return table.concat(out, '\\n')
end)()";

impl Tui {
    pub(crate) async fn start(
        bone: &Bone,
        resume: Option<Option<String>>,
        width: u16,
        height: u16,
    ) -> Tui {
        let opts = RunOptions {
            clipboard_executable: None,
            cwd: bone.work_dir().to_string_lossy().into_owned(),
            config_dir: Some(bone.config_dir().to_owned()),
            resume,
            reload_core: true,
            reconnect: None,
        };
        let ui = Headless::start(bone.server.connect_in_process(), opts, width, height)
            .await
            .unwrap();
        Tui { ui }
    }

    pub fn wrap(ui: Headless) -> Tui {
        Tui { ui }
    }

    pub fn inner(&mut self) -> &mut Headless {
        &mut self.ui
    }

    pub fn prompt_text(&self) -> String {
        self.ui.prompt_text()
    }

    pub fn image_count(&self) -> usize {
        self.ui.images().len()
    }

    pub async fn attach(&mut self, path: impl Into<std::path::PathBuf>) {
        let count = self.image_count() + 1;
        self.ui.attach_file(path.into());
        self.wait_images(count).await;
    }

    pub async fn wait_images(&mut self, count: usize) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.image_count() != count {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {count} attached images; the screen was:\n{}",
                self.ui.screen()
            );
            self.settle().await;
        }
    }

    pub fn send(&mut self, text: &str) {
        self.ui.type_text(text);
        self.press("enter");
    }

    pub fn type_text(&mut self, text: &str) {
        self.ui.type_text(text);
    }

    pub fn press(&mut self, keys: &str) {
        self.ui
            .press(keys)
            .unwrap_or_else(|e| panic!("press {keys:?}: {e}"));
    }

    pub fn paste(&mut self, text: &str) {
        self.ui.paste(text);
    }

    pub fn lua(&mut self, code: &str) {
        self.ui
            .run_lua("=test", code)
            .unwrap_or_else(|e| panic!("lua failed: {e}\n{code}"));
    }

    pub fn eval(&mut self, expr: &str) -> String {
        self.ui
            .eval(expr)
            .unwrap_or_else(|e| panic!("eval {expr:?} failed: {e}"))
    }

    pub fn screen(&mut self) -> String {
        self.ui.screen()
    }

    pub fn context(&self) -> String {
        self.ui.context()
    }

    pub fn title(&mut self) -> Option<String> {
        self.ui.title()
    }

    pub fn cursor(&mut self) -> Option<(u16, u16)> {
        self.ui.cursor()
    }

    pub fn clipboard(&mut self) -> Option<String> {
        self.ui.screen();
        self.ui.take_clipboard()
    }

    pub fn quit(&self) -> Option<Option<String>> {
        self.ui.quit()
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.ui.resize(width, height);
    }

    pub async fn settle(&mut self) {
        self.settle_for(Duration::from_millis(20)).await;
    }

    pub async fn settle_for(&mut self, quiet: Duration) {
        self.ui.settle(quiet).await;
    }

    pub async fn wait_until(&mut self, what: &str, pred: impl Fn(&str) -> bool) -> String {
        match self.ui.wait_for(WAIT, pred).await {
            Ok(screen) => screen,
            Err(screen) => panic!("timed out waiting for {what}; the screen was:\n{screen}"),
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
            match self.ui.eval(expr) {
                Ok(v) if v == "true" => return,
                Ok(_) => {}
                Err(e) => panic!("eval {expr:?} failed: {e}"),
            }
            if tokio::time::Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {expr}; the screen was:\n{}",
                    self.ui.screen()
                );
            }
            self.settle().await;
        }
    }

    pub fn areas(&mut self) -> Vec<(String, Area)> {
        self.ui.screen();
        let listed = self.eval(GEOMETRY);
        listed
            .lines()
            .filter_map(|line| {
                let mut parts = line.split(' ');
                let name = parts.next()?.to_owned();
                let mut n = || parts.next()?.parse::<u16>().ok();
                let area = Area {
                    x: n()?,
                    y: n()?,
                    width: n()?,
                    height: n()?,
                };
                Some((name, area))
            })
            .collect()
    }

    pub fn area(&mut self, name: &str) -> Option<Area> {
        self.areas()
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, a)| a)
    }

    pub fn click(&mut self, target: &str) {
        let areas = self.areas();
        let Some((_, area)) = areas.iter().find(|(n, _)| n == target) else {
            let names: Vec<_> = areas.iter().map(|(n, _)| n.as_str()).collect();
            panic!("no area {target:?} on screen; there are {names:?}");
        };
        let (x, y) = area.center();
        self.ui.click(x, y);
    }

    pub fn find_text(&mut self, text: &str) -> Option<(u16, u16)> {
        self.ui.screen().lines().enumerate().find_map(|(y, line)| {
            let at = line.find(text)?;
            Some((line[..at].chars().count() as u16, y as u16))
        })
    }

    pub fn click_text(&mut self, text: &str) {
        let Some((x, y)) = self.find_text(text) else {
            panic!("{text:?} is not on screen:\n{}", self.ui.screen());
        };
        self.ui.click(x, y);
    }

    pub fn click_at(&mut self, x: u16, y: u16) {
        self.ui.click(x, y);
    }

    pub fn drag(&mut self, from: (u16, u16), to: (u16, u16)) {
        self.ui.drag(from, to);
    }

    pub fn wheel(&mut self, (x, y): (u16, u16), up: bool) {
        self.ui.wheel(x, y, up);
    }

    pub fn colors(&mut self, x: u16, y: u16) -> (String, String) {
        self.ui.colors(x, y)
    }

    pub fn modifiers(&mut self, x: u16, y: u16) -> String {
        self.ui.modifiers(x, y)
    }

    pub fn cells(&mut self) -> Vec<Vec<(String, String)>> {
        self.ui.cells()
    }

    pub fn reload(&mut self) -> bool {
        self.ui.reload()
    }

    pub fn shutdown(&mut self) {
        self.ui.shutdown();
    }

    pub fn eval_err(&mut self, expr: &str) -> String {
        match self.ui.eval(expr) {
            Ok(v) => panic!("eval {expr:?} should fail but gave {v:?}"),
            Err(e) => e,
        }
    }

    pub async fn wait_requests(&mut self, bone: &Bone, count: usize) -> Vec<serde_json::Value> {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let requests = bone.model.requests();
            if requests.len() >= count {
                return requests;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {count} model requests, got {}; the screen was:\n{}",
                requests.len(),
                self.ui.screen()
            );
            self.settle().await;
        }
    }
}

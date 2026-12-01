mod model;
mod tui;

#[cfg(feature = "gui")]
mod gui;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bone_core::{Core, scripting};
use bone_server::Server;

pub use model::{Gate, Model, Reply};
pub use serde_json::{Value, json};
pub use tui::{Area, Tui};

#[cfg(feature = "gui")]
pub use gui::Gui;

pub const WAIT: Duration = Duration::from_secs(10);

pub struct Bone {
    pub model: Model,
    pub server: Server,
    config: tempfile::TempDir,
    work: tempfile::TempDir,
    env: Vec<(String, String)>,
}

fn load_server(config: &Path, env: &[(String, String)]) -> Server {
    let lookup = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    let loaded = scripting::load_with(config, &lookup)
        .unwrap_or_else(|e| panic!("core config did not load: {e}"));
    Server::new(Arc::new(Core::from_loaded(loaded)))
}

#[derive(Default)]
pub struct Setup {
    replies: Vec<Reply>,
    no_provider: bool,
    core_lua: Vec<String>,
    config_files: Vec<(String, String)>,
    work_files: Vec<(String, String)>,
    env: Vec<(String, String)>,
}

impl Setup {
    pub fn reply(mut self, reply: Reply) -> Self {
        self.replies.push(reply);
        self
    }

    pub fn replies(mut self, replies: impl IntoIterator<Item = Reply>) -> Self {
        self.replies.extend(replies);
        self
    }

    pub fn no_provider(mut self) -> Self {
        self.no_provider = true;
        self
    }

    pub fn core_lua(mut self, code: &str) -> Self {
        self.core_lua.push(code.into());
        self
    }

    pub fn tui_lua(self, code: &str) -> Self {
        self.config_file("tui.lua", code)
    }

    pub fn config_file(mut self, name: &str, content: &str) -> Self {
        self.config_files.push((name.into(), content.into()));
        self
    }

    pub fn work_file(mut self, name: &str, content: &str) -> Self {
        self.work_files.push((name.into(), content.into()));
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub async fn start(self) -> Bone {
        let model = Model::start(self.replies).await;
        let config = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let mut core = String::new();
        if !self.no_provider {
            core.push_str(&format!(
                "bone.config.providers.fake = {{ base_url = \"{}\", model = \"fake\" }}\n",
                model.url()
            ));
        }
        for code in &self.core_lua {
            core.push_str(code);
            core.push('\n');
        }
        std::fs::write(config.path().join("core.lua"), core).unwrap();
        for (name, content) in &self.config_files {
            write(&config.path().join(name), content);
        }
        for (name, content) in &self.work_files {
            write(&work.path().join(name), content);
        }
        let server = load_server(config.path(), &self.env);
        Bone {
            model,
            server,
            config,
            work,
            env: self.env,
        }
    }
}

fn write(path: &Path, content: &str) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

impl Bone {
    pub fn setup() -> Setup {
        Setup::default()
    }

    pub async fn start() -> Bone {
        Setup::default().start().await
    }

    pub fn restart(&mut self) {
        self.server = load_server(self.config.path(), &self.env);
    }

    #[cfg(unix)]
    pub async fn listen(&self, sock: &Path) -> tokio::task::JoinHandle<std::io::Result<()>> {
        let listener = bone_server::Listener::bind(sock).await.unwrap();
        let server = self.server.clone();
        tokio::spawn(async move { listener.run(&server).await })
    }

    #[cfg(feature = "gui")]
    pub fn gui_options(&self, reconnect: Option<PathBuf>) -> bone_gui::GuiOptions {
        bone_gui::GuiOptions {
            cwd: self.work_dir().to_string_lossy().into_owned(),
            reconnect,
            config_dir: Some(self.config_dir().to_owned()),
        }
    }

    pub fn config_dir(&self) -> &Path {
        self.config.path()
    }

    pub fn work_dir(&self) -> &Path {
        self.work.path()
    }

    pub fn config_path(&self, name: &str) -> PathBuf {
        self.config.path().join(name)
    }

    pub fn work_path(&self, name: &str) -> PathBuf {
        self.work.path().join(name)
    }

    pub fn read_config(&self, name: &str) -> String {
        std::fs::read_to_string(self.config_path(name)).unwrap_or_default()
    }

    pub fn write_config(&self, name: &str, content: &str) {
        write(&self.config_path(name), content);
    }

    pub async fn tui(&self) -> Tui {
        Tui::start(self, None, 80, 24).await
    }

    pub async fn tui_sized(&self, width: u16, height: u16) -> Tui {
        Tui::start(self, None, width, height).await
    }

    pub async fn tui_resuming(&self, session: Option<String>) -> Tui {
        Tui::start(self, Some(session), 80, 24).await
    }

    #[cfg(feature = "gui")]
    pub async fn gui(&self) -> Gui {
        Gui::start(self, 1000.0, 700.0).await
    }

    #[cfg(feature = "gui")]
    pub async fn gui_sized(&self, width: f32, height: f32) -> Gui {
        Gui::start(self, width, height).await
    }
}

pub async fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !check() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

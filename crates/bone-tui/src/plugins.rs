use std::path::Path;

use bone_ui::lua::plugins as shared;

use crate::app::App;

pub use bone_ui::lua::Owned;
pub use shared::Plugin;

impl App {
    pub fn register_plugin(&mut self, name: &str, dir: &Path) {
        shared::register_plugin(self, name, dir);
    }

    pub fn load_plugin(&mut self, name: &str, dir: &Path) {
        shared::load_plugin(self, name, dir);
    }

    pub fn run_shutdown(&mut self, owner: Option<&str>) {
        shared::run_shutdown(self, owner);
    }

    pub fn save_plugin_states(&mut self, owner: Option<&str>) {
        shared::save_plugin_states(self, owner);
    }

    pub fn shutdown(&mut self) {
        self.run_shutdown(None);
    }
}

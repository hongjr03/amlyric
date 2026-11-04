use serde::{Deserialize, Serialize};

use crate::store;

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    pub pos: Option<(f32, f32)>,
    pub size: (f32, f32),
    pub locked: bool,
    pub show_next: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pos: None,
            size: (1080.0, 200.0),
            locked: true,
            show_next: true,
        }
    }
}

pub fn load() -> Config {
    std::fs::read_to_string(store::data_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(c: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = std::fs::write(store::data_dir().join("config.json"), s);
    }
}

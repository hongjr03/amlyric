use crate::store;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub pos: Option<(f32, f32)>,
    pub width: f32,
    pub height: f32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            pos: None,
            width: 680.0,
            height: 220.0,
        }
    }
}
pub fn load() -> Config {
    let mut config: Config = std::fs::read_to_string(store::data_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if !config.width.is_finite() {
        config.width = 680.0;
    }
    config.width = config.width.clamp(420.0, 1600.0);
    if !config.height.is_finite() {
        config.height = 220.0;
    }
    config.height = config.height.clamp(112.0, 1000.0);
    config.pos = config.pos.filter(|(x, y)| x.is_finite() && y.is_finite());
    config
}
pub fn save(config: &Config) {
    if let Ok(json) = serde_json::to_string_pretty(config) {
        let _ = std::fs::write(store::data_dir().join("config.json"), json);
    }
}

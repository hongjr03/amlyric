use crate::paths;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// Physical desktop coordinates of the reference 64px cover's top-left.
    pub anchor: Option<(i32, i32)>,
    pub bubble_width: f32,
    /// One-time migration of the former fixed window's logical origin.
    #[serde(skip_serializing)]
    pub pos: Option<(f32, f32)>,
    #[serde(rename = "height", skip_serializing)]
    legacy_height: Option<f32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            anchor: None,
            bubble_width: 400.0,
            pos: None,
            legacy_height: None,
        }
    }
}

impl Config {
    pub fn reference_anchor(&self, scale: f32) -> Option<[i32; 2]> {
        self.anchor.map(|(x, y)| [x, y]).or_else(|| {
            self.pos.map(|(x, y)| {
                let height = self
                    .legacy_height
                    .filter(|h| h.is_finite())
                    .unwrap_or(220.0)
                    .clamp(112.0, 1000.0);
                [
                    ((x + 20.0) * scale).round() as i32,
                    ((y + height * 0.5 - 36.0) * scale).round() as i32,
                ]
            })
        })
    }
}

pub fn load() -> Config {
    let mut config: Config = std::fs::read_to_string(paths::data_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if !config.bubble_width.is_finite() {
        config.bubble_width = 400.0;
    }
    config.bubble_width = config.bubble_width.clamp(240.0, 600.0);
    config.pos = config.pos.filter(|(x, y)| x.is_finite() && y.is_finite());
    config
}

pub fn save(config: &Config) {
    if let Ok(json) = serde_json::to_string_pretty(config) {
        let _ = std::fs::write(paths::data_dir().join("config.json"), json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_origin_migrates_to_cover_edge_and_baseline_once() {
        let cfg: Config =
            serde_json::from_str(r#"{"pos":[93.5,1209.0],"width":420,"height":112}"#).unwrap();
        assert_eq!(cfg.reference_anchor(2.0), Some([227, 2458]));
        let mut cfg = cfg;
        cfg.anchor = Some((227, 2458));
        assert_eq!(cfg.reference_anchor(1.5), Some([227, 2458]));
        let saved = serde_json::to_string(&cfg).unwrap();
        assert!(!saved.contains("height"));
        assert!(!saved.contains("pos"));
    }
}

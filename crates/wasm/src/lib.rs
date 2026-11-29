//! WebAssembly bindings over platform-neutral `amlyric-core` engines.
use amlyric_core::{
    aurora,
    cover::Cover,
    tones::{VoiceTones, cover_palette},
};
use serde::Serialize;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[derive(Serialize)]
struct VoiceTonesOutput {
    monochrome: bool,
    map: BTreeMap<String, [f32; 3]>,
}

fn cover_from_rgba(rgba: &[u8], width: u32, height: u32) -> Option<Cover> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (width > 0 && height > 0 && rgba.len() == expected).then(|| Cover::new(width, height, rgba))
}

fn unpremultiply_rgba(premul: &mut [u8]) {
    for px in premul.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            for channel in &mut px[..3] {
                *channel = (((*channel as u32 * 255 + a / 2) / a).min(255)) as u8;
            }
        }
    }
}

pub fn render_cover_glow_straight_rgba(
    blur_rgba: &[u8],
    side: usize,
    has_cover: bool,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    let mut bytes = aurora::render_cover_glow_at(blur_rgba, side, has_cover, beat, energy);
    unpremultiply_rgba(&mut bytes);
    bytes
}

pub fn extract_palette_json_inner(rgba: &[u8], width: u32, height: u32) -> String {
    let cover =
        cover_from_rgba(rgba, width, height).unwrap_or_else(|| Cover::filled(1, 1, [64, 72, 92]));
    serde_json::to_string(&cover_palette(&cover)).unwrap_or_default()
}

pub fn parse_ttml_json_inner(xml: &str) -> Result<String, String> {
    let lyrics = amlyric_core::parse(xml).ok_or_else(|| "invalid ttml".to_string())?;
    serde_json::to_string(&lyrics).map_err(|err| err.to_string())
}

pub fn voice_tones_json_inner(rgba: &[u8], width: u32, height: u32, ttml_xml: &str) -> String {
    let Some(lyrics) = amlyric_core::parse(ttml_xml) else {
        return serde_json::to_string(&VoiceTonesOutput {
            monochrome: false,
            map: BTreeMap::new(),
        })
        .unwrap_or_default();
    };
    let cover = cover_from_rgba(rgba, width, height);
    let tones = VoiceTones::build(cover.as_ref(), &lyrics);
    let mut map = BTreeMap::new();
    for agent in &lyrics.agents {
        if let Some((rgb, _)) = tones.tone(std::slice::from_ref(agent)) {
            map.insert(agent.clone(), rgb);
        }
    }
    for line in &lyrics.lines {
        for agent in &line.agents {
            if !map.contains_key(agent)
                && let Some((rgb, _)) = tones.tone(std::slice::from_ref(agent))
            {
                map.insert(agent.clone(), rgb);
            }
        }
    }
    serde_json::to_string(&VoiceTonesOutput {
        monochrome: tones.monochrome,
        map,
    })
    .unwrap_or_default()
}

#[wasm_bindgen]
pub fn blur_cover(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    aurora::blur_cover(rgba, width, height)
}

#[wasm_bindgen]
pub fn neutral_blur() -> Vec<u8> {
    aurora::neutral_blur()
}

#[wasm_bindgen]
pub fn render_aurora_field(
    blur_rgba: &[u8],
    columns: usize,
    rows: usize,
    flow: f32,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    aurora::render_field_at(blur_rgba, columns, rows, flow, beat, energy)
}

#[wasm_bindgen]
pub fn render_cover_glow_straight(
    blur_rgba: &[u8],
    side: usize,
    has_cover: bool,
    beat: f32,
    energy: f32,
) -> Vec<u8> {
    render_cover_glow_straight_rgba(blur_rgba, side, has_cover, beat, energy)
}

#[wasm_bindgen]
pub fn extract_palette_json(rgba: &[u8], width: u32, height: u32) -> String {
    extract_palette_json_inner(rgba, width, height)
}

#[wasm_bindgen]
pub fn parse_ttml_json(xml: &str) -> Result<String, JsValue> {
    parse_ttml_json_inner(xml).map_err(|err| JsValue::from_str(&err))
}

#[wasm_bindgen]
pub fn voice_tones_json(rgba: &[u8], width: u32, height: u32, ttml_xml: &str) -> String {
    voice_tones_json_inner(rgba, width, height, ttml_xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpremultiply_restores_straight_rgb() {
        let mut px = [51, 102, 0, 128];
        unpremultiply_rgba(&mut px);
        assert!(px[1] > 195 && px[0] < px[1]);
        let blur = aurora::neutral_blur();
        let glow = render_cover_glow_straight_rgba(&blur, 32, true, 0.2, 0.3);
        assert_eq!(glow.len(), 32 * 32 * 4);
    }

    #[test]
    fn palette_ttml_and_voice_tones_serialize_cleanly() {
        let rgba = [220, 60, 80, 255].repeat(4);
        let pal: serde_json::Value =
            serde_json::from_str(&extract_palette_json_inner(&rgba, 2, 2)).unwrap();
        assert_eq!(pal["monochrome"], false);
        assert_eq!(pal["tones"].as_array().unwrap().len(), 8);

        let bad: serde_json::Value =
            serde_json::from_str(&extract_palette_json_inner(&[1, 2], 4, 4)).unwrap();
        assert_eq!(bad["tones"].as_array().unwrap().len(), 8);

        let xml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body>
            <p begin="0s" end="2s" ttm:agent="v1">Hello</p>
            <p begin="1s" end="3s" ttm:agent="v2">World</p>
        </body></tt>"#;
        let parsed: serde_json::Value =
            serde_json::from_str(&parse_ttml_json_inner(xml).unwrap()).unwrap();
        assert_eq!(parsed["lines"].as_array().unwrap().len(), 2);
        assert!(parse_ttml_json_inner("<not-ttml/>").is_err());

        let vt: serde_json::Value =
            serde_json::from_str(&voice_tones_json_inner(&rgba, 2, 2, xml)).unwrap();
        assert!(vt["map"]["v1"].is_array());
        assert!(vt["map"]["v2"].is_array());
    }
}

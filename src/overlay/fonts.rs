//! Bundled IBM Plex families and baseline alignment.
use std::sync::Arc;
pub(super) fn install(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily, FontTweak};

    let mut fonts = FontDefinitions::default();
    let add =
        |fonts: &mut FontDefinitions, key: &str, bytes: &'static [u8], tweak: Option<FontTweak>| {
            let data = FontData::from_static(bytes);
            let data = match tweak {
                Some(tweak) => data.tweak(tweak),
                None => data,
            };
            fonts.font_data.insert(key.into(), Arc::new(data));
        };
    // IBM Plex Sans 拉丁字形的基线是 1.025em；SC/TC 的 ascent 是 0.880em，
    // 且 row_height 是 2.0em。偏移 0.495em 后，中文基线和英文对齐，且字形仍在行内。
    let cjk_tweak = || FontTweak {
        y_offset_factor: 0.495,
        ..Default::default()
    };

    // IBM Plex Sans, SIL OFL 1.1。见 assets/fonts/LICENSE-IBMPlex.txt
    add(
        &mut fonts,
        "plex-regular",
        include_bytes!("../../assets/fonts/IBMPlexSans-Regular.ttf"),
        None,
    );
    add(
        &mut fonts,
        "plex-semibold",
        include_bytes!("../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
        None,
    );
    add(
        &mut fonts,
        "plex-sc-regular",
        include_bytes!("../../assets/fonts/IBMPlexSansSC-Regular.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-sc-semibold",
        include_bytes!("../../assets/fonts/IBMPlexSansSC-SemiBold.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-tc-regular",
        include_bytes!("../../assets/fonts/IBMPlexSansTC-Regular.ttf"),
        Some(cjk_tweak()),
    );
    add(
        &mut fonts,
        "plex-tc-semibold",
        include_bytes!("../../assets/fonts/IBMPlexSansTC-SemiBold.ttf"),
        Some(cjk_tweak()),
    );

    let family = |keys: &[&str]| keys.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();

    fonts.families.insert(
        FontFamily::Name("amlyric-regular".into()),
        family(&["plex-regular", "plex-sc-regular", "plex-tc-regular"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-display".into()),
        family(&["plex-semibold", "plex-sc-semibold", "plex-tc-semibold"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-regular-hant".into()),
        family(&["plex-regular", "plex-tc-regular", "plex-sc-regular"]),
    );
    fonts.families.insert(
        FontFamily::Name("amlyric-display-hant".into()),
        family(&["plex-semibold", "plex-tc-semibold", "plex-sc-semibold"]),
    );

    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_plex_fonts_load() {
        let ctx = egui::Context::default();
        super::install(&ctx);
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            for text in ["测试 ABC", "測試 ABC"] {
                let font =
                    egui::FontId::new(32.0, egui::FontFamily::Name("amlyric-display".into()));
                let galley = ctx.fonts_mut(|f| {
                    f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                });
                assert!(galley.size().x > 10.0, "font layout failed for {text}");
            }
        });
        out.textures_delta.clear();
    }
}

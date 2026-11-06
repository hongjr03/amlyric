use super::*;

#[test]
fn light_and_monochrome_covers_keep_a_readable_neutral_palette() {
    let cover = Cover::filled(4, 4, [255, 255, 255]);
    for rgb in palette(&cover) {
        assert!((rgb[0] - rgb[1]).abs() < 0.001);
        assert!(rgb.iter().all(|channel| *channel <= 0.30));
    }
}

#[test]
fn palette_retains_spatial_color_order() {
    let mut rgba = vec![0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let pixel = if x < 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            let offset = (y * 4 + x) * 4;
            rgba[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    let colors = palette(&Cover::new(4, 4, rgba));
    assert!(colors[0][0] > colors[0][2]);
    assert!(colors[1][2] > colors[1][0]);
}

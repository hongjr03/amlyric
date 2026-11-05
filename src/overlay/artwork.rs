//! Cover acquisition and spatial palette extraction, away from the render thread.
use egui::{Color32, ColorImage};
use std::{
    io::Cursor,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

#[derive(Clone)]
pub struct Cover {
    pub image: ColorImage,
    pub palette: [[f32; 3]; 4],
}
pub const NEUTRAL: [[f32; 3]; 4] = [
    [0.14, 0.18, 0.21],
    [0.19, 0.20, 0.22],
    [0.13, 0.17, 0.19],
    [0.20, 0.17, 0.18],
];

static JOBS: AtomicUsize = AtomicUsize::new(0);

pub struct Artwork {
    key: Option<(String, String)>,
    pending: Option<mpsc::Receiver<Option<Cover>>>,
    pub cover: Option<Cover>,
    retry_at: std::time::Instant,
}
impl Artwork {
    pub fn new() -> Self {
        Self {
            key: None,
            pending: None,
            cover: None,
            retry_at: std::time::Instant::now(),
        }
    }
    pub fn update(&mut self, id: Option<&str>, storefront: &str) -> bool {
        let key = id.map(|id| (storefront.to_string(), id.to_string()));
        let mut changed = key != self.key;
        if changed {
            self.key = key.clone();
            self.cover = None;
            self.pending = None;
            self.retry_at = std::time::Instant::now();
        }
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(cover) => {
                    changed = true;
                    self.cover = cover;
                    self.pending = None;
                    self.retry_at = std::time::Instant::now() + std::time::Duration::from_secs(60);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && self.cover.is_none()
            && std::time::Instant::now() >= self.retry_at
            && let Some((sf, id)) = key
            && JOBS
                .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |n| {
                    (n < 2).then_some(n + 1)
                })
                .is_ok()
        {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                struct Slot;
                impl Drop for Slot {
                    fn drop(&mut self) {
                        JOBS.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let _slot = Slot;
                let _ = tx.send(load(&sf, &id));
            });
        }
        changed
    }
}

fn load(sf: &str, id: &str) -> Option<Cover> {
    if sf.len() != 2
        || !sf.bytes().all(|b| b.is_ascii_lowercase())
        || id.is_empty()
        || !id.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let path = crate::paths::data_dir()
        .join("artwork")
        .join(sf)
        .join(format!("{id}.img"));
    if let Ok(bytes) = std::fs::read(&path)
        && let Some(cover) = decode(&bytes)
    {
        return Some(cover);
    }
    let url = crate::apple::catalog::artwork_url(sf, id).ok()??;
    // Only Apple's artwork CDN, with no credentials and no redirect forwarding.
    let host = url.strip_prefix("https://")?.split('/').next()?;
    if !(host == "mzstatic.com" || host.ends_with(".mzstatic.com")) || host.contains(['@', ':']) {
        return None;
    }
    let mut command = Command::new("curl");
    command
        .args([
            "-fsS",
            "--max-time",
            "15",
            "--max-filesize",
            "4194304",
            "--proto",
            "=https",
            &url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let cover = decode(&output.stdout)?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, output.stdout);
    Some(cover)
}

fn decode(bytes: &[u8]) -> Option<Cover> {
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .ok()?
        .resize_exact(128, 128, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let image = ColorImage::from_rgba_unmultiplied([128, 128], image.as_raw());
    let palette = palette(&image);
    Some(Cover { image, palette })
}

fn palette(image: &ColorImage) -> [[f32; 3]; 4] {
    let mut result = NEUTRAL;
    // Position-aware averages keep the cover's composition and monochrome covers.
    // A little chroma weighting avoids white typography dominating a colored cover.
    for (quadrant, output) in result.iter_mut().enumerate() {
        let mut sum = [0.0; 3];
        let mut weight = 0.0;
        for y in 0..image.size[1] {
            for x in 0..image.size[0] {
                if usize::from(x >= image.size[0] / 2) + 2 * usize::from(y >= image.size[1] / 2)
                    != quadrant
                {
                    continue;
                }
                let pixel = image.pixels[y * image.size[0] + x];
                let rgb = [
                    pixel.r() as f32 / 255.0,
                    pixel.g() as f32 / 255.0,
                    pixel.b() as f32 / 255.0,
                ];
                let chroma = rgb.iter().copied().fold(0.0, f32::max)
                    - rgb.iter().copied().fold(1.0, f32::min);
                let w = (0.4 + chroma) * pixel.a() as f32 / 255.0;
                for c in 0..3 {
                    sum[c] += rgb[c] * w;
                }
                weight += w;
            }
        }
        if weight > 0.0 {
            let mean = sum.map(|value| value / weight);
            let luma = 0.2126 * mean[0] + 0.7152 * mean[1] + 0.0722 * mean[2];
            // Bound every channel, including on white covers: text always sits on
            // a dark, nearly opaque surface rather than an uncontrolled desktop.
            *output = mean.map(|c| (0.065 + 0.27 * (luma + (c - luma) * 0.85)).clamp(0.045, 0.30));
        }
    }
    result
}

pub fn color(rgb: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (rgb[0] * 255.0) as u8,
        (rgb[1] * 255.0) as u8,
        (rgb[2] * 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "uses the current native ID and Apple's artwork CDN"]
    fn current_native_assets() {
        let mut client = crate::playback::native::Client::start_test().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let snap = loop {
            match client.sample() {
                crate::playback::native::Observation::Snapshot(snap) => break snap,
                crate::playback::native::Observation::Transition
                    if std::time::Instant::now() < deadline => {}
                _ => panic!("no current native song ID"),
            }
        };
        drop(client);
        let id = snap.song_id.unwrap();
        let lyrics = snap.native_lyrics;
        fn backgrounds(line: &crate::lyrics::Line) -> usize {
            usize::from(line.is_background) + line.background.iter().map(backgrounds).sum::<usize>()
        }
        let sf = crate::apple::session::load()
            .ok()
            .map(|s| s.storefront)
            .unwrap_or_else(|| "cn".into());
        let cover = load(&sf, &id).expect("cover download and decode");
        println!(
            "{}",
            serde_json::json!({"song_id":id,"cover_size":cover.image.size,"palette":cover.palette,
                "native_lines":lyrics.as_ref().map(|l|l.lines.len()),
                "native_agents":lyrics.as_ref().map(|l|l.agents.len()),
                "native_background_parts":lyrics.as_ref().map(|l|l.lines.iter().map(backgrounds).sum::<usize>())})
        );
    }
    #[test]
    fn light_and_monochrome_covers_keep_a_readable_neutral_palette() {
        let image = ColorImage::filled([4, 4], Color32::WHITE);
        for rgb in palette(&image) {
            assert!((rgb[0] - rgb[1]).abs() < 0.001);
            assert!(rgb.iter().all(|channel| *channel <= 0.30));
        }
    }
    #[test]
    fn palette_retains_spatial_color_order() {
        let mut image = ColorImage::filled([4, 4], Color32::BLUE);
        for y in 0..4 {
            for x in 0..2 {
                image.pixels[y * 4 + x] = Color32::RED;
            }
        }
        let colors = palette(&image);
        assert!(colors[0][0] > colors[0][2]);
        assert!(colors[1][2] > colors[1][0]);
    }
}

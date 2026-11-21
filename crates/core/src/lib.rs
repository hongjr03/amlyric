//! Platform-neutral core: lyric model, TTML, playback clock, bubble geometry,
//! cover pixels, voice tones, spectrum analysis and fluid artwork background.
pub mod aurora;
pub mod clock;
pub mod cover;
pub mod geom;
pub mod layout;
pub mod spectrum;
pub mod tones;
mod ttml;
use serde::{Deserialize, Serialize};
pub use ttml::parse;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Syllable {
    pub begin_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// UTF-8 byte range in Line.text, including any whitespace inside the span.
    pub start_byte: usize,
    pub end_byte: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub begin_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub translation: Option<String>,
    pub key: String,
    /// TTML agent IDs, inherited from the containing paragraph/div.
    #[serde(default)]
    pub agents: Vec<String>,
    pub syllables: Vec<Syllable>,
    #[serde(default)]
    pub is_background: bool,
    pub background: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lang: String,
    /// Stable agent order from metadata (or first appearance if metadata omits it).
    #[serde(default)]
    pub agents: Vec<String>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Quality {
    Line,
    Word,
}

impl Lyrics {
    pub fn is_valid(&self) -> bool {
        fn line_valid(line: &Line) -> bool {
            line.begin_ms >= 0
                && line.end_ms > line.begin_ms
                && (!line.text.trim().is_empty() || !line.background.is_empty())
                && line.syllables.iter().all(|s| {
                    // A syllable may have no duration; the line itself may not.
                    s.begin_ms >= line.begin_ms
                        && s.end_ms <= line.end_ms
                        && s.end_ms >= s.begin_ms
                        && s.end_byte > s.start_byte
                        && line.text.get(s.start_byte..s.end_byte) == Some(s.text.as_str())
                })
                && line
                    .syllables
                    .windows(2)
                    .all(|p| p[0].end_ms <= p[1].begin_ms && p[0].end_byte <= p[1].start_byte)
                && line.background.iter().all(line_valid)
        }
        !self.lines.is_empty()
            && self.lines.iter().all(line_valid)
            && self
                .lines
                .windows(2)
                .all(|p| p[0].begin_ms <= p[1].begin_ms)
    }

    pub fn quality(&self) -> Quality {
        fn word(line: &Line) -> bool {
            !line.syllables.is_empty() || line.background.iter().any(word)
        }
        if self.lines.iter().any(word) {
            Quality::Word
        } else {
            Quality::Line
        }
    }
}

impl Line {
    /// Byte range currently filling and its progress. Untimed lines are lit as a whole.
    pub fn highlight_at(&self, ms: i64) -> (usize, usize, f32) {
        if self.syllables.is_empty() {
            return (
                0,
                self.text.len(),
                if ms >= self.begin_ms { 1.0 } else { 0.0 },
            );
        }
        let mut completed = 0;
        for syl in &self.syllables {
            if ms < syl.begin_ms {
                break;
            }
            if ms < syl.end_ms {
                let progress = (ms - syl.begin_ms) as f32 / (syl.end_ms - syl.begin_ms) as f32;
                return (syl.start_byte, syl.end_byte, progress.clamp(0.0, 1.0));
            }
            completed = syl.end_byte;
        }
        (completed, completed, 0.0)
    }
}

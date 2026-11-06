//! Apple Music desktop lyrics overlay for Windows x64.
use amlyric_audio as audio;
use amlyric_lyrics as lyrics;
use amlyric_playback as playback;
mod cli;
mod overlay;
mod paths;

fn main() {
    cli::run();
}

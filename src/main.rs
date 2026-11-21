//! Apple Music desktop lyrics overlay for Windows x64.
use amlyric_audio as audio;
use amlyric_playback as playback;
mod app;
mod artwork;
mod cli;
mod config;
mod paths;

fn main() {
    cli::run();
}

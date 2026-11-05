//! Apple Music desktop lyrics overlay for Windows x64.
mod apple;
mod audio;
mod cli;
mod lyrics;
mod overlay;
mod paths;
mod playback;

fn main() {
    cli::run();
}

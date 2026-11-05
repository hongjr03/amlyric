//! Shared application data location. File formats belong to their owning modules.
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let path = base.join("amlyric");
    let _ = std::fs::create_dir_all(&path);
    path
}

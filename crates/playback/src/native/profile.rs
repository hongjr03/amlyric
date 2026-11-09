//! Client identity and package paths.
//!
//! The client version is not pinned: the player layout is derived from the
//! binaries the client ships (see [`super::layout`]). What remains here is the
//! package family name, which Windows keeps stable across upgrades.
use super::layout::Layout;
use std::path::Path;

pub const PACKAGE_FAMILY: &str = "AppleInc.AppleMusicWin_nzyj5cx40ttqa";

/// Derives the player layout from the client's own installed files.
pub(super) fn derive(directory: &Path) -> Result<Layout, String> {
    let services = std::fs::read(directory.join("AMP.Services.dll"))
        .map_err(|error| format!("AMP.Services.dll: {error}"))?;
    let metadata = std::fs::read(directory.join("AMP.Services.winmd"))
        .map_err(|error| format!("AMP.Services.winmd: {error}"))?;
    Layout::derive(&services, &metadata)
}

/// True when the client's own Store/Radio artwork namespaces are present.
///
/// The reserved `1`/`2` library ids only mean `Store_1`/`Radio_2` inside the
/// package's agent cache, so the mapping is accepted only when that cache
/// exists. This is a data check, not a build check: it survives upgrades.
pub fn package_caches_verified() -> bool {
    static VERIFIED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERIFIED.get_or_init(|| {
        let Some(local) = local_app_data() else {
            return false;
        };
        let agent = local
            .join("Packages")
            .join(PACKAGE_FAMILY)
            .join("LocalCache")
            .join("Local")
            .join("Apple")
            .join("AMPLibraryAgent");
        ["Store_1", "Radio_2"]
            .iter()
            .all(|name| agent.join(name).join("artwork.sqlite").is_file())
    })
}

fn local_app_data() -> Option<std::path::PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        let value = std::path::PathBuf::from(path.to_string().ok()?);
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Some(value)
    }
}

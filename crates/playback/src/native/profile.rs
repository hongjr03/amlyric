//! Client identity and package paths.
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
pub fn package_caches_verified() -> bool {
    static VERIFIED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERIFIED.get_or_init(|| {
        let Some(local) =
            crate::win::known_folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData)
        else {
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

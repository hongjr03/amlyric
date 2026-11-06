//! Verified model layout for Apple Music 1.1792.39682.0 x64.
use super::Error;
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) const PACKAGE: &str = "AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa";
const SHA256: &str = "88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4";
pub(crate) const PACKAGE_FAMILY: &str = "AppleInc.AppleMusicWin_nzyj5cx40ttqa";
const AGENT_SHA256: &str = "1fb27b064ae71bbf71ec7e99209dd1b9640e9f042ce6201269e994181afae0c4";

/// The fixed Store/Radio namespaces are verified against this exact client code.
/// Package files are immutable while installed; cache this expensive binary check.
pub(crate) fn package_caches_verified() -> bool {
    static VERIFIED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERIFIED.get_or_init(|| {
        use windows::{
            Win32::{
                Foundation::ERROR_INSUFFICIENT_BUFFER,
                Storage::Packaging::Appx::GetPackagePathByFullName,
            },
            core::{HSTRING, PWSTR},
        };
        let package = HSTRING::from(PACKAGE);
        let mut size = 0;
        if unsafe { GetPackagePathByFullName(&package, &mut size, None) }
            != ERROR_INSUFFICIENT_BUFFER
            || !(1..=32768).contains(&size)
        {
            return false;
        }
        let mut buffer = vec![0; size as usize];
        if unsafe {
            GetPackagePathByFullName(&package, &mut size, Some(PWSTR(buffer.as_mut_ptr())))
        }
        .is_err()
        {
            return false;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        let Ok(directory) = String::from_utf16(&buffer[..end]) else {
            return false;
        };
        let directory = std::path::PathBuf::from(directory);
        verify(&directory.join("AMP.Services.dll")).is_ok()
            && std::fs::read(directory.join("AMPLibraryAgent.exe"))
                .is_ok_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == AGENT_SHA256)
    })
}

pub(super) const FACTORY: u64 = 0xb3ba28;
pub(super) const PLAYER: u64 = 0xb3b788;
pub(super) const ITEM: u64 = 0xb3bcb8;
pub(super) const STATE: u64 = 0xb3c560;
pub(super) const DESCRIPTOR: u64 = 0xb0ffd8;
pub(super) const LYRICS: u64 = 0xb3bba0;
pub(super) const ARTWORK: u64 = 0xb11450;
pub(super) const URI_RAW_GETTER: u64 = 0x41760;
pub(super) const URI_ABSOLUTE_GETTER: u64 = 0x43b90;
const URI_SHA256: &str = "bb005953b1d8a44c36394662bd16425dacced13e9716b1f3e14b4108e285542a";

pub(super) fn verify_uri(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == URI_SHA256)
}

pub(super) fn verify(path: &Path) -> Result<(), Error> {
    if std::mem::size_of::<usize>() != 8
        || path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            != Some(PACKAGE)
    {
        return Err(Error::Unsupported);
    }
    let bytes = std::fs::read(path).map_err(|_| Error::Unavailable)?;
    if format!("{:x}", Sha256::digest(bytes)) != SHA256 {
        return Err(Error::Unsupported);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_binary_and_package_rejected_before_process_open() {
        let root =
            std::env::temp_dir().join(format!("amlyric-profile-test-{}", std::process::id()));
        let path = root.join(PACKAGE).join("AMP.Services.dll");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"unknown binary").unwrap();
        assert_eq!(verify(&path), Err(Error::Unsupported));
        assert_eq!(
            verify(Path::new("unknown/AMP.Services.dll")),
            Err(Error::Unsupported)
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}

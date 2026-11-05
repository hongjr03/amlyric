//! DPAPI-encrypted local Apple session; tokens never enter process arguments.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, PWSTR};

use crate::paths;

#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub media_user_token: String,
    pub storefront: String,
}

pub(crate) fn session_path() -> std::path::PathBuf {
    paths::data_dir().join("session.bin")
}

fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut out)
            .map_err(|e| format!("DPAPI 加密失败: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Ok(bytes)
    }
}

fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    let mut desc = PWSTR::null();
    unsafe {
        CryptUnprotectData(&input, Some(&mut desc), None, None, None, 0, &mut out)
            .map_err(|e| format!("DPAPI 解密失败: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        if !desc.is_null() {
            let _ = LocalFree(Some(HLOCAL(desc.0 as *mut _)));
        }
        Ok(bytes)
    }
}

pub(super) fn save(s: &Session) -> Result<(), String> {
    let json = serde_json::to_vec(s).map_err(|e| format!("会话序列化失败: {e}"))?;
    let enc = protect(&json)?;
    let path = session_path();
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, enc)
        .and_then(|_| std::fs::rename(temp, path))
        .map_err(|e| format!("写会话失败: {e}"))
}

pub(crate) fn session_mtime() -> Option<SystemTime> {
    std::fs::metadata(session_path())
        .and_then(|m| m.modified())
        .ok()
}

pub fn load() -> Result<Session, String> {
    let bytes = std::fs::read(session_path())
        .map_err(|_| "还没有登录。先运行 `amlyric login`。".to_string())?;
    let plain = unprotect(&bytes)?;
    let mut session: Session =
        serde_json::from_slice(&plain).map_err(|_| "会话文件损坏".to_string())?;
    if session.storefront.len() != 2
        || !session.storefront.bytes().all(|b| b.is_ascii_alphabetic())
        || session.media_user_token.is_empty()
    {
        return Err("会话字段无效".into());
    }
    session.storefront.make_ascii_lowercase();
    Ok(session)
}

pub fn logout() {
    match std::fs::remove_file(session_path()) {
        Ok(()) => println!("已删除本地会话。"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("本来就没有登录。"),
        Err(e) => eprintln!("删除会话失败: {e}"),
    }
}

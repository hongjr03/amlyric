//! Read-only process access. Remote addresses are never dereferenced locally.
use super::{Error, layout::Layout, profile};
use std::{mem::size_of, path::PathBuf};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, HANDLE},
    System::{
        Diagnostics::{
            Debug::ReadProcessMemory,
            ToolHelp::{
                CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW,
                PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPMODULE,
                TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
            },
        },
        Memory::{
            MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, PAGE_WRITECOPY,
            VirtualQueryEx,
        },
        Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
    },
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wide(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|c| *c == 0).unwrap_or(value.len())])
}

pub(super) fn processes() -> Result<Vec<u32>, Error> {
    let h = Handle(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
            .map_err(|_| Error::Unavailable)?,
    );
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut pids = Vec::new();
    unsafe {
        Process32FirstW(h.0, &mut entry).map_err(|_| Error::Unavailable)?;
        loop {
            if wide(&entry.szExeFile).eq_ignore_ascii_case("AppleMusic.exe") {
                pids.push(entry.th32ProcessID);
            }
            if Process32NextW(h.0, &mut entry).is_err() {
                break;
            }
        }
    }
    Ok(pids)
}

fn modules(pid: u32) -> Result<Vec<(u64, u64, PathBuf)>, Error> {
    let h = Handle(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
            .map_err(|_| Error::Unavailable)?,
    );
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    unsafe {
        Module32FirstW(h.0, &mut entry).map_err(|_| Error::Unavailable)?;
        loop {
            out.push((
                entry.modBaseAddr as u64,
                u64::from(entry.modBaseSize),
                PathBuf::from(wide(&entry.szExePath)),
            ));
            if Module32NextW(h.0, &mut entry).is_err() {
                break;
            }
        }
    }
    Ok(out)
}

fn module(pid: u32, name: &str) -> Result<(u64, u64, PathBuf), Error> {
    modules(pid)?
        .into_iter()
        .find(|(_, _, path)| {
            path.file_name()
                .is_some_and(|file| file.eq_ignore_ascii_case(name))
        })
        .ok_or(Error::Unavailable)
}

pub(super) struct Region {
    pub base: u64,
    pub size: u64,
    pub readable_private: bool,
}

/// Internal seam shared by Windows process memory and sparse regression fixtures.
pub(super) trait Memory {
    fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error>;
    fn region(&mut self, address: u64) -> Result<Option<Region>, Error>;
}

pub(super) struct Process {
    handle: Handle,
}

pub(super) enum LayoutError {
    Unavailable,
    Unsupported(String),
}

/// Derives the layout from the client's own files, before any handle is opened.
pub(super) fn layout_for(pid: u32) -> Result<(u64, Layout), LayoutError> {
    let (base, _, path) = module(pid, "AMP.Services.dll").map_err(|_| LayoutError::Unavailable)?;
    let directory = path.parent().ok_or(LayoutError::Unavailable)?;
    let layout = profile::derive(directory).map_err(LayoutError::Unsupported)?;
    Ok((base, layout))
}

impl Process {
    pub fn open(pid: u32) -> Result<(Self, u64, Layout), Error> {
        let (base, layout) = layout_for(pid).map_err(|err| match err {
            LayoutError::Unavailable => Error::Unavailable,
            LayoutError::Unsupported(reason) => {
                eprintln!("[amlyric] 布局派生失败 ({reason})");
                Error::Unsupported
            }
        })?;
        let handle = Handle(
            unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
                .map_err(|_| Error::Unavailable)?,
        );
        Ok((Self { handle }, base, layout))
    }
}

impl Memory for Process {
    fn read(&mut self, address: u64, size: usize) -> Result<Vec<u8>, Error> {
        if !(0x10000..0x7fffffffffff).contains(&address)
            || !(1..=8 * 1024 * 1024).contains(&size)
            || address
                .checked_add(size as u64)
                .is_none_or(|end| end > 0x7fffffffffff)
        {
            return Err(Error::Unavailable);
        }
        let mut bytes = vec![0; size];
        let mut count = 0;
        unsafe {
            ReadProcessMemory(
                self.handle.0,
                address as *const _,
                bytes.as_mut_ptr().cast(),
                size,
                Some(&mut count),
            )
        }
        .map_err(|_| Error::Transition)?;
        if count != size {
            return Err(Error::Transition);
        }
        Ok(bytes)
    }

    fn region(&mut self, address: u64) -> Result<Option<Region>, Error> {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        let len = unsafe {
            VirtualQueryEx(
                self.handle.0,
                Some(address as *const _),
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if len == 0 {
            return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
                Ok(None)
            } else {
                Err(Error::Unavailable)
            };
        }
        if len != size_of::<MEMORY_BASIC_INFORMATION>() {
            return Err(Error::Unavailable);
        }
        Ok(Some(Region {
            base: info.BaseAddress as u64,
            size: info.RegionSize as u64,
            readable_private: info.State == MEM_COMMIT
                && info.Type == MEM_PRIVATE
                && (info.Protect == PAGE_READWRITE || info.Protect == PAGE_WRITECOPY),
        }))
    }
}

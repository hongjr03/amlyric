//! Invisible lyric warm-up for a windowless client.
//!
//! The client installs lyrics only when one of its own views asks. When the user
//! keeps Apple Music running without any visible window, that never happens, so
//! the current item stays empty even though the client can fetch the asset.
//!
//! This module flips the client's own lyrics toggle on its hidden main window,
//! waits for the asset, and flips it back. It only runs while no client window is
//! visible, never activates a window, and never touches client memory, its own
//! network stack or any credential.
use crate::native::client_pids;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, ToggleState_Off, TreeScope_Descendants,
        UIA_TogglePatternId,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    },
};

const AUTOMATION_ID: &str = "LyricsToggleButton";
const MAX_ELEMENTS: usize = 2000;
const SETTLE: Duration = Duration::from_millis(7000);
const RETRY_AFTER: Duration = Duration::from_secs(25);

/// One warm-up at a time, at most twice per track, never on a visible client.
pub(crate) struct Warm {
    busy: Arc<AtomicBool>,
    key: String,
    started: Instant,
    attempts: u8,
}

impl Warm {
    pub(crate) fn new() -> Self {
        Self {
            busy: Arc::new(AtomicBool::new(false)),
            key: String::new(),
            started: Instant::now(),
            attempts: 0,
        }
    }

    /// Requests a warm-up for this track if it is still worth trying.
    pub(crate) fn request(&mut self, key: &str, now: Instant) {
        if self.key != key {
            self.key.clear();
            self.key.push_str(key);
            self.started = now;
            self.attempts = 0;
        }
        if self.attempts >= 2 || self.busy.load(Ordering::Acquire) {
            return;
        }
        if self.attempts > 0 && now.saturating_duration_since(self.started) < RETRY_AFTER {
            return;
        }
        self.attempts += 1;
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            let _ = run();
            busy.store(false, Ordering::Release);
        });
    }
}

fn run() -> Option<()> {
    let pids = client_pids()?;
    if pids.len() != 1 {
        return None;
    }
    let hwnd = unsafe { hidden_main_window(pids[0]) }?;
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return None;
        }
        let outcome = toggle(hwnd);
        CoUninitialize();
        outcome
    }
}

/// Only a client window that the user cannot see is safe to touch.
unsafe fn hidden_main_window(pid: u32) -> Option<HWND> {
    struct Collection {
        pid: u32,
        hidden: Option<HWND>,
        visible: bool,
    }
    unsafe extern "system" fn collect(
        hwnd: HWND,
        data: windows::Win32::Foundation::LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            let state = &mut *(data.0 as *mut Collection);
            let mut owner = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner != state.pid {
                return true.into();
            }
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                state.visible = true;
                return true.into();
            }
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class);
            let is_main =
                String::from_utf16_lossy(&class[..len as usize]) == "WinUIDesktopWin32WindowClass";
            if is_main {
                let mut title = [0u16; 64];
                let len = GetWindowTextW(hwnd, &mut title).max(0) as usize;
                if String::from_utf16_lossy(&title[..len]) == "Apple Music" {
                    state.hidden = Some(hwnd);
                }
            }
            true.into()
        }
    }
    let mut state = Collection {
        pid,
        hidden: None,
        visible: false,
    };
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            windows::Win32::Foundation::LPARAM((&mut state as *mut Collection) as isize),
        );
    }
    (!state.visible).then_some(state.hidden).flatten()
}

/// Turns the client's own lyrics view on, then back off once it has fetched.
unsafe fn toggle(hwnd: HWND) -> Option<()> {
    unsafe {
        let create: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root: IUIAutomationElement = create.ElementFromHandle(hwnd).ok()?;
        let all = root
            .FindAll(TreeScope_Descendants, &create.CreateTrueCondition().ok()?)
            .ok()?;
        let length = all.Length().ok()?;
        let mut element = None;
        for index in 0..length.min(MAX_ELEMENTS as i32) {
            let Ok(candidate) = all.GetElement(index) else {
                continue;
            };
            let Ok(id) = candidate.CurrentAutomationId() else {
                continue;
            };
            if id == AUTOMATION_ID {
                element = Some(candidate);
                break;
            }
        }
        let element = element?;
        let pattern = element
            .GetCurrentPatternAs::<windows::Win32::UI::Accessibility::IUIAutomationTogglePattern>(
                UIA_TogglePatternId,
            )
            .ok()?;
        if pattern.CurrentToggleState().ok()? != ToggleState_Off {
            return None;
        }
        pattern.Toggle().ok()?;
        let until = Instant::now() + SETTLE;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
            // Never leave the client showing a panel the user did not ask for.
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                break;
            }
        }
        // Only undo our own state; the user may have toggled meanwhile.
        if pattern.CurrentToggleState().ok()? != ToggleState_Off {
            let _ = pattern.Toggle();
        }
        Some(())
    }
}

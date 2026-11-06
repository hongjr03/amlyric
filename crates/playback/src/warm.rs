//! Invisible-to-the-user lyric warm-up.
//!
//! The client installs lyrics only when one of its own views asks. When it has no
//! lyrics view alive — the common case for a windowless or idle client — the
//! current item stays empty even though the client can fetch the asset.
//!
//! This module flips the client's own lyrics toggle, waits only until the asset
//! appears (or a short deadline), then restores the previous state. It never
//! activates a window, never touches client memory, its network stack or any
//! credential.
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
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTogglePattern,
        ToggleState_Off, TreeScope_Descendants, UIA_TogglePatternId,
    },
    UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId},
};

const AUTOMATION_ID: &str = "LyricsToggleButton";
const MAX_ELEMENTS: usize = 2000;
/// Long enough for a slow fetch, short enough that a visible client is barely
/// disturbed; the wait ends immediately when the document arrives.
const DEADLINE: Duration = Duration::from_millis(6000);
/// Attempts per track, measured from the first sample of that track.
const RETRY_AT: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(6),
    Duration::from_secs(15),
];

/// One warm-up at a time, at most once per scheduled attempt.
pub(crate) struct Warm {
    busy: Arc<AtomicBool>,
    key: String,
    started: Instant,
    attempts: usize,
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

    /// Requests a warm-up if this track still has attempts left. `ready` is set by
    /// the sampler as soon as any lyric document appears, which ends the wait.
    pub(crate) fn request(&mut self, key: &str, now: Instant, ready: Arc<AtomicBool>) {
        if self.key != key {
            self.key.clear();
            self.key.push_str(key);
            self.started = now;
            self.attempts = 0;
        }
        let Some(due) = RETRY_AT.get(self.attempts) else {
            return;
        };
        if now.saturating_duration_since(self.started) < *due {
            return;
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.attempts += 1;
        ready.store(false, Ordering::Release);
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            let _ = run(ready);
            busy.store(false, Ordering::Release);
        });
    }
}

fn run(ready: Arc<AtomicBool>) -> Option<()> {
    let pids = client_pids()?;
    if pids.len() != 1 {
        return None;
    }
    let windows_list = unsafe { windows_of(pids[0]) };
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return None;
        }
        let create: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut outcome = None;
        // Prefer the main window, then the mini player: either can host the toggle.
        for hwnd in windows_list {
            if let Some(result) = warm_window(&create, hwnd, &ready) {
                outcome = Some(result);
                break;
            }
        }
        CoUninitialize();
        outcome
    }
}

/// Every top-level window of the client, main window first.
unsafe fn windows_of(pid: u32) -> Vec<HWND> {
    struct Collection {
        pid: u32,
        windows: Vec<HWND>,
    }
    unsafe extern "system" fn collect(
        hwnd: HWND,
        data: windows::Win32::Foundation::LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            let state = &mut *(data.0 as *mut Collection);
            let mut owner = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner == state.pid {
                state.windows.push(hwnd);
            }
            true.into()
        }
    }
    let mut state = Collection {
        pid,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            windows::Win32::Foundation::LPARAM((&mut state as *mut Collection) as isize),
        );
    }
    state.windows.truncate(8);
    state.windows
}

unsafe fn warm_window(create: &IUIAutomation, hwnd: HWND, ready: &AtomicBool) -> Option<()> {
    unsafe {
        let root: IUIAutomationElement = create.ElementFromHandle(hwnd).ok()?;
        let pattern = toggle_pattern(create, &root)?;
        if pattern.CurrentToggleState().ok()? != ToggleState_Off {
            return None;
        }
        pattern.Toggle().ok()?;
        let until = Instant::now() + DEADLINE;
        while Instant::now() < until {
            if ready.load(Ordering::Acquire) {
                break;
            }
            // The user closed it themselves, or we should stop waiting.
            if pattern.CurrentToggleState().ok()? == ToggleState_Off {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Only undo our own state; the user may have toggled meanwhile.
        if pattern.CurrentToggleState().ok()? != ToggleState_Off {
            let _ = pattern.Toggle();
        }
        Some(())
    }
}

unsafe fn toggle_pattern(
    create: &IUIAutomation,
    root: &IUIAutomationElement,
) -> Option<IUIAutomationTogglePattern> {
    unsafe {
        let all = root
            .FindAll(TreeScope_Descendants, &create.CreateTrueCondition().ok()?)
            .ok()?;
        for index in 0..all.Length().ok()?.min(MAX_ELEMENTS as i32) {
            let Ok(candidate) = all.GetElement(index) else {
                continue;
            };
            if candidate.CurrentAutomationId().ok()? != AUTOMATION_ID {
                continue;
            }
            return candidate
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                .ok();
        }
        None
    }
}

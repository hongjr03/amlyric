//! Native desktop canvas, nonactivating layered click-through and fullscreen detection.
use amlyric_core::geom::{Point, Rect};
use windows::{
    Win32::{
        Foundation::{COLORREF, CloseHandle, HWND, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromWindow,
        },
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::*,
    },
    core::PWSTR,
};
use winit::platform::windows::WindowExtWindows as _;

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

/// Applies nonactivating layered tool-window styles and OS-level click-through.
pub fn configure_window(hwnd: isize, click_through: bool) {
    unsafe {
        let h = handle(hwnd);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let had_layered = (ex & WS_EX_LAYERED.0 as isize) != 0;
        let mut required = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0) as isize;
        let mut removed = WS_EX_APPWINDOW.0 as isize;
        if click_through {
            required |= WS_EX_TRANSPARENT.0 as isize;
        } else {
            removed |= WS_EX_TRANSPARENT.0 as isize;
        }
        if (ex & required) == required && (ex & removed) == 0 {
            return;
        }
        let next = (ex | required) & !removed;
        SetWindowLongPtrW(h, GWL_EXSTYLE, next);
        if !had_layered {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        }
    }
}

pub fn disable_window_shadow(window: &winit::window::Window) {
    window.set_undecorated_shadow(false);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktop {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl Desktop {
    pub fn at(point: [i32; 2]) -> Option<Self> {
        unsafe {
            let monitor = MonitorFromPoint(
                POINT {
                    x: point[0],
                    y: point[1],
                },
                MONITOR_DEFAULTTONEAREST,
            );
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            Some(Self {
                left: info.rcWork.left,
                top: info.rcWork.top,
                width: (info.rcWork.right - info.rcWork.left) as u32,
                height: (info.rcWork.bottom - info.rcWork.top) as u32,
            })
        }
    }

    pub fn logical(self, scale: f32) -> Rect {
        Rect::from_min_max(
            Point::ZERO,
            Point::new(self.width as f32 / scale, self.height as f32 / scale),
        )
    }

    pub fn local(self, point: [i32; 2], scale: f32) -> Point {
        Point::new(
            (point[0] - self.left) as f32 / scale,
            (point[1] - self.top) as f32 / scale,
        )
    }

    pub fn place(self, window: &winit::window::Window) -> bool {
        let outer = window.outer_position().ok();
        let size = window.inner_size();
        let needs_move = outer.is_none_or(|p| p.x != self.left || p.y != self.top);
        let needs_size = size.width != self.width || size.height != self.height;
        if needs_move {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(self.left, self.top));
        }
        if needs_size {
            let _ =
                window.request_inner_size(winit::dpi::PhysicalSize::new(self.width, self.height));
        }
        needs_move || needs_size
    }
}

pub fn pointer() -> Option<[i32; 2]> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok().map(|_| [p.x, p.y])
    }
}

pub fn primary_down() -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) < 0 }
}

pub fn ctrl_down() -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x11) < 0 }
}

pub fn capture(hwnd: isize) {
    unsafe {
        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(handle(hwnd));
    }
}

pub fn release() {
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
    }
}

pub fn reduced_motion() -> bool {
    unsafe {
        let mut enabled = windows::core::BOOL(1);
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut windows::core::BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        !enabled.as_bool()
    }
}

/// Returns true when the current foreground window covers an entire monitor
/// (exclusive or borderless fullscreen), excluding desktop shell and Apple Music.
pub fn frontmost_is_fullscreen(own_hwnd: isize) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == handle(own_hwnd) || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        if IsIconic(fg).as_bool() {
            return false;
        }

        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(fg, &mut class_buf);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if matches!(
                class_name.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
            ) {
                return false;
            }
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid != 0
            && let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        {
            let mut path_buf = [0u16; 260];
            let mut len = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_handle,
                PROCESS_NAME_WIN32,
                PWSTR(path_buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_handle);
            if ok {
                let exe = String::from_utf16_lossy(&path_buf[..len as usize]);
                let name = exe.rsplit(['\\', '/']).next().unwrap_or("");
                if name.eq_ignore_ascii_case("AppleMusic.exe")
                    || name.eq_ignore_ascii_case("explorer.exe")
                {
                    return false;
                }
            }
        }

        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }

        let mon = info.rcMonitor;
        let covers_monitor = rect.left <= mon.left + 1
            && rect.top <= mon.top + 1
            && rect.right >= mon.right - 1
            && rect.bottom >= mon.bottom - 1;
        if !covers_monitor {
            return false;
        }

        if info.rcWork == mon {
            let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
            if (style & WS_CAPTION.0) == WS_CAPTION.0 {
                return false;
            }
        }

        true
    }
}

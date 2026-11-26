//! Native desktop canvas, nonactivating pointer capture and rounded input islands.
use amlyric_core::geom::{Point, Rect};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};
use winit::platform::windows::WindowExtWindows as _;

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

/// Applies nonactivating tool-window styles once on window creation.
pub fn configure_window(hwnd: isize) {
    unsafe {
        let h = handle(hwnd);
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let required = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
        let removed = (WS_EX_APPWINDOW.0 | WS_EX_LAYERED.0) as isize;
        if ex & required == required && ex & removed == 0 {
            return;
        }
        ex |= required;
        ex &= !removed;
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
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

#[derive(Default)]
pub struct WindowShape {
    last: Option<(isize, Vec<[i32; 4]>, i32)>,
}

impl WindowShape {
    /// Applies a rounded GDI hit-test/clip region padded +2 physical px outward so
    /// GDI's aliased border never bites into GPU SDF anti-aliased corner pixels.
    pub fn apply(&mut self, hwnd: isize, rects: &[Rect], scale: f32, radius: f32) {
        let bounds: Vec<_> = rects
            .iter()
            .filter(|r| r.is_positive())
            .map(|r| {
                [
                    (r.left() * scale).floor() as i32 - 2,
                    (r.top() * scale).floor() as i32 - 2,
                    (r.right() * scale).ceil() as i32 + 2,
                    (r.bottom() * scale).ceil() as i32 + 2,
                ]
            })
            .collect();
        let radius = (radius * scale).round() as i32 + 2;
        let key = (hwnd, bounds, radius);
        if self.last.as_ref() == Some(&key) {
            return;
        }
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            if region.0.is_null() {
                return;
            }
            let mut valid = true;
            for b in &key.1 {
                let part =
                    CreateRoundRectRgn(b[0], b[1], b[2] + 1, b[3] + 1, radius * 2, radius * 2);
                if part.0.is_null() {
                    valid = false;
                    break;
                }
                let result = CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                let _ = DeleteObject(HGDIOBJ(part.0));
                if result == RGN_ERROR {
                    valid = false;
                    break;
                }
            }
            if !valid || SetWindowRgn(handle(hwnd), Some(region), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(region.0));
            } else {
                self.last = Some(key);
            }
        }
    }
}

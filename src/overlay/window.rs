//! Native desktop canvas, nonactivating pointer capture and rounded input islands.
use egui::{Pos2, Rect};
use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};
fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}
pub fn enable_per_pixel_alpha(hwnd: isize) {
    unsafe {
        let h = handle(hwnd);
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let required = (WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
        if ex & required == required && ex & WS_EX_APPWINDOW.0 as isize == 0 {
            return;
        }
        ex |= required;
        ex &= !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        if let Err(e) = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA) {
            eprintln!("[amlyric] 无法设置窗口透明度: {e}");
        }
    }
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
            Pos2::ZERO,
            Pos2::new(self.width as f32 / scale, self.height as f32 / scale),
        )
    }
    pub fn local(self, point: [i32; 2], scale: f32) -> Pos2 {
        Pos2::new(
            (point[0] - self.left) as f32 / scale,
            (point[1] - self.top) as f32 / scale,
        )
    }
    pub fn place(self, window: &winit::window::Window) {
        window.set_outer_position(winit::dpi::PhysicalPosition::new(self.left, self.top));
        let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(self.width, self.height));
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
    pub fn apply(&mut self, hwnd: isize, rects: &[Rect], scale: f32, radius: f32) {
        let bounds: Vec<_> = rects
            .iter()
            .filter(|r| r.is_positive())
            .map(|r| {
                [
                    (r.left() * scale).floor() as i32,
                    (r.top() * scale).floor() as i32,
                    (r.right() * scale).ceil() as i32,
                    (r.bottom() * scale).ceil() as i32,
                ]
            })
            .collect();
        let radius = (radius * scale).round() as i32;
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
pub fn disable_window_shadow(frame: &eframe::Frame) {
    if let Some(window) = frame.winit_window() {
        use winit::platform::windows::WindowExtWindows as _;
        window.set_undecorated_shadow(false);
    }
}

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes};

/// Enable layered alpha explicitly; the window no longer uses mouse passthrough.
pub fn enable_per_pixel_alpha(hwnd: isize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_APPWINDOW, WS_EX_LAYERED,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        let h = HWND(hwnd as *mut core::ffi::c_void);
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let required = (WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
        if ex & required == required && ex & WS_EX_APPWINDOW.0 as isize == 0 {
            return;
        }
        // Winit can replace these styles while resizing or showing the window.
        ex |= required;
        ex &= !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        if let Err(e) = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA) {
            eprintln!("[amlyric] SetLayeredWindowAttributes 失败: {e}");
        }
    }
}

/// Keep the actual HWND outline aligned with the painted rounded rectangle.
/// A native region also excludes corner pixels from desktop hit testing.
#[derive(Default)]
pub struct WindowShape {
    last: Option<(isize, u32, u32, u32)>,
}
impl WindowShape {
    pub fn apply(&mut self, hwnd: isize, size: [u32; 2], radius: u32) {
        let key = (hwnd, size[0], size[1], radius);
        if self.last == Some(key) || size.contains(&0) {
            return;
        }
        unsafe {
            use windows::Win32::Graphics::Gdi::{
                CreateRoundRectRgn, DeleteObject, HGDIOBJ, SetWindowRgn,
            };
            let region = CreateRoundRectRgn(
                0,
                0,
                size[0] as i32 + 1,
                size[1] as i32 + 1,
                radius as i32 * 2,
                radius as i32 * 2,
            );
            if region.0.is_null() {
                return;
            }
            if SetWindowRgn(HWND(hwnd as *mut _), Some(region), true) == 0 {
                let _ = DeleteObject(HGDIOBJ(region.0));
                eprintln!("[amlyric] 无法设置窗口圆角");
            } else {
                // Windows owns the region after a successful SetWindowRgn.
                self.last = Some(key);
            }
        }
    }
}

/// winit 会给无边框窗口加 DWM 阴影；透明歌词窗不需要它。
pub fn disable_window_shadow(frame: &eframe::Frame) {
    #[cfg(target_os = "windows")]
    if let Some(window) = frame.winit_window() {
        use winit::platform::windows::WindowExtWindows as _;
        window.set_undecorated_shadow(false);
    }
}

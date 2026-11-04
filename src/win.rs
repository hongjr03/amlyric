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

/// winit 会给无边框窗口加 DWM 阴影；透明歌词窗不需要它。
pub fn disable_window_shadow(frame: &eframe::Frame) {
    #[cfg(target_os = "windows")]
    if let Some(window) = frame.winit_window() {
        use winit::platform::windows::WindowExtWindows as _;
        window.set_undecorated_shadow(false);
    }
}

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes};

/// winit 只给了 WS_EX_LAYERED，没人设过 layered 属性。
/// 不补这一句的话 DWM 把 swapchain 当不透明处理，整窗黑底。
pub fn enable_per_pixel_alpha(hwnd: isize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        };
        let h = HWND(hwnd as *mut core::ffi::c_void);
        let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        // winit 没设 TOOLWINDOW/NOACTIVATE：不补的话会出现在 Alt-Tab，还可能被点一下抢走焦点
        ex |= (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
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

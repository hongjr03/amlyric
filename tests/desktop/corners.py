"""Check real desktop corner composition against a temporary solid backdrop.
Run explicitly on Windows with one live overlay: python tests/desktop/corners.py
Restores the overlay position, creates no screenshots, sends no playback controls.
"""
import ctypes
from ctypes import wintypes as W
import json
import time
import drag

u = drag.u
g = ctypes.WinDLL('gdi32', use_last_error=True)
k = ctypes.WinDLL('kernel32', use_last_error=True)
proc_type = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, W.HWND, W.UINT, W.WPARAM, W.LPARAM)
class Class(ctypes.Structure):
    _fields_ = [('style', W.UINT), ('proc', proc_type), ('class_extra', ctypes.c_int),
        ('window_extra', ctypes.c_int), ('instance', W.HINSTANCE), ('icon', W.HICON),
        ('cursor', W.HANDLE), ('background', W.HBRUSH), ('menu', W.LPCWSTR), ('name', W.LPCWSTR)]
u.DefWindowProcW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
u.DefWindowProcW.restype = ctypes.c_ssize_t
u.RegisterClassW.argtypes = [ctypes.POINTER(Class)]
u.CreateWindowExW.argtypes = [W.DWORD, W.LPCWSTR, W.LPCWSTR, W.DWORD,
    ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.HWND, W.HMENU, W.HINSTANCE, ctypes.c_void_p]
u.CreateWindowExW.restype = W.HWND
u.DestroyWindow.argtypes = [W.HWND]
u.UnregisterClassW.argtypes = [W.LPCWSTR, W.HINSTANCE]
u.GetDC.argtypes = [W.HWND]; u.GetDC.restype = W.HDC
u.ReleaseDC.argtypes = [W.HWND, W.HDC]
u.UpdateWindow.argtypes = [W.HWND]
u.SetWindowPos.restype = W.BOOL
k.GetModuleHandleW.argtypes = [W.LPCWSTR]; k.GetModuleHandleW.restype = W.HINSTANCE
g.CreateSolidBrush.argtypes = [W.DWORD]; g.CreateSolidBrush.restype = W.HBRUSH
g.DeleteObject.argtypes = [W.HGDIOBJ]
g.GetPixel.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int]; g.GetPixel.restype = W.DWORD

def main():
    found = []
    callback = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    @callback
    def collect(hwnd, _):
        text = ctypes.create_unicode_buffer(256)
        u.GetWindowTextW(hwnd, text, 256)
        if text.value == 'amlyric' and u.IsWindowVisible(hwnd): found.append(hwnd)
        return True
    u.EnumWindows(collect, 0)
    assert len(found) == 1, f'expected one overlay, found {len(found)}'
    hwnd = found[0]; original = drag.rect(hwnd)
    instance = k.GetModuleHandleW(None)
    name = 'amlyric-corner-test'
    expected = 209 | (227 << 8) | (243 << 16)
    brush = g.CreateSolidBrush(expected)
    @proc_type
    def procedure(window, message, wparam, lparam):
        return u.DefWindowProcW(window, message, wparam, lparam)
    klass = Class(proc=procedure, instance=instance, background=brush, name=name)
    assert u.RegisterClassW(ctypes.byref(klass)), 'RegisterClass failed'
    backdrop = None
    try:
        monitor = drag.Monitor(size=ctypes.sizeof(drag.Monitor))
        assert u.GetMonitorInfoW(u.MonitorFromWindow(hwnd, 2), ctypes.byref(monitor))
        width, height = original.right-original.left, original.bottom-original.top
        x, y = monitor.work.left + 40, monitor.work.top + 100
        backdrop = u.CreateWindowExW(0x8000080, name, '', 0x90000000,
            x-20, y-20, width+40, height+40, None, None, instance, None)
        assert backdrop, 'backdrop creation failed'
        # Topmost backdrop, then overlay above it; never activate either window.
        u.SetWindowPos(backdrop, W.HWND(-1), x-20, y-20, width+40, height+40, 0x10)
        u.UpdateWindow(backdrop)
        u.SetWindowPos(hwnd, W.HWND(-1), x, y, 0, 0, 0x1 | 0x10)
        time.sleep(.5)
        dc = u.GetDC(None)
        try:
            assert g.GetPixel(dc, x-10, y-10) == expected, 'backdrop was not drawn'
            samples = [g.GetPixel(dc, x+dx, y+dy) for dx,dy in
                [(1,1),(width-2,1),(1,height-2),(width-2,height-2)]]
            result = {'expected_corner_color':expected, 'actual_corner_colors':samples,
                'all_corners_reveal_backdrop':all(sample==expected for sample in samples)}
            print(json.dumps(result), flush=True)
            assert result['all_corners_reveal_backdrop'], 'black/opaque rectangle remains outside rounded corners'
        finally:
            u.ReleaseDC(None, dc)
    finally:
        if backdrop: u.DestroyWindow(backdrop)
        u.SetWindowPos(hwnd, None, original.left, original.top, 0, 0, 0x1 | 0x4 | 0x10)
        u.UnregisterClassW(name, instance)
        g.DeleteObject(brush)
        time.sleep(.65)
    return result

if __name__ == '__main__': main()

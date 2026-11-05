"""Desktop regression check: drag the running overlay, restore it and the cursor.
Run explicitly on Windows: python tests/desktop/drag.py
Uses real mouse input briefly. Sends no playback controls.
"""
import ctypes
from ctypes import wintypes as W
import json
import time

u = ctypes.WinDLL('user32', use_last_error=True)
u.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u.GetForegroundWindow.restype = W.HWND
u.GetDpiForWindow.argtypes = [W.HWND]
u.MonitorFromWindow.argtypes = [W.HWND, W.DWORD]
u.MonitorFromWindow.restype = W.HANDLE
class Monitor(ctypes.Structure):
    _fields_ = [('size', W.DWORD), ('monitor', W.RECT), ('work', W.RECT), ('flags', W.DWORD)]
u.GetMonitorInfoW.argtypes = [W.HANDLE, ctypes.POINTER(Monitor)]
u.WindowFromPoint.argtypes = [W.POINT]
u.WindowFromPoint.restype = W.HWND
u.GetAncestor.argtypes = [W.HWND, W.UINT]
u.GetAncestor.restype = W.HWND
u.SetWindowPos.argtypes = [W.HWND, W.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.UINT]

class Mouse(ctypes.Structure):
    _fields_ = [('dx', W.LONG), ('dy', W.LONG), ('mouseData', W.DWORD),
                ('flags', W.DWORD), ('time', W.DWORD), ('extra', ctypes.c_size_t)]
class Data(ctypes.Union):
    _fields_ = [('mouse', Mouse)]
class Input(ctypes.Structure):
    _fields_ = [('type', W.DWORD), ('data', Data)]
u.SendInput.argtypes = [W.UINT, ctypes.POINTER(Input), ctypes.c_int]

def button(flag):
    event = Input(0, Data(mouse=Mouse(0, 0, 0, flag, 0, 0)))
    assert u.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) == 1, 'SendInput failed'

def move_to(x, y):
    left, top = u.GetSystemMetrics(76), u.GetSystemMetrics(77)
    width, height = u.GetSystemMetrics(78), u.GetSystemMetrics(79)
    dx = round((x-left) * 65535 / (width-1))
    dy = round((y-top) * 65535 / (height-1))
    event = Input(0, Data(mouse=Mouse(dx, dy, 0, 0xC001, 0, 0)))
    assert u.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) == 1, 'mouse move failed'

def rect(hwnd):
    result = W.RECT()
    assert u.GetWindowRect(hwnd, ctypes.byref(result))
    return result

def main():
    found = []
    callback = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    @callback
    def collect(hwnd, _):
        text = ctypes.create_unicode_buffer(256)
        u.GetWindowTextW(hwnd, text, len(text))
        if text.value == 'amlyric' and u.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True
    u.EnumWindows(collect, 0)
    assert len(found) == 1, f'expected one overlay, found {len(found)}'
    hwnd = found[0]
    original = rect(hwnd)
    cursor = W.POINT()
    assert u.GetCursorPos(ctypes.byref(cursor))
    results = []
    try:
        monitor = Monitor(size=ctypes.sizeof(Monitor))
        assert u.GetMonitorInfoW(u.MonitorFromWindow(hwnd, 2), ctypes.byref(monitor))
        # Keep this reproduction clear of taskbars and screen edges.
        x = max(monitor.work.left + 20, min(original.left, monitor.work.right - (original.right-original.left) - 100))
        y = max(monitor.work.top + 80, min(original.top, monitor.work.bottom - (original.bottom-original.top) - 100))
        assert u.SetWindowPos(hwnd, None, x, y, 0, 0, 0x1 | 0x4 | 0x10)
        time.sleep(.15)
        for area, logical_x in [('cover', 52), ('lyrics', 220)]:
            before = rect(hwnd)
            scale = u.GetDpiForWindow(hwnd) / 96
            x, y = before.left + round(logical_x * scale), before.top + round(52 * scale)
            hit = u.GetAncestor(u.WindowFromPoint(W.POINT(x, y)), 2)
            assert hit == hwnd, f'{area}: pointer does not hit overlay'
            foreground = u.GetForegroundWindow()
            move_to(x, y)
            time.sleep(.15)
            button(2)
            # Native dragging is asynchronous. Allow the first motion to enter
            # Windows' move loop before measuring a subsequent known delta.
            time.sleep(.12)
            move_to(x + 8, y - 4)
            time.sleep(.5)
            anchor = W.POINT()
            assert u.GetCursorPos(ctypes.byref(anchor))
            before = rect(hwnd)
            for step in range(1, 11):
                move_to(anchor.x + step * 8, anchor.y - step * 4)
                time.sleep(.025)
            button(4)
            time.sleep(.25)
            after = rect(hwnd)
            moved = [after.left - before.left, after.top - before.top]
            result = {'area': area, 'expected_delta': [80, -40], 'actual_delta': moved,
                      'foreground_unchanged': u.GetForegroundWindow() == foreground}
            results.append(result)
            print(json.dumps(result), flush=True)
            assert abs(moved[0] - 80) <= 3 and abs(moved[1] + 40) <= 3, f'{area}: overlay did not follow drag'
            assert result['foreground_unchanged'], f'{area}: overlay stole focus'
    finally:
        button(4)
        u.SetWindowPos(hwnd, None, original.left, original.top, 0, 0, 0x1 | 0x4 | 0x10)
        u.SetCursorPos(cursor.x, cursor.y)
        time.sleep(.65)
    return results

if __name__ == '__main__':
    main()

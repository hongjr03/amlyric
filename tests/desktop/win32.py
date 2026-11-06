"""Shared Win32 input and window helpers for the current bubble desktop checks."""

import ctypes
from ctypes import wintypes as W

u = ctypes.WinDLL("user32", use_last_error=True)
u.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
u.GetWindowRect.argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u.GetForegroundWindow.restype = W.HWND
u.GetDpiForWindow.argtypes = [W.HWND]
u.MonitorFromWindow.argtypes = [W.HWND, W.DWORD]
u.MonitorFromWindow.restype = W.HANDLE


class Monitor(ctypes.Structure):
    _fields_ = [
        ("size", W.DWORD),
        ("monitor", W.RECT),
        ("work", W.RECT),
        ("flags", W.DWORD),
    ]


u.GetMonitorInfoW.argtypes = [W.HANDLE, ctypes.POINTER(Monitor)]
u.WindowFromPoint.argtypes = [W.POINT]
u.WindowFromPoint.restype = W.HWND
u.GetAncestor.argtypes = [W.HWND, W.UINT]
u.GetAncestor.restype = W.HWND
u.SetWindowPos.argtypes = [
    W.HWND,
    W.HWND,
    ctypes.c_int,
    ctypes.c_int,
    ctypes.c_int,
    ctypes.c_int,
    W.UINT,
]


class Mouse(ctypes.Structure):
    _fields_ = [
        ("dx", W.LONG),
        ("dy", W.LONG),
        ("mouseData", W.DWORD),
        ("flags", W.DWORD),
        ("time", W.DWORD),
        ("extra", ctypes.c_size_t),
    ]


class Data(ctypes.Union):
    _fields_ = [("mouse", Mouse)]


class Input(ctypes.Structure):
    _fields_ = [("type", W.DWORD), ("data", Data)]


u.SendInput.argtypes = [W.UINT, ctypes.POINTER(Input), ctypes.c_int]


def button(flag):
    event = Input(0, Data(mouse=Mouse(0, 0, 0, flag, 0, 0)))
    assert (
        u.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) == 1
    ), "SendInput failed"


def move_to(x, y):
    left, top = u.GetSystemMetrics(76), u.GetSystemMetrics(77)
    width, height = u.GetSystemMetrics(78), u.GetSystemMetrics(79)
    dx = round((x - left) * 65535 / (width - 1))
    dy = round((y - top) * 65535 / (height - 1))
    event = Input(0, Data(mouse=Mouse(dx, dy, 0, 0xC001, 0, 0)))
    assert (
        u.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) == 1
    ), "mouse move failed"


def rect(hwnd):
    result = W.RECT()
    assert u.GetWindowRect(hwnd, ctypes.byref(result))
    return result

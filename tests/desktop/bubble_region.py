"""Independent-process backdrop for the current bubble input and alpha checks."""

import ctypes as C
from ctypes import wintypes as W
import json
import os
import sys
import time

import win32

u = win32.u
k = C.WinDLL("kernel32")
g = C.WinDLL("gdi32")
PROC = C.WINFUNCTYPE(C.c_ssize_t, W.HWND, W.UINT, W.WPARAM, W.LPARAM)


class Class(C.Structure):
    _fields_ = [
        ("style", W.UINT),
        ("proc", PROC),
        ("class_extra", C.c_int),
        ("window_extra", C.c_int),
        ("instance", W.HINSTANCE),
        ("icon", W.HICON),
        ("cursor", W.HANDLE),
        ("background", W.HBRUSH),
        ("menu", W.LPCWSTR),
        ("name", W.LPCWSTR),
    ]


u.DefWindowProcW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
u.DefWindowProcW.restype = C.c_ssize_t
u.CreateWindowExW.argtypes = [
    W.DWORD,
    W.LPCWSTR,
    W.LPCWSTR,
    W.DWORD,
    C.c_int,
    C.c_int,
    C.c_int,
    C.c_int,
    W.HWND,
    W.HMENU,
    W.HINSTANCE,
    C.c_void_p,
]
u.CreateWindowExW.restype = W.HWND
u.RegisterClassW.argtypes = [C.POINTER(Class)]
u.DestroyWindow.argtypes = [W.HWND]
u.PeekMessageW.argtypes = [C.POINTER(W.MSG), W.HWND, W.UINT, W.UINT, W.UINT]
u.TranslateMessage.argtypes = [C.POINTER(W.MSG)]
u.DispatchMessageW.argtypes = [C.POINTER(W.MSG)]
u.DispatchMessageW.restype = C.c_ssize_t
k.GetModuleHandleW.argtypes = [W.LPCWSTR]
k.GetModuleHandleW.restype = W.HINSTANCE
g.CreateSolidBrush.argtypes = [W.DWORD]
g.CreateSolidBrush.restype = W.HBRUSH
g.DeleteObject.argtypes = [W.HGDIOBJ]


def run_host(x, y):
    @PROC
    def proc(hwnd, msg, wp, lp):
        if msg == 0x21:
            return 3
        if msg == 0x201:
            print(json.dumps({"click": "backdrop"}), flush=True)
        if msg == 0x10:
            u.DestroyWindow(hwnd)
            return 0
        return u.DefWindowProcW(hwnd, msg, wp, lp)

    instance = k.GetModuleHandleW(None)
    brush = g.CreateSolidBrush(0xE0CFBB)
    klass = Class(
        proc=proc, instance=instance, background=brush, name="amlyric-region-host"
    )
    assert u.RegisterClassW(C.byref(klass))
    hwnd = u.CreateWindowExW(
        0x08000000 | 0x80,
        klass.name,
        "amlyric backdrop",
        0x90000000,
        x - 15,
        y - 55,
        500,
        390,
        None,
        None,
        instance,
        None,
    )
    assert hwnd
    try:
        assert u.SetWindowPos(hwnd, W.HWND(-1), x - 15, y - 55, 500, 390, 0x10)
        print(json.dumps({"ready": hwnd, "pid": os.getpid()}), flush=True)
        deadline = time.monotonic() + 20
        msg = W.MSG()
        while time.monotonic() < deadline:
            while u.PeekMessageW(C.byref(msg), None, 0, 0, 1):
                u.TranslateMessage(C.byref(msg))
                u.DispatchMessageW(C.byref(msg))
            time.sleep(0.005)
    finally:
        u.DestroyWindow(hwnd)
        g.DeleteObject(brush)


if __name__ == "__main__":
    assert len(sys.argv) == 4 and sys.argv[1] == "--host"
    run_host(int(sys.argv[2]), int(sys.argv[3]))

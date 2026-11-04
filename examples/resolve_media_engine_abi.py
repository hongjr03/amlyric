"""Resolve Media Foundation engine ABI from an empty local instance.

Creates no source, does not play audio, and does not touch Apple Music. Emits
module/hash/RVAs for getter implementations obtained through documented COM
interfaces; these addresses can be used for a version-matched diagnostic.
"""
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
from pathlib import Path
import uuid

P = C.c_void_p
H = C.c_long
class GUID(C.Structure):
    _fields_ = [('bytes', C.c_ubyte * 16)]
    def __init__(self, text):
        super().__init__((C.c_ubyte * 16).from_buffer_copy(uuid.UUID(text).bytes_le))

def invoke(obj, slot, result, argtypes, *args):
    address = C.cast(obj, C.POINTER(C.POINTER(P))).contents[slot]
    return C.WINFUNCTYPE(result, P, *argtypes)(address)(obj, *args)

def check(hr):
    if hr < 0:
        raise OSError(f'HRESULT 0x{hr & 0xffffffff:08X}')

QI = C.WINFUNCTYPE(H, P, C.POINTER(GUID), C.POINTER(P))
REF = C.WINFUNCTYPE(W.ULONG, P)
NOTIFY = C.WINFUNCTYPE(H, P, W.DWORD, C.c_size_t, W.DWORD)
class CallbackVtable(C.Structure):
    _fields_ = [('query', QI), ('addref', REF), ('release', REF), ('notify', NOTIFY)]
class Callback(C.Structure):
    _fields_ = [('vtable', C.POINTER(CallbackVtable))]

refs = 1
@QI
def query(this, iid, out):
    if bytes(iid.contents.bytes) in [uuid.UUID(s).bytes_le for s in [
        '00000000-0000-0000-c000-000000000046', 'fee7c112-e776-42b5-9bbf-0048524e2bd5',
    ]]:
        out[0] = this
        addref(this)
        return 0
    out[0] = None
    return -2147467262
@REF
def addref(_this):
    global refs
    refs += 1
    return refs
@REF
def release(_this):
    global refs
    refs -= 1
    return refs
@NOTIFY
def notify(_this, _event, _param1, _param2):
    return 0

vtable = CallbackVtable(query, addref, release, notify)
callback = Callback(C.pointer(vtable))

def main():
    ole = C.WinDLL('ole32')
    ole.CoInitializeEx.argtypes = [P, W.DWORD]
    ole.CoInitializeEx.restype = H
    ole.CoCreateInstance.argtypes = [C.POINTER(GUID), P, W.DWORD, C.POINTER(GUID), C.POINTER(P)]
    ole.CoCreateInstance.restype = H
    mf = C.WinDLL('mfplat')
    mf.MFStartup.argtypes = [W.ULONG, W.DWORD]
    mf.MFStartup.restype = H
    mf.MFCreateAttributes.argtypes = [C.POINTER(P), W.UINT]
    mf.MFCreateAttributes.restype = H
    kernel = C.WinDLL('kernel32')
    kernel.GetModuleHandleExW.argtypes = [W.DWORD, P, C.POINTER(P)]
    kernel.GetModuleHandleExW.restype = W.BOOL
    kernel.GetModuleFileNameW.argtypes = [P, W.LPWSTR, W.DWORD]
    kernel.GetModuleFileNameW.restype = W.DWORD
    check(ole.CoInitializeEx(None, 0))
    check(mf.MFStartup(0x20070, 0))
    attrs, factory, engine = P(), P(), P()
    try:
        check(mf.MFCreateAttributes(C.byref(attrs), 1))
        key = GUID('c60381b8-83a4-41f8-a3d0-de05076849a9')
        check(invoke(attrs, 27, H, [C.POINTER(GUID), P], C.byref(key), C.byref(callback)))
        clsid = GUID('b44392da-499b-446b-a4cb-005fead0e6d5')
        iid = GUID('4d645ace-26aa-4688-9be1-df3516990b93')
        check(ole.CoCreateInstance(C.byref(clsid), None, 1, C.byref(iid), C.byref(factory)))
        check(invoke(factory, 3, H, [W.DWORD, P, C.POINTER(P)], 0, attrs, C.byref(engine)))
        result = {'kind': 'IMFMediaEngine', 'getters': {}}
        for name, slot in [('GetCurrentTime', 16), ('GetDuration', 19), ('IsPaused', 20), ('GetPlaybackRate', 23)]:
            address = C.cast(engine, C.POINTER(C.POINTER(P))).contents[slot]
            module = P()
            if not kernel.GetModuleHandleExW(6, address, C.byref(module)):
                raise C.WinError()
            path = C.create_unicode_buffer(2048)
            if not kernel.GetModuleFileNameW(module, path, len(path)):
                raise C.WinError()
            result['getters'][name] = {'slot': slot, 'module': path.value,
                'sha256': hashlib.sha256(Path(path.value).read_bytes()).hexdigest(), 'rva': address - module.value}
        print(json.dumps(result, indent=2))
    finally:
        if engine.value:
            invoke(engine, 42, H, [])  # IMFMediaEngine::Shutdown (empty local instance only)
        for obj in [engine, factory, attrs]:
            if obj.value:
                invoke(obj, 2, W.ULONG, [])
        mf.MFShutdown()
        ole.CoUninitialize()

if __name__ == '__main__':
    main()

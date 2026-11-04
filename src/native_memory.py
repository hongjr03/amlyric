"""External read-only Apple Player model reader. Windows x64; no injected code.

Only PROCESS_QUERY_INFORMATION | PROCESS_VM_READ. Version/hash gate precedes
layout reads. Discover a verified factory vtable, follow its Current pointer,
then read selected model fields. No private function calls, hooks or writes.
"""

import ctypes as C
from ctypes import wintypes as W
import hashlib
from pathlib import Path
import struct
import time

PROFILE = {
    "package": "AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa",
    "sha256": "88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4",
    "factory": 0xB3BA28,
    "player": 0xB3B788,
    "item": 0xB3BCB8,
    "state": 0xB3C560,
    "descriptor": 0xB0FFD8,
    "lyrics": 0xB3BBA0,
}


class ReadError(Exception):
    pass


class Transition(ReadError):
    pass


class Unsupported(ReadError):
    pass


class ProcessEntry(C.Structure):
    _fields_ = [
        ("dwSize", W.DWORD),
        ("cntUsage", W.DWORD),
        ("th32ProcessID", W.DWORD),
        ("th32DefaultHeapID", C.c_size_t),
        ("th32ModuleID", W.DWORD),
        ("cntThreads", W.DWORD),
        ("th32ParentProcessID", W.DWORD),
        ("pcPriClassBase", W.LONG),
        ("dwFlags", W.DWORD),
        ("szExeFile", W.WCHAR * 260),
    ]


class ModuleEntry(C.Structure):
    _fields_ = [
        ("dwSize", W.DWORD),
        ("th32ModuleID", W.DWORD),
        ("th32ProcessID", W.DWORD),
        ("GlblcntUsage", W.DWORD),
        ("ProccntUsage", W.DWORD),
        ("modBaseAddr", C.c_void_p),
        ("modBaseSize", W.DWORD),
        ("hModule", C.c_void_p),
        ("szModule", W.WCHAR * 256),
        ("szExePath", W.WCHAR * 260),
    ]


class MemoryInfo(C.Structure):
    _fields_ = [
        ("BaseAddress", C.c_void_p),
        ("AllocationBase", C.c_void_p),
        ("AllocationProtect", W.DWORD),
        ("PartitionId", W.WORD),
        ("RegionSize", C.c_size_t),
        ("State", W.DWORD),
        ("Protect", W.DWORD),
        ("Type", W.DWORD),
    ]


class Windows:
    def __init__(self):
        if C.sizeof(C.c_void_p) != 8:
            raise Unsupported("x64_python_required")
        k = self.k = C.WinDLL("kernel32", use_last_error=True)
        signatures = {
            "CreateToolhelp32Snapshot": ([W.DWORD, W.DWORD], C.c_void_p),
            "Process32FirstW": ([C.c_void_p, C.POINTER(ProcessEntry)], W.BOOL),
            "Process32NextW": ([C.c_void_p, C.POINTER(ProcessEntry)], W.BOOL),
            "Module32FirstW": ([C.c_void_p, C.POINTER(ModuleEntry)], W.BOOL),
            "Module32NextW": ([C.c_void_p, C.POINTER(ModuleEntry)], W.BOOL),
            "OpenProcess": ([W.DWORD, W.BOOL, W.DWORD], C.c_void_p),
            "CloseHandle": ([C.c_void_p], W.BOOL),
            "ReadProcessMemory": (
                [C.c_void_p, C.c_void_p, C.c_void_p, C.c_size_t, C.POINTER(C.c_size_t)],
                W.BOOL,
            ),
            "VirtualQueryEx": (
                [C.c_void_p, C.c_void_p, C.POINTER(MemoryInfo), C.c_size_t],
                C.c_size_t,
            ),
        }
        for name, (args, ret) in signatures.items():
            getattr(k, name).argtypes = args
            getattr(k, name).restype = ret

    def snapshot(self, flags, pid=0):
        h = self.k.CreateToolhelp32Snapshot(flags, pid)
        if h == C.c_void_p(-1).value:
            raise ReadError("process_snapshot_failed")
        return h

    def processes(self):
        h = self.snapshot(2)
        entry = ProcessEntry()
        entry.dwSize = C.sizeof(entry)
        out = []
        try:
            ok = self.k.Process32FirstW(h, C.byref(entry))
            while ok:
                if entry.szExeFile.lower() == "applemusic.exe":
                    out.append(entry.th32ProcessID)
                ok = self.k.Process32NextW(h, C.byref(entry))
            return out
        finally:
            self.k.CloseHandle(h)

    def module(self, pid):
        h = self.snapshot(0x18, pid)
        entry = ModuleEntry()
        entry.dwSize = C.sizeof(entry)
        try:
            ok = self.k.Module32FirstW(h, C.byref(entry))
            while ok:
                if entry.szModule.lower() == "amp.services.dll":
                    return entry.modBaseAddr, Path(entry.szExePath)
                ok = self.k.Module32NextW(h, C.byref(entry))
            raise ReadError("player_module_not_loaded")
        finally:
            self.k.CloseHandle(h)


class Reader:
    def __init__(self, windows, pid):
        self.windows = windows
        self.pid = pid
        self.handle = None
        self.factory = None
        self.lyric_cache = None
        self.scan_address = 0x10000
        self.scan_candidates = set()
        self.scan_bytes = 0
        self.base, self.path = windows.module(pid)
        if (
            self.path.parent.name != PROFILE["package"]
            or hashlib.sha256(self.path.read_bytes()).hexdigest() != PROFILE["sha256"]
        ):
            raise Unsupported("unsupported_version")
        self.handle = windows.k.OpenProcess(0x0400 | 0x0010, False, pid)
        if not self.handle:
            raise ReadError("read_access_denied")

    def close(self):
        if self.handle:
            self.windows.k.CloseHandle(self.handle)
            self.handle = None

    def read(self, address, size):
        if (
            not self.handle
            or not 0x10000 <= address < 0x7FFFFFFFFFFF
            or not 0 < size <= 8 * 1024 * 1024
        ):
            raise ReadError("invalid_read_range")
        buffer = C.create_string_buffer(size)
        count = C.c_size_t()
        if (
            not self.windows.k.ReadProcessMemory(
                self.handle, address, buffer, size, C.byref(count)
            )
            or count.value != size
        ):
            raise Transition("object_changed_or_unreadable")
        return buffer.raw

    def u64(self, address):
        return struct.unpack("<Q", self.read(address, 8))[0]

    def typed(self, address, kind):
        if not address or self.u64(address) != self.base + PROFILE[kind]:
            raise Transition("model_type_changed")
        return address

    def discover(self):
        # Complete the scan before selecting a root. Old items can remain on the
        # heap, so a matching item vtable alone is never a current-song identity.
        # Amortize discovery across samples; no response waits for a full heap.
        needle = struct.pack("<Q", self.base + PROFILE["factory"])
        deadline = time.monotonic() + 0.35
        batch_bytes = 0
        while self.scan_address < 0x7FFFFFFFFFFF:
            info = MemoryInfo()
            if not self.windows.k.VirtualQueryEx(
                self.handle, self.scan_address, C.byref(info), C.sizeof(info)
            ):
                if C.get_last_error() != 87:
                    raise ReadError("memory_map_unavailable")
                break
            start = max(info.BaseAddress, self.scan_address)
            end = info.BaseAddress + info.RegionSize
            if end <= self.scan_address:
                raise ReadError("invalid_memory_region")
            if info.State == 0x1000 and info.Type == 0x20000 and info.Protect in (4, 8):
                cursor = start
                while cursor < end:
                    if time.monotonic() >= deadline or batch_bytes >= 64 * 1024 * 1024:
                        self.scan_address = cursor
                        raise Transition("discovering_player")
                    size = min(1024 * 1024, end - cursor)
                    self.scan_bytes += size
                    batch_bytes += size
                    if self.scan_bytes > 2 * 1024 * 1024 * 1024:
                        raise ReadError("discovery_budget_exceeded")
                    try:
                        raw = self.read(cursor, size)
                    except Transition:
                        cursor += size
                        continue
                    pos = raw.find(needle)
                    while pos >= 0:
                        candidate = cursor + pos
                        if candidate % 8 == 0:
                            try:
                                self.typed(self.u64(candidate + 8), "player")
                                self.scan_candidates.add(candidate)
                            except ReadError:
                                pass
                        pos = raw.find(needle, pos + 1)
                    cursor += size
            self.scan_address = end
        roots = []
        for candidate in self.scan_candidates:
            try:
                self.typed(candidate, "factory")
                self.typed(self.u64(candidate + 8), "player")
                roots.append(candidate)
            except ReadError:
                pass
        self.scan_address = 0x10000
        self.scan_candidates = set()
        self.scan_bytes = 0
        if len(roots) != 1:
            raise ReadError("no_unique_player_root")
        self.factory = roots[0]

    def hstring(self, handle, limit=4096):
        if not handle:
            return ""
        header = self.read(handle, 24)
        length = struct.unpack_from("<I", header, 4)[0]
        data = struct.unpack_from("<Q", header, 16)[0]
        if length > limit:
            raise ReadError("model_string_too_large")
        value = self.read(data, length * 2).decode("utf-16le") if length else ""
        if self.read(handle, 24) != header:
            raise Transition("string_changed")
        return value

    def adam_id(self, descriptor):
        # Native ContentDescriptor stores UTF8/UTF16 twins. Read whichever twin
        # is already materialized; never call its lazy conversion routine.
        twins = self.read(descriptor + 0x70, 16)
        wide, narrow = struct.unpack("<QQ", twins)
        if narrow:
            length = self.u64(narrow)
            if length > 32:
                raise ReadError("invalid_song_id_length")
            value = self.read(narrow + 12, length).decode("utf-8") if length else ""
        elif wide:
            length = self.u64(wide)
            if length > 32:
                raise ReadError("invalid_song_id_length")
            value = (
                self.read(wide + 12, length * 2).decode("utf-16le") if length else ""
            )
        else:
            value = ""
        if self.read(descriptor + 0x70, 16) != twins:
            raise Transition("descriptor_changed")
        if value and (not value.isascii() or not value.isdigit()):
            raise ReadError("invalid_song_id")
        return value

    def snapshot(self):
        if self.factory is None:
            self.discover()
        self.typed(self.factory, "factory")
        player = self.u64(self.factory + 8)
        self.typed(player, "player")
        item = self.u64(player + 0x28)
        state = self.u64(player + 0xF8)
        if not item:
            if self.u64(self.factory + 8) != player or self.u64(player + 0x28):
                raise Transition("track_transition")
            return {"item_present": False}
        self.typed(item, "item")
        self.typed(state, "state")
        fields = self.read(item, 0x1F0)
        queue = struct.unpack_from("<q", fields, 0x98)[0]
        descriptor = struct.unpack_from("<Q", fields, 0xA0)[0]
        self.typed(descriptor, "descriptor")
        flags = self.read(state + 0x28, 3)
        paused, a, b = flags
        if any(flag > 1 for flag in flags):
            raise Transition("invalid_playback_flags")
        playing = bool(a or (not paused and b))
        position, duration = struct.unpack_from("<qq", fields, 0x158)
        if position < 0 or duration < 0:
            raise Transition("invalid_model_time")
        result = {
            "item_present": True,
            "adam_id": self.adam_id(descriptor),
            "play_queue_item_id": str(queue),
            "title": self.hstring(struct.unpack_from("<Q", fields, 0x110)[0]),
            "artist": self.hstring(struct.unpack_from("<Q", fields, 0xB8)[0]),
            "album": self.hstring(struct.unpack_from("<Q", fields, 0xC0)[0]),
            "position_100ns": str(position),
            "duration_100ns": str(duration),
            "playing": playing,
        }
        lyrics = struct.unpack_from("<Q", fields, 0x1E8)[0]
        if lyrics:
            self.typed(lyrics, "lyrics")
            lyric_fields = self.read(lyrics + 0x30, 16)
            status, source, handle = struct.unpack("<iiQ", lyric_fields)
            key = (item, queue, lyrics, status, source, handle)
            if status == 3:
                if not self.lyric_cache or self.lyric_cache[0] != key:
                    self.lyric_cache = (key, self.hstring(handle, 4 * 1024 * 1024))
                result["raw_ttml"] = self.lyric_cache[1]
            if self.read(lyrics + 0x30, 16) != lyric_fields:
                raise Transition("lyrics_changed")
        # Double-check every identity edge and source field after copying text.
        self.typed(self.factory, "factory")
        self.typed(player, "player")
        self.typed(item, "item")
        self.typed(state, "state")
        self.typed(descriptor, "descriptor")
        if (
            self.u64(self.factory + 8) != player
            or self.u64(player + 0x28) != item
            or self.u64(player + 0xF8) != state
            or self.read(item + 0x98, 16) != fields[0x98:0xA8]
            or self.u64(item + 0x1E8) != lyrics
            or self.read(state + 0x28, 3) != flags
            or self.read(item + 0xB8, 16) != fields[0xB8:0xC8]
            or self.u64(item + 0x110) != struct.unpack_from("<Q", fields, 0x110)[0]
            or self.adam_id(descriptor) != result["adam_id"]
        ):
            raise Transition("track_transition")
        return result


def serve(requests, emit, windows=None):
    windows = windows or Windows()
    reader = None
    blocked_pid = None
    retry_at = 0
    try:
        for request in requests:
            if request.strip() == "stop":
                break
            if request.strip() != "sample":
                continue
            try:
                pids = windows.processes()
                if len(pids) != 1:
                    if reader:
                        reader.close()
                        reader = None
                    blocked_pid = None
                    retry_at = 0
                    emit({"kind": "unavailable", "reason": "no_unique_client"})
                    continue
                if blocked_pid == pids[0]:
                    emit({"kind": "unavailable", "reason": "unsupported_version"})
                    continue
                if time.monotonic() < retry_at:
                    emit({"kind": "unavailable", "reason": "native_model_unavailable"})
                    continue
                if reader is None or reader.pid != pids[0]:
                    if reader:
                        reader.close()
                        reader = None
                    reader = Reader(windows, pids[0])
                emit({"kind": "snapshot", "snapshot": reader.snapshot()})
            except Transition as error:
                if reader and str(error) != "discovering_player":
                    reader.factory = None
                    reader.lyric_cache = None
                emit({"kind": "transition"})
            except Unsupported as error:
                if reader:
                    reader.close()
                    reader = None
                blocked_pid = pids[0]
                emit({"kind": "unavailable", "reason": str(error)})
            except (ReadError, OSError, UnicodeError, struct.error):
                if reader:
                    reader.close()
                    reader = None
                retry_at = time.monotonic() + 2
                emit({"kind": "unavailable", "reason": "native_model_unavailable"})
    finally:
        if reader:
            reader.close()


if __name__ == "__main__":
    import json
    import sys

    serve(sys.stdin, lambda frame: print(json.dumps(frame), flush=True))

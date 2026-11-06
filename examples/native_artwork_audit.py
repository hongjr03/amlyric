"""Version-gated, external read-only investigation of the current Artwork URI.

Requires the optional packages in cache-research-requirements.txt. Never calls a
remote getter or writes target memory. Prints metadata, no image or lyric body.
This is a standalone research probe, not a production resource resolver.
"""

import argparse
import ctypes as C
from ctypes import wintypes as W
import struct, time, json, os, hashlib, re
from pathlib import Path
import pefile, capstone

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    "--output", type=Path, default=ROOT / "docs/research/native-artwork-layout.json"
)
args = parser.parse_args()
k = C.WinDLL("kernel32", use_last_error=True)


class ProcessEntry(C.Structure):
    _fields_ = [
        ("size", W.DWORD),
        ("usage", W.DWORD),
        ("pid", W.DWORD),
        ("heap", C.c_size_t),
        ("module", W.DWORD),
        ("threads", W.DWORD),
        ("parent", W.DWORD),
        ("priority", W.LONG),
        ("flags", W.DWORD),
        ("exe", W.WCHAR * 260),
    ]


class Module(C.Structure):
    _fields_ = [
        ("size", W.DWORD),
        ("module_id", W.DWORD),
        ("pid", W.DWORD),
        ("global_usage", W.DWORD),
        ("process_usage", W.DWORD),
        ("base", C.c_void_p),
        ("base_size", W.DWORD),
        ("module", W.HMODULE),
        ("name", W.WCHAR * 256),
        ("path", W.WCHAR * 260),
    ]


class Region(C.Structure):
    _fields_ = [
        ("base", C.c_void_p),
        ("allocation_base", C.c_void_p),
        ("allocation_protect", W.DWORD),
        ("partition", W.WORD),
        ("size", C.c_size_t),
        ("state", W.DWORD),
        ("protect", W.DWORD),
        ("kind", W.DWORD),
    ]


k.CreateToolhelp32Snapshot.argtypes = [W.DWORD, W.DWORD]
k.CreateToolhelp32Snapshot.restype = W.HANDLE
for name, t in [
    ("Process32FirstW", ProcessEntry),
    ("Process32NextW", ProcessEntry),
    ("Module32FirstW", Module),
    ("Module32NextW", Module),
]:
    f = getattr(k, name)
    f.argtypes = [W.HANDLE, C.POINTER(t)]
    f.restype = W.BOOL
k.OpenProcess.argtypes = [W.DWORD, W.BOOL, W.DWORD]
k.OpenProcess.restype = W.HANDLE
k.CloseHandle.argtypes = [W.HANDLE]
k.ReadProcessMemory.argtypes = [
    W.HANDLE,
    C.c_void_p,
    C.c_void_p,
    C.c_size_t,
    C.POINTER(C.c_size_t),
]
k.ReadProcessMemory.restype = W.BOOL
k.VirtualQueryEx.argtypes = [W.HANDLE, C.c_void_p, C.POINTER(Region), C.c_size_t]
k.VirtualQueryEx.restype = C.c_size_t
h = k.CreateToolhelp32Snapshot(2, 0)
p = ProcessEntry(size=C.sizeof(ProcessEntry))
pids = []
try:
    ok = k.Process32FirstW(h, C.byref(p))
    while ok:
        if p.exe.lower() == "applemusic.exe":
            pids.append(p.pid)
        ok = k.Process32NextW(h, C.byref(p))
finally:
    k.CloseHandle(h)
assert len(pids) == 1
h = k.CreateToolhelp32Snapshot(0x18, pids[0])
m = Module(size=C.sizeof(Module))
base = path = None
try:
    ok = k.Module32FirstW(h, C.byref(m))
    while ok:
        if m.name.lower() == "amp.services.dll":
            base = m.base
            path = Path(m.path)
            break
        ok = k.Module32NextW(h, C.byref(m))
finally:
    k.CloseHandle(h)
assert (
    path
    and path.parent.name == "AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa"
)
assert (
    hashlib.sha256(path.read_bytes()).hexdigest()
    == "88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4"
)
h = k.OpenProcess(0x410, False, pids[0])
assert h
read_total = 0


def read(address, size):
    global read_total
    assert address and 0x10000 <= address < 0x7FFFFFFFFFFF and 0 < size <= 1048576
    read_total += size
    assert read_total <= 2 * 1024**3
    buf = C.create_string_buffer(size)
    n = C.c_size_t()
    if not k.ReadProcessMemory(h, address, buf, size, C.byref(n)) or n.value != size:
        raise OSError("read failed")
    return buf.raw


def num(address):
    return struct.unpack("<Q", read(address, 8))[0]


def library_authority_check(db, authority):
    """Bounded header observation, not a general private-library parser."""
    headers = []
    for name in ("Library.musicdb", "Library Preferences.musicdb"):
        file = db.parent / name
        if not file.is_file():
            continue
        before = file.stat()
        with file.open("rb") as source:
            header = source.read(0xA0)
        after = file.stat()
        valid = (
            len(header) == 0xA0
            and header[:4] == b"hfma"
            and struct.unpack_from("<I", header, 4)[0] == 0xA0
        )
        stable = (before.st_size, before.st_mtime_ns) == (
            after.st_size,
            after.st_mtime_ns,
        )
        database_id = struct.unpack_from("<Q", header, 0x30)[0] if valid else None
        headers.append(
            {
                "file": name,
                "header_shape_recognized": valid,
                "file_state_unchanged_during_read": stable,
                "header_sha256": hashlib.sha256(header).hexdigest(),
                "observed_id_offset": "0x30" if valid else None,
                "observed_id_le_u64": database_id,
                "equals_native_uri_authority": valid
                and stable
                and database_id == authority,
                "client_version_text": (
                    header[0x10:0x20]
                    .split(b"\0", 1)[0]
                    .decode("ascii", errors="replace")
                    if valid
                    else None
                ),
            }
        )
    return {"database": db.parent.name, "headers": headers}


def checked_image_hash(path, root):
    if not path.is_file() or not path.resolve().is_relative_to(root.resolve()):
        return None
    if not 0 < path.stat().st_size <= 8 * 1024 * 1024:
        return None
    payload = path.read_bytes()
    if not (
        payload.startswith(b"\xff\xd8\xff") or payload.startswith(b"\x89PNG\r\n\x1a\n")
    ):
        return None
    return hashlib.sha256(payload).hexdigest().upper()


pe = pefile.PE(str(path), fast_load=True)
imagebase = pe.OPTIONAL_HEADER.ImageBase
md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)


def instructions(rva):
    return [
        {"rva": hex(i.address - imagebase), "op": i.mnemonic + " " + i.op_str}
        for i in list(md.disasm(pe.get_data(rva, 100), imagebase + rva))[:18]
    ]


try:
    cursor = 0x10000
    roots = set()
    until = time.monotonic() + 12
    needle = struct.pack("<Q", base + 0xB3BA28)
    scan_complete = False
    while cursor < 0x7FFFFFFFFFFF and time.monotonic() < until:
        r = Region()
        if not k.VirtualQueryEx(h, cursor, C.byref(r), C.sizeof(r)):
            scan_complete = True
            break
        end = r.base + r.size
        if r.kind == 0x20000 and r.state == 0x1000 and r.protect in [4, 8]:
            offset = max(cursor, r.base)
            while offset < end:
                length = min(end - offset, 1048576)
                try:
                    data = read(offset, length)
                    pos = data.find(needle)
                    while pos >= 0:
                        address = offset + pos
                        if address % 8 == 0:
                            try:
                                player = num(address + 8)
                                if num(player) == base + 0xB3B788:
                                    roots.add(address)
                            except OSError:
                                pass
                        pos = data.find(needle, pos + 8)
                except OSError:
                    pass
                offset += length
        cursor = end
    assert scan_complete or cursor >= 0x7FFFFFFFFFFF, "bounded discovery did not finish"
    assert len(roots) == 1, len(roots)
    factory = next(iter(roots))
    player = num(factory + 8)
    item = num(player + 0x28)
    assert num(item) == base + 0xB3BCB8
    descriptor = num(item + 0xA0)
    assert num(descriptor) == base + 0xB0FFD8
    twins = read(descriptor + 0x70, 16)
    wide, narrow = struct.unpack("<QQ", twins)
    ptr = narrow or wide
    length = num(ptr)
    id_length = length
    assert 0 < length <= 32
    song_id = read(ptr + 12, length * (1 if narrow else 2)).decode(
        "utf-8" if narrow else "utf-16-le"
    )
    assert song_id.isdigit()
    queue = num(item + 0x98)
    artwork = num(item + 0xD0)
    result = {
        "scope": "version-gated read-only research",
        "utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "discovery_completed": True,
        "song_id": song_id,
        "queue_id": str(queue),
        "package": path.parent.name,
        "amp_services_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "factory_candidates": len(roots),
        "scanned_bytes": read_total,
        "item_artwork_field": "0xd0",
        "get_artwork_rva": "0x2eaedc",
        "get_artwork_instructions": instructions(0x2EAEDC),
        "artwork_present": bool(artwork),
    }
    if artwork:
        vtable = num(artwork)
        result["artwork_vtable_rva"] = hex(vtable - base)
        assert vtable == base + 0xB11450, "unverified Artwork interface layout"
        methods = []
        names = {10: "get_Format", 12: "get_Height", 14: "get_Width", 16: "get_Uri"}
        for slot, name in names.items():
            pointer = num(vtable + slot * 8)
            rva = pointer - base
            if 0 <= rva < pe.OPTIONAL_HEADER.SizeOfImage:
                methods.append(
                    {
                        "slot": slot,
                        "name": name,
                        "rva": hex(rva),
                        "instructions": instructions(rva),
                    }
                )
        result["candidate_interface_methods"] = methods
        uri = num(artwork + 0x38)
        if uri:
            uri_vtable = num(uri)
            mh = k.CreateToolhelp32Snapshot(0x18, pids[0])
            module = Module(size=C.sizeof(Module))
            modules = []
            try:
                ok = k.Module32FirstW(mh, C.byref(module))
                while ok:
                    modules.append(
                        (
                            module.base,
                            module.base + module.base_size,
                            module.name,
                            module.path,
                        )
                    )
                    ok = k.Module32NextW(mh, C.byref(module))
            finally:
                k.CloseHandle(mh)
            uri_methods = []
            for slot in [6, 7, 8, 11, 13, 16, 17]:
                pointer = num(uri_vtable + slot * 8)
                match = next((m for m in modules if m[0] <= pointer < m[1]), None)
                if match:
                    module_hash = hashlib.sha256(
                        Path(match[3]).read_bytes()
                    ).hexdigest()
                    binary = pefile.PE(match[3], fast_load=True)
                    rva = pointer - match[0]
                    preferred = binary.OPTIONAL_HEADER.ImageBase
                    uri_methods.append(
                        {
                            "slot": slot,
                            "module": match[2],
                            "module_sha256": module_hash,
                            "rva": hex(rva),
                            "instructions": [
                                {
                                    "rva": hex(i.address - preferred),
                                    "op": i.mnemonic + " " + i.op_str,
                                }
                                for i in list(
                                    md.disasm(
                                        binary.get_data(rva, 160), preferred + rva
                                    )
                                )[:24]
                            ],
                        }
                    )
            result["uri_interface_methods"] = uri_methods
            assert any(
                m["slot"] == 16
                and m["module"].lower() == "iertutil.dll"
                and m["module_sha256"]
                == "bb005953b1d8a44c36394662bd16425dacced13e9716b1f3e14b4108e285542a"
                and m["rva"] == "0x41760"
                for m in uri_methods
            ), "unverified system URI layout"
            # Inspect the known system module; no getter is invoked to populate either cache.
            cache_offset = 0x78 if num(uri + 0x78) else 0x80
            cached = num(uri + cache_offset)
            result["uri_cached_hstring_offset"] = hex(cache_offset)
            result["absolute_uri_cached"] = bool(num(uri + 0x80))
            result["raw_uri_cached"] = bool(num(uri + 0x78))
            if cached:
                header = read(cached, 24)
                length = struct.unpack_from("<I", header, 4)[0]
                pointer = struct.unpack_from("<Q", header, 16)[0]
                assert 0 < length <= 8192
                uri_text = read(pointer, length * 2).decode("utf-16-le")
                assert header == read(cached, 24)
                import urllib.parse, sqlite3

                parsed = urllib.parse.urlsplit(uri_text)
                result["cached_native_uri"] = {
                    "scheme": parsed.scheme,
                    "host": parsed.hostname,
                    "sha256_utf8": hashlib.sha256(uri_text.encode()).hexdigest(),
                    "query_present": bool(parsed.query),
                    "path_extension": Path(parsed.path).suffix,
                }
                if parsed.scheme == "amp-artwork-id":
                    assert (
                        not parsed.query and not parsed.fragment
                    ), "unsupported artwork URI suffix"
                    result["native_artwork_uri_path"] = parsed.path

                    numeric_ids = re.findall(
                        r"(\d+)\.(?:pid|dbid)", (parsed.hostname or "") + parsed.path
                    )
                    native_ids = [
                        int(v) if int(v) < 2**63 else int(v) - 2**64
                        for v in numeric_ids
                        if int(v) < 2**64
                    ]
                    result["uri_numeric_components"] = native_ids
                package = next(
                    (Path(os.environ["LOCALAPPDATA"]) / "Packages").glob(
                        "AppleInc.AppleMusic*"
                    )
                )
                dbs = list(
                    (package / "LocalCache/Local/Apple/AMPLibraryAgent").glob(
                        "*/artwork.sqlite"
                    )
                ) + [
                    Path(os.environ["USERPROFILE"])
                    / "Music/Apple Music/Apple Music Library.musiclibrary/artwork.sqlite"
                ]
                authority_match = (
                    re.fullmatch(r"([0-9]+)\.dbid", parsed.hostname or "")
                    if parsed.scheme == "amp-artwork-id"
                    else None
                )
                authority = (
                    int(authority_match[1])
                    if authority_match and int(authority_match[1]) < 2**64
                    else None
                )
                result["library_header_checks"] = [
                    library_authority_check(db, authority) for db in dbs
                ]
                # Observe only this noncredential field; locale is not a storefront.
                preferences = (
                    package
                    / "LocalCache/Roaming/Apple Computer/Preferences/com.apple.amp.mediasharingd.plist"
                )
                if preferences.is_file() and preferences.stat().st_size <= 2 * 1024**2:
                    import plistlib

                    before = preferences.stat()
                    shared_id = plistlib.loads(preferences.read_bytes()).get(
                        "shared-library-id"
                    )
                    after = preferences.stat()
                    result["shared_library_preference_check"] = {
                        "field": "shared-library-id",
                        "id": shared_id if isinstance(shared_id, int) else None,
                        "equals_native_uri_authority": isinstance(shared_id, int)
                        and shared_id == authority,
                        "file_state_unchanged_during_read": (
                            before.st_size,
                            before.st_mtime_ns,
                        )
                        == (after.st_size, after.st_mtime_ns),
                    }
                matches = []
                for db in dbs:
                    with sqlite3.connect(
                        db.as_uri() + "?mode=ro", uri=True, timeout=0.3
                    ) as connection:
                        connection.execute("pragma query_only=ON")
                        connection.execute("pragma trusted_schema=OFF")
                        rows = connection.execute(
                            "select artwork_id from artwork_source where location=?",
                            (uri_text,),
                        ).fetchall()
                        id_rows = []
                        if parsed.scheme == "amp-artwork-id":
                            token = parsed.path.rsplit("/", 1)[-1]
                            candidate_artwork = token.split("_", 1)[0]
                            assert re.fullmatch(
                                r"[0-9A-Fa-f]{8}(?:-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}",
                                candidate_artwork,
                            ), "unsupported artwork token"
                            token_rows = connection.execute(
                                "select artwork_id,size_kind,extension,image_hash,width,height,status from cache_items where artwork_id=?",
                                (candidate_artwork,),
                            ).fetchall()
                            token_checks = []
                            for (
                                aid,
                                sk,
                                ext,
                                expected,
                                width,
                                height,
                                status,
                            ) in token_rows:
                                if (
                                    ext not in ("jpeg", "jpg", "png")
                                    or not isinstance(sk, int)
                                    or not 0 <= sk <= 32
                                ):
                                    continue
                                file = db.parent / "artwork" / f"{aid}_sk{sk}.{ext}"
                                token_checks.append(
                                    {
                                        "size_kind": sk,
                                        "extension": ext,
                                        "width": width,
                                        "height": height,
                                        "status": status,
                                        "file_exists": file.is_file(),
                                        "index_hash_matches": checked_image_hash(
                                            file, db.parent / "artwork"
                                        )
                                        == expected,
                                    }
                                )
                            result.setdefault("uri_artwork_token_lookup", []).append(
                                {
                                    "database": db.parent.name,
                                    "candidate_artwork_id": candidate_artwork,
                                    "matches": token_checks,
                                }
                            )
                            for candidate in native_ids:
                                id_rows.extend(
                                    connection.execute(
                                        "select item_id,source_kind,remote_id,artwork_id from item_to_artwork where item_id=?",
                                        (candidate,),
                                    ).fetchall()
                                )
                        result.setdefault("uri_numeric_cache_lookup", []).append(
                            {"database": db.parent.name, "rows": id_rows}
                        )
                        checks = []
                        for (aid,) in rows:
                            for sk, ext, expected in connection.execute(
                                "select size_kind,extension,image_hash from cache_items where artwork_id=?",
                                (aid,),
                            ):
                                if (
                                    ext not in ("jpeg", "jpg", "png")
                                    or not isinstance(sk, int)
                                    or not 0 <= sk <= 32
                                ):
                                    continue
                                file = db.parent / "artwork" / f"{aid}_sk{sk}.{ext}"
                                checks.append(
                                    {
                                        "file_exists": file.is_file(),
                                        "index_hash_matches": checked_image_hash(
                                            file, db.parent / "artwork"
                                        )
                                        == expected,
                                    }
                                )
                        matches.append(
                            {
                                "database": db.parent.name,
                                "exact_uri_matches": len(rows),
                                "files": checks,
                            }
                        )
                result["native_uri_exact_location_lookup"] = matches
                result["uri_and_cached_hstring_unchanged"] = (
                    num(artwork + 0x38) == uri and num(uri + cache_offset) == cached
                )
    result["native_identity_fields_unchanged"] = (
        num(item + 0xA0) == descriptor
        and read(descriptor + 0x70, 16) == twins
        and num(item + 0x98) == queue
        and num(factory + 8) == player
        and num(ptr) == id_length
        and read(ptr + 12, id_length * (1 if narrow else 2)).decode(
            "utf-8" if narrow else "utf-16-le"
        )
        == song_id
    )
    result["item_pointer_unchanged"] = num(player + 0x28) == item
    result["artwork_pointer_unchanged"] = num(item + 0xD0) == artwork
    result["network_requests_sent"] = False
    result["playback_controls_sent"] = False
    result["target_writes_or_calls"] = False
    Path(args.output).parent.mkdir(parents=True, exist_ok=True)
    Path(args.output).write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {
                key: value
                for key, value in result.items()
                if "methods" not in key and "instructions" not in key
            }
        )
    )
finally:
    k.CloseHandle(h)

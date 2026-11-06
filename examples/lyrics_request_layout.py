"""Read-only, hash-gated evidence for the client's on-demand lyric request path.

No process attach, remote calls, UI automation, HTTP or credential access.
Requires the optional cache-research-requirements.txt dependencies.
"""

import argparse
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
from pathlib import Path
import struct
import xml.etree.ElementTree as ET

import capstone
import pefile

PACKAGE = "AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa"
SHA256 = "88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4"
RANGES = {
    "view_model_requests_when_lyrics_info_missing": (0x48C3CF, 0x48C436),
    "view_model_request_wrapper": (0x47B123, 0x47B156),
    "wrapper_dispatches_player_slot_49": (0x3C85AC, 0x3C85B5),
    "player_slot_49_entry": (0x2D4A74, 0x2D4ABF),
    "now_playing_starts_get_lyrics_coroutine": (0x2D437B, 0x2D4444),
    "get_lyrics_requires_playback_service": (0x2D2AA1, 0x2D2AE9),
    "get_lyrics_sends_command_5028": (0x2D2EBB, 0x2D2EE6),
    "send_requires_existing_media_app_client": (0x2B87A7, 0x2B87E9),
    "send_serializes_command": (0x2B885C, 0x2B8891),
    "command_name_dispatch": (0x972890, 0x9728B2),
    "get_lyrics_command_name": (0x972992, 0x97299A),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        default=Path(__file__).resolve().parents[1]
        / "docs/research/lyrics-demand-layout.json",
    )
    args = parser.parse_args()
    api = C.WinDLL("kernel32").GetPackagePathByFullName
    api.argtypes = [W.LPCWSTR, C.POINTER(W.UINT), W.LPWSTR]
    api.restype = W.LONG
    length = W.UINT()
    assert api(PACKAGE, C.byref(length), None) == 122
    assert 0 < length.value <= 32768
    path = C.create_unicode_buffer(length.value)
    assert api(PACKAGE, C.byref(length), path) == 0
    package = Path(path.value)
    data = (package / "AMP.Services.dll").read_bytes()
    assert hashlib.sha256(data).hexdigest() == SHA256
    pe = pefile.PE(data=data, fast_load=True)
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    md.detail = True
    base = pe.OPTIONAL_HEADER.ImageBase
    slot_49 = struct.unpack("<Q", pe.get_data(0xB3B788 + 49 * 8, 8))[0] - base
    assert slot_49 == 0x2D4A74
    command = 0x13A4
    target = struct.unpack("<I", pe.get_data(0x972AA4 + (command - 0x1388) * 4, 4))[0]
    assert target == 0x972992
    result = {
        "scope": "static evidence only; external request not implemented or live validated",
        "package": PACKAGE,
        "services_sha256": SHA256,
        "slot_49_rva": hex(slot_49),
        "get_lyrics_command": command,
        "command_name_target": hex(target),
        "ranges": {},
    }
    for name, (start, end) in RANGES.items():
        lines = []
        for insn in md.disasm(pe.get_data(start, end - start), base + start):
            row = {
                "rva": hex(insn.address - base),
                "op": insn.mnemonic + " " + insn.op_str,
            }
            for operand in insn.operands:
                if (
                    operand.type == capstone.x86.X86_OP_MEM
                    and operand.mem.base == capstone.x86.X86_REG_RIP
                    and insn.mnemonic == "lea"
                ):
                    rva = insn.address - base + insn.size + operand.mem.disp
                    value = pe.get_data(rva, 180).split(b"\0", 1)[0]
                    if len(value) > 3 and all(32 <= c < 127 for c in value):
                        row["referenced_string"] = value.decode("ascii")
            lines.append(row)
        result["ranges"][name] = lines
    manifest = ET.parse(package / "AppxManifest.xml")
    result["registered_exe_servers"] = [
        {"executable": e.attrib.get("Executable"), "classes": [c.attrib for c in e]}
        for e in manifest.iter()
        if e.tag.endswith("}ExeServer")
    ]
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {"output": str(args.output), "verified": True, "ranges": len(RANGES)}
        )
    )


if __name__ == "__main__":
    main()

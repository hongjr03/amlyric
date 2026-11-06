"""Capture bounded static evidence for Store/Radio artwork cache routing.

Reads the installed client binary and disassembles fixed ranges only after its
SHA-256 matches. No process attach, execution, network or credential access.
"""

import argparse
import hashlib
import json
from pathlib import Path
import ctypes as C
from ctypes import wintypes as W

import capstone
import pefile

PACKAGE = "AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa"
SHA256 = "1fb27b064ae71bbf71ec7e99209dd1b9640e9f042ce6201269e994181afae0c4"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        default=Path(__file__).resolve().parents[1]
        / "docs/research/artwork-store-routing.json",
    )
    args = parser.parse_args()
    api = C.WinDLL("kernel32").GetPackagePathByFullName
    api.argtypes = [W.LPCWSTR, C.POINTER(W.UINT), W.LPWSTR]
    api.restype = W.LONG
    length = W.UINT(0)
    assert api(PACKAGE, C.byref(length), None) == 122
    assert 0 < length.value <= 32768
    path = C.create_unicode_buffer(length.value)
    assert api(PACKAGE, C.byref(length), path) == 0
    source = Path(path.value) / "AMPLibraryAgent.exe"
    data = source.read_bytes()
    assert hashlib.sha256(data).hexdigest() == SHA256
    pe = pefile.PE(data=data, fast_load=True)
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    md.detail = True
    ranges = {
        "store_database_id_constant": (0x51D0F5, 0x51D0FB),
        "store_assigns_database_1": (0x51D204, 0x51D236),
        "radio_assigns_database_2": (0x9B233E, 0x9B238F),
        "database_kind_selects_prefix": (0x4BE6AC, 0x4BE6C0),
        "radio_prefix_and_native_database_id": (0x4BE758, 0x4BE782),
        "store_prefix_and_native_database_id": (0x4BE782, 0x4BE7AA),
        "directory_format_prefix_underscore_database_id": (0x4988D0, 0x498902),
    }
    result = {
        "scope": "static read-only routing evidence; no remote calls",
        "package": PACKAGE,
        "agent_sha256": SHA256,
        "ranges": {},
    }
    for name, (start, end) in ranges.items():
        lines = []
        for insn in md.disasm(
            pe.get_data(start, end - start), pe.OPTIONAL_HEADER.ImageBase + start
        ):
            row = {
                "rva": hex(insn.address - pe.OPTIONAL_HEADER.ImageBase),
                "op": insn.mnemonic + " " + insn.op_str,
            }
            for operand in insn.operands:
                if (
                    operand.type == capstone.x86.X86_OP_MEM
                    and operand.mem.base == capstone.x86.X86_REG_RIP
                    and insn.mnemonic == "lea"
                ):
                    rva = (
                        insn.address
                        - pe.OPTIONAL_HEADER.ImageBase
                        + insn.size
                        + operand.mem.disp
                    )
                    value = pe.get_data(rva, 80).split(b"\0", 1)[0]
                    if len(value) > 3 and all(32 <= c < 127 for c in value):
                        row["referenced_string"] = value.decode("ascii")
            lines.append(row)
        result["ranges"][name] = lines
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {"output": str(args.output), "verified": True, "ranges": len(ranges)}
        )
    )


if __name__ == "__main__":
    main()

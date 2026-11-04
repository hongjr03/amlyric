"""Pair native Apple track snapshots with observed playback clocks.

Default: query an existing output stream's documented WASAPI clock. Optional
--avfoundation: passively observe the application's own CMTime getter calls;
never call that private getter from the probe thread. No playback commands or
PCM reads. A fresh local, uninitialized IAudioClient resolves the documented
GetCurrentPadding implementation; its module hash must match the target.
Apple private ABI is locked to the investigated binary. Device time is NOT
automatically the song timeline. Requires frida from the research requirements.
"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
from pathlib import Path
import time
import uuid

import frida

P = C.c_void_p
H = C.c_long


class GUID(C.Structure):
    _fields_ = [('bytes', C.c_ubyte * 16)]

    def __init__(self, text):
        super().__init__((C.c_ubyte * 16).from_buffer_copy(uuid.UUID(text).bytes_le))


def invoke(obj, slot, types, *args):
    address = C.cast(obj, C.POINTER(C.POINTER(P))).contents[slot]
    return C.WINFUNCTYPE(H, P, *types)(address)(obj, *args)


def check(hr):
    if hr < 0:
        raise OSError(f'HRESULT 0x{hr & 0xffffffff:08X}')


def file_hash(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def resolve_padding_abi():
    """Create an uninitialized audio client locally; never Initialize or Start."""
    ole = C.WinDLL('ole32')
    ole.CoInitializeEx.argtypes = [P, W.DWORD]
    ole.CoInitializeEx.restype = H
    ole.CoCreateInstance.argtypes = [C.POINTER(GUID), P, W.DWORD, C.POINTER(GUID), C.POINTER(P)]
    ole.CoCreateInstance.restype = H
    kernel = C.WinDLL('kernel32')
    kernel.GetModuleHandleExW.argtypes = [W.DWORD, P, C.POINTER(P)]
    kernel.GetModuleHandleExW.restype = W.BOOL
    kernel.GetModuleFileNameW.argtypes = [P, W.LPWSTR, W.DWORD]
    kernel.GetModuleFileNameW.restype = W.DWORD
    check(ole.CoInitializeEx(None, 0))
    enumerator, device, client = P(), P(), P()
    try:
        clsid = GUID('bcde0395-e52f-467c-8e3d-c4579291692e')
        enum_iid = GUID('a95664d2-9614-4f35-a746-de8db63617e6')
        check(ole.CoCreateInstance(C.byref(clsid), None, 1, C.byref(enum_iid), C.byref(enumerator)))
        # IMMDeviceEnumerator::GetDefaultAudioEndpoint(eRender, eMultimedia).
        check(invoke(enumerator, 4, [C.c_int, C.c_int, C.POINTER(P)], 0, 1, C.byref(device)))
        audio_iid = GUID('1cb9ad4c-dbfa-4c32-b178-c2f568a703b2')
        check(invoke(device, 3, [C.POINTER(GUID), W.DWORD, P, C.POINTER(P)],
                     C.byref(audio_iid), 1, None, C.byref(client)))
        address = C.cast(client, C.POINTER(C.POINTER(P))).contents[6]
        module = P()
        if not kernel.GetModuleHandleExW(6, address, C.byref(module)):
            raise C.WinError()
        path = C.create_unicode_buffer(2048)
        if not kernel.GetModuleFileNameW(module, path, len(path)):
            raise C.WinError()
        return {'module': Path(path.value).name, 'path': path.value,
                'sha256': file_hash(path.value), 'rva': address - module.value, 'slot': 6}
    finally:
        for obj in [client, device, enumerator]:
            if obj.value:
                invoke(obj, 2, [])
        ole.CoUninitialize()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--player-pid', type=int, required=True)
    parser.add_argument('--agent-pid', type=int, required=True)
    parser.add_argument('--avfoundation', action='store_true',
                        help='Passively observe application AVCFPlayerItem calls instead of WASAPI clocks')
    parser.add_argument('--samples', type=int, default=120)
    parser.add_argument('--interval', type=float, default=0.05)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if not 1 <= args.samples <= 1200 or not 0.05 <= args.interval <= 1:
        parser.error('samples must be 1..1200; interval must be 0.05..1 second')
    if C.sizeof(P) != 8:
        parser.error('Requires Windows x64 Python')
    abi = None if args.avfoundation else resolve_padding_abi()
    audio_source = 'native_avfoundation_probe.js' if args.avfoundation else 'native_wasapi_probe.js'
    sessions, scripts = [], []
    args.output.parent.mkdir(parents=True, exist_ok=True)
    # Exclusive creation avoids accidentally overwriting an earlier experiment.
    with args.output.open('x', encoding='utf-8') as output:
        def emit(row):
            output.write(json.dumps(row, ensure_ascii=False) + '\n')
            output.flush()
        try:
            for pid, source in [(args.player_pid, 'native_player_probe.js'),
                                (args.agent_pid, audio_source)]:
                session = frida.attach(pid)
                sessions.append(session)
                script = session.create_script(Path(__file__).with_name(source).read_text(encoding='utf-8'))
                scripts.append(script)
                script.on('message', lambda message, _data: emit({'event': 'script_message', 'message': message}))
                script.load()
            player, audio = scripts
            player_description = player.exports_sync.describe()
            audio_description = audio.exports_sync.describe()
            if (player_description['architecture'] != 'x64' or
                    file_hash(player_description['module_path']) !=
                    '993c758adf6f4f68abe931a86d2647b69c3c8dd404f9717eb924b8d732c8c597'):
                raise RuntimeError('Unverified Apple Music binary/architecture')
            expected_audio_hash = ('4da41b3c9c2ceaf2c911bd44a2de0fd02be32a66fc4a23f21bb0cb58d1d5deb6'
                                   if args.avfoundation else abi['sha256'])
            if (audio_description['architecture'] != 'x64' or
                    file_hash(audio_description['module_path']) != expected_audio_hash):
                raise RuntimeError('Unverified target audio module')
            emit({'event': 'probe_start', 'audio_abi': abi,
                  'native': player.exports_sync.start(),
                  'audio': audio.exports_sync.start() if args.avfoundation else audio.exports_sync.start(abi['rva'])})
            for index in range(args.samples):
                before = time.perf_counter_ns()
                native = player.exports_sync.sample()
                clock = audio.exports_sync.sample()
                after = time.perf_counter_ns()
                emit({'event': 'paired_snapshot', 'host_before_ns': before, 'host_after_ns': after,
                      'native': native, 'audio': clock})
                if index + 1 < args.samples:
                    time.sleep(args.interval)
            print(f'Captured {args.samples} paired snapshots to {args.output}')
        finally:
            errors = []
            for script in reversed(scripts):
                for cleanup in [lambda: script.exports_sync.stop(), script.unload]:
                    try:
                        cleanup()
                    except Exception as error:
                        errors.append(str(error))
            for session in reversed(sessions):
                try:
                    session.detach()
                except Exception as error:
                    errors.append(str(error))
            if errors:
                emit({'event': 'cleanup_errors', 'errors': errors})
                raise RuntimeError('Probe cleanup reported errors: ' + '; '.join(errors))


if __name__ == '__main__':
    main()

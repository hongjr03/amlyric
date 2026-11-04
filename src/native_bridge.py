"""Historical Frida Player bridge, retained for isolated research tests only.

The application embeds native_memory.py instead; do not use this to work around
source failures. JSON on stdin/stdout only.

No media-engine getters, hooks, playback controls, credentials or log payloads.
A failed private read disables that PID until it exits. Unknown binaries never
receive private calls. EOF unloads the script and detaches the session.
"""
import hashlib
import json
from pathlib import Path
import sys

PROFILES = {
    'AppleInc.AppleMusicWin_1.1540.23042.0_x64__nzyj5cx40ttqa': '993c758adf6f4f68abe931a86d2647b69c3c8dd404f9717eb924b8d732c8c597',
    'AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa': '88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4',
}


def serve(source, requests, emit, device):
    session = script = None
    current_pid = blocked_pid = None
    block_reason = 'native_read_failed'

    def detach():
        nonlocal session, script, current_pid
        if script is not None:
            try: script.exports_sync.stop()
            except Exception: pass
            try: script.unload()
            except Exception: pass
        if session is not None:
            try: session.detach()
            except Exception: pass
        session = script = current_pid = None

    try:
        for request in requests:
            if request.strip() == 'stop': break
            if request.strip() != 'sample': continue
            try:
                processes = [p for p in device.enumerate_processes() if p.name.lower() == 'applemusic.exe']
                if len(processes) != 1:
                    detach()
                    if not processes: blocked_pid = None
                    emit({'kind': 'unavailable', 'reason': 'no_unique_client'})
                    continue
                pid = processes[0].pid
                if pid == blocked_pid:
                    emit({'kind': 'unavailable', 'reason': block_reason})
                    continue
                if current_pid != pid:
                    detach()
                    current_pid = pid
                    session = device.attach(pid)
                    script = session.create_script(source)
                    script.load()
                    description = script.exports_sync.describe()
                    path = Path(description['module_path'])
                    expected = PROFILES.get(path.parent.name)
                    if description['architecture'] != 'x64' or not expected or hashlib.sha256(path.read_bytes()).hexdigest() != expected:
                        blocked_pid, block_reason = pid, 'unsupported_version'
                        detach()
                        emit({'kind': 'unavailable', 'reason': block_reason})
                        continue
                    sample = script.exports_sync.start(True)
                else:
                    sample = script.exports_sync.sample(True)
                if sample is None:
                    emit({'kind': 'transition'})
                else:
                    emit({'kind': 'snapshot', 'snapshot': sample})
            except Exception:
                blocked_pid, block_reason = current_pid, 'native_read_failed'
                detach()
                emit({'kind': 'unavailable', 'reason': block_reason})
    finally:
        detach()


def main():
    emit = lambda frame: print(json.dumps(frame, ensure_ascii=False), flush=True)
    try:
        import frida
    except ImportError:
        emit({'kind': 'unavailable', 'reason': 'missing_frida'})
        return
    source = json.loads(sys.stdin.readline())
    serve(source, sys.stdin, emit, frida.get_local_device())


if __name__ == '__main__':
    main()

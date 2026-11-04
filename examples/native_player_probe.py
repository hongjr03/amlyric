"""Attach a temporary getter-only diagnostic to the running Apple Music process.

Requires `frida` in Python's import path. Does not change playback, install a
Inspected private ABI profiles: Apple Music 1.1540.23042.0 and 1.1792.39682.0 x64
for the Player probe. Legacy --engine observer remains limited to 1.1540.
Binary hashes are checked before private calls.
"""
import argparse
import hashlib
import json
from pathlib import Path
import time

import frida

parser = argparse.ArgumentParser()
parser.add_argument('--pid', type=int, required=True)
parser.add_argument('--engine', action='store_true', help='Observe AVFoundation clock getters in AMPLibraryAgent')
parser.add_argument('--samples', type=int, default=8)
parser.add_argument('--interval', type=float, default=0.25)
args = parser.parse_args()
if not 1 <= args.samples <= 240 or not 0.05 <= args.interval <= 2:
    parser.error('samples must be 1..240; interval must be 0.05..2 seconds')

# Hashes are from the exact binaries whose WinMD/ABI was inspected. The script
# reports a path before making any private-interface calls or installing hooks.
expected_hashes = ({
    '4da41b3c9c2ceaf2c911bd44a2de0fd02be32a66fc4a23f21bb0cb58d1d5deb6',
} if args.engine else {
    '993c758adf6f4f68abe931a86d2647b69c3c8dd404f9717eb924b8d732c8c597',
    '88bd4325f9b9878d8fd83f14cc3a0ba393ec5e46260dd859768b5807644f5ce4',
})
session = frida.attach(args.pid)
script = None
loaded = False
try:
    source = (Path(__file__).with_name('native_engine_probe.js') if args.engine
              else Path(__file__).resolve().parent.parent/'src'/'native_player.js')
    script = session.create_script(source.read_text(encoding='utf-8'))
    def message(data, _binary):
        print(json.dumps(data.get('payload', data), ensure_ascii=False), flush=True)
    script.on('message', message)
    script.load()
    loaded = True
    description = script.exports_sync.describe()
    actual_hash = hashlib.sha256(Path(description['module_path']).read_bytes()).hexdigest()
    if description['architecture'] != 'x64' or actual_hash not in expected_hashes:
        raise RuntimeError('Unverified native binary/architecture; refusing private ABI calls')
    print(json.dumps(script.exports_sync.start(), ensure_ascii=False), flush=True)
    for _ in range(args.samples - 1):
        time.sleep(args.interval)
        print(json.dumps(script.exports_sync.sample(), ensure_ascii=False), flush=True)
finally:
    try:
        if loaded:
            script.exports_sync.stop()
    finally:
        try:
            if script is not None:
                script.unload()
        finally:
            session.detach()

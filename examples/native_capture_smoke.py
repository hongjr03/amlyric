"""Exercise the native clock capture ABI in a disposable helper, never Apple Music.

The fake getter runs on the helper's main thread via ctypes, matching the x64
implicit CMTime result-buffer ABI. Check records, unload, then verify the process
is still responsive. Requires frida; no playback or audio device access.
"""
import ctypes as C
import json
from pathlib import Path
import subprocess
import sys
import time

import frida


def main():
    helper = r'''
import ctypes as C,json,sys,os
class Time(C.Structure):
    _fields_=[('value',C.c_int64),('scale',C.c_int32),('flags',C.c_uint32),('epoch',C.c_int64)]
CALL=C.WINFUNCTYPE(None,C.POINTER(Time),C.c_void_p)
@CALL
def fake(output,item):
    output.contents.value=123456789
    output.contents.scale=10000000
    output.contents.flags=1
    output.contents.epoch=7
print(json.dumps({'address':C.cast(fake,C.c_void_p).value,'pid':os.getpid()}),flush=True)
for line in sys.stdin:
    if line.strip()=='ping': print('pong',flush=True)
    elif line.strip()=='generate':
        for _ in range(12):
            out=Time();fake(C.byref(out),C.c_void_p(0x1234))
        print('generated',flush=True)
    elif line.strip()=='exit': break
'''
    child = subprocess.Popen([sys.executable, '-u', '-c', helper], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    session, script = None, None
    try:
        description=json.loads(child.stdout.readline());address=description['address']
        session = frida.attach(description['pid'])
        source = Path(__file__).with_name('native_clock_capture.js').read_text(encoding='utf-8')
        source += '\nconst observer=createTimeObserver(ptr("' + hex(address) + '"));\n'
        source += 'rpc.exports.sample=()=>observer.sample();rpc.exports.stop=()=>observer.stop();\n'
        script = session.create_script(source)
        errors = []
        script.on('message', lambda message, _data: errors.append(message) if message.get('type') == 'error' else None)
        script.load()
        if errors:
            raise RuntimeError(json.dumps(errors))
        child.stdin.write('generate\n'); child.stdin.flush()
        assert child.stdout.readline().strip() == 'generated'
        result = script.exports_sync.sample()
        rows = result['records']
        assert len(rows) == 12, result
        assert all(r['value'] == '123456789' and r['timescale'] == 10000000 and
                   r['epoch'] == '7' and r['item'] == '0x1234' and
                   int(r['after_qpc']) >= int(r['before_qpc']) for r in rows), result
        assert script.exports_sync.sample()['records'] == []
        script.exports_sync.stop(); script.unload(); script = None
        session.detach(); session = None
        child.stdin.write('ping\ngenerate\nexit\n'); child.stdin.flush()
        after = child.communicate(timeout=5)
        assert child.returncode == 0 and after[0].splitlines() == ['pong', 'generated'], after
        print(json.dumps({'event': 'native_capture_smoke', 'pass': True,
                          'records': len(rows), 'helper_exit': child.returncode,
                          'responsive_after_detach': True}))
    finally:
        if script is not None:
            for cleanup in [lambda: script.exports_sync.stop(), script.unload]:
                try:
                    cleanup()
                except Exception:
                    pass
        if session is not None:
            try:
                session.detach()
            except Exception:
                pass
        if child.poll() is None:
            child.kill(); child.wait(timeout=5)


if __name__ == '__main__':
    main()

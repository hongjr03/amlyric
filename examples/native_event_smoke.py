"""Validate passive HSTRING event capture in a disposable local process."""
import json
from pathlib import Path
import subprocess
import sys
import frida


def main():
    helper=r'''
import ctypes as C,json,sys,os
P=C.c_void_p
b=C.WinDLL('combase');b.WindowsCreateString.argtypes=[C.c_wchar_p,C.c_uint32,C.POINTER(P)];b.WindowsDeleteString.argtypes=[P]
CALL=C.WINFUNCTYPE(C.c_long,P,C.c_uint32,P)
k=C.WinDLL('kernel32');k.VirtualAlloc.argtypes=[P,C.c_size_t,C.c_uint32,C.c_uint32];k.VirtualAlloc.restype=P
address=k.VirtualAlloc(None,4096,0x3000,0x40);assert address
# Native test entry with ample executable padding.
C.memmove(address,b'\x90'*16+b'\x31\xc0\xc3'+b'\x90'*64,83)
event=CALL(address)
print(json.dumps({'address':address,'pid':os.getpid()}),flush=True)
for line in sys.stdin:
    if line.strip()=='generate':
        text=json.dumps({'time':{'currentTime':1.25},'nowPlaying':{'adamId':'123','playQueueItemID':42},'privateToken':'DO_NOT_EMIT'})
        string=P();assert b.WindowsCreateString(text,len(text),C.byref(string))==0
        event(None,7,string);b.WindowsDeleteString(string);print('generated',flush=True)
    elif line.strip()=='ping':print('pong',flush=True)
    elif line.strip()=='exit':break
'''
    child=subprocess.Popen([sys.executable,'-u','-c',helper],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    session=script=None
    try:
        description=json.loads(child.stdout.readline());address=description['address']
        session=frida.attach(description['pid'])
        source=Path(__file__).with_name('native_event_capture.js').read_text(encoding='utf-8')
        source+='\nconst observer=createPlaybackEventObserver(ptr("'+hex(address)+'"));\nrpc.exports={sample:()=>observer.sample(),stop:()=>observer.stop()};\n'
        script=session.create_script(source);errors=[]
        script.on('message',lambda m,_b:errors.append(m) if m.get('type')=='error' else None)
        script.load()
        if errors:raise RuntimeError(json.dumps(errors))
        child.stdin.write('generate\n');child.stdin.flush();assert child.stdout.readline().strip()=='generated'
        result=script.exports_sync.sample();rows=result['records'];assert len(rows)==1,result
        assert rows[0]['fields']=={'time.currentTime':1.25,'nowPlaying.adamId':'123','nowPlaying.playQueueItemID':42},result
        assert 'DO_NOT_EMIT' not in json.dumps(result)
        script.exports_sync.stop();script.unload();script=None;session.detach();session=None
        child.stdin.write('ping\nexit\n');child.stdin.flush();out,err=child.communicate(timeout=3)
        assert child.returncode==0 and out.strip()=='pong',(out,err)
        print(json.dumps({'event':'native_event_smoke','pass':True,'records':len(rows),'raw_values_filtered':True,'responsive_after_detach':True}))
    finally:
        if script:
            for cleanup in [lambda:script.exports_sync.stop(),script.unload]:
                try:cleanup()
                except Exception:pass
        if session:
            try:session.detach()
            except Exception:pass
        if child.poll() is None:child.kill();child.wait(timeout=3)


if __name__=='__main__':main()

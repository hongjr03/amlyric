"""External COM activation and playback-event experiment.

Uses Apple's proxy DLL copied to a temporary directory, with process-local
registration. Optional Setup/Cleanup applies only to this observer's own PID.
Never calls MediaAppStarting, agent commands, or playback controls.
"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
import os
import queue
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

P=C.c_void_p
H=C.c_long
_callback_lifetimes=[]
class GUID(C.Structure):
    _fields_=[('bytes',C.c_ubyte*16)]
    def __init__(self,text):
        super().__init__((C.c_ubyte*16).from_buffer_copy(uuid.UUID(text).bytes_le))


def call(obj,slot,types,*args):
    address=C.cast(obj,C.POINTER(C.POINTER(P))).contents[slot]
    return C.WINFUNCTYPE(H,P,*types)(address)(obj,*args)


def release(obj):
    if obj.value:call(obj,2,[])


def run(install, proxy_directory, observe_seconds=0, setup_client=False):
    ole=C.WinDLL('ole32')
    ole.CoInitializeEx.argtypes=[P,W.DWORD];ole.CoInitializeEx.restype=H
    ole.CoCreateInstance.argtypes=[C.POINTER(GUID),P,W.DWORD,C.POINTER(GUID),C.POINTER(P)];ole.CoCreateInstance.restype=H
    ole.CoRegisterClassObject.argtypes=[C.POINTER(GUID),P,W.DWORD,W.DWORD,C.POINTER(W.DWORD)];ole.CoRegisterClassObject.restype=H
    ole.CoRegisterPSClsid.argtypes=[C.POINTER(GUID),C.POINTER(GUID)];ole.CoRegisterPSClsid.restype=H
    ole.CoRevokeClassObject.argtypes=[W.DWORD];ole.CoRevokeClassObject.restype=H
    result={'install':str(install),'actions':[]}
    def record(name,hr):
        result['actions'].append({'action':name,'hresult':f'0x{hr&0xffffffff:08x}'})
        return hr>=0
    if not record('CoInitializeEx',ole.CoInitializeEx(None,0)):return result
    factory,obj,library=P(),P(),P();cookie=W.DWORD();did_setup=False
    try:
        source=install/'AMPLibraryAgent.Proxies.dll'
        result['proxy_sha256']=hashlib.sha256(source.read_bytes()).hexdigest()
        if (C.sizeof(P)!=8 or install.name!='AppleInc.AppleMusicWin_1.1792.39682.0_x64__nzyj5cx40ttqa' or
                result['proxy_sha256']!='aff1ec7a01f13bf560c9f77ee47e11ac074713ea42ffa76b28056cf13742e7e7'):
            raise RuntimeError('Unverified COM proxy ABI; refusing activation')
        if proxy_directory:
            proxy_path=proxy_directory/source.name
            shutil.copy2(source,proxy_path)
            dll=C.WinDLL(str(proxy_path))
            get=dll.DllGetClassObject
            get.argtypes=[C.POINTER(GUID),C.POINTER(GUID),C.POINTER(P)];get.restype=H
            clsid_proxy=GUID('f707a913-e0ce-4fd4-bce3-425dd153285b')
            ips=GUID('d5f569d0-593b-101a-b569-08002b2dbf7a')
            if not record('DllGetClassObject_IPSFactoryBuffer',get(C.byref(clsid_proxy),C.byref(ips),C.byref(factory))):return result
            if not record('CoRegisterClassObject_inproc',ole.CoRegisterClassObject(C.byref(clsid_proxy),factory,1,1,C.byref(cookie))):return result
            iid=GUID('f707a913-e0ce-4fd4-bce3-425dd153285b')
            if not record('CoRegisterPSClsid_library',ole.CoRegisterPSClsid(C.byref(iid),C.byref(clsid_proxy))):return result
            server=GUID('68e7097c-f969-4006-aac3-95115f0ed1c4')
            unknown=GUID('00000000-0000-0000-c000-000000000046')
            if not record('CoCreateInstance_IUnknown',ole.CoCreateInstance(C.byref(server),None,4,C.byref(unknown),C.byref(obj))):return result
            if not record('QueryInterface_IAMPLibrary',call(obj,0,[C.POINTER(GUID),C.POINTER(P)],C.byref(iid),C.byref(library))):return result
            if setup_client:
                agent_pid=C.c_uint32();status=C.c_int32()
                hr=call(library,9,[C.c_uint32,C.POINTER(C.c_uint32),C.POINTER(C.c_int32)],
                        os.getpid(),C.byref(agent_pid),C.byref(status))
                record('Setup_own_process',hr)
                result['setup']={'status':status.value,'agent_pid':agent_pid.value}
                did_setup=hr>=0 and status.value==0
            state=C.c_int32()
            if record('get_State',call(library,8,[C.POINTER(C.c_int32)],C.byref(state))):result['state']=state.value
            client=C.c_uint32()
            if record('get_ClientID',call(library,20,[C.POINTER(C.c_uint32)],C.byref(client))):result['client_id']=client.value
            if observe_seconds:
                result['events']=observe(library,ole,clsid_proxy,observe_seconds,record)
            return result
    finally:
        if did_setup:
            status=C.c_int32()
            record('Cleanup_own_process',call(library,10,[C.c_uint32,C.POINTER(C.c_int32)],os.getpid(),C.byref(status)))
            result['cleanup_status']=status.value
        release(library);release(obj)
        if cookie.value:record('CoRevokeClassObject',ole.CoRevokeClassObject(cookie))
        release(factory)
        ole.CoUninitialize()


def observe(library,ole,proxy_clsid,seconds,record):
    delegate_iid=GUID('f0e209be-7fb1-5e1e-9879-b622ae7cca41')
    if not record('CoRegisterPSClsid_PlaybackEventDelegate',ole.CoRegisterPSClsid(C.byref(delegate_iid),C.byref(proxy_clsid))):return {'subscribed':False}
    QI=C.WINFUNCTYPE(H,P,C.POINTER(GUID),C.POINTER(P))
    REF=C.WINFUNCTYPE(W.ULONG,P)
    INVOKE=C.WINFUNCTYPE(H,P,C.c_uint32,P)
    class Vtable(C.Structure):_fields_=[('query',QI),('addref',REF),('release',REF),('invoke',INVOKE)]
    class Delegate(C.Structure):_fields_=[('vtable',C.POINTER(Vtable))]
    accepted={uuid.UUID(s).bytes_le for s in ['00000000-0000-0000-c000-000000000046',
              'f0e209be-7fb1-5e1e-9879-b622ae7cca41','94ea2b94-e9cc-49e0-c0ff-ee64ca8f5b90']}
    refs=1
    messages=queue.Queue(maxsize=32)
    counters={'received':0,'dropped':0,'callback_errors':0}
    combase=C.WinDLL('combase')
    combase.WindowsGetStringRawBuffer.argtypes=[P,C.POINTER(C.c_uint32)]
    combase.WindowsGetStringRawBuffer.restype=P
    @QI
    def query(this,iid,out):
        nonlocal refs
        if bytes(iid.contents.bytes) in accepted:out[0]=this;refs+=1;return 0
        out[0]=None;return -2147467262
    @REF
    def addref(_this):
        nonlocal refs
        refs+=1;return refs
    @REF
    def release_ref(_this):
        nonlocal refs
        refs-=1;return refs
    @INVOKE
    def invoke(_this,source,payload):
        try:
            length=C.c_uint32();address=combase.WindowsGetStringRawBuffer(payload,C.byref(length))
            if length.value>262144:counters['dropped']+=1;return 0
            text=C.wstring_at(address,length.value) if address else ''
            counters['received']+=1
            try:messages.put_nowait((source,text,time.perf_counter_ns()))
            except queue.Full:counters['dropped']+=1
        except Exception:counters['callback_errors']+=1
        return 0
    vtable=Vtable(query,addref,release_ref,invoke);delegate=Delegate(C.pointer(vtable));token=C.c_int64()
    _callback_lifetimes.append((delegate,vtable,query,addref,release_ref,invoke))
    if not record('add_PlaybackEventHandler',call(library,30,[P,C.POINTER(C.c_int64)],C.byref(delegate),C.byref(token))):return {'subscribed':False,**counters}
    events=[]
    try:
        until=time.monotonic()+seconds
        while time.monotonic()<until:
            try:source,text,received=messages.get(timeout=.1)
            except queue.Empty:continue
            try:
                payload=json.loads(text)
                events.append({'source':source,'received_ns':received,'utf16_length':len(text),
                               'top_keys':list(payload) if isinstance(payload,dict) else None,
                               'fields':select_fields(payload)})
            except json.JSONDecodeError:events.append({'source':source,'received_ns':received,'utf16_length':len(text),'json':False})
    finally:
        record('remove_PlaybackEventHandler',call(library,31,[C.c_int64],token))
    return {'subscribed':True,**counters,'samples':events}


def select_fields(value,path='',depth=0):
    fields={}
    if depth>6:return fields
    if isinstance(value,dict):
        for key,child in value.items():
            location=path+'.'+key if path else key
            if key.lower() in {'adamid','songid','playqueueitemid','currenttime','duration','isplaying','ispaused','playrate'} and isinstance(child,(str,int,float,bool)):
                if not isinstance(child,str) or len(child)<=80:fields[location]=child
            elif isinstance(child,(dict,list)):fields.update(select_fields(child,location,depth+1))
    elif isinstance(value,list):
        for index,child in enumerate(value[:8]):fields.update(select_fields(child,path+f'[{index}]',depth+1))
    return fields


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('install',type=Path)
    parser.add_argument('--worker-dir',type=Path,help=argparse.SUPPRESS)
    parser.add_argument('--observe-seconds',type=int,default=0)
    parser.add_argument('--setup-client',action='store_true',help='Set up and clean up only this observer process connection')
    args=parser.parse_args()
    if not 0<=args.observe_seconds<=15:parser.error('observe-seconds must be 0..15')
    if args.worker_dir:
        print(json.dumps(run(args.install,args.worker_dir,args.observe_seconds,args.setup_client),ensure_ascii=False,indent=2))
    else:
        with tempfile.TemporaryDirectory(prefix='amlyric-com-proxy-') as temp:
            command=[sys.executable,str(Path(__file__).resolve()),str(args.install),
                     '--worker-dir',temp,'--observe-seconds',str(args.observe_seconds)]
            if args.setup_client:command.append('--setup-client')
            worker=subprocess.run(command,capture_output=True,text=True,encoding='utf-8',timeout=12+args.observe_seconds)
            print(worker.stdout,end='')
            if worker.stderr:print(worker.stderr,file=sys.stderr,end='')
            if worker.returncode:raise SystemExit(worker.returncode)


if __name__=='__main__':main()

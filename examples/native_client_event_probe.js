// Version-locked passive observation of the existing client's playback IPC.
// ABI derived from WinMD delegate Invoke(uint32,HSTRING), RTTI vtable, disassembly.
// Requires native_event_capture.js concatenated first; host checks DLL SHA256.
'use strict';
const services=Process.getModuleByName('AMP.Services.dll');
let capture=null;
function describe(){return {architecture:Process.arch,module_path:services.path};}
function start(){
    if(capture)throw Error('Already observing');
    if(Process.arch!=='x64'||!services.path.includes('AppleInc.AppleMusicWin_1.1792.39682.0_x64__'))
        throw Error('Unverified playback event ABI');
    const qpf=new NativeFunction(Process.getModuleByName('kernel32.dll').getExportByName('QueryPerformanceFrequency'),'int',['pointer']);
    const frequency=Memory.alloc(8);if(!qpf(frequency))throw Error('QPF failed');
    capture=createPlaybackEventObserver(services.base.add(0x1ac768));
    return {event:'native_passive_attached',mode:'client-ipc',pid:Process.id,qpc_frequency:frequency.readS64().toString()};
}
function sample(){return {...capture.sample(true),event:'native_passive_sample'};}
function stop(){if(capture){capture.stop();capture=null;}return {event:'native_passive_stopped'};}
rpc.exports={describe,start,sample,stop};

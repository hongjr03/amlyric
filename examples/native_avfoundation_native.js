// Passive wrapper for native_clock_capture.js (concatenated by the controller).
// No media getter calls, CF retention, or JavaScript callbacks on media threads.
'use strict';
const avModule=Process.getModuleByName('AVFoundationCF.dll');
let capture=null;
function describe(){return {architecture:Process.arch,module_path:avModule.path};}
function start(){
    if(capture)throw Error('Already observing');
    const verified=avModule.path.includes('AppleInc.AppleMusicWin_1.1540.23042.0_x64__')||
        avModule.path.includes('AppleInc.AppleMusicWin_1.1792.39682.0_x64__');
    if(Process.arch!=='x64'||!verified)
        throw Error('Unverified Apple ABI');
    const frequency=Memory.alloc(8);
    const query=new NativeFunction(Process.getModuleByName('kernel32.dll').getExportByName('QueryPerformanceFrequency'),'int',['pointer']);
    if(!query(frequency))throw Error('QPF failed');
    capture=createTimeObserver(avModule.getExportByName('AVCFPlayerItemGetCurrentTime'));
    return {event:'native_passive_attached',pid:Process.id,qpc_frequency:frequency.readS64().toString()};
}
function sample(){
    if(!capture)throw Error('Not observing');
    const result=capture.sample();
    for(const row of result.records){
        const module=Process.findModuleByAddress(ptr(row.caller));
        row.caller_module=module?.name||null;
        row.caller_rva=module?ptr(row.caller).sub(module.base).toString():null;
    }
    return {event:'native_passive_sample',...result};
}
function stop(){if(capture){capture.stop();capture=null;}return {event:'native_passive_stopped'};}
rpc.exports={describe,start,sample,stop};

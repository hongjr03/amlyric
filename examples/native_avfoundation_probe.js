// Passive observation of the AVCFPlayerItem actually queried by the application.
// Do not call its getter from the Frida worker: a direct-call experiment returned
// a native system error. Preserve the client's original calling thread instead.
// No playback control, CF object retention, PCM reads, or credential access.
'use strict';
let hook=null,observedCalls=0,last=new Map();
const av=Process.getModuleByName('AVFoundationCF.dll');
const kernel=Process.getModuleByName('kernel32.dll');
const qpc=new NativeFunction(kernel.getExportByName('QueryPerformanceCounter'),'int',['pointer']);
const qpf=new NativeFunction(kernel.getExportByName('QueryPerformanceFrequency'),'int',['pointer']);
function ticks(){const out=Memory.alloc(8);if(!qpc(out))throw Error('QPC failed');return out.readS64().toString();}
function describe(){return {architecture:Process.arch,module_path:av.path};}
function start(){
    if(hook)throw Error('Already observing');
    if(Process.arch!=='x64'||!av.path.includes('AppleInc.AppleMusicWin_1.1540.23042.0_x64__'))
        throw Error('Unverified Apple ABI');
    hook=Interceptor.attach(av.getExportByName('AVCFPlayerItemGetCurrentTime'),{
        // Windows x64: implicit first argument is a 24-byte CMTime result buffer.
        onEnter(args){this.output=args[0];this.item=args[1].toString();this.before=ticks();},
        onLeave(){
            observedCalls++;
            try{
                const out=this.output,value=out.readS64().toString(),timescale=out.add(8).readS32();
                const flags=out.add(12).readU32(),frequency=Memory.alloc(8);
                if(!qpf(frequency))throw Error('QPF failed');
                const row={item:this.item,value,timescale,flags,epoch:out.add(16).readS64().toString(),
                    engine_seconds:timescale>0&&(flags&1)&&!(flags&28)?Number(value)/timescale:null,
                    before_qpc:this.before,after_qpc:ticks(),qpc_frequency:frequency.readS64().toString(),
                    observed_unix_ms:Date.now(),sequence:observedCalls};
                // Bounded diagnostics; old entries can outlive the application item,
                // so keys are opaque labels only and must never be dereferenced.
                if(!last.has(this.item)&&last.size>=8)last.delete(last.keys().next().value);
                last.set(this.item,row);
            }catch(error){send({event:'avfoundation_observe_error',error:String(error)});}
        }
    });
    return {event:'avfoundation_observer_attached',pid:Process.id,mode:'passive'};
}
function sample(){return {event:'avfoundation_clock_snapshot',mode:'passive',observed_calls:observedCalls,clocks:[...last.values()]};}
function stop(){if(hook){hook.detach();hook=null;}last.clear();}
rpc.exports={describe,start,sample,stop};

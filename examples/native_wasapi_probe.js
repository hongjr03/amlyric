// Research only: observe an existing WASAPI client and read its audio clock.
// Caller must verify AUDIOSES binary hash and ABI before start(). No PCM reads,
// stream initialization/control, or persistent hooks. Device time is NOT song time.
'use strict';
let hook = null;
let clients = new Map();
let calls = 0;
const pointerSize = Process.pointerSize;
function method(object, slot, result, types, args) {
    const address = object.readPointer().add(slot * pointerSize).readPointer();
    return new NativeFunction(address, result, ['pointer', ...types])(object, ...args);
}
function iid(text) {
    const b = text.replaceAll('-', '').match(/../g).map(x => parseInt(x, 16));
    const out = Memory.alloc(16);
    out.writeByteArray([b[3],b[2],b[1],b[0],b[5],b[4],b[7],b[6],...b.slice(8)]);
    return out;
}
function release(p) { if (p && !p.isNull()) method(p, 2, 'uint', [], []); }
function hrcheck(hr) { if (hr < 0) throw Error('HRESULT 0x' + (hr >>> 0).toString(16)); }
function describe() {
    const m = Process.getModuleByName('AUDIOSES.DLL');
    return {architecture:Process.arch, module_path:m.path};
}
function start(rva) {
    if (hook) throw Error('Already observing');
    const m = Process.getModuleByName('AUDIOSES.DLL');
    hook = Interceptor.attach(m.base.add(rva), {
        onEnter(args) {
            calls++;
            const object = args[0], key = object.toString();
            if (!clients.has(key) && clients.size < 8) {
                method(object, 1, 'uint', [], []);
                clients.set(key, {object,clock:null,frequency:null});
            }
        }
    });
    return {event:'wasapi_observer_attached', pid:Process.id};
}
function sample() {
    const rows = [];
    for (const [key, client] of clients) {
        try {
            if (client.clock === null) {
                const out = Memory.alloc(pointerSize);out.writePointer(ptr(0));
                hrcheck(method(client.object,14,'int',['pointer','pointer'],[
                    iid('cd63314f-3fba-4a1b-812c-ef96358728e7'),out]));
                client.clock=out.readPointer();
                const frequency=Memory.alloc(8);
                hrcheck(method(client.clock,3,'int',['pointer'],[frequency]));
                client.frequency=frequency.readU64().toString();
            }
            const position=Memory.alloc(8),qpc=Memory.alloc(8);
            const before=Date.now();
            const hr=method(client.clock,4,'int',['pointer','pointer'],[position,qpc]);
            hrcheck(hr);
            rows.push({client:key,frequency:client.frequency,position:position.readU64().toString(),
                device_seconds:Number(position.readU64().toString())/Number(client.frequency),
                qpc_100ns:qpc.readU64().toString(),hresult:hr,
                before_unix_ms:before,after_unix_ms:Date.now()});
        } catch(error) { rows.push({client:key,error:String(error)}); }
    }
    return {event:'wasapi_clock_snapshot',get_padding_calls:calls,clocks:rows};
}
function stop() {
    if (hook) {hook.detach();hook=null;}
    for(const client of clients.values()) {release(client.clock);release(client.object);}
    clients.clear();
}
rpc.exports={describe,start,sample,stop};

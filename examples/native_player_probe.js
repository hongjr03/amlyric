// Diagnostic getter calls only. Interface IDs and slots come from AMP.Services.winmd.
'use strict';
const PS = Process.pointerSize;
const combase = Process.getModuleByName('combase.dll');
const makeString = new NativeFunction(combase.getExportByName('WindowsCreateString'), 'int', ['pointer', 'uint', 'pointer']);
const rawString = new NativeFunction(combase.getExportByName('WindowsGetStringRawBuffer'), 'pointer', ['pointer', 'pointer']);
const deleteString = new NativeFunction(combase.getExportByName('WindowsDeleteString'), 'int', ['pointer']);
function checked(hr, what) {
    if (hr < 0) throw new Error(what + ': 0x' + (hr >>> 0).toString(16));
}
function call(object, slot, types, args, ret = 'int') {
    const fn = object.readPointer().add(slot * PS).readPointer();
    return new NativeFunction(fn, ret, ['pointer', ...types])(object, ...args);
}
function guid(hex) {
    const bytes = hex.replaceAll('-', '').match(/../g).map(x => parseInt(x, 16));
    const le = [bytes[3],bytes[2],bytes[1],bytes[0],bytes[5],bytes[4],bytes[7],bytes[6],...bytes.slice(8)];
    const out = Memory.alloc(16); out.writeByteArray(le); return out;
}
function qi(object, iid) {
    const out = Memory.alloc(PS); out.writePointer(ptr(0));
    checked(call(object, 0, ['pointer','pointer'], [guid(iid), out]), 'QueryInterface');
    return out.readPointer();
}
function release(object) { if (object && !object.isNull()) call(object, 2, [], [], 'uint'); }
function objectGet(object, slot) {
    const out = Memory.alloc(PS); out.writePointer(ptr(0));
    checked(call(object, slot, ['pointer'], [out]), 'getter slot ' + slot);
    return out.readPointer();
}
function textGet(object, slot) {
    const h = objectGet(object, slot);
    const len = Memory.alloc(4); len.writeU32(0);
    const data = rawString(h, len);
    const text = data.isNull() ? '' : data.readUtf16String(len.readU32());
    deleteString(h); return text;
}
function numericGet(object, slot, kind) {
    const out = Memory.alloc(8); out.writeU64(0);
    checked(call(object, slot, ['pointer'], [out]), 'numeric getter slot ' + slot);
    if (kind === 'boolean') return out.readU8() !== 0;
    if (kind === 'int32') return out.readS32();
    if (kind === 'double') return out.readDouble();
    return out.readS64().toString();
}
let player = null;
let descriptorAdamSlot = null;
function init() {
    const dll = Process.getModuleByName('AMP.Services.dll');
    const version1=dll.path.includes('AppleInc.AppleMusicWin_1.1540.23042.0_x64__');
    const version2=dll.path.includes('AppleInc.AppleMusicWin_1.1792.39682.0_x64__');
    if (Process.arch !== 'x64' || !(version1||version2)) {
        throw new Error('Unverified Apple Music version/architecture; refusing ABI calls');
    }
    // Re-inspected WinMD: IsConcert was inserted before AdamId in 1.1792.
    descriptorAdamSlot=version2?21:20;
    const text = 'AMP.Services.Player';
    const name = Memory.alloc(PS); name.writePointer(ptr(0));
    checked(makeString(Memory.allocUtf16String(text), text.length, name), 'WindowsCreateString');
    const out = Memory.alloc(PS); out.writePointer(ptr(0));
    const factoryFn = new NativeFunction(dll.getExportByName('DllGetActivationFactory'), 'int', ['pointer','pointer']);
    let factory = null, statics = null;
    try {
        checked(factoryFn(name.readPointer(), out), 'DllGetActivationFactory');
        factory = out.readPointer();
        statics = qi(factory, '34d100f9-0f0a-5980-8f04-7af57fdb29b0');
        player = objectGet(statics, 6);
        if (player.isNull()) throw new Error('Player.Current returned null');
        send({event:'attached', pid:Process.id, services_path:dll.path});
    } finally { release(statics); release(factory); deleteString(name.readPointer()); }
}
function snapshot() {
    const item = objectGet(player,6), state = objectGet(player,7);
    let driven = null, descriptor = null, lyrics = null;
    try {
        const result = {event:'native_snapshot', received_unix_ms:Date.now(), item_present:!item.isNull()};
        if (!state.isNull()) {
            result.playing = numericGet(state,25,'boolean');
            result.paused = numericGet(state,24,'boolean');
            result.target_rate = numericGet(state,19,'double');
        }
        if (!item.isNull()) {
            result.title = textGet(item,19);
            result.artist = textGet(item,7);
            result.album = textGet(item,8);
            result.position_100ns = numericGet(item,30,'int64');
            result.duration_100ns = numericGet(item,31,'int64');
            result.position_ms = Number(result.position_100ns) / 10000;
            result.duration_ms = Number(result.duration_100ns) / 10000;
            result.play_queue_item_id = numericGet(item,45,'int64');
            driven = qi(item,'0db3eb30-b156-5201-ac4a-1326648c307b');
            descriptor = objectGet(driven,6);
            if (!descriptor.isNull()) {
                result.adam_id = textGet(descriptor,descriptorAdamSlot);
                result.canonical_id = textGet(descriptor,descriptorAdamSlot+1);
                result.has_catalog_identifiers = numericGet(descriptor,6,'boolean');
            }
            lyrics = objectGet(item,46);
            result.lyrics_present = !lyrics.isNull();
            if (!lyrics.isNull()) {
                result.lyrics_state = numericGet(lyrics,6,'int32');
                result.lyrics_source = numericGet(lyrics,7,'int32');
                result.have_lyrics = numericGet(lyrics,12,'boolean');
                const ttml = textGet(lyrics,14);
                result.ttml = {utf16_length:ttml.length,timed_spans:(ttml.match(/<span\b[^>]*\bbegin=/g)||[]).length,
                    timing:(ttml.match(/itunes:timing="([^"]+)"/)||[])[1]||null};
            }
        }
        return result;
    } finally { release(lyrics);release(descriptor);release(driven);release(item);release(state); }
}
rpc.exports = {
    describe() {
        return {architecture: Process.arch, module_path: Process.getModuleByName('AMP.Services.dll').path};
    },
    start() { init(); return snapshot(); },
    sample() { return snapshot(); },
    stop() { release(player);player=null; }
};

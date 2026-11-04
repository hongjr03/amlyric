// Observe the existing AVFoundation clock getter calls in AMPLibraryAgent.
// No playback control, audio access, or credential access. Hooks last only for
// the diagnostic session and are removed by stop()/script unload.
'use strict';
let hooks = [];
let counts = {};
let last = {};
const clockGetters = ['AVCFPlayerGetCurrentTime', 'AVCFPlayerItemGetCurrentTime'];
function removeHooks() {
    for (const hook of hooks) hook.detach();
    hooks = [];
}
rpc.exports = {
    describe() {
        return {architecture: Process.arch, module_path: Process.getModuleByName('AVFoundationCF.dll').path};
    },
    start() {
        const mod = Process.getModuleByName('AVFoundationCF.dll');
        if (Process.arch !== 'x64' || !mod.path.includes('AppleInc.AppleMusicWin_1.1540.23042.0_x64__')) {
            throw new Error('Unverified Apple Music version/architecture; refusing ABI instrumentation');
        }
        try {
            for (const name of clockGetters) {
                counts[name] = 0;
                const address = mod.getExportByName(name);
                // Verified Windows x64 ABI: CMTime is 24 bytes, returned through
                // an implicit first output-buffer argument; player/item is second.
                hooks.push(Interceptor.attach(address, {
                    onEnter(args) { this.output = args[0]; },
                    onLeave() {
                        counts[name]++;
                        try {
                            const value = this.output.readS64().toString();
                            const scale = this.output.add(8).readS32();
                            const flags = this.output.add(12).readU32();
                            const epoch = this.output.add(16).readS64().toString();
                            const time = {value, timescale:scale, flags, epoch,
                                seconds:scale > 0 && (flags & 1) ? Number(value) / scale : null,
                                received_unix_ms:Date.now()};
                            last[name] = time;
                            if (counts[name] <= 8 || counts[name] % 100 === 0) {
                                send({event:'engine_time_observed', getter:name, ...time});
                            }
                        } catch (error) {
                            send({event:'engine_time_read_error', getter:name, message:String(error)});
                        }
                    }
                }));
            }
        } catch (error) { removeHooks(); throw error; }
        return {event:'engine_observer_attached', pid:Process.id, getters:clockGetters};
    },
    sample() { return {event:'engine_observer_summary', counts:{...counts}, last:{...last}}; },
    stop() { removeHooks(); }
};

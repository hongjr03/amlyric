// Shared passive CMTime collector. Media-thread callbacks run entirely in C.
// Writable state lives in externally allocated memory (CModule globals are RO).
function createTimeObserver(address) {
    const capacity = 512, stride = 64;
    const counter = Memory.alloc(4); counter.writeS32(0);
    const records = Memory.alloc(capacity * stride);
    const kernel = Process.getModuleByName('kernel32.dll');
    const native = new CModule(`
#include <gum/guminterceptor.h>
#include <glib.h>
extern volatile gint counter;
extern unsigned char records[];
extern int QueryPerformanceCounter(gint64 *value);
extern unsigned int GetCurrentThreadId(void);
typedef struct { gint64 value; gint32 scale; guint32 flags; gint64 epoch; } CMTime;
typedef struct { CMTime *output; void *item; gint64 before; } Invocation;
typedef struct {
    volatile gint sequence;
    guint32 thread;
    guint64 item;
    gint64 value;
    gint32 scale;
    guint32 flags;
    gint64 epoch;
    gint64 before;
    gint64 after;
    guint64 caller;
} Record;
typedef char record_size_must_be_64[(sizeof(Record) == 64) ? 1 : -1];
void on_enter(GumInvocationContext *ic) {
    Invocation *inv = gum_invocation_context_get_listener_invocation_data(ic, sizeof(Invocation));
    inv->output = gum_invocation_context_get_nth_argument(ic, 0);
    inv->item = gum_invocation_context_get_nth_argument(ic, 1);
    QueryPerformanceCounter(&inv->before);
}
void on_leave(GumInvocationContext *ic) {
    Invocation *inv = gum_invocation_context_get_listener_invocation_data(ic, sizeof(Invocation));
    if (inv->output == NULL) return;
    gint index = g_atomic_int_add(&counter, 1);
    Record *record = (Record *)(records + ((guint32)index % 512) * 64);
    record->sequence = 0;
    record->thread = GetCurrentThreadId();
    record->item = (guint64)inv->item;
    record->value = inv->output->value;
    record->scale = inv->output->scale;
    record->flags = inv->output->flags;
    record->epoch = inv->output->epoch;
    record->before = inv->before;
    QueryPerformanceCounter(&record->after);
    record->caller = (guint64)gum_invocation_context_get_return_address(ic);
    g_atomic_int_add(&record->sequence, index + 1);
}
`, {counter, records,
        QueryPerformanceCounter:kernel.getExportByName('QueryPerformanceCounter'),
        GetCurrentThreadId:kernel.getExportByName('GetCurrentThreadId')});
    const hook = Interceptor.attach(address, {onEnter:native.on_enter,onLeave:native.on_leave});
    let consumed = 0;
    return {
        sample() {
            const total = counter.readS32(), rows = [];
            for (let index = Math.max(consumed, total-capacity); index < total; index++) {
                const record = records.add((index%capacity)*stride), expected=index+1;
                if(record.readS32()!==expected)continue;
                const scale=record.add(24).readS32(),flags=record.add(28).readU32();
                const value=record.add(16).readS64().toString();
                const row={sequence:expected,thread:record.add(4).readU32(),item:record.add(8).readPointer().toString(),
                    value,timescale:scale,flags,epoch:record.add(32).readS64().toString(),
                    before_qpc:record.add(40).readS64().toString(),after_qpc:record.add(48).readS64().toString(),
                    caller:record.add(56).readPointer().toString(),
                    engine_seconds:scale>0&&(flags&1)&&!(flags&28)?Number(value)/scale:null};
                if(record.readS32()===expected)rows.push(row);
            }
            const dropped=Math.max(0,total-consumed-capacity);
            // A writer may be in progress. Do not skip its slot forever.
            consumed=rows.length?rows[rows.length-1].sequence:consumed;
            return {observed_calls:total,records:rows,dropped_records:dropped};
        },
        stop(){hook.detach();},
        // Keep CModule and all external memory alive while the listener exists.
        native,counter,records
    };
}

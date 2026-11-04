// Passive Windows HSTRING event capture. C callbacks only copy existing data;
// JSON processing occurs on the probe worker and raw payloads are never emitted.
function createPlaybackEventObserver(address) {
    const capacity=16,stride=65568,units=32768;
    const counter=Memory.alloc(4);counter.writeS32(0);
    const records=Memory.alloc(capacity*stride);
    const native=new CModule(`
#include <gum/guminterceptor.h>
#include <glib.h>
extern volatile gint counter;
extern unsigned char records[];
extern const guint16 *WindowsGetStringRawBuffer(void *string, guint32 *length);
extern int QueryPerformanceCounter(gint64 *value);
extern unsigned int GetCurrentThreadId(void);
typedef struct {
    volatile gint sequence;
    guint32 event_id;
    gint64 qpc;
    guint32 length;
    guint32 truncated;
    guint32 thread;
    guint32 reserved;
    guint16 text[32768];
} Event;
typedef char event_size_must_match[(sizeof(Event)==65568)?1:-1];
void on_enter(GumInvocationContext *ic) {
    guint32 length=0;
    const guint16 *text=WindowsGetStringRawBuffer(gum_invocation_context_get_nth_argument(ic,2),&length);
    gint index=g_atomic_int_add(&counter,1);
    Event *event=(Event *)(records+((guint32)index%16)*65568);
    event->sequence=0;
    event->event_id=(guint32)(guintptr)gum_invocation_context_get_nth_argument(ic,1);
    QueryPerformanceCounter(&event->qpc);
    event->length=length>32768?32768:length;
    event->truncated=length>32768;
    event->thread=GetCurrentThreadId();
    for(guint32 n=0;n<event->length;n++)event->text[n]=text[n];
    g_atomic_int_add(&event->sequence,index+1);
}
`,{counter,records,
        WindowsGetStringRawBuffer:Process.getModuleByName('combase.dll').getExportByName('WindowsGetStringRawBuffer'),
        QueryPerformanceCounter:Process.getModuleByName('kernel32.dll').getExportByName('QueryPerformanceCounter'),
        GetCurrentThreadId:Process.getModuleByName('kernel32.dll').getExportByName('GetCurrentThreadId')});
    const hook=Interceptor.attach(address,{onEnter:native.on_enter});
    const allowed=new Set(['adamid','songid','playqueueitemid','currenttime','duration',
        'isplaying','ispaused','playrate','targetplayrate','rate','playerid','playerkind']);
    function summarize(value,path='',depth=0,result={fields:{},shape:[]}) {
        if(depth>6||result.shape.length>100)return result;
        if(value&&typeof value==='object') {
            for(const [key,child] of Object.entries(value).slice(0,64)) {
                const location=path?path+'.'+key:key;
                result.shape.push({path:location,type:Array.isArray(child)?'array':typeof child});
                const normalized=key.toLowerCase().replaceAll('-','').replaceAll('_','');
                if(allowed.has(normalized)&&['string','number','boolean'].includes(typeof child)&&String(child).length<=80)
                    result.fields[location]=child;
                else if(child&&typeof child==='object')summarize(child,location,depth+1,result);
            }
        }
        return result;
    }
    let consumed=0;
    return {
        sample(includeRaw=false){
            const total=counter.readS32(),rows=[];
            for(let n=Math.max(consumed,total-capacity);n<total;n++){
                const r=records.add((n%capacity)*stride),sequence=n+1;
                if(r.readS32()!==sequence)continue;
                const length=r.add(16).readU32(),truncated=r.add(20).readU32()!==0;
                const row={sequence,event_id:r.add(4).readU32(),qpc:r.add(8).readS64().toString(),
                    utf16_length:length,truncated,thread:r.add(24).readU32()};
                if(!truncated){
                    try{const payload=JSON.parse(r.add(32).readUtf16String(length));Object.assign(row,summarize(payload));row.json=true;}
                    catch(error){row.json=false;}
                }
                if(includeRaw&&!truncated)row.raw_payload=r.add(32).readUtf16String(length);
                if(r.readS32()===sequence)rows.push(row);
            }
            const dropped=Math.max(0,total-consumed-capacity);
            if(rows.length)consumed=rows[rows.length-1].sequence;
            return {event:'playback_ipc_events',observed_calls:total,records:rows,dropped_records:dropped};
        },
        stop(){hook.detach();},native,counter,records
    };
}

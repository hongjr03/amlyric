//! M0 probe for the AMPLibraryAgent COM/WinRT channel.
//!
//! Read-only research tool: it activates the agent's own out-of-process class
//! object, registers as a library client, subscribes to playback events and
//! prints what arrives. No target memory access, no UI automation, no playback
//! control, no agent commands.
//!
//! The ABI comes from metadata shipped with the client: `AMP.Core.winmd`
//! describes `AMP.Core.AMPMusicLibrary : IAMPLibrary` (47 methods) and the two
//! playback delegates; `AppxManifest.xml` publishes the interface IIDs and the
//! proxy/stub class id.
//!
//! The agent accepts exactly one media app per kind. Calling `MediaAppStarting`
//! while Apple Music is running returns `{err = 9039}` ("attempt to start a
//! second instance"), and a probe that dies without reaching `Cleanup` can leave
//! the agent refusing the real UI. This tool therefore never calls
//! `MediaAppStarting` and never calls the async media-app operations; it only
//! registers a library client and releases it with `Cleanup`.
//!
//! Run: `cargo run --example agent_ipc -- --seconds 30`
#![allow(clippy::missing_safety_doc)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{FARPROC, HMODULE, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance,
    CoInitializeEx, CoRegisterClassObject, CoRegisterPSClsid, CoRevokeClassObject, CoUninitialize,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCSTR, PWSTR};

// From AppxManifest.xml `windows.activatableClass.proxyStub`.
const CLSID_PROXY_STUB: GUID = GUID::from_u128(0xf707a913_e0ce_4fd4_bce3_425dd153285b);
const IID_IPS_FACTORY_BUFFER: GUID = GUID::from_u128(0xd5f569d0_593b_101a_b569_08002b2dbf7a);
const IID_IAMPLIBRARY: GUID = GUID::from_u128(0xf707a913_e0ce_4fd4_bce3_425dd153285b);
const IID_PLAYBACK_EVENT_DELEGATE: GUID = GUID::from_u128(0xf0e209be_7fb1_5e1e_9879_b622ae7cca41);
const IID_PLAYBACK_EVENT_WITH_CALLBACK: GUID =
    GUID::from_u128(0xc153db3c_a412_5a70_a8f9_55ef31878ee3);
const IID_IINSPECTABLE: GUID = GUID::from_u128(0xaf86e2e0_b12d_4c6a_9c5a_d7aa65101e90);
const IID_IAGILEOBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);

/// WinRT class id the running agent registers; equals the `IAMPMusicLibrary`
/// interface id published in the manifest.
const CLSID_LIBRARY_SERVER: GUID = GUID::from_u128(0x68e7097c_f969_4006_aac3_95115f0ed1c4);

/// `IInspectable` occupies slots 0..6 of every WinRT vtable, so the interface
/// method at `IAMPLibrary` index `i` lives at slot `6 + i`.
const SLOT_BASE: usize = 6;

const E_POINTER: HRESULT = HRESULT(0x80004003u32 as i32);
const E_NOINTERFACE: HRESULT = HRESULT(0x80004002u32 as i32);
const E_FAIL: HRESULT = HRESULT(0x80004005u32 as i32);

#[derive(serde::Serialize)]
struct Report {
    install: String,
    services_sha256: String,
    agent_sha256: String,
    steps: Vec<Step>,
    events: Vec<Event>,
}

#[derive(serde::Serialize)]
struct Step {
    action: &'static str,
    hr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
}

#[derive(Clone, serde::Serialize)]
struct Event {
    callback: bool,
    event: u32,
    request: u32,
    at_ms: u128,
    utf16_len: usize,
    format: &'static str,
    text: String,
}

fn record(steps: &mut Vec<Step>, action: &'static str, hr: HRESULT, value: Option<String>) -> bool {
    let ok = hr.is_ok();
    eprintln!(
        "  {action}: 0x{:08x}{}",
        hr.0,
        value
            .as_deref()
            .map(|v| format!("  {v}"))
            .unwrap_or_default()
    );
    steps.push(Step {
        action,
        hr: format!("0x{:08x}", hr.0),
        value,
    });
    ok
}

unsafe fn vfn<T>(object: *mut c_void, slot: usize) -> T {
    unsafe {
        let vtable = *(object as *mut *const usize);
        let entry = *vtable.add(slot);
        std::mem::transmute_copy::<usize, T>(&entry)
    }
}

/// Takes ownership of an out-parameter `HSTRING`.
unsafe fn take_hstring(raw: *mut c_void) -> String {
    if raw.is_null() {
        return String::new();
    }
    let text: HSTRING = unsafe { std::mem::transmute(raw) };
    text.to_string_lossy()
}

/// Reads a borrowed in-parameter `HSTRING` without releasing it.
unsafe fn borrow_hstring(raw: *mut c_void) -> String {
    if raw.is_null() {
        return String::new();
    }
    let text: HSTRING = unsafe { std::mem::transmute(raw) };
    let owned = text.to_string_lossy();
    std::mem::forget(text);
    owned
}

fn get_hstring(library: *mut c_void, index: usize) -> (HRESULT, String) {
    type Call = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let mut raw: *mut c_void = std::ptr::null_mut();
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    let hr = unsafe { call(library, &mut raw) };
    (hr, unsafe { take_hstring(raw) })
}

fn get_u32(library: *mut c_void, index: usize) -> (HRESULT, u32) {
    type Call = unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT;
    let mut value = 0u32;
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    let hr = unsafe { call(library, &mut value) };
    (hr, value)
}

fn get_i32(library: *mut c_void, index: usize) -> (HRESULT, i32) {
    type Call = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    let mut value = 0i32;
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    let hr = unsafe { call(library, &mut value) };
    (hr, value)
}

fn get_bool(library: *mut c_void, index: usize) -> (HRESULT, bool) {
    type Call = unsafe extern "system" fn(*mut c_void, *mut u8) -> HRESULT;
    let mut value = 0u8;
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    let hr = unsafe { call(library, &mut value) };
    (hr, value != 0)
}

/// `Setup(uint32, uint32&) -> int32`
fn setup(library: *mut c_void, caller: u32) -> (HRESULT, u32, i32) {
    type Call = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut i32) -> HRESULT;
    let mut agent_pid = 0u32;
    let mut status = -1i32;
    let call: Call = unsafe { vfn(library, SLOT_BASE + 3) };
    let hr = unsafe { call(library, caller, &mut agent_pid, &mut status) };
    (hr, agent_pid, status)
}

/// `Cleanup(uint32) -> int32`
fn cleanup(library: *mut c_void, caller: u32) -> (HRESULT, i32) {
    type Call = unsafe extern "system" fn(*mut c_void, u32, *mut i32) -> HRESULT;
    let mut status = -1i32;
    let call: Call = unsafe { vfn(library, SLOT_BASE + 4) };
    let hr = unsafe { call(library, caller, &mut status) };
    (hr, status)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct RegisterClientResult {
    client_id: u32,
    _pad0: u32,
    persistent_machine_id: u64,
    status: i32,
    _pad1: i32,
}

/// `RegisterLibraryClient(string, uint32) -> RegisterClientResult` (synchronous)
fn register_library_client(
    library: *mut c_void,
    name: &str,
    pid: u32,
) -> (HRESULT, Option<RegisterClientResult>) {
    type Call = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        u32,
        *mut RegisterClientResult,
    ) -> HRESULT;
    let name = HSTRING::from(name);
    let name_raw: *mut c_void = unsafe { std::mem::transmute_copy(&name) };
    let mut result = RegisterClientResult::default();
    let call: Call = unsafe { vfn(library, SLOT_BASE + 17) };
    let hr = unsafe { call(library, name_raw, pid, &mut result) };
    (hr, hr.is_ok().then_some(result))
}

fn add_playback_handler(
    library: *mut c_void,
    index: usize,
    handler: *mut c_void,
) -> (HRESULT, i64) {
    type Call = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> HRESULT;
    let mut token = 0i64;
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    let hr = unsafe { call(library, handler, &mut token) };
    (hr, token)
}

fn remove_playback_handler(library: *mut c_void, index: usize, token: i64) -> HRESULT {
    type Call = unsafe extern "system" fn(*mut c_void, i64) -> HRESULT;
    let call: Call = unsafe { vfn(library, SLOT_BASE + index) };
    unsafe { call(library, token) }
}

// ---------------------------------------------------------------------------
// Playback event delegates
// ---------------------------------------------------------------------------

#[repr(C)]
struct Delegate {
    vtable: *const c_void,
    refs: AtomicU32,
    callback: bool,
    sender: mpsc::Sender<Event>,
    started: Instant,
}

#[repr(C)]
struct VtablePlain {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_iids: unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut GUID) -> HRESULT,
    get_runtime_class_name: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_trust_level: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
    invoke: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct VtableWithCallback {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_iids: unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut GUID) -> HRESULT,
    get_runtime_class_name: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_trust_level: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
    invoke: unsafe extern "system" fn(*mut c_void, u32, u32, *mut c_void) -> HRESULT,
}

fn describe(text: &str) -> &'static str {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        "json"
    } else if trimmed.starts_with("bplist") {
        "binary_plist"
    } else if trimmed.starts_with('<') {
        "xml"
    } else {
        "text"
    }
}

fn emit(this: *mut c_void, event: u32, request: u32, payload: *mut c_void) {
    let delegate = unsafe { &*(this as *const Delegate) };
    let text = unsafe { borrow_hstring(payload) };
    let sample: String = text.chars().take(600).collect();
    let _ = delegate.sender.send(Event {
        callback: delegate.callback,
        event,
        request,
        at_ms: delegate.started.elapsed().as_millis(),
        utf16_len: text.encode_utf16().count(),
        format: describe(&text),
        text: sample,
    });
}

unsafe extern "system" fn delegate_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let wanted = unsafe { *iid };
    let accepted = wanted == IID_IUNKNOWN
        || wanted == IID_IINSPECTABLE
        || wanted == IID_IAGILEOBJECT
        || wanted == IID_PLAYBACK_EVENT_DELEGATE
        || wanted == IID_PLAYBACK_EVENT_WITH_CALLBACK;
    if accepted {
        let delegate = unsafe { &*(this as *const Delegate) };
        delegate.refs.fetch_add(1, Ordering::SeqCst);
        unsafe { *out = this };
        S_OK
    } else {
        unsafe { *out = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn delegate_add_ref(this: *mut c_void) -> u32 {
    unsafe { &*(this as *const Delegate) }
        .refs
        .fetch_add(1, Ordering::SeqCst)
        + 1
}

unsafe extern "system" fn delegate_release(this: *mut c_void) -> u32 {
    let delegate = unsafe { &*(this as *const Delegate) };
    let remaining = delegate.refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if remaining == 0 {
        unsafe { drop(Box::from_raw(this as *mut Delegate)) };
    }
    remaining
}

unsafe extern "system" fn delegate_get_iids(
    _this: *mut c_void,
    count: *mut u32,
    iids: *mut *mut GUID,
) -> HRESULT {
    if !count.is_null() {
        unsafe { *count = 0 };
    }
    if !iids.is_null() {
        unsafe { *iids = std::ptr::null_mut() };
    }
    S_OK
}

unsafe extern "system" fn delegate_get_runtime_class_name(
    _this: *mut c_void,
    name: *mut *mut c_void,
) -> HRESULT {
    if !name.is_null() {
        unsafe { *name = std::ptr::null_mut() };
    }
    S_OK
}

unsafe extern "system" fn delegate_get_trust_level(_this: *mut c_void, level: *mut i32) -> HRESULT {
    if !level.is_null() {
        unsafe { *level = 0 };
    }
    S_OK
}

unsafe extern "system" fn plain_invoke(
    this: *mut c_void,
    event: u32,
    payload: *mut c_void,
) -> HRESULT {
    emit(this, event, 0, payload);
    S_OK
}

unsafe extern "system" fn callback_invoke(
    this: *mut c_void,
    request: u32,
    event: u32,
    payload: *mut c_void,
) -> HRESULT {
    emit(this, event, request, payload);
    S_OK
}

static VTABLE_PLAIN: VtablePlain = VtablePlain {
    query_interface: delegate_query_interface,
    add_ref: delegate_add_ref,
    release: delegate_release,
    get_iids: delegate_get_iids,
    get_runtime_class_name: delegate_get_runtime_class_name,
    get_trust_level: delegate_get_trust_level,
    invoke: plain_invoke,
};

static VTABLE_CALLBACK: VtableWithCallback = VtableWithCallback {
    query_interface: delegate_query_interface,
    add_ref: delegate_add_ref,
    release: delegate_release,
    get_iids: delegate_get_iids,
    get_runtime_class_name: delegate_get_runtime_class_name,
    get_trust_level: delegate_get_trust_level,
    invoke: callback_invoke,
};

fn make_delegate(callback: bool, sender: mpsc::Sender<Event>, started: Instant) -> *mut c_void {
    let vtable = if callback {
        &VTABLE_CALLBACK as *const VtableWithCallback as *const c_void
    } else {
        &VTABLE_PLAIN as *const VtablePlain as *const c_void
    };
    Box::into_raw(Box::new(Delegate {
        vtable,
        refs: AtomicU32::new(1),
        callback,
        sender,
        started,
    })) as *mut c_void
}

// ---------------------------------------------------------------------------

/// Locates the running media agent and the package directory it was loaded
/// from. Listing `C:\Program Files\WindowsApps` is denied, so the image path
/// of the live process is the reliable source.
fn agent_process() -> Option<(u32, std::path::PathBuf)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if name.eq_ignore_ascii_case("AMPLibraryAgent.exe") {
                found = Some(entry.th32ProcessID);
                break;
            }
            if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    let pid = found?;

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(process) };
    if !ok {
        return None;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
    let install = path.parent()?.to_path_buf();
    Some((pid, install))
}

fn sha256(path: &std::path::Path) -> String {
    std::fs::read(path)
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
        .unwrap_or_default()
}

fn main() {
    let mut seconds = 20u64;
    let mut subscribe_callback = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seconds" => seconds = args.next().and_then(|v| v.parse().ok()).unwrap_or(20),
            "--callback" => subscribe_callback = true,
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    let (agent_pid, install) = match agent_process() {
        Some(found) => found,
        None => {
            eprintln!("AMPLibraryAgent.exe is not running");
            std::process::exit(1);
        }
    };
    eprintln!("agent pid {agent_pid} from {}", install.display());
    let mut steps = Vec::new();
    let events =
        unsafe { run(&install, seconds, subscribe_callback, &mut steps) }.unwrap_or_default();
    let report = Report {
        install: install.display().to_string(),
        services_sha256: sha256(&install.join("AMP.Services.dll")),
        agent_sha256: sha256(&install.join("AMPLibraryAgent.exe")),
        steps,
        events,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
}

unsafe fn run(
    install: &std::path::Path,
    seconds: u64,
    subscribe_callback: bool,
    steps: &mut Vec<Step>,
) -> Result<Vec<Event>, ()> {
    let proxy_source = install.join("AMPLibraryAgent.Proxies.dll");
    let temp = std::env::temp_dir().join(format!("amlyric-agent-ipc-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp);
    let proxy = temp.join("AMPLibraryAgent.Proxies.dll");
    if let Err(error) = std::fs::copy(&proxy_source, &proxy) {
        record(steps, "stage proxy stub", E_FAIL, Some(error.to_string()));
        return Err(());
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if !record(steps, "CoInitializeEx(MTA)", hr, None) {
            return Err(());
        }

        let module: HMODULE =
            match LoadLibraryW(&HSTRING::from(proxy.as_os_str().to_string_lossy().as_ref())) {
                Ok(module) => module,
                Err(error) => {
                    record(steps, "LoadLibrary(proxy)", error.code(), None);
                    CoUninitialize();
                    return Err(());
                }
            };
        record(steps, "LoadLibrary(proxy)", S_OK, None);

        type DllGetClassObject =
            unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
        let entry = GetProcAddress(module, PCSTR(c"DllGetClassObject".as_ptr().cast()));
        let Some(get_class_object) =
            std::mem::transmute::<FARPROC, Option<DllGetClassObject>>(entry)
        else {
            record(steps, "GetProcAddress(DllGetClassObject)", E_FAIL, None);
            CoUninitialize();
            return Err(());
        };

        let mut factory: *mut c_void = std::ptr::null_mut();
        let hr = get_class_object(&CLSID_PROXY_STUB, &IID_IPS_FACTORY_BUFFER, &mut factory);
        if !record(steps, "DllGetClassObject(IPSFactoryBuffer)", hr, None) {
            CoUninitialize();
            return Err(());
        }
        let factory_unknown = IUnknown::from_raw(factory);

        let registration = match CoRegisterClassObject(
            &CLSID_PROXY_STUB,
            &factory_unknown,
            CLSCTX_INPROC_SERVER,
            REGCLS_MULTIPLEUSE,
        ) {
            Ok(cookie) => {
                record(steps, "CoRegisterClassObject(proxy)", S_OK, None);
                cookie
            }
            Err(error) => {
                record(steps, "CoRegisterClassObject(proxy)", error.code(), None);
                CoUninitialize();
                return Err(());
            }
        };

        for (name, iid) in [
            ("IAMPLibrary", IID_IAMPLIBRARY),
            ("PlaybackEventDelegate", IID_PLAYBACK_EVENT_DELEGATE),
            (
                "PlaybackEventWithCallback",
                IID_PLAYBACK_EVENT_WITH_CALLBACK,
            ),
        ] {
            let hr = CoRegisterPSClsid(&iid, &CLSID_PROXY_STUB)
                .map(|_| S_OK)
                .unwrap_or_else(|e| e.code());
            record(steps, "CoRegisterPSClsid", hr, Some(name.to_string()));
        }

        let server: IUnknown = match CoCreateInstance(
            &CLSID_LIBRARY_SERVER,
            None::<&IUnknown>,
            CLSCTX_LOCAL_SERVER,
        ) {
            Ok(server) => {
                record(steps, "CoCreateInstance(AMPMusicLibrary)", S_OK, None);
                server
            }
            Err(error) => {
                record(
                    steps,
                    "CoCreateInstance(AMPMusicLibrary)",
                    error.code(),
                    None,
                );
                let _ = CoRevokeClassObject(registration);
                CoUninitialize();
                return Err(());
            }
        };

        let mut library: *mut c_void = std::ptr::null_mut();
        let query: unsafe extern "system" fn(
            *mut c_void,
            *const GUID,
            *mut *mut c_void,
        ) -> HRESULT = vfn(server.as_raw(), 0);
        let hr = query(server.as_raw(), &IID_IAMPLIBRARY, &mut library);
        if !record(steps, "QueryInterface(IAMPLibrary)", hr, None) || library.is_null() {
            let _ = CoRevokeClassObject(registration);
            CoUninitialize();
            return Err(());
        }

        for (index, name) in [
            (0usize, "Version"),
            (1, "ServerInfo"),
            (16, "ServerProtocolVersion"),
        ] {
            let (hr, value) = get_hstring(library, index);
            record(steps, "get", hr, Some(format!("{name}={value}")));
        }
        let (hr, state) = get_i32(library, 2);
        record(steps, "get_State", hr, Some(state.to_string()));
        let (hr, client) = get_u32(library, 14);
        record(steps, "get_ClientID(before)", hr, Some(client.to_string()));
        let (hr, opened) = get_bool(library, 15);
        record(
            steps,
            "get_MediaDomainsOpened",
            hr,
            Some(opened.to_string()),
        );

        let caller = std::process::id();
        let (hr, agent_pid, status) = setup(library, caller);
        record(
            steps,
            "Setup(caller_pid)",
            hr,
            Some(format!("agent_pid={agent_pid} status={status}")),
        );
        let (hr, state) = get_i32(library, 2);
        record(steps, "get_State(after setup)", hr, Some(state.to_string()));

        let (hr, result) = register_library_client(library, "amlyric", caller);
        match result {
            Some(value) => record(
                steps,
                "RegisterLibraryClient",
                hr,
                Some(format!(
                    "clientID={} machineID={} status={}",
                    value.client_id, value.persistent_machine_id, value.status
                )),
            ),
            None => record(steps, "RegisterLibraryClient", hr, None),
        };
        let (hr, client) = get_u32(library, 14);
        record(steps, "get_ClientID(after)", hr, Some(client.to_string()));

        let started = Instant::now();
        let (sender, receiver) = mpsc::channel();
        let plain = make_delegate(false, sender.clone(), started);
        let (hr, plain_token) = add_playback_handler(library, 24, plain);
        record(
            steps,
            "add_PlaybackEventHandler",
            hr,
            Some(format!("token={plain_token}")),
        );

        let mut callback_token = 0i64;
        let callback = if subscribe_callback {
            let handler = make_delegate(true, sender.clone(), started);
            let (hr, token) = add_playback_handler(library, 26, handler);
            record(
                steps,
                "add_PlaybackEventWithCallback",
                hr,
                Some(format!("token={token}")),
            );
            callback_token = token;
            handler
        } else {
            std::ptr::null_mut()
        };
        drop(sender);

        let until = Instant::now() + Duration::from_secs(seconds);
        let mut events = Vec::new();
        while Instant::now() < until {
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(event) => events.push(event),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        record(
            steps,
            "remove_PlaybackEventHandler",
            remove_playback_handler(library, 25, plain_token),
            None,
        );
        if !callback.is_null() {
            record(
                steps,
                "remove_PlaybackEventWithCallback",
                remove_playback_handler(library, 27, callback_token),
                None,
            );
        }
        let (hr, status) = cleanup(library, caller);
        record(steps, "Cleanup", hr, Some(format!("status={status}")));

        let release: unsafe extern "system" fn(*mut c_void) -> u32 = vfn(library, 2);
        release(library);
        drop(server);
        drop(factory_unknown);
        let _ = CoRevokeClassObject(registration);
        CoUninitialize();
        let _ = std::fs::remove_dir_all(&temp);
        Ok(events)
    }
}

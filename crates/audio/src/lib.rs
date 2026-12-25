//! Public session metering and process-scoped loopback analysis. Audio stays in RAM.
// The analysis itself is platform-neutral and lives in the shared core; this
// crate only adds the Windows process-loopback capture around it.
pub use amlyric_core::spectrum::Analysis;
mod loopback;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, Endpoints::IAudioMeterInformation, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
    },
    core::{Interface, PWSTR},
};

/// Matches audio sessions and processes belonging to a target player.
pub trait ProcessMatcher: Send + Sync + 'static {
    /// Fast check on the executable file name (e.g. `"AppleMusic.exe"`).
    fn matches_exe_name(&self, exe_name: &str) -> bool;
    /// Full check on the lowercased Win32 image path.
    fn matches_image_path(&self, lower_path: &str) -> bool;
}

/// Default matcher for Windows Apple Music and its library agent.
pub struct AppleMusicMatcher;

impl ProcessMatcher for AppleMusicMatcher {
    fn matches_exe_name(&self, exe_name: &str) -> bool {
        exe_name.eq_ignore_ascii_case("AppleMusic.exe")
            || exe_name.eq_ignore_ascii_case("AMPLibraryAgent.exe")
    }

    fn matches_image_path(&self, lower_path: &str) -> bool {
        lower_path.contains("\\appleinc.applemusicwin_")
            && (lower_path.ends_with("\\applemusic.exe")
                || lower_path.ends_with("\\amplibraryagent.exe"))
    }
}

/// Composite matcher matching any registered player matcher.
pub struct AnyMatcher(pub Vec<Arc<dyn ProcessMatcher>>);

impl ProcessMatcher for AnyMatcher {
    fn matches_exe_name(&self, exe_name: &str) -> bool {
        self.0.iter().any(|m| m.matches_exe_name(exe_name))
    }

    fn matches_image_path(&self, lower_path: &str) -> bool {
        self.0.iter().any(|m| m.matches_image_path(lower_path))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Levels {
    pub peak: Option<f32>,
    pub spectrum: Option<Analysis>,
}
struct ProcessCapture {
    pid: u32,
    pending: Option<loopback::Pending>,
    capture: Option<loopback::Capture>,
    retry_at: Instant,
}
impl ProcessCapture {
    fn new(pid: u32) -> Self {
        Self {
            pid,
            pending: None,
            capture: None,
            retry_at: Instant::now(),
        }
    }
    fn poll(&mut self) -> Option<Analysis> {
        if let Some(capture) = &mut self.capture {
            match capture.drain() {
                Ok(bands) => return bands,
                Err(_) => {
                    self.capture = None;
                    self.retry_at = Instant::now() + Duration::from_secs(5);
                }
            }
        }
        if let Some(pending) = &self.pending {
            match pending.poll() {
                Ok(Some(capture)) => {
                    self.capture = Some(capture);
                    self.pending = None;
                }
                Ok(None) => {}
                Err(_) => {
                    self.pending = None;
                    self.retry_at = Instant::now() + Duration::from_secs(5);
                }
            }
        } else if self.capture.is_none() && Instant::now() >= self.retry_at {
            match loopback::Pending::new(self.pid) {
                Ok(pending) => self.pending = Some(pending),
                Err(_) => self.retry_at = Instant::now() + Duration::from_secs(5),
            }
        }
        None
    }
}
pub struct Meter {
    levels: Arc<Mutex<Levels>>,
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}
impl Meter {
    pub fn new() -> Self {
        Self::with_matcher(Arc::new(AppleMusicMatcher))
    }

    pub fn with_matcher(matcher: Arc<dyn ProcessMatcher>) -> Self {
        let levels = Arc::new(Mutex::new(Levels::default()));
        let output = levels.clone();
        let (stop, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            {
                let mut meters = Vec::new();
                let mut captures: Vec<ProcessCapture> = Vec::new();
                let mut refresh = Instant::now();
                loop {
                    if Instant::now() >= refresh {
                        meters = find_meters(matcher.as_ref()).unwrap_or_default();
                        let roots = loopback::roots(matcher.as_ref()).unwrap_or_default();
                        captures.retain(|c| roots.contains(&c.pid));
                        for pid in roots {
                            if !captures.iter().any(|c| c.pid == pid) {
                                captures.push(ProcessCapture::new(pid));
                            }
                        }
                        refresh = Instant::now() + Duration::from_secs(2);
                    }
                    let value = meters
                        .iter()
                        .filter_map(|meter| meter.GetPeakValue().ok())
                        .filter(|value| value.is_finite())
                        .reduce(f32::max)
                        .unwrap_or(f32::NAN);
                    let mut spectrum = None;
                    for capture in &mut captures {
                        if let Some(bands) = capture.poll() {
                            spectrum.get_or_insert(Analysis::default()).combine(bands);
                        }
                    }
                    *output.lock().unwrap_or_else(|e| e.into_inner()) = Levels {
                        peak: value.is_finite().then(|| value.clamp(0.0, 1.0)),
                        spectrum,
                    };
                    match rx.recv_timeout(Duration::from_millis(15)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
            }
            CoUninitialize();
        });
        Self {
            levels,
            stop,
            worker: Some(worker),
        }
    }
    pub fn levels(&self) -> Levels {
        *self.levels.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

unsafe fn find_meters(
    matcher: &dyn ProcessMatcher,
) -> windows::core::Result<Vec<IAudioMeterInformation>> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut meters = Vec::new();
        for i in 0..endpoints.GetCount()? {
            let Ok(device) = endpoints.Item(i) else {
                continue;
            };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            for j in 0..sessions.GetCount()? {
                let Ok(control) = sessions.GetSession(j) else {
                    continue;
                };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let Ok(pid) = control2.GetProcessId() else {
                    continue;
                };
                if matches_pid(pid, matcher)
                    && let Ok(meter) = control.cast::<IAudioMeterInformation>()
                {
                    meters.push(meter);
                }
            }
        }
        Ok(meters)
    }
}
pub(crate) fn matches_pid(pid: u32, matcher: &dyn ProcessMatcher) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(process);
        if result.is_err() {
            return false;
        }
        let path = String::from_utf16_lossy(&buffer[..size as usize]).to_ascii_lowercase();
        matcher.matches_image_path(&path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_music_and_any_matchers_filter_executables_and_paths() {
        let am = AppleMusicMatcher;
        assert!(am.matches_exe_name("AppleMusic.exe"));
        assert!(am.matches_exe_name("amplibraryagent.exe"));
        assert!(!am.matches_exe_name("Spotify.exe"));
        assert!(am.matches_image_path(
            r"c:\program files\windowsapps\appleinc.applemusicwin_1.0\applemusic.exe"
        ));
        assert!(!am.matches_image_path(r"c:\fake\applemusic.exe"));

        struct CustomMatcher;
        impl ProcessMatcher for CustomMatcher {
            fn matches_exe_name(&self, exe_name: &str) -> bool {
                exe_name.eq_ignore_ascii_case("CustomPlayer.exe")
            }
            fn matches_image_path(&self, lower_path: &str) -> bool {
                lower_path.ends_with("\\customplayer.exe")
            }
        }

        let any = AnyMatcher(vec![Arc::new(AppleMusicMatcher), Arc::new(CustomMatcher)]);
        assert!(any.matches_exe_name("AppleMusic.exe"));
        assert!(any.matches_exe_name("CustomPlayer.exe"));
        assert!(!any.matches_exe_name("Other.exe"));
        assert!(any.matches_image_path(r"c:\apps\customplayer.exe"));
    }

    #[test]
    #[ignore = "analyzes Apple Music process audio in RAM for eight seconds"]
    fn live_spectrum() {
        let initialized = unsafe { super::CoInitializeEx(None, super::COINIT_MULTITHREADED) };
        initialized.ok().unwrap();
        let result = std::panic::catch_unwind(|| {
            let roots = super::loopback::roots(&AppleMusicMatcher).unwrap();
            assert!(!roots.is_empty(), "no Apple Music processes");
            let mut captures = Vec::new();
            for pid in roots {
                let pending = super::loopback::Pending::new(pid)
                    .expect("process-loopback activation request");
                let capture = loop {
                    match pending
                        .poll()
                        .expect("process-loopback activation/initialization")
                    {
                        Some(capture) => break capture,
                        None => std::thread::sleep(std::time::Duration::from_millis(15)),
                    }
                };
                captures.push(capture);
            }
            let mut valid = 0;
            let mut nonzero = [0; 3];
            let mut max = [0.0_f32; 3];
            let mut max_kick = 0.0_f32;
            let mut max_flux = 0.0_f32;
            let mut events = 0;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while std::time::Instant::now() < deadline {
                for capture in &mut captures {
                    if let Some(bands) = capture.drain().expect("capture packet read") {
                        valid += 1;
                        for i in 0..3 {
                            if bands.rms[i] > 1e-5 {
                                nonzero[i] += 1;
                            }
                            max[i] = max[i].max(bands.rms[i]);
                        }
                        max_kick = max_kick.max(bands.kick);
                        max_flux = max_flux.max(bands.flux);
                        events += usize::from(bands.flux > 0.03);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            println!(
                "{}",
                serde_json::json!({"capture_roots":captures.len(),"valid_samples":valid,
                    "nonzero_samples_by_band":nonzero,"max_rms":max,
                    "max_kick":max_kick,"max_flux":max_flux,"onsets":events,
                    "audio_saved":false})
            );
            assert!(valid > 0, "loopback activated but returned no packets");
        });
        unsafe {
            super::CoUninitialize();
        }
        result.unwrap();
    }
    #[test]
    #[ignore = "observes public Apple Music session meters for three seconds"]
    fn live_meter() {
        let meter = super::Meter::new();
        let mut samples = Vec::new();
        let mut spectral_samples = 0;
        for _ in 0..60 {
            let levels = meter.levels();
            spectral_samples += usize::from(levels.spectrum.is_some());
            if let Some(peak) = levels.peak {
                samples.push(peak);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!(
            "{}",
            serde_json::json!({"available_samples":samples.len(),"spectral_samples":spectral_samples,
            "nonzero_samples":samples.iter().filter(|value|**value>0.0).count(),
            "varying_pairs":samples.windows(2).filter(|pair|pair[0]!=pair[1]).count()})
        );
        assert!(!samples.is_empty(), "session meter unavailable");
        assert!(
            spectral_samples > 0,
            "production worker did not publish spectral data"
        );
        drop(meter);
        // Exercise shutdown while asynchronous activation may still be pending.
        for _ in 0..3 {
            let early = super::Meter::new();
            std::thread::sleep(std::time::Duration::from_millis(30));
            drop(early);
        }
    }
}

//! Read the public per-session peak meter. No loopback stream or PCM capture.
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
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

pub struct Meter {
    peak: Arc<AtomicU32>,
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Meter {
    pub fn new() -> Self {
        let peak = Arc::new(AtomicU32::new(f32::NAN.to_bits()));
        let output = peak.clone();
        let (stop, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            {
                let mut meters = Vec::new();
                let mut refresh = Instant::now();
                loop {
                    if Instant::now() >= refresh {
                        meters = find_meters().unwrap_or_default();
                        refresh = Instant::now() + Duration::from_secs(2);
                    }
                    let value = meters
                        .iter()
                        .filter_map(|meter| meter.GetPeakValue().ok())
                        .filter(|value| value.is_finite())
                        .reduce(f32::max)
                        .unwrap_or(f32::NAN);
                    output.store(value.to_bits(), Ordering::Relaxed);
                    match rx.recv_timeout(Duration::from_millis(50)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
            }
            CoUninitialize();
        });
        Self {
            peak,
            stop,
            worker: Some(worker),
        }
    }
    pub fn peak(&self) -> Option<f32> {
        let peak = f32::from_bits(self.peak.load(Ordering::Relaxed));
        peak.is_finite().then(|| peak.clamp(0.0, 1.0))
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

unsafe fn find_meters() -> windows::core::Result<Vec<IAudioMeterInformation>> {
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
                if is_apple_music(pid)
                    && let Ok(meter) = control.cast::<IAudioMeterInformation>()
                {
                    meters.push(meter);
                }
            }
        }
        Ok(meters)
    }
}
fn is_apple_music(pid: u32) -> bool {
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
        path.contains("\\appleinc.applemusicwin_")
            && (path.ends_with("\\applemusic.exe") || path.ends_with("\\amplibraryagent.exe"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "observes public Apple Music session meters for three seconds"]
    fn live_meter() {
        let meter = super::Meter::new();
        let mut samples = Vec::new();
        for _ in 0..60 {
            if let Some(peak) = meter.peak() {
                samples.push(peak);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!(
            "{}",
            serde_json::json!({"available_samples":samples.len(),
            "nonzero_samples":samples.iter().filter(|value|**value>0.0).count(),
            "varying_pairs":samples.windows(2).filter(|pair|pair[0]!=pair[1]).count()})
        );
        assert!(!samples.is_empty(), "session meter unavailable");
    }
}

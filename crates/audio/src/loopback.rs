//! Windows process-loopback activation. Never opens a whole-device capture stream.
use amlyric_core::spectrum::{Analysis, Analyzer, SAMPLE_RATE};
use std::{
    mem::{ManuallyDrop, size_of},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL},
        Media::Audio::*,
        System::{
            Com::{
                BLOB, IAgileObject, IAgileObject_Impl,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Variant::VT_BLOB,
        },
    },
    core::{HRESULT, Interface, Ref, implement},
};

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Completion {
    ready: mpsc::Sender<()>,
    // Keep the borrowed VT_BLOB storage alive throughout asynchronous activation.
    params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
}
impl IAgileObject_Impl for Completion_Impl {}
impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.ready.send(());
        Ok(())
    }
}

pub(super) struct Pending {
    operation: IActivateAudioInterfaceAsyncOperation,
    ready: mpsc::Receiver<()>,
    started: Instant,
}
impl Pending {
    pub fn new(pid: u32) -> windows::core::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let completion = Completion {
            ready: tx,
            params: Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: pid,
                        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            }),
        };
        let blob = BLOB {
            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: (&*completion.params as *const AUDIOCLIENT_ACTIVATION_PARAMS)
                .cast_mut()
                .cast(),
        };
        // PROPVARIANT is a borrowed activation argument, so do not PropVariantClear it.
        let params = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    Anonymous: PROPVARIANT_0_0_0 { blob },
                    ..Default::default()
                }),
            },
        });
        let handler: IActivateAudioInterfaceCompletionHandler = completion.into();
        let operation = unsafe {
            ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&*params),
                &handler,
            )?
        };
        Ok(Self {
            operation,
            ready: rx,
            started: Instant::now(),
        })
    }
    pub fn poll(&self) -> windows::core::Result<Option<Capture>> {
        match self.ready.try_recv() {
            Ok(()) => {}
            Err(mpsc::TryRecvError::Empty) if self.started.elapsed() < Duration::from_secs(5) => {
                return Ok(None);
            }
            _ => return Err(windows::core::Error::from_hresult(E_FAIL)),
        }
        unsafe {
            let mut result = HRESULT(0);
            let mut interface = None;
            self.operation
                .GetActivateResult(&mut result, &mut interface)?;
            result.ok()?;
            let client: IAudioClient = interface
                .ok_or_else(|| windows::core::Error::from_hresult(E_FAIL))?
                .cast()?;
            let format = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: 2,
                nSamplesPerSec: SAMPLE_RATE as u32,
                nAvgBytesPerSec: SAMPLE_RATE as u32 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000,
                0,
                &format,
                None,
            )?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(Some(Capture {
                client,
                capture,
                analyzer: Analyzer::new(),
                last_packet: None,
            }))
        }
    }
}

pub(super) struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    analyzer: Analyzer,
    last_packet: Option<Instant>,
}
impl Capture {
    pub fn drain(&mut self) -> windows::core::Result<Option<Analysis>> {
        unsafe {
            // Bound catch-up work so shutdown/process discovery stay responsive.
            for _ in 0..32 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 {
                    self.analyzer.clear();
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    for _ in 0..frames.min(SAMPLE_RATE as u32) {
                        self.analyzer.push(0.0, 0.0);
                    }
                } else if !data.is_null() && frames <= SAMPLE_RATE as u32 {
                    // Initialize explicitly negotiated interleaved IEEE-float stereo.
                    for frame in std::slice::from_raw_parts(data.cast::<f32>(), frames as usize * 2)
                        .chunks_exact(2)
                    {
                        self.analyzer.push(frame[0], frame[1]);
                    }
                } else {
                    self.capture.ReleaseBuffer(frames)?;
                    return Err(windows::core::Error::from_hresult(E_FAIL));
                }
                self.capture.ReleaseBuffer(frames)?;
                self.last_packet = Some(Instant::now());
            }
        }
        if self
            .last_packet
            .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            Ok(Some(self.analyzer.analysis()))
        } else {
            self.analyzer.clear();
            Ok(None)
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Verified Apple executables only; choose independent roots to avoid capturing a
/// child twice when both the UI and agent have audio sessions.
pub(super) fn roots() -> windows::core::Result<Vec<u32>> {
    let mut processes = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            let length = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            processes.push((
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                name.eq_ignore_ascii_case("AppleMusic.exe")
                    || name.eq_ignore_ascii_case("AMPLibraryAgent.exe"),
            ));
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    let verified: Vec<u32> = processes
        .iter()
        .filter_map(|(pid, _, named)| (*named && super::is_apple_music(*pid)).then_some(*pid))
        .collect();
    let parents: Vec<_> = processes
        .iter()
        .map(|(pid, parent, _)| (*pid, *parent))
        .collect();
    Ok(independent_roots(&verified, &parents))
}
fn independent_roots(verified: &[u32], processes: &[(u32, u32)]) -> Vec<u32> {
    verified
        .iter()
        .copied()
        .filter(|pid| {
            let mut current = *pid;
            for _ in 0..64 {
                let Some((_, parent)) = processes.iter().find(|(id, _)| *id == current) else {
                    break;
                };
                if *parent == 0 || *parent == current {
                    break;
                }
                if verified.contains(parent) {
                    return false;
                }
                current = *parent;
            }
            true
        })
        .collect()
}
#[cfg(test)]
mod tests {
    #[test]
    fn overlapping_trees_are_captured_once_but_independent_agent_is_included() {
        assert_eq!(
            super::independent_roots(&[10, 12, 20], &[(10, 1), (11, 10), (12, 11), (20, 1)]),
            vec![10, 20]
        );
    }
}

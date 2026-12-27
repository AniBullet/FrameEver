use std::{
    mem::ManuallyDrop,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Context, anyhow};
use frameever_media_info::AudioInfo;
use frameever_timestamp::{PerformanceCounterTimestamp, Timestamp};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_FAILED},
        Media::{
            Audio::{
                AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR,
                AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
                AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
                IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
                IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
                PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
            },
            Multimedia::WAVE_FORMAT_IEEE_FLOAT,
        },
        System::{
            Com::{
                BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Threading::{CreateEventW, WaitForSingleObject},
            Variant::VT_BLOB,
        },
    },
    core::{IUnknown, Interface, implement},
};

const FIRST_BUILD: u32 = 19041;
const ACTIVATION_WAIT: Duration = Duration::from_secs(5);
const ACTIVATION_ATTEMPTS: u32 = 3;
const ACTIVATION_RETRY: Duration = Duration::from_millis(150);
const PACKET_WAIT_MS: u32 = 100;
const BUFFER_HNS: i64 = 2_000_000;

pub const INFO: AudioInfo = crate::sources::audio_mixer::AudioMixer::INFO;

pub fn is_supported() -> bool {
    scap_direct3d::WindowsVersion::detect().is_some_and(|version| version.build >= FIRST_BUILD)
}

pub struct ProcessAudioCapture {
    playing: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ProcessAudioCapture {
    pub(super) fn monitored(
        process_id: u32,
        monitor: super::AppAudioMonitor,
        mut on_audio: impl FnMut(&[f32], Timestamp) + Send + 'static,
        on_error: impl FnOnce(windows::core::Error) + Send + 'static,
    ) -> anyhow::Result<Self> {
        Self::new(
            process_id,
            move |samples, at| {
                monitor.observe(samples);
                on_audio(samples, at);
            },
            on_error,
        )
    }

    pub fn new(
        process_id: u32,
        on_audio: impl FnMut(&[f32], Timestamp) + Send + 'static,
        on_error: impl FnOnce(windows::core::Error) + Send + 'static,
    ) -> anyhow::Result<Self> {
        let playing = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("process-audio".into())
            .spawn({
                let playing = playing.clone();
                let stop = stop.clone();
                move || {
                    let _com = ComApartment::enter();
                    let stream = match Stream::open(process_id) {
                        Ok(stream) => stream,
                        Err(error) => {
                            let _ = ready_tx.send(Err(error));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(()));
                    if let Err(error) = stream.run(&playing, &stop, on_audio) {
                        on_error(error);
                    }
                }
            })
            .context("process audio thread")?;
        ready_rx
            .recv()
            .map_err(|_| anyhow!("process audio thread exited early"))?
            .context("process audio")?;
        Ok(Self {
            playing,
            stop,
            thread: Some(thread),
        })
    }

    pub fn play(&self) {
        self.playing.store(true, Ordering::SeqCst);
    }

    pub fn pause(&self) {
        self.playing.store(false, Ordering::SeqCst);
    }
}

impl Drop for ProcessAudioCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct ComApartment(bool);

impl ComApartment {
    fn enter() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct PacketEvent(HANDLE);

impl Drop for PacketEvent {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    packet: PacketEvent,
}

impl Stream {
    fn open(process_id: u32) -> windows::core::Result<Self> {
        let mut attempt = 1;
        let client = loop {
            match activate(process_id) {
                Ok(client) => break client,
                Err(error) if attempt == ACTIVATION_ATTEMPTS => return Err(error),
                Err(_) => {
                    attempt += 1;
                    std::thread::sleep(ACTIVATION_RETRY);
                }
            }
        };
        let channels = INFO.channels as u16;
        let sample_bytes = size_of::<f32>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: channels,
            nSamplesPerSec: INFO.sample_rate,
            nAvgBytesPerSec: INFO.sample_rate * u32::from(channels * sample_bytes),
            nBlockAlign: channels * sample_bytes,
            wBitsPerSample: sample_bytes * 8,
            cbSize: 0,
        };
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                BUFFER_HNS,
                0,
                &format,
                None,
            )?;
            let packet = PacketEvent(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(packet.0)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                packet,
            })
        }
    }

    fn run(
        &self,
        playing: &AtomicBool,
        stop: &AtomicBool,
        mut on_audio: impl FnMut(&[f32], Timestamp),
    ) -> windows::core::Result<()> {
        let _priority = frameever_mediafoundation_utils::MmcssAudioHandle::register_audio();
        let channels = INFO.channels;
        let mut silence = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            if unsafe { WaitForSingleObject(self.packet.0, PACKET_WAIT_MS) } == WAIT_FAILED {
                return Err(windows::core::Error::from_thread());
            }
            while unsafe { self.capture.GetNextPacketSize() }? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                let mut captured_at = 0u64;
                unsafe {
                    self.capture.GetBuffer(
                        &mut data,
                        &mut frames,
                        &mut flags,
                        None,
                        Some(&mut captured_at),
                    )
                }?;
                if playing.load(Ordering::SeqCst) && frames > 0 {
                    let samples = frames as usize * channels;
                    let timestamp = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                        Timestamp::PerformanceCounter(PerformanceCounterTimestamp::now())
                    } else {
                        Timestamp::PerformanceCounter(PerformanceCounterTimestamp::from_100ns(
                            captured_at as i64,
                        ))
                    };
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                        silence.resize(samples, 0.0);
                        on_audio(&silence, timestamp);
                    } else {
                        on_audio(
                            unsafe { std::slice::from_raw_parts(data.cast::<f32>(), samples) },
                            timestamp,
                        );
                    }
                }
                unsafe { self.capture.ReleaseBuffer(frames) }?;
            }
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

fn activate(process_id: u32) -> windows::core::Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process_id,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of_val(&params) as u32,
                        pBlobData: (&raw mut params).cast(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let (done_tx, done_rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(done_tx).into();
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )
    }?;
    done_rx.recv_timeout(ACTIVATION_WAIT).map_err(|_| {
        windows::core::Error::new(E_FAIL, "Windows did not open the app's sound in time")
    })?;
    let mut result = windows::core::HRESULT(0);
    let mut client: Option<IUnknown> = None;
    unsafe { operation.GetActivateResult(&mut result, &mut client) }?;
    result.ok()?;
    client
        .ok_or_else(|| windows::core::Error::from(E_FAIL))?
        .cast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::{sync::Mutex, time::Instant};

    const QUIET: f32 = 0.001;
    const APP_HZ: f64 = 440.0;
    const OTHER_HZ: f64 = 1000.0;
    const CHILD: &str = "FRAMEEVER_TEST_TONE_CHILD";

    fn tone(hz: f64) -> cpal::Stream {
        let device = cpal::default_host().default_output_device().unwrap();
        let config = device.default_output_config().unwrap();
        assert_eq!(config.sample_format(), cpal::SampleFormat::F32);
        let channels = usize::from(config.channels());
        let step = hz / f64::from(config.sample_rate().0);
        let mut phase = 0.0f64;
        let stream = device
            .build_output_stream(
                &config.into(),
                move |data: &mut [f32], _| {
                    for frame in data.chunks_mut(channels) {
                        frame.fill((phase * std::f64::consts::TAU).sin() as f32 * QUIET);
                        phase = (phase + step).fract();
                    }
                },
                |_| {},
                None,
            )
            .unwrap();
        stream.play().unwrap();
        stream
    }

    fn level(samples: &[f32], hz: f64) -> f64 {
        let (mut sin, mut cos) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let angle = std::f64::consts::TAU * hz * index as f64 / f64::from(INFO.sample_rate);
            sin += f64::from(*sample) * angle.sin();
            cos += f64::from(*sample) * angle.cos();
        }
        2.0 * sin.hypot(cos) / samples.len().max(1) as f64
    }

    #[test]
    #[ignore = "plays two very quiet tones on the default output"]
    fn tone_child() {
        if std::env::var_os(CHILD).is_some() {
            std::thread::sleep(Duration::from_millis(1500));
            let _tone = tone(APP_HZ);
            std::thread::sleep(Duration::from_secs(4));
        }
    }

    #[test]
    #[ignore = "plays two very quiet tones on the default output"]
    fn only_the_chosen_app_is_heard() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--nocapture", "tone_child"])
            .env(CHILD, "1")
            .spawn()
            .unwrap();
        let _other = tone(OTHER_HZ);
        let heard = Arc::new(Mutex::new(Vec::<(Timestamp, Instant, Vec<f32>)>::new()));
        let monitor = crate::screen_capture::AppAudioMonitor::default();
        let capture = ProcessAudioCapture::monitored(
            child.id(),
            monitor.clone(),
            {
                let heard = heard.clone();
                move |samples, at| {
                    heard
                        .lock()
                        .unwrap()
                        .push((at, Instant::now(), samples.to_vec()));
                }
            },
            |error| panic!("{error}"),
        )
        .unwrap();
        capture.play();
        std::thread::sleep(Duration::from_millis(1000));
        let initial_status = monitor.status();
        let silent_samples: usize = heard.lock().unwrap().iter().map(|p| p.2.len()).sum();
        std::thread::sleep(Duration::from_millis(2500));
        drop(capture);
        let _ = child.kill();
        let _ = child.wait();

        let packets = heard.lock().unwrap();
        let left: Vec<f32> = packets
            .iter()
            .flat_map(|p| p.2.chunks(INFO.channels).map(|frame| frame[0]))
            .collect();
        let last = &left[left.len().saturating_sub(INFO.sample_rate as usize)..];
        let (app, other) = (level(last, APP_HZ), level(last, OTHER_HZ));
        let late = packets
            .iter()
            .map(|(at, seen, _)| {
                Timestamp::Instant(*seen)
                    .signed_duration_since_secs(frameever_timestamp::Timestamps::now())
                    - at.signed_duration_since_secs(frameever_timestamp::Timestamps::now())
            })
            .fold(0.0f64, |worst, late| worst.max(late.abs()));
        eprintln!(
            "while silent: {silent_samples} samples; total frames {}; app {app:.6}; other {other:.6}; worst timestamp distance {late:.3}s",
            left.len()
        );
        assert!(app > f64::from(QUIET) * 0.5);
        assert!(other < app / 50.0);
        assert!(late < 0.5);
        assert!(silent_samples > 48_000);
        assert_eq!(
            initial_status,
            crate::screen_capture::AppAudioStatus::Silent
        );
        assert_eq!(
            monitor.status(),
            crate::screen_capture::AppAudioStatus::Signal
        );
    }
}

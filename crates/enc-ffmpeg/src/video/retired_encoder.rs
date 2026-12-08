use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Instant,
};

use ffmpeg::codec::encoder;
use tracing::info;

use crate::video::hardware_crash::HardwareEncoderSession;

const THREAD_NAME: &str = "retired-encoder";

static PENDING: AtomicUsize = AtomicUsize::new(0);

pub fn pending_releases() -> usize {
    PENDING.load(Ordering::SeqCst)
}

pub(crate) fn frees_off_thread(failed_codec: &str) -> bool {
    failed_codec == "h264_nvenc"
}

pub(crate) struct RetiredEncoder {
    pub(crate) encoder: encoder::Video,
    pub(crate) hardware_session: Option<HardwareEncoderSession>,
    #[cfg(test)]
    pub(crate) hold: Option<&'static DropHold>,
}

impl RetiredEncoder {
    fn release(self, codec: &str) {
        let Self {
            encoder,
            hardware_session,
            #[cfg(test)]
            hold,
        } = self;
        info!(encoder = %codec, "Freeing the failed hardware video encoder");
        let started = Instant::now();
        #[cfg(test)]
        if let Some(hold) = hold {
            hold.block();
        }
        drop(encoder);
        drop(hardware_session);
        PENDING.fetch_sub(1, Ordering::SeqCst);
        info!(
            encoder = %codec,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "Failed hardware video encoder freed"
        );
        #[cfg(test)]
        if let Some(hold) = hold {
            hold.advance(HoldStage::Freed);
        }
    }
}

pub(crate) struct ReleaseThread {
    codec: String,
    retired: mpsc::Sender<RetiredEncoder>,
}

impl ReleaseThread {
    pub(crate) fn spawn(codec: &str) -> std::io::Result<Self> {
        let (retired, handed_over) = mpsc::channel::<RetiredEncoder>();
        let codec = codec.to_owned();
        let thread_codec = codec.clone();
        std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                if let Ok(retired) = handed_over.recv() {
                    retired.release(&thread_codec);
                }
            })?;
        Ok(Self { codec, retired })
    }

    pub(crate) fn free(self, retired: RetiredEncoder) {
        PENDING.fetch_add(1, Ordering::SeqCst);
        if let Err(mpsc::SendError(retired)) = self.retired.send(retired) {
            retired.release(&self.codec);
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub(crate) enum HoldStage {
    #[default]
    Idle,
    Blocked,
    Released,
    Freed,
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct DropHold {
    stage: std::sync::Mutex<HoldStage>,
    moved: std::sync::Condvar,
}

#[cfg(test)]
impl DropHold {
    const STAGE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

    fn stage(&self) -> HoldStage {
        *self
            .stage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn advance(&self, stage: HoldStage) {
        *self
            .stage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = stage;
        self.moved.notify_all();
    }

    fn wait_for(&self, stage: HoldStage) {
        let current = self
            .stage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (current, wait) = self
            .moved
            .wait_timeout_while(current, Self::STAGE_LIMIT, |current| *current < stage)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            !wait.timed_out(),
            "retired encoder hold is still at {:?}, expected {stage:?}",
            *current
        );
    }

    fn block(&self) {
        self.advance(HoldStage::Blocked);
        let current = self
            .stage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(
            self.moved
                .wait_while(current, |current| *current < HoldStage::Released)
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::Path,
        sync::{Mutex, MutexGuard, PoisonError},
        thread::ThreadId,
        time::Duration,
    };

    use ffmpeg::{Packet, Rational};
    use frameever_media_info::VideoInfo;

    use super::*;
    use crate::{
        base::PacketSink,
        video::{
            h264::{H264Encoder, H264Preset},
            hardware_crash,
        },
    };

    const FAILURE: ffmpeg::Error = ffmpeg::Error::Other {
        errno: ffmpeg::error::EIO,
    };

    static SERIAL: Mutex<()> = Mutex::new(());
    static SESSION_ENDS: Mutex<Vec<SessionEnd>> = Mutex::new(Vec::new());

    #[derive(Clone, Debug)]
    struct SessionEnd {
        codec: String,
        thread: ThreadId,
        thread_name: Option<String>,
    }

    fn record_session(codec: &str, active: bool) {
        if active {
            return;
        }
        let thread = std::thread::current();
        SESSION_ENDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(SessionEnd {
                codec: codec.to_owned(),
                thread: thread.id(),
                thread_name: thread.name().map(str::to_owned),
            });
    }

    fn begin() -> MutexGuard<'static, ()> {
        let serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        ffmpeg::init().unwrap();
        hardware_crash::set_hardware_encoder_observer(record_session);
        SESSION_ENDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        serial
    }

    fn session_ends(matching: impl Fn(&SessionEnd) -> bool) -> Vec<SessionEnd> {
        SESSION_ENDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|end| matching(end))
            .cloned()
            .collect()
    }

    fn ends_on_release_thread() -> Vec<SessionEnd> {
        session_ends(|end| end.thread_name.as_deref() == Some(THREAD_NAME))
    }

    fn new_hold() -> &'static DropHold {
        Box::leak(Box::default())
    }

    fn failing_encoder(
        directory: &Path,
        codec: &'static str,
        hold: &'static DropHold,
    ) -> H264Encoder {
        let mut output = ffmpeg::format::output(&directory.join("out.mp4")).unwrap();
        let info = VideoInfo::from_raw_ffmpeg(ffmpeg::format::Pixel::NV12, 320, 240, 30);
        let mut encoder = H264Encoder::builder(info)
            .with_encoder_priority_override(&["libx264"])
            .build(&mut output)
            .unwrap();
        encoder.inject_codec_failure_after(0, FAILURE, Some(H264Preset::Ultrafast));
        encoder.pose_as_failed_hardware(codec, hold);
        encoder
    }

    #[derive(Default)]
    struct CountingSink {
        packets: usize,
    }

    impl PacketSink for CountingSink {
        fn stream_time_base(&self, _stream_index: usize) -> Rational {
            Rational(1, 90_000)
        }

        fn write_packet(&mut self, _packet: Packet) -> Result<(), ffmpeg::Error> {
            self.packets += 1;
            Ok(())
        }
    }

    fn encode_one_second(encoder: &mut H264Encoder) -> usize {
        let mut sink = CountingSink::default();
        for index in 0..30u64 {
            let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 320, 240);
            for plane in 0..frame.planes() {
                frame.data_mut(plane).fill(128);
            }
            encoder
                .queue_frame_to(frame, Duration::from_micros(index * 33_333), &mut sink)
                .unwrap();
        }
        encoder.flush_to(&mut sink).unwrap();
        sink.packets
    }

    #[test]
    fn only_nvenc_is_freed_off_thread() {
        assert!(frees_off_thread("h264_nvenc"));
        for codec in ["h264_amf", "h264_qsv", "h264_mf", "libx264", ""] {
            assert!(!frees_off_thread(codec), "{codec}");
        }
    }

    #[test]
    fn failed_nvenc_is_freed_on_its_own_thread_while_encoding_continues() {
        let _serial = begin();
        let directory = tempfile::tempdir().unwrap();
        let hold = new_hold();
        let mut encoder = failing_encoder(directory.path(), "h264_nvenc", hold);
        assert_eq!(pending_releases(), 0);

        encoder.replace_with_software().unwrap();

        hold.wait_for(HoldStage::Blocked);
        assert_eq!(pending_releases(), 1);
        assert_eq!(encoder.codec_name(), "libx264");
        assert!(!encoder.is_hardware());
        assert!(encode_one_second(&mut encoder) > 0);
        assert_eq!(pending_releases(), 1);
        assert_eq!(hold.stage(), HoldStage::Blocked);
        assert!(ends_on_release_thread().is_empty());

        hold.advance(HoldStage::Released);
        hold.wait_for(HoldStage::Freed);
        assert_eq!(pending_releases(), 0);
        let ends = ends_on_release_thread();
        assert_eq!(ends.len(), 1, "{ends:?}");
        assert_eq!(ends[0].codec, "h264_nvenc");
        assert_ne!(ends[0].thread, std::thread::current().id());
    }

    #[test]
    fn other_failed_encoders_are_freed_on_the_encoder_thread() {
        let _serial = begin();
        let here = std::thread::current().id();
        for codec in ["h264_amf", "h264_qsv", "h264_mf"] {
            let directory = tempfile::tempdir().unwrap();
            let hold = new_hold();
            let mut encoder = failing_encoder(directory.path(), codec, hold);

            encoder.replace_with_software().unwrap();

            assert_eq!(pending_releases(), 0, "{codec}");
            assert_eq!(hold.stage(), HoldStage::Idle, "{codec}");
            let ends = session_ends(|end| end.thread == here && end.codec == codec);
            assert_eq!(ends.len(), 1, "{codec}: {ends:?}");
            assert_eq!(encoder.codec_name(), "libx264");
            assert!(encode_one_second(&mut encoder) > 0, "{codec}");
        }
        assert!(ends_on_release_thread().is_empty());
    }
}

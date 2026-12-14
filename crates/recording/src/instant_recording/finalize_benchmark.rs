use std::{path::Path, time::Duration};

use frameever_media_info::{AudioInfo, RawVideoFormat, Sample, Type, VideoInfo};
use frameever_timestamp::{Timestamp, Timestamps};

use super::completion::CleanInstantRecording;
use crate::{
    AudioFrame, ChannelAudioSource, ChannelAudioSourceConfig, ChannelVideoSource,
    ChannelVideoSourceConfig, OutputPipeline,
    ffmpeg::{
        DashSegmentedAudioMuxer, DashSegmentedAudioMuxerConfig, FFmpegVideoFrame,
        SegmentedVideoMuxer, SegmentedVideoMuxerConfig,
    },
    recovery::RecoveryManager,
};

const FPS: u32 = 30;

fn setting(name: &str, fallback: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

async fn record_synthetic(content: &Path, seconds: u32, width: u32, height: u32) {
    std::fs::create_dir_all(content).unwrap();
    let timestamps = Timestamps::now();
    let info = VideoInfo::from_raw(RawVideoFormat::Bgra, width, height, FPS);
    let (video_tx, video_rx) = flume::bounded::<FFmpegVideoFrame>(8);
    let video = OutputPipeline::builder(content.join("display"))
        .with_video::<ChannelVideoSource<FFmpegVideoFrame>>(ChannelVideoSourceConfig::new(
            info, video_rx,
        ))
        .with_timestamps(timestamps)
        .build::<SegmentedVideoMuxer>(SegmentedVideoMuxerConfig::default())
        .await
        .unwrap();
    let mono = AudioInfo::new(Sample::F32(Type::Packed), 48_000, 1).unwrap();
    let (mut audio_tx, audio_rx) = futures::channel::mpsc::channel::<AudioFrame>(64);
    let audio = OutputPipeline::builder(content.join("audio"))
        .with_audio_source::<ChannelAudioSource>(ChannelAudioSourceConfig::new(mono, audio_rx))
        .with_timestamps(timestamps)
        .build::<DashSegmentedAudioMuxer>(DashSegmentedAudioMuxerConfig::default())
        .await
        .unwrap();
    let base = timestamps.instant();
    let mut noise = 0x9E37_79B9_7F4A_7C15_u64;
    for index in 0..seconds * FPS {
        let at = base + Duration::from_secs_f64(0.05 + f64::from(index) / f64::from(FPS));
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::BGRA, width, height);
        for chunk in frame.data_mut(0).chunks_exact_mut(8) {
            noise ^= noise << 13;
            noise ^= noise >> 7;
            noise ^= noise << 17;
            chunk.copy_from_slice(&noise.to_ne_bytes());
        }
        video_tx
            .send_async(FFmpegVideoFrame {
                inner: frame,
                timestamp: Timestamp::Instant(at),
            })
            .await
            .unwrap();
        let samples: Vec<u8> = (0..48_000 / FPS)
            .flat_map(|n| ((n as f32 * 0.05).sin() * 0.3).to_ne_bytes())
            .collect();
        use futures::SinkExt;
        audio_tx
            .send(AudioFrame::new(
                mono.wrap_frame(&samples),
                Timestamp::Instant(at),
            ))
            .await
            .unwrap();
    }
    drop(video_tx);
    drop(audio_tx);
    video.stop().await.unwrap();
    audio.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "writes gigabytes; run by hand with FRAMEEVER_FINALIZE_BENCH_DIR"]
async fn instant_finalization_on_a_chosen_disk() {
    let Ok(root) = std::env::var("FRAMEEVER_FINALIZE_BENCH_DIR") else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter("frameever_recording::recovery=info")
        .with_writer(std::io::stderr)
        .try_init();
    ffmpeg::init().ok();
    let seconds = setting("FRAMEEVER_FINALIZE_BENCH_SECONDS", 60);
    let width = setting("FRAMEEVER_FINALIZE_BENCH_WIDTH", 1920);
    let height = setting("FRAMEEVER_FINALIZE_BENCH_HEIGHT", 1080);
    let project = Path::new(&root).join(format!("bench-{}.ever", uuid::Uuid::new_v4()));
    let content = project.join("content");

    let recorded = std::time::Instant::now();
    record_synthetic(&content, seconds, width, height).await;
    eprintln!("synthetic recording written in {:?}", recorded.elapsed());

    let started = std::time::Instant::now();
    RecoveryManager::finalize_completed_instant_output(
        &content.join("display"),
        &content.join("audio"),
        &content.join("output.mp4"),
        CleanInstantRecording::new(project.clone(), true),
    )
    .unwrap();
    eprintln!("finalize took {:?}", started.elapsed());
    std::fs::remove_dir_all(&project).unwrap();
}

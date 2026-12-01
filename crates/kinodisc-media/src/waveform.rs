//! Loudness outline of an audio track, for the sound lane of the trim
//! timeline and its level meter: FFmpeg decodes the track to low-rate stereo
//! PCM on a pipe and the peaks are taken while it arrives, so a two-hour film
//! never sits in memory.

use crate::MediaError;
use kinodisc_toolchain::{resolve_binary, MEDIA_PROTOCOL_WHITELIST};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Samples per second of the decoded copy: enough for peaks, and fast.
pub const PEAK_SAMPLE_RATE: u32 = 8_000;
/// Left and right. Mono is doubled and 5.1 is mixed down by FFmpeg.
pub const PEAK_CHANNELS: usize = 2;
/// Fewest and most buckets a caller can ask for.
pub const MIN_BUCKETS: u32 = 16;
pub const MAX_BUCKETS: u32 = 8_192;

/// Peaks of a track: `peaks[bucket * 2]` is the left channel and
/// `peaks[bucket * 2 + 1]` the right one, 0 (silence) to 255 (full scale).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPeaks {
    pub buckets: u32,
    /// Length the buckets span, in milliseconds (the caller's figure).
    pub duration_ms: u64,
    pub peaks: Vec<u8>,
}

/// Collects peaks from interleaved signed 16-bit little-endian stereo PCM.
#[derive(Debug)]
pub struct PeakCollector {
    buckets: usize,
    total_frames: u64,
    frame: u64,
    peaks: Vec<u16>,
    /// A sample cut by the end of a chunk waits here for its other bytes.
    pending: Vec<u8>,
}

impl PeakCollector {
    pub fn new(buckets: u32, duration_ms: u64) -> Self {
        let buckets = buckets.clamp(MIN_BUCKETS, MAX_BUCKETS) as usize;
        let total_frames = (duration_ms.max(1) * u64::from(PEAK_SAMPLE_RATE)).div_ceil(1_000);
        Self {
            buckets,
            total_frames: total_frames.max(1),
            frame: 0,
            peaks: vec![0; buckets * PEAK_CHANNELS],
            pending: Vec::with_capacity(4),
        }
    }

    pub fn push(&mut self, mut data: &[u8]) {
        let frame_bytes = PEAK_CHANNELS * 2;
        if !self.pending.is_empty() {
            let need = frame_bytes - self.pending.len();
            let take = need.min(data.len());
            self.pending.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.pending.len() < frame_bytes {
                return;
            }
            let frame = std::mem::take(&mut self.pending);
            self.take_frame(&frame);
        }
        let whole = data.len() / frame_bytes * frame_bytes;
        for frame in data[..whole].chunks_exact(frame_bytes) {
            self.take_frame(frame);
        }
        self.pending.extend_from_slice(&data[whole..]);
    }

    fn take_frame(&mut self, frame: &[u8]) {
        // A track longer than the caller's figure ends in the last bucket.
        let bucket = ((u128::from(self.frame) * self.buckets as u128)
            / u128::from(self.total_frames))
        .min(self.buckets as u128 - 1) as usize;
        for channel in 0..PEAK_CHANNELS {
            let sample = i16::from_le_bytes([frame[channel * 2], frame[channel * 2 + 1]]);
            let level = sample.unsigned_abs();
            let slot = &mut self.peaks[bucket * PEAK_CHANNELS + channel];
            if level > *slot {
                *slot = level;
            }
        }
        self.frame += 1;
    }

    /// Frames (one sample per channel) taken so far.
    pub fn frames(&self) -> u64 {
        self.frame
    }

    pub fn finish(self, duration_ms: u64) -> AudioPeaks {
        AudioPeaks {
            buckets: self.buckets as u32,
            duration_ms,
            // 32768 (full scale) maps to 255.
            peaks: self
                .peaks
                .iter()
                .map(|level| ((u32::from(*level) * 255 + 16_384) / 32_768).min(255) as u8)
                .collect(),
        }
    }
}

/// Peaks of audio track `audio_index` (0 is the first audio stream of the
/// file) over `duration_ms`, in `buckets` equal parts.
pub async fn audio_peaks(
    path: impl AsRef<Path>,
    audio_index: u32,
    duration_ms: u64,
    buckets: u32,
) -> Result<AudioPeaks, MediaError> {
    let path = path.as_ref();
    if !path.is_file() {
        return Err(MediaError::NotAFile(path.display().to_string()));
    }
    let mut command = Command::from(kinodisc_toolchain::background_command(resolve_binary(
        "ffmpeg",
    )));
    command
        .args(["-hide_banner", "-nostats", "-loglevel", "error"])
        .arg("-protocol_whitelist")
        .arg(MEDIA_PROTOCOL_WHITELIST)
        .arg("-i")
        .arg(path)
        .arg("-map")
        .arg(format!("0:a:{audio_index}"))
        .args(["-vn", "-sn", "-dn"])
        .args(["-ac", "2", "-ar"])
        .arg(PEAK_SAMPLE_RATE.to_string())
        .args(["-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::Io(std::io::Error::other("ffmpeg sin salida estándar")))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| MediaError::Io(std::io::Error::other("ffmpeg sin salida de errores")))?;
    // The error text is read apart so that a full pipe never stalls FFmpeg.
    let errors = tokio::spawn(async move {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text).await;
        text
    });

    let mut collector = PeakCollector::new(buckets, duration_ms);
    let read = async {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let count = stdout.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            collector.push(&buffer[..count]);
        }
        child.wait().await
    };
    // Decoding only the sound of a feature film takes well under a minute.
    let status = tokio::time::timeout(Duration::from_secs(30 * 60), read)
        .await
        .map_err(|_| MediaError::Timeout)??;
    if !status.success() {
        let stderr = errors.await.unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr);
        // FFmpeg's own words for a `-map` that finds nothing: the file has
        // no such track (a video without sound, or fewer tracks).
        if stderr.contains("matches no streams") {
            return Err(MediaError::NoAudioTrack(audio_index + 1));
        }
        return Err(MediaError::FfmpegFailed {
            code: status.code().unwrap_or(-1),
            stderr: stderr.chars().take(400).collect(),
        });
    }
    Ok(collector.finish(duration_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(frames: &[(i16, i16)]) -> Vec<u8> {
        frames
            .iter()
            .flat_map(|(left, right)| {
                let mut bytes = left.to_le_bytes().to_vec();
                bytes.extend(right.to_le_bytes());
                bytes
            })
            .collect()
    }

    #[test]
    fn peaks_fall_in_the_bucket_of_their_time() {
        // One second at 8000 Hz in 16 buckets: 500 frames per bucket.
        let mut frames = vec![(0i16, 0i16); 8_000];
        frames[10] = (16_384, -8_192);
        frames[7_999] = (-32_768, 100);
        let mut collector = PeakCollector::new(16, 1_000);
        collector.push(&pcm(&frames));
        assert_eq!(collector.frames(), 8_000);
        let peaks = collector.finish(1_000);
        assert_eq!(peaks.buckets, 16);
        assert_eq!(peaks.peaks.len(), 32);
        assert_eq!((peaks.peaks[0], peaks.peaks[1]), (128, 64));
        assert_eq!((peaks.peaks[30], peaks.peaks[31]), (255, 1));
        assert!(peaks.peaks[2..30].iter().all(|level| *level == 0));
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_bytes_arrive() {
        let frames: Vec<(i16, i16)> = (0..4_000)
            .map(|index| {
                (
                    ((index * 37) % 20_000) as i16 - 10_000,
                    ((index * 91) % 30_000) as i16 - 15_000,
                )
            })
            .collect();
        let bytes = pcm(&frames);
        let mut whole = PeakCollector::new(32, 500);
        whole.push(&bytes);
        let mut pieces = PeakCollector::new(32, 500);
        // 7 bytes at a time: every frame is cut somewhere.
        for chunk in bytes.chunks(7) {
            pieces.push(chunk);
        }
        assert_eq!(pieces.frames(), 4_000);
        assert_eq!(whole.finish(500), pieces.finish(500));
    }

    #[test]
    fn a_longer_track_ends_in_the_last_bucket() {
        // The caller said 1 s and the track has 1.5 s.
        let mut frames = vec![(0i16, 0i16); 12_000];
        frames[11_999] = (32_767, 32_767);
        let mut collector = PeakCollector::new(16, 1_000);
        collector.push(&pcm(&frames));
        let peaks = collector.finish(1_000);
        assert_eq!((peaks.peaks[30], peaks.peaks[31]), (255, 255));
    }

    #[test]
    fn the_bucket_count_is_kept_inside_its_limits() {
        assert_eq!(
            PeakCollector::new(1, 1_000).finish(1_000).buckets,
            MIN_BUCKETS
        );
        assert_eq!(
            PeakCollector::new(1_000_000, 1_000).finish(1_000).buckets,
            MAX_BUCKETS
        );
    }
}

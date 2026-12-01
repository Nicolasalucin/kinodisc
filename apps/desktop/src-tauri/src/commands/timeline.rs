//! What the trim timeline of 1.3.7 shows besides the pictures: the outline
//! of the sound (also the level meter) and the kind of the picture under the
//! playhead.

use super::media::{cache_dir, create_private_dir, path_fingerprint, resolve_media_path};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Peaks of one audio track: `peaks[bucket * 2]` is the left channel and
/// `peaks[bucket * 2 + 1]` the right one, 0 (silence) to 255 (full scale).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AudioPeaks {
    pub buckets: u32,
    pub duration_ms: u32,
    pub peaks: Vec<u8>,
}

/// How a picture is coded: whole (I), from earlier ones (P), or from earlier
/// and later ones (B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PictureKind {
    I,
    P,
    B,
}

fn peaks_cache_file(source: &Path, audio_index: u32, duration_ms: u32, buckets: u32) -> PathBuf {
    cache_dir("peaks").join(format!(
        "{}-a{audio_index}-d{duration_ms}-b{buckets}.peaks",
        path_fingerprint(source)
    ))
}

/// Peaks of audio track `audio_index` (0 is the first audio stream of the
/// file) over `duration_ms`, in `buckets` equal parts (16 to 8192). The
/// answer is kept in the cache, keyed by the file's path, size and date.
#[tauri::command]
#[specta::specta]
pub async fn media_audio_peaks(
    path: String,
    audio_index: u32,
    duration_ms: u32,
    buckets: u32,
) -> Result<AudioPeaks, String> {
    let source = resolve_media_path(&path)?;
    if !source.is_file() {
        return Err(format!(
            "El vídeo no existe o no es accesible: {}",
            source.display()
        ));
    }
    let buckets = buckets.clamp(
        kinodisc_media::waveform::MIN_BUCKETS,
        kinodisc_media::waveform::MAX_BUCKETS,
    );
    let cached = peaks_cache_file(&source, audio_index, duration_ms, buckets);
    let wanted = buckets as usize * kinodisc_media::waveform::PEAK_CHANNELS;
    if let Ok(peaks) = std::fs::read(&cached) {
        if peaks.len() == wanted {
            return Ok(AudioPeaks {
                buckets,
                duration_ms,
                peaks,
            });
        }
    }
    let found = kinodisc_media::waveform::audio_peaks(
        &source,
        audio_index,
        u64::from(duration_ms),
        buckets,
    )
    .await
    .map_err(|error| format!("No se pudo leer el sonido del vídeo: {error}"))?;
    // A unique sibling renamed into place: a crash or two requests at once
    // never leave half a file in the cache.
    if let Some(dir) = cached.parent() {
        if create_private_dir(dir).is_ok() {
            let part = cached.with_extension(format!("{}.part", uuid::Uuid::new_v4().simple()));
            if std::fs::write(&part, &found.peaks).is_ok()
                && std::fs::rename(&part, &cached).is_err()
            {
                let _ = std::fs::remove_file(&part);
            }
        }
    }
    Ok(AudioPeaks {
        buckets: found.buckets,
        duration_ms,
        peaks: found.peaks,
    })
}

/// The kind of the picture shown at `time_ms` of the video, or `None` when
/// the file names no picture there.
#[tauri::command]
#[specta::specta]
pub async fn media_picture_kind(path: String, time_ms: u32) -> Result<Option<PictureKind>, String> {
    let source = resolve_media_path(&path)?;
    if !source.is_file() {
        return Err(format!(
            "El vídeo no existe o no es accesible: {}",
            source.display()
        ));
    }
    let kind = kinodisc_media::picture::picture_kind_at(&source, u64::from(time_ms))
        .await
        .map_err(|error| format!("No se pudo leer el tipo de imagen: {error}"))?;
    Ok(kind.map(|kind| match kind {
        kinodisc_media::picture::PictureKind::I => PictureKind::I,
        kinodisc_media::picture::PictureKind::P => PictureKind::P,
        kinodisc_media::picture::PictureKind::B => PictureKind::B,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_name_changes_with_every_parameter() {
        let source = Path::new("no-such-video.mkv");
        let base = peaks_cache_file(source, 0, 60_000, 1_024);
        assert_ne!(base, peaks_cache_file(source, 1, 60_000, 1_024));
        assert_ne!(base, peaks_cache_file(source, 0, 60_001, 1_024));
        assert_ne!(base, peaks_cache_file(source, 0, 60_000, 2_048));
        assert_ne!(
            base,
            peaks_cache_file(Path::new("other.mkv"), 0, 60_000, 1_024)
        );
        assert_eq!(base, peaks_cache_file(source, 0, 60_000, 1_024));
    }
}

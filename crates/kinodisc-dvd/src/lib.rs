//! DVD-Video encoding and authoring pipeline: MPEG-2 two-pass video, AC-3
//! audio, MPEG-PS multiplexing and dvdauthor XML generation.

pub mod authoring;
pub mod native_author;
pub mod pulldown;

pub use authoring::{
    apply_layer_break, apply_region_mask, build_dvdauthor_xml, write_dvdauthor_xml, AuthorError,
    AuthoredAudioTrack, AuthoredButton, AuthoredSubtitleTrack, AuthoringRequest, DvdAuthor,
    EpisodeFile, LayerBreakReport, RenderedMenu, VMG_REGION_OFFSET,
};

use kinodisc_domain::{
    AspectRatio, ButtonShapeMask, DvdProfile, FrameRange, FrameRate, MenuScaleMode, TvStandard,
    VideoScaleMode,
};
use kinodisc_toolchain::{resolve_binary, CpuUsage, MEDIA_PROTOCOL_WHITELIST};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout, Command};
use tokio::sync::mpsc;

pub const CRATE_NAME: &str = "kinodisc-dvd";

pub const DVD_MAX_VIDEO_KBPS: u32 = 9_800;
pub const DVD_MAX_TOTAL_KBPS: u32 = 10_080;
pub const DVD_VBV_BITS: u32 = 1_835_008;
pub const DVD_MUX_OVERHEAD_PPM: u32 = 25_000;
pub const HALF_D1_AFTER_MS: u64 = 9_000_000;
/// A single FFmpeg stage may legitimately run for hours on slow hardware, but
/// an unresponsive process must not block a render forever.
pub const DVD_STAGE_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);
/// A motion menu writes a frame many times a second; this long without a
/// new frame or byte means FFmpeg hung. FFmpeg keeps printing its progress
/// lines while it is stuck, so the watchdog follows the values, not the
/// lines (1.3 QA).
pub const MOTION_MENU_STALL: Duration = Duration::from_secs(75);
/// Tries of a motion menu before the render fails: a hang is not
/// deterministic.
const MOTION_MENU_TRIES: u32 = 4;
/// Progress stage sent when a stuck motion menu is encoded again.
pub const MOTION_MENU_RETRY: &str = "motion-menu-retry";

#[derive(Debug, Clone)]
pub struct VideoEncodeConfig {
    pub video_kbps: u32,
    pub maxrate_kbps: u32,
    pub profile: DvdProfile,
    pub standard: TvStandard,
    pub aspect: AspectRatio,
    pub gop_frames: u16,
    pub b_frames: u8,
    pub interlaced: bool,
    pub top_field_first: bool,
    pub scale_mode: VideoScaleMode,
    /// Runs before the scale chain: what the source's colour matrix is when
    /// the file does not say (`DiscColour::source_filter`), then the picture
    /// fixes (crop, rotate, colour…).
    pub pre_filter: Option<String>,
    /// The slow first pass of 1.3.0 and before.
    pub full_first_pass: bool,
    /// NTSC only: store a 23.976/24 fps film as 23.976 pictures with 3:2
    /// repeat flags (`pulldown`) instead of repeating one picture in five.
    pub film_pulldown: bool,
}

impl VideoEncodeConfig {
    /// Pictures per second the encoder stores, as a fraction.
    pub const fn coded_rate(&self) -> (u64, u64) {
        match self.standard {
            TvStandard::Ntsc if self.film_pulldown => (24_000, 1_001),
            TvStandard::Ntsc => (30_000, 1_001),
            TvStandard::Pal => (25, 1),
        }
    }

    /// GOP length in stored pictures: with repeat flags a GOP may last 36
    /// fields, which is 14 film pictures.
    pub fn gop_pictures(&self) -> u16 {
        if self.film_pulldown {
            self.gop_frames.min(pulldown::FILM_GOP_PICTURES)
        } else {
            self.gop_frames
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioEncodeConfig {
    pub source_stream: u32,
    pub bitrate_kbps: u16,
    pub channels: u8,
    pub sample_rate: u32,
    /// Mastering filter (loudnorm/channel matrix) inserted before gain/delay.
    pub pre_filter: Option<String>,
    /// Per-track gain applied with `volume`.
    pub gain_db: f32,
    /// Desfase aplicado con `adelay` (positivo) o `atrim` (negativo).
    pub delay_ms: i32,
    /// Effective program duration for padding a negative delay. Zero keeps the
    /// legacy trim-only behavior.
    pub duration_ms: u64,
    /// Silence of `duration_ms` instead of a source stream: a title whose
    /// video has no sound still carries the AC-3 stream the disc declares.
    pub silent: bool,
}

#[derive(Debug, Clone)]
pub struct EncodeRequest {
    pub input: PathBuf,
    pub output_dir: PathBuf,
    pub stem: String,
    pub video: VideoEncodeConfig,
    pub audio_tracks: Vec<AudioEncodeConfig>,
    pub trim: Option<FrameRange>,
    pub trim_start_ms: Option<u64>,
    pub trim_end_ms: Option<u64>,
    pub fps: FrameRate,
    /// Job-scoped passlog path so concurrent renders never share statistics.
    pub passlog: PathBuf,
}

#[derive(Debug, Clone)]
pub struct EncodeOutputs {
    pub video_m2v: PathBuf,
    pub audio_ac3: Vec<PathBuf>,
    pub muxed_mpg: PathBuf,
    pub passlog: PathBuf,
}

#[derive(Debug, Clone)]
pub struct EncodeProgress {
    pub stage: &'static str,
    pub out_time_us: u64,
    pub speed_x: Option<f32>,
    pub fps: Option<f32>,
}

pub type EncodeProgressSink = mpsc::Sender<EncodeProgress>;

/// What the analysis pass found, for a disc-wide bitrate split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstPassReport {
    /// Video kb/s the first pass was asked for.
    pub pass1_kbps: u32,
    /// The pass ran again with the lower quantiser floor.
    pub low_floor: bool,
    /// Video kb/s the (last) first pass spent.
    pub spent_kbps: Option<f64>,
    /// Sum over frames of bits × quantiser scale: the bits a frame would
    /// take at quantiser 1. Shares of a disc in proportion to it give every
    /// episode about the same quantiser (the same quality).
    pub complexity: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PassStats {
    kbps: f64,
    complexity: f64,
}

/// Rate and complexity of an FFmpeg MPEG-2 first-pass log (see
/// `first_pass_percent_of` for the line format; `q` is in lambda units,
/// 118 per quantiser step).
fn first_pass_stats_of(log: &str, rate: (u64, u64)) -> Option<PassStats> {
    let mut frames = 0u64;
    let mut bits_total = 0f64;
    let mut complexity = 0f64;
    for line in log.lines().filter(|line| line.starts_with("in:")) {
        frames += 1;
        let mut bits = 0f64;
        let mut q = 0f64;
        for field in line.split(' ') {
            let Some((name, value)) = field.split_once(':') else {
                continue;
            };
            let value = value.trim_end_matches(';');
            match name {
                "itex" | "ptex" | "mv" | "misc" => bits += value.parse::<f64>().unwrap_or(0.0),
                "q" => q = value.parse::<f64>().unwrap_or(0.0),
                _ => {}
            }
        }
        bits_total += bits;
        complexity += bits * (q / 118.0).max(1.0);
    }
    let (num, den) = rate;
    if frames == 0 || num == 0 || den == 0 {
        return None;
    }
    let seconds = frames as f64 * den as f64 / num as f64;
    Some(PassStats {
        kbps: bits_total / seconds / 1000.0,
        complexity,
    })
}

#[derive(Debug, Clone)]
pub struct MenuEncodeRequest {
    pub background_png: PathBuf,
    pub audio_ac3: Option<PathBuf>,
    pub output_mpg: PathBuf,
    pub duration_ms: u64,
    pub standard: TvStandard,
    pub aspect: AspectRatio,
    pub video_kbps: u32,
    pub maxrate_kbps: u32,
    pub fps: FrameRate,
}

#[derive(Debug, Clone)]
pub struct MotionButtonEncode {
    pub input: PathBuf,
    pub mask_png: Option<PathBuf>,
    pub source_start_ms: u64,
    pub loop_duration_ms: u64,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub shape_mask: ButtonShapeMask,
    /// `DiscColour::source_filter` of the clip.
    pub source_colour: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MotionMenuTransition {
    pub input: PathBuf,
    pub duration_ms: u64,
    pub easing: kinodisc_domain::TransitionEasing,
    /// `DiscColour::source_filter` of the clip.
    pub source_colour: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MotionMenuEncodeRequest {
    /// Fondo compuesto sin botones (PNG) o vídeo de fondo de menú.
    pub background: PathBuf,
    pub background_is_video: bool,
    /// `DiscColour::source_filter` of a video background.
    pub background_colour: Option<String>,
    /// Textos, sombras, marcos e iconos con transparencia.
    pub labels_overlay: PathBuf,
    pub buttons: Vec<MotionButtonEncode>,
    pub audio_ac3: Option<PathBuf>,
    pub output_mpg: PathBuf,
    pub duration_ms: u64,
    pub standard: TvStandard,
    pub aspect: AspectRatio,
    pub fps: FrameRate,
    pub video_kbps: u32,
    pub maxrate_kbps: u32,
    pub dim_percent: u8,
    pub blur_px: u8,
    pub scale_mode: MenuScaleMode,
    pub transition: Option<MotionMenuTransition>,
}

impl EncodeRequest {
    pub fn video_m2v(&self) -> PathBuf {
        self.output_dir.join(format!("{}.m2v", self.stem))
    }

    pub fn audio_ac3(&self, index: usize) -> PathBuf {
        if self.audio_tracks.len() <= 1 {
            self.output_dir.join(format!("{}.ac3", self.stem))
        } else {
            self.output_dir
                .join(format!("{}.a{}.ac3", self.stem, index + 1))
        }
    }

    pub fn muxed_mpg(&self) -> PathBuf {
        self.output_dir.join(format!("{}.mpg", self.stem))
    }

    pub fn passlog(&self) -> PathBuf {
        self.passlog.clone()
    }

    pub fn validate(&self) -> Result<(), EncodeError> {
        if self.stem.trim().is_empty() || self.stem.contains('/') || self.stem.contains('\\') {
            return Err(EncodeError::InvalidConfig(
                "el nombre base de salida no es válido".to_string(),
            ));
        }
        if self.video.video_kbps == 0 || self.video.video_kbps > DVD_MAX_VIDEO_KBPS {
            return Err(EncodeError::InvalidConfig(format!(
                "bitrate de video fuera de rango: {} kbps",
                self.video.video_kbps
            )));
        }
        if self.video.maxrate_kbps < self.video.video_kbps
            || self.video.maxrate_kbps > DVD_MAX_VIDEO_KBPS
        {
            return Err(EncodeError::InvalidConfig(format!(
                "maxrate inválido: {} kbps",
                self.video.maxrate_kbps
            )));
        }
        let audio_total_kbps: u32 = self
            .audio_tracks
            .iter()
            .map(|audio| audio.bitrate_kbps as u32)
            .sum();
        if self.video.maxrate_kbps + audio_total_kbps + 100 > DVD_MAX_TOTAL_KBPS {
            return Err(EncodeError::InvalidConfig(
                "la suma de video y audio supera el máximo de DVD".to_string(),
            ));
        }
        if self.video.gop_frames == 0 {
            return Err(EncodeError::InvalidConfig(
                "el GOP no puede ser cero".to_string(),
            ));
        }
        if self.video.film_pulldown
            && (self.video.standard != TvStandard::Ntsc || self.video.interlaced)
        {
            return Err(EncodeError::InvalidConfig(
                "las marcas de repetición solo valen para vídeo progresivo en NTSC".to_string(),
            ));
        }
        for audio in &self.audio_tracks {
            if !kinodisc_domain::ac3_bitrate_supported(audio.bitrate_kbps, audio.channels) {
                return Err(EncodeError::InvalidConfig(format!(
                    "bitrate AC-3 no soportado: {} kbps",
                    audio.bitrate_kbps
                )));
            }
            if audio.sample_rate != 48_000 {
                return Err(EncodeError::InvalidConfig(
                    "DVD exige audio AC-3 a 48 kHz".to_string(),
                ));
            }
            if !matches!(audio.channels, 1 | 2 | 6) {
                return Err(EncodeError::InvalidConfig(
                    "DVD solo admite 1, 2 o 6 canales AC-3".to_string(),
                ));
            }
        }
        if let Some(trim) = self.trim {
            if !trim.is_valid() {
                return Err(EncodeError::InvalidConfig(
                    "el rango de recorte no es válido".to_string(),
                ));
            }
            if !self.fps.is_valid() {
                return Err(EncodeError::InvalidConfig(
                    "la cadencia del recorte no es válida".to_string(),
                ));
            }
        }
        if let (Some(start), Some(end)) = (self.trim_start_ms, self.trim_end_ms) {
            if end <= start {
                return Err(EncodeError::InvalidConfig(
                    "el fin del recorte debe ser posterior al inicio".to_string(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum EncodeError {
    #[error("configuración de codificación inválida: {0}")]
    InvalidConfig(String),
    #[error("no se pudo preparar el directorio de salida: {0}")]
    Io(#[from] std::io::Error),
    #[error("FFmpeg falló en {} con código {code}: {stderr}", stage_label(stage))]
    Ffmpeg {
        stage: &'static str,
        code: i32,
        stderr: String,
    },
    #[error("FFmpeg excedió el tiempo máximo en {}", stage_label(.0))]
    Timeout(&'static str),
    #[error("FFmpeg dejó de avanzar en {}", stage_label(.0))]
    Stalled(&'static str),
    #[error("no se pudieron escribir las marcas de repetición: {0}")]
    Pulldown(#[from] pulldown::PulldownError),
    /// The source's MPEG-2 cannot go on the DVD as it is (`DvdEncoder::copy`).
    #[error("el vídeo no se puede copiar sin recodificar: {0}")]
    NotCopyable(String),
}

/// Longest PAL GOP the DVD allows, in fields (15 pictures).
pub const PAL_MAX_GOP_FIELDS: u32 = 30;

/// A stage in words, for error messages.
fn stage_label(stage: &str) -> &str {
    match stage {
        "pass1" => "la primera pasada",
        "pass2" => "la segunda pasada",
        "audio" => "el audio",
        "mux" => "la unión de audio y vídeo",
        "copy" => "la copia del vídeo",
        "menu" => "un menú",
        "motion-menu" => "un menú animado",
        other => other,
    }
}

#[derive(Debug, Clone)]
pub struct DvdEncoder {
    pub ffmpeg: PathBuf,
    /// Threads and priority of the encoder processes (never the output).
    pub cpu: CpuUsage,
}

impl Default for DvdEncoder {
    fn default() -> Self {
        Self::new(resolve_binary("ffmpeg"))
    }
}

impl DvdEncoder {
    pub fn new(ffmpeg: impl Into<PathBuf>) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            cpu: CpuUsage::default(),
        }
    }

    pub fn with_cpu(mut self, cpu: CpuUsage) -> Self {
        self.cpu = cpu;
        self
    }

    pub async fn encode(&self, request: &EncodeRequest) -> Result<EncodeOutputs, EncodeError> {
        self.encode_with_progress(request, None).await
    }

    pub async fn encode_with_progress(
        &self,
        request: &EncodeRequest,
        progress: Option<EncodeProgressSink>,
    ) -> Result<EncodeOutputs, EncodeError> {
        let first = self.first_pass(request, progress.as_ref()).await?;
        self.finish(request, &first, progress.as_ref()).await
    }

    /// The analysis pass alone. A disc-wide bitrate split runs this for every
    /// episode first, then `finish` with each episode's share; `encode` runs
    /// both with the same request and does what it always did.
    pub async fn first_pass(
        &self,
        request: &EncodeRequest,
        progress: Option<&EncodeProgressSink>,
    ) -> Result<FirstPassReport, EncodeError> {
        request.validate()?;
        std::fs::create_dir_all(&request.output_dir)?;

        let pass1 = build_pass1_args(request);
        run_stage(&self.ffmpeg, self.cpu, &pass1, "pass1", progress).await?;

        // Easy video on a disc with room: the first pass could not spend the
        // bitrate, so both passes run with the lower quantiser floor. Still
        // two passes: the first one is done again, not skipped.
        let spend = first_pass_percent(request).is_some_and(|share| share < SPEND_BELOW_PERCENT);
        if spend {
            let pass1 = with_low_quant_floor(pass1);
            run_stage(&self.ffmpeg, self.cpu, &pass1, "pass1", progress).await?;
        }
        let stats = std::fs::read_to_string(passlog_file(request))
            .ok()
            .and_then(|log| first_pass_stats_of(&log, request.video.coded_rate()));
        Ok(FirstPassReport {
            pass1_kbps: request.video.video_kbps,
            low_floor: spend,
            spent_kbps: stats.map(|stats| stats.kbps),
            complexity: stats.map(|stats| stats.complexity),
        })
    }

    /// The final pass, audio and mux after `first_pass`. `request` may ask
    /// for another bitrate than the first pass did: when the first pass spent
    /// under `SPEND_BELOW_PERCENT` of the new rate with the default floor,
    /// it is done again with the lower floor, as `encode` would have; when
    /// the new rate takes another DC precision, it is done again too (both
    /// passes must code the same way).
    pub async fn finish(
        &self,
        request: &EncodeRequest,
        first: &FirstPassReport,
        progress: Option<&EncodeProgressSink>,
    ) -> Result<EncodeOutputs, EncodeError> {
        request.validate()?;
        std::fs::create_dir_all(&request.output_dir)?;
        let under_spent = !first.low_floor
            && first.spent_kbps.is_some_and(|kbps| {
                kbps * 100.0 < SPEND_BELOW_PERCENT as f64 * f64::from(request.video.video_kbps)
            });
        let other_dc = dc_precision(first.pass1_kbps) != dc_precision(request.video.video_kbps);
        let spend = first.low_floor || under_spent;
        if under_spent || other_dc {
            let mut pass1 = build_pass1_args(request);
            if spend {
                pass1 = with_low_quant_floor(pass1);
            }
            run_stage(&self.ffmpeg, self.cpu, &pass1, "pass1", progress).await?;
        }

        let mut pass2 = build_pass2_args(request);
        if spend {
            pass2 = with_low_quant_floor(pass2);
        }
        let progress = progress.cloned();
        run_stage(&self.ffmpeg, self.cpu, &pass2, "pass2", progress.as_ref()).await?;
        if request.video.film_pulldown {
            flag_film_pictures(request.video_m2v()).await?;
        }

        self.audio_and_mux(request, progress.as_ref()).await
    }

    /// The episode's MPEG-2 video copied as it is, with no encode (owner,
    /// 2026-12-02: «anotalo para la siguiente version», copy without
    /// re-encoding on DVD). The plan only allows it for a compliant source
    /// (`kinodisc_plan::dvd_copy_decision`); the copied stream is checked
    /// here against the DVD limits (buffer, peak rate, GOP length, coded
    /// frame rate), and one that breaks them is refused with
    /// `EncodeError::NotCopyable` so the caller encodes it instead. Run
    /// before the disc is shared out, so a refused copy is encoded at a rate
    /// of its own (F-870). `copy_finish` adds the audio and muxes.
    pub async fn copy_video(
        &self,
        request: &EncodeRequest,
        progress: Option<&EncodeProgressSink>,
    ) -> Result<(), EncodeError> {
        std::fs::create_dir_all(&request.output_dir)?;
        let args = build_copy_args(request);
        run_stage(&self.ffmpeg, self.cpu, &args, "copy", progress).await?;
        let m2v = request.video_m2v();
        let checked = m2v.clone();
        let (summary, header) = tokio::task::spawn_blocking(move || {
            Ok::<_, EncodeError>((
                pulldown::inspect(&checked)?,
                read_sequence_header(&checked)?,
            ))
        })
        .await
        .map_err(|error| EncodeError::Io(std::io::Error::other(error)))??;
        let pal = request.video.standard == TvStandard::Pal;
        let limit = if pal {
            PAL_MAX_GOP_FIELDS
        } else {
            pulldown::NTSC_MAX_GOP_FIELDS
        };
        let field_rate = if pal { 50.0 } else { 59.94 };
        let mut problems = Vec::new();
        if summary.frame_rate_code != if pal { 3 } else { 4 } {
            problems.push(format!(
                "la cadencia guardada no es la del DVD {} (código {})",
                if pal { "PAL" } else { "NTSC" },
                summary.frame_rate_code
            ));
        }
        if summary.gops == 0 || summary.max_gop_fields > limit {
            problems.push(
                format!(
                    "tiene una imagen completa cada {:.1} s y el DVD admite cada {:.1} s como máximo",
                    f64::from(summary.max_gop_fields) / field_rate,
                    f64::from(limit) / field_rate
                )
                .replace('.', ","),
            );
        }
        match header {
            Some(header) if header.vbv_bits > u64::from(DVD_VBV_BITS) => problems.push(format!(
                "su memoria de lectura (búfer) es de {} KB y el DVD admite {} KB",
                header.vbv_bits / 8 / 1000,
                u64::from(DVD_VBV_BITS) / 8 / 1000
            )),
            Some(header) if header.bitrate_bps > u64::from(DVD_MAX_VIDEO_KBPS) * 1000 => problems
                .push(format!(
                    "declara picos de {} kb/s y el DVD admite {DVD_MAX_VIDEO_KBPS}",
                    header.bitrate_bps / 1000
                )),
            Some(_) => {}
            None => problems.push("no se pudo leer la cabecera del vídeo".to_string()),
        }
        if !problems.is_empty() {
            let _ = std::fs::remove_file(&m2v);
            return Err(EncodeError::NotCopyable(problems.join("; ")));
        }
        Ok(())
    }

    /// Audio and mux after `copy_video`.
    pub async fn copy_finish(
        &self,
        request: &EncodeRequest,
        progress: Option<&EncodeProgressSink>,
    ) -> Result<EncodeOutputs, EncodeError> {
        self.audio_and_mux(request, progress).await
    }

    async fn audio_and_mux(
        &self,
        request: &EncodeRequest,
        progress: Option<&EncodeProgressSink>,
    ) -> Result<EncodeOutputs, EncodeError> {
        let mut audio_ac3 = Vec::with_capacity(request.audio_tracks.len());
        for index in 0..request.audio_tracks.len() {
            let audio = build_audio_args(request, index);
            run_stage(&self.ffmpeg, self.cpu, &audio, "audio", progress).await?;
            audio_ac3.push(request.audio_ac3(index));
        }

        let mux = build_mux_args(request);
        run_stage(&self.ffmpeg, self.cpu, &mux, "mux", progress).await?;

        Ok(EncodeOutputs {
            video_m2v: request.video_m2v(),
            audio_ac3,
            muxed_mpg: request.muxed_mpg(),
            passlog: request.passlog(),
        })
    }

    pub async fn encode_menu_with_progress(
        &self,
        request: &MenuEncodeRequest,
        progress: Option<EncodeProgressSink>,
    ) -> Result<PathBuf, EncodeError> {
        if request.duration_ms == 0 || !request.fps.is_valid() {
            return Err(EncodeError::InvalidConfig(
                "duración o cadencia del menú inválidas".to_string(),
            ));
        }
        if request.video_kbps == 0
            || request.video_kbps > DVD_MAX_VIDEO_KBPS
            || request.maxrate_kbps < request.video_kbps
            || request.maxrate_kbps > DVD_MAX_VIDEO_KBPS
        {
            return Err(EncodeError::InvalidConfig(
                "bitrate de menú inválido".to_string(),
            ));
        }
        if let Some(parent) = request.output_mpg.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let args = build_menu_encode_args(request);
        run_stage(&self.ffmpeg, self.cpu, &args, "menu", progress.as_ref()).await?;
        Ok(request.output_mpg.clone())
    }

    pub async fn encode_motion_menu_with_progress(
        &self,
        request: &MotionMenuEncodeRequest,
        progress: Option<EncodeProgressSink>,
    ) -> Result<PathBuf, EncodeError> {
        if request.duration_ms == 0 || !request.fps.is_valid() {
            return Err(EncodeError::InvalidConfig(
                "duración o cadencia del menú animado inválidas".to_string(),
            ));
        }
        if request.video_kbps == 0
            || request.video_kbps > DVD_MAX_VIDEO_KBPS
            || request.maxrate_kbps < request.video_kbps
            || request.maxrate_kbps > DVD_MAX_VIDEO_KBPS
        {
            return Err(EncodeError::InvalidConfig(
                "bitrate de menú animado inválido".to_string(),
            ));
        }
        if request
            .buttons
            .iter()
            .any(|button| button.width == 0 || button.height == 0)
        {
            return Err(EncodeError::InvalidConfig(
                "un botón animado tiene geometría vacía".to_string(),
            ));
        }
        if let Some(parent) = request.output_mpg.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let first_args = build_motion_menu_args(request);
        let mut attempt = 0;
        loop {
            attempt += 1;
            // Retries run the filter graph on one thread: the hang is a race
            // at the end of the graph (same byte every time, not every time).
            let args = if attempt == 1 {
                first_args.clone()
            } else {
                single_threaded_filters(&first_args)
            };
            match run_stage_watched(
                &self.ffmpeg,
                self.cpu,
                &args,
                "motion-menu",
                progress.as_ref(),
                Some(MOTION_MENU_STALL),
            )
            .await
            {
                // A hang is not deterministic: the same menu rendered on the
                // next try in 1.3 QA.
                Err(EncodeError::Stalled(_)) if attempt < MOTION_MENU_TRIES => {
                    if let Some(sink) = &progress {
                        let _ = sink
                            .send(EncodeProgress {
                                stage: MOTION_MENU_RETRY,
                                out_time_us: 0,
                                speed_x: None,
                                fps: None,
                            })
                            .await;
                    }
                    continue;
                }
                result => result?,
            }
            break;
        }
        Ok(request.output_mpg.clone())
    }
}

/// Rewrites the 23.976 stream as a 29.97 stream with repeat flags, in place.
async fn flag_film_pictures(video_m2v: PathBuf) -> Result<(), EncodeError> {
    let flagged = video_m2v.with_extension("pulldown.m2v");
    tokio::task::spawn_blocking(move || -> Result<(), EncodeError> {
        pulldown::apply_soft_pulldown(&video_m2v, &flagged)?;
        std::fs::rename(&flagged, &video_m2v)?;
        Ok(())
    })
    .await
    .map_err(|error| EncodeError::Io(std::io::Error::other(error)))?
}

/// `args` with the filter graph on one thread (output bytes do not change:
/// the encoder's own threads stay as they are).
fn single_threaded_filters(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut added = false;
    for arg in args {
        if !added && arg == "-filter_complex" {
            out.extend(["-filter_complex_threads".to_string(), "1".to_string()]);
            added = true;
        }
        out.push(arg.clone());
    }
    out
}

async fn run_stage(
    ffmpeg: &Path,
    cpu: CpuUsage,
    args: &[String],
    stage: &'static str,
    progress: Option<&EncodeProgressSink>,
) -> Result<(), EncodeError> {
    run_stage_watched(ffmpeg, cpu, args, stage, progress, None).await
}

/// `run_stage` that kills FFmpeg when its `-progress` values (frame, time,
/// size) stop changing for `stall`.
async fn run_stage_watched(
    ffmpeg: &Path,
    cpu: CpuUsage,
    args: &[String],
    stage: &'static str,
    progress: Option<&EncodeProgressSink>,
    stall: Option<Duration>,
) -> Result<(), EncodeError> {
    let args = kinodisc_toolchain::dc_precision_for_ffmpeg(
        &kinodisc_toolchain::with_thread_limit(args, cpu.encoder_threads()),
        kinodisc_toolchain::mpeg2_has_intra_dc_precision(ffmpeg),
    );
    let mut child = Command::from(kinodisc_toolchain::encoder_command(ffmpeg, cpu))
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| EncodeError::InvalidConfig("no se pudo capturar stdout".to_string()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| EncodeError::InvalidConfig("no se pudo capturar stderr".to_string()))?;
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let progress_task = tokio::spawn(read_encode_progress(
        stdout,
        stage,
        progress.cloned(),
        Arc::clone(&activity),
        started,
    ));
    let stderr_task = tokio::spawn(read_stderr(stderr));
    let failure = loop {
        tokio::select! {
            status = child.wait() => break Ok(status?),
            _ = tokio::time::sleep(Duration::from_secs(5)) => {
                let elapsed = started.elapsed();
                if elapsed > DVD_STAGE_TIMEOUT {
                    break Err(EncodeError::Timeout(stage));
                }
                let quiet = elapsed
                    .saturating_sub(Duration::from_millis(activity.load(Ordering::Relaxed)));
                if stall.is_some_and(|stall| quiet > stall) {
                    break Err(EncodeError::Stalled(stage));
                }
            }
        }
    };
    let status = match failure {
        Ok(status) => status,
        Err(error) => {
            let _ = child.kill().await;
            progress_task.abort();
            stderr_task.abort();
            return Err(error);
        }
    };
    let mut task_errors = Vec::new();
    if let Err(error) = progress_task.await {
        task_errors.push(format!("tarea de progreso: {error}"));
    }
    let stderr_log = match stderr_task.await {
        Ok(log) => log,
        Err(error) => {
            task_errors.push(format!("tarea de stderr: {error}"));
            String::new()
        }
    };
    if status.success() && task_errors.is_empty() {
        Ok(())
    } else {
        let mut detail = stderr_log;
        if !task_errors.is_empty() {
            if !detail.is_empty() {
                detail.push('\n');
            }
            detail.push_str(&task_errors.join("\n"));
        }
        Err(EncodeError::Ffmpeg {
            stage,
            code: status.code().unwrap_or(-1),
            stderr: tail(&error_lines(&detail), 1_500),
        })
    }
}

/// The lines of FFmpeg's stderr that explain a failure. Its banner, stream
/// lists and metadata used to fill the message (QA 1.3.0). Without any such
/// line, the last ones.
fn error_lines(stderr: &str) -> String {
    const SIGNS: [&str; 10] = [
        "error",
        "invalid",
        "no such",
        "failed",
        "could not",
        "cannot",
        "unable",
        "denied",
        "no space",
        "not supported",
    ];
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let signs: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| {
            let lower = line.to_lowercase();
            SIGNS.iter().any(|sign| lower.contains(sign))
        })
        .collect();
    let chosen = if signs.is_empty() { &lines } else { &signs };
    chosen[chosen.len().saturating_sub(4)..].join("\n")
}

/// True when a `-progress` line shows the encode moved: a new frame count,
/// output time or output size. `progress=` and speed lines repeat while
/// FFmpeg is stuck.
pub fn progress_advanced(line: &str, last: &mut [String; 3]) -> bool {
    let slot = if let Some(value) = line.strip_prefix("frame=") {
        Some((0, value))
    } else if let Some(value) = line.strip_prefix("out_time_us=") {
        Some((1, value))
    } else {
        line.strip_prefix("total_size=").map(|value| (2, value))
    };
    match slot {
        Some((index, value)) if last[index] != value.trim() => {
            last[index] = value.trim().to_string();
            true
        }
        _ => false,
    }
}

async fn read_encode_progress(
    stdout: ChildStdout,
    stage: &'static str,
    sink: Option<EncodeProgressSink>,
    activity: Arc<AtomicU64>,
    started: Instant,
) {
    let mut lines = BufReader::new(stdout).lines();
    let mut out_time_us = 0u64;
    let mut speed_x = None;
    let mut fps = None;
    let mut last: [String; 3] = Default::default();
    while let Ok(Some(line)) = lines.next_line().await {
        if progress_advanced(&line, &mut last) {
            activity.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        if let Some(value) = line.strip_prefix("out_time_us=") {
            out_time_us = value.trim().parse().unwrap_or(out_time_us);
        } else if let Some(value) = line.strip_prefix("speed=") {
            let value = value.trim().trim_end_matches('x');
            speed_x = value.parse::<f32>().ok();
        } else if let Some(value) = line.strip_prefix("fps=") {
            fps = value.trim().parse::<f32>().ok();
        } else if line.starts_with("progress=") {
            if let Some(sink) = &sink {
                let _ = sink
                    .send(EncodeProgress {
                        stage,
                        out_time_us,
                        speed_x,
                        fps,
                    })
                    .await;
            }
        }
    }
}

async fn read_stderr(mut stderr: ChildStderr) -> String {
    let mut buffer = Vec::new();
    let _ = stderr.read_to_end(&mut buffer).await;
    String::from_utf8_lossy(&buffer).into_owned()
}

fn tail(value: &str, max_chars: usize) -> String {
    let count = value.chars().count();
    if count <= max_chars {
        value.to_string()
    } else {
        value.chars().skip(count - max_chars).collect()
    }
}

/// Builds the Lanczos scale/pad chain for the requested DVD profile.
/// The scale chain plus, for interlaced output, the field order the encoder
/// writes (`setfield`, valid in every FFmpeg version).
fn encode_filter(video: &VideoEncodeConfig) -> String {
    let mut filter = match &video.pre_filter {
        Some(pre) => format!("{pre},{}", build_scale_filter(video)),
        None => build_scale_filter(video),
    };
    if video.interlaced {
        filter.push_str(if video.top_field_first {
            ",setfield=tff"
        } else {
            ",setfield=bff"
        });
    }
    filter
}

pub fn build_scale_filter(video: &VideoEncodeConfig) -> String {
    use kinodisc_toolchain::{fit_filter, FrameFit};
    let (target_width, target_height) = target_canvas(video.standard, video.profile);
    let sar = target_sar(video.standard, video.aspect, video.profile);
    // DVD-Video only allows 29.97 (NTSC) or 25 (PAL) fps; without a conform
    // 23.976/24/30/50/60 fps sources keep an illegal MPEG-2 frame_rate_code.
    // A film with repeat flags is stored at 23.976 and flagged as 29.97
    // after the encode (`pulldown`).
    let (rate_num, rate_den) = video.coded_rate();
    // `start_time=0`: when the first picture comes late (a cut in a file
    // without an index, a video that starts after its sound) the filter
    // itself fills the gap. Left to FFmpeg, only the second pass filled it
    // (its output has a fixed rate, the first pass's null output has not),
    // met more pictures than the first pass had counted and failed with
    // "Operation not permitted" (QA `ui-137d`, F-320).
    let fps = if rate_den == 1 {
        format!("fps={rate_num}:start_time=0,")
    } else {
        format!("fps={rate_num}/{rate_den}:start_time=0,")
    };
    let fit = match video.scale_mode {
        VideoScaleMode::Letterbox | VideoScaleMode::Contain => FrameFit::Contain,
        VideoScaleMode::CropFill | VideoScaleMode::Cover => FrameFit::Cover,
        VideoScaleMode::Stretch => FrameFit::Stretch,
    };
    let aspect = match video.aspect {
        AspectRatio::FourThree => (4, 3),
        AspectRatio::SixteenNine => (16, 9),
    };
    // One resample, straight to the disc frame (see `fit_filter`).
    let scale = fit_filter(
        target_width.into(),
        target_height.into(),
        aspect,
        fit,
        video.interlaced,
    );
    let tag = disc_colour(video.standard).tag_filter();
    format!("{fps}{scale},setsar={sar},format=yuv420p,{tag}")
}

/// Colour of a DVD picture: BT.601, in the flavour of its television system.
pub fn disc_colour(standard: TvStandard) -> kinodisc_toolchain::DiscColour {
    match standard {
        TvStandard::Ntsc => kinodisc_toolchain::DiscColour::Ntsc601,
        TvStandard::Pal => kinodisc_toolchain::DiscColour::Pal601,
    }
}

/// `filter,` or nothing: a source colour filter in front of a chain.
fn head(filter: &Option<String>) -> String {
    filter
        .as_ref()
        .map(|filter| format!("{filter},"))
        .unwrap_or_default()
}

/// Appends a local file input with an explicit protocol whitelist so crafted
/// playlists or IPC paths cannot make FFmpeg open `http`, `concat` or `subfile`
/// resources.
fn push_file_input(args: &mut Vec<String>, path: &Path) {
    args.extend([
        "-protocol_whitelist".to_string(),
        MEDIA_PROTOCOL_WHITELIST.to_string(),
        "-i".to_string(),
        path.display().to_string(),
    ]);
}

pub fn build_pass1_args(request: &EncodeRequest) -> Vec<String> {
    let mut args = input_args(request);
    args.extend(first_pass_codec_args(&request.video));
    args.extend([
        "-pass".to_string(),
        "1".to_string(),
        "-passlogfile".to_string(),
        request.passlog().display().to_string(),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "null".to_string(),
        null_sink().to_string(),
    ]);
    args
}

/// A first pass under this share of the asked bitrate means that the default
/// quantiser floor (2) cannot spend it: easy video on a disc with room.
/// Measured on film excerpts (QA `cmp-141`): first passes at 46, 61 and 79 %
/// ended at 40, 53 and 73 %; with the lower floor they reached 76 to 100 %,
/// VMAF NEG rose 0.6 to 1.2 and the worst frames stayed equal or better. A
/// first pass at 97 % is left alone: there the lower floor took 0.9 from the
/// worst frames, and so it did at 86 and 90 % (1.9 and 3.3 lower for 0.1 and
/// 0.4 on the mean, QA `fix-134`).
const SPEND_BELOW_PERCENT: u64 = 85;

/// A quantiser floor of 1 (`-lmin` is the same floor in lambda units).
const LOW_QUANT_FLOOR: [&str; 4] = ["-qmin", "1", "-lmin", "118"];

/// The pass arguments with the lower quantiser floor.
pub fn with_low_quant_floor(mut args: Vec<String>) -> Vec<String> {
    let at = args
        .iter()
        .position(|arg| arg == "-pass")
        .unwrap_or(args.len());
    args.splice(at..at, LOW_QUANT_FLOOR.iter().map(|arg| arg.to_string()));
    args
}

/// The statistics file FFmpeg writes for the video stream of a two-pass encode.
fn passlog_file(request: &EncodeRequest) -> PathBuf {
    let mut name = request.passlog().into_os_string();
    name.push("-0.log");
    PathBuf::from(name)
}

/// What the first pass spent, as a percentage of the asked video bitrate
/// (`None` when its statistics cannot be read: then nothing changes).
fn first_pass_percent(request: &EncodeRequest) -> Option<u64> {
    let log = std::fs::read_to_string(passlog_file(request)).ok()?;
    first_pass_percent_of(&log, request.video.coded_rate(), request.video.video_kbps)
}

/// One line per frame: `in:0 out:0 type:1 q:236 itex:… ptex:… mv:… misc:… …;`.
/// The four bit counts add up to the frame (`hbits`, the headers, is about
/// 5 kb/s and is left out).
fn first_pass_percent_of(log: &str, rate: (u64, u64), video_kbps: u32) -> Option<u64> {
    let mut frames = 0u64;
    let mut bits = 0u64;
    for line in log.lines().filter(|line| line.starts_with("in:")) {
        frames += 1;
        for field in line.split(' ') {
            let Some((name, value)) = field.split_once(':') else {
                continue;
            };
            if matches!(name, "itex" | "ptex" | "mv" | "misc") {
                bits += value.trim_end_matches(';').parse::<u64>().unwrap_or(0);
            }
        }
    }
    if frames == 0 || video_kbps == 0 {
        return None;
    }
    let (num, den) = rate;
    let bits_per_second = bits * num / (frames * den);
    // bits per second / 1000 / kb/s * 100.
    Some(bits_per_second / (10 * u64::from(video_kbps)))
}

fn null_sink() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

pub fn build_pass2_args(request: &EncodeRequest) -> Vec<String> {
    let mut args = input_args(request);
    let mut codec = video_codec_args(&request.video);
    if let Some(position) = codec.iter().position(|arg| arg == "-b_strategy") {
        codec.drain(position..position + 2);
    }
    args.extend(codec);
    args.extend([
        "-pass".to_string(),
        "2".to_string(),
        "-passlogfile".to_string(),
        request.passlog().display().to_string(),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "mpeg2video".to_string(),
        request.video_m2v().display().to_string(),
    ]);
    args
}

/// The headers of an MPEG-2 file's first minute, read when the file is
/// added so the plan can tell a DVD copy that will be refused (F-882). The
/// video is copied (no encode) to a temporary elementary stream and read
/// with the same functions `DvdEncoder::copy_video` uses. `None` when the
/// file is not MPEG-2 or cannot be read.
pub async fn measure_mpeg2(input: &Path) -> Option<kinodisc_domain::Mpeg2Facts> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = std::env::temp_dir().join(format!(
        "kinodisc-mpeg2-{}-{}.m2v",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut args = vec![
        "-hide_banner".to_string(),
        "-y".to_string(),
        "-nostdin".to_string(),
    ];
    push_file_input(&mut args, input);
    args.extend(
        [
            "-t",
            "60",
            "-map",
            "0:v:0",
            "-c:v",
            "copy",
            "-an",
            "-sn",
            "-dn",
            "-f",
            "mpeg2video",
        ]
        .map(String::from),
    );
    args.push(temp.display().to_string());
    let run = Command::from(kinodisc_toolchain::background_command(resolve_binary(
        "ffmpeg",
    )))
    .args(&args)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true)
    .status();
    let ran = matches!(
        tokio::time::timeout(Duration::from_secs(120), run).await,
        Ok(Ok(status)) if status.success()
    );
    let checked = temp.clone();
    let facts = if ran {
        tokio::task::spawn_blocking(move || {
            let summary = pulldown::inspect(&checked).ok()?;
            let header = read_sequence_header(&checked).ok()??;
            Some(kinodisc_domain::Mpeg2Facts {
                vbv_bits: header.vbv_bits,
                peak_bps: header.bitrate_bps,
                max_gop_fields: summary.max_gop_fields,
                frame_rate_code: summary.frame_rate_code,
            })
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    let _ = std::fs::remove_file(&temp);
    facts
}

/// The first MPEG-2 sequence header of an elementary stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceHeader {
    /// `vbv_buffer_size` with its extension, in bits.
    pub vbv_bits: u64,
    /// `bit_rate` with its extension, in bits per second.
    pub bitrate_bps: u64,
}

/// Reads the first sequence header (0xB3) and its sequence extension
/// (0xB5, id 1) from the start of `path` (`None` when there is none in the
/// first 4 MiB).
pub fn read_sequence_header(path: &Path) -> std::io::Result<Option<SequenceHeader>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    Ok(parse_sequence_header(&bytes))
}

fn parse_sequence_header(bytes: &[u8]) -> Option<SequenceHeader> {
    let at = bytes.windows(4).position(|w| w == [0, 0, 1, 0xB3])? + 4;
    let h = bytes.get(at..at + 8)?;
    // 12 width, 12 height, 4 aspect, 4 rate, 18 bit_rate, 1 marker,
    // 10 vbv_buffer_size.
    let bit_rate_value = (u64::from(h[4]) << 10) | (u64::from(h[5]) << 2) | (u64::from(h[6]) >> 6);
    let vbv_value = ((u64::from(h[6]) & 0x1F) << 5) | (u64::from(h[7]) >> 3);
    let (mut rate_ext, mut vbv_ext) = (0u64, 0u64);
    let tail = &bytes[at..];
    if let Some(ext) = tail.windows(4).position(|w| w == [0, 0, 1, 0xB5]) {
        let e = tail.get(ext + 4..ext + 10)?;
        if e[0] >> 4 == 1 {
            // 4 id, 8 profile/level, 1 progressive, 2 chroma, 2 h ext,
            // 2 v ext, 12 bit_rate_extension, 1 marker, 8 vbv extension.
            rate_ext = ((u64::from(e[2]) & 0x1F) << 7) | (u64::from(e[3]) >> 1);
            vbv_ext = u64::from(e[4]);
        }
    }
    Some(SequenceHeader {
        vbv_bits: ((vbv_ext << 10) | vbv_value) * 16 * 1024,
        bitrate_bps: ((rate_ext << 18) | bit_rate_value) * 400,
    })
}

/// The source's video stream into `video_m2v`, untouched (`copy`).
pub fn build_copy_args(request: &EncodeRequest) -> Vec<String> {
    let mut args = vec!["-hide_banner".to_string(), "-y".to_string()];
    push_file_input(&mut args, &request.input);
    args.extend([
        "-map".to_string(),
        "0:v:0".to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
        "-an".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "mpeg2video".to_string(),
        request.video_m2v().display().to_string(),
    ]);
    args
}

pub fn build_audio_args(request: &EncodeRequest, index: usize) -> Vec<String> {
    let Some(audio) = request.audio_tracks.get(index) else {
        return Vec::new();
    };
    if audio.silent {
        return vec![
            "-hide_banner".to_string(),
            "-y".to_string(),
            "-f".to_string(),
            "lavfi".to_string(),
            "-t".to_string(),
            format_millis(audio.duration_ms.max(1)),
            "-i".to_string(),
            format!("anullsrc=r={}:cl=stereo", audio.sample_rate),
            "-map".to_string(),
            "0:a:0".to_string(),
            "-c:a".to_string(),
            "ac3".to_string(),
            "-b:a".to_string(),
            format!("{}k", audio.bitrate_kbps),
            "-ac".to_string(),
            audio.channels.to_string(),
            "-progress".to_string(),
            "pipe:1".to_string(),
            "-nostats".to_string(),
            "-f".to_string(),
            "ac3".to_string(),
            request.audio_ac3(index).display().to_string(),
        ];
    }
    let mut args = input_args(request);
    args.extend([
        "-map".to_string(),
        format!("0:{}", audio.source_stream),
        "-c:a".to_string(),
        "ac3".to_string(),
        "-b:a".to_string(),
        format!("{}k", audio.bitrate_kbps),
        "-ar".to_string(),
        audio.sample_rate.to_string(),
        "-ac".to_string(),
        audio.channels.to_string(),
    ]);
    let mut filters = Vec::new();
    if let Some(pre_filter) = &audio.pre_filter {
        if !pre_filter.trim().is_empty() {
            filters.push(pre_filter.clone());
        }
    }
    if audio.gain_db.abs() > 0.01 {
        filters.push(format!("volume={:.3}dB", audio.gain_db));
    }
    if audio.delay_ms > 0 {
        filters.push(format!("adelay={}:all=1", audio.delay_ms));
    } else if audio.delay_ms < 0 {
        let mut filter = format!(
            "atrim=start={:.3},asetpts=PTS-STARTPTS",
            audio.delay_ms.unsigned_abs() as f64 / 1000.0
        );
        if audio.duration_ms > 0 {
            // The filters run before the cut's second seek: the pad has to
            // reach the end of the episode counted from where the read began.
            filter.push_str(&format!(
                ",apad=whole_dur={:.3}",
                audio.duration_ms as f64 / 1000.0 + cut_rest_seconds(request)
            ));
        }
        filters.push(filter);
    }
    filters.push(kinodisc_toolchain::channel_layout_filter(audio.channels));
    args.extend(["-af".to_string(), filters.join(",")]);
    args.extend([
        "-vn".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "ac3".to_string(),
        request.audio_ac3(index).display().to_string(),
    ]);
    args
}

pub fn build_mux_args(request: &EncodeRequest) -> Vec<String> {
    // The raw .m2v carries no timestamps: without genpts the reordered I/P
    // pictures reach the PS with no PTS and dvdauthor collapses all chapters.
    let mut args = vec![
        "-hide_banner".to_string(),
        "-y".to_string(),
        "-fflags".to_string(),
        "+genpts".to_string(),
    ];
    push_file_input(&mut args, &request.video_m2v());
    for index in 0..request.audio_tracks.len() {
        push_file_input(&mut args, &request.audio_ac3(index));
    }
    args.extend(["-map".to_string(), "0:v:0".to_string()]);
    for index in 0..request.audio_tracks.len() {
        args.extend(["-map".to_string(), format!("{}:a:0", index + 1)]);
    }
    args.extend([
        "-c".to_string(),
        "copy".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "dvd".to_string(),
        request.muxed_mpg().display().to_string(),
    ]);
    args
}

pub fn build_menu_encode_args(request: &MenuEncodeRequest) -> Vec<String> {
    let video = VideoEncodeConfig {
        video_kbps: request.video_kbps,
        maxrate_kbps: request.maxrate_kbps,
        profile: DvdProfile::D1,
        standard: request.standard,
        aspect: request.aspect,
        gop_frames: match request.standard {
            TvStandard::Ntsc => 18,
            TvStandard::Pal => 15,
        },
        b_frames: 2,
        interlaced: false,
        top_field_first: true,
        // The PNG is already a DVD storage-resolution frame whose pixels the
        // spumux button rectangles reference; letterboxing it would move them.
        scale_mode: VideoScaleMode::Stretch,
        pre_filter: None,
        full_first_pass: false,
        film_pulldown: false,
    };
    let mut args = vec![
        "-hide_banner".to_string(),
        "-y".to_string(),
        "-loop".to_string(),
        "1".to_string(),
        "-framerate".to_string(),
        format!("{}/{}", request.fps.num, request.fps.den),
    ];
    push_file_input(&mut args, &request.background_png);
    if let Some(audio) = &request.audio_ac3 {
        push_file_input(&mut args, audio);
    } else {
        args.extend([
            "-f".to_string(),
            "lavfi".to_string(),
            "-i".to_string(),
            "anullsrc=r=48000:cl=stereo".to_string(),
        ]);
    }
    // Every frame of the menu: `-t` alone left the last one out, and the audio
    // ran past the picture (QA 1.3.0). Half a frame more than the frames keeps
    // the audio within one AC-3 frame of them.
    let fps = request.fps.as_f64();
    let frames = ((request.duration_ms as f64 * fps / 1000.0).ceil()).max(1.0);
    args.extend([
        "-frames:v".to_string(),
        format!("{frames:.0}"),
        "-t".to_string(),
        format!("{:.3}", (frames + 0.5) / fps),
    ]);
    args.extend(video_codec_args(&video));
    args.extend([
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "1:a:0".to_string(),
    ]);
    if request.audio_ac3.is_some() {
        args.extend(["-c:a".to_string(), "copy".to_string()]);
    } else {
        args.extend([
            "-c:a".to_string(),
            "ac3".to_string(),
            "-b:a".to_string(),
            "192k".to_string(),
            "-ar".to_string(),
            "48000".to_string(),
            "-ac".to_string(),
            "2".to_string(),
            // Normalised downmix, as on the episodes (F-465).
            "-filter:a".to_string(),
            kinodisc_toolchain::channel_layout_filter(2),
        ]);
    }
    args.extend([
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "dvd".to_string(),
        request.output_mpg.display().to_string(),
    ]);
    args
}

/// Construye el grafo `filter_complex` para un menú animado con vídeo en los
/// botones. Es una función pura para poder validar los índices de entrada y el
/// grafo con tests sin ejecutar FFmpeg.
pub fn build_motion_menu_args(request: &MotionMenuEncodeRequest) -> Vec<String> {
    let (width, height) = match request.standard {
        TvStandard::Ntsc => (720, 480),
        TvStandard::Pal => (720, 576),
    };
    let fps = format!("{}/{}", request.fps.num, request.fps.den);
    let duration = format!("{:.3}", request.duration_ms as f64 / 1000.0);
    let button_count = request.buttons.len();
    let labels_index = 1 + button_count;
    let mask_base = labels_index + 1;
    let mask_count = request
        .buttons
        .iter()
        .filter(|button| button.mask_png.is_some())
        .count();
    let audio_index = mask_base + mask_count;
    let transition = request.transition.as_ref();
    let transition_secs = transition
        .map(|transition| {
            (transition.duration_ms as f64 / 1000.0).min(request.duration_ms as f64 / 1000.0 - 0.1)
        })
        .unwrap_or(0.0)
        .max(0.0);
    let background_secs = (request.duration_ms as f64 / 1000.0 - transition_secs).max(0.1);
    let transition_index = audio_index + 1;
    // Every looped input ends a second after the menu: the hangs of 1.3 QA
    // were all in the last frames, where FFmpeg had to stop endless inputs.
    let input_secs = format!("{:.3}", request.duration_ms as f64 / 1000.0 + 1.0);
    let limit = |args: &mut Vec<String>| args.extend(["-t".to_string(), input_secs.clone()]);

    let mut args = vec!["-hide_banner".to_string(), "-y".to_string()];
    if request.background_is_video {
        args.extend(["-stream_loop".to_string(), "-1".to_string()]);
    } else {
        args.extend([
            "-loop".to_string(),
            "1".to_string(),
            "-framerate".to_string(),
            fps.clone(),
        ]);
    }
    limit(&mut args);
    push_file_input(&mut args, &request.background);
    // Each card reads only its own seconds (input seek + duration): a
    // looped whole episode was decoded endlessly to keep 10 s and stalled
    // the menu (1.3 QA). The `loop` filter repeats them.
    for button in &request.buttons {
        args.extend([
            "-ss".to_string(),
            format!("{:.3}", button.source_start_ms as f64 / 1000.0),
            "-t".to_string(),
            format!("{:.3}", button.loop_duration_ms as f64 / 1000.0),
        ]);
        push_file_input(&mut args, &button.input);
    }
    args.extend([
        "-loop".to_string(),
        "1".to_string(),
        "-framerate".to_string(),
        fps.clone(),
    ]);
    limit(&mut args);
    push_file_input(&mut args, &request.labels_overlay);
    for button in request
        .buttons
        .iter()
        .filter(|button| button.mask_png.is_some())
    {
        args.extend([
            "-loop".to_string(),
            "1".to_string(),
            "-framerate".to_string(),
            fps.clone(),
        ]);
        limit(&mut args);
        push_file_input(
            &mut args,
            button.mask_png.as_ref().expect("mask filtered above"),
        );
    }
    if let Some(audio) = &request.audio_ac3 {
        push_file_input(&mut args, audio);
    } else {
        limit(&mut args);
        args.extend([
            "-f".to_string(),
            "lavfi".to_string(),
            "-i".to_string(),
            "anullsrc=r=48000:cl=stereo".to_string(),
        ]);
    }
    if let Some(transition) = transition {
        args.extend(["-stream_loop".to_string(), "-1".to_string()]);
        limit(&mut args);
        push_file_input(&mut args, &transition.input);
    }

    let mut filters = Vec::new();
    let scale = match request.scale_mode {
        MenuScaleMode::Cover => format!(
            "scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height}"
        ),
        MenuScaleMode::Contain => format!(
            "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2"
        ),
        MenuScaleMode::Stretch => format!("scale={width}:{height}"),
    };
    let background_head = if request.background_is_video {
        head(&request.background_colour)
    } else {
        String::new()
    };
    let mut background_chain = format!("[0:v]{background_head}{scale},setsar=1");
    if request.blur_px > 0 {
        background_chain.push_str(&format!(",boxblur={}:1", request.blur_px.min(20)));
    }
    if request.dim_percent > 0 {
        let alpha = request.dim_percent.min(80) as f32 / 100.0;
        background_chain.push_str(&format!(
            ",drawbox=x=0:y=0:w=iw:h=ih:color=black@{alpha:.2}:t=fill"
        ));
    }
    background_chain.push_str(&format!(
        ",trim=duration={background_secs:.3},setpts=PTS-STARTPTS,fps={fps},format=yuv420p[bg]"
    ));
    filters.push(background_chain);
    if let Some(transition) = transition {
        let _easing = transition.easing;
        filters.push(format!(
            "[{transition_index}:v]{}{scale},setsar=1,trim=duration={transition_secs:.3},setpts=PTS-STARTPTS,fps={fps},format=yuv420p,fade=t=in:st=0:d=0.35,fade=t=out:st={:.3}:d=0.35[tr]",
            head(&transition.source_colour),
            (transition_secs - 0.35).max(0.0)
        ));
        filters.push("[tr][bg]concat=n=2:v=1:a=0[sequence]".to_string());
    }

    let mut mask_index = mask_base;
    for (index, button) in request.buttons.iter().enumerate() {
        let loop_frames =
            ((button.loop_duration_ms as f64 * request.fps.as_f64() / 1000.0).ceil() as u64).max(1);
        // A finite number of repeats that covers the menu: an endless loop
        // left the graph without an end (one hang in 1.3 QA).
        let repeats = (request.duration_ms / button.loop_duration_ms.max(1)).max(1) + 1;
        let raw = format!("btn{index}raw");
        let output = format!("btn{index}");
        filters.push(format!(
            // Scaled to the card before `loop` keeps the frames in memory.
            "[{}:v]{}setpts=PTS-STARTPTS,fps={fps},scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},setsar=1,format=rgba,trim=end_frame={loop_frames},loop=loop={repeats}:size={loop_frames},setpts=N/FRAME_RATE/TB[{raw}]",
            index + 1,
            head(&button.source_colour),
            button.width,
            button.height,
            button.width,
            button.height
        ));
        if button.mask_png.is_some() {
            let mask = format!("mask{index}");
            filters.push(format!("[{mask_index}:v]format=gray[{mask}]"));
            filters.push(format!("[{raw}][{mask}]alphamerge[{output}]"));
            mask_index += 1;
        } else {
            filters.push(format!("[{raw}]null[{output}]"));
        }
    }

    filters.push(format!("[{labels_index}:v]format=rgba[labels]"));
    let mut current = if transition.is_some() {
        "sequence".to_string()
    } else {
        "bg".to_string()
    };
    let enable = transition
        .map(|_| format!(":enable='gte(t,{transition_secs:.3})'"))
        .unwrap_or_default();
    for (index, button) in request.buttons.iter().enumerate() {
        let output = format!("overlay{index}");
        filters.push(format!(
            "[{current}][btn{index}]overlay=x={}:y={}:shortest=0:format=auto{enable}[{output}]",
            button.x, button.y
        ));
        current = output;
    }
    filters.push(format!(
        "[{current}][labels]overlay=0:0:shortest=0:format=auto{enable}[composed]"
    ));
    // The menu ends with its last frame inside the graph, not with an output
    // `-t`: every hang of 1.3 QA was in the last frames, where the output
    // limit had to stop a graph that was still running.
    let total_frames =
        ((request.duration_ms as f64 * request.fps.as_f64() / 1000.0).ceil() as u64).max(1);
    let colour = disc_colour(request.standard);
    filters.push(format!(
        "[composed]trim=end_frame={total_frames},format=yuv420p,{}[vout]",
        colour.tag_filter()
    ));
    let audio_delay = if transition.is_some() {
        format!(
            ",adelay={}:all=1",
            (transition_secs * 1000.0).round() as u64
        )
    } else {
        String::new()
    };
    // The normalised stereo conversion, as on the episodes (F-465: a 5.1
    // source went through a plain `-ac 2`, which can clip).
    filters.push(format!(
        "[{audio_index}:a]atrim=duration={duration},asetpts=PTS-STARTPTS{audio_delay},{}[aout]",
        kinodisc_toolchain::channel_layout_filter(2)
    ));

    args.extend([
        "-filter_complex".to_string(),
        filters.join(";"),
        "-map".to_string(),
        "[vout]".to_string(),
        "-map".to_string(),
        "[aout]".to_string(),
        "-c:v".to_string(),
        "mpeg2video".to_string(),
        "-target".to_string(),
        match request.standard {
            TvStandard::Ntsc => "ntsc-dvd",
            TvStandard::Pal => "pal-dvd",
        }
        .to_string(),
        "-b:v".to_string(),
        format!("{}k", request.video_kbps),
        "-maxrate".to_string(),
        format!("{}k", request.maxrate_kbps),
        "-bufsize".to_string(),
        "1835k".to_string(),
        "-g".to_string(),
        "15".to_string(),
        "-aspect".to_string(),
        match request.aspect {
            AspectRatio::FourThree => "4:3",
            AspectRatio::SixteenNine => "16:9",
        }
        .to_string(),
    ]);
    args.extend(colour.output_args());
    args.extend([
        "-c:a".to_string(),
        "ac3".to_string(),
        "-b:a".to_string(),
        "192k".to_string(),
        "-ar".to_string(),
        "48000".to_string(),
        "-ac".to_string(),
        "2".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "dvd".to_string(),
        request.output_mpg.display().to_string(),
    ]);
    args
}

/// How far before a cut FFmpeg begins to read. A seek before the input is
/// fast but, in a file without an index (an MPEG program or transport
/// stream), it lands on the key picture AFTER the time asked for, and the
/// pictures and the sound up to it are lost. So the input seek goes this far
/// before the cut and a second seek, after the input, discards up to the
/// exact start (measured on a program stream with a GOP of 12, QA
/// `ui-137d`: the first picture is then the one at the cut).
const SEEK_LEAD_SECONDS: f64 = 5.0;

/// Seconds discarded after the input seek to reach a cut at `start` seconds.
fn seek_rest_seconds(start: f64) -> f64 {
    start.clamp(0.0, SEEK_LEAD_SECONDS)
}

/// `-ss` before the input (when the cut is further in than the lead), the
/// input, and `-ss` after it for the rest.
fn push_cut_input(args: &mut Vec<String>, input: &Path, start: f64, decimals: usize) {
    let rest = seek_rest_seconds(start);
    let lead = start - rest;
    if lead > 0.0 {
        args.push("-ss".to_string());
        args.push(format!("{lead:.decimals$}"));
    }
    push_file_input(args, input);
    if rest > 0.0 {
        args.push("-ss".to_string());
        args.push(format!("{rest:.decimals$}"));
    }
}

/// Seconds the episode's cut discards after its input seek (0 without a cut
/// at the start): what a filter that counts from the start of the read has
/// to add.
fn cut_rest_seconds(request: &EncodeRequest) -> f64 {
    if request.trim_start_ms.is_some() || request.trim_end_ms.is_some() {
        seek_rest_seconds(request.trim_start_ms.unwrap_or(0) as f64 / 1000.0)
    } else if let Some(trim) = request.trim {
        seek_rest_seconds(trim.start as f64 / request.fps.as_f64())
    } else {
        0.0
    }
}

fn input_args(request: &EncodeRequest) -> Vec<String> {
    let mut args = vec!["-hide_banner".to_string(), "-y".to_string()];
    if request.trim_start_ms.is_some() || request.trim_end_ms.is_some() {
        let start_ms = request.trim_start_ms.unwrap_or(0);
        push_cut_input(&mut args, &request.input, start_ms as f64 / 1000.0, 3);
        let end_ms = request.trim_end_ms;
        let duration = end_ms
            .map(|end| end.saturating_sub(start_ms))
            .filter(|duration| *duration > 0);
        if let Some(duration) = duration {
            args.push("-t".to_string());
            args.push(format_millis(duration));
        }
        return args;
    }
    if let Some(trim) = request.trim {
        push_cut_input(
            &mut args,
            &request.input,
            trim.start as f64 / request.fps.as_f64(),
            6,
        );
        args.push("-t".to_string());
        args.push(format_seconds(trim.duration(), request.fps));
    } else {
        push_file_input(&mut args, &request.input);
    }
    args
}

fn format_millis(millis: u64) -> String {
    format!("{:.3}", millis as f64 / 1000.0)
}

/// FFmpeg `-cmp`/`-subcmp` of the second pass.
const MOTION_COMPARE: &str = "satd";

/// Fields of margin the film line keeps free in the DVD buffer.
const FILM_VBV_MARGIN_FIELDS: u64 = 2;

/// Buffer the encoder's rate control may fill, in bits.
///
/// FFmpeg takes one picture out of the buffer every 1/23.976 s. With repeat
/// flags the player takes them out after 3 and 2 fields in turn (ISO/IEC
/// 13818-2 annex C.11: a B-frame by its own flag, an I- or P-frame by the
/// flag of the anchor before it), so a picture can leave up to a field before
/// the encoder counted on it. The film line therefore encodes against a
/// buffer two fields of peak rate smaller, in whole 16384-bit units, and
/// `pulldown` declares the full DVD buffer in the stream.
fn rate_control_buffer_bits(video: &VideoEncodeConfig) -> u32 {
    if !video.film_pulldown {
        return DVD_VBV_BITS;
    }
    let margin = u64::from(video.maxrate_kbps) * 1_000 * FILM_VBV_MARGIN_FIELDS * 1_001 / 60_000;
    let bits = u64::from(DVD_VBV_BITS).saturating_sub(margin);
    (bits / 16_384 * 16_384) as u32
}

fn video_codec_args(video: &VideoEncodeConfig) -> Vec<String> {
    let mut args = vec![
        "-vf".to_string(),
        encode_filter(video),
        "-c:v".to_string(),
        "mpeg2video".to_string(),
        "-pix_fmt".to_string(),
        "yuv420p".to_string(),
        "-b:v".to_string(),
        format!("{}k", video.video_kbps),
        "-maxrate".to_string(),
        format!("{}k", video.maxrate_kbps),
        "-bufsize".to_string(),
        rate_control_buffer_bits(video).to_string(),
        "-g".to_string(),
        video.gop_pictures().to_string(),
        "-bf".to_string(),
        video.b_frames.to_string(),
        "-b_strategy".to_string(),
        "2".to_string(),
        "-mbd".to_string(),
        "rd".to_string(),
        "-trellis".to_string(),
        "2".to_string(),
        // SATD motion comparison: the same picture as full RD comparison
        // (VMAF NEG within 0.05, SSIM equal) with a second pass about twice
        // as fast (QA 1.3.2, `m-132` M1A). Macroblock decision stays RD.
        "-cmp".to_string(),
        MOTION_COMPARE.to_string(),
        "-subcmp".to_string(),
        MOTION_COMPARE.to_string(),
        // Measured on hard content (fractal zoom + grain, PAL, 2-pass,
        // PSNR against lossless): +0.35 dB at 4.5 Mbps for +3 % time.
        // Rejected after timing them: dia_size 2 and bidir_refine (+14 %
        // time for +0.1 dB). qmin/lmin 1 is not a fixed setting (it takes
        // bits from the hard scenes when the bitrate is already reached);
        // it is added only when the first pass cannot spend the bitrate,
        // see `SPEND_BELOW_PERCENT`.
        "-last_pred".to_string(),
        "2".to_string(),
        "-mpv_flags".to_string(),
        "+mv0".to_string(),
        // MPEG-2 intra VLC table (Main Profile; every DVD player decodes it).
        "-intra_vlc".to_string(),
        "1".to_string(),
        // FFmpeg's MPEG-2 encoder rejects `+cgop` together with scene-cut
        // GOPs ("closed gop with scene change detection are not supported
        // yet"). Keep the strict closed GOP required by DVD and disable the
        // scene-cut threshold instead.
        "-sc_threshold".to_string(),
        "1000000000".to_string(),
        "-intra_dc_precision".to_string(),
        intra_dc_precision(video.video_kbps).to_string(),
        "-aspect".to_string(),
        aspect_label(video.aspect).to_string(),
    ];
    // The disc's matrix and limited range: FFmpeg converts in the chain.
    args.extend(disc_colour(video.standard).output_args());
    let mut flags = "+cgop".to_string();
    if video.interlaced {
        // Field order comes from `setfield` in the filter chain: the `-top`
        // option was removed in FFmpeg 9 and made every interlaced encode fail.
        flags.push_str("+ildct+ilme");
    }
    args.extend(["-flags".to_string(), flags]);
    args
}

fn dc_precision(kbps: u32) -> u8 {
    if kbps >= 5_000 {
        10
    } else if kbps >= 3_200 {
        9
    } else {
        8
    }
}

/// FFmpeg encodes MPEG-2 DC precision as 0/1/2 (8/9/10 bits).
fn intra_dc_precision(kbps: u32) -> u8 {
    match dc_precision(kbps) {
        10 => 2,
        9 => 1,
        _ => 0,
    }
}

/// Pass 1 only gathers rate-control statistics. Pass 2 keeps full RD and
/// trellis 2.
///
/// Full (`full_first_pass`): `-mbd rd` and the B-frame layout of
/// `-b_strategy 2`, without RD motion comparison and trellis (with them
/// `b_strategy 2` trial-encoded every frame several times).
///
/// Fast (the default since 1.3.1): `-mbd simple -b_strategy 0`. Measured on a
/// 60 s synthetic clip of easy and hard scenes: pass 1 took 4.4 s instead of
/// 37 s, and the disc lost 0.1 VMAF (hard scenes 0.1) at 3,000-4,500 kb/s.
fn first_pass_codec_args(video: &VideoEncodeConfig) -> Vec<String> {
    let mut args = video_codec_args(video);
    for option in ["-cmp", "-subcmp"] {
        if let Some(position) = args.iter().position(|arg| arg == option) {
            args.drain(position..position + 2);
        }
    }
    if let Some(position) = args.iter().position(|arg| arg == "-trellis") {
        args[position + 1] = "0".to_string();
    }
    if !video.full_first_pass {
        for (option, value) in [("-mbd", "simple"), ("-b_strategy", "0")] {
            if let Some(position) = args.iter().position(|arg| arg == option) {
                args[position + 1] = value.to_string();
            }
        }
    }
    args
}

fn format_seconds(frames: u64, fps: FrameRate) -> String {
    format!("{:.6}", frames as f64 / fps.as_f64())
}

fn target_canvas(standard: TvStandard, profile: DvdProfile) -> (u16, u16) {
    match (standard, profile) {
        (TvStandard::Ntsc, DvdProfile::HalfD1) => (352, 480),
        (TvStandard::Pal, DvdProfile::HalfD1) => (352, 576),
        (TvStandard::Ntsc, DvdProfile::D1 | DvdProfile::Auto) => (720, 480),
        (TvStandard::Pal, DvdProfile::D1 | DvdProfile::Auto) => (720, 576),
    }
}

fn target_sar(standard: TvStandard, aspect: AspectRatio, profile: DvdProfile) -> &'static str {
    match (standard, aspect, profile) {
        (TvStandard::Ntsc, AspectRatio::FourThree, DvdProfile::D1 | DvdProfile::Auto) => "8/9",
        (TvStandard::Ntsc, AspectRatio::SixteenNine, DvdProfile::D1 | DvdProfile::Auto) => "32/27",
        (TvStandard::Pal, AspectRatio::FourThree, DvdProfile::D1 | DvdProfile::Auto) => "16/15",
        (TvStandard::Pal, AspectRatio::SixteenNine, DvdProfile::D1 | DvdProfile::Auto) => "64/45",
        (TvStandard::Ntsc, AspectRatio::FourThree, DvdProfile::HalfD1) => "20/11",
        (TvStandard::Ntsc, AspectRatio::SixteenNine, DvdProfile::HalfD1) => "80/33",
        (TvStandard::Pal, AspectRatio::FourThree, DvdProfile::HalfD1) => "24/11",
        (TvStandard::Pal, AspectRatio::SixteenNine, DvdProfile::HalfD1) => "32/11",
    }
}

fn aspect_label(aspect: AspectRatio) -> &'static str {
    match aspect {
        AspectRatio::FourThree => "4:3",
        AspectRatio::SixteenNine => "16:9",
    }
}

pub fn max_video_kbps_for_audio(total_audio_kbps: u32) -> u32 {
    DVD_MAX_VIDEO_KBPS.min(DVD_MAX_TOTAL_KBPS.saturating_sub(total_audio_kbps + 100))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sequence header and sequence extension, bit by bit.
    fn sequence(bit_rate: u64, vbv: u64) -> Vec<u8> {
        let mut bits: Vec<(u64, u32)> = vec![
            (720, 12),
            (480, 12),
            (3, 4),
            (4, 4),
            (bit_rate & 0x3FFFF, 18),
            (1, 1),
            (vbv & 0x3FF, 10),
            (0, 1),
            (0, 1),
            (0, 1),
        ];
        let mut out = vec![0, 0, 1, 0xB3];
        let pack = |bits: &mut Vec<(u64, u32)>, out: &mut Vec<u8>| {
            let (mut acc, mut n) = (0u64, 0u32);
            for (value, width) in bits.drain(..) {
                acc = (acc << width) | value;
                n += width;
                while n >= 8 {
                    out.push((acc >> (n - 8)) as u8);
                    n -= 8;
                }
            }
            if n > 0 {
                out.push((acc << (8 - n)) as u8);
            }
        };
        pack(&mut bits, &mut out);
        out.extend([0, 0, 1, 0xB5]);
        let mut ext: Vec<(u64, u32)> = vec![
            (1, 4),
            (0x48, 8),
            (0, 1),
            (1, 2),
            (0, 2),
            (0, 2),
            (bit_rate >> 18, 12),
            (1, 1),
            (vbv >> 10, 8),
            (0, 1),
            (0, 2),
            (0, 5),
        ];
        pack(&mut ext, &mut out);
        out
    }

    #[test]
    fn the_sequence_header_gives_buffer_and_peak_rate() {
        // A DVD stream: 9.8 Mb/s, 112 units of buffer.
        let dvd = parse_sequence_header(&sequence(24_500, 112)).expect("header");
        assert_eq!(dvd.vbv_bits, u64::from(DVD_VBV_BITS));
        assert_eq!(dvd.bitrate_bps, 9_800_000);
        // The 8 Mbit buffer seen in QA (header value 489): over the DVD limit.
        let big = parse_sequence_header(&sequence(22_500, 489)).expect("header");
        assert_eq!(big.vbv_bits, 8_011_776);
        assert!(big.vbv_bits > u64::from(DVD_VBV_BITS));
        assert!(parse_sequence_header(&[0, 0, 1, 0xB8, 0, 0]).is_none());
    }

    fn video(profile: DvdProfile, standard: TvStandard, aspect: AspectRatio) -> VideoEncodeConfig {
        VideoEncodeConfig {
            video_kbps: 4_500,
            maxrate_kbps: 9_000,
            profile,
            standard,
            aspect,
            gop_frames: 12,
            b_frames: 2,
            interlaced: false,
            top_field_first: true,
            scale_mode: VideoScaleMode::Letterbox,
            pre_filter: None,
            full_first_pass: false,
            film_pulldown: false,
        }
    }

    fn request() -> EncodeRequest {
        EncodeRequest {
            input: PathBuf::from("/tmp/input.mp4"),
            output_dir: PathBuf::from("/tmp/out"),
            stem: "episode-01".to_string(),
            video: video(DvdProfile::D1, TvStandard::Ntsc, AspectRatio::FourThree),
            audio_tracks: vec![AudioEncodeConfig {
                source_stream: 1,
                bitrate_kbps: 192,
                channels: 2,
                sample_rate: 48_000,
                pre_filter: None,
                gain_db: 0.0,
                delay_ms: 0,
                duration_ms: 0,
                silent: false,
            }],
            trim: None,
            trim_start_ms: None,
            trim_end_ms: None,
            fps: FrameRate::NTSC,
            passlog: PathBuf::from("/tmp/out/episode-01.passlog"),
        }
    }

    #[test]
    fn dvd_encodes_ask_for_bt601_and_tag_the_frames() {
        let ntsc = video(DvdProfile::D1, TvStandard::Ntsc, AspectRatio::SixteenNine);
        let args = video_codec_args(&ntsc).join(" ");
        assert!(
            args.contains("-color_primaries smpte170m -color_trc smpte170m -colorspace smpte170m -color_range tv"),
            "{args}"
        );
        assert!(build_scale_filter(&ntsc)
            .ends_with("format=yuv420p,setparams=color_primaries=smpte170m:color_trc=smpte170m"));
        let pal = video(DvdProfile::D1, TvStandard::Pal, AspectRatio::SixteenNine);
        let args = first_pass_codec_args(&pal).join(" ");
        assert!(
            args.contains(
                "-color_primaries bt470bg -color_trc gamma28 -colorspace bt470bg -color_range tv"
            ),
            "{args}"
        );
        assert!(build_scale_filter(&pal)
            .ends_with("setparams=color_primaries=bt470bg:color_trc=bt470bg"));
        // The source's own matrix, when the file does not name it, comes first.
        let mut untagged = ntsc.clone();
        untagged.pre_filter = Some("setparams=colorspace=bt709".to_string());
        assert!(encode_filter(&untagged).starts_with("setparams=colorspace=bt709,fps="));
    }

    #[test]
    fn d1_ntsc_4_3_filter_scales_and_pads() {
        let filter = build_scale_filter(&request().video);
        // One resample, straight to 720x480 (QA 1.3.2: two made it softer).
        assert_eq!(filter.matches("scale=").count(), 1, "{filter}");
        assert!(filter.contains("scale=w='if(gte(dar*3,4),720,"));
        assert!(filter.contains("pad=720:480:(ow-iw)/2:(oh-ih)/2"));
        assert!(filter.contains("setsar=8/9"));
        assert!(filter.contains("format=yuv420p"));
        assert!(filter.starts_with("fps=30000/1001:start_time=0,"));
    }

    #[test]
    fn half_d1_pal_16_9_filter_uses_352x576() {
        let filter = build_scale_filter(&video(
            DvdProfile::HalfD1,
            TvStandard::Pal,
            AspectRatio::SixteenNine,
        ));
        assert_eq!(filter.matches("scale=").count(), 1, "{filter}");
        assert!(filter.contains("scale=w='if(gte(dar*9,16),352,"));
        assert!(filter.contains("pad=352:576:"));
        assert!(filter.contains("setsar=32/11"));
    }

    #[test]
    fn pass1_args_include_two_pass_and_motion_flags() {
        // Fast first pass (the default): lighter tools, still two passes.
        let fast = build_pass1_args(&request());
        assert!(has_pair(&fast, "-pass", "1"));
        assert!(has_pair(&fast, "-mbd", "simple"));
        assert!(has_pair(&fast, "-b_strategy", "0"));
        assert!(has_pair(&fast, "-trellis", "0"));
        let mut full = request();
        full.video.full_first_pass = true;
        let args = build_pass1_args(&full);
        assert!(has_pair(&args, "-pass", "1"));
        assert!(has_pair(&args, "-b_strategy", "2"));
        assert!(has_pair(&args, "-mbd", "rd"));
        // Light statistics pass (timed: 2.8x faster, same final quality).
        assert!(has_pair(&args, "-trellis", "0"));
        assert!(!args.iter().any(|arg| arg == "-cmp" || arg == "-subcmp"));
        assert!(has_pair(&args, "-intra_dc_precision", "1"));
        assert!(has_pair(&args, "-flags", "+cgop"));
        assert!(has_pair(&args, "-sc_threshold", "1000000000"));
        // Quality tuning measured for 1.1 (motion predictors, intra VLC).
        assert!(has_pair(&args, "-last_pred", "2"));
        assert!(has_pair(&args, "-mpv_flags", "+mv0"));
        assert!(has_pair(&args, "-intra_vlc", "1"));
        // Timed and rejected: far slower for no visible gain.
        assert!(!args.iter().any(|arg| arg == "-qmin" || arg == "-dia_size"));
        assert!(has_pair(&args, "-f", "null"));
        assert!(args.contains(&"-passlogfile".to_string()));
        let pass2 = build_pass2_args(&request());
        assert!(has_pair(&pass2, "-mbd", "rd"));
        assert!(has_pair(&pass2, "-trellis", "2"));
        assert!(has_pair(&pass2, "-cmp", "satd"));
        assert!(has_pair(&pass2, "-subcmp", "satd"));
        assert!(!pass2.contains(&"-b_strategy".to_string()));
    }

    #[test]
    fn a_film_with_repeat_flags_is_encoded_at_its_own_rate() {
        let mut film = request();
        film.video.film_pulldown = true;
        film.video.gop_frames = 18;
        film.validate().unwrap();
        let args = build_pass2_args(&film).join(" ");
        assert!(args.contains("fps=24000/1001:start_time=0,"), "{args}");
        assert!(!args.contains("fps=30000/1001"), "{args}");
        // 14 film pictures last 35 fields: the longest GOP inside 36.
        assert!(args.contains("-g 14 "), "{args}");
        let first = build_pass1_args(&film).join(" ");
        assert!(first.contains("fps=24000/1001:start_time=0,"), "{first}");
        assert!(first.contains("-g 14 "), "{first}");
        assert_eq!(film.video.coded_rate(), (24_000, 1_001));

        let plain = request();
        let args = build_pass2_args(&plain).join(" ");
        assert!(args.contains("fps=30000/1001:start_time=0,"), "{args}");
        assert_eq!(plain.video.coded_rate(), (30_000, 1_001));
    }

    #[test]
    fn a_film_with_repeat_flags_keeps_two_fields_of_buffer_free() {
        let mut film = request();
        film.video.film_pulldown = true;
        film.video.maxrate_kbps = 9_800;
        // Two fields at 9800 kb/s are 326,993 bits: 92 units of 16384 are left.
        assert_eq!(rate_control_buffer_bits(&film.video), 92 * 16_384);
        for args in [build_pass1_args(&film), build_pass2_args(&film)] {
            assert!(has_pair(&args, "-bufsize", "1507328"), "{args:?}");
        }
        film.video.maxrate_kbps = 5_000;
        let bits = rate_control_buffer_bits(&film.video);
        assert_eq!(bits % 16_384, 0);
        // Two fields at 5000 kb/s are 166,833 bits.
        assert!(DVD_VBV_BITS - bits >= 166_833);
        assert!(DVD_VBV_BITS - bits < 166_833 + 16_384);

        let plain = request();
        assert_eq!(rate_control_buffer_bits(&plain.video), DVD_VBV_BITS);
        let args = build_pass2_args(&plain);
        assert!(has_pair(&args, "-bufsize", "1835008"), "{args:?}");
    }

    #[test]
    fn repeat_flags_need_progressive_ntsc_video() {
        let mut pal = request();
        pal.video.standard = TvStandard::Pal;
        pal.video.film_pulldown = true;
        assert!(pal.validate().is_err());
        let mut interlaced = request();
        interlaced.video.film_pulldown = true;
        interlaced.video.interlaced = true;
        assert!(interlaced.validate().is_err());
    }

    #[test]
    fn first_pass_stats_give_rate_and_complexity() {
        // 25 PAL frames of 100,000 bits at quantiser 2 (q 236): 2,500 kb/s,
        // complexity 25 x 100,000 x 2.
        let line = "in:0 out:0 type:1 q:236 itex:90000 ptex:4000 mv:5000 misc:1000 fcode:1 bcode:1 mc-var:0 var:0 icount:1350 hbits:1534;\n";
        let stats = first_pass_stats_of(&line.repeat(25), (25, 1)).unwrap();
        assert!((stats.kbps - 2_500.0).abs() < 0.01, "{stats:?}");
        assert!((stats.complexity - 5_000_000.0).abs() < 1.0, "{stats:?}");
        assert_eq!(first_pass_stats_of("", (25, 1)), None);
    }

    #[test]
    fn an_easy_video_gets_the_lower_quantiser_floor() {
        // 30 NTSC frames of 100,000 bits: 2,997 kb/s.
        let line = "in:0 out:0 type:1 q:236 itex:90000 ptex:4000 mv:5000 misc:1000 fcode:1 bcode:1 mc-var:0 var:0 icount:1350 hbits:1534;\n";
        let log = line.repeat(30);
        assert_eq!(
            first_pass_percent_of(&log, (30_000, 1_001), 4_500),
            Some(66)
        );
        assert_eq!(
            first_pass_percent_of(&log, (30_000, 1_001), 3_000),
            Some(99)
        );
        // The same 30 frames at PAL's 25 a second: 2,500 kb/s.
        assert_eq!(first_pass_percent_of(&log, (25, 1), 2_500), Some(100));
        assert_eq!(first_pass_percent_of("", (30_000, 1_001), 4_500), None);
        assert_eq!(
            first_pass_percent_of("not a log\n", (30_000, 1_001), 4_500),
            None
        );

        let args = with_low_quant_floor(build_pass2_args(&request()));
        assert!(has_pair(&args, "-qmin", "1"));
        assert!(has_pair(&args, "-lmin", "118"));
        // Output options: before `-pass`, never after the output file.
        let floor = args.iter().position(|arg| arg == "-qmin").unwrap();
        let pass = args.iter().position(|arg| arg == "-pass").unwrap();
        assert!(floor < pass);
        assert!(has_pair(&args, "-pass", "2"));
        assert!(!build_pass2_args(&request()).contains(&"-qmin".to_string()));
        assert_eq!(
            passlog_file(&request()),
            PathBuf::from("/tmp/out/episode-01.passlog-0.log")
        );
    }

    #[test]
    fn dc_precision_tracks_the_video_bitrate() {
        assert_eq!(dc_precision(5_000), 10);
        assert_eq!(dc_precision(3_200), 9);
        assert_eq!(dc_precision(3_199), 8);
        assert_eq!(intra_dc_precision(5_000), 2);
        assert_eq!(intra_dc_precision(3_200), 1);
        assert_eq!(intra_dc_precision(3_199), 0);
    }

    #[test]
    fn pass2_outputs_elementary_mpeg2() {
        let args = build_pass2_args(&request());
        assert!(has_pair(&args, "-pass", "2"));
        assert!(has_pair(&args, "-f", "mpeg2video"));
        assert!(args.iter().any(|arg| arg.ends_with("episode-01.m2v")));
    }

    #[test]
    fn interlaced_source_sets_top_field_and_flags() {
        let mut req = request();
        req.video.interlaced = true;
        req.video.top_field_first = true;
        let args = build_pass1_args(&req);
        assert!(has_pair(&args, "-flags", "+cgop+ildct+ilme"));
        assert!(!args.iter().any(|arg| arg == "-top"));
        assert!(args.iter().any(|arg| arg.ends_with(",setfield=tff")));
        assert!(build_scale_filter(&req.video).contains("interl=1"));
    }

    #[test]
    fn audio_args_are_ac3_stereo_48k() {
        let args = build_audio_args(&request(), 0);
        assert!(has_pair(&args, "-map", "0:1"));
        assert!(has_pair(&args, "-c:a", "ac3"));
        assert!(has_pair(&args, "-b:a", "192k"));
        assert!(has_pair(&args, "-ar", "48000"));
        assert!(has_pair(&args, "-ac", "2"));
        assert!(has_pair(&args, "-f", "ac3"));
    }

    #[test]
    fn audio_gain_and_padded_negative_delay_are_applied() {
        let mut req = request();
        req.audio_tracks[0].gain_db = 4.0;
        req.audio_tracks[0].delay_ms = -250;
        req.audio_tracks[0].duration_ms = 1_000;
        let args = build_audio_args(&req, 0).join(" ");
        assert!(args.contains(
            "-af volume=4.000dB,atrim=start=0.250,asetpts=PTS-STARTPTS,apad=whole_dur=1.000"
        ));
    }

    #[test]
    fn audio_delay_uses_adelay_or_atrim() {
        let mut req = request();
        req.audio_tracks[0].delay_ms = 750;
        let positive = build_audio_args(&req, 0);
        // The channel conversion always goes last (normalised downmix).
        assert!(has_pair(
            &positive,
            "-af",
            "adelay=750:all=1,aresample=out_chlayout=stereo:rematrix_maxval=1"
        ));
        req.audio_tracks[0].delay_ms = -500;
        let negative = build_audio_args(&req, 0);
        assert!(has_pair(
            &negative,
            "-af",
            "atrim=start=0.500,asetpts=PTS-STARTPTS,aresample=out_chlayout=stereo:rematrix_maxval=1"
        ));
    }

    #[test]
    fn silent_tracks_are_generated_instead_of_read_from_the_video() {
        let mut req = request();
        req.audio_tracks[0].silent = true;
        req.audio_tracks[0].duration_ms = 15_000;
        let args = build_audio_args(&req, 0);
        // QA 1.1.2: a video without sound produced a title with no audio
        // stream although the title set declared one.
        assert!(has_pair(&args, "-f", "lavfi"));
        assert!(has_pair(&args, "-i", "anullsrc=r=48000:cl=stereo"));
        assert!(has_pair(&args, "-t", "15.000"));
        assert!(has_pair(&args, "-map", "0:a:0"));
        assert!(has_pair(&args, "-c:a", "ac3"));
        assert!(!args
            .iter()
            .any(|arg| arg.ends_with(".mp4") || arg.ends_with(".mkv")));
    }

    #[test]
    fn mux_args_use_dvd_program_stream_and_all_audio_tracks() {
        let mut req = request();
        req.audio_tracks.push(AudioEncodeConfig {
            source_stream: 2,
            bitrate_kbps: 448,
            channels: 6,
            sample_rate: 48_000,
            pre_filter: None,
            gain_db: 0.0,
            delay_ms: 0,
            duration_ms: 0,
            silent: false,
        });
        let args = build_mux_args(&req);
        assert!(has_pair(&args, "-map", "0:v:0"));
        assert!(has_pair(&args, "-map", "1:a:0"));
        assert!(has_pair(&args, "-map", "2:a:0"));
        assert!(has_pair(&args, "-c", "copy"));
        assert!(has_pair(&args, "-f", "dvd"));
        assert!(args.iter().any(|arg| arg.ends_with("episode-01.mpg")));
        assert!(args.iter().any(|arg| arg.ends_with("episode-01.a2.ac3")));
    }

    #[test]
    fn trim_ms_args_seek_before_input_and_limit_effective_duration() {
        let mut req = request();
        req.trim_start_ms = Some(12_500);
        req.trim_end_ms = Some(74_500);
        // Both passes and the sound read from 5 s before the cut (a fast
        // seek before the input) and discard those 5 s after it.
        for args in [
            build_pass1_args(&req),
            build_pass2_args(&req),
            build_audio_args(&req, 0),
        ] {
            let input = args.iter().position(|arg| arg == "-i").expect("input");
            let seeks: Vec<usize> = args
                .iter()
                .enumerate()
                .filter(|(_, arg)| arg.as_str() == "-ss")
                .map(|(index, _)| index)
                .collect();
            assert_eq!(seeks.len(), 2, "{args:?}");
            assert!(seeks[0] < input && input < seeks[1], "{args:?}");
            assert_eq!(args[seeks[0] + 1], "7.500");
            assert_eq!(args[seeks[1] + 1], "5.000");
            assert!(has_pair(&args, "-t", "62.000"));
        }
    }

    #[test]
    fn a_cut_near_the_start_reads_from_the_beginning() {
        let mut req = request();
        req.trim_start_ms = Some(3_200);
        req.trim_end_ms = Some(60_000);
        let args = build_pass2_args(&req);
        let input = args.iter().position(|arg| arg == "-i").expect("input");
        let seeks: Vec<usize> = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| arg.as_str() == "-ss")
            .map(|(index, _)| index)
            .collect();
        // No seek before the input: the read begins at the start of the file.
        assert_eq!(seeks.len(), 1, "{args:?}");
        assert!(input < seeks[0]);
        assert_eq!(args[seeks[0] + 1], "3.200");
        assert!(has_pair(&args, "-t", "56.800"));

        // A cut only at the end seeks nowhere.
        req.trim_start_ms = None;
        let args = build_pass1_args(&req);
        assert!(!args.iter().any(|arg| arg == "-ss"), "{args:?}");
        assert!(has_pair(&args, "-t", "60.000"));
    }

    #[test]
    fn sound_brought_forward_is_padded_past_the_discarded_lead() {
        let mut req = request();
        req.trim_start_ms = Some(12_500);
        req.trim_end_ms = Some(74_500);
        req.audio_tracks[0].delay_ms = -250;
        req.audio_tracks[0].duration_ms = 62_000;
        let audio = build_audio_args(&req, 0);
        let filter = audio[audio.iter().position(|arg| arg == "-af").expect("af") + 1].clone();
        // 62 s of episode after the 5 s the second seek discards.
        assert!(filter.contains("apad=whole_dur=67.000"), "{filter}");
    }

    #[test]
    fn video_scale_modes_use_letterbox_cropfill_or_stretch() {
        let letterbox = build_scale_filter(&video(
            DvdProfile::D1,
            TvStandard::Ntsc,
            AspectRatio::SixteenNine,
        ));
        assert!(letterbox.contains("pad=720:480"));
        assert!(!letterbox.contains("854"));

        let mut crop = video(DvdProfile::D1, TvStandard::Ntsc, AspectRatio::SixteenNine);
        crop.scale_mode = VideoScaleMode::CropFill;
        let crop_filter = build_scale_filter(&crop);
        // The crop is worked out on the displayed picture: a 16:9 video on a
        // 16:9 disc loses nothing (it used to lose its sides and look wide).
        assert!(crop_filter.contains("w='if(gte(dar*9,16),2*ceil(720*dar*9/16/2),720)'"));
        assert!(crop_filter.contains("crop=720:480"));
        assert!(!crop_filter.contains("pad="));

        let mut stretch = video(DvdProfile::D1, TvStandard::Ntsc, AspectRatio::SixteenNine);
        stretch.scale_mode = VideoScaleMode::Stretch;
        let stretch_filter = build_scale_filter(&stretch);
        assert!(stretch_filter.contains("scale=720:480:flags=lanczos,"));
        assert!(!stretch_filter.contains("dar"));
        assert!(!stretch_filter.contains("pad="));
    }

    #[test]
    fn trim_is_applied_to_input_and_output_duration() {
        let mut req = request();
        req.trim = Some(FrameRange { start: 25, end: 50 });
        req.fps = FrameRate::PAL;
        let args = build_pass1_args(&req);
        // One second in: read from the start, discard that second.
        let input = args.iter().position(|arg| arg == "-i").expect("input");
        let seek = args.iter().position(|arg| arg == "-ss").expect("seek");
        assert!(input < seek);
        assert!(has_pair(&args, "-ss", "1.000000"));
        assert!(has_pair(&args, "-t", "1.000000"));
    }

    #[test]
    fn invalid_encoder_config_is_rejected() {
        let mut req = request();
        req.video.maxrate_kbps = 1_000;
        assert!(matches!(req.validate(), Err(EncodeError::InvalidConfig(_))));
    }

    #[test]
    fn standard_low_ac3_bitrates_are_accepted() {
        for kbps in [64, 96, 128, 160, 192, 448] {
            let mut req = request();
            req.audio_tracks[0].bitrate_kbps = kbps;
            req.audio_tracks[0].channels = 2;
            assert!(req.validate().is_ok(), "{kbps} kbps");
        }
        let mut req = request();
        req.audio_tracks[0].bitrate_kbps = 100;
        assert!(req.validate().is_err());
        req.audio_tracks[0].bitrate_kbps = 96;
        req.audio_tracks[0].channels = 6;
        assert!(req.validate().is_err(), "5.1 at 96 kbps");
    }

    fn motion_button(index: usize, shape: ButtonShapeMask) -> MotionButtonEncode {
        MotionButtonEncode {
            input: PathBuf::from(format!("/tmp/button-{index}.mp4")),
            mask_png: (shape != ButtonShapeMask::Rectangle)
                .then(|| PathBuf::from(format!("/tmp/button-{index}-mask.png"))),
            source_start_ms: 1_000,
            loop_duration_ms: 5_000,
            x: 40 + index as u16 * 24,
            y: 120,
            width: 160,
            height: 90,
            shape_mask: shape,
            source_colour: None,
        }
    }

    fn motion_request(button_count: usize, shape: ButtonShapeMask) -> MotionMenuEncodeRequest {
        MotionMenuEncodeRequest {
            background: PathBuf::from("/tmp/menu-background.png"),
            background_is_video: false,
            background_colour: None,
            labels_overlay: PathBuf::from("/tmp/labels.png"),
            buttons: (0..button_count)
                .map(|index| motion_button(index, shape))
                .collect(),
            audio_ac3: Some(PathBuf::from("/tmp/menu.ac3")),
            output_mpg: PathBuf::from("/tmp/menu-motion.mpg"),
            duration_ms: 15_000,
            standard: TvStandard::Ntsc,
            aspect: AspectRatio::FourThree,
            fps: FrameRate::NTSC,
            video_kbps: 6_000,
            maxrate_kbps: 8_000,
            dim_percent: 0,
            blur_px: 0,
            scale_mode: MenuScaleMode::Cover,
            transition: None,
        }
    }

    fn filter_complex(args: &[String]) -> &str {
        let index = args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .expect("filter_complex");
        &args[index + 1]
    }

    #[test]
    fn motion_menu_args_handle_one_two_and_four_buttons() {
        for count in [1usize, 2, 4] {
            let request = motion_request(count, ButtonShapeMask::Rectangle);
            let args = build_motion_menu_args(&request);
            let input_count = args.iter().filter(|arg| arg.as_str() == "-i").count();
            assert_eq!(input_count, count + 3, "inputs for {count} buttons");
            let filter = filter_complex(&args);
            assert_eq!(filter.matches("overlay=").count(), count + 1);
            // Input seek and duration per card, never a looped whole file.
            assert!(has_pair(&args, "-ss", "1.000"));
            assert!(has_pair(&args, "-t", "5.000"));
            assert_eq!(
                args.iter()
                    .filter(|arg| arg.as_str() == "-stream_loop")
                    .count(),
                0,
                "{args:?}"
            );
            // 15 s menu, 5 s cards: a finite number of repeats.
            assert!(filter.contains("trim=end_frame=150,loop=loop=4:size=150"));
            assert!(has_pair(&args, "-target", "ntsc-dvd"));
            assert!(has_pair(&args, "-b:v", "6000k"));
            assert!(has_pair(&args, "-maxrate", "8000k"));
            assert!(has_pair(&args, "-bufsize", "1835k"));
            assert!(has_pair(&args, "-g", "15"));
            assert!(has_pair(&args, "-c:a", "ac3"));
            assert!(has_pair(&args, "-b:a", "192k"));
            // The graph ends the menu (15 s), not an output -t.
            let frames = (15.0 * request.fps.as_f64()).ceil() as u64;
            assert!(
                filter.contains(&format!(
                    "[composed]trim=end_frame={frames},format=yuv420p,setparams=color_primaries=smpte170m:color_trc=smpte170m[vout]"
                )),
                "{filter}"
            );
            assert!(filter.contains("atrim=duration=15.000"));
            assert!(!has_pair(&args, "-t", "15.000"));
            // Retries: one filter thread, everything else the same.
            let retry = single_threaded_filters(&args);
            assert!(has_pair(&retry, "-filter_complex_threads", "1"));
            assert_eq!(retry.len(), args.len() + 2);
            // Every looped input ends: none waits for FFmpeg to stop it.
            for (index, arg) in args.iter().enumerate() {
                if arg == "-loop" || arg == "-stream_loop" {
                    let input = index + args[index..].iter().position(|a| a == "-i").unwrap();
                    assert!(
                        args[index..input].iter().any(|a| a == "-t"),
                        "endless input: {:?}",
                        &args[index..=input + 1]
                    );
                }
            }
            assert!(has_pair(&args, "-t", "16.000"));
        }
    }

    #[test]
    fn errors_name_the_stage_in_words() {
        let error = EncodeError::Ffmpeg {
            stage: "pass1",
            code: 1,
            stderr: "x".to_string(),
        };
        assert_eq!(
            error.to_string(),
            "FFmpeg falló en la primera pasada con código 1: x"
        );
        assert_eq!(
            EncodeError::Stalled("motion-menu").to_string(),
            "FFmpeg dejó de avanzar en un menú animado"
        );
    }

    #[test]
    fn failures_show_the_lines_that_explain_them() {
        let stderr = "ffmpeg version 9.1\n  Metadata:\n    CODER : Lavf\n\
            menu.png: No such file or directory\nError opening input file menu.png.\n  Stream #0:1: Audio: ac3\n";
        assert_eq!(
            error_lines(stderr),
            "menu.png: No such file or directory\nError opening input file menu.png."
        );
        // Nothing says what failed (the process was killed): the last lines.
        assert_eq!(error_lines("a\n\nb\n"), "a\nb");
        assert_eq!(error_lines(""), "");
    }

    #[test]
    fn the_watchdog_follows_values_not_lines() {
        let mut last: [String; 3] = Default::default();
        assert!(progress_advanced("frame=10", &mut last));
        assert!(progress_advanced("out_time_us=1000", &mut last));
        assert!(progress_advanced("total_size=4096", &mut last));
        // A stuck FFmpeg repeats the same block.
        assert!(!progress_advanced("frame=10", &mut last));
        assert!(!progress_advanced("out_time_us=1000", &mut last));
        assert!(!progress_advanced("total_size=4096", &mut last));
        assert!(!progress_advanced("progress=continue", &mut last));
        assert!(!progress_advanced("speed=0.5x", &mut last));
        assert!(progress_advanced("frame=11", &mut last));
    }

    #[test]
    fn motion_menu_args_add_one_mask_input_per_shaped_button() {
        let request = motion_request(2, ButtonShapeMask::Circle);
        let args = build_motion_menu_args(&request);
        assert_eq!(args.iter().filter(|arg| arg.as_str() == "-i").count(), 7);
        let filter = filter_complex(&args);
        assert_eq!(filter.matches("alphamerge").count(), 2);
        assert!(filter.contains("[4:v]format=gray[mask0]"));
        assert!(filter.contains("[5:v]format=gray[mask1]"));
        assert!(filter.contains("[6:a]atrim="));
        assert!(filter.contains("alphamerge[btn0]"));
    }

    #[test]
    fn motion_menu_args_apply_pal_scale_dim_and_blur() {
        let mut request = motion_request(1, ButtonShapeMask::Rectangle);
        request.standard = TvStandard::Pal;
        request.fps = FrameRate::PAL;
        request.scale_mode = MenuScaleMode::Contain;
        request.dim_percent = 30;
        request.blur_px = 5;
        let args = build_motion_menu_args(&request);
        assert!(has_pair(&args, "-target", "pal-dvd"));
        let filter = filter_complex(&args);
        assert!(filter.contains("scale=720:576:force_original_aspect_ratio=decrease"));
        assert!(filter.contains("pad=720:576"));
        assert!(filter.contains("boxblur=5:1"));
        assert!(filter.contains("drawbox=x=0:y=0:w=iw:h=ih:color=black@0.30:t=fill"));
    }

    #[test]
    fn motion_menu_args_generate_silence_when_no_menu_music() {
        let mut request = motion_request(1, ButtonShapeMask::Rectangle);
        request.audio_ac3 = None;
        let args = build_motion_menu_args(&request);
        assert!(args.iter().any(|arg| arg == "anullsrc=r=48000:cl=stereo"));
        assert!(filter_complex(&args).contains("[3:a]atrim="));
    }

    #[test]
    fn menu_args_use_silent_audio_and_dvd_mux() {
        let args = build_menu_encode_args(&MenuEncodeRequest {
            background_png: PathBuf::from("/tmp/menu.png"),
            audio_ac3: None,
            output_mpg: PathBuf::from("/tmp/menu.mpg"),
            duration_ms: 30_000,
            standard: TvStandard::Ntsc,
            aspect: AspectRatio::FourThree,
            video_kbps: 5_000,
            maxrate_kbps: 8_000,
            fps: FrameRate::NTSC,
        });
        assert!(has_pair(&args, "-loop", "1"));
        assert!(args.iter().any(|arg| arg == "anullsrc=r=48000:cl=stereo"));
        // 900 frames, and audio for half a frame more (30.047 s).
        assert!(has_pair(&args, "-frames:v", "900"));
        assert!(has_pair(&args, "-t", "30.047"));
        assert!(has_pair(&args, "-f", "dvd"));
        assert!(args.iter().any(|arg| arg.ends_with("menu.mpg")));
    }

    fn has_pair(args: &[String], key: &str, value: &str) -> bool {
        args.windows(2)
            .any(|window| window[0] == key && window[1] == value)
    }
}

//! Smart Stream Copy: decides whether an episode's video can be put on an
//! AVCHD/Blu-ray disc as-is, without re-encoding.
//!
//! A copied stream is only accepted when every property the disc format and
//! the muxers depend on matches the project exactly. Anything unknown is a
//! "no": a needless re-encode costs time, a wrong copy costs a coaster.

use kinodisc_domain::{
    AspectRatio, AvchdVideoConfig, DiscCapacity, Episode, FrameRate, HdScan, MediaProbe,
    TvStandard, VideoEncodeMode,
};

/// Outcome of the stream-copy check for one episode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyDecision {
    pub copy: bool,
    /// Video bitrate of the copied stream (kbps), used by the planner.
    pub video_kbps: Option<u32>,
    /// Stable code: `COPY_OK` or the first failed check.
    pub code: &'static str,
    /// Spanish explanation shown in the UI.
    pub note: String,
}

impl CopyDecision {
    fn no(code: &'static str, note: impl Into<String>) -> Self {
        Self {
            copy: false,
            video_kbps: None,
            code,
            note: note.into(),
        }
    }
}

fn same_rate(a: FrameRate, b: FrameRate) -> bool {
    a.is_valid() && b.is_valid() && (a.as_f64() - b.as_f64()).abs() < 0.01
}

/// Checks an episode against the project's AVCHD/Blu-ray video settings.
pub fn avchd_copy_decision(
    episode: &Episode,
    probe: &MediaProbe,
    config: &AvchdVideoConfig,
    capacity: DiscCapacity,
    max_video_kbps: u32,
) -> CopyDecision {
    if episode.video_mode == VideoEncodeMode::Reencode {
        return CopyDecision::no(
            "COPY_DISABLED",
            "Recodificación elegida para este episodio.",
        );
    }
    if episode.burned_subtitle().is_some() {
        return CopyDecision::no(
            "COPY_BURNED_SUBTITLES",
            "Los subtítulos se dibujan en la imagen; se recodifica.",
        );
    }
    if !episode.filters.is_neutral() {
        return CopyDecision::no(
            "COPY_FILTERS",
            "Tiene ajustes de imagen (girar, recortar, color…); se recodifica.",
        );
    }
    let Some(video) = probe.video.as_ref() else {
        return CopyDecision::no("COPY_NO_VIDEO", "El archivo no tiene vídeo analizable.");
    };
    if !video.codec.eq_ignore_ascii_case("h264") {
        return CopyDecision::no(
            "COPY_CODEC",
            format!("El vídeo es {} y el disco necesita H.264.", video.codec),
        );
    }
    let profile = video.profile.as_deref().unwrap_or("");
    if !matches!(profile, "High" | "Main") {
        return CopyDecision::no(
            "COPY_PROFILE",
            if profile.is_empty() {
                "No se conoce el perfil H.264 (vuelve a importar el archivo).".to_string()
            } else {
                format!("Perfil H.264 «{profile}»; el disco necesita High o Main.")
            },
        );
    }
    let max_level = if capacity.is_blu_ray() || config.is_high_frame_rate_1080p() {
        42
    } else {
        41
    };
    match video.level {
        Some(level) if level <= max_level => {}
        Some(level) => {
            return CopyDecision::no(
                "COPY_LEVEL",
                format!(
                    "Nivel H.264 {:.1}; el máximo es {:.1}.",
                    f64::from(level) / 10.0,
                    f64::from(max_level) / 10.0
                ),
            )
        }
        None => {
            return CopyDecision::no(
                "COPY_LEVEL",
                "No se conoce el nivel H.264 (vuelve a importar el archivo).",
            )
        }
    }
    if video.pix_fmt.as_deref() != Some("yuv420p") {
        return CopyDecision::no(
            "COPY_PIXEL_FORMAT",
            format!(
                "Formato de color {}; el disco necesita yuv420p (8 bits).",
                video.pix_fmt.as_deref().unwrap_or("desconocido")
            ),
        );
    }
    let (width, height) = config.resolution.dimensions();
    if video.width != width || video.height != height {
        return CopyDecision::no(
            "COPY_RESOLUTION",
            format!(
                "El vídeo es {}×{} y el proyecto usa {width}×{height}.",
                video.width, video.height
            ),
        );
    }
    let scan = config.scan();
    let field_rate = FrameRate {
        num: config.frame_rate.num.saturating_mul(2),
        den: config.frame_rate.den,
    };
    let rate_ok = same_rate(video.frame_rate, config.frame_rate)
        || (scan != HdScan::Progressive && same_rate(video.frame_rate, field_rate));
    if !rate_ok {
        return CopyDecision::no(
            "COPY_FRAME_RATE",
            format!(
                "El vídeo va a {} fps y el proyecto a {} fps.",
                kinodisc_domain::decimal(video.frame_rate.as_f64(), 3),
                kinodisc_domain::decimal(config.frame_rate.as_f64(), 3)
            ),
        );
    }
    let field_order = video.field_order.as_deref().unwrap_or("unknown");
    let interlaced_source = matches!(field_order, "tt" | "tb" | "bt" | "bb");
    match scan {
        HdScan::Interlaced if !interlaced_source => {
            return CopyDecision::no(
                "COPY_SCAN",
                "El proyecto es entrelazado y el vídeo no lo es.",
            )
        }
        HdScan::Progressive if interlaced_source => {
            return CopyDecision::no(
                "COPY_SCAN",
                "El proyecto es progresivo y el vídeo es entrelazado.",
            )
        }
        _ => {}
    }
    // A copy converts nothing: the stream must already be in the disc's
    // matrix (QA `rel-147`).
    if !kinodisc_avchd::copy_keeps_disc_matrix(video.color_space.as_deref(), config.resolution) {
        return CopyDecision::no(
            "COPY_COLOUR",
            format!(
                "El vídeo declara la codificación de color «{}» y el disco usa {}; se recodifica para convertirla.",
                video.color_space.as_deref().unwrap_or_default().trim(),
                if kinodisc_avchd::disc_colour(config.resolution).matrix() == "bt709" {
                    "BT.709"
                } else {
                    "BT.601"
                }
            ),
        );
    }
    if episode.trim_start_ms.unwrap_or(0) > 0 || episode.trim.is_some_and(|trim| trim.start > 0) {
        return CopyDecision::no(
            "COPY_TRIM",
            "El episodio está recortado al principio; para copiar sin recodificar no puede haber recorte inicial.",
        );
    }
    let audio_bps: u64 = probe
        .audio
        .iter()
        .filter_map(|audio| audio.bitrate_bps)
        .sum();
    let bitrate_bps = video.bitrate_bps.or_else(|| {
        probe
            .bitrate_bps
            .map(|total| total.saturating_sub(audio_bps))
            .filter(|bps| *bps > 0)
    });
    let Some(bitrate_bps) = bitrate_bps else {
        return CopyDecision::no(
            "COPY_BITRATE",
            "No se conoce el bitrate del vídeo; se recodifica por seguridad.",
        );
    };
    let video_kbps = u32::try_from(bitrate_bps.div_ceil(1_000)).unwrap_or(u32::MAX);
    if video_kbps > max_video_kbps {
        return CopyDecision::no(
            "COPY_BITRATE",
            format!(
                "El vídeo usa {video_kbps} kbps y el máximo de {} es {max_video_kbps} kbps.",
                capacity.label()
            ),
        );
    }
    CopyDecision {
        copy: true,
        video_kbps: Some(video_kbps.max(1)),
        code: "COPY_OK",
        note: "Compatible: el vídeo se copia sin recodificar (más rápido y sin pérdida)."
            .to_string(),
    }
}

/// Checks an episode's MPEG-2 for a DVD-Video disc, as it is (owner,
/// 2026-12-02: «anotalo para la siguiente version», after a request on
/// Reddit for TMPGEnc-style smart rendering). Only when the episode asks for
/// «Copiar»: a foreign stream's buffer use cannot be checked before the disc
/// is made, and universal compatibility comes first. The GOPs and the coded
/// frame rate are checked on the copied stream by the encoder
/// (`kinodisc_dvd::DvdEncoder::copy`), which falls back to encoding.
pub fn dvd_copy_decision(
    episode: &Episode,
    probe: &MediaProbe,
    standard: TvStandard,
    aspect: AspectRatio,
    max_video_kbps: u32,
) -> CopyDecision {
    let check = dvd_copy_check(episode, probe, standard, aspect, max_video_kbps);
    if episode.video_mode == VideoEncodeMode::Copy {
        return check;
    }
    // Not asked: say it when the file could go as it is (F-873).
    if check.copy {
        CopyDecision::no(
            "COPY_POSSIBLE",
            "Este MPEG-2 ya cumple la norma del DVD: elige «Copiar sin recodificar» para ponerlo sin recodificar.",
        )
    } else {
        CopyDecision::no(
            "COPY_NOT_ASKED",
            "En DVD el vídeo se copia sin recodificar solo si eliges «Copiar» en el episodio.",
        )
    }
}

fn dvd_copy_check(
    episode: &Episode,
    probe: &MediaProbe,
    standard: TvStandard,
    aspect: AspectRatio,
    max_video_kbps: u32,
) -> CopyDecision {
    if episode.burned_subtitle().is_some() {
        return CopyDecision::no(
            "COPY_BURNED_SUBTITLES",
            "Los subtítulos se dibujan en la imagen; se recodifica.",
        );
    }
    if !episode.filters.is_neutral() {
        return CopyDecision::no(
            "COPY_FILTERS",
            "Tiene ajustes de imagen (girar, recortar, color…); se recodifica.",
        );
    }
    let Some(video) = probe.video.as_ref() else {
        return CopyDecision::no("COPY_NO_VIDEO", "El archivo no tiene vídeo analizable.");
    };
    if !video.codec.eq_ignore_ascii_case("mpeg2video") {
        return CopyDecision::no(
            "COPY_CODEC",
            format!("El vídeo es {} y el DVD necesita MPEG-2.", video.codec),
        );
    }
    // ffprobe: profile «Main», level 8 = Main Level (MP@ML, the DVD's).
    if video.profile.as_deref() != Some("Main") || video.level != Some(8) {
        return CopyDecision::no(
            "COPY_PROFILE",
            format!(
                "El MPEG-2 es {} @ {}; el DVD necesita Main Profile @ Main Level.",
                video.profile.as_deref().unwrap_or("perfil desconocido"),
                video
                    .level
                    .map_or("nivel desconocido".to_string(), |level| format!(
                        "nivel {level}"
                    ))
            ),
        );
    }
    if video.pix_fmt.as_deref() != Some("yuv420p") {
        return CopyDecision::no(
            "COPY_PIXEL_FORMAT",
            format!(
                "Formato de color {}; el DVD necesita yuv420p.",
                video.pix_fmt.as_deref().unwrap_or("desconocido")
            ),
        );
    }
    let height = match standard {
        TvStandard::Pal => 576,
        _ => 480,
    };
    if !matches!(video.width, 720 | 704) || video.height != height {
        return CopyDecision::no(
            "COPY_RESOLUTION",
            format!(
                "El vídeo es {}×{} y para copiarlo en este DVD tiene que ser 720×{height} o 704×{height}.",
                video.width, video.height
            ),
        );
    }
    let rate_ok = match standard {
        TvStandard::Pal => same_rate(video.frame_rate, FrameRate::PAL),
        // 23.976 only as a stream with repeat flags: the encoder checks the
        // coded rate (29.97) on the copied stream.
        _ => {
            same_rate(video.frame_rate, FrameRate::FPS_29_97)
                || same_rate(video.frame_rate, FrameRate::FPS_23_976)
        }
    };
    if !rate_ok {
        return CopyDecision::no(
            "COPY_FRAME_RATE",
            format!(
                "El vídeo va a {} fps y el DVD {} necesita {}.",
                kinodisc_domain::decimal(video.frame_rate.as_f64(), 3),
                if standard == TvStandard::Pal {
                    "PAL"
                } else {
                    "NTSC"
                },
                if standard == TvStandard::Pal {
                    "25"
                } else {
                    "29,97"
                }
            ),
        );
    }
    let wanted_aspect = match aspect {
        AspectRatio::SixteenNine => "16:9",
        _ => "4:3",
    };
    if video.display_aspect_ratio.as_deref() != Some(wanted_aspect) {
        return CopyDecision::no(
            "COPY_ASPECT",
            format!(
                "El vídeo es {} y el disco {wanted_aspect}.",
                video
                    .display_aspect_ratio
                    .as_deref()
                    .unwrap_or("de aspecto desconocido")
            ),
        );
    }
    if episode.trim_start_ms.is_some() || episode.trim_end_ms.is_some() || episode.trim.is_some() {
        return CopyDecision::no(
            "COPY_TRIM",
            "El episodio está recortado; para copiar sin recodificar no puede haber recorte.",
        );
    }
    let audio_bps: u64 = probe
        .audio
        .iter()
        .filter_map(|audio| audio.bitrate_bps)
        .sum();
    let bitrate_bps = video.bitrate_bps.or_else(|| {
        probe
            .bitrate_bps
            .map(|total| total.saturating_sub(audio_bps))
            .filter(|bps| *bps > 0)
    });
    let Some(bitrate_bps) = bitrate_bps else {
        return CopyDecision::no(
            "COPY_BITRATE",
            "No se conoce el bitrate del vídeo; se recodifica por seguridad.",
        );
    };
    let video_kbps = u32::try_from(bitrate_bps.div_ceil(1_000)).unwrap_or(u32::MAX);
    if video_kbps > max_video_kbps {
        return CopyDecision::no(
            "COPY_BITRATE",
            format!(
                "El vídeo usa {video_kbps} kbps y con el audio del episodio el DVD admite {max_video_kbps} kbps."
            ),
        );
    }
    // The stream's own headers, read when the file was added (F-882): the
    // same limits the encoder checks on the copied stream.
    let Some(facts) = video.mpeg2 else {
        return CopyDecision {
            copy: true,
            video_kbps: Some(video_kbps.max(1)),
            code: "COPY_OK",
            // Added before 1.3.8: the probe has no header facts, so the
            // buffer, the peaks and the GOPs are checked when the disc is made.
            note: "Compatible por lo que se ve del archivo: se copia sin recodificar si al empezar el búfer, los picos y el GOP también están dentro de la norma del DVD; si no, se codifica. Vuelve a añadir el archivo para comprobarlo ya."
                .to_string(),
        };
    };
    let pal = standard == TvStandard::Pal;
    let (gop_limit, field_rate) = if pal {
        (DVD_PAL_MAX_GOP_FIELDS, 50.0)
    } else {
        (DVD_NTSC_MAX_GOP_FIELDS, 59.94)
    };
    if facts.max_gop_fields == 0 || facts.max_gop_fields > gop_limit {
        return CopyDecision::no(
            "COPY_GOP",
            format!(
                "Tiene una imagen completa cada {} s y el DVD admite cada {} s como máximo; se recodifica.",
                kinodisc_domain::decimal(f64::from(facts.max_gop_fields) / field_rate, 1),
                kinodisc_domain::decimal(f64::from(gop_limit) / field_rate, 1)
            ),
        );
    }
    if facts.vbv_bits > DVD_VBV_BITS {
        return CopyDecision::no(
            "COPY_BUFFER",
            format!(
                "Su memoria de lectura (búfer) es de {} KB y el DVD admite {} KB; se recodifica.",
                facts.vbv_bits / 8 / 1000,
                DVD_VBV_BITS / 8 / 1000
            ),
        );
    }
    if facts.peak_bps > DVD_PEAK_BPS {
        return CopyDecision::no(
            "COPY_PEAK",
            format!(
                "Declara picos de {} kb/s y el DVD admite {}; se recodifica.",
                facts.peak_bps / 1000,
                DVD_PEAK_BPS / 1000
            ),
        );
    }
    if facts.frame_rate_code != if pal { 3 } else { 4 } {
        return CopyDecision::no(
            "COPY_FRAME_RATE",
            format!(
                "La cadencia guardada en el vídeo no es la del DVD {}; se recodifica.",
                if pal { "PAL" } else { "NTSC" }
            ),
        );
    }
    CopyDecision {
        copy: true,
        video_kbps: Some(video_kbps.max(1)),
        code: "COPY_OK",
        note: "Cumple la norma del DVD (búfer, picos y GOP leídos del archivo): se copia sin recodificar. Si al hacer el disco algo no cumple, se codifica."
            .to_string(),
    }
}

/// DVD limits the copied stream must keep (the same as
/// `kinodisc_dvd`'s checks on the copied stream).
const DVD_VBV_BITS: u64 = 1_835_008;
const DVD_PEAK_BPS: u64 = 9_800_000;
const DVD_NTSC_MAX_GOP_FIELDS: u32 = 36;
const DVD_PAL_MAX_GOP_FIELDS: u32 = 30;

#[cfg(test)]
mod tests {
    use super::*;
    use kinodisc_domain::{AvchdResolution, MediaProbe, VideoStreamInfo};

    fn dvd_probe() -> MediaProbe {
        let mut source = probe(720, 480, FrameRate::FPS_29_97, "tt");
        let video = source.video.as_mut().unwrap();
        video.codec = "mpeg2video".into();
        video.profile = Some("Main".into());
        video.level = Some(8);
        video.display_aspect_ratio = Some("16:9".into());
        video.bitrate_bps = Some(6_000_000);
        video.mpeg2 = Some(kinodisc_domain::Mpeg2Facts {
            vbv_bits: 1_835_008,
            peak_bps: 9_000_000,
            max_gop_fields: 30,
            frame_rate_code: 4,
        });
        source
    }

    #[test]
    fn the_plan_refuses_a_copy_its_headers_already_break() {
        // F-882: the plan used to say «se copia» and the disc then refused.
        let mut asked = episode();
        asked.video_mode = VideoEncodeMode::Copy;
        let check = |edit: fn(&mut kinodisc_domain::Mpeg2Facts)| {
            let mut source = dvd_probe();
            edit(source.video.as_mut().unwrap().mpeg2.as_mut().unwrap());
            dvd_copy_decision(
                &asked,
                &source,
                TvStandard::Ntsc,
                AspectRatio::SixteenNine,
                9_000,
            )
        };
        let ok = check(|_| {});
        assert!(ok.copy, "{ok:?}");
        let gop = check(|facts| facts.max_gop_fields = 60);
        assert_eq!(gop.code, "COPY_GOP");
        assert!(gop.note.contains("1,0 s"), "{}", gop.note);
        assert!(!gop.copy);
        assert_eq!(
            check(|facts| facts.vbv_bits = 8 * 1024 * 1024).code,
            "COPY_BUFFER"
        );
        assert_eq!(check(|facts| facts.peak_bps = 12_000_000).code, "COPY_PEAK");
        assert_eq!(
            check(|facts| facts.frame_rate_code = 1).code,
            "COPY_FRAME_RATE"
        );
        // A probe saved before 1.3.8 has no facts: still copied, checked later.
        let mut old = dvd_probe();
        old.video.as_mut().unwrap().mpeg2 = None;
        assert!(
            dvd_copy_decision(
                &asked,
                &old,
                TvStandard::Ntsc,
                AspectRatio::SixteenNine,
                9_000
            )
            .copy
        );
    }

    #[test]
    fn a_dvd_ready_mpeg2_is_copied_only_when_asked() {
        let mut asked = episode();
        asked.video_mode = VideoEncodeMode::Copy;
        let decision = dvd_copy_decision(
            &asked,
            &dvd_probe(),
            TvStandard::Ntsc,
            AspectRatio::SixteenNine,
            9_000,
        );
        assert!(decision.copy, "{decision:?}");
        assert_eq!(decision.video_kbps, Some(6_000));
        let auto = dvd_copy_decision(
            &episode(),
            &dvd_probe(),
            TvStandard::Ntsc,
            AspectRatio::SixteenNine,
            9_000,
        );
        assert_eq!(auto.code, "COPY_POSSIBLE");
        assert!(!auto.copy);
        let mut h264 = dvd_probe();
        h264.video.as_mut().unwrap().codec = "h264".into();
        let auto_h264 = dvd_copy_decision(
            &episode(),
            &h264,
            TvStandard::Ntsc,
            AspectRatio::SixteenNine,
            9_000,
        );
        assert_eq!(auto_h264.code, "COPY_NOT_ASKED");
    }

    #[test]
    fn a_mpeg2_outside_the_dvd_rules_is_encoded() {
        let mut asked = episode();
        asked.video_mode = VideoEncodeMode::Copy;
        let check = |source: &MediaProbe, standard, aspect, max| {
            dvd_copy_decision(&asked, source, standard, aspect, max).code
        };
        let ok = dvd_probe();
        assert_eq!(
            check(&ok, TvStandard::Pal, AspectRatio::SixteenNine, 9_000),
            "COPY_RESOLUTION"
        );
        assert_eq!(
            check(&ok, TvStandard::Ntsc, AspectRatio::FourThree, 9_000),
            "COPY_ASPECT"
        );
        assert_eq!(
            check(&ok, TvStandard::Ntsc, AspectRatio::SixteenNine, 5_000),
            "COPY_BITRATE"
        );
        let mut high = ok.clone();
        high.video.as_mut().unwrap().level = Some(4);
        assert_eq!(
            check(&high, TvStandard::Ntsc, AspectRatio::SixteenNine, 9_000),
            "COPY_PROFILE"
        );
        let mut h264 = ok.clone();
        h264.video.as_mut().unwrap().codec = "h264".into();
        assert_eq!(
            check(&h264, TvStandard::Ntsc, AspectRatio::SixteenNine, 9_000),
            "COPY_CODEC"
        );
        let mut small = ok.clone();
        small.video.as_mut().unwrap().width = 352;
        assert_eq!(
            check(&small, TvStandard::Ntsc, AspectRatio::SixteenNine, 9_000),
            "COPY_RESOLUTION"
        );
    }

    fn probe(width: u32, height: u32, rate: FrameRate, field: &str) -> MediaProbe {
        MediaProbe {
            format_name: "mpegts".into(),
            duration_ms: Some(60_000),
            size_bytes: None,
            bitrate_bps: Some(20_000_000),
            video: Some(VideoStreamInfo {
                index: 0,
                codec: "h264".into(),
                width,
                height,
                frame_rate: rate,
                sample_aspect_ratio: None,
                display_aspect_ratio: None,
                pix_fmt: Some("yuv420p".into()),
                field_order: Some(field.into()),
                color_space: None,
                bit_depth: Some(8),
                profile: Some("High".into()),
                level: Some(41),
                bitrate_bps: Some(18_000_000),
                mpeg2: None,
            }),
            audio: Vec::new(),
            subtitle_streams: 0,
            subtitle_tracks: Vec::new(),
            chapters: Vec::new(),
        }
    }

    fn episode() -> Episode {
        serde_json::from_value(serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "number": 1,
            "title": "Ep",
            "video": "00000000-0000-0000-0000-000000000002"
        }))
        .expect("episode")
    }

    fn config(resolution: AvchdResolution, rate: FrameRate) -> AvchdVideoConfig {
        AvchdVideoConfig {
            resolution,
            frame_rate: rate,
            ..AvchdVideoConfig::default()
        }
    }

    #[test]
    fn compliant_1080p24_stream_is_copied() {
        let decision = avchd_copy_decision(
            &episode(),
            &probe(1920, 1080, FrameRate::FPS_23_976, "progressive"),
            &config(AvchdResolution::R1080p, FrameRate::FPS_23_976),
            DiscCapacity::Bd25,
            38_000,
        );
        assert!(decision.copy, "{decision:?}");
        assert_eq!(decision.video_kbps, Some(18_000));
    }

    #[test]
    fn camcorder_1080i_reporting_field_rate_is_copied() {
        let decision = avchd_copy_decision(
            &episode(),
            &probe(1920, 1080, FrameRate::FPS_50, "tt"),
            &config(AvchdResolution::R1080i, FrameRate::PAL),
            DiscCapacity::Bd25,
            38_000,
        );
        assert!(decision.copy, "{decision:?}");
    }

    #[test]
    fn a_stream_that_names_another_colour_matrix_is_re_encoded() {
        let cfg = config(AvchdResolution::R1080p, FrameRate::FPS_23_976);
        let mut source = probe(1920, 1080, FrameRate::FPS_23_976, "progressive");
        for tag in ["bt709", "unknown"] {
            source.video.as_mut().unwrap().color_space = Some(tag.into());
            let decision =
                avchd_copy_decision(&episode(), &source, &cfg, DiscCapacity::Bd25, 38_000);
            assert!(decision.copy, "{tag}: {decision:?}");
        }
        source.video.as_mut().unwrap().color_space = Some("smpte170m".into());
        let decision = avchd_copy_decision(&episode(), &source, &cfg, DiscCapacity::Bd25, 38_000);
        assert_eq!(decision.code, "COPY_COLOUR");
        assert!(decision.note.contains("«smpte170m»") && decision.note.contains("BT.709"));
    }

    #[test]
    fn mismatches_and_trims_force_a_reencode() {
        let cfg = config(AvchdResolution::R1080p, FrameRate::FPS_23_976);
        let wrong_size = probe(1280, 720, FrameRate::FPS_23_976, "progressive");
        assert_eq!(
            avchd_copy_decision(&episode(), &wrong_size, &cfg, DiscCapacity::Bd25, 38_000).code,
            "COPY_RESOLUTION"
        );
        let wrong_rate = probe(1920, 1080, FrameRate::PAL, "progressive");
        assert_eq!(
            avchd_copy_decision(&episode(), &wrong_rate, &cfg, DiscCapacity::Bd25, 38_000).code,
            "COPY_FRAME_RATE"
        );
        let mut trimmed = episode();
        trimmed.trim_start_ms = Some(1_000);
        let ok = probe(1920, 1080, FrameRate::FPS_23_976, "progressive");
        assert_eq!(
            avchd_copy_decision(&trimmed, &ok, &cfg, DiscCapacity::Bd25, 38_000).code,
            "COPY_TRIM"
        );
        assert_eq!(
            avchd_copy_decision(&episode(), &ok, &cfg, DiscCapacity::Dvd5, 15_000).code,
            "COPY_BITRATE"
        );
        let mut reencode = episode();
        reencode.video_mode = VideoEncodeMode::Reencode;
        assert!(!avchd_copy_decision(&reencode, &ok, &cfg, DiscCapacity::Bd25, 38_000).copy);
        let mut hevc = ok.clone();
        hevc.video.as_mut().unwrap().codec = "hevc".into();
        assert_eq!(
            avchd_copy_decision(&episode(), &hevc, &cfg, DiscCapacity::Bd25, 38_000).code,
            "COPY_CODEC"
        );
    }
}

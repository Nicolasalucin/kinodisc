//! Bitrate planning for DVD-Video.
//!
//! The calculator follows the approved Section 8 model:
//! nominal capacity -> header reserve -> fill target -> fixed menu/intro
//! reserve -> MPEG-PS/NAV overhead -> episode audio/subtitles -> video bitrate.

use kinodisc_domain::{
    AssetId, AuthoringMode, AvchdPlanDetails, AvchdResolution, AvchdVideoConfig, Diagnostic,
    DiscCapacity, DvdProfile, EncodingPriority, Episode, EpisodeId, FrameRate, LayerBreakMode,
    MediaAsset, MediaProbe, Project, VideoConfig,
};
use std::collections::{HashMap, HashSet};

pub mod stream_copy;
/// «El episodio N no se puede copiar sin recodificar: <motivo>; se
/// recodifica.», said once: most reasons already end in «se recodifica»
/// (F-909); the reason follows the colon in lower case.
fn copy_fallback_message(number: impl std::fmt::Display, note: &str) -> String {
    let reason = note.trim().trim_end_matches('.');
    let mut chars = reason.chars();
    let reason = match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect::<String>(),
        None => String::new(),
    };
    if reason.ends_with("se recodifica") || reason.ends_with("se codifica") {
        format!("El episodio {number} no se puede copiar sin recodificar: {reason}.")
    } else {
        format!("El episodio {number} no se puede copiar sin recodificar: {reason}; se recodifica.")
    }
}

#[cfg(test)]
mod copy_fallback_tests {
    #[test]
    fn the_fallback_says_it_once() {
        assert_eq!(
            super::copy_fallback_message(
                1,
                "Tiene una imagen completa cada 1,0 s y el DVD admite cada 0,6 s como máximo; se recodifica."
            ),
            "El episodio 1 no se puede copiar sin recodificar: tiene una imagen completa cada 1,0 s y el DVD admite cada 0,6 s como máximo; se recodifica."
        );
        assert_eq!(
            super::copy_fallback_message(2, "El vídeo es h264 y el DVD necesita MPEG-2."),
            "El episodio 2 no se puede copiar sin recodificar: el vídeo es h264 y el DVD necesita MPEG-2; se recodifica."
        );
    }
}

pub use stream_copy::{avchd_copy_decision, dvd_copy_decision, CopyDecision};

pub use kinodisc_domain::budget::{BitratePlan, BudgetPolicy, EpisodeBitrate, PlanFallback};
pub use kinodisc_domain::TvStandard;

pub const CRATE_NAME: &str = "kinodisc-plan";

const MENU_VIDEO_KBPS: u32 = 5_000;
const INTRO_VIDEO_KBPS: u32 = 5_000;
/// DVD subtitle packs per track: a cue every 10 s took about 3 kb/s (QA
/// `iso-137e`); dialogue has more cues.
const SUBTITLE_KBPS_PER_TRACK: u32 = 10;
/// BDMV files (index, objects, playlists, clip info) and the UDF 2.50 file
/// system of an HD disc, reserved with room.
pub const HD_STRUCTURE_BYTES: u64 = 8 * 1024 * 1024;
/// HD menu clips are x264 at constant quality (CRF 23), so their size is
/// the picture's: video kb/s at 1920x1080 by kind of background, scaled by
/// the picture area. Measured in the M2TS at 720p with 192 kb/s music: the
/// Harry Potter disc's nine 61 s poster menus, 0.63 to 1.0 Mb/s (QA
/// `hp-137`, run 8); a 60 s page of five moving thumbnails, 9.1 MB, 1.19
/// Mb/s (QA `iso-137f`). The nine poster menus add up under the still figure (59 MB for 46);
/// the root one alone is 1 MB over. A
/// full-screen video background was not measured.
const HD_MENU_STILL_KBPS: u32 = 1_200;
const HD_MENU_MOTION_BUTTONS_KBPS: u32 = 2_400;
const HD_MENU_VIDEO_KBPS: u32 = 10_000;
const HD_MENU_AUDIO_KBPS: u32 = 192;
const HD_MENU_SECONDS: u64 = 62;
const MENU_OVERHEAD_BYTES: u64 = 2_000_000;
const INTRO_OVERHEAD_BYTES: u64 = 1_000_000;
const IFO_BYTES: u64 = 2 * 1024 * 1024;
const D1_MIN_KBPS: u32 = 2_500;
/// Below this the automatic profile picks Half-D1. Measured on the 1.3.5
/// line (QA `cmp-152`: NTSC 16:9, four film and animation excerpts and one
/// with added grain, VMAF NEG after upscaling the half picture): Half-D1 is
/// better below 870 to 980 kb/s on three excerpts, 990 to 1070 with grain
/// and 1220 to 1310 on one; above that full D1 is 1 to 5 points ahead up to
/// 1800 kb/s, where 1.3 switched (an SSIM measurement of an older line).
const AUTO_HALF_D1_BELOW_KBPS: u32 = 1_000;
const HALF_D1_MIN_KBPS: u32 = 1_200;
/// The lowest rate the automatic profile accepts for full D1: the rate
/// Half-D1 was already accepted at, so no disc that was refused before is
/// made now, and none that was made is refused.
const AUTO_D1_MIN_KBPS: u32 = HALF_D1_MIN_KBPS;
const DVD_MAX_TOTAL_KBPS: u32 = 10_080;
/// Below this HD video rate the plan suggests 720p over 1080 lines (QA
/// m-139c: with x264 at matched rates 720p won at 1000 kb/s on both clips
/// and crossed at about 1350 kb/s (anime) and 2000 kb/s (CG)).
const SUGGEST_720P_BELOW_KBPS: u32 = 1_300;

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("el proyecto tiene errores: {0}")]
    InvalidProject(String),
    #[error("se esperaba un proyecto DVD-Video, no AVCHD")]
    UnsupportedMode,
    #[error("el proyecto no tiene episodios")]
    NoEpisodes,
    #[error("el asset {asset} no existe")]
    MissingAsset { asset: AssetId },
    #[error("el episodio {episode} no tiene una duración conocida")]
    MissingEpisodeDuration { episode: EpisodeId },
    #[error("no queda presupuesto para video después de menús, intro y audio")]
    NoVideoBudget,
}

#[derive(Debug, Clone, Copy)]
struct EpisodeInput {
    id: EpisodeId,
    number: u16,
    duration_ms: u64,
    audio_kbps: u32,
    subtitle_kbps: u32,
    priority: EncodingPriority,
}

/// Los sectores DVD son de 2048 bytes y el cambio de capa debe caer en un
/// bloque ECC de 16 sectores, tal como exige el estándar DVD-9.
const DVD_SECTOR_BYTES: u64 = 2048;
const DVD_ECC_SECTORS: u64 = 16;

/// Largest layer 0 accepted by both DVD-R DL (2,084,960) and DVD+R DL media.
const DVD9_MAX_LAYER0_SECTORS: u64 = 2_084_960;

/// OTP images are split at the middle of the recorded data (L0 >= L1), rounded
/// up to an ECC block and capped at the layer-0 capacity.
fn dvd9_layer_break_sector(capacity: DiscCapacity, estimated_bytes: u64) -> Option<u64> {
    if capacity != DiscCapacity::Dvd9 {
        return None;
    }
    let sectors = estimated_bytes.div_ceil(DVD_SECTOR_BYTES);
    let middle = sectors.div_ceil(2).div_ceil(DVD_ECC_SECTORS) * DVD_ECC_SECTORS;
    Some(middle.clamp(DVD_ECC_SECTORS, DVD9_MAX_LAYER0_SECTORS))
}

fn layer_break_mode(capacity: DiscCapacity, mode: LayerBreakMode) -> Option<LayerBreakMode> {
    (capacity == DiscCapacity::Dvd9).then_some(mode)
}

/// Computes a deterministic DVD-Video bitrate plan from the project and cached
/// or freshly probed media metadata.
pub fn calculate_bitrate_plan(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
) -> Result<BitratePlan, PlanError> {
    calculate_bitrate_plan_for_media(project, probes, None)
}

/// The size a disc is planned for: the blank in the burner (`media`, read
/// from the drive) when it is of the project's size, else the standard
/// capacity. A disc from another family (a DVD-9 blank in a DVD-5 project)
/// or one with little room left is not used: the produce window says so.
pub fn planned_capacity_bytes(standard: u64, media: Option<u64>) -> u64 {
    match media {
        Some(bytes) if bytes >= standard / 2 && bytes as u128 * 100 <= standard as u128 * 102 => {
            bytes
        }
        _ => standard,
    }
}

/// `calculate_bitrate_plan` for the blank in the burner (owner, 2026-11-29:
/// «inserte disco para llenar completamente el disco»).
pub fn calculate_bitrate_plan_for_media(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    media: Option<u64>,
) -> Result<BitratePlan, PlanError> {
    let mut plan = calculate_plan_for_format(project, probes, media)?;
    // Player preset: compatibility notes travel with the plan so the UI and
    // the render log show them next to the capacity warnings.
    plan.warnings
        .extend(project.disc.player_preset.check(project));
    // Episodes no menu button can start: shown with the plan (VBR panel,
    // production) so they are fixed before the disc is made.
    plan.warnings.extend(
        project
            .validate()
            .into_iter()
            .filter(|diagnostic| diagnostic.code == "W_EPISODE_NO_BUTTON"),
    );
    // Blu-ray/AVCHD titles share one audio layout: episodes whose tracks
    // differ get them relabelled, repeated or dropped. Said before producing.
    if matches!(project.disc.mode, kinodisc_domain::AuthoringMode::Avchd) {
        let layouts: HashSet<Vec<String>> = project
            .episodes
            .iter()
            .filter(|episode| !episode.audio.is_empty())
            .map(|episode| {
                episode
                    .audio
                    .iter()
                    .map(|track| track.language.to_ascii_lowercase())
                    .collect()
            })
            .collect();
        if layouts.len() > 1 {
            plan.warnings.push(Diagnostic::warning(
                "W_AVCHD_AUDIO_LAYOUT",
                "Los episodios tienen distintas pistas de audio; en Blu-ray y AVCHD todos los títulos usan las mismas, así que algunas se renombran, se repiten o se quitan.",
            ));
        }
    }
    // Blu-ray/AVCHD subtitle streams go by position; one that mixes
    // languages is named after the first: said before producing.
    if matches!(project.disc.mode, kinodisc_domain::AuthoringMode::Avchd) {
        let (slots, mixed) = project.avchd_subtitle_slots();
        for slot in mixed {
            plan.warnings.push(Diagnostic::warning(
                "W_PGS_SLOT_LANGUAGES",
                format!(
                    "La pista de subtítulos {} tiene idiomas distintos según el episodio; el disco la anuncia como «{}».",
                    slot + 1,
                    slots[slot]
                ),
            ));
        }
    }
    Ok(plan)
}

fn calculate_plan_for_format(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    media: Option<u64>,
) -> Result<BitratePlan, PlanError> {
    let errors: Vec<String> = project
        .validate()
        .into_iter()
        .filter(Diagnostic::is_error)
        .map(|diagnostic| diagnostic.to_string())
        .collect();
    if !errors.is_empty() {
        return Err(PlanError::InvalidProject(errors.join("; ")));
    }

    if let VideoConfig::Avchd(config) = &project.disc.video {
        return calculate_avchd_plan(project, probes, config, media);
    }
    // `auto_half_d1_after_ms` is no longer read: the bitrate decides (1.3).
    let requested_profile = match &project.disc.video {
        VideoConfig::Dvd(config) => config.profile,
        VideoConfig::Avchd(_) => return Err(PlanError::UnsupportedMode),
    };
    if project.episodes.is_empty() {
        return Err(PlanError::NoEpisodes);
    }

    let capacity = project.disc.capacity;
    let policy = &project.budget;
    let disc_bytes = planned_capacity_bytes(capacity.nominal_bytes(), media);
    let vob_budget = policy.fill_bytes(disc_bytes);
    let mut warnings = Vec::new();

    let audio_layout = project.episodes.first().map(|episode| episode.audio.len());
    for episode in &project.episodes {
        if audio_layout.is_some_and(|count| count != episode.audio.len()) {
            warnings.push(Diagnostic::warning(
                "W_AUDIO_LAYOUT_MISMATCH",
                format!(
                    "El episodio {} tiene {} de audio y el primero tiene {}. El disco usa el orden de pistas del primer episodio.",
                    episode.number,
                    kinodisc_domain::count(episode.audio.len(), "pista", "pistas"),
                    audio_layout.unwrap_or(0)
                ),
            ));
        }
        if episode
            .audio
            .iter()
            .any(|audio| audio.source_path.is_some())
        {
            warnings.push(Diagnostic::warning(
                "W_EXTERNAL_AUDIO",
                format!(
                    "El episodio {} usa un audio externo; el codificador usa el audio que trae el vídeo.",
                    episode.number
                ),
            ));
        }
        if episode.subtitles.iter().any(|subtitle| {
            subtitle.source_path.is_none() && !project.is_pgs_track(episode, subtitle)
        }) {
            warnings.push(Diagnostic::warning(
                "W_SUBTITLE_STREAM_SOURCE",
                format!(
                    "El episodio {} tiene subtítulos de texto internos; se extraerán del vídeo con FFmpeg antes de multiplexarlos.",
                    episode.number
                ),
            ));
        }
    }

    let menus_bytes = estimate_menus_bytes(project);
    let intro_bytes = estimate_intro_bytes(project, probes, &mut warnings);
    let ifo_bytes = IFO_BYTES;
    let fixed_bytes = menus_bytes
        .saturating_add(intro_bytes)
        .saturating_add(ifo_bytes);
    if fixed_bytes >= vob_budget {
        return Err(PlanError::NoVideoBudget);
    }

    let episode_vob_budget = vob_budget - fixed_bytes;
    let mux_ppm = policy.mux_overhead_ppm as u64;
    let episode_es_budget = episode_vob_budget.saturating_mul(1_000_000) / (1_000_000 + mux_ppm);

    let mut episodes = Vec::with_capacity(project.episodes.len());
    let mut copies: Vec<CopyDecision> = Vec::with_capacity(project.episodes.len());
    // A fixed video rate set on the episode (encode_override): like a copy,
    // it leaves the shared budget.
    let mut fixed: Vec<Option<u32>> = Vec::with_capacity(project.episodes.len());
    let mut audio_total = 0u64;
    let mut subtitle_total = 0u64;
    let mut total_duration_ms = 0u64;

    for episode in &project.episodes {
        let asset = project
            .asset(episode.video)
            .ok_or(PlanError::MissingAsset {
                asset: episode.video,
            })?;
        let probe = probe_for(asset, probes);
        let duration_ms = episode_duration_ms(episode, probe, project.disc.standard.frame_rate())
            .ok_or(PlanError::MissingEpisodeDuration {
            episode: episode.id,
        })?;
        if duration_ms == 0 {
            return Err(PlanError::MissingEpisodeDuration {
                episode: episode.id,
            });
        }
        let audio_kbps = episode_audio_kbps(episode, project);
        let subtitle_kbps = episode.subtitles.len() as u32 * SUBTITLE_KBPS_PER_TRACK;
        let decision = dvd_copy_decision(
            episode,
            probe,
            project.disc.standard,
            project.disc.aspect,
            DVD_MAX_TOTAL_KBPS
                .saturating_sub(audio_kbps)
                .saturating_sub(100)
                .min(policy.max_video_kbps.max(1)),
        );
        if !decision.copy && episode.video_mode == kinodisc_domain::VideoEncodeMode::Copy {
            warnings.push(Diagnostic::warning(
                "W_STREAM_COPY_FALLBACK",
                copy_fallback_message(episode.number, &decision.note),
            ));
        }
        let cap = DVD_MAX_TOTAL_KBPS
            .saturating_sub(audio_kbps)
            .saturating_sub(100)
            .min(policy.max_video_kbps.max(1));
        fixed.push(fixed_video_kbps(episode, cap, &mut warnings));
        copies.push(decision);
        audio_total = audio_total.saturating_add(bytes_for(duration_ms, audio_kbps));
        subtitle_total = subtitle_total.saturating_add(bytes_for(duration_ms, subtitle_kbps));
        total_duration_ms = total_duration_ms.saturating_add(duration_ms);
        episodes.push(EpisodeInput {
            id: episode.id,
            number: episode.number,
            duration_ms,
            audio_kbps,
            subtitle_kbps,
            priority: episode.encoding_priority,
        });
    }

    if total_duration_ms == 0 {
        return Err(PlanError::NoEpisodes);
    }

    let video_budget_bytes = episode_es_budget
        .saturating_sub(audio_total)
        .saturating_sub(subtitle_total);
    if video_budget_bytes == 0 {
        return Err(PlanError::NoVideoBudget);
    }

    // Copied MPEG-2 (only on «Copiar»): its size is fixed; the rest of the
    // video budget is shared by the episodes that are encoded.
    let split = |copies: &[CopyDecision]| -> u64 {
        let (copied_bytes, copied_ms) = episodes.iter().zip(copies).zip(&fixed).fold(
            (0u64, 0u64),
            |(bytes, ms), ((episode, decision), fixed)| match decision
                .video_kbps
                .filter(|_| decision.copy)
                .or(*fixed)
            {
                Some(kbps) => (
                    bytes.saturating_add(bytes_for(episode.duration_ms, kbps)),
                    ms.saturating_add(episode.duration_ms),
                ),
                None => (bytes, ms),
            },
        );
        let encoded_ms = total_duration_ms.saturating_sub(copied_ms);
        if encoded_ms == 0 {
            return u64::from(policy.max_video_kbps.max(1));
        }
        (video_budget_bytes.saturating_sub(copied_bytes) as u128 * 8 / encoded_ms as u128) as u64
    };
    let mut raw_video_kbps = split(&copies);
    // A DVD title set has one picture size: when the disc falls to half
    // resolution, full-size copies cannot join it and are encoded.
    if requested_profile == DvdProfile::HalfD1
        || (requested_profile == DvdProfile::Auto
            && raw_video_kbps < AUTO_HALF_D1_BELOW_KBPS as u64)
    {
        for (episode, decision) in project.episodes.iter().zip(copies.iter_mut()) {
            if decision.copy {
                *decision = CopyDecision {
                    copy: false,
                    video_kbps: None,
                    code: "COPY_RESOLUTION",
                    note: "El disco queda en media resolución y el vídeo es de resolución completa; se recodifica.".to_string(),
                };
                warnings.push(Diagnostic::warning(
                    "W_STREAM_COPY_FALLBACK",
                    copy_fallback_message(episode.number, &decision.note),
                ));
            }
        }
        raw_video_kbps = split(&copies);
    }
    let auto_half_d1 =
        requested_profile == DvdProfile::Auto && raw_video_kbps < AUTO_HALF_D1_BELOW_KBPS as u64;
    let profile = match requested_profile {
        DvdProfile::Auto => {
            if auto_half_d1 {
                DvdProfile::HalfD1
            } else {
                DvdProfile::D1
            }
        }
        explicit => explicit,
    };
    let min_video_kbps = match profile {
        DvdProfile::HalfD1 => HALF_D1_MIN_KBPS,
        // D1 chosen by the automatic profile is better than Half-D1 down to
        // the switch point, whatever the budget's minimum says.
        DvdProfile::D1 if requested_profile == DvdProfile::Auto => AUTO_D1_MIN_KBPS,
        DvdProfile::D1 | DvdProfile::Auto => policy.min_video_kbps.max(D1_MIN_KBPS),
    };
    let max_video_kbps = policy.max_video_kbps.max(1);
    let video_kbps = raw_video_kbps.min(max_video_kbps as u64) as u32;

    if auto_half_d1 {
        warnings.push(Diagnostic::warning(
            "W_HALF_D1_AUTO",
            format!(
                "Se activó Half-D1 automáticamente: con {} kbps de vídeo, media resolución se ve mejor que la completa (por debajo de {} kbps).",
                raw_video_kbps, AUTO_HALF_D1_BELOW_KBPS
            ),
        ));
    }
    // Reported after the fill check: on short content W_UNDERFILL already
    // explains it, and the raw figure (hundreds of thousands of kbps) only
    // alarms.
    let bitrate_capped = raw_video_kbps > max_video_kbps as u64;
    if requested_profile == DvdProfile::D1 && raw_video_kbps < D1_MIN_KBPS as u64 {
        warnings.push(Diagnostic::warning(
            "W_D1_FORCED_LOW",
            format!(
                "D1 está forzado pero el bitrate calculado ({} kbps) es inferior a {} kbps.",
                raw_video_kbps, D1_MIN_KBPS
            ),
        ));
    }

    let allocated = priority_video_kbps(&episodes, video_kbps, max_video_kbps);
    let mut per_episode = Vec::with_capacity(episodes.len());
    let mut estimated_total = fixed_bytes;
    for (((episode, allocated_kbps), decision), fixed_kbps) in
        episodes.iter().zip(allocated).zip(&copies).zip(&fixed)
    {
        let max_for_audio = DVD_MAX_TOTAL_KBPS
            .saturating_sub(episode.audio_kbps)
            .saturating_sub(100);
        let copied = decision.video_kbps.filter(|_| decision.copy);
        let allocated_kbps = copied.or(*fixed_kbps).unwrap_or(allocated_kbps);
        let episode_video_kbps = allocated_kbps.min(max_for_audio).max(1);
        if episode_video_kbps < allocated_kbps {
            // The DVD mux limit is applied by design; this is a note, not a
            // problem to fix.
            warnings.push(Diagnostic::info(
                "I_EPISODE_BITRATE_CAP",
                format!(
                    "El episodio {} se limita a {} kbps para respetar el máximo total de DVD con sus pistas de audio.",
                    episode.number, episode_video_kbps
                ),
            ));
        }
        let video_bytes = bytes_for(episode.duration_ms, episode_video_kbps);
        let audio_bytes = bytes_for(episode.duration_ms, episode.audio_kbps);
        let subtitle_bytes = bytes_for(episode.duration_ms, episode.subtitle_kbps);
        let es_bytes = video_bytes
            .saturating_add(audio_bytes)
            .saturating_add(subtitle_bytes);
        let vob_bytes = es_bytes.saturating_mul(1_000_000 + mux_ppm) / 1_000_000;
        estimated_total = estimated_total.saturating_add(vob_bytes);
        per_episode.push(EpisodeBitrate {
            episode: episode.id,
            duration_ms: episode.duration_ms,
            video_kbps: episode_video_kbps,
            audio_kbps: episode.audio_kbps,
            priority: episode.priority,
            estimated_bytes: vob_bytes,
            stream_copy: copied.is_some(),
            // Notes only where «Copiar» was asked: elsewhere DVD encodes.
            stream_copy_note: (decision.code != "COPY_NOT_ASKED").then(|| decision.note.clone()),
            stream_copy_code: (decision.code != "COPY_NOT_ASKED")
                .then(|| decision.code.to_string()),
            max_video_kbps: max_for_audio.min(policy.max_video_kbps.max(1)).max(1),
        });
    }

    // Of the whole disc, so «99 %» is 99 % of the disc (it was of the disc
    // minus the reserve, F-550).
    let fill_ppm = (estimated_total as u128 * 1_000_000)
        .checked_div(disc_bytes as u128)
        .unwrap_or(0) as u32;

    let under_min = video_kbps < min_video_kbps;
    let overflow = estimated_total > vob_budget;
    let feasible = !under_min && !overflow;
    let underfill = feasible && fill_ppm < 950_000;
    if underfill {
        warnings.push(Diagnostic::warning(
            "W_UNDERFILL",
            format!(
                "El plan solo llena el {} % del disco; el contenido es demasiado corto para llenarlo sin superar el bitrate máximo.",
                fill_percent(fill_ppm)
            ),
        ));
    }
    if bitrate_capped && !underfill {
        warnings.push(Diagnostic::warning(
            "W_BITRATE_CAPPED",
            format!(
                "El bitrate calculado {} kbps supera el máximo {} kbps; el disco quedará por debajo del objetivo de llenado.",
                raw_video_kbps, max_video_kbps
            ),
        ));
    }
    if !feasible {
        warnings.push(Diagnostic::error(
            "E_PLAN_INFEASIBLE",
            "El plan no es viable con el perfil y presupuesto actuales.",
        ));
    }

    let fallback = if !feasible {
        if requested_profile == DvdProfile::D1 && raw_video_kbps < D1_MIN_KBPS as u64 {
            Some(PlanFallback::SwitchToHalfD1 {
                estimated_kbps: u32::try_from(raw_video_kbps).unwrap_or(u32::MAX),
            })
        } else if overflow {
            let divisor = vob_budget.max(1);
            let suggested_discs = estimated_total.div_ceil(divisor).max(2);
            Some(PlanFallback::SplitAcrossDiscs {
                suggested_discs: u8::try_from(suggested_discs).unwrap_or(u8::MAX),
            })
        } else {
            Some(PlanFallback::SplitAcrossDiscs { suggested_discs: 2 })
        }
    } else {
        None
    };

    Ok(BitratePlan {
        mode: AuthoringMode::DvdVideo,
        avchd: None,
        capacity_bytes: disc_bytes,
        header_margin_bytes: policy.header_margin_bytes(capacity),
        target_bytes: vob_budget,
        intro_bytes,
        menus_bytes,
        episode_audio_bytes: audio_total,
        subtitle_bytes: subtitle_total,
        ifo_bytes,
        video_budget_bytes,
        total_duration_ms,
        video_kbps,
        profile,
        layer_break_sector: dvd9_layer_break_sector(capacity, estimated_total),
        layer_break_mode: layer_break_mode(capacity, project.disc.layer_break_mode),
        per_episode,
        fill_ppm,
        feasible,
        fallback,
        warnings,
    })
}

fn calculate_avchd_plan(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    config: &AvchdVideoConfig,
    media: Option<u64>,
) -> Result<BitratePlan, PlanError> {
    let capacity = project.disc.capacity;
    let config_errors: Vec<String> = config
        .validate_for_capacity(capacity)
        .into_iter()
        .filter(Diagnostic::is_error)
        .map(|diagnostic| diagnostic.to_string())
        .collect();
    if !config_errors.is_empty() {
        return Err(PlanError::InvalidProject(config_errors.join("; ")));
    }
    if project.episodes.is_empty() {
        return Err(PlanError::NoEpisodes);
    }

    let nominal = capacity.nominal_bytes();
    let capacity_base = planned_capacity_bytes(
        if capacity.is_blu_ray() {
            capacity.effective_bytes()
        } else {
            nominal
        },
        media,
    );
    // The disc's structure is counted; the fixed 3 % reserve of earlier
    // versions hid the error of the size model (F-530).
    let target_bytes = project
        .budget
        .fill_bytes(capacity_base)
        .saturating_sub(HD_STRUCTURE_BYTES);
    let header_margin = capacity_base.saturating_sub(target_bytes);
    // The GOP warnings live in the video config; the app shows the plan's.
    let mut warnings: Vec<Diagnostic> = config
        .validate_for_capacity(capacity)
        .into_iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic.code.as_str(),
                "W_GOP_3_EXPERIMENTAL" | "W_LONG_GOP_BLU_RAY"
            )
        })
        .collect();
    // The intro (1.3) is one more menu clip, as long as its video.
    let menus_bytes = estimate_hd_menus_bytes(project, config);
    let intro_bytes = estimate_hd_intro_bytes(project, probes, config, &mut warnings);
    let target_bytes = target_bytes.saturating_sub(menus_bytes.saturating_add(intro_bytes));

    let has_unsupported_avchd_subtitles = project.episodes.iter().any(|episode| {
        episode
            .subtitles
            .iter()
            .any(|subtitle| subtitle.bitmap && !project.is_pgs_track(episode, subtitle))
    });
    if has_unsupported_avchd_subtitles {
        warnings.push(Diagnostic::warning(
            "W_AVCHD_SUBTITLES_IGNORED",
            "Las pistas de subtítulos bitmap que no son PGS (VobSub/DVB) todavía no se multiplexan en AVCHD/Blu-ray; el texto se renderiza a PGS y las pistas PGS se copian directamente.",
        ));
    }

    let max_video_cap = if capacity.is_blu_ray() {
        kinodisc_avchd::BLURAY_MAX_VIDEO_KBPS
    } else {
        kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
    };
    let max_video_kbps = config
        .vbv_maxrate_kbps
        .min(project.budget.max_video_kbps)
        .clamp(1, max_video_cap);

    let mut episodes = Vec::with_capacity(project.episodes.len());
    let mut copy_decisions: HashMap<EpisodeId, CopyDecision> = HashMap::new();
    let mut fixed: HashMap<EpisodeId, u32> = HashMap::new();
    let mut audio_total = 0u64;
    let mut total_duration_ms = 0u64;
    for episode in &project.episodes {
        let asset = project
            .asset(episode.video)
            .ok_or(PlanError::MissingAsset {
                asset: episode.video,
            })?;
        let probe = probe_for(asset, probes);
        let decision = avchd_copy_decision(episode, probe, config, capacity, max_video_kbps);
        if !decision.copy && episode.video_mode == kinodisc_domain::VideoEncodeMode::Copy {
            warnings.push(Diagnostic::warning(
                "W_STREAM_COPY_FALLBACK",
                copy_fallback_message(episode.number, &decision.note),
            ));
        }
        copy_decisions.insert(episode.id, decision);
        if let Some(kbps) = fixed_video_kbps(episode, max_video_kbps, &mut warnings) {
            fixed.insert(episode.id, kbps);
        }
        let duration_ms = episode_duration_ms(episode, probe, project.disc.standard.frame_rate())
            .ok_or(PlanError::MissingEpisodeDuration {
            episode: episode.id,
        })?;
        if duration_ms == 0 {
            return Err(PlanError::MissingEpisodeDuration {
                episode: episode.id,
            });
        }
        let audio_kbps = if episode.audio.is_empty() {
            project.disc.audio.ac3_kbps as u32
        } else {
            episode
                .audio
                .iter()
                .map(|audio| audio.ac3_kbps as u32)
                .sum()
        };
        let audio_bytes = bytes_for(duration_ms, audio_kbps);
        audio_total = audio_total.saturating_add(audio_bytes);
        total_duration_ms = total_duration_ms.saturating_add(duration_ms);
        episodes.push(EpisodeInput {
            id: episode.id,
            number: episode.number,
            duration_ms,
            audio_kbps,
            subtitle_kbps: 0,
            priority: episode.encoding_priority,
        });
    }
    if total_duration_ms == 0 {
        return Err(PlanError::NoEpisodes);
    }

    // The M2TS costs a fixed amount per second and per frame on top of the
    // 5 % per byte (`ts_overhead_bytes_for`); at the low bitrates of many
    // hours on one disc that is 15-20 % of the streams, not 5 %.
    let fixed_ts_bytes: u64 = episodes
        .iter()
        .map(|episode| {
            let audio = bytes_for(episode.duration_ms, episode.audio_kbps);
            kinodisc_avchd::ts_overhead_bytes_for(0, audio, episode.duration_ms, config.frame_rate)
        })
        .sum();
    let es_budget = (target_bytes.saturating_sub(fixed_ts_bytes) as u128 * 1_000_000
        / (1_000_000 + kinodisc_avchd::AVCHD_TS_OVERHEAD_PPM as u128)) as u64;
    let ts_overhead_bytes = target_bytes.saturating_sub(es_budget);
    let video_budget_bytes = es_budget.saturating_sub(audio_total);
    if video_budget_bytes == 0 {
        return Err(PlanError::NoVideoBudget);
    }
    // Copied streams have a fixed size; the rest of the budget is shared by
    // the episodes that are re-encoded.
    // ...and so do episodes with a fixed rate (encode_override).
    let copied = |episode: &EpisodeInput| {
        copy_decisions
            .get(&episode.id)
            .filter(|decision| decision.copy)
            .and_then(|decision| decision.video_kbps)
            .or_else(|| fixed.get(&episode.id).copied())
    };
    let copied_bytes: u64 = episodes
        .iter()
        .filter_map(|episode| copied(episode).map(|kbps| bytes_for(episode.duration_ms, kbps)))
        .sum();
    let encoded_duration_ms: u64 = episodes
        .iter()
        .filter(|episode| copied(episode).is_none())
        .map(|episode| episode.duration_ms)
        .sum();
    let encode_budget_bytes = video_budget_bytes.saturating_sub(copied_bytes);
    let raw_video_kbps = if encoded_duration_ms == 0 {
        max_video_kbps as u64
    } else {
        (encode_budget_bytes as u128 * 8 / encoded_duration_ms as u128) as u64
    };
    let video_kbps = raw_video_kbps.min(max_video_kbps as u64).max(1) as u32;
    // The rate each encoded episode really gets: its fixed rate, or the
    // shared one. The suggestions below look at these (F-1060: with every
    // episode fixed, the shared figure was the disc's maximum and a disc
    // of 1000 kb/s episodes was never offered 720p or a longer GOP).
    let encoded_rates: Vec<(u64, u64)> = episodes
        .iter()
        .filter(|episode| {
            !copy_decisions
                .get(&episode.id)
                .is_some_and(|decision| decision.copy)
        })
        .map(|episode| {
            let kbps = fixed.get(&episode.id).copied().unwrap_or(video_kbps);
            (episode.duration_ms, u64::from(kbps))
        })
        .collect();
    let encoded_ms: u64 = encoded_rates.iter().map(|(ms, _)| ms).sum();
    let encoded_average_kbps = if encoded_ms == 0 {
        u64::from(video_kbps)
    } else {
        (encoded_rates
            .iter()
            .map(|(ms, kbps)| u128::from(*ms) * u128::from(*kbps))
            .sum::<u128>()
            / u128::from(encoded_ms)) as u64
    };
    let any_limited = encoded_rates
        .iter()
        .any(|(_, kbps)| *kbps < max_video_kbps as u64);
    // Reported after the fill check, like DVD: on short content
    // W_AVCHD_UNDERFILL explains it and the raw figure only alarms.
    let capped_warning = (raw_video_kbps > max_video_kbps as u64).then(|| {
        Diagnostic::warning(
            "W_AVCHD_BITRATE_CAPPED",
            format!(
                "El bitrate calculado {} kbps supera el máximo de {} kbps para {}; el disco quedará por debajo del objetivo de llenado.",
                raw_video_kbps,
                max_video_kbps,
                capacity.label()
            ),
        )
    });
    // Blu-ray has no SD resolution to switch to.
    if total_duration_ms > 5 * 3_600_000
        && !capacity.is_blu_ray()
        && !matches!(
            config.resolution,
            kinodisc_domain::AvchdResolution::Sd480i | kinodisc_domain::AvchdResolution::Sd576i
        )
    {
        warnings.push(Diagnostic::warning(
            "W_AVCHD_SD_RECOMMENDED",
            "Más de 5 horas de contenido: considera resolución SD para conservar calidad y capacidad.",
        ));
    }

    // The disc limits the rate (it is not at its maximum) and every second
    // has a key frame: a 2 s GOP gives the same quality with fewer bits
    // (m-133, 60 s clips: about 5 % on film, 15 % on animation). A
    // suggestion with a button, never a change by itself (1.3.9 item C).
    if config.gop_seconds <= 1 && encoded_ms > 0 && any_limited {
        warnings.push(Diagnostic::info(
            "I_SUGGEST_GOP_2",
            "Con una imagen completa cada 2 o 3 s en lugar de cada 1 s, la misma calidad necesita menos bits: en las pruebas, alrededor de 5 % y 7 % menos en película, 15 % y 20 % en animación (clips de 60 s). Las dos salen de la norma Blu-ray (1 s); 3 s es experimental.",
        ));
    }

    // 1080 lines at a very low rate: 720p looked better (QA m-139c, x264,
    // matched rates: anime crossed at about 1350 kb/s, CG at about 2000).
    // A suggestion with a button; the resolution is the user's choice.
    if matches!(
        config.resolution,
        kinodisc_domain::AvchdResolution::R1080p | kinodisc_domain::AvchdResolution::R1080i
    ) && encoded_ms > 0
        && encoded_average_kbps < u64::from(SUGGEST_720P_BELOW_KBPS)
    {
        warnings.push(Diagnostic::info(
            "I_SUGGEST_720P",
            "Con tan poca tasa de vídeo, 720p se ve mejor que 1080p: en las pruebas (dos clips de 60 s, x264), a 1000 kbps 720p sacó 0,8 y 2,8 puntos VMAF más; a 2000 kbps ya no. Cambiar la resolución es opcional.",
        ));
    }

    let (width, height) = config.resolution.dimensions();
    let encoded: Vec<EpisodeInput> = episodes
        .iter()
        .filter(|episode| copied(episode).is_none())
        .cloned()
        .collect();
    let mut encoded_kbps = priority_video_kbps(&encoded, video_kbps, max_video_kbps).into_iter();
    let allocated: Vec<u32> = episodes
        .iter()
        .map(|episode| copied(episode).unwrap_or_else(|| encoded_kbps.next().unwrap_or(video_kbps)))
        .collect();
    let mut per_episode = Vec::with_capacity(episodes.len());
    let mut estimated_total = 0u64;
    for (episode, episode_video_kbps) in episodes.iter().zip(allocated) {
        let decision = copy_decisions.get(&episode.id);
        let video_bytes = bytes_for(episode.duration_ms, episode_video_kbps);
        let audio_bytes = bytes_for(episode.duration_ms, episode.audio_kbps);
        let es_bytes = video_bytes.saturating_add(audio_bytes);
        let ts_bytes = kinodisc_avchd::ts_overhead_bytes_for(
            video_bytes,
            audio_bytes,
            episode.duration_ms,
            config.frame_rate,
        );
        let estimated_bytes = es_bytes.saturating_add(ts_bytes);
        estimated_total = estimated_total.saturating_add(estimated_bytes);
        per_episode.push(EpisodeBitrate {
            episode: episode.id,
            duration_ms: episode.duration_ms,
            video_kbps: episode_video_kbps,
            audio_kbps: episode.audio_kbps,
            priority: episode.priority,
            estimated_bytes,
            stream_copy: decision.is_some_and(|decision| decision.copy),
            stream_copy_note: decision.map(|decision| decision.note.clone()),
            stream_copy_code: decision.map(|decision| decision.code.to_string()),
            max_video_kbps,
        });
    }

    // The whole disc counts, not only the episodes: menus, intro and the
    // BDMV/UDF structure (F-1121: a tiny Blu-ray came out at 5.4 MB with
    // «hasta 3,9 MB» planned).
    let disc_total = estimated_total
        .saturating_add(menus_bytes)
        .saturating_add(intro_bytes)
        .saturating_add(HD_STRUCTURE_BYTES);
    let fill_ppm = (disc_total as u128 * 1_000_000)
        .checked_div(capacity_base as u128)
        .unwrap_or(0) as u32;
    if let Some(warning) = capped_warning.filter(|_| fill_ppm >= 950_000) {
        warnings.push(warning);
    }
    if fill_ppm < 950_000 {
        warnings.push(Diagnostic::warning(
            "W_AVCHD_UNDERFILL",
            format!(
                "El plan llena el {} % de {}; el contenido es demasiado corto para aprovecharlo.",
                fill_percent(fill_ppm),
                capacity.label()
            ),
        ));
    }
    // The project's minimum video rate: said, not enforced (a long HD disc
    // below it is still a choice the owner makes; the DVD planner refuses).
    if video_kbps < project.budget.min_video_kbps {
        warnings.push(Diagnostic::warning(
            "W_AVCHD_BELOW_MIN_RATE",
            format!(
                "La tasa de vídeo del plan ({video_kbps} kbps) queda por debajo del mínimo del proyecto ({} kbps): la imagen va a perder calidad. Reparte en más discos o usa uno más grande.",
                project.budget.min_video_kbps
            ),
        ));
    }
    let overflow = estimated_total > target_bytes;
    let feasible = !overflow;
    if !feasible {
        warnings.push(Diagnostic::error(
            "E_AVCHD_PLAN_INFEASIBLE",
            "El plan del disco HD supera el presupuesto del disco.",
        ));
    }
    let fallback = overflow.then(|| PlanFallback::SplitAcrossDiscs {
        suggested_discs: u8::try_from(estimated_total.div_ceil(target_bytes.max(1)))
            .unwrap_or(u8::MAX)
            .max(2),
    });

    Ok(BitratePlan {
        mode: AuthoringMode::Avchd,
        avchd: Some(AvchdPlanDetails {
            resolution: config.resolution,
            width,
            height,
            frame_rate: config.frame_rate,
            interlaced: config.resolution.interlaced(),
            level: config.level,
            ts_overhead_bytes,
        }),
        // The disc in the burner when it was read (owner, 2026-12-03: the
        // disc was full and the app said 98.5 % of a standard DVD-5).
        capacity_bytes: planned_capacity_bytes(nominal, media),
        header_margin_bytes: header_margin,
        target_bytes,
        intro_bytes,
        menus_bytes,
        episode_audio_bytes: audio_total,
        subtitle_bytes: 0,
        ifo_bytes: 0,
        video_budget_bytes,
        total_duration_ms,
        video_kbps,
        profile: DvdProfile::D1,
        layer_break_sector: dvd9_layer_break_sector(
            capacity,
            estimated_total
                .saturating_add(menus_bytes)
                .saturating_add(intro_bytes),
        ),
        layer_break_mode: layer_break_mode(capacity, project.disc.layer_break_mode),
        per_episode,
        fill_ppm,
        feasible,
        fallback,
        warnings,
    })
}

fn probe_for<'a>(
    asset: &'a MediaAsset,
    probes: &'a HashMap<AssetId, MediaProbe>,
) -> &'a MediaProbe {
    probes.get(&asset.id).unwrap_or(&asset.probe)
}

fn episode_duration_ms(
    episode: &Episode,
    probe: &MediaProbe,
    fallback_fps: FrameRate,
) -> Option<u64> {
    if episode.trim_end_ms.is_some() {
        let duration = episode.effective_duration_ms();
        if duration > 0 {
            return Some(duration);
        }
    }
    if let Some(start) = episode.trim_start_ms {
        let end = episode.trim_end_ms.or(probe.duration_ms)?;
        let duration = end.saturating_sub(start);
        return (duration > 0).then_some(duration);
    }
    duration_from_probe(probe, episode.trim, fallback_fps)
}

fn duration_from_probe(
    probe: &MediaProbe,
    trim: Option<kinodisc_domain::FrameRange>,
    fallback_fps: FrameRate,
) -> Option<u64> {
    if let Some(trim) = trim {
        let fps = probe
            .video
            .as_ref()
            .map(|video| video.frame_rate)
            .unwrap_or(fallback_fps);
        if !fps.is_valid() || trim.duration() == 0 {
            return None;
        }
        let duration_ms = (trim.duration() as f64 * 1000.0 / fps.as_f64()).round() as u64;
        return (duration_ms > 0).then_some(duration_ms);
    }
    probe.duration_ms.filter(|duration| *duration > 0)
}

fn episode_audio_kbps(episode: &Episode, project: &Project) -> u32 {
    let total: u32 = episode
        .audio
        .iter()
        .map(|audio| audio.ac3_kbps as u32)
        .sum();
    if total == 0 {
        project.disc.audio.ac3_kbps as u32
    } else {
        total
    }
}

/// Bytes of the HD menu clips (see `HD_MENU_STILL_KBPS`).
pub fn estimate_hd_menus_bytes(project: &Project, config: &AvchdVideoConfig) -> u64 {
    let (width, height) = config.resolution.dimensions();
    let area = f64::from(width * height) / (1920.0 * 1080.0);
    project
        .menus
        .iter()
        .map(|menu| {
            let video_kbps = if matches!(
                menu.background,
                kinodisc_domain::MenuBackground::VideoLoop { .. }
            ) {
                HD_MENU_VIDEO_KBPS
            } else if menu
                .buttons
                .iter()
                .any(|button| button.motion_preview.is_some())
            {
                HD_MENU_MOTION_BUTTONS_KBPS
            } else {
                HD_MENU_STILL_KBPS
            };
            let seconds = if menu.id == project.root_menu {
                (menu.timing.duration_ms / 1000).clamp(HD_MENU_SECONDS, 600)
            } else {
                HD_MENU_SECONDS
            };
            let kbps = f64::from(video_kbps) * area + f64::from(HD_MENU_AUDIO_KBPS);
            // TS packing, and the menu's graphics stream.
            (kbps * 1000.0 / 8.0 * seconds as f64 * 1.08) as u64 + 500_000
        })
        .sum()
}

fn estimate_menus_bytes(project: &Project) -> u64 {
    project
        .menus
        .iter()
        .map(|menu| {
            let audio_kbps = if menu.audio.is_some() {
                project.disc.audio.ac3_kbps as u32
            } else {
                0
            };
            bytes_for(menu.timing.duration_ms, MENU_VIDEO_KBPS + audio_kbps)
                .saturating_add(MENU_OVERHEAD_BYTES)
        })
        .sum()
}

fn estimate_intro_bytes(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    warnings: &mut Vec<Diagnostic>,
) -> u64 {
    let Some(first_play) = &project.first_play else {
        return 0;
    };
    let Some(asset) = project.asset(first_play.asset) else {
        warnings.push(Diagnostic::warning(
            "W_INTRO_ASSET_MISSING",
            "El First Play referencia un asset inexistente; no se reserva espacio para la intro.",
        ));
        return 0;
    };
    let probe = probe_for(asset, probes);
    let Some(duration_ms) =
        duration_from_probe(probe, first_play.trim, project.disc.standard.frame_rate())
    else {
        warnings.push(Diagnostic::warning(
            "W_INTRO_DURATION",
            "No se pudo determinar la duración de la intro; no se reserva espacio.",
        ));
        return 0;
    };
    let audio_kbps = first_play
        .audio
        .as_ref()
        .map(|audio| audio.ac3_kbps as u32)
        .unwrap_or(project.disc.audio.ac3_kbps as u32);
    bytes_for(duration_ms, INTRO_VIDEO_KBPS + audio_kbps).saturating_add(INTRO_OVERHEAD_BYTES)
}

/// The HD intro: a menu clip (x264 CRF 23, capped at the disc maximum) plus
/// stereo AC-3 at 192 kbps. The video rate is a generous average for live
/// footage at each resolution.
fn estimate_hd_intro_bytes(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    config: &AvchdVideoConfig,
    warnings: &mut Vec<Diagnostic>,
) -> u64 {
    let Some(first_play) = &project.first_play else {
        return 0;
    };
    let Some(asset) = project.asset(first_play.asset) else {
        warnings.push(Diagnostic::warning(
            "W_INTRO_ASSET_MISSING",
            "El First Play referencia un asset inexistente; no se reserva espacio para la intro.",
        ));
        return 0;
    };
    let probe = probe_for(asset, probes);
    let fps = probe
        .video
        .as_ref()
        .map(|video| video.frame_rate)
        .filter(|rate| rate.is_valid())
        .unwrap_or(config.frame_rate);
    let Some(duration_ms) = duration_from_probe(probe, first_play.trim, fps) else {
        warnings.push(Diagnostic::warning(
            "W_INTRO_DURATION",
            "No se pudo determinar la duración de la intro; no se reserva espacio.",
        ));
        return 0;
    };
    let video_kbps: u32 = match config.resolution {
        AvchdResolution::Sd480i | AvchdResolution::Sd576i => 3_000,
        AvchdResolution::R720p => 6_000,
        _ => 10_000,
    };
    bytes_for(duration_ms, video_kbps + 192).saturating_add(INTRO_OVERHEAD_BYTES)
}

fn bytes_for(duration_ms: u64, kbps: u32) -> u64 {
    (duration_ms as u128 * kbps as u128 / 8) as u64
}

/// Reparte el presupuesto de vídeo manteniendo el promedio global. Una
/// prioridad alta recibe más bits y una baja menos, sin cambiar el total.
/// The fixed video rate set on an episode (`encode_override.video_kbps`),
/// limited to `cap`, the most this disc allows for it; a warning says when
/// it was lowered. `None`: the episode takes its share of the budget.
fn fixed_video_kbps(
    episode: &kinodisc_domain::Episode,
    cap: u32,
    warnings: &mut Vec<Diagnostic>,
) -> Option<u32> {
    let wanted = episode
        .encode_override
        .as_ref()
        .and_then(|fixed| fixed.video_kbps)
        .filter(|kbps| *kbps > 0)?;
    let cap = cap.max(1);
    if wanted > cap {
        warnings.push(Diagnostic::warning(
            "W_ENCODE_OVERRIDE_CAPPED",
            format!(
                "El episodio {} pide {} kbps de vídeo fijos; se limita a {} kbps, el máximo de este disco.",
                episode.number,
                grouped(wanted),
                grouped(cap)
            ),
        ));
    }
    Some(wanted.min(cap))
}

/// A fill for the underfill warnings: one decimal, two under 1 % so a
/// short disc does not read «0,0 %» (F-1112).
fn fill_percent(fill_ppm: u32) -> String {
    let percent = f64::from(fill_ppm) / 10_000.0;
    kinodisc_domain::decimal(percent, if percent < 1.0 { 2 } else { 1 })
}

/// `40000` as `40.000`: the thousands grouping of the app's Spanish
/// numbers, so the warning matches the rates on screen (F-995). Spanish
/// groups from five digits on, so `9788` stays as it is (F-1096).
pub fn grouped(value: u32) -> String {
    let digits = value.to_string();
    if digits.len() < 5 {
        return digits;
    }
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

fn priority_video_kbps(episodes: &[EpisodeInput], average_kbps: u32, max_kbps: u32) -> Vec<u32> {
    let total_duration: u64 = episodes.iter().map(|episode| episode.duration_ms).sum();
    let weighted_duration: f64 = episodes
        .iter()
        .map(|episode| episode.duration_ms as f64 * episode.priority.weight())
        .sum();
    if total_duration == 0 || weighted_duration <= f64::EPSILON {
        return vec![average_kbps; episodes.len()];
    }
    episodes
        .iter()
        .map(|episode| {
            let share = episode.duration_ms as f64 * episode.priority.weight() / weighted_duration;
            let kbps =
                average_kbps as f64 * share * total_duration as f64 / episode.duration_ms as f64;
            (kbps.round() as u32).clamp(1, max_kbps)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Windows sometimes holds a fixture for a moment (antivirus, indexer)
    /// and the read fails with PermissionDenied: a flaky gate in 1.3 QA.
    fn load_project(
        path: PathBuf,
    ) -> Result<kinodisc_domain::Project, kinodisc_project::ProjectError> {
        let mut tries = 0;
        loop {
            match kinodisc_project::load_project(&path) {
                Err(kinodisc_project::ProjectError::Io(error))
                    if error.kind() == std::io::ErrorKind::PermissionDenied && tries < 10 =>
                {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                result => return result,
            }
        }
    }

    fn fixture() -> Project {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        load_project(path).expect("fixture must load")
    }

    fn set_duration(project: &mut Project, duration_ms: u64) {
        project.assets[0].probe.duration_ms = Some(duration_ms);
    }

    #[test]
    fn the_blank_in_the_burner_is_used_when_it_is_of_the_project_size() {
        let dvd5 = DiscCapacity::Dvd5.nominal_bytes();
        // A DVD-R blank (2,298,496 sectors) is a little larger: used.
        assert_eq!(
            planned_capacity_bytes(dvd5, Some(4_707_319_808)),
            4_707_319_808
        );
        // A DVD+R DL in a DVD-5 project, or a disc with 1 GB left: not used.
        assert_eq!(planned_capacity_bytes(dvd5, Some(8_547_991_552)), dvd5);
        assert_eq!(planned_capacity_bytes(dvd5, Some(1_000_000_000)), dvd5);
        assert_eq!(planned_capacity_bytes(dvd5, None), dvd5);
        let mut project = fixture();
        set_duration(&mut project, 7_200_000);
        let standard = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        let dvd_r =
            calculate_bitrate_plan_for_media(&project, &HashMap::new(), Some(4_707_319_808))
                .expect("plan");
        assert_eq!(dvd_r.capacity_bytes, 4_707_319_808);
        assert!(dvd_r.target_bytes > standard.target_bytes);
    }

    /// Two episodes on the same 2 h asset; the first one with a fixed rate.
    fn two_episodes_first_fixed(mut project: Project, fixed_kbps: Option<u32>) -> Project {
        if project.episodes.len() < 2 {
            let mut second = project.episodes[0].clone();
            second.id = kinodisc_domain::EpisodeId::new();
            second.number = 2;
            project.episodes.push(second);
        }
        project.episodes[0].encode_override =
            fixed_kbps.map(|kbps| kinodisc_domain::EncodeOverride {
                video_kbps: Some(kbps),
                maxrate_kbps: None,
            });
        project
    }

    #[test]
    fn a_fixed_episode_rate_leaves_the_shared_budget_on_dvd() {
        let mut base = fixture();
        set_duration(&mut base, 7_200_000);
        let shared = calculate_bitrate_plan(
            &two_episodes_first_fixed(base.clone(), None),
            &HashMap::new(),
        )
        .expect("plan");
        let fixed = calculate_bitrate_plan(
            &two_episodes_first_fixed(base, Some(2_000)),
            &HashMap::new(),
        )
        .expect("plan");
        assert_eq!(fixed.per_episode[0].video_kbps, 2_000);
        // The second episode gets what the first one gave up.
        assert!(
            fixed.per_episode[1].video_kbps > shared.per_episode[1].video_kbps,
            "{} vs {}",
            fixed.per_episode[1].video_kbps,
            shared.per_episode[1].video_kbps
        );
        assert!(!fixed
            .warnings
            .iter()
            .any(|w| w.code == "W_ENCODE_OVERRIDE_CAPPED"));
    }

    #[test]
    fn a_fixed_rate_above_the_disc_cap_is_lowered_and_said() {
        let mut base = fixture();
        set_duration(&mut base, 7_200_000);
        let plan = calculate_bitrate_plan(
            &two_episodes_first_fixed(base, Some(50_000)),
            &HashMap::new(),
        )
        .expect("plan");
        assert!(plan.per_episode[0].video_kbps <= 9_800);
        assert!(plan
            .warnings
            .iter()
            .any(|w| w.code == "W_ENCODE_OVERRIDE_CAPPED"));
    }

    #[test]
    fn a_fixed_episode_rate_leaves_the_shared_budget_on_avchd() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let base = load_project(path).expect("avchd fixture must load");
        let shared = calculate_bitrate_plan(
            &two_episodes_first_fixed(base.clone(), None),
            &HashMap::new(),
        )
        .expect("plan");
        let fixed_kbps = shared.per_episode[0].video_kbps / 2;
        let fixed = calculate_bitrate_plan(
            &two_episodes_first_fixed(base, Some(fixed_kbps)),
            &HashMap::new(),
        )
        .expect("plan");
        assert_eq!(fixed.per_episode[0].video_kbps, fixed_kbps);
        assert!(fixed.per_episode[1].video_kbps >= shared.per_episode[1].video_kbps);
    }

    #[test]
    fn a_very_low_rate_on_1080_lines_suggests_720p() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.resolution = kinodisc_domain::AvchdResolution::R1080p;
        let suggests = |project: &Project| {
            let plan = calculate_bitrate_plan(project, &HashMap::new()).expect("plan");
            (
                plan.video_kbps,
                plan.warnings
                    .iter()
                    .any(|warning| warning.code == "I_SUGGEST_720P"),
            )
        };
        // Twelve hours on a DVD-5: well under 1300 kb/s.
        set_duration(&mut project, 12 * 3_600_000);
        let (kbps, yes) = suggests(&project);
        assert!(kbps < SUGGEST_720P_BELOW_KBPS && yes, "{kbps}");
        // Two hours: plenty of rate, no suggestion.
        set_duration(&mut project, 2 * 3_600_000);
        let (kbps, yes) = suggests(&project);
        assert!(kbps >= SUGGEST_720P_BELOW_KBPS && !yes, "{kbps}");
        // Already 720p: nothing to suggest.
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.resolution = kinodisc_domain::AvchdResolution::R720p;
        set_duration(&mut project, 12 * 3_600_000);
        assert!(!suggests(&project).1);
    }

    #[test]
    fn fixed_low_rates_on_1080_lines_get_the_suggestions() {
        // F-1060: every episode fixed at 1000 kb/s on a short 1080p disc.
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.resolution = kinodisc_domain::AvchdResolution::R1080p;
        config.gop_seconds = 1;
        for episode in &mut project.episodes {
            episode.encode_override = Some(kinodisc_domain::EncodeOverride {
                video_kbps: Some(1_000),
                maxrate_kbps: None,
            });
        }
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        let has = |code: &str| plan.warnings.iter().any(|warning| warning.code == code);
        assert!(has("I_SUGGEST_720P"), "{:?}", plan.warnings);
        assert!(has("I_SUGGEST_GOP_2"), "{:?}", plan.warnings);
        // At the disc's maximum there is nothing to gain: no GOP suggestion.
        for episode in &mut project.episodes {
            episode.encode_override = Some(kinodisc_domain::EncodeOverride {
                video_kbps: Some(40_000),
                maxrate_kbps: None,
            });
        }
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(!plan
            .warnings
            .iter()
            .any(|warning| warning.code == "I_SUGGEST_GOP_2"));
    }

    #[test]
    fn a_full_hd_disc_with_a_one_second_gop_suggests_two() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        let suggests = |project: &Project| {
            calculate_bitrate_plan(project, &HashMap::new())
                .expect("plan")
                .warnings
                .iter()
                .any(|warning| warning.code == "I_SUGGEST_GOP_2")
        };
        // Four hours on a DVD-5: the disc limits the rate.
        set_duration(&mut project, 4 * 3_600_000);
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.gop_seconds = 1;
        assert!(suggests(&project));
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.gop_seconds = 2;
        assert!(!suggests(&project));
        // A short disc already gets the maximum rate: nothing to suggest.
        let kinodisc_domain::VideoConfig::Avchd(config) = &mut project.disc.video else {
            panic!("HD fixture");
        };
        config.gop_seconds = 1;
        set_duration(&mut project, 60_000);
        assert!(!suggests(&project));
    }

    #[test]
    fn two_hour_dvd5_plan_is_viable() {
        let mut project = fixture();
        set_duration(&mut project, 7_200_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(plan.feasible);
        assert_eq!(plan.profile, DvdProfile::D1);
        assert!(plan.video_kbps > 4_000 && plan.video_kbps < 5_000);
        // 99.9 % of the whole disc is the aim; menus and audio come out of it.
        assert!(
            plan.fill_ppm >= 990_000 && plan.fill_ppm <= 999_000,
            "{}",
            plan.fill_ppm
        );
        assert!(!plan.warnings.iter().any(|warning| warning.is_error()));
    }

    #[test]
    fn half_d1_follows_the_bitrate_not_the_duration() {
        // Four hours on a DVD-5 still leave about 2.3 Mb/s: full D1 measured
        // better there, so the old duration rule (2.5 h) no longer applies.
        let mut project = fixture();
        set_duration(&mut project, 14_400_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(plan.feasible, "{:?}", plan.warnings);
        assert_eq!(plan.profile, DvdProfile::D1);
        assert!(plan.video_kbps >= 1_800);
        assert!(!plan
            .warnings
            .iter()
            .any(|warning| warning.code == "W_HALF_D1_AUTO"));
        // Six hours leave about 1.5 Mb/s: until 1.3.5 that was Half-D1;
        // full D1 measured 2 to 5 points better there (QA `cmp-152`).
        set_duration(&mut project, 21_600_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(plan.feasible, "{:?}", plan.warnings);
        assert_eq!(plan.profile, DvdProfile::D1);
        assert!(plan.video_kbps > AUTO_D1_MIN_KBPS && plan.video_kbps < 1_800);
        assert!(!plan
            .warnings
            .iter()
            .any(|warning| warning.code == "W_HALF_D1_AUTO"));
        // Ten hours fall below the switch point: Half-D1, and under the
        // rate it is accepted at, so the plan is refused as before.
        set_duration(&mut project, 36_000_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert_eq!(plan.profile, DvdProfile::HalfD1);
        assert!(plan.video_kbps < AUTO_HALF_D1_BELOW_KBPS);
        assert!(!plan.feasible);
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "W_HALF_D1_AUTO"));
    }

    #[test]
    fn short_content_caps_bitrate_and_warns_underfill() {
        let mut project = fixture();
        set_duration(&mut project, 120_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(plan.feasible);
        assert_eq!(plan.video_kbps, 9_800);
        // W_UNDERFILL explains short content on its own; the raw capped
        // bitrate is not repeated, and the mux cap is only a note.
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.code == "W_UNDERFILL"));
        assert!(!plan
            .warnings
            .iter()
            .any(|warning| warning.code == "W_BITRATE_CAPPED"));
        assert!(plan
            .warnings
            .iter()
            .filter(|warning| warning.code.contains("BITRATE_CAP"))
            .all(|warning| warning.severity == kinodisc_domain::Severity::Info));
    }

    #[test]
    fn forced_d1_below_minimum_suggests_half_d1() {
        let mut project = fixture();
        set_duration(&mut project, 14_400_000);
        if let VideoConfig::Dvd(config) = &mut project.disc.video {
            config.profile = DvdProfile::D1;
        }
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(!plan.feasible);
        assert!(matches!(
            plan.fallback,
            Some(PlanFallback::SwitchToHalfD1 { .. })
        ));
    }

    #[test]
    fn avchd_fixture_produces_an_avchd_plan() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let project = load_project(path).expect("avchd fixture must load");
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("avchd plan");
        assert_eq!(plan.mode, AuthoringMode::Avchd);
        assert!(plan.feasible);
        assert!(plan.video_kbps <= kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS);
        let avchd = plan.avchd.expect("avchd details");
        assert_eq!(avchd.resolution, kinodisc_domain::AvchdResolution::R720p);
        assert_eq!(avchd.width, 1280);
        assert_eq!(avchd.height, 720);
        assert_eq!(avchd.frame_rate, FrameRate::FPS_23_976);
        assert!(!avchd.interlaced);
    }

    #[test]
    fn avchd_plan_reports_the_blank_it_fills() {
        // A blank a little smaller than a DVD-5: the plan fills it, and the
        // disc use is counted against it, not against 4.7 GB.
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let project = load_project(path).expect("avchd fixture must load");
        let blank = 4_630_000_000;
        let plan = calculate_bitrate_plan_for_media(&project, &HashMap::new(), Some(blank))
            .expect("avchd plan");
        assert_eq!(plan.capacity_bytes, blank);
        let standard = calculate_bitrate_plan(&project, &HashMap::new()).expect("avchd plan");
        assert_eq!(standard.capacity_bytes, DiscCapacity::Dvd5.nominal_bytes());
    }

    #[test]
    fn blu_ray_plan_unlocks_38_mbps() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        project.disc.capacity = DiscCapacity::Bd25;
        project.disc.video = VideoConfig::Avchd(AvchdVideoConfig {
            vbv_maxrate_kbps: 38_000,
            vbv_bufsize_kbps: 35_000,
            ..match &project.disc.video {
                VideoConfig::Avchd(config) => config.clone(),
                VideoConfig::Dvd(_) => unreachable!(),
            }
        });
        project.budget.max_video_kbps = 38_000;
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("bd plan");
        assert_eq!(plan.capacity_bytes, DiscCapacity::Bd25.nominal_bytes());
        assert!(plan.video_kbps <= 38_000);
        let avchd = plan.avchd.expect("avchd details");
        assert_eq!(avchd.height, 720);
        assert!(
            plan.feasible
                || plan
                    .warnings
                    .iter()
                    .any(|warning| warning.code == "W_AVCHD_UNDERFILL")
        );
    }

    #[test]
    fn avchd_two_hour_budget_fills_the_dvd5() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        for asset in &mut project.assets {
            asset.probe.duration_ms = Some(3_600_000);
        }
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("avchd plan");
        assert!(plan.feasible);
        assert_eq!(plan.mode, AuthoringMode::Avchd);
        assert!(plan.video_kbps > 4_000 && plan.video_kbps < 5_500);
        assert!(plan.fill_ppm > 950_000);
    }

    #[test]
    fn a_tiny_hd_disc_counts_its_structure_and_menus() {
        // F-1121: a few seconds of video on a BD-25 came out bigger than the
        // planned «up to» size, which counted only the episodes.
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/avchd-dvd5.json");
        let mut project = load_project(path).expect("avchd fixture must load");
        for asset in &mut project.assets {
            asset.probe.duration_ms = Some(5_000);
        }
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("avchd plan");
        let planned = u128::from(plan.capacity_bytes) * u128::from(plan.fill_ppm) / 1_000_000;
        let episodes: u64 = plan
            .per_episode
            .iter()
            .map(|episode| episode.estimated_bytes)
            .sum();
        let floor = episodes + plan.menus_bytes + plan.intro_bytes + HD_STRUCTURE_BYTES;
        // ppm rounding loses under one millionth of the disc.
        assert!(planned + u128::from(plan.capacity_bytes / 1_000_000) >= u128::from(floor));
    }

    #[test]
    fn trim_ms_controls_the_planned_duration() {
        let mut project = fixture();
        if let Some(episode) = project.episodes.first_mut() {
            episode.trim_start_ms = Some(60_000);
            episode.trim_end_ms = Some(126_000);
        }
        project.assets[0].probe.duration_ms = Some(7_200_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert_eq!(plan.total_duration_ms, 66_000);
    }

    #[test]
    fn missing_duration_is_an_error() {
        let mut project = fixture();
        project.assets[0].probe.duration_ms = None;
        let error = calculate_bitrate_plan(&project, &HashMap::new()).expect_err("must fail");
        assert!(matches!(error, PlanError::MissingEpisodeDuration { .. }));
    }

    #[test]
    fn dvd9_layer_break_is_ecc_aligned() {
        assert_eq!(
            dvd9_layer_break_sector(DiscCapacity::Dvd5, 6_000_000_000),
            None
        );
        let sector =
            dvd9_layer_break_sector(DiscCapacity::Dvd9, 6_000_000_000).expect("dvd9 break");
        assert_eq!(sector % DVD_ECC_SECTORS, 0);
        assert!(sector * DVD_SECTOR_BYTES * 2 >= 6_000_000_000);
        assert_eq!(
            dvd9_layer_break_sector(DiscCapacity::Dvd9, 9_000_000_000),
            Some(DVD9_MAX_LAYER0_SECTORS)
        );
        assert_eq!(
            layer_break_mode(DiscCapacity::Dvd9, LayerBreakMode::Ptp),
            Some(LayerBreakMode::Ptp)
        );
    }

    #[test]
    fn priority_weights_redistribute_bitrate_without_changing_average() {
        let episodes = vec![
            EpisodeInput {
                id: EpisodeId::from_u128(1),
                number: 1,
                duration_ms: 60_000,
                audio_kbps: 192,
                subtitle_kbps: 0,
                priority: EncodingPriority::Low,
            },
            EpisodeInput {
                id: EpisodeId::from_u128(2),
                number: 2,
                duration_ms: 60_000,
                audio_kbps: 192,
                subtitle_kbps: 0,
                priority: EncodingPriority::High,
            },
        ];
        let allocated = priority_video_kbps(&episodes, 5_000, 9_800);
        assert!(allocated[1] > allocated[0]);
        let average = allocated.iter().sum::<u32>() / allocated.len() as u32;
        assert!((4_900..=5_100).contains(&average));

        let all_medium = vec![
            EpisodeInput {
                priority: EncodingPriority::Medium,
                ..episodes[0]
            },
            EpisodeInput {
                priority: EncodingPriority::Medium,
                ..episodes[1]
            },
        ];
        assert_eq!(
            priority_video_kbps(&all_medium, 5_000, 9_800),
            vec![5_000, 5_000]
        );
    }

    #[test]
    fn dvd9_plan_marks_the_layer_break() {
        let mut project = fixture();
        project.disc.capacity = DiscCapacity::Dvd9;
        project.disc.layer_break_mode = LayerBreakMode::Ptp;
        set_duration(&mut project, 7_200_000);
        let plan = calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        assert!(plan
            .layer_break_sector
            .unwrap()
            .is_multiple_of(DVD_ECC_SECTORS));
        assert_eq!(plan.layer_break_mode, Some(LayerBreakMode::Ptp));
        assert_eq!(plan.capacity_bytes, DiscCapacity::Dvd9.nominal_bytes());
    }

    #[test]
    fn duration_uses_rational_frame_rate_for_trim() {
        let probe = MediaProbe {
            format_name: "test".into(),
            duration_ms: Some(10_000),
            size_bytes: None,
            bitrate_bps: None,
            video: Some(kinodisc_domain::VideoStreamInfo {
                index: 0,
                codec: "h264".into(),
                width: 720,
                height: 480,
                frame_rate: FrameRate {
                    num: 30_000,
                    den: 1_001,
                },
                sample_aspect_ratio: None,
                display_aspect_ratio: None,
                pix_fmt: None,
                field_order: None,
                color_space: None,
                profile: None,
                level: None,
                bitrate_bps: None,
                mpeg2: None,
                bit_depth: None,
            }),
            audio: vec![],
            subtitle_streams: 0,
            subtitle_tracks: Vec::new(),
            chapters: Vec::new(),
        };
        let trim = kinodisc_domain::FrameRange {
            start: 0,
            end: 30_000,
        };
        assert_eq!(
            duration_from_probe(&probe, Some(trim), FrameRate::PAL),
            Some(1_001_000)
        );
    }
}

#[cfg(test)]
mod grouped_tests {
    #[test]
    fn thousands_are_grouped_like_the_app() {
        assert_eq!(super::grouped(300), "300");
        assert_eq!(super::grouped(9_788), "9788");
        assert_eq!(super::grouped(40_000), "40.000");
    }
}

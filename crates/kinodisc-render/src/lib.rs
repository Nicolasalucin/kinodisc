//! Reusable end-to-end DVD-Video render pipeline shared by the CLI and Tauri.

pub mod compose;
mod fill;
use fill::{FillController, FillEntry, FillState};
pub mod join;
pub mod picture;
pub mod sample;
mod shapes;
pub mod slideshow;
pub mod split;

/// Probes a file to add it to a project: FFprobe, and for MPEG-2 the
/// headers of its first minute (`kinodisc_dvd::measure_mpeg2`), so the plan
/// knows whether a DVD copy will be accepted (F-882).
pub async fn probe_for_project(
    path: impl AsRef<std::path::Path>,
) -> Result<kinodisc_domain::MediaProbe, kinodisc_media::MediaError> {
    let path = path.as_ref();
    let mut probe = kinodisc_media::probe(path).await?;
    complete_mpeg2_facts(&mut probe, path).await;
    Ok(probe)
}

/// Adds the MPEG-2 header facts to a probe that lacks them (a fresh FFprobe
/// result, or a file added before 1.3.8), so the plan, `plan --probe` and
/// the render take the same copy decision (F-900).
pub async fn complete_mpeg2_facts(probe: &mut kinodisc_domain::MediaProbe, path: &std::path::Path) {
    if let Some(video) = probe.video.as_mut() {
        if video.mpeg2.is_none() && video.codec.eq_ignore_ascii_case("mpeg2video") && path.is_file()
        {
            video.mpeg2 = kinodisc_dvd::measure_mpeg2(path).await;
        }
    }
}

/// `complete_mpeg2_facts` for every video asset of a project.
pub async fn complete_project_mpeg2_facts(
    project: &kinodisc_domain::Project,
    project_dir: &std::path::Path,
    probes: &mut std::collections::HashMap<kinodisc_domain::AssetId, kinodisc_domain::MediaProbe>,
) {
    for asset in &project.assets {
        if asset.kind != kinodisc_domain::MediaKind::Video {
            continue;
        }
        let (Some(path), Some(probe)) = (asset_path(project_dir, asset), probes.get_mut(&asset.id))
        else {
            continue;
        };
        complete_mpeg2_facts(probe, &path).await;
    }
}

use kinodisc_avchd::native::{
    finish_avchd_tree, NativeBdmvMuxer, NativeMenuRequest, NativeMovieRequest, NativeMovieSubtitle,
};
use kinodisc_avchd::{
    concat_mkv, AvchdAudioConfig, AvchdEncodeRequest, AvchdEncoder, AvchdOutputs,
    AvchdSubtitleConfig,
};
use kinodisc_domain::{
    normalize_rect, AspectRatio, AssetId, AssetSource, AuthoringMode, ButtonAction, ButtonId,
    ButtonShapeMask, Diagnostic, DiscCapacity, DvdProfile, Episode, EpisodeId, FrameRate, HdScan,
    IdleAction, JobId, MediaKind, MediaProbe, MenuBackground, MenuId, MenuScaleMode, PixelRect,
    Project, TvStandard, VideoConfig, VideoScaleMode,
};
use kinodisc_dvd::{
    build_dvdauthor_xml, AudioEncodeConfig, AuthoredAudioTrack, AuthoredButton,
    AuthoredSubtitleTrack, AuthoringRequest, DvdAuthor, DvdEncoder, EncodeOutputs, EncodeProgress,
    EncodeRequest, EpisodeFile, MenuEncodeRequest, MotionButtonEncode, MotionMenuEncodeRequest,
    RenderedMenu, VideoEncodeConfig,
};
use kinodisc_hdmv::{
    compile_ig_pes_packets, disable_subtitle_stream, frame_rate_code, jump_object, jump_title,
    m2ts_from_pes_packets, set_gpr, set_subtitle_stream, HdmvButton, HdmvButtonState, HdmvCommand,
    HdmvMenu, RgbaBitmap,
};
use kinodisc_iso::{BdmvIsoBuilder, Xorriso};
use kinodisc_jobs::{ArtifactKind, JobEventKind, JobStage};
use kinodisc_media::Ffprobe;
use kinodisc_menu::{
    generate_menu_layers, write_button_shape_mask, write_spumux_xml, CompiledButton,
    MenuCompileRequest, MenuLayerRequest, Spumux,
};
use kinodisc_plan::BitratePlan;
use kinodisc_store::{ArtifactKey, ArtifactKind as CacheArtifactKind, CacheLookup, Store};
use kinodisc_toolchain::{
    detect_hardware_encoders, resolve_binary, resolve_hardware_encoder, CpuUsage,
    EncoderPreference, MEDIA_PROTOCOL_WHITELIST,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::time::timeout;

pub const CRATE_NAME: &str = "kinodisc-render";
pub type EventSink = mpsc::Sender<JobEventKind>;

/// tsMuxeR/BDAV timelines start at 600 seconds. Menu IG packets are aligned to
/// that origin so the interactive composition is valid on a real playlist.
pub const HDMV_MENU_PTS_90K: u64 = 54_000_000;

/// Bump when the FFmpeg arguments or the encoded artifact layout change so
/// existing cache entries are invalidated.
/// 11 (1.2.4): AVCHD 480i/576i fit on the display canvas and tag SAR with `/`.
/// 13 (1.3.0): x264 two-pass, B-frames, 1 s GOP, PsF on SD, BT.601, content tune.
/// 14 (1.3.2): one resample (`fit_filter`), SATD in DVD pass 2, DVD maxrate.
/// 15 (1.3.4): DVD lowers the quantiser floor when the first pass cannot
/// spend the bitrate.
/// 16 (1.3.5): source matrix named, disc matrix and limited range asked for,
/// frames tagged (`DiscColour`).
const ENCODER_REV: u32 = 16;

/// Upper bound for a single auxiliary FFmpeg invocation (menu clip, menu audio
/// or subtitle extraction). Encoding jobs have their own progress timeouts.
const AUX_FFMPEG_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Adds a local file input with an explicit protocol whitelist.
fn push_file_input(command: &mut Command, path: &Path) {
    command
        .arg("-protocol_whitelist")
        .arg(MEDIA_PROTOCOL_WHITELIST)
        .arg("-i")
        .arg(path);
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RenderOutcome {
    pub job_id: JobId,
    pub iso_path: String,
    pub elapsed_ms: u64,
    pub warnings: Vec<Diagnostic>,
    pub verification: Option<kinodisc_verify::report::VerifyReport>,
    pub usage: DiscUsage,
}

/// What the finished image occupies. The plan is an upper limit: easy
/// pictures reach the encoder's best quality before they use the planned
/// bitrate, so the image can be much smaller (1.3.0: 71 % of a DVD-5 planned
/// at 99 %).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiscUsage {
    pub image_bytes: u64,
    pub planned_bytes: u64,
    pub capacity_bytes: u64,
}

impl DiscUsage {
    fn new(plan: &BitratePlan, image_bytes: u64) -> Self {
        let planned = u128::from(plan.capacity_bytes) * u128::from(plan.fill_ppm) / 1_000_000;
        Self {
            image_bytes,
            planned_bytes: planned as u64,
            capacity_bytes: plan.capacity_bytes,
        }
    }
}

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("no se pudo sondear los medios: {0}")]
    Media(String),
    /// A file the disc is made from is not where the project says.
    #[error("falta un archivo de origen: {0}")]
    MissingSource(String),
    /// The trim of an episode leaves no video to encode.
    #[error("el recorte no deja vídeo: {0}")]
    Trim(String),
    #[error("el plan de bitrate no es viable: {0}")]
    Plan(String),
    #[error("error de codificación: {0}")]
    Encode(String),
    #[error("error de menú: {0}")]
    Menu(String),
    #[error("error de authoring: {0}")]
    Author(String),
    #[error("error de ISO: {0}")]
    Iso(String),
    #[error("error de imagen: {0}")]
    Image(#[from] image::ImageError),
    #[error("render cancelado")]
    Cancelled,
}

/// Renders a project to a DVD-Video or AVCHD ISO. Progress is emitted as
/// `JobEventKind` values through `events`.
/// Options shared by the desktop and command-line render entry points.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Re-probe source files with FFprobe instead of trusting stored probes.
    pub probe_assets: bool,
    /// Rasterized Konva layers exported by the desktop editor.
    pub composited_backgrounds: Option<PathBuf>,
    /// Cooperative cancellation shared with the UDF writer. Child processes
    /// are killed on drop; this flag stops work between stages as well.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Hardware encoder preference for AVCHD/Blu-ray H.264. DVD-Video always
    /// stays on the CPU MPEG-2 path.
    pub hardware_encoding: EncoderPreference,
    /// How much of the processor the encoders may take (episodes at a time,
    /// threads, priority). Never changes the disc.
    pub cpu_usage: CpuUsage,
    /// What the videos are (film, animation, grainy video), to tune the
    /// encoders. Part of the episode cache key.
    pub content: kinodisc_toolchain::ContentType,
    /// NTSC DVD: store progressive 23.976/24 fps sources as film pictures
    /// with 3:2 repeat flags instead of repeating one picture in five.
    /// On by default (owner's decision, 1.3.6); no player has been tested
    /// with these discs yet.
    pub film_pulldown: bool,
    /// Bytes of the blank in the burner, read from the drive: the disc is
    /// filled to it instead of the standard size when it is of the
    /// project's size (`kinodisc_plan::planned_capacity_bytes`).
    pub media_capacity_bytes: Option<u64>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            probe_assets: true,
            composited_backgrounds: None,
            cancel: None,
            hardware_encoding: EncoderPreference::Auto,
            cpu_usage: CpuUsage::default(),
            content: kinodisc_toolchain::ContentType::default(),
            film_pulldown: true,
            media_capacity_bytes: None,
        }
    }
}

pub async fn render_project(
    project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    render_project_with_id(project, project_dir, output_dir, JobId::new(), events).await
}

/// Igual que [`render_project`] pero conserva el identificador generado por el
/// llamador, de modo que todos los `JobEvent` compartan el mismo `JobId`.
pub async fn render_project_with_id(
    project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    job_id: JobId,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    render_project_with_options(
        project,
        project_dir,
        output_dir,
        job_id,
        RenderOptions::default(),
        events,
    )
    .await
}

/// Unified render entry point used by the CLI and the desktop app.
pub async fn render_project_with_options(
    project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    job_id: JobId,
    options: RenderOptions,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    ensure_not_cancelled(&options.cancel)?;
    let mut options = options;
    // Episode cards show and loop their own cut, not the file's first seconds.
    let mut project = project;
    kinodisc_menu::fit_thumbnails_to_cuts(&mut project);
    if options.composited_backgrounds.is_none() {
        // No editor composition (CLI, scripted batch): draw the menus here so
        // titles, labels and thumbnails are not missing from the disc.
        let directory = output_dir.join("compositions");
        let (menu_project, menu_dir, target) =
            (project.clone(), project_dir.clone(), directory.clone());
        let composed = tokio::task::spawn_blocking(move || {
            compose::compose_project_menus(&menu_project, &menu_dir, &target)
        })
        .await;
        match composed {
            Ok(Ok(count)) if count > 0 => {
                log(&events, format!("Menús compuestos sin el editor: {count}.")).await;
                options.composited_backgrounds = Some(directory);
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                warn(
                    &events,
                    "W_MENU_COMPOSE",
                    format!("No se pudieron componer los menús: {error}"),
                )
                .await;
            }
            Err(error) => {
                warn(
                    &events,
                    "W_MENU_COMPOSE",
                    format!("No se pudieron componer los menús: {error}"),
                )
                .await;
            }
        }
    }
    match project.disc.mode {
        AuthoringMode::DvdVideo => {
            render_dvd_project(project, project_dir, output_dir, job_id, options, events).await
        }
        AuthoringMode::Avchd => {
            render_avchd_project(project, project_dir, output_dir, job_id, options, events).await
        }
    }
}

fn ensure_not_cancelled(cancel: &Option<Arc<AtomicBool>>) -> Result<(), RenderError> {
    if cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        Err(RenderError::Cancelled)
    } else {
        Ok(())
    }
}

/// Variante usada por la UI: permite sustituir el fondo de cada menú por la
/// composición rasterizada por el editor Konva (fondos, textos y miniaturas).
/// Las máscaras de subpicture se siguen generando con la paleta del proyecto.
pub async fn render_project_with_layers(
    project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    job_id: JobId,
    composited_backgrounds: Option<PathBuf>,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    render_project_with_options(
        project,
        project_dir,
        output_dir,
        job_id,
        RenderOptions {
            composited_backgrounds,
            ..RenderOptions::default()
        },
        events,
    )
    .await
}

async fn render_dvd_project(
    mut project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    job_id: JobId,
    options: RenderOptions,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    let started = Instant::now();
    let composited_backgrounds = options.composited_backgrounds.clone();
    let cancel = options.cancel.clone();

    stage(&events, JobStage::Probe, "Sondeando medios").await;
    fill_colour_tags(&mut project, &project_dir, options.cpu_usage).await;
    let probe_report = collect_probes(
        &project,
        &project_dir,
        options.probe_assets,
        options.cpu_usage,
    )
    .await;
    let probes = probe_report.probes;
    let mut warnings = probe_report.warnings;
    ensure_sources_exist(&project, &project_dir)?;
    ensure_trims_leave_video(&project, &probes)?;
    progress(&events, JobStage::Probe, 1000).await;

    stage(&events, JobStage::Plan, "Calculando bitrate").await;
    let plan = kinodisc_plan::calculate_bitrate_plan_for_media(
        &project,
        &probes,
        options.media_capacity_bytes,
    )
    .map_err(|error| RenderError::Plan(error.to_string()))?;
    warnings.extend(plan.warnings.clone());
    emit_warnings(&events, &warnings).await;
    if !plan.feasible {
        return Err(RenderError::Plan(
            "el plan no es viable; revisa las advertencias".to_string(),
        ));
    }
    progress(&events, JobStage::Plan, 1000).await;
    ensure_not_cancelled(&cancel)?;

    prepare_output(&output_dir)?;
    let encoder = DvdEncoder::default().with_cpu(options.cpu_usage);

    if project.first_play.is_some() {
        stage(&events, JobStage::EncodeIntro, "Codificando intro").await;
    }
    let intro = encode_intro(
        &project,
        &probes,
        &project_dir,
        &output_dir,
        &encoder,
        &events,
    )
    .await?;
    progress(&events, JobStage::EncodeIntro, 1000).await;

    stage(
        &events,
        JobStage::EncodeEpisodes,
        "Codificando episodios y compilando menús",
    )
    .await;
    // Episodes and menus are independent: overlap them instead of adding the
    // whole menu encode to the episode encode. If one side fails, try_join!
    // drops the other future and its children are killed on drop.
    // The menus' real size goes to the disc-wide split once they are done.
    let intro_bytes = intro.as_deref().map(file_len).unwrap_or(0);
    let (menus_sender, menus_ready) = tokio::sync::oneshot::channel::<u64>();
    let menus_future = async {
        let menus = render_menus(
            &project,
            &project_dir,
            &output_dir,
            &encoder,
            &events,
            composited_backgrounds.as_deref(),
        )
        .await?;
        let _ = menus_sender.send(menus.iter().map(|menu| file_len(&menu.mpeg)).sum());
        Ok::<_, RenderError>(menus)
    };
    let (episodes, menus) = tokio::try_join!(
        encode_episodes(
            &project,
            &probes,
            &project_dir,
            &output_dir,
            &encoder,
            &plan,
            options.film_pulldown,
            intro_bytes,
            menus_ready,
            &events,
        ),
        menus_future,
    )?;

    ensure_not_cancelled(&cancel)?;
    let xml_path = output_dir.join("xml").join("dvdauthor.xml");
    let authoring = AuthoringRequest {
        project: &project,
        intro: intro.as_deref(),
        menus: &menus,
        episodes: &episodes,
    };
    let dvd_dir = output_dir.join("dvd");
    // Kinodisc's own authoring (1.3.9, experimental): only when chosen and
    // when this disc is one it can make; otherwise DVDAuthor, as always.
    let own = matches!(&project.disc.video, VideoConfig::Dvd(config) if config.own_authoring);
    let own_disc = own.then(|| {
        kinodisc_dvd::native_author::disc_for(
            &authoring,
            plan.profile == kinodisc_domain::DvdProfile::HalfD1,
        )
    });
    stage(
        &events,
        JobStage::Author,
        if matches!(own_disc, Some(Ok(_))) {
            "Compilando DVD con la autoría propia de Kinodisc"
        } else {
            "Compilando DVD con dvdauthor"
        },
    )
    .await;
    if let Some(Ok(disc)) = own_disc {
        log(
            &events,
            "Autoría de DVD propia de Kinodisc (experimental), sin DVDAuthor".to_string(),
        )
        .await;
        let video_ts = dvd_dir.join("VIDEO_TS");
        let report = tokio::task::spawn_blocking(move || {
            kinodisc_dvd::native_author::author(&disc, &video_ts)
        })
        .await
        .map_err(|error| RenderError::Author(error.to_string()))?
        .map_err(|error| RenderError::Author(error.to_string()))?;
        log(
            &events,
            format!(
                "Autoría propia: {} título(s), {} celda(s), {} VOBU, {} archivo(s) VOB.",
                report.titles, report.cells, report.vobus, report.vob_files
            ),
        )
        .await;
    } else {
        if let Some(Err(reason)) = own_disc {
            warn(
                &events,
                "W_OWN_AUTHORING_FALLBACK",
                format!(
                    "La autoría de DVD propia todavía no hace este disco ({reason}): se usa DVDAuthor."
                ),
            )
            .await;
        }
        let xml = build_dvdauthor_xml(&authoring)
            .map_err(|error| RenderError::Author(error.to_string()))?;
        std::fs::create_dir_all(xml_path.parent().unwrap_or(&output_dir))?;
        std::fs::write(&xml_path, xml)?;
        DvdAuthor::default()
            .with_video_format(dvd_video_format(project.disc.standard))
            .author(&xml_path, &dvd_dir)
            .await
            .map_err(|error| RenderError::Author(error.to_string()))?;
    }
    kinodisc_dvd::apply_region_mask(&dvd_dir, project.disc.region_mask)
        .map_err(|error| RenderError::Author(error.to_string()))?;
    if let Some(sector) = plan.layer_break_sector {
        let report =
            kinodisc_dvd::apply_layer_break(&dvd_dir, sector, project.disc.layer_break_mode)
                .map_err(|error| RenderError::Author(error.to_string()))?;
        if !report.exact {
            warn(
                &events,
                "W_LAYER_BREAK_APPROXIMATE",
                format!(
                    "El layer break solicitado ({}) se aplicó a la celda {} ({}–{}), que no contiene el sector exacto.",
                    report.requested_sector,
                    report.cell_index,
                    report.cell_start_sector,
                    report.cell_end_sector
                ),
            )
            .await;
        }
    }
    std::fs::create_dir_all(dvd_dir.join("AUDIO_TS"))?;
    progress(&events, JobStage::Author, 1000).await;

    ensure_not_cancelled(&cancel)?;
    stage(&events, JobStage::Iso, "Construyendo ISO").await;
    let iso_path = output_dir.join("disc.iso");
    // Native UDF 1.02 + ISO 9660 bridge writer (works on every OS, no
    // genisoimage/mkisofs). KINODISC_DVD_ISO_BUILDER=external keeps the old
    // genisoimage/mkisofs path for comparison.
    let external = kinodisc_toolchain::legacy::env_var("KINODISC_DVD_ISO_BUILDER")
        .ok_or(())
        .map(|value| value.eq_ignore_ascii_case("external"))
        .unwrap_or(false);
    let iso = if external {
        Xorriso::default()
            .build_dvd_iso(&dvd_dir, &iso_path, &project.disc.volume_label)
            .await
            .map_err(|error| RenderError::Iso(error.to_string()))?
    } else {
        let source = dvd_dir.clone();
        let target = iso_path.clone();
        let label = project.disc.volume_label.clone();
        let cancel_flag = cancel.clone();
        tokio::task::spawn_blocking(move || {
            kinodisc_iso::write_dvd_video_iso(&source, &target, &label, &|| {
                cancel_flag
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
            })
        })
        .await
        .map_err(|error| RenderError::Iso(error.to_string()))?
        .map_err(|error| RenderError::Iso(error.to_string()))?
    };
    let _ = events
        .send(JobEventKind::Artifact {
            kind: ArtifactKind::Iso,
            path: iso.iso_path.display().to_string(),
        })
        .await;
    progress(&events, JobStage::Iso, 1000).await;

    warn_if_larger_than_disc(
        &project,
        options.media_capacity_bytes,
        iso.size_bytes,
        &events,
        &mut warnings,
    )
    .await;
    let verification = verify_artifact(&iso.iso_path, &events).await;
    let _ = events
        .send(JobEventKind::Completed {
            summary: format!(
                "ISO generado: {} ({} bytes)",
                iso.iso_path.display(),
                iso.size_bytes
            ),
        })
        .await;
    Ok(RenderOutcome {
        job_id,
        iso_path: iso.iso_path.display().to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        warnings,
        verification,
        usage: DiscUsage::new(&plan, iso.size_bytes),
    })
}

struct ProbeReport {
    probes: HashMap<AssetId, MediaProbe>,
    warnings: Vec<Diagnostic>,
}

async fn collect_probes(
    project: &Project,
    project_dir: &Path,
    refresh: bool,
    usage: CpuUsage,
) -> ProbeReport {
    let mut report = collect_ffprobes(project, project_dir, refresh, usage).await;
    complete_project_mpeg2_facts(project, project_dir, &mut report.probes).await;
    report
}

async fn collect_ffprobes(
    project: &Project,
    project_dir: &Path,
    refresh: bool,
    usage: CpuUsage,
) -> ProbeReport {
    let mut probes: HashMap<AssetId, MediaProbe> = HashMap::new();
    let mut warnings = Vec::new();
    if !refresh {
        for asset in &project.assets {
            probes.insert(asset.id, asset.probe.clone());
        }
        return ProbeReport { probes, warnings };
    }
    let ffprobe = Ffprobe::default().with_cpu(usage);
    let permits = Arc::new(tokio::sync::Semaphore::new(4));
    let mut set = tokio::task::JoinSet::new();
    for asset in &project.assets {
        if asset.kind != MediaKind::Video {
            probes.insert(asset.id, asset.probe.clone());
            continue;
        }
        let Some(path) = asset_path(project_dir, asset) else {
            warnings.push(Diagnostic::warning(
                "W_PROBE_REFRESH_FAILED",
                "No se pudo resolver la ruta del asset; se usa la sonda guardada.",
            ));
            probes.insert(asset.id, asset.probe.clone());
            continue;
        };
        if !path.is_file() {
            warnings.push(Diagnostic::warning(
                "W_PROBE_REFRESH_FAILED",
                format!(
                    "El archivo del asset no existe ({}); se usa la sonda guardada.",
                    path.display()
                ),
            ));
            probes.insert(asset.id, asset.probe.clone());
            continue;
        }
        let id = asset.id;
        let ffprobe = ffprobe.clone();
        let permits = Arc::clone(&permits);
        set.spawn(async move {
            let result = async {
                let _permit = permits
                    .acquire_owned()
                    .await
                    .map_err(|error| format!("semáforo de sondeo cerrado: {error}"))?;
                ffprobe
                    .probe(&path)
                    .await
                    .map_err(|error| error.to_string())
            }
            .await;
            (id, result)
        });
    }
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((id, Ok(probe))) => {
                probes.insert(id, probe);
            }
            Ok((id, Err(error))) => {
                warnings.push(Diagnostic::warning(
                    "W_PROBE_REFRESH_FAILED",
                    format!("No se pudo refrescar la sonda del asset: {error}"),
                ));
                if let Some(asset) = project.assets.iter().find(|asset| asset.id == id) {
                    probes.insert(id, asset.probe.clone());
                }
            }
            Err(error) => warnings.push(Diagnostic::warning(
                "W_PROBE_REFRESH_FAILED",
                format!("La tarea de sondeo terminó inesperadamente: {error}"),
            )),
        }
    }
    ProbeReport { probes, warnings }
}

async fn emit_warnings(events: &EventSink, warnings: &[Diagnostic]) {
    for warning in warnings {
        let _ = events
            .send(JobEventKind::Warning {
                code: warning.code.clone(),
                message: warning.message.clone(),
            })
            .await;
    }
}

/// An image larger than the chosen disc cannot be burned: say so when it is
/// made, not at the burner (QA 1.2.4: a 5.08 GB AVCHD image for a DVD-5).
async fn warn_if_larger_than_disc(
    project: &Project,
    media: Option<u64>,
    size: u64,
    events: &EventSink,
    warnings: &mut Vec<Diagnostic>,
) {
    let capacity = project.disc.capacity;
    // The blank in the burner when the disc was made for it.
    let limit = kinodisc_plan::planned_capacity_bytes(capacity.medium_bytes(), media);
    if size <= limit {
        return;
    }
    let message = format!(
        "La imagen ocupa {} GB y no entra en un {} ({} GB): no se puede grabar. Baja la calidad o el audio, reparte el contenido en más discos o elige un disco más grande.",
        kinodisc_domain::decimal(size as f64 / 1e9, 2),
        capacity.label(),
        kinodisc_domain::decimal(limit as f64 / 1e9, 2)
    );
    warn(events, "W_IMAGE_LARGER_THAN_DISC", message.clone()).await;
    warnings.push(Diagnostic::warning("W_IMAGE_LARGER_THAN_DISC", message));
}

async fn verify_artifact(
    path: &Path,
    events: &EventSink,
) -> Option<kinodisc_verify::report::VerifyReport> {
    let path = path.to_path_buf();
    match tokio::task::spawn_blocking(move || kinodisc_verify::verify_iso(&path, false)).await {
        Ok(Ok(report)) => {
            if report.verdict == kinodisc_verify::report::VerifyVerdict::Fail {
                warn(
                    events,
                    "W_STRUCTURE_VERIFY_FAILED",
                    "La verificación estructural de la ISO encontró errores bloqueantes."
                        .to_string(),
                )
                .await;
            } else if report.verdict == kinodisc_verify::report::VerifyVerdict::Warn {
                warn(
                    events,
                    "W_STRUCTURE_VERIFY_WARN",
                    "La verificación estructural de la ISO encontró avisos.".to_string(),
                )
                .await;
            }
            Some(report)
        }
        Ok(Err(error)) => {
            warn(
                events,
                "W_STRUCTURE_VERIFY_FAILED",
                format!("No se pudo verificar la ISO generada: {error}"),
            )
            .await;
            None
        }
        Err(error) => {
            warn(
                events,
                "W_STRUCTURE_VERIFY_FAILED",
                format!("La verificación estructural terminó inesperadamente: {error}"),
            )
            .await;
            None
        }
    }
}

/// Full-content fingerprint used by the render cache.
///
/// Hashing a multi-gigabyte source costs one sequential I/O pass, but a
/// size/mtime/edge sample cannot detect an edit in the middle of a file. The
/// asset SHA-256 recorded at import time is reused when it is a real hash;
/// otherwise this function computes it and returns the `fp2:` form.
async fn source_fingerprint(path: &Path) -> Result<String, RenderError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        Ok(format!(
            "fp2:{}",
            kinodisc_verify::stream::hash_file(&path)?
        ))
    })
    .await
    .map_err(|error| RenderError::Encode(format!("huella cancelada: {error}")))?
    .map_err(RenderError::Io)
}

async fn source_fingerprint_for_asset(
    path: &Path,
    asset: &kinodisc_domain::MediaAsset,
) -> Result<String, RenderError> {
    let sha = asset.sha256.trim();
    if sha.len() == 64
        && sha != "0".repeat(64)
        && sha.chars().all(|character| character.is_ascii_hexdigit())
    {
        return Ok(format!("fp2:{sha}"));
    }
    source_fingerprint(path).await
}

/// Ordered languages of the PGS tracks per episode. The concat demuxer copies
/// streams, so every episode must expose the same layout for pass-through.
fn avchd_subtitle_tracks<'a>(
    project: &Project,
    episode: &'a Episode,
) -> Vec<&'a kinodisc_domain::SubtitleTrack> {
    episode
        .subtitles
        .iter()
        // A track drawn into the picture is not a subtitle stream.
        .filter(|track| !track.burn_in)
        .filter(|track| project.is_pgs_track(episode, track) || !track.bitmap)
        .collect()
}

fn native_subtitle_style(
    track: &kinodisc_domain::SubtitleTrack,
    project_dir: &Path,
) -> kinodisc_subtitle::SubtitleStyle {
    let source = &track.style;
    let defaults = kinodisc_subtitle::SubtitleStyle::default();
    kinodisc_subtitle::SubtitleStyle {
        font_family: source.font_family.clone(),
        font_path: source
            .font_path
            .as_deref()
            .map(|path| resolve_project_path(project_dir, path)),
        font_weight: source.font_weight,
        italic: source.italic,
        font_size_percent: source.font_size_percent,
        outline_percent: source.outline_percent,
        shadow_offset_percent: source.shadow_offset_percent,
        fill_color: kinodisc_subtitle::parse_color(&source.fill_color)
            .unwrap_or(defaults.fill_color),
        outline_color: kinodisc_subtitle::parse_color(&source.outline_color)
            .unwrap_or(defaults.outline_color),
        shadow_color: kinodisc_subtitle::parse_color(&source.shadow_color)
            .unwrap_or(defaults.shadow_color),
        alignment: match source.alignment {
            kinodisc_domain::SubtitleAlignment::BottomCenter => {
                kinodisc_subtitle::SubtitleAlignment::BottomCenter
            }
            kinodisc_domain::SubtitleAlignment::BottomLeft => {
                kinodisc_subtitle::SubtitleAlignment::BottomLeft
            }
            kinodisc_domain::SubtitleAlignment::BottomRight => {
                kinodisc_subtitle::SubtitleAlignment::BottomRight
            }
            kinodisc_domain::SubtitleAlignment::TopCenter => {
                kinodisc_subtitle::SubtitleAlignment::TopCenter
            }
            kinodisc_domain::SubtitleAlignment::Center => {
                kinodisc_subtitle::SubtitleAlignment::Center
            }
        },
        safe_area_percent: source.safe_area_percent,
        max_lines: source.max_lines,
        bottom_percent: source.bottom_percent,
    }
}

#[allow(clippy::too_many_arguments)]
/// W_PGS_SLOT_LANGUAGES: the episodes put different languages in one
/// subtitle stream, and the disc can name only one.
fn pgs_mixed_message(slot: usize, language: &str) -> String {
    format!(
        "La pista de subtítulos {} tiene idiomas distintos según el episodio; el disco la anuncia como «{language}».",
        slot + 1
    )
}

#[allow(clippy::too_many_arguments)]
async fn build_avchd_subtitle_configs(
    project: &Project,
    slots: usize,
    project_dir: &Path,
    episode: &Episode,
    output_dir: &Path,
    width: u32,
    height: u32,
    ffmpeg: &Path,
    events: &EventSink,
) -> Result<(Vec<AvchdSubtitleConfig>, Option<PathBuf>), RenderError> {
    let mut configs = Vec::new();
    let mut burn_path = None;
    let work_dir = output_dir
        .join("subtitles")
        .join(format!("episode-{:02}", episode.number));
    // The subtitle streams, then the text track drawn into the picture: it
    // is rendered the same way (same look) into its own PGS file.
    let tracks: Vec<(usize, &kinodisc_domain::SubtitleTrack, bool)> =
        avchd_subtitle_tracks(project, episode)
            .into_iter()
            .enumerate()
            .map(|(index, track)| (index, track, false))
            .chain(episode.burned_subtitle().map(|track| (0, track, true)))
            .collect();
    for (index, track, burn) in tracks {
        if !burn && project.is_pgs_track(episode, track) {
            configs.push(AvchdSubtitleConfig {
                source_stream: track.source_path.is_none().then_some(track.source_stream),
                source_path: track
                    .source_path
                    .as_deref()
                    .map(|path| resolve_project_path(project_dir, path)),
                language: track.language.clone(),
                forced: track.is_forced,
                default: track.is_default,
                delay_ms: track.delay_ms,
            });
            continue;
        }
        let parsed = match track
            .source_path
            .as_deref()
            .map(|path| resolve_project_path(project_dir, path))
        {
            Some(path) => kinodisc_subtitle::parse_path(&path).map_err(|error| {
                RenderError::Menu(format!(
                    "Subtítulo AVCHD inválido {}: {error}",
                    path.display()
                ))
            })?,
            None => {
                let asset = project
                    .asset(episode.video)
                    .ok_or_else(|| RenderError::Menu("episodio sin asset".to_string()))?;
                let source = asset_path(project_dir, asset)
                    .ok_or_else(|| RenderError::Menu("ruta de vídeo inválida".to_string()))?;
                let text = extract_embedded_subtitle(ffmpeg, &source, track.source_stream).await?;
                kinodisc_subtitle::cues::parse_text(kinodisc_subtitle::SubtitleFormat::Srt, &text)
                    .map_err(|error| {
                    RenderError::Menu(format!(
                        "Subtítulo incluido inválido (flujo {}): {error}",
                        track.source_stream
                    ))
                })?
            }
        };
        let trim_start = episode.trim_start_ms.unwrap_or(0) as i64;
        let shift = track.delay_ms as i64 - trim_start;
        // A cue that runs past the end of the episode is cut there: its clear
        // set would fall after the episode's last picture and be lost, and
        // the line would stay on screen over the next episode (F-600).
        let length_ms = if episode.trim_end_ms.is_some() {
            Some(episode.effective_duration_ms())
        } else {
            project
                .asset(episode.video)
                .and_then(|asset| asset.probe.duration_ms)
                .map(|duration| duration.saturating_sub(trim_start as u64))
        };
        let length_ms = length_ms.filter(|length| *length > 0);
        let mut cues = parsed.cues;
        for cue in &mut cues {
            let start = cue.start_ms as i64 + shift;
            let end = cue.end_ms as i64 + shift;
            cue.start_ms = start.max(0) as u64;
            cue.end_ms = end.max(0) as u64;
            if let Some(length) = length_ms {
                // 100 ms before the end, so the clear lands on a picture.
                let last = length.saturating_sub(100);
                cue.start_ms = cue.start_ms.min(last);
                cue.end_ms = cue.end_ms.min(last);
            }
            cue.forced |= track.is_forced;
        }
        cues.retain(|cue| cue.end_ms > cue.start_ms);
        std::fs::create_dir_all(&work_dir)?;
        if cues.is_empty() {
            let _ = events
                .send(JobEventKind::Warning {
                    code: "W_SUBTITLE_DROP".to_string(),
                    message: format!(
                        "Episodio {}: la pista «{}» no tiene cues tras el recorte; queda vacía en este episodio.",
                        episode.number, track.label
                    ),
                })
                .await;
            if burn {
                continue;
            }
            // An empty stream keeps the next tracks in their places.
            let sup_path = work_dir.join(format!("track-{index:02}.sup"));
            std::fs::write(&sup_path, empty_stream(width, height)?)?;
            configs.push(AvchdSubtitleConfig {
                source_stream: None,
                source_path: Some(sup_path),
                language: track.language.clone(),
                forced: false,
                default: false,
                delay_ms: 0,
            });
            continue;
        }
        let sup_path = if burn {
            work_dir.join("burn.sup")
        } else {
            work_dir.join(format!("track-{index:02}.sup"))
        };
        let style = native_subtitle_style(track, project_dir);
        warn_missing_faces(events, episode.number, &track.label, &cues, &style).await;
        let options = kinodisc_subtitle::RasterOptions {
            width,
            height,
            style: &style,
            // 480i/576i AVCHD stores 720 wide and shows it wider.
            display_width: shown_width(width, height, project.disc.aspect),
        };
        let sup = kinodisc_subtitle::render_pgs(&cues, &options)
            .map_err(|error| RenderError::Menu(format!("PGS nativo: {error}")))?;
        std::fs::write(&sup_path, sup)?;
        if burn {
            burn_path = Some(sup_path);
            continue;
        }
        configs.push(AvchdSubtitleConfig {
            source_stream: None,
            source_path: Some(sup_path),
            language: track.language.clone(),
            forced: track.is_forced,
            default: track.is_default,
            delay_ms: 0,
        });
    }
    // The positions this episode has no track for: empty streams, so every
    // episode carries the disc's whole subtitle layout.
    for slot in configs.len()..slots {
        std::fs::create_dir_all(&work_dir)?;
        let sup_path = work_dir.join(format!("empty-{slot:02}.sup"));
        std::fs::write(&sup_path, empty_stream(width, height)?)?;
        configs.push(AvchdSubtitleConfig {
            source_stream: None,
            source_path: Some(sup_path),
            language: "und".to_string(),
            forced: false,
            default: false,
            delay_ms: 0,
        });
    }
    Ok((configs, burn_path))
}

fn empty_stream(width: u32, height: u32) -> Result<Vec<u8>, RenderError> {
    kinodisc_subtitle::empty_pgs(width, height)
        .map_err(|error| RenderError::Menu(format!("PGS vacío: {error}")))
}

async fn extract_embedded_subtitle(
    ffmpeg: &Path,
    source: &Path,
    stream: u32,
) -> Result<String, RenderError> {
    let mut command = tokio::process::Command::from(kinodisc_toolchain::background_command(ffmpeg));
    command
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .arg("-protocol_whitelist")
        .arg(MEDIA_PROTOCOL_WHITELIST)
        .arg("-i")
        .arg(source)
        .args(["-map", &format!("0:{stream}"), "-f", "srt", "pipe:1"])
        .kill_on_drop(true);
    let output = timeout(AUX_FFMPEG_TIMEOUT, command.output())
        .await
        .map_err(|_| RenderError::Menu("FFmpeg agotó el tiempo extrayendo subtítulos".into()))?
        .map_err(|error| RenderError::Menu(error.to_string()))?;
    if !output.status.success() {
        return Err(RenderError::Menu(format!(
            "No se pudo extraer el subtítulo incluido {stream}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| RenderError::Menu(format!("subtítulo no UTF-8: {error}")))
}

fn target_audio_channels(audio: &kinodisc_domain::EpisodeAudio, fallback: u8) -> u8 {
    match audio.mastering.channel_mode {
        kinodisc_domain::ChannelMode::Stereo | kinodisc_domain::ChannelMode::DownmixStereo => 2,
        kinodisc_domain::ChannelMode::Surround51 | kinodisc_domain::ChannelMode::Upmix51 => 6,
        kinodisc_domain::ChannelMode::Source => fallback,
    }
}

fn audio_copy_codec(
    audio: &kinodisc_domain::EpisodeAudio,
    probe_audio: Option<&kinodisc_domain::AudioStreamInfo>,
) -> Option<kinodisc_avchd::AvchdAudioCodec> {
    if !audio.mastering.passthrough || audio.gain_db.abs() > 0.01 || audio.delay_ms != 0 {
        return None;
    }
    if audio.mastering.loudness.is_some()
        || !matches!(
            audio.mastering.channel_mode,
            kinodisc_domain::ChannelMode::Source
        )
        || audio_pre_filter(audio).is_some()
    {
        return None;
    }
    let requested = audio.mastering.codec?;
    let probe = probe_audio?;
    let source = probe.codec.to_ascii_lowercase();
    match requested {
        kinodisc_domain::AudioCodec::Ac3 if source == "ac3" => {
            Some(kinodisc_avchd::AvchdAudioCodec::Ac3)
        }
        kinodisc_domain::AudioCodec::Dts if source == "dts" || source.starts_with("dts") => {
            Some(kinodisc_avchd::AvchdAudioCodec::Dts)
        }
        kinodisc_domain::AudioCodec::Lpcm if source.starts_with("pcm_") => {
            Some(kinodisc_avchd::AvchdAudioCodec::Lpcm)
        }
        _ => None,
    }
}

fn avchd_audio_configs(
    episode: &Episode,
    project: &Project,
    probe: &kinodisc_domain::MediaProbe,
    duration_ms: u64,
) -> (
    Vec<AvchdAudioConfig>,
    Vec<(String, kinodisc_avchd::AvchdAudioCodec)>,
) {
    let mut configs = Vec::new();
    let mut layout = Vec::new();
    if episode.audio.is_empty() {
        if let Some(audio) = probe.audio.first() {
            let language = audio.language.clone().unwrap_or_else(|| "und".to_string());
            configs.push(AvchdAudioConfig {
                source_stream: audio.index,
                bitrate_kbps: project.disc.audio.ac3_kbps,
                channels: project.disc.audio.channels.clamp(1, 6),
                sample_rate: 48_000,
                pre_filter: None,
                gain_db: 0.0,
                delay_ms: 0,
                duration_ms,
                language: language.clone(),
                copy: false,
                codec: kinodisc_avchd::AvchdAudioCodec::Ac3,
                default: true,
                commentary: false,
                silent: false,
            });
            layout.push((language, kinodisc_avchd::AvchdAudioCodec::Ac3));
        }
        return (configs, layout);
    }
    for audio in &episode.audio {
        let probe_audio = probe
            .audio
            .iter()
            .find(|stream| stream.index == audio.source_stream);
        let copy_codec = audio_copy_codec(audio, probe_audio);
        let codec = copy_codec.unwrap_or(kinodisc_avchd::AvchdAudioCodec::Ac3);
        let channels = if copy_codec.is_some() {
            probe_audio.map(|stream| stream.channels).unwrap_or(2)
        } else {
            u16::from(target_audio_channels(audio, audio.format.channels()))
        };
        configs.push(AvchdAudioConfig {
            source_stream: audio.source_stream,
            bitrate_kbps: audio.ac3_kbps,
            channels: (channels.clamp(1, 6)) as u8,
            sample_rate: 48_000,
            pre_filter: if copy_codec.is_some() {
                None
            } else {
                audio_pre_filter(audio)
            },
            gain_db: audio.gain_db,
            delay_ms: audio.delay_ms,
            duration_ms,
            language: audio.language.clone(),
            copy: copy_codec.is_some(),
            codec,
            default: audio.default,
            commentary: audio.commentary,
            silent: false,
        });
        layout.push((audio.language.clone(), codec));
    }
    (configs, layout)
}

fn audio_pre_filter(audio: &kinodisc_domain::EpisodeAudio) -> Option<String> {
    let mut filters = Vec::new();
    if let Some(loudness) = &audio.mastering.loudness {
        filters.push(format!(
            "loudnorm=I={:.2}:TP={:.2}:LRA={:.2}",
            loudness.target_lufs, loudness.true_peak_db, loudness.lra
        ));
    }
    // DownmixStereo needs no filter here: the encoder's last filter
    // (`kinodisc_toolchain::channel_layout_filter`) mixes 5.1 to stereo,
    // normalised; the old pan formula clipped and named BL/BR, which a
    // 5.1(side) source does not have.
    if audio.mastering.channel_mode == kinodisc_domain::ChannelMode::Upmix51 {
        filters.push(
            "pan=5.1|FL=FL|FR=FR|FC=0.707*FL+0.707*FR|LFE=0.5*FL+0.5*FR|BL=0.707*FL|BR=0.707*FR"
                .to_string(),
        );
    }
    if filters.is_empty() {
        None
    } else {
        Some(filters.join(","))
    }
}

fn audio_params_hash(episode: &Episode) -> String {
    let mut hasher = Sha256::new();
    for audio in &episode.audio {
        hasher.update(audio.source_stream.to_be_bytes());
        hasher.update(audio.language.as_bytes());
        hasher.update([0]);
        hasher.update(audio.label.as_bytes());
        hasher.update([0]);
        if let Some(path) = &audio.source_path {
            hasher.update(path.as_bytes());
        }
        hasher.update([0]);
        hasher.update(audio.gain_db.to_bits().to_be_bytes());
        hasher.update(audio.ac3_kbps.to_be_bytes());
        hasher.update(audio.delay_ms.to_be_bytes());
        hasher.update([
            match audio.format {
                kinodisc_domain::AudioFormat::Ac3Stereo => 1,
                kinodisc_domain::AudioFormat::Ac3Surround51 => 2,
            },
            match audio.mastering.channel_mode {
                kinodisc_domain::ChannelMode::Source => 1,
                kinodisc_domain::ChannelMode::Stereo => 2,
                kinodisc_domain::ChannelMode::Surround51 => 3,
                kinodisc_domain::ChannelMode::Upmix51 => 4,
                kinodisc_domain::ChannelMode::DownmixStereo => 5,
            },
            match audio.mastering.codec {
                None => 0,
                Some(kinodisc_domain::AudioCodec::Ac3) => 1,
                Some(kinodisc_domain::AudioCodec::Dts) => 2,
                Some(kinodisc_domain::AudioCodec::Lpcm) => 3,
            },
            u8::from(audio.default),
            u8::from(audio.commentary),
            u8::from(audio.mastering.passthrough),
        ]);
        if let Some(loudness) = &audio.mastering.loudness {
            hasher.update(loudness.target_lufs.to_bits().to_be_bytes());
            hasher.update(loudness.true_peak_db.to_bits().to_be_bytes());
            hasher.update(loudness.lra.to_bits().to_be_bytes());
        }
    }
    hex::encode(hasher.finalize())
}

#[derive(Serialize)]
struct EpisodeRenderInputs<'a> {
    kind: &'a str,
    source_fingerprint: &'a str,
    trim_in_ms: u64,
    trim_out_ms: u64,
    target_bitrate: u32,
    audio_params_hash: &'a str,
    fps_num: u32,
    fps_den: u32,
    scale_mode: VideoScaleMode,
    video_kbps: u32,
    maxrate_kbps: u32,
    profile: String,
    gop_frames: u16,
    b_frames: u8,
    b_strategy: u8,
    interlaced: bool,
    top_field_first: bool,
    dc_precision: u8,
    resolution: Option<String>,
    standard: TvStandard,
    aspect: AspectRatio,
    subtitles_hash: String,
    /// Picture fixes chain; absent (not serialized) when neutral so 1.0
    /// cache entries stay valid for untouched episodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<String>,
}

#[derive(Serialize)]
struct MenuRenderInputs<'a> {
    menu: &'a kinodisc_domain::Menu,
    background_sha: String,
    audio_sha: Option<String>,
    composited_labels_sha: Option<String>,
    /// The composed artwork itself: thumbnails, fonts or the compositor can
    /// change it while the menu definition stays the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    composited_background_sha: Option<String>,
    motion_sha: String,
    transition_sha: Option<String>,
}

fn canonical_hash<T: Serialize>(value: &T) -> Result<String, RenderError> {
    let bytes = serde_json::to_vec(value).map_err(|error| {
        RenderError::Encode(format!("no se pudo serializar la clave de caché: {error}"))
    })?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(hex::encode(hasher.finalize()))
}

fn subtitle_inputs_hash(episode: &Episode, project_dir: &Path) -> String {
    let mut hasher = Sha256::new();
    if !episode.subtitles.is_empty() {
        hasher.update(kinodisc_subtitle::PGS_WRITER_REV.to_be_bytes());
    }
    for track in &episode.subtitles {
        hasher.update(track.source_stream.to_be_bytes());
        hasher.update(track.language.as_bytes());
        hasher.update([0]);
        hasher.update(track.label.as_bytes());
        hasher.update([0]);
        hasher.update(track.delay_ms.to_be_bytes());
        hasher.update([
            u8::from(track.is_forced),
            u8::from(track.is_default),
            u8::from(track.bitmap),
        ]);
        if track.burn_in {
            // Only when set, so caches made before the option stay valid.
            hasher.update(b"burn-in");
        }
        hasher.update(serde_json::to_vec(&track.style).unwrap_or_default());
        if let Some(source_path) = &track.source_path {
            let source = resolve_project_path(project_dir, source_path);
            match kinodisc_verify::stream::hash_file(&source) {
                Ok(digest) => hasher.update(digest.as_bytes()),
                Err(error) => hasher.update(error.to_string().as_bytes()),
            }
        } else {
            hasher.update(b"embedded");
        }
        hasher.update([0xff]);
    }
    hex::encode(hasher.finalize())
}

fn dc_precision_for_kbps(kbps: u32) -> u8 {
    if kbps >= 5_000 {
        10
    } else if kbps >= 3_200 {
        9
    } else {
        8
    }
}

fn toolchain_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let ffmpeg = resolve_binary("ffmpeg");
        let mut hasher = Sha256::new();
        hasher.update(ffmpeg.display().to_string().as_bytes());
        if let Ok(output) = std::process::Command::new(&ffmpeg).arg("-version").output() {
            hasher.update(&output.stdout);
        }
        format!("tc:{}", hex::encode(hasher.finalize()))
    })
}

fn menu_background_sha(project: &Project, menu: &kinodisc_domain::Menu) -> String {
    let asset_id = match &menu.background {
        MenuBackground::Static { asset } | MenuBackground::VideoLoop { asset, .. } => *asset,
    };
    project
        .asset(asset_id)
        .map(|asset| asset.sha256.clone())
        .unwrap_or_else(|| "missing".to_string())
}

fn menu_motion_sha(project: &Project, menu: &kinodisc_domain::Menu) -> String {
    let mut hasher = Sha256::new();
    let mut buttons: Vec<&kinodisc_domain::MenuButton> = menu.buttons.iter().collect();
    buttons.sort_by_key(|button| button.id);
    for button in buttons {
        hasher.update(button.id.to_string().as_bytes());
        if let Some(thumbnail) = &button.thumbnail {
            if let Some(asset) = project.asset(thumbnail.asset) {
                hasher.update(asset.sha256.as_bytes());
            }
            hasher.update(thumbnail.in_frame.to_be_bytes());
            hasher.update(thumbnail.duration_frames.to_be_bytes());
        }
        if let Some(motion) = &button.motion_preview {
            hasher.update(motion.source_start_ms.to_be_bytes());
            hasher.update(motion.loop_duration_ms.to_be_bytes());
        }
        hasher.update([0xff]);
    }
    if let Some(transition) = &menu.transition {
        hasher.update(transition.duration_ms.to_be_bytes());
        hasher.update([match transition.easing {
            kinodisc_domain::TransitionEasing::Linear => 1,
            kinodisc_domain::TransitionEasing::EaseIn => 2,
            kinodisc_domain::TransitionEasing::EaseOut => 3,
            kinodisc_domain::TransitionEasing::EaseInOut => 4,
        }]);
        if let Some(asset) = project.asset(transition.asset) {
            hasher.update(asset.sha256.as_bytes());
        }
    }
    hex::encode(hasher.finalize())
}

fn menu_audio_sha(project: &Project, menu: &kinodisc_domain::Menu) -> Option<String> {
    menu.audio
        .as_ref()
        .and_then(|audio| project.asset(audio.asset))
        .map(|asset| {
            format!(
                "{}:{}",
                asset.sha256,
                menu.audio.as_ref().map(|a| a.gain_db).unwrap_or(0.0)
            )
        })
}

fn composited_labels_sha(composited_backgrounds: Option<&Path>, menu_id: MenuId) -> Option<String> {
    let path = composited_backgrounds
        .map(|directory| directory.join(format!("labels-{menu_id}.png")))
        .filter(|path| path.is_file())?;
    kinodisc_verify::stream::hash_file(&path).ok()
}

fn menu_inputs_hash(
    project: &Project,
    menu: &kinodisc_domain::Menu,
    composited_backgrounds: Option<&Path>,
) -> Result<String, RenderError> {
    canonical_hash(&MenuRenderInputs {
        menu,
        background_sha: menu_background_sha(project, menu),
        audio_sha: menu_audio_sha(project, menu),
        composited_labels_sha: composited_labels_sha(composited_backgrounds, menu.id),
        composited_background_sha: composited_backgrounds
            .map(|directory| directory.join(format!("{}.png", menu.id)))
            .filter(|path| path.is_file())
            .and_then(|path| kinodisc_verify::stream::hash_file(&path).ok()),
        motion_sha: menu_motion_sha(project, menu),
        transition_sha: menu.transition.as_ref().and_then(|transition| {
            project.asset(transition.asset).map(|asset| {
                format!(
                    "{}:{}:{:?}",
                    asset.sha256, transition.duration_ms, transition.easing
                )
            })
        }),
    })
}

async fn cached_artifact_path(
    store: &Store,
    key: &ArtifactKey,
    extension: &str,
    source: &Path,
    duration_ms: u64,
) -> Result<PathBuf, RenderError> {
    let target = store.artifact_blob_path(key, extension);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (from, to) = (source.to_path_buf(), target.clone());
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let _ = std::fs::remove_file(&to);
        // Prefer a hard link: the artifact is immutable once published and the
        // store normally lives on the same filesystem as the render output.
        std::fs::hard_link(&from, &to).or_else(|_| {
            // A failed cross-volume copy must not leave an orphan partial blob.
            std::fs::copy(&from, &to).map(|_| ()).inspect_err(|_| {
                let _ = std::fs::remove_file(&to);
            })
        })
    })
    .await
    .map_err(|error| RenderError::Encode(format!("copia de caché cancelada: {error}")))??;
    if let Err(error) = store.put_artifact(key, &target, duration_ms) {
        // Unregistered blobs are never looked up or evicted again.
        let _ = std::fs::remove_file(&target);
        return Err(RenderError::Encode(error.to_string()));
    }
    Ok(target)
}

async fn materialize_cached_artifact(source: &Path, target: &Path) -> Result<PathBuf, RenderError> {
    let (from, to) = (source.to_path_buf(), target.to_path_buf());
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&to);
        std::fs::hard_link(&from, &to).or_else(|_| {
            std::fs::copy(&from, &to).map(|_| ()).inspect_err(|_| {
                let _ = std::fs::remove_file(&to);
            })
        })
    })
    .await
    .map_err(|error| RenderError::Encode(format!("copia de caché cancelada: {error}")))??;
    Ok(target.to_path_buf())
}

fn prepare_output(output: &Path) -> Result<(), RenderError> {
    for directory in ["dvd", "intro", "episodes", "menus", "xml"] {
        let path = output.join(directory);
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir_all(&path)?;
    }
    // Do not delete the previous disc.iso here: the ISO builders write a
    // temporary sibling and atomically rename it over the target only after
    // validation, so a failed or cancelled render keeps the last good image.
    Ok(())
}

fn prepare_avchd_output(output: &Path) -> Result<(), RenderError> {
    for directory in ["dvd", "intro", "episodes", "menus", "xml", "meta", "avchd"] {
        let path = output.join(directory);
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
    }
    std::fs::create_dir_all(output.join("episodes"))?;
    std::fs::create_dir_all(output.join("meta"))?;
    std::fs::create_dir_all(output.join("menus"))?;
    // Keep the previous disc.iso until BdmvIsoBuilder atomically replaces it.
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct HdMenuLayout {
    width: u16,
    height: u16,
    pts_90k: u64,
}

fn compile_hd_menu(
    project: &Project,
    project_dir: &Path,
    menu: &kinodisc_domain::Menu,
    composited_backgrounds: Option<&Path>,
    layout: HdMenuLayout,
    context: &HdMenuContext<'_>,
) -> Result<CompiledHdMenu, RenderError> {
    let width = layout.width;
    let height = layout.height;
    let pts_90k = layout.pts_90k;
    let has_motion_previews = menu
        .buttons
        .iter()
        .any(|button| button.motion_preview.is_some() && button.thumbnail.is_some());
    let video_background = matches!(menu.background, MenuBackground::VideoLoop { .. });
    // Video backgrounds and motion buttons keep their artwork in a transparent
    // labels overlay so the underlying menu video remains visible. Static
    // menus bake the complete artwork into the IG background.
    let overlay_only = video_background || has_motion_previews;
    let static_asset = match &menu.background {
        MenuBackground::Static { asset } => project
            .asset(*asset)
            .and_then(|asset| asset_path(project_dir, asset))
            .filter(|path| path.is_file()),
        MenuBackground::VideoLoop { .. } => None,
    };
    let background_path = if overlay_only {
        composited_backgrounds
            .map(|directory| directory.join(format!("labels-{}.png", menu.id)))
            .filter(|path| path.is_file())
    } else {
        composited_backgrounds
            .map(|directory| directory.join(format!("{}.png", menu.id)))
            .filter(|path| path.is_file())
            .or(static_asset)
    };
    let mut background_image = match &background_path {
        Some(path) => {
            let image = image::open(path)?.to_rgba8();
            image::imageops::resize(
                &image,
                width as u32,
                height as u32,
                image::imageops::FilterType::Triangle,
            )
        }
        None if overlay_only => {
            image::RgbaImage::from_pixel(width as u32, height as u32, image::Rgba([0, 0, 0, 0]))
        }
        None => image::RgbaImage::from_pixel(
            width as u32,
            height as u32,
            image::Rgba([11, 18, 32, 255]),
        ),
    };
    let labels_path = if overlay_only {
        None
    } else {
        composited_backgrounds
            .map(|directory| directory.join(format!("labels-{}.png", menu.id)))
            .filter(|path| path.is_file())
    };
    if let Some(labels_path) = labels_path {
        let labels = image::open(labels_path)?.to_rgba8();
        let labels = image::imageops::resize(
            &labels,
            width as u32,
            height as u32,
            image::imageops::FilterType::Triangle,
        );
        image::imageops::overlay(&mut background_image, &labels, 0, 0);
    }
    let has_background = overlay_only || background_path.is_some();
    // The picture goes into the menu video (see `MenuPicture`); a video
    // background without labels needs no overlay.
    let picture = (!overlay_only || background_path.is_some()).then_some(MenuPicture {
        image: background_image,
        overlay: overlay_only,
    });
    let navigation = menu.navigation(None);
    let mut buttons = Vec::with_capacity(menu.buttons.len());
    for (position, button) in menu.buttons.iter().enumerate() {
        let rect = normalize_rect(button.rect, menu.canvas, 8)
            .map_err(|error| RenderError::Menu(error.to_string()))?;
        let x0 = scale_coord(rect.x0, menu.canvas.width, width);
        let y0 = scale_coord(rect.y0, menu.canvas.height, height);
        let x1 = scale_coord(rect.x1, menu.canvas.width, width).max(x0 + 2);
        let y1 = scale_coord(rect.y1, menu.canvas.height, height).max(y0 + 2);
        let button_width = x1.saturating_sub(x0).max(2);
        let button_height = y1.saturating_sub(y0).max(2);
        let fill = parse_hex_color(&button.fill_color, 255);
        let normal = if has_background {
            RgbaBitmap::solid(button_width, button_height, [0, 0, 0, 0])
        } else {
            RgbaBitmap::solid(button_width, button_height, fill)
        }
        .map_err(menu_error)?;
        // The intro's full-screen skip button never tints the picture.
        let invisible = menu.id == hd_intro_menu_id();
        let selected = RgbaBitmap::solid(
            button_width,
            button_height,
            if invisible {
                [0, 0, 0, 0]
            } else {
                [255, 255, 255, 76]
            },
        )
        .map_err(menu_error)?;
        let activated = RgbaBitmap::solid(
            button_width,
            button_height,
            if invisible {
                [0, 0, 0, 0]
            } else {
                [34, 211, 238, 112]
            },
        )
        .map_err(menu_error)?;
        let hmv_id = (position + 1) as u16;
        let target = |direction: kinodisc_domain::NavDirection| {
            navigation.target(button.id, direction).and_then(|id| {
                menu.buttons
                    .iter()
                    .position(|candidate| candidate.id == id)
                    .map(|index| (index + 1) as u16)
            })
        };
        buttons.push(HdmvButton {
            id: hmv_id,
            x: x0,
            y: y0,
            up: target(kinodisc_domain::NavDirection::Up),
            down: target(kinodisc_domain::NavDirection::Down),
            left: target(kinodisc_domain::NavDirection::Left),
            right: target(kinodisc_domain::NavDirection::Right),
            commands: hdmv_commands(&button.action, context),
            state: HdmvButtonState {
                normal,
                selected,
                activated,
            },
        });
    }
    let fps = match &project.disc.video {
        VideoConfig::Avchd(config) => config.frame_rate.as_f64(),
        VideoConfig::Dvd(_) => project.disc.standard.frame_rate().as_f64(),
    };
    let menu_start_ms = menu
        .transition
        .as_ref()
        .map(|transition| transition.duration_ms)
        .unwrap_or(0);
    let menu = HdmvMenu {
        width,
        height,
        frame_rate_code: frame_rate_code(fps),
        background: None,
        buttons,
        default_selected: Some(1),
    };
    let menu_pts = pts_90k.saturating_add(menu_start_ms.saturating_mul(90));
    // Compile once; the concatenated PES and the debug M2TS derive from the packets.
    let pes_packets = compile_ig_pes_packets(&menu, menu_pts).map_err(menu_error)?;
    let pes = pes_packets.concat();
    let m2ts = m2ts_from_pes_packets(&pes_packets);
    Ok(CompiledHdMenu {
        pes,
        m2ts,
        pes_packets,
        picture,
    })
}

fn hdmv_commands(action: &ButtonAction, context: &HdMenuContext<'_>) -> Vec<HdmvCommand> {
    match action {
        ButtonAction::PlayEpisode { episode } => match context.episode_objects.get(episode) {
            Some((object, _)) => play_episode_object(*object, 0),
            None => context
                .episode_marks
                .get(episode)
                .copied()
                .map(play_episode_at)
                .unwrap_or_else(|| vec![set_gpr(0, 0), jump_title(1)]),
        },
        ButtonAction::PlayAll => vec![set_gpr(0, 0), jump_title(1)],
        ButtonAction::GotoMenu { menu } => context
            .menu_objects
            .get(menu)
            .copied()
            .map(|object| vec![jump_object(object as u32)])
            // Button-less menus get no MovieObject; JumpTitle(0) is not a
            // valid HDMV title (1..=999), so keep the button inert instead.
            .unwrap_or_else(|| vec![HdmvCommand::new(kinodisc_hdmv::OP_NOP, 0, 0)]),
        ButtonAction::PlayFirstPlay => match context.intro_object {
            Some(intro) => vec![jump_object(u32::from(intro))],
            None => vec![set_gpr(0, 0), jump_title(1)],
        },
        ButtonAction::JumpTitleChapter { episode, chapter }
            if context.episode_objects.contains_key(episode)
                && context
                    .chapter_marks
                    .contains_key(&(*episode, *chapter as u16)) =>
        {
            let (object, first) = context.episode_objects[episode];
            let mark = context.chapter_marks[&(*episode, *chapter as u16)];
            play_episode_object(object, u32::from(mark.saturating_sub(first)))
        }
        ButtonAction::JumpTitleChapter { episode, chapter } => context
            .chapter_marks
            .get(&(*episode, *chapter as u16))
            .copied()
            .map(play_episode_at)
            .unwrap_or_else(|| {
                context
                    .episode_marks
                    .get(episode)
                    .copied()
                    .map(play_episode_at)
                    .unwrap_or_else(|| vec![set_gpr(0, 0), jump_title(1)])
            }),
        // SetStream rewrites the subtitle display flag: keep what the viewer has.
        ButtonAction::SetAudioTrack { track } => kinodisc_hdmv::set_audio_stream_keeping_subtitles(
            *track,
            kinodisc_hdmv::SUBTITLE_SCRATCH_GPR,
        )
        .to_vec(),
        ButtonAction::SetSubtitleTrack { track: Some(track) } => {
            vec![set_subtitle_stream(*track)]
        }
        ButtonAction::SetSubtitleTrack { track: None } => vec![disable_subtitle_stream()],
        ButtonAction::Resume | ButtonAction::Noop => {
            vec![HdmvCommand::new(kinodisc_hdmv::OP_NOP, 0, 0)]
        }
    }
}

/// Plays one episode (its own playlist) from `relative_mark`; the episode
/// object then returns to the menu. Episodes that go on to the next one use
/// `play_episode_at` instead (the whole series, title 1), so next chapter
/// reaches the next episode and the PS4 allows fast-forward.
///
/// What a PS4 does with these discs (1.3 trials):
/// - an AVCHD index with 21 titles is "Unknown disc": keep the single title;
/// - an episode started with `JumpObject` inside the Top Menu title cannot
///   be fast-forwarded; inside title 1 it can;
/// - sending title 1 on to an episode object (compare a GPR, then
///   `JumpObject`) landed in the wrong episode, so it is not done;
/// - at the end of title 1 it leaves the disc for its home screen, even with
///   a `JumpObject` to the menu after the playlist.
fn play_episode_object(object: u16, relative_mark: u32) -> Vec<HdmvCommand> {
    vec![
        set_gpr(kinodisc_hdmv::episodes::EPISODE_MARK_GPR, relative_mark),
        jump_object(u32::from(object)),
    ]
}

/// The pop-up menus of an HD disc (1.3.9, experimental): over each episode,
/// «Menú» (the root menu), «‹ Anterior», «Repetir» and «Siguiente ›». The
/// labels are Spanish, like the page buttons the templates write. `None`
/// when an episode has no chapter mark to jump to.
fn popup_menus(
    order: &[&Episode],
    episode_marks: &HashMap<EpisodeId, u16>,
    root_object: u16,
    width: u32,
    height: u32,
    fps: f64,
    family: &str,
) -> Result<Option<Vec<HdmvMenu>>, RenderError> {
    let marks: Option<Vec<u16>> = order
        .iter()
        .map(|episode| episode_marks.get(&episode.id).copied())
        .collect();
    let Some(marks) = marks else {
        return Ok(None);
    };
    let writer = crate::compose::PlateWriter::new(family);
    let button_h = ((f64::from(height) * 0.075).round() as u32).max(24);
    let button_w = ((f64::from(width) * 0.17).round() as u32).max(80);
    let gap = (f64::from(button_h) * 0.3).round() as u32;
    let y = (f64::from(height) * 0.8).round() as u32;
    let bitmap = |image: image::RgbaImage| {
        RgbaBitmap::new(
            image.width() as u16,
            image.height() as u16,
            image.into_raw(),
        )
        .map_err(menu_error)
    };
    let mut menus = Vec::with_capacity(order.len());
    for index in 0..order.len() {
        let mut entries: Vec<(&str, Vec<HdmvCommand>)> =
            vec![("Menú", vec![jump_object(u32::from(root_object))])];
        if index > 0 {
            entries.push(("‹ Anterior", play_episode_at(marks[index - 1])));
        }
        entries.push(("Repetir", play_episode_at(marks[index])));
        if index + 1 < order.len() {
            entries.push(("Siguiente ›", play_episode_at(marks[index + 1])));
        }
        let count = entries.len() as u32;
        let row = button_w * count + gap * (count - 1);
        let x0 = width.saturating_sub(row) / 2;
        let mut buttons = Vec::with_capacity(entries.len());
        for (position, (label, commands)) in entries.into_iter().enumerate() {
            let id = position as u16 + 1;
            let plate = |fill: [u8; 4], ink: [u8; 4]| {
                bitmap(writer.plate(label, button_w, button_h, fill, ink))
            };
            buttons.push(HdmvButton {
                id,
                x: (x0 + position as u32 * (button_w + gap)) as u16,
                y: y as u16,
                up: None,
                down: None,
                left: (id > 1).then(|| id - 1),
                right: (u32::from(id) < count).then(|| id + 1),
                commands,
                state: HdmvButtonState {
                    normal: plate([18, 18, 22, 210], [255, 255, 255, 255])?,
                    selected: plate([255, 255, 255, 240], [18, 18, 22, 255])?,
                    activated: plate([255, 196, 61, 240], [18, 18, 22, 255])?,
                },
            });
        }
        // «Siguiente» first when there is one, otherwise «Repetir».
        let default_selected = buttons.last().map(|button| button.id);
        menus.push(HdmvMenu {
            width: width as u16,
            height: height as u16,
            frame_rate_code: frame_rate_code(fps),
            background: None,
            buttons,
            default_selected,
        });
    }
    Ok(Some(menus))
}

fn play_episode_at(mark: u16) -> Vec<HdmvCommand> {
    // tsMuxeR's movie object copies GPR0 to GPR10 and then runs
    // PlayPL_PM on playlist 0. Setting GPR0 here starts the movie at the
    // requested chapter mark without changing the playlist inside IG mode.
    vec![set_gpr(0, mark as u32), jump_title(1)]
}

fn scale_coord(value: u16, source: u16, target: u16) -> u16 {
    if source == 0 {
        0
    } else {
        ((value as u32 * target as u32) / source as u32).min(u16::MAX as u32) as u16
    }
}

fn parse_hex_color(value: &str, alpha: u8) -> [u8; 4] {
    let trimmed = value.trim_start_matches('#');
    if trimmed.len() != 6 {
        return [15, 23, 42, alpha];
    }
    let parse =
        |range: std::ops::Range<usize>| u8::from_str_radix(&trimmed[range], 16).unwrap_or(15);
    [parse(0..2), parse(2..4), parse(4..6), alpha]
}

fn menu_error(error: kinodisc_hdmv::HdmvError) -> RenderError {
    RenderError::Menu(error.to_string())
}

async fn render_avchd_project(
    mut project: Project,
    project_dir: PathBuf,
    output_dir: PathBuf,
    job_id: JobId,
    options: RenderOptions,
    events: EventSink,
) -> Result<RenderOutcome, RenderError> {
    let started = Instant::now();
    let composited_backgrounds = options.composited_backgrounds.clone();
    let cancel = options.cancel.clone();
    let config = match &project.disc.video {
        VideoConfig::Avchd(config) => config.clone(),
        VideoConfig::Dvd(_) => {
            return Err(RenderError::Encode(
                "el proyecto AVCHD no tiene configuración AVCHD".to_string(),
            ));
        }
    };

    stage(&events, JobStage::Probe, "Sondeando medios").await;
    fill_colour_tags(&mut project, &project_dir, options.cpu_usage).await;
    let probe_report = collect_probes(
        &project,
        &project_dir,
        options.probe_assets,
        options.cpu_usage,
    )
    .await;
    let probes = probe_report.probes;
    let mut probe_warnings = probe_report.warnings;
    ensure_sources_exist(&project, &project_dir)?;
    ensure_trims_leave_video(&project, &probes)?;
    progress(&events, JobStage::Probe, 1000).await;

    stage(&events, JobStage::Plan, "Calculando bitrate HD").await;
    let plan = kinodisc_plan::calculate_bitrate_plan_for_media(
        &project,
        &probes,
        options.media_capacity_bytes,
    )
    .map_err(|error| RenderError::Plan(error.to_string()))?;
    probe_warnings.extend(plan.warnings.clone());
    emit_warnings(&events, &probe_warnings).await;
    if !plan.feasible {
        return Err(RenderError::Plan(
            "el plan AVCHD no es viable; revisa las advertencias".to_string(),
        ));
    }
    progress(&events, JobStage::Plan, 1000).await;
    ensure_not_cancelled(&cancel)?;

    prepare_avchd_output(&output_dir)?;
    let encoder = AvchdEncoder::default().with_cpu(options.cpu_usage);
    // A CPU choice never uses the graphics card: skip probing it (it ran a
    // test encode on each card first, F-501).
    let hardware_capabilities = match options.hardware_encoding {
        EncoderPreference::Auto | EncoderPreference::Prefer(_) => {
            detect_hardware_encoders(&encoder.ffmpeg)
        }
        _ => kinodisc_toolchain::EncoderCapabilities::default(),
    };
    // Hardware H.264 encoders write progressive frames only: 1080i and PsF
    // stay on x264, or a 1080i disc would carry 1080p25 (not a Blu-ray
    // format). QA 1.1.3. The cache key follows this choice.
    let progressive_only = config.resolution.interlaced() || config.scan() == HdScan::Psf;
    let card = resolve_hardware_encoder(options.hardware_encoding, &hardware_capabilities);
    if card.is_some() && progressive_only {
        // Say why the card is not used (F-1099: the log named x264 only).
        let reason = if config.resolution.interlaced() {
            "Codificación H.264 por CPU en lugar de la placa de video: la placa solo escribe imágenes progresivas y este disco es entrelazado."
        } else {
            // F-1122: 1080p PsF is progressive video flagged interlaced.
            "Codificación H.264 por CPU en lugar de la placa de video: en un Blu-ray, 1080p a 25 o 29,97 cuadros se graba con marcas de entrelazado (PsF), y la placa no las escribe."
        };
        log(&events, reason.to_string()).await;
    }
    let hardware_encoder = card.filter(|_| !progressive_only);
    // «Automático» keeps a low-rate disc on x264 (F-966): the graphics card's
    // encoder missed the asked rate by up to +66 % at 1000-2000 kb/s, while
    // x264 in two passes stayed within 1 % (QA m-139c, AMD). A card chosen
    // by name is still used.
    let lowest_encoded_kbps = plan
        .per_episode
        .iter()
        .filter(|entry| !entry.stream_copy)
        .map(|entry| entry.video_kbps)
        .min();
    let hardware_encoder = match (
        options.hardware_encoding,
        hardware_encoder,
        lowest_encoded_kbps,
    ) {
        (EncoderPreference::Auto, Some(_), Some(kbps)) if kbps < HARDWARE_MIN_KBPS => {
            log(
                &events,
                format!(
                    "Codificación H.264 por CPU en lugar de la placa de video: el disco usa {kbps} kbps de vídeo, y por debajo de {HARDWARE_MIN_KBPS} kbps el codificador de la placa no respeta la tasa pedida."
                ),
            )
            .await;
            None
        }
        // It also overshot by up to 7.5 % above that rate (QA fix-139a,
        // F-973): only a disc with room for that, and no fixed episode rate,
        // uses it.
        (EncoderPreference::Auto, Some(_), _)
            if project.episodes.iter().any(has_fixed_rate)
                || plan.fill_ppm > HARDWARE_MAX_FILL_PPM =>
        {
            log(
                &events,
                "Codificación H.264 por CPU en lugar de la placa de video: el codificador de la placa se pasa de la tasa pedida hasta un 7,5 %, y este disco va lleno o tiene episodios con tasa fija.".to_string(),
            )
            .await;
            None
        }
        (_, chosen, _) => chosen,
    };
    if let Some(encoder) = hardware_encoder {
        log(
            &events,
            format!(
                "Codificación H.264 con aceleración hardware: {}",
                encoder.label()
            ),
        )
        .await;
    }
    if hardware_encoder.is_none() {
        log(
            &events,
            format!(
                "Codificación H.264 por CPU: x264, preset {}.",
                options.hardware_encoding.x264_preset()
            ),
        )
        .await;
    }
    let episodes_dir = output_dir.join("episodes");
    let total = project.episodes.len().max(1);
    let mut stream_inputs = Vec::with_capacity(project.episodes.len());
    let mut order: Vec<&Episode> = project.episodes.iter().collect();
    order.sort_by_key(|episode| episode.number);
    // Subtitle streams by position (1.3.9): an episode without a track at a
    // position leaves that stream empty while it plays.
    let (pgs_slots, pgs_mixed) = project.avchd_subtitle_slots();
    let pgs_enabled = !pgs_slots.is_empty();
    let mut pgs_warnings: Vec<Diagnostic> = Vec::new();
    for slot in &pgs_mixed {
        let message = pgs_mixed_message(*slot, &pgs_slots[*slot]);
        let _ = events
            .send(JobEventKind::Warning {
                code: "W_PGS_SLOT_LANGUAGES".to_string(),
                message: message.clone(),
            })
            .await;
        pgs_warnings.push(Diagnostic::warning("W_PGS_SLOT_LANGUAGES", message));
    }
    if pgs_enabled {
        for episode in &order {
            for track in episode
                .subtitles
                .iter()
                .filter(|track| project.is_pgs_track(episode, track))
            {
                if track.delay_ms != 0 {
                    let message = format!(
                        "El retardo de {} ms de la pista PGS «{}» no se aplica en paso directo.",
                        track.delay_ms, track.label
                    );
                    let _ = events
                        .send(JobEventKind::Warning {
                            code: "W_PGS_DELAY_IGNORED".to_string(),
                            message: message.clone(),
                        })
                        .await;
                    pgs_warnings.push(Diagnostic::warning("W_PGS_DELAY_IGNORED", message));
                }
            }
        }
    }
    let mut chapters = Vec::new();
    let mut episode_start_ms: HashMap<EpisodeId, u64> = HashMap::new();
    let mut episode_fps: HashMap<EpisodeId, FrameRate> = HashMap::new();
    let mut timeline_ms = 0u64;
    // The disc's audio layout comes from the episode with the most tracks
    // (the first one on a tie), so neither a soundless video nor one with a
    // single track decides it and drops the other languages.
    let mut audio_layout: Option<Vec<(String, kinodisc_avchd::AvchdAudioCodec)>> =
        canonical_avchd_layout(order.iter().filter_map(|episode| {
            let asset = project.asset(episode.video)?;
            let probe = probes.get(&asset.id).unwrap_or(&asset.probe);
            let (reconciled, _) = reconcile_episode_audio(episode, probe);
            let reconciled_episode = Episode {
                audio: reconciled,
                ..(*episode).clone()
            };
            let (_, layout) = avchd_audio_configs(&reconciled_episode, &project, probe, 1);
            Some(layout)
        }));
    let cache = match Store::open_default() {
        Ok(store) => Some(store),
        Err(error) => {
            warn(
                &events,
                "W_CACHE_DISABLED",
                format!("La caché de artefactos está desactivada: {error}"),
            )
            .await;
            None
        }
    };

    stage(
        &events,
        JobStage::EncodeEpisodes,
        // Blu-ray and AVCHD share this path: "HD" fits both.
        "Codificando episodios HD",
    )
    .await;
    let mut reused_episodes = 0usize;
    let mut prepared_hd: Vec<PreparedHdEpisode> = Vec::with_capacity(order.len());
    for (index, episode) in order.iter().enumerate() {
        ensure_not_cancelled(&cancel)?;
        let asset = project
            .asset(episode.video)
            .ok_or_else(|| RenderError::Encode("episodio AVCHD sin asset".to_string()))?;
        let probe = probes.get(&asset.id).unwrap_or(&asset.probe);
        let input = asset_path(&project_dir, asset)
            .ok_or_else(|| RenderError::Encode("ruta de episodio AVCHD inválida".to_string()))?;
        let source_fps = probe
            .video
            .as_ref()
            .map(|video| video.frame_rate)
            .unwrap_or_else(|| config.frame_rate);
        let duration_ms = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id)
            .map(|entry| entry.duration_ms)
            .or(probe.duration_ms)
            .unwrap_or(1);
        // The project's own maximum too: the split never goes above it (F-571).
        let max_video_cap = if project.disc.capacity.is_blu_ray() {
            kinodisc_avchd::BLURAY_MAX_VIDEO_KBPS
        } else {
            kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
        }
        .min(project.budget.max_video_kbps.max(1));
        let planned_kbps = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id)
            .map(|entry| entry.video_kbps)
            .unwrap_or(plan.video_kbps)
            .clamp(1, max_video_cap);
        // Smart Stream Copy decision made by the planner on fresh probes.
        let video_copy = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id)
            .is_some_and(|entry| entry.stream_copy);
        if video_copy {
            log(
                &events,
                format!("«{}»: el vídeo se copia sin recodificar.", episode.title),
            )
            .await;
        } else {
            log_copy_refused(&events, episode).await;
        }
        let (reconciled_audio, reconcile_warnings) = reconcile_episode_audio(episode, probe);
        let reconciled_episode = Episode {
            audio: reconciled_audio,
            ..(*episode).clone()
        };
        let (mut audio_configs, mut current_audio_layout) =
            avchd_audio_configs(&reconciled_episode, &project, probe, duration_ms);
        let mut audio_warnings = reconcile_warnings;
        if let Some(existing) = &audio_layout {
            if existing != &current_audio_layout {
                let (adapted, adapt_warnings) =
                    harmonize_avchd_audio(&episode.title, existing, audio_configs, duration_ms);
                current_audio_layout = adapted
                    .iter()
                    .map(|config| (config.language.clone(), config.codec))
                    .collect();
                audio_configs = adapted;
                audio_warnings.extend(adapt_warnings);
            }
        }
        for diagnostic in audio_warnings {
            warn(&events, &diagnostic.code, diagnostic.message.clone()).await;
            pgs_warnings.push(diagnostic);
        }
        match &audio_layout {
            None => audio_layout = Some(current_audio_layout.clone()),
            Some(existing) if existing != &current_audio_layout => {
                return Err(RenderError::Author(
                    "Las pistas de audio no tienen el mismo orden e idiomas en todos los episodios; un disco AVCHD o Blu-ray no puede unir episodios con pistas distintas.".to_string(),
                ));
            }
            Some(_) => {}
        }
        let pre_filter = if video_copy {
            None
        } else {
            kinodisc_toolchain::chain_after(
                source_colour(
                    probe,
                    &input,
                    kinodisc_avchd::disc_colour(config.resolution),
                ),
                picture::picture_filter(
                    &episode.filters,
                    picture::PictureSource::from_probe(probe),
                    picture::PictureTarget {
                        display_aspect: 16.0 / 9.0,
                        progressive: !config.resolution.interlaced(),
                        scale_mode: episode.scale_mode,
                    },
                ),
            )
        };
        // A progressive (or deinterlaced) source on a 480i/576i/1080i disc is
        // coded progressive and flagged interlaced (PsF), not MBAFF.
        let progressive_source = !picture::keeps_interlacing(
            &episode.filters,
            picture::PictureSource::from_probe(probe).is_some_and(|source| source.interlaced),
        );
        let key_parts = if cache.is_some() {
            let source_fingerprint = source_fingerprint_for_asset(&input, asset).await?;
            // Hash the reconciled/harmonized audio actually encoded, so a
            // remapped stream or relabelled language never reuses a stale MKV.
            let audio_hash = format!(
                "{}:{:?}",
                audio_params_hash(&reconciled_episode),
                current_audio_layout
            );
            Some(HdKeyParts {
                source_fingerprint,
                audio_hash,
                subtitles_hash: subtitle_inputs_hash(episode, &project_dir),
                trim_in_ms: episode.trim_start_ms.unwrap_or(0),
                trim_out_ms: episode.trim_end_ms.unwrap_or(duration_ms),
                fps: config.frame_rate,
                scale_mode: episode.scale_mode,
                maxrate_kbps: episode_peak_cap(episode, config.vbv_maxrate_kbps),
                // Whether this disc carries subtitles changes the episode MKV
                // (QA 1.1.3: an MKV made without them was reused on a disc
                // that needed them, so the Blu-ray lost its subtitles).
                // The x264 preset joins the key only when it is not the
                // historical `medium`, so earlier caches stay valid.
                profile: format!(
                    "{:?}:{:?}:{}:{}{}",
                    config.resolution,
                    hardware_encoder,
                    if video_copy { "copy" } else { "encode" },
                    if pgs_enabled {
                        format!("pgs{}", pgs_slots.len())
                    } else {
                        "nopgs".to_string()
                    },
                    match options.hardware_encoding.x264_preset() {
                        "medium" => String::new(),
                        preset if hardware_encoder.is_none() => format!(":x264-{preset}"),
                        _ => String::new(),
                    }
                ) + &format!(
                    ":{}:{}{}",
                    options.content.key(),
                    if progressive_source {
                        "progressive"
                    } else {
                        "fields"
                    },
                    match config.gop_seconds {
                        0 | 1 => String::new(),
                        seconds => format!(":gop{seconds}"),
                    }
                ),
                gop_frames: config.keyint_frames,
                interlaced: config.resolution.interlaced(),
                resolution: format!(
                    "{}x{}",
                    config.resolution.dimensions().0,
                    config.resolution.dimensions().1
                ),
                standard: project.disc.standard,
                aspect: project.disc.aspect,
                picture: pre_filter.clone(),
                target_profile: format!(
                    "hdmv:{:?}:{:.3}:{:?}:{}:{:?}:{}:{}:{}:{}",
                    config.resolution,
                    config.frame_rate.as_f64(),
                    episode.scale_mode,
                    project.disc.capacity.label(),
                    project.disc.aspect,
                    config.vbv_maxrate_kbps,
                    config.vbv_bufsize_kbps,
                    project.disc.audio.channels,
                    project.disc.audio.ac3_kbps
                ),
            })
        } else {
            None
        };
        let (native_subtitles, burn_subtitle) =
            if pgs_enabled || episode.burned_subtitle().is_some() {
                build_avchd_subtitle_configs(
                    &project,
                    pgs_slots.len(),
                    &project_dir,
                    episode,
                    &episodes_dir,
                    config.resolution.dimensions().0,
                    config.resolution.dimensions().1,
                    &encoder.ffmpeg,
                    &events,
                )
                .await?
            } else {
                (Vec::new(), None)
            };
        let native_subtitles = if pgs_enabled {
            native_subtitles
        } else {
            Vec::new()
        };
        let hd_maxrate_kbps = episode_peak_cap(
            episode,
            if project.disc.capacity.is_blu_ray() {
                config
                    .vbv_maxrate_kbps
                    .min(kinodisc_avchd::BLURAY_MAX_VIDEO_KBPS)
            } else {
                kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
            },
        )
        .max(planned_kbps);
        let request = AvchdEncodeRequest {
            input,
            output_dir: episodes_dir.clone(),
            stem: format!("episode-{:02}", episode.number),
            config: config.clone(),
            disc_capacity: project.disc.capacity,
            aspect: project.disc.aspect,
            video_kbps: planned_kbps,
            maxrate_kbps: hd_maxrate_kbps,
            vbv_bufsize_kbps: if project.disc.capacity.is_blu_ray() {
                config.vbv_bufsize_kbps.clamp(
                    kinodisc_avchd::BLURAY_VBV_MIN_KBITS,
                    kinodisc_avchd::BLURAY_VBV_MAX_KBITS,
                )
            } else {
                kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
            },
            audios: audio_configs,
            subtitles: native_subtitles,
            trim: episode.trim,
            trim_start_ms: episode.trim_start_ms,
            trim_end_ms: episode.trim_end_ms,
            scale_mode: episode.scale_mode,
            pre_filter,
            fps: source_fps,
            duration_ms,
            hardware_encoder: if video_copy { None } else { hardware_encoder },
            x264_preset: options.hardware_encoding.x264_preset(),
            video_copy,
            // Two passes on the CPU path; the statistics live in the work
            // folder, one file per episode (episodes encode in parallel).
            passlog: Some(episodes_dir.join(format!("episode-{:02}-x264", episode.number))),
            progressive_source,
            content: options.content,
            burn_subtitle,
        };
        let plan_entry = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id);
        prepared_hd.push(PreparedHdEpisode {
            index,
            title: episode.title.clone(),
            planned_kbps,
            request,
            duration_ms,
            cache_key: None,
            cached: None,
            key_parts,
            cap: max_video_cap,
            video_copy,
            fixed_rate: has_fixed_rate(episode),
            audio_kbps: plan_entry.map_or(0, |entry| entry.audio_kbps),
            plan_bytes: plan_entry.map_or(0, |entry| entry.estimated_bytes),
            weight: episode.encoding_priority.weight(),
        });
        chapters.push(timeline_ms);
        episode_start_ms.insert(episode.id, timeline_ms);
        // Chapter::at_frame is authored in disc-rate frames (the editor's rate,
        // which the encoder conforms to with `fps=`), not in source frames.
        episode_fps.insert(episode.id, config.frame_rate);
        for chapter in &episode.chapters {
            let offset_ms = if config.frame_rate.is_valid() {
                (chapter.at_frame as f64 * 1000.0 / config.frame_rate.as_f64()).round() as u64
            } else {
                0
            };
            if offset_ms < duration_ms {
                chapters.push(timeline_ms + offset_ms);
            }
        }
        timeline_ms = timeline_ms.saturating_add(duration_ms);
    }

    // One x264 on SD video leaves half of the CPU idle: episodes encode side
    // by side (bounded, see `hd_encode_concurrency`) and everything after
    // the encode (cache publish, concat order) stays in disc order.
    let jobs = hd_encode_concurrency(
        options.cpu_usage,
        config.resolution.dimensions().1 <= 576,
        hardware_encoder.is_some(),
    );
    // Disc-wide split (`fill`), as for DVD: x264 first passes, the room of
    // the disc shared by complexity, final passes in disc order, each
    // finished episode measured as packed M2TS correcting the rest.
    let blu_ray = project.disc.capacity.is_blu_ray();
    let rateless: Vec<Option<String>> = prepared_hd
        .iter()
        .map(|item| {
            item.key_parts
                .as_ref()
                .map(|parts| hd_episode_key(parts, 0).map(|key| key.cache_id()))
                .transpose()
        })
        .collect::<Result<_, _>>()?;
    let memory_path = cache.as_ref().map(|store| {
        fill::memory_path(
            &cache_root(store),
            &disc_fill_key("hdmv", &project, &rateless),
        )
    });
    let mut memory = memory_path
        .as_deref()
        .map(fill::load_memory)
        .unwrap_or_default();
    for (position, item) in prepared_hd.iter_mut().enumerate() {
        let (Some(store), Some(parts)) = (cache.as_ref(), item.key_parts.as_ref()) else {
            continue;
        };
        let mut tries = Vec::new();
        if let Some(kbps) = rateless[position]
            .as_ref()
            .and_then(|id| memory.kbps.get(&format!("{id}#{position}")))
        {
            tries.push(*kbps);
        }
        if !tries.contains(&item.planned_kbps) {
            tries.push(item.planned_kbps);
        }
        for kbps in tries {
            let key = hd_episode_key(parts, kbps)?;
            if let Some(path) = lookup_cached(store, &key, &events).await {
                reused_episodes += 1;
                log(
                    &events,
                    format!(
                        "«{}»: ya estaba codificado en un render anterior; se reutiliza.",
                        item.title
                    ),
                )
                .await;
                set_hd_rate(&mut item.request, kbps, blu_ray, &config);
                item.cache_key = Some(key);
                item.cached = Some(path);
                break;
            }
        }
    }
    let mut entries = Vec::with_capacity(prepared_hd.len());
    for item in &prepared_hd {
        let duration = item.duration_ms as f64;
        let frames = duration * config.frame_rate.as_f64() / 1000.0;
        let audio = f64::from(item.audio_kbps) * duration / 8.0;
        // The M2TS model of the plan (`ts_overhead_bytes_for`), per kb/s.
        let ts_fixed = (item.duration_ms.div_ceil(1000) * kinodisc_avchd::TS_TABLE_BYTES_PER_SEC)
            as f64
            + frames * kinodisc_avchd::TS_BYTES_PER_VIDEO_FRAME as f64;
        let proportional = 1.0 + f64::from(kinodisc_avchd::AVCHD_TS_OVERHEAD_PPM) / 1_000_000.0;
        let audio_extra = kinodisc_avchd::TS_AUDIO_EXTRA_PPM as f64 / 1_000_000.0;
        let (fixed_bytes, bytes_per_kbps, min_kbps, max_kbps) = if item.video_copy {
            (
                item.plan_bytes as f64,
                0.0,
                item.planned_kbps,
                item.planned_kbps,
            )
        } else {
            (
                audio * (proportional + audio_extra) + ts_fixed,
                duration / 8.0 * proportional,
                if item.fixed_rate {
                    item.planned_kbps
                } else {
                    (item.planned_kbps / 2).clamp(1, item.cap)
                },
                if item.fixed_rate {
                    item.planned_kbps
                } else {
                    item.cap
                },
            )
        };
        let state = match &item.cached {
            Some(path) => match kinodisc_avchd::measure_m2ts_bytes(&encoder.ffmpeg, path).await {
                Ok(bytes) => FillState::Done {
                    bytes,
                    predicted: None,
                },
                Err(_) => FillState::Done {
                    bytes: item.plan_bytes,
                    predicted: None,
                },
            },
            None => FillState::Pending,
        };
        entries.push(FillEntry {
            duration_ms: item.duration_ms,
            weight: item.weight,
            complexity: None,
            min_kbps,
            max_kbps,
            fixed_bytes,
            bytes_per_kbps,
            state,
        });
    }

    let shared = Arc::new(std::sync::Mutex::new(vec![0.0f64; total]));
    for item in prepared_hd.iter().filter(|item| item.cached.is_some()) {
        if let Ok(mut fractions) = shared.lock() {
            fractions[item.index] = 1.0;
        }
    }
    let pending: Vec<usize> = prepared_hd
        .iter()
        .enumerate()
        .filter(|(_, item)| item.cached.is_none())
        .map(|(position, _)| position)
        .collect();
    if jobs > 1 && pending.len() > 1 {
        log(
            &events,
            format!(
                "Codificando {} episodios de a {} a la vez.",
                pending.len(),
                jobs.min(pending.len())
            ),
        )
        .await;
    } else if options.cpu_usage == CpuUsage::Background && !pending.is_empty() {
        log(
            &events,
            format!(
                "Codificando {} episodios de a uno, en segundo plano.",
                pending.len()
            ),
        )
        .await;
    }

    // x264 first passes, side by side (two-pass CPU episodes only).
    let permits = Arc::new(tokio::sync::Semaphore::new(jobs));
    let mut set = tokio::task::JoinSet::new();
    for position in pending.iter().copied() {
        let item = &prepared_hd[position];
        if !kinodisc_avchd::two_pass(&item.request) {
            continue;
        }
        let encoder = encoder.clone();
        let request = item.request.clone();
        let events = events.clone();
        let shared = Arc::clone(&shared);
        let permits = Arc::clone(&permits);
        let cancel = cancel.clone();
        let (index, duration_ms, title) = (item.index, item.duration_ms, item.title.clone());
        set.spawn(async move {
            let _permit = permits
                .acquire_owned()
                .await
                .map_err(|error| RenderError::Encode(error.to_string()))?;
            ensure_not_cancelled(&cancel)?;
            log(
                &events,
                format!(
                    "Analizando episodio {}/{} (primera pasada): {}",
                    index + 1,
                    total,
                    title
                ),
            )
            .await;
            let complexity = hd_first_pass_with_progress(
                &encoder,
                &request,
                duration_ms,
                &events,
                index,
                total,
                Some(shared),
            )
            .await?;
            Ok::<_, RenderError>((position, complexity))
        });
    }
    let mut controller =
        FillController::new(plan.target_bytes, entries, jobs.min(pending.len()).max(1));
    let mut analysed: HashSet<usize> = HashSet::new();
    while let Some(joined) = set.join_next().await {
        let (position, complexity) = joined
            .map_err(|error| RenderError::Encode(format!("tarea de codificación: {error}")))??;
        if let Some(complexity) = complexity {
            analysed.insert(position);
            controller.entries[position].complexity = Some(complexity).filter(|value| *value > 0.0);
        }
    }

    // Final passes in disc order; each start takes its share of what is left.
    let mut set = tokio::task::JoinSet::new();
    let mut queue = pending.iter().copied();
    let mut running = 0usize;
    let mut encoded_by_position: HashMap<usize, AvchdOutputs> = HashMap::new();
    loop {
        while running < jobs {
            let Some(position) = queue.next() else {
                break;
            };
            let kbps = controller.allocation()[position].max(1);
            controller.start(position, kbps);
            let item = &mut prepared_hd[position];
            if !item.video_copy {
                set_hd_rate(&mut item.request, kbps, blu_ray, &config);
            }
            item.cache_key = item
                .key_parts
                .as_ref()
                .map(|parts| hd_episode_key(parts, item.request.video_kbps))
                .transpose()?;
            let encoder = encoder.clone();
            let request = item.request.clone();
            let events = events.clone();
            let shared = Arc::clone(&shared);
            let cancel = cancel.clone();
            let was_analysed = analysed.contains(&position);
            let (index, duration_ms, title) = (item.index, item.duration_ms, item.title.clone());
            set.spawn(async move {
                ensure_not_cancelled(&cancel)?;
                log(
                    &events,
                    format!(
                        "Codificando episodio {}/{}: {} (hasta {} kbps de vídeo)",
                        index + 1,
                        total,
                        title,
                        kinodisc_plan::grouped(request.video_kbps)
                    ),
                )
                .await;
                let encoded = encode_avchd_episode_with_progress(
                    &encoder,
                    &request,
                    was_analysed,
                    duration_ms,
                    &events,
                    index,
                    total,
                    Some(shared),
                )
                .await?;
                // What the episode takes on the disc, packed as the movie is.
                let bytes =
                    kinodisc_avchd::measure_m2ts_bytes(&encoder.ffmpeg, &encoded.stream_mkv)
                        .await
                        .ok();
                Ok::<_, RenderError>((position, encoded, bytes))
            });
            running += 1;
        }
        let Some(joined) = set.join_next().await else {
            break;
        };
        running -= 1;
        let (position, encoded, bytes) = joined
            .map_err(|error| RenderError::Encode(format!("tarea de codificación: {error}")))??;
        let predicted = match controller.entries[position].state {
            FillState::Started { predicted, .. } => predicted as u64,
            _ => prepared_hd[position].plan_bytes,
        };
        controller.finish(position, bytes.unwrap_or(predicted));
        if let (Some(path), Some(id)) = (&memory_path, &rateless[position]) {
            memory.kbps.insert(
                format!("{id}#{position}"),
                prepared_hd[position].request.video_kbps,
            );
            fill::save_memory(path, &memory);
        }
        encoded_by_position.insert(position, encoded);
    }
    if !pending.is_empty() {
        let base = if blu_ray {
            project.disc.capacity.effective_bytes()
        } else {
            project.disc.capacity.nominal_bytes()
        };
        let expected = controller.expected_bytes() as u64 + base.saturating_sub(plan.target_bytes)
            - base.saturating_sub(project.budget.fill_bytes(base));
        log(
            &events,
            // A short disc in MB: «unos 0,03 GB» said little (F-1111).
            if expected < 1_000_000_000 {
                format!(
                    "Espacio previsto en el disco tras la primera pasada: unos {} MB de {} GB ({} %).",
                    kinodisc_domain::decimal(expected as f64 / 1e6, 1),
                    kinodisc_domain::decimal(base as f64 / 1e9, 2),
                    kinodisc_domain::decimal(expected as f64 * 100.0 / base.max(1) as f64, 2)
                )
            } else {
                format!(
                    "Espacio previsto en el disco tras la primera pasada: unos {} GB de {} GB ({} %).",
                    kinodisc_domain::decimal(expected as f64 / 1e9, 2),
                    kinodisc_domain::decimal(base as f64 / 1e9, 2),
                    kinodisc_domain::decimal(expected as f64 * 100.0 / base.max(1) as f64, 2)
                )
            },
        )
        .await;
    }
    // x264's two-pass statistics are work files: they do not stay in the
    // output folder (F-1098).
    for item in &prepared_hd {
        if let Some(passlog) = &item.request.passlog {
            for suffix in [
                "-0.log",
                "-0.log.mbtree",
                "-0.log.temp",
                "-0.log.mbtree.temp",
            ] {
                let mut name = passlog.as_os_str().to_owned();
                name.push(suffix);
                let _ = std::fs::remove_file(std::path::PathBuf::from(name));
            }
        }
    }
    for (position, item) in prepared_hd.iter().enumerate() {
        let stream_mkv = if let Some(path) = &item.cached {
            path.clone()
        } else {
            let encoded = encoded_by_position
                .remove(&position)
                .ok_or_else(|| RenderError::Encode("episodio AVCHD sin codificar".to_string()))?;
            if let (Some(store), Some(key)) = (&cache, &item.cache_key) {
                match cached_artifact_path(store, key, "mkv", &encoded.stream_mkv, item.duration_ms)
                    .await
                {
                    Ok(path) => path,
                    Err(error) => {
                        warn(
                            &events,
                            "W_CACHE_WRITE_FAILED",
                            format!("No se pudo publicar el artefacto AVCHD en caché: {error}"),
                        )
                        .await;
                        encoded.stream_mkv
                    }
                }
            } else {
                encoded.stream_mkv
            }
        };
        stream_inputs.push(stream_mkv);
        progress(
            &events,
            JobStage::EncodeEpisodes,
            (((item.index + 1) as f64 / total as f64) * 1000.0) as u16,
        )
        .await;
    }
    if reused_episodes > 0 {
        log(
            &events,
            format!(
                "Reanudación: {reused_episodes} episodio(s) ya codificados en un render anterior se reutilizaron; solo se codificó lo que faltaba."
            ),
        )
        .await;
    }

    ensure_not_cancelled(&cancel)?;
    stage(&events, JobStage::Author, "Multiplexando el disco HD").await;
    let combined_mkv = episodes_dir.join("combined.mkv");
    concat_mkv(
        &encoder.ffmpeg,
        &stream_inputs,
        &combined_mkv,
        options.cpu_usage,
    )
    .await
    .map_err(|error| RenderError::Encode(error.to_string()))?;
    chapters.sort_unstable();
    chapters.dedup();

    let mut episode_marks = HashMap::new();
    let mut chapter_marks = HashMap::new();
    for (episode_id, start_ms) in &episode_start_ms {
        if let Some(index) = chapters.iter().position(|chapter| chapter == start_ms) {
            episode_marks.insert(*episode_id, index as u16);
        }
    }
    for episode in &order {
        let start_ms = episode_start_ms
            .get(&episode.id)
            .copied()
            .unwrap_or_default();
        let fps = episode_fps
            .get(&episode.id)
            .copied()
            .unwrap_or(config.frame_rate);
        for (chapter_index, chapter) in episode.chapters.iter().enumerate() {
            let offset_ms = if fps.is_valid() {
                (chapter.at_frame as f64 * 1000.0 / fps.as_f64()).round() as u64
            } else {
                0
            };
            let mark_ms = start_ms.saturating_add(offset_ms);
            if let Some(index) = chapters.iter().position(|value| *value == mark_ms) {
                chapter_marks.insert((episode.id, chapter_index as u16), index as u16);
            }
        }
    }

    let mut warnings = probe_warnings;
    warnings.extend(pgs_warnings);
    let (menu_width, menu_height) = config.resolution.dimensions();
    let root_menu = project
        .menu(project.root_menu)
        .filter(|menu| !menu.buttons.is_empty());
    let has_menus = root_menu.is_some();

    let maxrate_kbps = if project.disc.capacity.is_blu_ray() {
        config
            .vbv_maxrate_kbps
            .clamp(plan.video_kbps, kinodisc_avchd::BLURAY_MAX_VIDEO_KBPS)
    } else {
        kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
    };
    let vbv_bufsize_kbps = if project.disc.capacity.is_blu_ray() {
        config.vbv_bufsize_kbps.clamp(
            kinodisc_avchd::BLURAY_VBV_MIN_KBITS,
            kinodisc_avchd::BLURAY_VBV_MAX_KBITS,
        )
    } else {
        kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
    };
    let audio_layout = audio_layout.unwrap_or_default();
    let subtitle_languages: Vec<&str> = pgs_slots.iter().map(String::as_str).collect();
    let native_audio_languages: Vec<&str> = audio_layout
        .iter()
        .map(|(language, _)| language.as_str())
        .collect();
    let iso_path = output_dir.join("disc.iso");
    let muxer = NativeBdmvMuxer::default().with_cpu(options.cpu_usage);
    let native_subtitles: Vec<NativeMovieSubtitle<'_>> = subtitle_languages
        .iter()
        .map(|language| NativeMovieSubtitle {
            path: None,
            language,
        })
        .collect();
    let bdmv_dir = output_dir.join("avchd");
    log(
        &events,
        "Armando el BDMV con el multiplexor propio de Kinodisc".to_string(),
    )
    .await;
    // Pop-up menus (experimental): their «Menú» goes to the root menu, the
    // first object after the movie's (checked after the mux).
    const POPUP_ROOT_OBJECT: u16 = 1;
    let popups = if config.popup_menu && has_menus {
        let family = root_menu
            .and_then(|menu| menu.buttons.first())
            .map_or("sans-serif", |button| button.font_family.as_str());
        popup_menus(
            &order,
            &episode_marks,
            POPUP_ROOT_OBJECT,
            menu_width,
            menu_height,
            config.frame_rate.as_f64(),
            family,
        )?
    } else {
        None
    };
    let popup_starts: Vec<u64> = order
        .iter()
        .map(|episode| episode_start_ms.get(&episode.id).copied().unwrap_or(0))
        .collect();
    if let Some(menus) = &popups {
        log(
            &events,
            format!(
                "Menú emergente en {} episodio(s) (experimental): se abre con la tecla de menú emergente del control remoto.",
                menus.len()
            ),
        )
        .await;
    } else if config.popup_menu {
        warnings.push(Diagnostic::warning(
            "W_POPUP_MENU_SKIPPED",
            "El menú emergente necesita un menú del disco y una marca al comienzo de cada episodio; este disco sale sin él.",
        ));
    }
    let base_object = muxer
        .mux_movie(&NativeMovieRequest {
            video: &combined_mkv,
            output_dir: &bdmv_dir,
            duration_ms: timeline_ms.max(1),
            chapters_ms: &chapters,
            audio_languages: &native_audio_languages,
            subtitles: &native_subtitles,
            video_attr: config.bdmv_video_attr(),
            video_aspect: clip_aspect_code(&config, project.disc.aspect),
            popup: popups
                .as_deref()
                .map(|menus| kinodisc_avchd::native::NativePopup {
                    menus,
                    starts_ms: &popup_starts,
                }),
        })
        .await
        .map_err(|error| RenderError::Author(error.to_string()))?
        .movie_objects;
    if popups.is_some() && base_object != POPUP_ROOT_OBJECT {
        return Err(RenderError::Author(format!(
            "el menú emergente esperaba el menú raíz en el objeto {POPUP_ROOT_OBJECT}, no en {base_object}"
        )));
    }
    let bdmv_root = bdmv_dir.join("BDMV");
    let (final_iso_path, final_iso_size) = if has_menus {
        stage(
            &events,
            JobStage::Author,
            "Multiplexando BDMV con menús HDMV IG",
        )
        .await;
        let root = root_menu.ok_or_else(|| {
            RenderError::Menu("no hay un menú raíz con botones para autorar".to_string())
        })?;
        let mut menu_list: Vec<&kinodisc_domain::Menu> = vec![root];
        for menu in &project.menus {
            if menu.id != root.id && !menu.buttons.is_empty() {
                menu_list.push(menu);
            }
        }
        // The intro is one more "menu" (its clip and object), after the
        // real ones.
        let intro_menu = hd_intro_menu(&project, root);
        if let Some(intro) = &intro_menu {
            menu_list.push(intro);
        }
        let idle = hd_idle_action(&project, root);
        let menu_objects: HashMap<MenuId, u16> = menu_list
            .iter()
            .enumerate()
            .map(|(index, menu)| (menu.id, base_object.saturating_add(index as u16)))
            .collect();
        let width = menu_width.min(u16::MAX as u32) as u16;
        let height = menu_height.min(u16::MAX as u32) as u16;
        // Per-episode playback: one playlist per episode (same clip, IN/OUT
        // of the episode) and one MovieObject each, numbered after the menu
        // objects. Built from the muxed 00000.mpls, so it works with both
        // muxers; if that playlist cannot be read, buttons keep the old
        // "play the movie from the episode mark" behaviour.
        let episode_plan = plan_episode_playback(
            &bdmv_dir.join("BDMV"),
            &order,
            &episode_marks,
            base_object.saturating_add(menu_list.len() as u16),
        );
        // Episodes that go on to the next one play from their mark in the
        // whole series (title 1): next chapter reaches the next episode and
        // playback continues. The others play their own range and return.
        let episode_objects: HashMap<EpisodeId, (u16, u16)> = episode_plan
            .iter()
            .filter(|item| {
                project
                    .episode(item.episode)
                    .map(|episode| episode.post_action)
                    != Some(kinodisc_domain::PostAction::NextEpisode)
            })
            .map(|item| (item.episode, (item.object, item.first_mark)))
            .collect();
        let connected_episodes = order.len().saturating_sub(episode_objects.len());
        let intro_object = intro_menu
            .as_ref()
            .and_then(|intro| menu_objects.get(&intro.id).copied());
        let context = HdMenuContext {
            episode_marks: &episode_marks,
            chapter_marks: &chapter_marks,
            menu_objects: &menu_objects,
            episode_objects: &episode_objects,
            intro_object,
        };
        let mut compiled_menus: Vec<(MenuId, String, CompiledHdMenu, Option<PathBuf>)> = Vec::new();
        let mut menu_ready = true;
        for (index, menu) in menu_list.iter().enumerate() {
            ensure_not_cancelled(&cancel)?;
            match compile_hd_menu(
                &project,
                &project_dir,
                menu,
                composited_backgrounds.as_deref(),
                HdMenuLayout {
                    width,
                    height,
                    pts_90k: HDMV_MENU_PTS_90K,
                },
                &context,
            ) {
                Ok(compiled) => {
                    // Made again here: the folder made at the start was found
                    // gone after a 4-hour encode once (os error 3, F-520).
                    std::fs::create_dir_all(output_dir.join("menus"))?;
                    let stem = format!("{index:02}-{}", menu.id);
                    let igs = output_dir.join("menus").join(format!("{stem}.igs"));
                    let m2ts = output_dir.join("menus").join(format!("{stem}.m2ts"));
                    std::fs::write(&igs, &compiled.pes)?;
                    std::fs::write(&m2ts, &compiled.m2ts)?;
                    if index == 0 {
                        std::fs::write(output_dir.join("menus").join("root.igs"), &compiled.pes)?;
                        std::fs::write(output_dir.join("menus").join("root.m2ts"), &compiled.m2ts)?;
                    }
                    log(
                        &events,
                        format!(
                            "Menú HDMV IG compilado: {} ({} bytes, {} PES, objeto {})",
                            menu.name,
                            compiled.pes.len(),
                            compiled.pes_packets.len(),
                            base_object.saturating_add(index as u16)
                        ),
                    )
                    .await;
                    let picture = match &compiled.picture {
                        Some(picture) => {
                            let path = output_dir.join("menus").join(format!("{stem}-picture.png"));
                            picture.image.save(&path)?;
                            Some(path)
                        }
                        None => None,
                    };
                    compiled_menus.push((menu.id, menu.name.clone(), compiled, picture));
                }
                Err(error) => {
                    let message = format!(
                        "No se pudo compilar el menú HDMV IG «{}»: {error}",
                        menu.name
                    );
                    let _ = events
                        .send(JobEventKind::Warning {
                            code: "W_HDMV_IG_COMPILE".to_string(),
                            message: message.clone(),
                        })
                        .await;
                    warnings.push(Diagnostic::warning("W_HDMV_IG_COMPILE", message));
                    menu_ready = false;
                    break;
                }
            }
        }

        if menu_ready {
            let mut attached = true;
            for (index, (menu_id, menu_name, compiled, picture)) in
                compiled_menus.iter().enumerate()
            {
                let menu = project
                    .menu(*menu_id)
                    .or(intro_menu.as_ref().filter(|intro| intro.id == *menu_id))
                    .ok_or_else(|| RenderError::Menu("menú inexistente".to_string()))?;
                let menu_spec = build_menu_clip_spec(
                    &project,
                    &project_dir,
                    menu,
                    composited_backgrounds.as_deref(),
                    picture
                        .as_deref()
                        .zip(compiled.picture.as_ref().map(|picture| picture.overlay)),
                    MenuClipFormat {
                        width,
                        height,
                        fps: config.frame_rate,
                        interlaced: config.resolution.interlaced(),
                        psf: config.scan() == HdScan::Psf,
                        video_attr: config.bdmv_video_attr(),
                        video_aspect: clip_aspect_code(&config, project.disc.aspect),
                        cpu: options.cpu_usage,
                        sar: kinodisc_avchd::sample_aspect(config.resolution, project.disc.aspect),
                        capacity: project.disc.capacity,
                        maxrate_kbps,
                        vbv_bufsize_kbps,
                    },
                );
                let attach_result = attach_native_hdmv_menu(
                    &bdmv_dir,
                    &output_dir.join("menus").join(format!("clip-{index:02}")),
                    &compiled.pes_packets,
                    &menu_spec,
                    base_object.saturating_add(index as u16),
                )
                .await;
                match attach_result {
                    Ok(report) => {
                        log(
                            &events,
                            format!(
                                "Menú HDMV IG «{}» adjuntado: lista de reproducción {} (clip {}, objeto {}, {} paquetes IG)",
                                menu_name,
                                report.playlist,
                                report.clip,
                                report.object,
                                report.ig_packets
                            ),
                        )
                        .await;
                    }
                    Err(error) => {
                        let message = format!(
                            "No se pudo adjuntar el menú «{menu_name}» al BDMV; se genera el disco sin menú interactivo: {error}"
                        );
                        let _ = events
                            .send(JobEventKind::Warning {
                                code: "W_HDMV_IG_ATTACH".to_string(),
                                message: message.clone(),
                            })
                            .await;
                        warnings.push(Diagnostic::warning("W_HDMV_IG_ATTACH", message));
                        attached = false;
                        break;
                    }
                }
            }
            if attached {
                let root_object = *menu_objects.get(&project.root_menu).unwrap_or(&base_object);
                if !episode_plan.is_empty() {
                    attach_episode_playback(
                        &bdmv_dir.join("BDMV"),
                        &episode_plan,
                        &project,
                        root_object,
                    )?;
                    log(
                        &events,
                        format!(
                            "Episodios que siguen con el próximo: {}; que vuelven al menú al terminar: {} (título 1: «siguiente capítulo» pasa de episodio)",
                            connected_episodes,
                            episode_objects.len()
                        ),
                    )
                    .await;
                }
                muxer
                    .set_root_menu(&bdmv_dir, root_object)
                    .map_err(|error| RenderError::Menu(error.to_string()))?;
                let intro_at_start = project
                    .first_play
                    .as_ref()
                    .is_some_and(|intro| intro.at_start);
                wire_hd_intro_and_idle(
                    &bdmv_root,
                    root_object,
                    intro_object.map(|object| (object, intro_at_start)),
                    idle,
                )?;
                wire_title_one(&bdmv_root, root_object)?;
                log(
                    &events,
                    format!(
                        "First Play/Top Menu apuntan al objeto raíz {root_object} ({})",
                        kinodisc_domain::count(compiled_menus.len(), "menú", "menús")
                    ),
                )
                .await;
                if let Some(intro) = intro_object {
                    log(
                        &events,
                        if intro_at_start {
                            format!("Intro HD en el objeto {intro}: una vez al poner el disco y vuelta al menú raíz")
                        } else {
                            format!("Intro HD en el objeto {intro}: solo si nadie elige nada y vuelta al menú raíz")
                        },
                    )
                    .await;
                }
                if idle != IdleAction::Wait {
                    log(
                        &events,
                        if idle == IdleAction::Intro {
                            format!(
                                "Menú raíz sin elección durante {} s: intro",
                                menu_clip_duration_ms(&project, root) / 1000
                            )
                        } else {
                            format!(
                                "Menú raíz sin elección durante {} s: reproducir todo",
                                menu_clip_duration_ms(&project, root) / 1000
                            )
                        },
                    )
                    .await;
                }
            }
        }
        ensure_not_cancelled(&cancel)?;
        if !project.disc.capacity.is_blu_ray() {
            finish_avchd_tree(&bdmv_dir).map_err(|error| RenderError::Author(error.to_string()))?;
        }
        let iso = match BdmvIsoBuilder::default()
            .build_with_cancel(
                &bdmv_dir,
                &iso_path,
                &project.disc.volume_label,
                cancel.clone(),
            )
            .await
        {
            Ok(report) => report,
            Err(error) => {
                if cancel
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
                {
                    return Err(RenderError::Cancelled);
                }
                return Err(RenderError::Iso(error.to_string()));
            }
        };
        (iso.iso_path, iso.size_bytes)
    } else {
        // Even menu-less AVCHD/Blu-ray discs need the same UDF 2.50 metadata
        // partition as the interactive variant: the BDMV folder is wrapped
        // with the same UDF writer.
        ensure_not_cancelled(&cancel)?;
        if !project.disc.capacity.is_blu_ray() {
            finish_avchd_tree(&bdmv_dir).map_err(|error| RenderError::Author(error.to_string()))?;
        }
        let iso = match BdmvIsoBuilder::default()
            .build_with_cancel(
                &bdmv_dir,
                &iso_path,
                &project.disc.volume_label,
                cancel.clone(),
            )
            .await
        {
            Ok(report) => report,
            Err(error) => {
                if cancel
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
                {
                    return Err(RenderError::Cancelled);
                }
                return Err(RenderError::Iso(error.to_string()));
            }
        };
        (iso.iso_path, iso.size_bytes)
    };
    progress(&events, JobStage::Author, 1000).await;

    stage(&events, JobStage::Iso, "Validando ISO HD").await;
    let _ = events
        .send(JobEventKind::Artifact {
            kind: ArtifactKind::Iso,
            path: final_iso_path.display().to_string(),
        })
        .await;
    progress(&events, JobStage::Iso, 1000).await;

    warn_if_larger_than_disc(
        &project,
        options.media_capacity_bytes,
        final_iso_size,
        &events,
        &mut warnings,
    )
    .await;
    let verification = verify_artifact(&final_iso_path, &events).await;
    let _ = events
        .send(JobEventKind::Completed {
            summary: format!(
                "ISO {} generado: {} ({} bytes, UDF {}, {})",
                project.disc.format_name(),
                final_iso_path.display(),
                final_iso_size,
                kinodisc_avchd::AVCHD_UDF_REVISION,
                kinodisc_domain::count(chapters.len(), "capítulo", "capítulos")
            ),
        })
        .await;
    Ok(RenderOutcome {
        job_id,
        iso_path: final_iso_path.display().to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        warnings,
        verification,
        usage: DiscUsage::new(&plan, final_iso_size),
    })
}

/// Sends an HD episode's encode progress as the job's combined figure.
fn hd_progress_forwarder(
    events: &EventSink,
    duration_ms: u64,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> (
    mpsc::Sender<kinodisc_avchd::EncodeProgress>,
    tokio::task::JoinHandle<()>,
) {
    let (sender, mut receiver) = mpsc::channel::<kinodisc_avchd::EncodeProgress>(64);
    let event_sink = events.clone();
    let duration = duration_ms.max(1) as f64;
    let forward = tokio::spawn(async move {
        while let Some(progress) = receiver.recv().await {
            let fraction = (progress.out_time_us as f64 / 1000.0 / duration).min(1.0);
            // The analysis pass is quicker than the final one.
            let (base, span) = match progress.stage {
                "avchd-pass1" => (0.0, 0.35),
                "avchd-pass2" => (0.35, 0.65),
                _ => (0.0, 1.0),
            };
            let episode_fraction = (base + fraction * span).min(1.0);
            // Episodes encoded at the same time report one combined figure.
            let done = match &shared {
                Some(shared) => match shared.lock() {
                    Ok(mut fractions) => {
                        if let Some(slot) = fractions.get_mut(index) {
                            *slot = slot.max(episode_fraction);
                        }
                        fractions.iter().sum::<f64>()
                    }
                    Err(_) => index as f64 + episode_fraction,
                },
                None => index as f64 + episode_fraction,
            };
            let permille = ((done / total.max(1) as f64) * 1000.0).min(1000.0) as u16;
            let _ = event_sink
                .send(JobEventKind::Progress {
                    stage: JobStage::EncodeEpisodes,
                    permille,
                    fps: progress.fps.map(f64::from),
                    speed: progress.speed_x.map(f64::from),
                    eta_secs: eta_for(progress.out_time_us, duration_ms, progress.speed_x),
                })
                .await;
        }
    });
    (sender, forward)
}

async fn hd_first_pass_with_progress(
    encoder: &AvchdEncoder,
    request: &AvchdEncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> Result<Option<f64>, RenderError> {
    let (sender, forward) = hd_progress_forwarder(events, duration_ms, index, total, shared);
    let result = encoder
        .first_pass(request, Some(&sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    drop(sender);
    let _ = forward.await;
    result
}

/// The final pass (or the whole single-pass encode) of an HD episode;
/// `analysed`: its first pass already ran (`hd_first_pass_with_progress`).
#[allow(clippy::too_many_arguments)]
async fn encode_avchd_episode_with_progress(
    encoder: &AvchdEncoder,
    request: &AvchdEncodeRequest,
    analysed: bool,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> Result<AvchdOutputs, RenderError> {
    let (sender, forward) = hd_progress_forwarder(events, duration_ms, index, total, shared);
    let result = match encoder.finish(request, analysed, Some(&sender)).await {
        Ok(output) if request.hardware_encoder.is_some() => {
            match validate_h264_output(&output.stream_mkv).await {
                Ok(()) => Ok(output),
                Err(error) => {
                    warn(
                        events,
                        "W_HW_ENCODER_FALLBACK",
                        format!(
                            "La salida hardware no cumple el perfil AVCHD/Blu-ray ({error}); se reintenta en CPU/libx264."
                        ),
                    )
                    .await;
                    let mut fallback = request.clone();
                    fallback.hardware_encoder = None;
                    encoder
                        .encode(&fallback)
                        .await
                        .map_err(|error| RenderError::Encode(error.to_string()))
                }
            }
        }
        Ok(output) => Ok(output),
        Err(error) if request.hardware_encoder.is_some() => {
            warn(
                events,
                "W_HW_ENCODER_FALLBACK",
                format!("El codificador por hardware falló; se reintenta con el procesador (libx264): {error}"),
            )
            .await;
            let mut fallback = request.clone();
            fallback.hardware_encoder = None;
            encoder
                .encode(&fallback)
                .await
                .map_err(|error| RenderError::Encode(error.to_string()))
        }
        Err(error) => Err(RenderError::Encode(error.to_string())),
    };
    drop(sender);
    let _ = forward.await;
    result
}

async fn validate_h264_output(path: &Path) -> Result<(), String> {
    let output = tokio::process::Command::from(kinodisc_toolchain::background_command(
        resolve_binary("ffprobe"),
    ))
    .args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=codec_name,profile,level,pix_fmt",
        "-of",
        "json",
    ])
    .arg(path)
    .kill_on_drop(true)
    .output()
    .await
    .map_err(|error| format!("no se pudo ejecutar ffprobe: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("ffprobe devolvió JSON inválido: {error}"))?;
    let stream = value
        .get("streams")
        .and_then(|streams| streams.get(0))
        .ok_or_else(|| "ffprobe no devolvió un flujo de vídeo".to_string())?;
    let codec = stream
        .get("codec_name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let profile = stream
        .get("profile")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let pix_fmt = stream
        .get("pix_fmt")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if codec != "h264" {
        return Err(format!("códec {codec}, se esperaba h264"));
    }
    if !profile.eq_ignore_ascii_case("high") {
        return Err(format!("perfil {profile}, se esperaba High"));
    }
    if pix_fmt != "yuv420p" {
        return Err(format!("pix_fmt {pix_fmt}, se esperaba yuv420p"));
    }
    Ok(())
}

async fn encode_intro(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    project_dir: &Path,
    output: &Path,
    encoder: &DvdEncoder,
    events: &EventSink,
) -> Result<Option<PathBuf>, RenderError> {
    let Some(first_play) = &project.first_play else {
        return Ok(None);
    };
    let asset = project
        .asset(first_play.asset)
        .ok_or_else(|| RenderError::Encode("la intro no existe".to_string()))?;
    let probe = probes.get(&asset.id).unwrap_or(&asset.probe);
    let input = asset_path(project_dir, asset)
        .ok_or_else(|| RenderError::Encode("ruta de intro inválida".to_string()))?;
    let fps = probe
        .video
        .as_ref()
        .map(|video| video.frame_rate)
        .unwrap_or_else(|| project.disc.standard.frame_rate());
    let cache = match Store::open_default() {
        Ok(store) => Some(store),
        Err(error) => {
            warn(
                events,
                "W_CACHE_DISABLED",
                format!("La caché de artefactos está desactivada: {error}"),
            )
            .await;
            None
        }
    };
    let cache_key = if cache.is_some() {
        let source_fp = source_fingerprint_for_asset(&input, asset).await?;
        let audio_hash = canonical_hash(&first_play.audio)?;
        let inputs_hash = canonical_hash(&EpisodeRenderInputs {
            kind: "intro",
            source_fingerprint: &source_fp,
            trim_in_ms: 0,
            trim_out_ms: first_play
                .trim
                .map(|trim| (trim.duration() as f64 * 1000.0 / fps.as_f64()) as u64)
                .unwrap_or(0),
            target_bitrate: 5_000,
            audio_params_hash: &audio_hash,
            fps_num: fps.num,
            fps_den: fps.den,
            scale_mode: VideoScaleMode::Letterbox,
            video_kbps: 5_000,
            maxrate_kbps: 8_000,
            profile: "D1".to_string(),
            gop_frames: gop_for(project.disc.standard),
            b_frames: 2,
            b_strategy: 2,
            interlaced: is_interlaced(probe),
            top_field_first: is_top_field_first(probe),
            dc_precision: dc_precision_for_kbps(5_000),
            resolution: None,
            standard: project.disc.standard,
            aspect: project.disc.aspect,
            subtitles_hash: String::new(),
            picture: None,
        })?;
        Some(ArtifactKey {
            kind: CacheArtifactKind::Intro,
            source_fingerprint: source_fp,
            inputs_hash,
            target_profile: format!(
                "dvd:intro:{:?}:{:?}:{:?}{}",
                project.disc.standard,
                project.disc.aspect,
                project.disc.capacity,
                first_pass_profile(project)
            ),
            target_bitrate: 5_000,
            audio_params_hash: audio_hash,
            encoder_rev: ENCODER_REV,
            toolchain_hash: toolchain_hash().to_string(),
        })
    } else {
        None
    };
    if let (Some(store), Some(key)) = (&cache, &cache_key) {
        match store.lookup_artifact(key) {
            CacheLookup::Hit(artifact) if Path::new(&artifact.artifact_path).is_file() => {
                log(
                    events,
                    format!("Intro: reutilizando caché {}", artifact.artifact_path),
                )
                .await;
                return Ok(Some(PathBuf::from(artifact.artifact_path)));
            }
            CacheLookup::Stale(reason) => {
                warn(
                    events,
                    "W_CACHE_STALE",
                    format!("La caché de intro quedó obsoleta: {reason}"),
                )
                .await;
            }
            CacheLookup::Error(error) => {
                warn(
                    events,
                    "W_CACHE_READ_FAILED",
                    format!("No se pudo leer la caché de intro: {error}"),
                )
                .await;
            }
            CacheLookup::Hit(_) | CacheLookup::Miss => {}
        }
    }
    let intro_colour = source_colour(
        probe,
        &input,
        kinodisc_dvd::disc_colour(project.disc.standard),
    );
    let request = EncodeRequest {
        input,
        output_dir: output.join("intro"),
        stem: "intro".to_string(),
        video: VideoEncodeConfig {
            video_kbps: 5_000,
            maxrate_kbps: 8_000,
            profile: DvdProfile::D1,
            standard: project.disc.standard,
            aspect: project.disc.aspect,
            gop_frames: gop_for(project.disc.standard),
            b_frames: 2,
            interlaced: is_interlaced(probe),
            top_field_first: is_top_field_first(probe),
            scale_mode: VideoScaleMode::Letterbox,
            pre_filter: intro_colour,
            full_first_pass: full_first_pass(project),
            film_pulldown: false,
        },
        audio_tracks: first_play
            .audio
            .as_ref()
            .map(|audio| vec![audio_encode_config(audio, 0)])
            .unwrap_or_default(),
        trim: first_play.trim,
        trim_start_ms: None,
        trim_end_ms: None,
        fps,
        passlog: output.join("intro").join("intro.passlog"),
    };
    let encoded = encoder
        .encode(&request)
        .await
        .map_err(|error| RenderError::Encode(error.to_string()))?;
    if let (Some(store), Some(key)) = (&cache, &cache_key) {
        match cached_artifact_path(store, key, "mpg", &encoded.muxed_mpg, 0).await {
            Ok(path) => return Ok(Some(path)),
            Err(error) => {
                warn(
                    events,
                    "W_CACHE_WRITE_FAILED",
                    format!("No se pudo publicar la intro en caché: {error}"),
                )
                .await
            }
        }
    }
    Ok(Some(encoded.muxed_mpg))
}

/// Makes an episode's audio list match the streams that really exist in its
/// source file. Tracks pointing at a stream index the file does not have
/// (edited projects, replaced media, MKV vs MP4 layouts) used to fail FFmpeg
/// with "Stream map '0:N' matches no streams". They are remapped to an unused
/// audio stream, or dropped (silence is authored) when the file has no audio.
fn reconcile_episode_audio(
    episode: &Episode,
    probe: &MediaProbe,
) -> (Vec<kinodisc_domain::EpisodeAudio>, Vec<Diagnostic>) {
    let available: Vec<u32> = probe.audio.iter().map(|stream| stream.index).collect();
    let mut used: Vec<u32> = episode
        .audio
        .iter()
        .map(|audio| audio.source_stream)
        .filter(|index| available.contains(index))
        .collect();
    let mut tracks = Vec::with_capacity(episode.audio.len());
    let mut warnings = Vec::new();
    for audio in &episode.audio {
        if available.contains(&audio.source_stream) {
            tracks.push(audio.clone());
            continue;
        }
        let replacement = available
            .iter()
            .copied()
            .find(|index| !used.contains(index))
            .or_else(|| available.first().copied());
        match replacement {
            Some(index) => {
                used.push(index);
                let mut fixed = audio.clone();
                fixed.source_stream = index;
                tracks.push(fixed);
                warnings.push(Diagnostic::warning(
                    "W_AUDIO_STREAM_REMAPPED",
                    format!(
                        "«{}»: la pista de audio «{}» apuntaba al flujo {}, que no existe en el archivo; se usa el flujo {index}.",
                        episode.title, audio.label, audio.source_stream
                    ),
                ));
            }
            None => warnings.push(Diagnostic::warning(
                "W_AUDIO_SOURCE_SILENT",
                format!(
                    "«{}» no tiene audio; la pista «{}» se reemplaza por silencio.",
                    episode.title, audio.label
                ),
            )),
        }
    }
    (tracks, warnings)
}

/// AVCHD/Blu-ray concatenates every episode into one M2TS, so all episodes
/// must share the same audio layout. Instead of aborting, later episodes are
/// adapted to the first one: languages are relabelled, missing tracks reuse
/// the last available stream, extra tracks are dropped, and codec mismatches
/// are re-encoded to AC-3 when the disc layout is AC-3.
/// Bitrate of the silent AC-3 tracks a soundless video gets on HD discs.
const AVCHD_SILENT_KBPS: u16 = 192;

/// The HD disc's audio layout, from the layouts of its episodes (empty for
/// a soundless one): the one with the most tracks, the first on a tie. When
/// an episode has no sound its silent tracks are AC-3, so every track of the
/// disc is AC-3 too: a pass-through DTS or LPCM track is re-encoded by
/// `harmonize_avchd_audio` instead of leaving two layouts that cannot be
/// concatenated.
fn canonical_avchd_layout(
    layouts: impl Iterator<Item = Vec<(String, kinodisc_avchd::AvchdAudioCodec)>>,
) -> Option<Vec<(String, kinodisc_avchd::AvchdAudioCodec)>> {
    let layouts: Vec<_> = layouts.collect();
    let mut soundless = false;
    let mut best: Option<Vec<(String, kinodisc_avchd::AvchdAudioCodec)>> = None;
    for layout in &layouts {
        if layout.is_empty() {
            soundless = true;
        } else if best.as_ref().is_none_or(|best| best.len() < layout.len()) {
            best = Some(layout.clone());
        }
    }
    // A track without a language takes the one another episode declares at
    // the same position, so "en" is kept instead of every title becoming
    // "und" (QA 1.2.4: the first episode's unknown language won).
    for (index, (language, _)) in best.iter_mut().flatten().enumerate() {
        if language.is_empty() || language.eq_ignore_ascii_case("und") {
            if let Some(known) = layouts.iter().find_map(|layout| {
                layout
                    .get(index)
                    .map(|(other, _)| other)
                    .filter(|other| !other.is_empty() && !other.eq_ignore_ascii_case("und"))
            }) {
                *language = known.clone();
            }
        }
    }
    if soundless {
        for (_, codec) in best.iter_mut().flatten() {
            *codec = kinodisc_avchd::AvchdAudioCodec::Ac3;
        }
    }
    best
}

fn harmonize_avchd_audio(
    episode_title: &str,
    canonical: &[(String, kinodisc_avchd::AvchdAudioCodec)],
    mut configs: Vec<AvchdAudioConfig>,
    duration_ms: u64,
) -> (Vec<AvchdAudioConfig>, Vec<Diagnostic>) {
    let mut warnings = Vec::new();
    let adapted = |message: String| Diagnostic::warning("W_AUDIO_LAYOUT_ADAPTED", message);
    // A video without sound on a disc whose titles have audio: silent tracks
    // in the disc's languages, so every title shares one layout (QA 1.1.3:
    // the Blu-ray failed with "AVCHD cannot concatenate different layouts").
    if configs.is_empty() && !canonical.is_empty() {
        warnings.push(adapted(format!(
            "«{episode_title}» no tiene sonido: lleva pistas de silencio con los idiomas del resto del disco."
        )));
        let silent = canonical
            .iter()
            .enumerate()
            .map(|(index, (language, _))| AvchdAudioConfig {
                source_stream: 0,
                bitrate_kbps: AVCHD_SILENT_KBPS,
                channels: 2,
                sample_rate: 48_000,
                pre_filter: None,
                gain_db: 0.0,
                delay_ms: 0,
                duration_ms,
                language: language.clone(),
                copy: false,
                codec: kinodisc_avchd::AvchdAudioCodec::Ac3,
                default: index == 0,
                commentary: false,
                silent: true,
            })
            .collect();
        return (silent, warnings);
    }
    if canonical.is_empty() || configs.is_empty() {
        if !configs.is_empty() || !canonical.is_empty() {
            warnings.push(adapted(format!(
                "«{episode_title}»: su audio no coincide con el primer episodio (uno de los dos no tiene audio); algunos reproductores pueden cortar el sonido."
            )));
        }
        return (configs, warnings);
    }
    if configs.len() > canonical.len() {
        warnings.push(adapted(format!(
            "«{episode_title}» tiene {} pistas de audio y el disco usa {}; se descartan las sobrantes.",
            configs.len(),
            canonical.len()
        )));
        configs.truncate(canonical.len());
    }
    if configs.len() < canonical.len() {
        warnings.push(adapted(format!(
            "«{episode_title}» tiene {} pistas de audio y el disco usa {}; las que faltan repiten la última pista disponible.",
            configs.len(),
            canonical.len()
        )));
    }
    let available = configs.len();
    let template = configs.last().cloned();
    let mut result = Vec::with_capacity(canonical.len());
    for (index, (language, codec)) in canonical.iter().enumerate() {
        let Some(mut config) = configs.get(index).cloned().or_else(|| template.clone()) else {
            break;
        };
        if &config.language != language {
            warnings.push(adapted(format!(
                "«{episode_title}»: la pista {} pasa de «{}» a «{language}» para coincidir con el resto del disco.",
                index + 1,
                config.language
            )));
            config.language = language.clone();
        }
        if config.codec != *codec {
            if *codec == kinodisc_avchd::AvchdAudioCodec::Ac3 {
                config.copy = false;
                config.codec = kinodisc_avchd::AvchdAudioCodec::Ac3;
                config.channels = config.channels.clamp(1, 6);
                warnings.push(adapted(format!(
                    "«{episode_title}»: la pista {} se recodifica a AC-3 para coincidir con el resto del disco.",
                    index + 1
                )));
            } else {
                warnings.push(adapted(format!(
                    "«{episode_title}»: la pista {} usa otro códec que el resto del disco; desactiva el paso directo de audio para unificarlo.",
                    index + 1
                )));
            }
        }
        if index >= available {
            config.default = false;
        }
        result.push(config);
    }
    (result, warnings)
}

fn audio_encode_config(
    audio: &kinodisc_domain::EpisodeAudio,
    duration_ms: u64,
) -> AudioEncodeConfig {
    AudioEncodeConfig {
        source_stream: audio.source_stream,
        bitrate_kbps: audio.ac3_kbps,
        channels: target_audio_channels(audio, audio.format.channels()),
        sample_rate: 48_000,
        pre_filter: audio_pre_filter(audio),
        gain_db: audio.gain_db,
        delay_ms: audio.delay_ms,
        duration_ms,
        silent: false,
    }
}

/// Channels of each audio track across a DVD title set (1.3.7). The IFO has
/// one set of audio attributes for every title of the set (`VTS_ATRT`), and
/// the disc declared the first episode's: a stereo film followed by 5.1
/// episodes was announced as stereo for all of them (measured in `iso-137b`).
/// Owner's rule (2026-11-28): a track that mixes stereo and 5.1 goes stereo,
/// so every episode sounds alike on a TV or any stereo player; a track that
/// is 5.1 in every episode stays 5.1.
fn dvd_titleset_channels(project: &Project) -> Vec<u8> {
    let mut channels: Vec<u8> = Vec::new();
    for episode in &project.episodes {
        for (index, audio) in episode.audio.iter().enumerate() {
            let encoded = audio.encoded_channels();
            match channels.get_mut(index) {
                Some(fewest) => *fewest = (*fewest).min(encoded),
                None => channels.push(encoded),
            }
        }
    }
    channels
}

/// A DVD declares one language per audio track for all its titles: the
/// first episode's. Says which tracks of `episode` end up labelled with
/// another language (an untagged track became «English» unannounced, F-636).
fn dvd_language_differences(project: &Project, episode: &Episode) -> Vec<String> {
    let code = |language: &str| {
        kinodisc_domain::LanguageCode::from_code(language)
            .unwrap_or(kinodisc_domain::LanguageCode::Undetermined)
            .iso_639_1()
    };
    let Some(first) = project.episodes.first() else {
        return Vec::new();
    };
    if first.id == episode.id {
        return Vec::new();
    }
    episode
        .audio
        .iter()
        .zip(&first.audio)
        .enumerate()
        .filter(|(_, (own, shared))| code(&own.language) != code(&shared.language))
        .map(|(index, (own, shared))| {
            format!(
                "Episodio {}: la pista de audio {} se marca en el disco como «{}» (el idioma de la pista {} del primer episodio); en un DVD todos los títulos comparten el idioma de cada pista. Su idioma era «{}».",
                episode.number,
                index + 1,
                code(&shared.language),
                index + 1,
                own.language
            )
        })
        .collect()
}

/// The episode with every audio track encoded with the title set's channels:
/// a 5.1 track in a stereo set is downmixed (`-ac 2`). (Stereo is never
/// raised to 5.1: in `fix-137r` a stereo film stored as 5.1 came out 6.8 LU
/// quieter in a stereo downmix.)
fn match_dvd_channels(episode: &Episode, channels: &[u8]) -> (Episode, Vec<Diagnostic>) {
    let mut matched = episode.clone();
    let mut warnings = Vec::new();
    for (index, (track, &target)) in matched.audio.iter_mut().zip(channels).enumerate() {
        if track.encoded_channels() == target {
            continue;
        }
        track.mastering.channel_mode = if target > 2 {
            kinodisc_domain::ChannelMode::Surround51
        } else {
            kinodisc_domain::ChannelMode::Stereo
        };
        warnings.push(Diagnostic::warning(
            "W_DVD_AUDIO_CHANNELS_MATCHED",
            format!(
                "«{}»: la pista de audio {} se graba en {} porque otro episodio del disco la tiene en estéreo (un DVD declara los mismos canales para todos sus episodios).",
                episode.title,
                index + 1,
                if target > 2 { "5.1" } else { "estéreo" }
            ),
        ));
    }
    (matched, warnings)
}

/// Silent AC-3 tracks for a DVD title whose video has no usable sound: one
/// per declared track (at least one), so the title carries every audio
/// stream the title set announces.
fn silent_dvd_audio(episode: &Episode, duration_ms: u64) -> Vec<AudioEncodeConfig> {
    let declared: Vec<(u16, u8)> = episode
        .audio
        .iter()
        .map(|audio| (audio.ac3_kbps, audio.encoded_channels()))
        .collect();
    let declared = if declared.is_empty() {
        vec![(192, 2)]
    } else {
        declared
    };
    declared
        .into_iter()
        .map(|(bitrate_kbps, channels)| AudioEncodeConfig {
            source_stream: 0,
            bitrate_kbps,
            channels,
            sample_rate: 48_000,
            pre_filter: None,
            gain_db: 0.0,
            delay_ms: 0,
            duration_ms,
            silent: true,
        })
        .collect()
}

/// Cache-profile suffix of a DVD title authored with silence. The reconciled
/// track list is empty there, so the audio hash says nothing: the declared
/// tracks (how many, their bitrate and channels) decide what is encoded.
fn silent_dvd_profile(tracks: &[AudioEncodeConfig]) -> String {
    let declared: Vec<String> = tracks
        .iter()
        .map(|track| format!("{}k{}ch", track.bitrate_kbps, track.channels))
        .collect();
    format!(":silent:{}:{}", declared.len(), declared.join("+"))
}

struct SubtitleMuxContext<'a> {
    project: &'a Project,
    episode: &'a Episode,
    project_dir: &'a Path,
    output_dir: &'a Path,
    input_mpeg: &'a Path,
    stem: &'a str,
    ffmpeg: &'a Path,
}

async fn mux_episode_subtitles(
    context: SubtitleMuxContext<'_>,
    events: &EventSink,
) -> Result<(PathBuf, Vec<AuthoredSubtitleTrack>), RenderError> {
    let mut current = context.input_mpeg.to_path_buf();
    let mut authored = Vec::new();
    let mut stream_id = 0u8;
    let extracted_path = |index: usize| {
        context
            .output_dir
            .join(format!("{}.s{}.source.srt", context.stem, index + 1))
    };
    // Extract every embedded track in ONE demux pass: extra `-map` outputs are
    // free, while one FFmpeg run per track re-reads the whole source file.
    let embedded: Vec<(usize, usize)> = context
        .episode
        .subtitles
        .iter()
        .enumerate()
        .filter(|(_, track)| track.source_path.is_none() && !track.bitmap)
        .map(|(index, track)| (index, track.source_stream as usize))
        .collect();
    if !embedded.is_empty() {
        let asset = context
            .project
            .asset(context.episode.video)
            .ok_or_else(|| RenderError::Menu("episodio sin asset".to_string()))?;
        let video = asset_path(context.project_dir, asset)
            .ok_or_else(|| RenderError::Menu("ruta de vídeo inválida".to_string()))?;
        let mut command =
            tokio::process::Command::from(kinodisc_toolchain::background_command(context.ffmpeg));
        command
            .arg("-hide_banner")
            .arg("-y")
            .arg("-protocol_whitelist")
            .arg(MEDIA_PROTOCOL_WHITELIST)
            .arg("-i")
            .arg(&video)
            .kill_on_drop(true);
        for &(index, stream_index) in &embedded {
            command
                .arg("-map")
                .arg(format!("0:{stream_index}"))
                .arg("-c:s")
                .arg("srt")
                .arg(extracted_path(index));
        }
        let result = timeout(AUX_FFMPEG_TIMEOUT, command.output())
            .await
            .map_err(|_| {
                RenderError::Encode("FFmpeg agotó el tiempo al extraer subtítulos".to_string())
            })?
            .map_err(|error| RenderError::Encode(error.to_string()))?;
        if !result.status.success() {
            return Err(RenderError::Menu(format!(
                "No se pudieron extraer los subtítulos internos: {}",
                String::from_utf8_lossy(&result.stderr).trim()
            )));
        }
    }
    for (index, track) in context.episode.subtitles.iter().enumerate() {
        if track.bitmap {
            warn(
                events,
                "W_BITMAP_SUBTITLE_UNSUPPORTED",
                format!(
                    "Episodio {}: la pista de subtítulos bitmap «{}» ({}) se omite; requiere OCR.",
                    context.episode.number, track.label, track.language
                ),
            )
            .await;
            continue;
        }
        let native_parsed = track
            .source_path
            .as_deref()
            .map(|path| resolve_project_path(context.project_dir, path))
            .filter(|path| {
                matches!(
                    path.extension()
                        .and_then(|value| value.to_str())
                        .map(|value| value.to_ascii_lowercase())
                        .as_deref(),
                    Some("ass" | "ssa" | "vtt")
                )
            })
            .map(|path| kinodisc_subtitle::parse_path(&path))
            .transpose()
            .map_err(|error| RenderError::Menu(error.to_string()))?;
        let text = if let Some(source_path) = &track.source_path {
            let source = resolve_project_path(context.project_dir, source_path);
            let extension = source
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            match extension.as_str() {
                "srt" => std::fs::read_to_string(&source).map_err(|error| {
                    RenderError::Menu(format!(
                        "No se pudo leer el subtítulo {}: {error}",
                        source.display()
                    ))
                })?,
                "ass" | "ssa" | "vtt" => {
                    if native_parsed.is_some() {
                        String::new()
                    } else {
                        warn(
                            events,
                            "W_SUBTITLE_STYLE_LOST",
                            format!(
                                "Episodio {}: el subtítulo «{}» se convierte a SRT con FFmpeg; se pierden estilos y posiciones ASS/VTT.",
                                context.episode.number, track.label
                            ),
                        )
                        .await;
                        convert_subtitle_to_srt(context.ffmpeg, &source).await?
                    }
                }
                _ => {
                    return Err(RenderError::Menu(format!(
                        "Formato de subtítulo no soportado: {}",
                        source.display()
                    )));
                }
            }
        } else {
            std::fs::read_to_string(extracted_path(index))?
        };
        let trim_start = context.episode.trim_start_ms.unwrap_or(0) as i64;
        let mut parsed = match native_parsed {
            Some(parsed) => parsed,
            None => {
                kinodisc_subtitle::cues::parse_text(kinodisc_subtitle::SubtitleFormat::Srt, &text)
                    .map_err(|error| RenderError::Menu(error.to_string()))?
            }
        };
        let shift = track.delay_ms as i64 - trim_start;
        // Cut at the end of the episode, as on AVCHD (F-600, F-780): a cue
        // past the end was written to the disc, and one that runs past it
        // cleared after the title's last picture.
        let episode = context.episode;
        let length_ms = if episode.trim_end_ms.is_some() {
            Some(episode.effective_duration_ms())
        } else {
            context
                .project
                .asset(episode.video)
                .and_then(|asset| asset.probe.duration_ms)
                .map(|duration| duration.saturating_sub(trim_start as u64))
        }
        .filter(|length| *length > 0);
        for cue in &mut parsed.cues {
            cue.start_ms = (cue.start_ms as i64 + shift).max(0) as u64;
            cue.end_ms = (cue.end_ms as i64 + shift).max(0) as u64;
            if let Some(length) = length_ms {
                // 100 ms before the end, so the clear lands on a picture.
                let last = length.saturating_sub(100);
                cue.start_ms = cue.start_ms.min(last);
                cue.end_ms = cue.end_ms.min(last);
            }
            cue.forced |= track.is_forced;
        }
        parsed.cues.retain(|cue| cue.end_ms > cue.start_ms);
        if parsed.cues.is_empty() {
            warn(
                events,
                "W_SUBTITLE_DROP",
                format!(
                    "Episodio {}: la pista «{}» no tiene cues tras el recorte; se omite.",
                    context.episode.number, track.label
                ),
            )
            .await;
            continue;
        }
        let xml = context
            .output_dir
            .join(format!("{}.s{}.xml", context.stem, index + 1));
        let mpeg = context
            .output_dir
            .join(format!("{}.s{}.mpg", context.stem, index + 1));
        let (width, height) = match context.project.disc.standard {
            TvStandard::Pal => (720, 576),
            TvStandard::Ntsc => (720, 480),
        };
        let style = native_subtitle_style(track, context.project_dir);
        warn_missing_faces(
            events,
            context.episode.number,
            &track.label,
            &parsed.cues,
            &style,
        )
        .await;
        let assets = kinodisc_subtitle::render_spumux_assets(
            &parsed.cues,
            &kinodisc_subtitle::RasterOptions {
                width,
                height,
                style: &style,
                display_width: shown_width(width, height, context.project.disc.aspect),
            },
            context.output_dir,
            &format!("{}.s{}", context.stem, index + 1),
        )
        .map_err(|error| RenderError::Menu(error.to_string()))?;
        std::fs::write(&xml, assets.xml)?;
        log(
            events,
            format!(
                "Episodio {}: multiplexando subtítulo {} ({}, {} ms).",
                context.episode.number,
                index + 1,
                track.language,
                track.delay_ms
            ),
        )
        .await;
        Spumux::default()
            .with_video_format(dvd_video_format(context.project.disc.standard))
            .mux_stream(&xml, &current, &mpeg, stream_id)
            .await
            .map_err(|error| RenderError::Menu(error.to_string()))?;
        current = mpeg;
        authored.push(AuthoredSubtitleTrack {
            language: track.language.clone(),
            stream_id,
            default: track.is_default,
        });
        stream_id = stream_id.saturating_add(1);
    }
    Ok((current, authored))
}

/// Converts ASS/SSA/VTT to SRT text for the legacy Spumux textsub path.
/// v0.5.0 replaces this with the native styled subtitle renderer.
async fn convert_subtitle_to_srt(ffmpeg: &Path, source: &Path) -> Result<String, RenderError> {
    let mut command = tokio::process::Command::from(kinodisc_toolchain::background_command(ffmpeg));
    command
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .arg("-protocol_whitelist")
        .arg(MEDIA_PROTOCOL_WHITELIST)
        .arg("-i")
        .arg(source)
        .args(["-f", "srt", "pipe:1"])
        .kill_on_drop(true);
    let output = timeout(AUX_FFMPEG_TIMEOUT, command.output())
        .await
        .map_err(|_| {
            RenderError::Menu("FFmpeg agotó el tiempo al convertir el subtítulo".to_string())
        })?
        .map_err(|error| RenderError::Menu(error.to_string()))?;
    if !output.status.success() {
        return Err(RenderError::Menu(format!(
            "No se pudo convertir {} a SRT: {}",
            source.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| RenderError::Menu(format!("subtítulo no UTF-8: {error}")))
}

fn resolve_project_path(project_dir: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        project_dir.join(path)
    }
}

#[allow(clippy::too_many_arguments)]
async fn encode_episodes(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
    project_dir: &Path,
    output: &Path,
    encoder: &DvdEncoder,
    plan: &BitratePlan,
    film_pulldown: bool,
    intro_bytes: u64,
    menus_ready: tokio::sync::oneshot::Receiver<u64>,
    events: &EventSink,
) -> Result<Vec<EpisodeFile>, RenderError> {
    let mut files = Vec::with_capacity(project.episodes.len());
    let cache = match Store::open_default() {
        Ok(store) => Some(store),
        Err(error) => {
            warn(
                events,
                "W_CACHE_DISABLED",
                format!("La caché de artefactos está desactivada: {error}"),
            )
            .await;
            None
        }
    };
    let total = project.episodes.len().max(1);
    let mut reused_episodes = 0usize;
    let titleset_channels = dvd_titleset_channels(project);
    let mut prepared: Vec<PreparedEpisode<'_>> = Vec::with_capacity(project.episodes.len());
    for (index, episode) in project.episodes.iter().enumerate() {
        let asset = project
            .asset(episode.video)
            .ok_or_else(|| RenderError::Encode("episodio sin asset".to_string()))?;
        let probe = probes.get(&asset.id).unwrap_or(&asset.probe);
        let input = asset_path(project_dir, asset)
            .ok_or_else(|| RenderError::Encode("ruta de episodio inválida".to_string()))?;
        let fps = probe
            .video
            .as_ref()
            .map(|video| video.frame_rate)
            .unwrap_or_else(|| project.disc.standard.frame_rate());
        let duration = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id)
            .map(|entry| entry.duration_ms)
            .or(probe.duration_ms)
            .unwrap_or(1);
        let (matched, channel_warnings) = match_dvd_channels(episode, &titleset_channels);
        for message in dvd_language_differences(project, episode) {
            warn(events, "W_DVD_AUDIO_LANGUAGE_SHARED", message).await;
        }
        let (reconciled_audio, audio_warnings) = reconcile_episode_audio(&matched, probe);
        for diagnostic in channel_warnings.into_iter().chain(audio_warnings) {
            warn(events, &diagnostic.code, diagnostic.message.clone()).await;
        }
        let mut audio_tracks: Vec<AudioEncodeConfig> = reconciled_audio
            .iter()
            .map(|audio| audio_encode_config(audio, duration))
            .collect();
        let silent = audio_tracks.is_empty();
        if silent {
            audio_tracks = silent_dvd_audio(&matched, duration);
        }
        let audio_kbps: u32 = audio_tracks
            .iter()
            .map(|audio| audio.bitrate_kbps as u32)
            .sum();
        // The project's own maximum too: the split never goes above it (F-571).
        let cap = 10_080u32
            .saturating_sub(audio_kbps)
            .saturating_sub(100)
            .min(9_800)
            .min(project.budget.max_video_kbps.max(1));
        let planned = plan
            .per_episode
            .iter()
            .find(|entry| entry.episode == episode.id)
            .map(|entry| entry.video_kbps)
            .unwrap_or(plan.video_kbps);
        let video_kbps = planned.min(cap).max(1);
        // «Copiar» on a DVD-ready MPEG-2: the plan's decision (the encoder
        // checks the GOPs and falls back to encoding).
        let copy = plan
            .per_episode
            .iter()
            .any(|entry| entry.episode == episode.id && entry.stream_copy);
        if !copy {
            log_copy_refused(events, episode).await;
        }
        // Peaks of at least 8 Mb/s when the audio leaves room (the DVD limit
        // is `cap`): with video + 3 Mb/s the encoder stayed 3.7 % under a
        // 3,000 kb/s target and lost quality on hard scenes (QA 1.3.2, `m-132`).
        let maxrate_kbps = dvd_maxrate_kbps(video_kbps, episode_peak_cap(episode, cap));
        let source_interlaced = is_interlaced(probe);
        let interlaced = picture::keeps_interlacing(&episode.filters, source_interlaced);
        let film = film_pulldown && is_film_source(project.disc.standard, probe, source_interlaced);
        let pre_filter = kinodisc_toolchain::chain_after(
            source_colour(
                probe,
                &input,
                kinodisc_dvd::disc_colour(project.disc.standard),
            ),
            picture::picture_filter(
                &episode.filters,
                picture::PictureSource::from_probe(probe),
                picture::PictureTarget {
                    display_aspect: match project.disc.aspect {
                        AspectRatio::SixteenNine => 16.0 / 9.0,
                        _ => 4.0 / 3.0,
                    },
                    // DVD keeps interlaced sources interlaced (Auto does nothing).
                    progressive: !source_interlaced,
                    scale_mode: episode.scale_mode,
                },
            ),
        );
        let target_profile = format!(
            "dvd:{:?}:{:?}:{:?}:{:?}{}{}{}",
            plan.profile,
            project.disc.standard,
            project.disc.aspect,
            episode.scale_mode,
            if silent {
                silent_dvd_profile(&audio_tracks)
            } else {
                String::new()
            },
            first_pass_profile(project),
            if copy {
                ":copy"
            } else if film {
                ":film24"
            } else {
                ""
            }
        );
        let key_parts = if cache.is_some() {
            let source_fingerprint = source_fingerprint_for_asset(&input, asset).await?;
            let audio_hash = audio_params_hash(&Episode {
                audio: reconciled_audio.clone(),
                ..episode.clone()
            });
            Some(DvdKeyParts {
                source_fingerprint,
                audio_hash,
                subtitles_hash: subtitle_inputs_hash(episode, project_dir),
                trim_in_ms: episode.trim_start_ms.unwrap_or(0),
                trim_out_ms: episode.trim_end_ms.unwrap_or(duration),
                fps,
                scale_mode: episode.scale_mode,
                profile: format!("{:?}", plan.profile),
                gop_frames: gop_for(project.disc.standard),
                interlaced,
                top_field_first: is_top_field_first(probe),
                standard: project.disc.standard,
                aspect: project.disc.aspect,
                picture: pre_filter.clone(),
                target_profile,
                cap: episode_peak_cap(episode, cap),
            })
        } else {
            None
        };
        let request = EncodeRequest {
            input,
            output_dir: output.join("episodes"),
            stem: format!("episode-{:02}", episode.number),
            video: VideoEncodeConfig {
                video_kbps,
                maxrate_kbps,
                profile: plan.profile,
                standard: project.disc.standard,
                aspect: project.disc.aspect,
                gop_frames: gop_for(project.disc.standard),
                b_frames: 2,
                interlaced,
                top_field_first: is_top_field_first(probe),
                scale_mode: episode.scale_mode,
                pre_filter: pre_filter.clone(),
                full_first_pass: full_first_pass(project),
                film_pulldown: film,
            },
            audio_tracks,
            trim: episode.trim,
            trim_start_ms: episode.trim_start_ms,
            trim_end_ms: episode.trim_end_ms,
            fps,
            passlog: output
                .join("episodes")
                .join(format!("episode-{:02}.passlog", episode.number)),
        };
        prepared.push(PreparedEpisode {
            index,
            episode,
            request,
            duration,
            fps,
            cache_key: None,
            cached: None,
            key_parts,
            planned: video_kbps,
            cap,
            audio_kbps,
            copy,
        });
    }

    // Disc-wide split (`fill`): every episode's first pass, then the room
    // of the disc shared by measured complexity, then the final passes in
    // disc order, each finished episode's real size correcting the rest.
    let jobs = encode_concurrency(encoder.cpu);
    let mux_factor = project.budget.mux_factor();
    let rateless: Vec<Option<String>> = prepared
        .iter()
        .map(|item| {
            item.key_parts
                .as_ref()
                .map(|parts| dvd_episode_key(parts, 0).map(|key| key.cache_id()))
                .transpose()
        })
        .collect::<Result<_, _>>()?;
    let memory_path = cache.as_ref().map(|store| {
        fill::memory_path(
            &cache_root(store),
            &disc_fill_key("dvd", project, &rateless),
        )
    });
    let mut memory = memory_path
        .as_deref()
        .map(fill::load_memory)
        .unwrap_or_default();
    // Episodes finished by an earlier render of this disc (an interrupted
    // one, or one before a menu change) are found at the rate it chose, or
    // at the planned rate (renders before 1.3.7).
    for (position, item) in prepared.iter_mut().enumerate() {
        let (Some(store), Some(parts)) = (cache.as_ref(), item.key_parts.as_ref()) else {
            continue;
        };
        let mut tries = Vec::new();
        if let Some(kbps) = rateless[position]
            .as_ref()
            .and_then(|id| memory.kbps.get(&format!("{id}#{position}")))
        {
            tries.push(*kbps);
        }
        if !tries.contains(&item.planned) {
            tries.push(item.planned);
        }
        for kbps in tries {
            let key = dvd_episode_key(parts, kbps)?;
            if let Some(path) = lookup_cached(store, &key, events).await {
                reused_episodes += 1;
                log(
                    events,
                    format!(
                        "«{}»: ya estaba codificado en un render anterior; se reutiliza.",
                        item.episode.title
                    ),
                )
                .await;
                set_dvd_rate(
                    &mut item.request,
                    kbps,
                    episode_peak_cap(item.episode, item.cap),
                );
                item.cache_key = Some(key);
                item.cached = Some(path);
                break;
            }
        }
    }
    let subtitle_bytes = |item: &PreparedEpisode<'_>| -> f64 {
        dvd_subtitle_reserve_bytes(item.episode, item.duration, project_dir) as f64
    };
    let entries: Vec<FillEntry> = prepared
        .iter()
        .map(|item| {
            let duration = item.duration as f64;
            // A copied video has its own size: a fixed entry at its rate.
            let (min_kbps, max_kbps, video_fixed, bytes_per_kbps) = if item.copy {
                let video = f64::from(item.planned) * duration / 8.0 * mux_factor;
                (item.planned, item.planned, video, 0.0)
            } else if has_fixed_rate(item.episode) {
                (item.planned, item.planned, 0.0, duration / 8.0 * mux_factor)
            } else {
                (
                    (item.planned / 2).clamp(1, item.cap),
                    item.cap,
                    0.0,
                    duration / 8.0 * mux_factor,
                )
            };
            FillEntry {
                duration_ms: item.duration,
                weight: item.episode.encoding_priority.weight(),
                complexity: None,
                min_kbps,
                max_kbps,
                fixed_bytes: f64::from(item.audio_kbps) * duration / 8.0 * mux_factor
                    + subtitle_bytes(item)
                    + video_fixed,
                bytes_per_kbps,
                state: match &item.cached {
                    Some(path) => FillState::Done {
                        bytes: file_len(path) + subtitle_bytes(item) as u64,
                        predicted: None,
                    },
                    None => FillState::Pending,
                },
            }
        })
        .collect();

    let shared = Arc::new(std::sync::Mutex::new(vec![0.0f64; total]));
    for item in prepared.iter().filter(|item| item.cached.is_some()) {
        if let Ok(mut fractions) = shared.lock() {
            fractions[item.index] = 1.0;
        }
    }
    let pending: Vec<usize> = prepared
        .iter()
        .enumerate()
        .filter(|(_, item)| item.cached.is_none())
        .map(|(position, _)| position)
        .collect();
    if jobs > 1 && pending.len() > 1 {
        log(
            events,
            format!(
                "Codificando {} episodios de a {} a la vez.",
                pending.len(),
                jobs.min(pending.len())
            ),
        )
        .await;
    } else if encoder.cpu == CpuUsage::Background && !pending.is_empty() {
        log(
            events,
            format!(
                "Codificando {} episodios de a uno, en segundo plano.",
                pending.len()
            ),
        )
        .await;
    }

    // First passes, side by side. A «Copiar» episode copies its video here
    // and checks it against the DVD limits: a refused copy runs its first
    // pass and joins the split like any encoded episode (F-870).
    let permits = Arc::new(tokio::sync::Semaphore::new(jobs));
    let mut set = tokio::task::JoinSet::new();
    for position in pending.iter().copied() {
        let item = &prepared[position];
        let encoder = encoder.clone();
        let request = item.request.clone();
        let events = events.clone();
        let shared = Arc::clone(&shared);
        let permits = Arc::clone(&permits);
        let (index, duration, title) = (item.index, item.duration, item.episode.title.clone());
        let copy = item.copy;
        set.spawn(async move {
            let _permit = permits
                .acquire_owned()
                .await
                .map_err(|error| RenderError::Encode(error.to_string()))?;
            if copy {
                log(
                    &events,
                    format!(
                        "Comprobando si el vídeo del episodio {}/{} se puede copiar sin recodificar: {}",
                        index + 1,
                        total,
                        title
                    ),
                )
                .await;
                match dvd_copy_video_with_progress(
                    &encoder,
                    &request,
                    duration,
                    &events,
                    index,
                    total,
                    Arc::clone(&shared),
                )
                .await?
                {
                    None => {
                        log(&events, format!("«{title}»: copiado sin recodificar.")).await;
                        return Ok::<_, RenderError>((position, None));
                    }
                    Some(reason) => {
                        log(
                            &events,
                            format!("«{title}»: no se puede copiar sin recodificar porque {reason}; se codifica."),
                        )
                        .await;
                    }
                }
            }
            log(
                &events,
                format!(
                    "Analizando episodio {}/{} (primera pasada): {}",
                    index + 1,
                    total,
                    title
                ),
            )
            .await;
            let report = dvd_first_pass_with_progress(
                &encoder,
                &request,
                duration,
                &events,
                index,
                total,
                Some(shared),
            )
            .await?;
            Ok::<_, RenderError>((position, Some(report)))
        });
    }
    let mut controller = FillController::new(0, entries, jobs.min(pending.len()).max(1));
    let mut reports: HashMap<usize, kinodisc_dvd::FirstPassReport> = HashMap::new();
    while let Some(joined) = set.join_next().await {
        let (position, report) = joined
            .map_err(|error| RenderError::Encode(format!("tarea de codificación: {error}")))??;
        let item = &mut prepared[position];
        let duration = item.duration as f64;
        let audio_and_subtitles =
            f64::from(item.audio_kbps) * duration / 8.0 * mux_factor + subtitle_bytes(item);
        let entry = &mut controller.entries[position];
        let Some(report) = report else {
            // Copied: its real size, not the container estimate (F-871).
            entry.fixed_bytes =
                audio_and_subtitles + file_len(&item.request.video_m2v()) as f64 * mux_factor;
            continue;
        };
        if item.copy {
            // A refused copy is encoded at a rate of its own.
            item.copy = false;
            entry.min_kbps = (item.planned / 2).clamp(1, item.cap);
            entry.max_kbps = item.cap;
            entry.fixed_bytes = audio_and_subtitles;
            entry.bytes_per_kbps = duration / 8.0 * mux_factor;
        }
        entry.complexity = report.complexity;
        // Easy video that the lower quantiser floor still could not spend:
        // more bits would not be used, so the episode is capped near what it
        // spent and its room goes to the others.
        if let Some(spent) = report.spent_kbps.filter(|_| report.low_floor) {
            if spent < 0.97 * f64::from(report.pass1_kbps) {
                entry.max_kbps = ((spent * 1.03) as u32).clamp(entry.min_kbps, entry.max_kbps);
            }
        }
        reports.insert(position, report);
    }

    // The menus are encoded meanwhile; their real size leaves the room.
    let menus_bytes = menus_ready.await.unwrap_or(plan.menus_bytes);
    let aim = project.budget.fill_bytes(plan.capacity_bytes);
    let reserve = menus_bytes
        .saturating_add(intro_bytes)
        .saturating_add(DVD_STRUCTURE_BYTES)
        .saturating_add(DVD_STRUCTURE_BYTES_PER_TITLE * prepared.len() as u64);
    controller.target_bytes = aim.saturating_sub(reserve);

    // Final passes in disc order; each start takes its share of what is left.
    let mut set = tokio::task::JoinSet::new();
    let mut queue = pending.iter().copied();
    let mut running = 0usize;
    let mut encoded_by_position: HashMap<usize, EncodeOutputs> = HashMap::new();
    loop {
        while running < jobs {
            let Some(position) = queue.next() else {
                break;
            };
            let item = &mut prepared[position];
            let kbps = if item.copy {
                item.planned
            } else {
                controller.allocation()[position].max(1)
            };
            controller.start(position, kbps);
            set_dvd_rate(
                &mut item.request,
                kbps,
                episode_peak_cap(item.episode, item.cap),
            );
            item.cache_key = item
                .key_parts
                .as_ref()
                .map(|parts| dvd_episode_key(parts, kbps))
                .transpose()?;
            let encoder = encoder.clone();
            let request = item.request.clone();
            let events = events.clone();
            let shared = Arc::clone(&shared);
            let copy = item.copy;
            let report = reports.get(&position).copied();
            if report.is_none() && !copy {
                return Err(RenderError::Encode(
                    "episodio sin primera pasada".to_string(),
                ));
            }
            let (index, duration, title) = (item.index, item.duration, item.episode.title.clone());
            log(
                &events,
                if copy {
                    format!(
                        "Audio del episodio {}/{} con su vídeo copiado: {}",
                        index + 1,
                        total,
                        title
                    )
                } else {
                    format!(
                        "Codificando episodio {}/{}: {} (hasta {} kbps de vídeo)",
                        index + 1,
                        total,
                        title,
                        kinodisc_plan::grouped(kbps)
                    )
                },
            )
            .await;
            set.spawn(async move {
                let encoded = match report {
                    Some(report) => {
                        dvd_finish_with_progress(
                            &encoder,
                            &request,
                            &report,
                            duration,
                            &events,
                            index,
                            total,
                            Some(shared),
                        )
                        .await?
                    }
                    None => {
                        dvd_copy_finish_with_progress(
                            &encoder, &request, duration, &events, index, total, shared,
                        )
                        .await?
                    }
                };
                Ok::<_, RenderError>((position, encoded))
            });
            running += 1;
        }
        let Some(joined) = set.join_next().await else {
            break;
        };
        running -= 1;
        let (position, encoded) = joined
            .map_err(|error| RenderError::Encode(format!("tarea de codificación: {error}")))??;
        let item = &prepared[position];
        controller.finish(
            position,
            file_len(&encoded.muxed_mpg) + subtitle_bytes(item) as u64,
        );
        if let (Some(path), Some(id)) = (&memory_path, &rateless[position]) {
            memory
                .kbps
                .insert(format!("{id}#{position}"), item.request.video.video_kbps);
            fill::save_memory(path, &memory);
        }
        encoded_by_position.insert(position, encoded);
    }
    if !pending.is_empty() {
        let expected = controller.expected_bytes() as u64 + reserve;
        let capacity = project.disc.capacity.nominal_bytes();
        let percent = kinodisc_domain::decimal(expected as f64 * 100.0 / capacity.max(1) as f64, 2);
        let total = kinodisc_domain::decimal(capacity as f64 / 1e9, 2);
        log(
            events,
            // A short disc in MB, like the HD line (F-1111, F-1119).
            if expected < 1_000_000_000 {
                format!(
                    "Espacio previsto en el disco tras la primera pasada: unos {} MB de {} GB ({} %).",
                    kinodisc_domain::decimal(expected as f64 / 1e6, 1),
                    total,
                    percent
                )
            } else {
                format!(
                    "Espacio previsto en el disco tras la primera pasada: unos {} GB de {} GB ({} %).",
                    kinodisc_domain::decimal(expected as f64 / 1e9, 2),
                    total,
                    percent
                )
            },
        )
        .await;
    }

    let mut used_files: HashSet<PathBuf> = HashSet::new();
    for (position, item) in prepared.iter().enumerate() {
        let (index, episode, duration, fps) = (item.index, item.episode, item.duration, item.fps);
        let cache_key = &item.cache_key;
        let base_mpeg = if let Some(artifact) = &item.cached {
            log(
                events,
                format!(
                    "Episodio {}/{}: reutilizando caché de artefactos {}",
                    index + 1,
                    total,
                    artifact.display()
                ),
            )
            .await;
            artifact.clone()
        } else {
            let encoded = encoded_by_position
                .remove(&position)
                .ok_or_else(|| RenderError::Encode("episodio sin codificar".to_string()))?;
            // Only the muxed program stream is used from here on; the elementary
            // streams and the pass log would double the scratch footprint.
            let _ = std::fs::remove_file(&encoded.video_m2v);
            for ac3 in &encoded.audio_ac3 {
                let _ = std::fs::remove_file(ac3);
            }
            let _ = std::fs::remove_file(encoded.passlog.with_extension("passlog-0.log"));
            if let (Some(store), Some(key)) = (&cache, cache_key) {
                match cached_artifact_path(store, key, "mpg", &encoded.muxed_mpg, duration).await {
                    Ok(path) => path,
                    Err(error) => {
                        warn(
                            events,
                            "W_CACHE_WRITE_FAILED",
                            format!("No se pudo publicar el artefacto en caché: {error}"),
                        )
                        .await;
                        encoded.muxed_mpg.clone()
                    }
                }
            } else {
                encoded.muxed_mpg.clone()
            }
        };
        let episodes_dir = output.join("episodes");
        let base_mpeg = distinct_episode_file(
            base_mpeg,
            &mut used_files,
            &episodes_dir.join(format!("episode-{:02}-own.mpg", episode.number)),
        )?;
        let subtitle_stem = format!("episode-{:02}", episode.number);
        let (path, subtitles) = mux_episode_subtitles(
            SubtitleMuxContext {
                project,
                episode,
                project_dir,
                output_dir: &episodes_dir,
                input_mpeg: &base_mpeg,
                stem: &subtitle_stem,
                ffmpeg: &encoder.ffmpeg,
            },
            events,
        )
        .await?;
        files.push(EpisodeFile {
            episode: episode.id,
            number: episode.number,
            path,
            chapters: episode.chapters.clone(),
            fps,
            // A video without sound still gets its silent AC-3 stream (see
            // `silent_dvd_audio`), so the title declares one track.
            audio: if episode.audio.is_empty() {
                vec![AuthoredAudioTrack {
                    language: "und".to_string(),
                    format: "ac3".to_string(),
                    channels: 2,
                }]
            } else {
                // The title set's channels (`dvd_titleset_channels`): the
                // tracks were encoded with them.
                episode
                    .audio
                    .iter()
                    .enumerate()
                    .map(|(index, track)| AuthoredAudioTrack {
                        language: track.language.clone(),
                        format: "ac3".to_string(),
                        channels: titleset_channels
                            .get(index)
                            .copied()
                            .unwrap_or_else(|| track.encoded_channels()),
                    })
                    .collect()
            },
            subtitles,
        });
        progress(
            events,
            JobStage::EncodeEpisodes,
            (((index + 1) as f64 / total as f64) * 1000.0) as u16,
        )
        .await;
    }
    if reused_episodes > 0 {
        log(
            events,
            format!(
                "Reanudación: {reused_episodes} episodio(s) ya codificados en un render anterior se reutilizaron; solo se codificó lo que faltaba."
            ),
        )
        .await;
    }
    Ok(files)
}

struct PreparedHdEpisode {
    index: usize,
    title: String,
    planned_kbps: u32,
    request: AvchdEncodeRequest,
    duration_ms: u64,
    cache_key: Option<ArtifactKey>,
    cached: Option<PathBuf>,
    key_parts: Option<HdKeyParts>,
    cap: u32,
    video_copy: bool,
    /// A fixed video rate set on the episode: the fill keeps it.
    fixed_rate: bool,
    audio_kbps: u32,
    /// The plan's M2TS estimate (copied episodes keep their size).
    plan_bytes: u64,
    weight: f64,
}

#[derive(Debug, Clone)]
struct HdKeyParts {
    source_fingerprint: String,
    audio_hash: String,
    subtitles_hash: String,
    trim_in_ms: u64,
    trim_out_ms: u64,
    fps: FrameRate,
    scale_mode: VideoScaleMode,
    maxrate_kbps: u32,
    profile: String,
    gop_frames: u16,
    interlaced: bool,
    resolution: String,
    standard: TvStandard,
    aspect: AspectRatio,
    picture: Option<String>,
    target_profile: String,
}

/// The cache key of an AVCHD/Blu-ray episode at `video_kbps` (0: without
/// the rate).
fn hd_episode_key(parts: &HdKeyParts, video_kbps: u32) -> Result<ArtifactKey, RenderError> {
    let inputs_hash = canonical_hash(&EpisodeRenderInputs {
        kind: "avchd",
        source_fingerprint: &parts.source_fingerprint,
        trim_in_ms: parts.trim_in_ms,
        trim_out_ms: parts.trim_out_ms,
        target_bitrate: video_kbps,
        audio_params_hash: &parts.audio_hash,
        fps_num: parts.fps.num,
        fps_den: parts.fps.den,
        scale_mode: parts.scale_mode,
        video_kbps,
        maxrate_kbps: parts.maxrate_kbps,
        profile: parts.profile.clone(),
        gop_frames: parts.gop_frames,
        b_frames: 3,
        b_strategy: 2,
        interlaced: parts.interlaced,
        top_field_first: true,
        dc_precision: 8,
        resolution: Some(parts.resolution.clone()),
        standard: parts.standard,
        aspect: parts.aspect,
        subtitles_hash: parts.subtitles_hash.clone(),
        picture: parts.picture.clone(),
    })?;
    Ok(ArtifactKey {
        kind: CacheArtifactKind::Episode,
        source_fingerprint: parts.source_fingerprint.clone(),
        inputs_hash,
        target_profile: parts.target_profile.clone(),
        target_bitrate: video_kbps,
        audio_params_hash: parts.audio_hash.clone(),
        encoder_rev: ENCODER_REV,
        toolchain_hash: toolchain_hash().to_string(),
    })
}

fn set_hd_rate(
    request: &mut AvchdEncodeRequest,
    video_kbps: u32,
    blu_ray: bool,
    config: &kinodisc_domain::AvchdVideoConfig,
) {
    request.video_kbps = video_kbps;
    request.maxrate_kbps = if blu_ray {
        config
            .vbv_maxrate_kbps
            .min(kinodisc_avchd::BLURAY_MAX_VIDEO_KBPS)
            .max(video_kbps)
    } else {
        kinodisc_avchd::AVCHD_MAX_VIDEO_KBPS
    };
}

struct PreparedEpisode<'a> {
    index: usize,
    episode: &'a Episode,
    request: EncodeRequest,
    duration: u64,
    fps: FrameRate,
    cache_key: Option<ArtifactKey>,
    cached: Option<PathBuf>,
    /// What the cache key is made of, but the rate (`dvd_episode_key`).
    key_parts: Option<DvdKeyParts>,
    /// Video kb/s of the plan (the first pass runs at it).
    planned: u32,
    /// Most video kb/s the DVD allows next to this episode's audio.
    cap: u32,
    audio_kbps: u32,
    /// The MPEG-2 goes on the disc as it is («Copiar», plan `stream_copy`).
    copy: bool,
}

/// Subtitle packs of a track whose cues cannot be counted (embedded text):
/// dialogue has a cue every 2 to 4 s.
const SUBTITLE_RESERVE_KBPS: u32 = 10;
/// Subtitle packs per cue of a text file: 74 short cues took about 0.3 MB
/// (4 KB each, QA `iso-137e`); two-line dialogue cues are larger.
const SUBTITLE_BYTES_PER_CUE: u64 = 6 * 1024;

/// What an episode's DVD subtitle tracks will add: counted from the cues of
/// its `.srt`/`.ass` files, or by rate when the file cannot be read.
fn dvd_subtitle_reserve_bytes(episode: &Episode, duration_ms: u64, project_dir: &Path) -> u64 {
    episode
        .subtitles
        .iter()
        .map(|track| {
            let cues = track
                .source_path
                .as_deref()
                .and_then(|path| {
                    std::fs::read_to_string(resolve_project_path(project_dir, path)).ok()
                })
                .map(|text| {
                    text.lines()
                        .filter(|line| line.contains("-->") || line.starts_with("Dialogue:"))
                        .count() as u64
                });
            match cues {
                Some(cues) => cues * SUBTITLE_BYTES_PER_CUE + 64 * 1024,
                None => u64::from(SUBTITLE_RESERVE_KBPS) * duration_ms / 8,
            }
        })
        .sum()
}
/// IFO, BUP and the file system of a DVD: 0.82 MB measured on a 12-title
/// disc (QA `iso-137e`); reserved with room.
const DVD_STRUCTURE_BYTES: u64 = 2 * 1024 * 1024;
const DVD_STRUCTURE_BYTES_PER_TITLE: u64 = 64 * 1024;

/// Below this video rate «Automático» encodes HD on x264 instead of the
/// graphics card (F-966): in QA m-139c the card's encoder (AMD) landed
/// -8.6 % to +66.5 % off the asked rate at 1000-2000 kb/s and about -6 % at
/// 3500 kb/s and above; x264 in two passes stayed within -0.6 %/+0.3 %.
const HARDWARE_MIN_KBPS: u32 = 3_500;

/// «Automático» uses the graphics card only when the plan fills at most this
/// much of the disc: it overshot fixed rates by up to 7.5 % (QA fix-139a).
const HARDWARE_MAX_FILL_PPM: u32 = 900_000;

#[derive(Debug, Clone)]
struct DvdKeyParts {
    source_fingerprint: String,
    audio_hash: String,
    subtitles_hash: String,
    trim_in_ms: u64,
    trim_out_ms: u64,
    fps: FrameRate,
    scale_mode: VideoScaleMode,
    profile: String,
    gop_frames: u16,
    interlaced: bool,
    top_field_first: bool,
    standard: TvStandard,
    aspect: AspectRatio,
    picture: Option<String>,
    target_profile: String,
    cap: u32,
}

/// The cache key of a DVD episode encoded at `video_kbps` (0: the same key
/// without the rate, to recognise the episode across rates).
fn dvd_episode_key(parts: &DvdKeyParts, video_kbps: u32) -> Result<ArtifactKey, RenderError> {
    let maxrate_kbps = if video_kbps == 0 {
        0
    } else {
        dvd_maxrate_kbps(video_kbps, parts.cap)
    };
    let inputs_hash = canonical_hash(&EpisodeRenderInputs {
        kind: "dvd",
        source_fingerprint: &parts.source_fingerprint,
        trim_in_ms: parts.trim_in_ms,
        trim_out_ms: parts.trim_out_ms,
        target_bitrate: video_kbps,
        audio_params_hash: &parts.audio_hash,
        fps_num: parts.fps.num,
        fps_den: parts.fps.den,
        scale_mode: parts.scale_mode,
        video_kbps,
        maxrate_kbps,
        profile: parts.profile.clone(),
        gop_frames: parts.gop_frames,
        b_frames: 2,
        b_strategy: 2,
        interlaced: parts.interlaced,
        top_field_first: parts.top_field_first,
        dc_precision: if video_kbps == 0 {
            0
        } else {
            dc_precision_for_kbps(video_kbps)
        },
        resolution: None,
        standard: parts.standard,
        aspect: parts.aspect,
        subtitles_hash: parts.subtitles_hash.clone(),
        picture: parts.picture.clone(),
    })?;
    Ok(ArtifactKey {
        kind: CacheArtifactKind::Episode,
        source_fingerprint: parts.source_fingerprint.clone(),
        inputs_hash,
        target_profile: parts.target_profile.clone(),
        target_bitrate: video_kbps,
        audio_params_hash: parts.audio_hash.clone(),
        encoder_rev: ENCODER_REV,
        toolchain_hash: toolchain_hash().to_string(),
    })
}

fn set_dvd_rate(request: &mut EncodeRequest, video_kbps: u32, cap: u32) {
    request.video.video_kbps = video_kbps;
    request.video.maxrate_kbps = dvd_maxrate_kbps(video_kbps, cap);
}

/// Folder of the artifact cache (the split's memory lives next to it).
fn cache_root(store: &Store) -> PathBuf {
    store
        .path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// One name per disc for the split's memory: the mode, the disc and its
/// episodes without their rates, in order.
fn disc_fill_key(kind: &str, project: &Project, rateless: &[Option<String>]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(project.disc.capacity.label().as_bytes());
    for id in rateless {
        hasher.update(b"|");
        hasher.update(id.as_deref().unwrap_or("-").as_bytes());
    }
    hex::encode(hasher.finalize())
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

/// A finished artifact in the cache, or `None` (stale and unreadable
/// entries are reported, as before).
async fn lookup_cached(store: &Store, key: &ArtifactKey, events: &EventSink) -> Option<PathBuf> {
    match store.lookup_artifact(key) {
        CacheLookup::Hit(artifact) if Path::new(&artifact.artifact_path).is_file() => {
            Some(PathBuf::from(artifact.artifact_path))
        }
        CacheLookup::Hit(_) | CacheLookup::Miss => None,
        CacheLookup::Stale(reason) => {
            warn(
                events,
                "W_CACHE_STALE",
                format!("La caché de artefactos quedó obsoleta: {reason}"),
            )
            .await;
            None
        }
        CacheLookup::Error(error) => {
            warn(
                events,
                "W_CACHE_READ_FAILED",
                format!("No se pudo leer la caché de artefactos: {error}"),
            )
            .await;
            None
        }
    }
}

/// DVD episodes encoded at the same time (MPEG-2 two pass uses ~3-4
/// threads): one in the background, a quarter of the threads (1-3) when
/// balanced, a third (1-4) at full use. KINODISC_ENCODE_JOBS overrides.
fn encode_concurrency(cpu: CpuUsage) -> usize {
    if let Some(jobs) = encode_jobs_override() {
        return jobs;
    }
    dvd_jobs_for(cpu, CpuUsage::logical_cores())
}

fn encode_jobs_override() -> Option<usize> {
    kinodisc_toolchain::legacy::env_var("KINODISC_ENCODE_JOBS")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .map(|value| value.clamp(1, 8))
}

fn dvd_jobs_for(cpu: CpuUsage, cores: usize) -> usize {
    match cpu {
        CpuUsage::Background => 1,
        CpuUsage::Balanced => (cores / 4).clamp(1, 3),
        CpuUsage::Full => (cores / 3).clamp(1, 4),
    }
}

/// AVCHD/Blu-ray episodes encoded at the same time. One x264 on 480i/576i
/// keeps only about half of a 12-thread CPU busy (few macroblock rows to
/// share, interlaced coding, single-threaded decode and scaling), so SD runs
/// two at a time from 8 threads up. 1080 x264 already fills the CPU; a GPU
/// encoder works alone. KINODISC_ENCODE_JOBS overrides.
fn hd_encode_concurrency(cpu: CpuUsage, standard_definition: bool, hardware: bool) -> usize {
    if let Some(jobs) = encode_jobs_override() {
        return jobs;
    }
    hd_jobs_for(
        cpu,
        CpuUsage::logical_cores(),
        standard_definition,
        hardware,
    )
}

fn hd_jobs_for(cpu: CpuUsage, cores: usize, standard_definition: bool, hardware: bool) -> usize {
    if hardware {
        return 1;
    }
    match (cpu, standard_definition) {
        (CpuUsage::Background, _) => 1,
        (CpuUsage::Balanced, true) if cores >= 8 => 2,
        (CpuUsage::Balanced, _) => 1,
        (CpuUsage::Full, true) => (cores / 4).clamp(1, 4),
        (CpuUsage::Full, false) if cores >= 8 => 2,
        (CpuUsage::Full, false) => 1,
    }
}

fn build_motion_buttons(
    project: &Project,
    project_dir: &Path,
    menu: &kinodisc_domain::Menu,
    rects: &[(ButtonId, PixelRect)],
    menu_dir: &Path,
) -> Result<Vec<MotionButtonEncode>, RenderError> {
    let mut buttons = Vec::new();
    for button in &menu.buttons {
        let Some(motion) = &button.motion_preview else {
            continue;
        };
        // A card without a thumbnail is composed still (`composes_motion`):
        // its episode must not play over the title (QA 1.3.0).
        if button.thumbnail.is_none() {
            continue;
        }
        let Some((_, rect)) = rects.iter().find(|(id, _)| *id == button.id) else {
            continue;
        };
        let action_asset = match &button.action {
            ButtonAction::PlayEpisode { episode }
            | ButtonAction::JumpTitleChapter { episode, .. } => project
                .episodes
                .iter()
                .find(|item| item.id == *episode)
                .map(|item| item.video),
            _ => None,
        };
        let thumbnail_asset = button.thumbnail.as_ref().map(|thumbnail| thumbnail.asset);
        let Some(asset_id) =
            [thumbnail_asset, action_asset]
                .into_iter()
                .flatten()
                .find(|asset_id| {
                    project
                        .asset(*asset_id)
                        .is_some_and(|asset| asset.kind == MediaKind::Video)
                })
        else {
            continue;
        };
        let asset = project
            .asset(asset_id)
            .ok_or_else(|| RenderError::Menu("asset de botón animado inexistente".to_string()))?;
        let Some(input) = asset_path(project_dir, asset) else {
            continue;
        };
        let mask_png = if button.shape_mask != ButtonShapeMask::Rectangle {
            let mask = menu_dir.join("masks").join(format!("{}.png", button.id));
            write_button_shape_mask(
                button.shape_mask,
                rect.width() as u32,
                rect.height() as u32,
                &mask,
            )
            .map_err(|error| RenderError::Menu(error.to_string()))?;
            Some(mask)
        } else {
            None
        };
        buttons.push(MotionButtonEncode {
            input,
            mask_png,
            source_start_ms: motion.source_start_ms,
            loop_duration_ms: motion.loop_duration_ms.max(1),
            x: rect.x0,
            y: rect.y0,
            width: rect.width(),
            height: rect.height(),
            shape_mask: button.shape_mask,
            source_colour: asset_source_colour(
                project_dir,
                asset,
                kinodisc_dvd::disc_colour(project.disc.standard),
            ),
        });
    }
    Ok(buttons)
}

async fn render_menus(
    project: &Project,
    project_dir: &Path,
    output: &Path,
    encoder: &DvdEncoder,
    events: &EventSink,
    composited_backgrounds: Option<&Path>,
) -> Result<Vec<RenderedMenu>, RenderError> {
    let mut rendered = Vec::with_capacity(project.menus.len());
    let total = project.menus.len().max(1);
    let cache = match Store::open_default() {
        Ok(store) => Some(store),
        Err(error) => {
            warn(
                events,
                "W_CACHE_DISABLED",
                format!("La caché de menús está desactivada: {error}"),
            )
            .await;
            None
        }
    };
    for (index, menu) in project.menus.iter().enumerate() {
        // One step per menu: scene menus take a while each and report no
        // encoder progress of their own, so the bar would sit still.
        progress(
            events,
            JobStage::EncodeMenus,
            (index * 1000 / project.menus.len().max(1)) as u16,
        )
        .await;
        let menu_dir = output.join("menus").join(menu.id.to_string());
        let composited = composited_backgrounds
            .map(|directory| directory.join(format!("{}.png", menu.id)))
            .filter(|path| path.is_file());
        let is_composited = composited.is_some();
        let background_source = if let Some(composited) = composited {
            log(
                events,
                format!(
                    "Usando composición del editor para el menú «{}».",
                    menu.name
                ),
            )
            .await;
            composited
        } else {
            let background_asset = match &menu.background {
                MenuBackground::Static { asset } => *asset,
                MenuBackground::VideoLoop { asset, .. } => *asset,
            };
            let background = project
                .asset(background_asset)
                .ok_or_else(|| RenderError::Menu("fondo de menú inexistente".to_string()))?;
            let background_source = asset_path(project_dir, background)
                .ok_or_else(|| RenderError::Menu("ruta de fondo inválida".to_string()))?;
            // Un proyecto recién creado aún no tiene un PNG de fondo en disco.
            // Se usa el mismo color base que el lienzo del editor para que el
            // render no dependa de elegir una imagen antes de probar.
            let video_background = matches!(menu.background, MenuBackground::VideoLoop { .. });
            if background_source.is_file() && !video_background {
                background_source
            } else {
                let fallback = menu_dir.join("background_fallback.png");
                write_placeholder_background(
                    &fallback,
                    menu.canvas.width as u32,
                    menu.canvas.height as u32,
                )?;
                log(
                    events,
                    format!(
                        "Fondo del menú «{}» no encontrado; se usa color base.",
                        menu.name
                    ),
                )
                .await;
                fallback
            }
        };
        log(
            events,
            format!(
                "Compilando menú {}/{}: {} (spumux)",
                index + 1,
                total,
                menu.name
            ),
        )
        .await;
        let rects = menu
            .normalized_button_rects()
            .map_err(|error| RenderError::Menu(error.to_string()))?;
        let compiled: Vec<CompiledButton> = rects
            .iter()
            .map(|(id, rect)| {
                let button = menu
                    .buttons
                    .iter()
                    .find(|button| button.id == *id)
                    .ok_or_else(|| {
                        RenderError::Menu(format!("botón normalizado inexistente: {id}"))
                    })?;
                Ok(CompiledButton {
                    id: *id,
                    name: button.name.clone(),
                    rect: *rect,
                    style_kind: button.style_kind,
                    shape_mask: button.shape_mask,
                })
            })
            .collect::<Result<Vec<_>, RenderError>>()?;
        let motion_buttons = build_motion_buttons(project, project_dir, menu, &rects, &menu_dir)?;
        let navigation = menu.navigation(None);
        if navigation.has_errors() {
            return Err(RenderError::Menu(
                "la navegación del menú contiene errores".to_string(),
            ));
        }
        let layers = generate_menu_layers(&MenuLayerRequest {
            canvas: menu.canvas,
            background_source: background_source.clone(),
            buttons: compiled.clone(),
            palette: menu.subpicture.palette,
            // La composición del editor ya incluye el ajuste, el oscurecido y el
            // desenfoque del fondo. Volver a aplicarlos duplicaría el efecto y
            // recortaría los textos y miniaturas ya rasterizados.
            scale_mode: if is_composited {
                MenuScaleMode::Stretch
            } else {
                menu.scale_mode
            },
            dim_percent: if is_composited { 0 } else { menu.dim_percent },
            blur_px: if is_composited { 0 } else { menu.blur_px },
            output_dir: menu_dir.join("layers"),
        })
        .map_err(|error| RenderError::Menu(error.to_string()))?;
        let request = MenuCompileRequest {
            menu_id: menu.id,
            canvas: menu.canvas,
            background_png: layers.background_png.clone(),
            highlight_png: layers.highlight_png.clone(),
            select_png: layers.select_png.clone(),
            buttons: compiled,
            force: menu.subpicture.force,
            subpicture_start_ms: menu
                .transition
                .as_ref()
                .map(|transition| transition.duration_ms)
                .unwrap_or(0),
        };
        let xml_path = output.join("xml").join(format!("spumux-{}.xml", menu.id));
        write_spumux_xml(&request, &navigation, &xml_path)
            .map_err(|error| RenderError::Menu(error.to_string()))?;

        let audio_ac3 = if let Some(menu_audio) = &menu.audio {
            let asset = project
                .asset(menu_audio.asset)
                .ok_or_else(|| RenderError::Menu("audio de menú inexistente".to_string()))?;
            let input = asset_path(project_dir, asset)
                .ok_or_else(|| RenderError::Menu("ruta de audio inválida".to_string()))?;
            let audio_path = menu_dir.join("menu.ac3");
            encode_menu_audio(
                &input,
                &audio_path,
                menu.timing.duration_ms,
                menu_audio,
                menu.motion_config.as_ref(),
            )
            .await?;
            Some(audio_path)
        } else {
            None
        };

        let mut base_mpeg = menu_dir.join("menu_base.mpg");
        let video_background = matches!(menu.background, MenuBackground::VideoLoop { .. });
        let mut labels_overlay = composited_backgrounds
            .map(|directory| directory.join(format!("labels-{}.png", menu.id)))
            .filter(|path| path.is_file());
        // The CLI does not rasterize Konva text layers. A transparent overlay
        // still lets the motion encoder composite video backgrounds and
        // moving thumbnails; the subtitle masks provide the button artwork.
        if labels_overlay.is_none()
            && (menu.motion_config.is_some() || video_background || menu.transition.is_some())
        {
            let fallback = menu_dir.join("labels-transparent.png");
            write_transparent_overlay(
                &fallback,
                menu.canvas.width as u32,
                menu.canvas.height as u32,
            )?;
            labels_overlay = Some(fallback);
        }
        let has_transition = menu.transition.is_some();
        let animated = has_transition
            || ((menu.motion_config.is_some() || video_background)
                && (video_background || !motion_buttons.is_empty()));
        let menu_video_kbps = if animated { 6_000 } else { 5_000 };
        let cache_key = if cache.is_some() {
            let inputs_hash = menu_inputs_hash(project, menu, composited_backgrounds)?;
            Some(ArtifactKey {
                kind: CacheArtifactKind::MenuVideo,
                source_fingerprint: format!("fp2:menu:{inputs_hash}"),
                inputs_hash,
                target_profile: format!(
                    "menu:{:?}:{}x{}:{:.3}:{}",
                    project.disc.standard,
                    menu.canvas.width,
                    menu.canvas.height,
                    menu.timing.duration_ms as f64 / 1000.0,
                    menu_video_kbps
                ),
                target_bitrate: menu_video_kbps,
                audio_params_hash: menu_audio_sha(project, menu).unwrap_or_default(),
                encoder_rev: ENCODER_REV,
                toolchain_hash: toolchain_hash().to_string(),
            })
        } else {
            None
        };
        let mut cache_hit = false;
        if let (Some(store), Some(key)) = (&cache, &cache_key) {
            match store.lookup_artifact(key) {
                CacheLookup::Hit(artifact) if Path::new(&artifact.artifact_path).is_file() => {
                    log(
                        events,
                        format!(
                            "Menú {}/{}: reutilizando caché {}",
                            index + 1,
                            total,
                            artifact.artifact_path
                        ),
                    )
                    .await;
                    let local = menu_dir.join("menu_base.mpg");
                    match materialize_cached_artifact(Path::new(&artifact.artifact_path), &local)
                        .await
                    {
                        Ok(path) => base_mpeg = path,
                        Err(error) => {
                            warn(
                                events,
                                "W_CACHE_MATERIALIZE_FAILED",
                                format!(
                                    "No se pudo materializar el menú cacheado; se usa el blob: {error}"
                                ),
                            )
                            .await;
                            base_mpeg = PathBuf::from(artifact.artifact_path);
                        }
                    }
                    cache_hit = true;
                }
                CacheLookup::Stale(reason) => {
                    warn(
                        events,
                        "W_CACHE_STALE",
                        format!("La caché del menú quedó obsoleta: {reason}"),
                    )
                    .await;
                }
                CacheLookup::Error(error) => {
                    warn(
                        events,
                        "W_CACHE_READ_FAILED",
                        format!("No se pudo leer la caché del menú: {error}"),
                    )
                    .await;
                }
                CacheLookup::Hit(_) | CacheLookup::Miss => {}
            }
        }
        if !cache_hit {
            if animated {
                let labels_overlay = labels_overlay.ok_or_else(|| {
                    RenderError::Menu(
                        "no se pudo generar la capa de etiquetas del menú animado".to_string(),
                    )
                })?;
                let (motion_background, background_is_video, background_colour) = match &menu
                    .background
                {
                    MenuBackground::VideoLoop { asset, .. } => {
                        let background_asset = project.asset(*asset).ok_or_else(|| {
                            RenderError::Menu("fondo de vídeo inexistente".to_string())
                        })?;
                        let path = asset_path(project_dir, background_asset).ok_or_else(|| {
                            RenderError::Menu("ruta de fondo de vídeo inválida".to_string())
                        })?;
                        let colour = source_colour(
                            &background_asset.probe,
                            &path,
                            kinodisc_dvd::disc_colour(project.disc.standard),
                        );
                        (path, true, colour)
                    }
                    MenuBackground::Static { .. } => (background_source.clone(), false, None),
                };
                log(
                    events,
                    format!(
                        "Menú animado {}/{}: {} ({} de vídeo)",
                        index + 1,
                        total,
                        menu.name,
                        kinodisc_domain::count(motion_buttons.len(), "botón", "botones")
                    ),
                )
                .await;
                encode_motion_menu_with_progress(
                    encoder,
                    &MotionMenuEncodeRequest {
                        background: motion_background,
                        background_is_video,
                        background_colour,
                        labels_overlay,
                        buttons: motion_buttons,
                        audio_ac3: audio_ac3.clone(),
                        output_mpg: base_mpeg.clone(),
                        duration_ms: menu.timing.duration_ms.max(1),
                        standard: project.disc.standard,
                        aspect: project.disc.aspect,
                        fps: project.disc.standard.frame_rate(),
                        video_kbps: 6_000,
                        maxrate_kbps: 8_000,
                        dim_percent: if background_is_video {
                            menu.dim_percent
                        } else {
                            0
                        },
                        blur_px: if background_is_video { menu.blur_px } else { 0 },
                        scale_mode: if background_is_video {
                            menu.scale_mode
                        } else {
                            MenuScaleMode::Stretch
                        },
                        transition: menu.transition.as_ref().and_then(|transition| {
                            project
                                .asset(transition.asset)
                                .and_then(|asset| asset_path(project_dir, asset))
                                .filter(|path| path.is_file())
                                .map(|input| kinodisc_dvd::MotionMenuTransition {
                                    input,
                                    duration_ms: transition.duration_ms.max(1),
                                    easing: transition.easing,
                                    source_colour: project.asset(transition.asset).and_then(
                                        |asset| {
                                            asset_source_colour(
                                                project_dir,
                                                asset,
                                                kinodisc_dvd::disc_colour(project.disc.standard),
                                            )
                                        },
                                    ),
                                })
                        }),
                    },
                    menu.timing.duration_ms.max(1),
                    events,
                    index,
                    total,
                )
                .await?;
            } else {
                if menu.motion_config.is_some() && labels_overlay.is_none() {
                    log(
                        events,
                        format!(
                            "Menú «{}»: falta labels-<id>.png; se renderiza estático.",
                            menu.name
                        ),
                    )
                    .await;
                }
                encode_menu_with_progress(
                    encoder,
                    &MenuEncodeRequest {
                        background_png: layers.background_png,
                        audio_ac3,
                        output_mpg: base_mpeg.clone(),
                        duration_ms: menu.timing.duration_ms.max(1),
                        standard: project.disc.standard,
                        aspect: project.disc.aspect,
                        video_kbps: 5_000,
                        maxrate_kbps: 8_000,
                        fps: project.disc.standard.frame_rate(),
                    },
                    menu.timing.duration_ms.max(1),
                    events,
                    index,
                    total,
                )
                .await?;
            }
            if let (Some(store), Some(key)) = (&cache, &cache_key) {
                match cached_artifact_path(
                    store,
                    key,
                    "mpg",
                    &base_mpeg,
                    menu.timing.duration_ms.max(1),
                )
                .await
                {
                    Ok(path) => base_mpeg = path,
                    Err(error) => {
                        warn(
                            events,
                            "W_CACHE_WRITE_FAILED",
                            format!("No se pudo publicar el menú en caché: {error}"),
                        )
                        .await;
                    }
                }
            }
        }

        let sub_mpeg = menu_dir.join("menu_sub.mpg");
        Spumux::default()
            .with_video_format(dvd_video_format(project.disc.standard))
            .mux(&xml_path, &base_mpeg, &sub_mpeg)
            .await
            .map_err(|error| RenderError::Menu(error.to_string()))?;

        rendered.push(RenderedMenu {
            menu_id: menu.id,
            placement: menu.placement,
            role: menu.role,
            mpeg: sub_mpeg,
            buttons: menu
                .buttons
                .iter()
                .enumerate()
                .map(|(index, button)| AuthoredButton {
                    name: format!("b{}", index + 1),
                    action: button.action.clone(),
                })
                .collect(),
        });
        progress(
            events,
            JobStage::EncodeMenus,
            (((index + 1) as f64 / total as f64) * 1000.0) as u16,
        )
        .await;
    }
    Ok(rendered)
}

fn eta_for(out_time_us: u64, duration_ms: u64, speed_x: Option<f32>) -> Option<u64> {
    let speed = speed_x.filter(|speed| *speed > 0.01)? as f64;
    let processed = out_time_us as f64 / 1_000_000.0;
    let remaining = (duration_ms as f64 / 1000.0 - processed).max(0.0);
    Some((remaining / speed).ceil() as u64)
}

/// Sends an episode's encode progress (DVD passes) as the job's combined
/// figure; the sender goes to the encoder, the handle ends with it.
fn dvd_progress_forwarder(
    events: &EventSink,
    duration_ms: u64,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> (mpsc::Sender<EncodeProgress>, tokio::task::JoinHandle<()>) {
    let (sender, mut receiver) = mpsc::channel::<EncodeProgress>(64);
    let event_sink = events.clone();
    let duration = duration_ms.max(1) as f64;
    let forward = tokio::spawn(async move {
        while let Some(progress) = receiver.recv().await {
            let (base, span) = match progress.stage {
                "pass1" => (0.0, 0.4),
                "pass2" => (0.4, 0.4),
                "audio" => (0.8, 0.05),
                "mux" => (0.85, 0.15),
                _ => (0.0, 1.0),
            };
            let fraction = (progress.out_time_us as f64 / 1000.0 / duration).min(1.0);
            let episode_fraction = (base + fraction * span).min(1.0);
            // Episodes encoded at the same time report one combined figure.
            let done = match &shared {
                Some(shared) => match shared.lock() {
                    Ok(mut fractions) => {
                        if let Some(slot) = fractions.get_mut(index) {
                            *slot = slot.max(episode_fraction);
                        }
                        fractions.iter().sum::<f64>()
                    }
                    Err(_) => index as f64 + episode_fraction,
                },
                None => index as f64 + episode_fraction,
            };
            let permille = ((done / total.max(1) as f64) * 1000.0).min(1000.0) as u16;
            let _ = event_sink
                .send(JobEventKind::Progress {
                    stage: JobStage::EncodeEpisodes,
                    permille,
                    fps: progress.fps.map(f64::from),
                    speed: progress.speed_x.map(f64::from),
                    eta_secs: eta_for(progress.out_time_us, duration_ms, progress.speed_x),
                })
                .await;
        }
    });
    (sender, forward)
}

async fn dvd_first_pass_with_progress(
    encoder: &DvdEncoder,
    request: &EncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> Result<kinodisc_dvd::FirstPassReport, RenderError> {
    let (sender, forward) = dvd_progress_forwarder(events, duration_ms, index, total, shared);
    let result = encoder
        .first_pass(request, Some(&sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    drop(sender);
    let _ = forward.await;
    result
}

/// «Copiar» on DVD: the video copied and checked (`DvdEncoder::copy_video`).
/// `Some(reason)` when the copied stream breaks the DVD limits: the caller
/// encodes the episode instead.
async fn dvd_copy_video_with_progress(
    encoder: &DvdEncoder,
    request: &EncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Arc<std::sync::Mutex<Vec<f64>>>,
) -> Result<Option<String>, RenderError> {
    let (sender, forward) = dvd_progress_forwarder(events, duration_ms, index, total, Some(shared));
    let copied = encoder.copy_video(request, Some(&sender)).await;
    drop(sender);
    let _ = forward.await;
    match copied {
        Ok(()) => Ok(None),
        Err(kinodisc_dvd::EncodeError::NotCopyable(reason)) => Ok(Some(reason)),
        Err(error) => Err(RenderError::Encode(error.to_string())),
    }
}

/// Audio and mux of a copied episode (`DvdEncoder::copy_finish`).
async fn dvd_copy_finish_with_progress(
    encoder: &DvdEncoder,
    request: &EncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Arc<std::sync::Mutex<Vec<f64>>>,
) -> Result<EncodeOutputs, RenderError> {
    let (sender, forward) = dvd_progress_forwarder(events, duration_ms, index, total, Some(shared));
    let result = encoder
        .copy_finish(request, Some(&sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    drop(sender);
    let _ = forward.await;
    result
}

#[allow(clippy::too_many_arguments)]
async fn dvd_finish_with_progress(
    encoder: &DvdEncoder,
    request: &EncodeRequest,
    first: &kinodisc_dvd::FirstPassReport,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
    shared: Option<Arc<std::sync::Mutex<Vec<f64>>>>,
) -> Result<EncodeOutputs, RenderError> {
    let (sender, forward) = dvd_progress_forwarder(events, duration_ms, index, total, shared);
    let result = encoder
        .finish(request, first, Some(&sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    drop(sender);
    let _ = forward.await;
    result
}

async fn encode_menu_with_progress(
    encoder: &DvdEncoder,
    request: &MenuEncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
) -> Result<PathBuf, RenderError> {
    let (sender, mut receiver) = mpsc::channel::<EncodeProgress>(64);
    let event_sink = events.clone();
    let duration = duration_ms.max(1) as f64;
    let forward = tokio::spawn(async move {
        while let Some(progress) = receiver.recv().await {
            let fraction = (progress.out_time_us as f64 / 1000.0 / duration).min(1.0);
            let permille =
                (((index as f64 + fraction) / total.max(1) as f64) * 1000.0).min(1000.0) as u16;
            let _ = event_sink
                .send(JobEventKind::Progress {
                    stage: JobStage::EncodeMenus,
                    permille,
                    fps: None,
                    speed: progress.speed_x.map(f64::from),
                    eta_secs: None,
                })
                .await;
        }
    });
    let result = encoder
        .encode_menu_with_progress(request, Some(sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    let _ = forward.await;
    result
}

async fn encode_motion_menu_with_progress(
    encoder: &DvdEncoder,
    request: &MotionMenuEncodeRequest,
    duration_ms: u64,
    events: &EventSink,
    index: usize,
    total: usize,
) -> Result<PathBuf, RenderError> {
    let (sender, mut receiver) = mpsc::channel::<EncodeProgress>(64);
    let event_sink = events.clone();
    let duration = duration_ms.max(1) as f64;
    let forward = tokio::spawn(async move {
        while let Some(progress) = receiver.recv().await {
            if progress.stage == kinodisc_dvd::MOTION_MENU_RETRY {
                log(
                    &event_sink,
                    "Menú animado: FFmpeg dejó de avanzar; se codifica otra vez.".to_string(),
                )
                .await;
                continue;
            }
            let fraction = (progress.out_time_us as f64 / 1000.0 / duration).min(1.0);
            let permille =
                (((index as f64 + fraction) / total.max(1) as f64) * 1000.0).min(1000.0) as u16;
            let _ = event_sink
                .send(JobEventKind::Progress {
                    stage: JobStage::EncodeMenus,
                    permille,
                    fps: None,
                    speed: progress.speed_x.map(f64::from),
                    eta_secs: None,
                })
                .await;
        }
    });
    let result = encoder
        .encode_motion_menu_with_progress(request, Some(sender))
        .await
        .map_err(|error| RenderError::Encode(error.to_string()));
    let _ = forward.await;
    result
}

async fn encode_menu_audio(
    input: &Path,
    output: &Path,
    duration_ms: u64,
    audio: &kinodisc_domain::MenuAudio,
    motion: Option<&kinodisc_domain::MotionMenuConfig>,
) -> Result<(), RenderError> {
    let duration = format!("{:.3}", duration_ms as f64 / 1000.0);
    let duration_secs = duration_ms as f64 / 1000.0;
    let fade_in_ms = motion
        .map(|config| config.fade_in_ms)
        .unwrap_or(audio.fade_in_ms as u64);
    let fade_out_ms = motion
        .map(|config| config.fade_out_ms)
        .unwrap_or(audio.fade_out_ms as u64);
    let volume = motion
        .map(|config| config.audio_volume.clamp(0.0, 1.0))
        .unwrap_or(1.0);
    let mut filters = Vec::new();
    if (volume - 1.0).abs() > 0.01 {
        filters.push(format!("volume={volume:.3}"));
    }
    if audio.gain_db.abs() > 0.01 {
        filters.push(format!("volume={:.3}dB", audio.gain_db));
    }
    if fade_in_ms > 0 {
        filters.push(format!(
            "afade=t=in:st=0:d={:.3}",
            fade_in_ms as f64 / 1000.0
        ));
    }
    if fade_out_ms > 0 {
        let start = (duration_secs - fade_out_ms as f64 / 1000.0).max(0.0);
        filters.push(format!(
            "afade=t=out:st={start:.3}:d={:.3}",
            fade_out_ms as f64 / 1000.0
        ));
    }
    let mut command = tokio::process::Command::from(kinodisc_toolchain::background_command(
        resolve_binary("ffmpeg"),
    ));
    command.kill_on_drop(true);
    command.arg("-hide_banner").arg("-y");
    let loop_audio = audio.loop_audio || motion.map(|config| config.loop_enabled).unwrap_or(false);
    if loop_audio {
        command.arg("-stream_loop").arg("-1");
    }
    push_file_input(&mut command, input);
    command.arg("-t").arg(&duration);
    filters.push(kinodisc_toolchain::channel_layout_filter(2));
    command.arg("-af").arg(filters.join(","));
    let result = timeout(
        AUX_FFMPEG_TIMEOUT,
        command
            .arg("-c:a")
            .arg("ac3")
            .arg("-b:a")
            .arg("192k")
            .arg("-ar")
            .arg("48000")
            .arg("-ac")
            .arg("2")
            .arg("-f")
            .arg("ac3")
            .arg(output)
            .output(),
    )
    .await
    .map_err(|_| RenderError::Encode("FFmpeg agotó el tiempo del audio de menú".to_string()))?
    .map_err(|error| RenderError::Encode(error.to_string()))?;
    if result.status.success() {
        Ok(())
    } else {
        Err(RenderError::Encode(
            String::from_utf8_lossy(&result.stderr).trim().to_string(),
        ))
    }
}

/// Every file the disc is made from must exist before anything is encoded:
/// the encoder's own "file not found" does not say which file. Checked: the
/// videos of the episodes and the intro, the background, the music and the
/// transition clip of every menu, and the subtitle and sound files of the
/// episodes.
fn ensure_sources_exist(project: &Project, project_dir: &Path) -> Result<(), RenderError> {
    let menu_assets = project.menus.iter().flat_map(|menu| {
        let background = match &menu.background {
            MenuBackground::Static { asset } | MenuBackground::VideoLoop { asset, .. } => *asset,
        };
        std::iter::once(background)
            .chain(menu.audio.iter().map(|audio| audio.asset))
            .chain(menu.transition.iter().map(|transition| transition.asset))
    });
    let used = project
        .episodes
        .iter()
        .map(|episode| episode.video)
        .chain(project.first_play.iter().map(|intro| intro.asset))
        .chain(menu_assets);
    let mut paths: Vec<PathBuf> = Vec::new();
    for id in used {
        let Some(asset) = project.assets.iter().find(|asset| asset.id == id) else {
            continue;
        };
        // The starting background of a new project has no file.
        if asset.is_placeholder() {
            continue;
        }
        if let Some(path) = asset_path(project_dir, asset) {
            paths.push(path);
        }
    }
    for episode in &project.episodes {
        let files = episode
            .subtitles
            .iter()
            .filter_map(|track| track.source_path.as_deref())
            .chain(
                episode
                    .audio
                    .iter()
                    .filter_map(|audio| audio.source_path.as_deref()),
            );
        for file in files.filter(|file| !file.trim().is_empty()) {
            paths.push(resolve_project_path(project_dir, file));
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for path in paths {
        let shown = kinodisc_domain::display_path(path.as_ref());
        if !path.is_file() && !missing.contains(&shown) {
            missing.push(shown);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(RenderError::MissingSource(missing.join(", ")))
    }
}

/// The least a trim has to leave of a video: the half second the editor asks
/// for between the start and the end.
const MIN_TRIMMED_MS: u64 = 500;

/// A trim must leave video to encode. A start on the last instants of the
/// file gives an empty encode (a video file is often a little longer than
/// its pictures), and the step that fails afterwards does not say why.
fn ensure_trims_leave_video(
    project: &Project,
    probes: &HashMap<AssetId, MediaProbe>,
) -> Result<(), RenderError> {
    for (index, episode) in project.episodes.iter().enumerate() {
        let length = probes
            .get(&episode.video)
            .and_then(|probe| probe.duration_ms)
            .or_else(|| {
                project
                    .assets
                    .iter()
                    .find(|asset| asset.id == episode.video)
                    .and_then(|asset| asset.probe.duration_ms)
            });
        if let Some(problem) = trim_problem(
            index + 1,
            &episode.title,
            episode.trim_start_ms,
            episode.trim_end_ms,
            length,
        ) {
            return Err(RenderError::Trim(problem));
        }
    }
    Ok(())
}

/// What is wrong with the trim of episode `number`, if it leaves less than
/// [`MIN_TRIMMED_MS`] of video. Nothing is said when the length is unknown.
fn trim_problem(
    number: usize,
    title: &str,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    length_ms: Option<u64>,
) -> Option<String> {
    let start = start_ms.filter(|start| *start > 0)?;
    let end = match (end_ms, length_ms) {
        (Some(end), Some(length)) => end.min(length),
        (Some(end), None) => end,
        (None, Some(length)) => length,
        (None, None) => return None,
    };
    if start + MIN_TRIMMED_MS <= end {
        return None;
    }
    let clock = |ms: u64| format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000);
    Some(format!(
        "episodio {number} «{title}»: empieza en {} y el vídeo termina en {}. Tiene que quedar al menos medio segundo: cambia el recorte en la edición del vídeo.",
        clock(start),
        clock(end)
    ))
}

/// Probes saved before 1.3.5 do not say whether a video names its colour
/// matrix. Read it now, so that every chain of this render knows (episodes,
/// menus, intro). A file that cannot be read stays as it is: untagged.
async fn fill_colour_tags(project: &mut Project, project_dir: &Path, usage: CpuUsage) {
    let ffprobe = Ffprobe::default().with_cpu(usage);
    for index in 0..project.assets.len() {
        let asset = &project.assets[index];
        if asset.kind != MediaKind::Video
            || asset
                .probe
                .video
                .as_ref()
                .is_none_or(|video| video.color_space.is_some())
        {
            continue;
        }
        let Some(path) = asset_path(project_dir, asset).filter(|path| path.is_file()) else {
            continue;
        };
        let Ok(fresh) = ffprobe.probe(&path).await else {
            continue;
        };
        if let (Some(fresh), Some(video)) =
            (fresh.video, project.assets[index].probe.video.as_mut())
        {
            video.color_space = fresh.color_space;
        }
    }
}

/// What a chain must say first about the colour matrix of the video at
/// `path` (`DiscColour::source_filter`): nothing when the file names it.
pub(crate) fn source_colour(
    probe: &MediaProbe,
    path: &Path,
    disc: kinodisc_toolchain::DiscColour,
) -> Option<String> {
    let video = probe.video.as_ref()?;
    let hd = kinodisc_toolchain::is_hd_frame(video.width, video.height) && !is_old_slideshow(path);
    disc.source_filter(video.color_space.as_deref(), hd)
}

/// Colour of the project's disc pictures.
pub(crate) fn project_colour(project: &Project) -> kinodisc_toolchain::DiscColour {
    match (&project.disc.mode, &project.disc.video) {
        (kinodisc_domain::AuthoringMode::Avchd, VideoConfig::Avchd(config)) => {
            kinodisc_avchd::disc_colour(config.resolution)
        }
        _ => kinodisc_dvd::disc_colour(project.disc.standard),
    }
}

/// `source_colour` of a project asset.
fn asset_source_colour(
    project_dir: &Path,
    asset: &kinodisc_domain::MediaAsset,
    disc: kinodisc_toolchain::DiscColour,
) -> Option<String> {
    let path = asset_path(project_dir, asset)?;
    source_colour(&asset.probe, &path, disc)
}

/// A slideshow file (`slideshow-<32 hex digits>.mp4`). Those of 1.3.4 and
/// before carry no colour tags and are coded BT.601 at 1080 lines (QA
/// `pre-135`); later ones are tagged, and then nobody asks.
fn is_old_slideshow(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("slideshow-"))
        .and_then(|name| name.strip_suffix(".mp4"))
        .is_some_and(|key| key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn asset_path(project_dir: &Path, asset: &kinodisc_domain::MediaAsset) -> Option<PathBuf> {
    match &asset.source {
        AssetSource::Project => asset
            .relative_path
            .as_ref()
            .map(|relative| project_dir.join(relative)),
        AssetSource::External { absolute_path } => Some(PathBuf::from(absolute_path)),
    }
}

fn is_interlaced(probe: &MediaProbe) -> bool {
    probe
        .video
        .as_ref()
        .and_then(|video| video.field_order.as_deref())
        .map(|order| order != "progressive")
        .unwrap_or(false)
}

/// A progressive source at the film rate (23.976 or 24 pictures per second)
/// going to an NTSC disc: it can be stored as film pictures with repeat flags.
fn is_film_source(standard: TvStandard, probe: &MediaProbe, interlaced: bool) -> bool {
    standard == TvStandard::Ntsc
        && !interlaced
        && probe.video.as_ref().is_some_and(|video| {
            video.frame_rate.is_valid() && (23.9..=24.1).contains(&video.frame_rate.as_f64())
        })
}

fn is_top_field_first(probe: &MediaProbe) -> bool {
    probe
        .video
        .as_ref()
        .and_then(|video| video.field_order.as_deref())
        .map(|order| order != "bb")
        .unwrap_or(true)
}

/// Peak video bitrate of a DVD episode: 3 Mb/s over the average, never under
/// 8 Mb/s, inside the disc's limit.
pub(crate) fn dvd_maxrate_kbps(video_kbps: u32, cap: u32) -> u32 {
    (video_kbps + 3_000).max(8_000).min(cap).max(video_kbps)
}

/// The peak an episode may use: the disc's `cap`, or less when the episode
/// sets its own (`encode_override.maxrate_kbps`).
pub(crate) fn episode_peak_cap(episode: &Episode, cap: u32) -> u32 {
    episode
        .encode_override
        .as_ref()
        .and_then(|fixed| fixed.maxrate_kbps)
        .filter(|peak| *peak > 0)
        .map_or(cap, |peak| peak.min(cap))
}

/// The episode keeps its own video rate (`encode_override.video_kbps`):
/// the disc-wide fill after the first pass does not move it.
pub(crate) fn has_fixed_rate(episode: &Episode) -> bool {
    episode
        .encode_override
        .as_ref()
        .and_then(|fixed| fixed.video_kbps)
        .is_some_and(|kbps| kbps > 0)
}

/// The slow first pass of a DVD project (an option since 1.3.1).
pub(crate) fn full_first_pass(project: &Project) -> bool {
    matches!(&project.disc.video, VideoConfig::Dvd(config) if config.full_first_pass)
}

/// Part of the cache key: the full first pass keeps the keys of 1.3.0.
fn first_pass_profile(project: &Project) -> &'static str {
    if full_first_pass(project) {
        ""
    } else {
        ":p1fast"
    }
}

/// `path`, or a copy of it when an earlier episode already uses that file.
/// Two episodes with the same video share one cached encode, and DVDAuthor
/// points every title that names one file at the same cells: the disc failed
/// its own verification (1.3.1 QA, F-39).
fn distinct_episode_file(
    path: PathBuf,
    used: &mut HashSet<PathBuf>,
    copy: &Path,
) -> std::io::Result<PathBuf> {
    if used.insert(path.clone()) {
        return Ok(path);
    }
    if let Some(parent) = copy.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&path, copy)?;
    used.insert(copy.to_path_buf());
    Ok(copy.to_path_buf())
}

fn gop_for(standard: TvStandard) -> u16 {
    match standard {
        TvStandard::Ntsc => 18,
        TvStandard::Pal => 15,
    }
}

/// Field order for interlaced HD menu clips (`setfield`; the `-top` option
/// was removed in FFmpeg 9). `null` keeps progressive clips unchanged.
/// The end of every HD menu clip filter: the episodes' sample aspect ratio
/// and, for interlaced discs, the field order.
fn menu_tail(spec: &MenuClipSpec) -> String {
    format!(
        "setsar={}/{},{},{}",
        spec.sar.0,
        spec.sar.1,
        field_filter(spec.interlaced),
        menu_colour(spec).tag_filter()
    )
}

/// Colour of an HD menu clip: that of the episodes (BT.709 on HD frames,
/// BT.601 on 480i/576i). Until 1.3.4 the clips named none, and their
/// pictures were coded BT.601 at 1080 lines (QA `pre-135`).
fn menu_colour(spec: &MenuClipSpec) -> kinodisc_toolchain::DiscColour {
    kinodisc_toolchain::DiscColour::for_frame(spec.width.into(), spec.height.into())
}

/// The colour description for `-x264-params` (x264 writes it in the VUI).
fn menu_x264_colour(spec: &MenuClipSpec) -> String {
    let colour = menu_colour(spec).matrix();
    format!(":colorprim={colour}:transfer={colour}:colormatrix={colour}")
}

/// `filter,` or nothing: a source colour filter in front of a chain.
fn colour_head(filter: &Option<String>) -> String {
    filter
        .as_ref()
        .map(|filter| format!("{filter},"))
        .unwrap_or_default()
}

/// `colour_head` of the clip's own video (nothing for pictures and black).
fn menu_video_head(spec: &MenuClipSpec) -> String {
    match &spec.video {
        MenuClipVideo::Video { colour, .. } => colour_head(colour),
        _ => String::new(),
    }
}

fn field_filter(interlaced: bool) -> &'static str {
    if interlaced {
        "setfield=tff"
    } else {
        "null"
    }
}

#[derive(Debug, Clone)]
struct CompiledHdMenu {
    pes: Vec<u8>,
    m2ts: Vec<u8>,
    pes_packets: Vec<Vec<u8>>,
    /// The menu artwork for the menu video: the whole picture of a static
    /// menu, or only the labels (transparent) over a video background.
    picture: Option<MenuPicture>,
}

/// Artwork that goes into the menu video, not into the IG stream: Blu-ray
/// players show IG in-effect objects only while the page appears (a PS4
/// showed a black menu with bare button highlights), so the IG stream keeps
/// only the button states.
#[derive(Debug, Clone)]
struct MenuPicture {
    image: image::RgbaImage,
    /// Labels over a video background (an overlay) rather than the full
    /// picture of a static menu.
    overlay: bool,
}

struct HdMenuContext<'a> {
    episode_marks: &'a HashMap<EpisodeId, u16>,
    chapter_marks: &'a HashMap<(EpisodeId, u16), u16>,
    menu_objects: &'a HashMap<kinodisc_domain::MenuId, u16>,
    /// Per-episode MovieObject (plays only that episode, then returns) and
    /// the episode's first mark in the full movie. Empty means the legacy
    /// behaviour (play the movie from the episode's mark).
    /// Per-episode MovieObject (plays only that episode, then returns) and
    /// the episode's first mark in the full movie, for the episodes that
    /// return to the menu. Missing means "play the movie from the mark".
    episode_objects: &'a HashMap<EpisodeId, (u16, u16)>,
    /// MovieObject of the HD intro, when the disc has one.
    intro_object: Option<u16>,
}

#[derive(Debug, Clone)]
struct MenuClipSpec {
    width: u16,
    height: u16,
    fps: FrameRate,
    interlaced: bool,
    psf: bool,
    video_attr: u8,
    video_aspect: u8,
    /// Priority of the menu encoders (low in the background mode).
    cpu: CpuUsage,
    /// Sample aspect ratio of the episodes (32/27 for 16:9 480i), so the
    /// menu clips have the same shape (QA 1.2.4: they were 1:1).
    sar: (u32, u32),
    capacity: DiscCapacity,
    maxrate_kbps: u32,
    vbv_bufsize_kbps: u32,
    /// Length of the clip: 60 s for a menu (it loops), the idle time for a
    /// root menu with an idle action, the video's length for the HD intro.
    duration_ms: u64,
    video: MenuClipVideo,
    audio: Option<MenuClipAudio>,
    overlays: Vec<MenuClipOverlay>,
    transition: Option<MenuClipTransition>,
}

#[derive(Debug, Clone)]
struct MenuClipOverlay {
    path: PathBuf,
    source_start_ms: u64,
    loop_duration_ms: u64,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    /// `DiscColour::source_filter` of a video overlay.
    colour: Option<String>,
}

#[derive(Debug, Clone, Default)]
enum MenuClipVideo {
    #[default]
    Black,
    Image(PathBuf),
    Video {
        path: PathBuf,
        in_ms: u64,
        out_ms: Option<u64>,
        /// `DiscColour::source_filter` of the video.
        colour: Option<String>,
    },
}

#[derive(Debug, Clone)]
struct MenuClipTransition {
    path: PathBuf,
    duration_ms: u64,
    easing: kinodisc_domain::TransitionEasing,
    /// `DiscColour::source_filter` of the clip.
    colour: Option<String>,
}

#[derive(Debug, Clone)]
struct MenuClipAudio {
    path: PathBuf,
    /// Where the audio starts in its file (the background video's IN point
    /// when the sound comes from that same video).
    start_ms: u64,
    gain_db: f32,
    fade_in_ms: u32,
    fade_out_ms: u32,
    loop_audio: bool,
}

#[derive(Debug, Clone)]
struct MenuAttachReport {
    playlist: u16,
    clip: u16,
    object: u16,
    ig_packets: usize,
}

/// Clip-info aspect code: HD is always 16:9; 480i/576i follow the disc.
fn clip_aspect_code(config: &kinodisc_domain::AvchdVideoConfig, aspect: AspectRatio) -> u8 {
    let standard_definition = matches!(
        config.resolution,
        kinodisc_domain::AvchdResolution::Sd480i | kinodisc_domain::AvchdResolution::Sd576i
    );
    if standard_definition && aspect == AspectRatio::FourThree {
        kinodisc_hdmv::native::ASPECT_4_3
    } else {
        kinodisc_hdmv::native::ASPECT_16_9
    }
}

#[derive(Debug, Clone, Copy)]
struct MenuClipFormat {
    width: u16,
    height: u16,
    fps: FrameRate,
    interlaced: bool,
    psf: bool,
    video_attr: u8,
    video_aspect: u8,
    /// Priority of the menu encoders (low in the background mode).
    cpu: CpuUsage,
    /// Sample aspect ratio of the episodes (32/27 for 16:9 480i), so the
    /// menu clips have the same shape (QA 1.2.4: they were 1:1).
    sar: (u32, u32),
    capacity: DiscCapacity,
    maxrate_kbps: u32,
    vbv_bufsize_kbps: u32,
}

/// `picture`: the PNG from `compile_hd_menu` and whether it is an overlay
/// (labels over a moving background) or the whole static picture.
fn build_menu_clip_spec(
    project: &Project,
    project_dir: &Path,
    menu: &kinodisc_domain::Menu,
    composited_backgrounds: Option<&Path>,
    picture: Option<(&Path, bool)>,
    format: MenuClipFormat,
) -> MenuClipSpec {
    let disc = kinodisc_toolchain::DiscColour::for_frame(format.width.into(), format.height.into());
    let colour_of = |id: kinodisc_domain::AssetId| {
        project
            .asset(id)
            .filter(|asset| asset.kind == MediaKind::Video)
            .and_then(|asset| asset_source_colour(project_dir, asset, disc))
    };
    let video = match &menu.background {
        MenuBackground::VideoLoop {
            asset,
            in_frame,
            out_frame,
            ..
        } => project
            .asset(*asset)
            .and_then(|asset| asset_path(project_dir, asset))
            .map(|path| {
                let source_fps = project
                    .asset(*asset)
                    .and_then(|asset| asset.probe.video.as_ref())
                    .map(|video| video.frame_rate)
                    .filter(|rate| rate.is_valid())
                    .unwrap_or(FrameRate::FPS_23_976);
                let in_ms = if source_fps.is_valid() {
                    (*in_frame as f64 * 1000.0 / source_fps.as_f64()).round() as u64
                } else {
                    0
                };
                let out_ms = if *out_frame > *in_frame && source_fps.is_valid() {
                    Some((*out_frame as f64 * 1000.0 / source_fps.as_f64()).round() as u64)
                } else {
                    None
                };
                MenuClipVideo::Video {
                    path,
                    in_ms,
                    out_ms,
                    colour: colour_of(*asset),
                }
            })
            .unwrap_or_default(),
        MenuBackground::Static { .. } => {
            let has_motion = menu
                .buttons
                .iter()
                .any(|button| button.motion_preview.is_some() && button.thumbnail.is_some());
            if has_motion {
                let composited = composited_backgrounds
                    .map(|directory| directory.join(format!("{}.png", menu.id)))
                    .filter(|path| path.is_file());
                let asset_image = match &menu.background {
                    MenuBackground::Static { asset } => project
                        .asset(*asset)
                        .and_then(|asset| asset_path(project_dir, asset))
                        .filter(|path| path.is_file()),
                    MenuBackground::VideoLoop { .. } => None,
                };
                composited
                    .or(asset_image)
                    .map(MenuClipVideo::Image)
                    .unwrap_or_default()
            } else {
                MenuClipVideo::Black
            }
        }
    };
    // A static menu's whole picture is the menu video.
    let video = match picture {
        Some((path, false)) => MenuClipVideo::Image(path.to_path_buf()),
        _ => video,
    };
    let audio = menu.audio.as_ref().and_then(|audio| {
        project
            .asset(audio.asset)
            .and_then(|asset| asset_path(project_dir, asset))
            .map(|path| MenuClipAudio {
                path,
                start_ms: match (&menu.background, &video) {
                    (
                        MenuBackground::VideoLoop {
                            asset: background, ..
                        },
                        MenuClipVideo::Video { in_ms, .. },
                    ) if *background == audio.asset => *in_ms,
                    _ => 0,
                },
                gain_db: audio.gain_db,
                fade_in_ms: audio.fade_in_ms,
                fade_out_ms: audio.fade_out_ms,
                loop_audio: audio.loop_audio,
            })
    });
    let overlays = menu
        .buttons
        .iter()
        .filter_map(|button| {
            let thumbnail = button.thumbnail.as_ref()?;
            let preview = button.motion_preview.as_ref()?;
            let path = project
                .asset(thumbnail.asset)
                .and_then(|asset| asset_path(project_dir, asset))?;
            let rect = normalize_rect(button.rect, menu.canvas, 8).ok()?;
            let x0 = scale_coord(rect.x0, menu.canvas.width, format.width);
            let y0 = scale_coord(rect.y0, menu.canvas.height, format.height);
            let x1 = scale_coord(rect.x1, menu.canvas.width, format.width).max(x0 + 2);
            let y1 = scale_coord(rect.y1, menu.canvas.height, format.height).max(y0 + 2);
            Some(MenuClipOverlay {
                path,
                source_start_ms: preview.source_start_ms,
                loop_duration_ms: preview.loop_duration_ms.max(1),
                x: x0,
                y: y0,
                width: x1.saturating_sub(x0).max(2),
                height: y1.saturating_sub(y0).max(2),
                colour: colour_of(thumbnail.asset),
            })
        })
        .collect::<Vec<_>>();
    // Labels over a moving background are a full-frame overlay on top.
    let mut overlays = overlays;
    if let Some((path, true)) = picture {
        overlays.push(MenuClipOverlay {
            path: path.to_path_buf(),
            source_start_ms: 0,
            loop_duration_ms: 1_000,
            x: 0,
            y: 0,
            width: format.width,
            height: format.height,
            colour: None,
        });
    }
    let transition = menu.transition.as_ref().and_then(|transition| {
        project
            .asset(transition.asset)
            .and_then(|asset| asset_path(project_dir, asset))
            .filter(|path| path.is_file())
            .map(|path| MenuClipTransition {
                path,
                duration_ms: transition.duration_ms.max(1),
                easing: transition.easing,
                colour: colour_of(transition.asset),
            })
    });
    MenuClipSpec {
        width: format.width,
        height: format.height,
        fps: format.fps,
        interlaced: format.interlaced,
        psf: format.psf,
        video_attr: format.video_attr,
        video_aspect: format.video_aspect,
        cpu: format.cpu,
        sar: format.sar,
        capacity: format.capacity,
        maxrate_kbps: format.maxrate_kbps,
        vbv_bufsize_kbps: format.vbv_bufsize_kbps,
        duration_ms: menu_clip_duration_ms(project, menu),
        video,
        audio,
        overlays,
        transition,
    }
}

/// Synthetic menu id of the HD intro (never stored in a project).
fn hd_intro_menu_id() -> MenuId {
    MenuId::from_u128(0x6b69_6e6f_6469_7363_696e_7472_6f00_0001)
}

/// Shortest and longest idle wait on an HD root menu. HDMV cannot see the
/// remote: the wait counts from the moment the menu appears and moving
/// between buttons does not restart it, so it is never under a minute.
const HD_IDLE_MIN_MS: u64 = 60_000;
/// Set by the intro object, so the root menu plays the intro only once.
const INTRO_SEEN_GPR: u16 = 7;
const HD_IDLE_MAX_MS: u64 = 600_000;

/// `(in_ms, duration_ms)` of the intro video, `None` without a usable one.
fn hd_intro_span(project: &Project) -> Option<(u64, u64)> {
    let first_play = project.first_play.as_ref()?;
    let asset = project.asset(first_play.asset)?;
    let fps = asset.probe.video.as_ref()?.frame_rate.as_f64().max(1.0);
    let ms = |frame: u64| (frame as f64 * 1000.0 / fps).round() as u64;
    let (in_ms, end_ms) = match first_play.trim {
        Some(trim) if trim.end > trim.start => (ms(trim.start), ms(trim.end)),
        Some(trim) => (ms(trim.start), asset.probe.duration_ms?),
        None => (0, asset.probe.duration_ms?),
    };
    let duration = end_ms.saturating_sub(in_ms);
    (duration >= 500).then_some((in_ms, duration))
}

fn menu_clip_duration_ms(project: &Project, menu: &kinodisc_domain::Menu) -> u64 {
    if menu.id == hd_intro_menu_id() {
        return hd_intro_span(project).map_or(60_000, |(_, duration)| duration);
    }
    if menu.id == project.root_menu && hd_idle_action(project, menu) != IdleAction::Wait {
        return menu
            .timing
            .duration_ms
            .clamp(HD_IDLE_MIN_MS, HD_IDLE_MAX_MS);
    }
    60_000
}

/// The root menu's idle action on an HD disc (`Intro` needs an intro).
fn hd_idle_action(project: &Project, menu: &kinodisc_domain::Menu) -> IdleAction {
    match menu.timing.idle() {
        IdleAction::Intro if hd_intro_span(project).is_none() => IdleAction::Wait,
        IdleAction::PlayAll if project.episodes.is_empty() => IdleAction::Wait,
        action => action,
    }
}

/// The intro as an HD "menu": the intro video and its sound, and one
/// invisible full-screen button (OK skips it when the intro is skippable).
/// Its movie object then returns to the root menu instead of looping.
fn hd_intro_menu(project: &Project, root: &kinodisc_domain::Menu) -> Option<kinodisc_domain::Menu> {
    let first_play = project.first_play.as_ref()?;
    hd_intro_span(project)?;
    if !first_play.at_start && root.timing.idle() != IdleAction::Intro {
        return None;
    }
    let asset = project.asset(first_play.asset)?;
    let (in_frame, out_frame) = first_play
        .trim
        .map_or((0, 0), |trim| (trim.start, trim.end.max(trim.start)));
    let mut menu = root.clone();
    menu.id = hd_intro_menu_id();
    menu.name = "Intro".to_string();
    menu.background = MenuBackground::VideoLoop {
        asset: first_play.asset,
        in_frame,
        out_frame,
        loop_forever: false,
        mute_source: false,
    };
    menu.audio = (!asset.probe.audio.is_empty()).then_some(kinodisc_domain::MenuAudio {
        asset: first_play.asset,
        gain_db: 0.0,
        fade_in_ms: 0,
        fade_out_ms: 0,
        loop_audio: false,
    });
    menu.motion_config = None;
    menu.items.clear();
    menu.transition = None;
    menu.template = None;
    menu.timing = kinodisc_domain::MenuTiming::default();
    let mut button = root.buttons.first()?.clone();
    button.id = kinodisc_domain::ButtonId::from_u128(0x6b69_6e6f_6469_7363_696e_7472_6f00_0002);
    button.name = "Saltar intro".to_string();
    button.rect = kinodisc_domain::LogicalRect {
        x: 0.0,
        y: 0.0,
        w: f64::from(menu.canvas.width),
        h: f64::from(menu.canvas.height),
    };
    button.thumbnail = None;
    button.label = None;
    button.motion_preview = None;
    button.style_kind = kinodisc_domain::ButtonStyleKind::Hotspot;
    button.nav_override = Default::default();
    button.enabled = true;
    button.action = if first_play.skippable {
        ButtonAction::GotoMenu { menu: root.id }
    } else {
        ButtonAction::Noop
    };
    menu.buttons = vec![button];
    Some(menu)
}

/// Ends the intro object in the root menu and sends an idle root menu to the
/// intro or to Play All. `intro` is the intro object and whether it plays
/// when the disc starts. First Play stays on the root menu object, as on the
/// discs a PS4 plays fully: the root object plays the intro the first time
/// it runs (`INTRO_SEEN_GPR` is 0 when the disc starts). With First Play on
/// the intro object the PS4 refused fast-forward in every episode.
fn wire_hd_intro_and_idle(
    bdmv_root: &Path,
    root_object: u16,
    intro: Option<(u16, bool)>,
    idle: IdleAction,
) -> Result<(), RenderError> {
    let menu_error = |error: kinodisc_hdmv::BdmvError| RenderError::Menu(error.to_string());
    let path = bdmv_root.join("MovieObject.bdmv");
    let mut movie_object = read_bdmv_file(&path)?;
    let objects = kinodisc_hdmv::movie_objects(&movie_object).map_err(menu_error)?;
    // Menu objects are `PlayPL(menu); JumpObject(self)`: swap the loop.
    let ending = |object: u16, exit: &[HdmvCommand]| -> Result<Vec<HdmvCommand>, RenderError> {
        let mut commands = objects
            .get(usize::from(object))
            .map(|(_, commands)| commands.clone())
            .ok_or_else(|| RenderError::Menu(format!("objeto de menú {object} inexistente")))?;
        if commands.last() != Some(&jump_object(u32::from(object))) {
            return Err(RenderError::Menu(format!(
                "el objeto de menú {object} no termina en su propio bucle"
            )));
        }
        commands.pop();
        commands.extend_from_slice(exit);
        Ok(commands)
    };
    let intro_object = intro.map(|(object, _)| object);
    let mut changes = Vec::new();
    if let Some(intro) = intro_object {
        let mut commands = vec![set_gpr(INTRO_SEEN_GPR, 1)];
        commands.extend(ending(intro, &[jump_object(u32::from(root_object))])?);
        changes.push((intro, commands));
    }
    let root_exit = match (idle, intro_object) {
        (IdleAction::Intro, Some(intro)) => Some(vec![jump_object(u32::from(intro))]),
        (IdleAction::PlayAll, _) => Some(vec![set_gpr(0, 0), jump_title(1)]),
        _ => None,
    };
    let at_start = intro.filter(|(_, at_start)| *at_start);
    if at_start.is_some() || root_exit.is_some() {
        let mut commands = Vec::new();
        if let Some((intro, _)) = at_start {
            // `GPR < 1` runs the next command; otherwise it is skipped.
            commands.push(HdmvCommand::new(
                kinodisc_hdmv::OP_CMP_LT_IMM,
                u32::from(INTRO_SEEN_GPR),
                1,
            ));
            commands.push(jump_object(u32::from(intro)));
        }
        let own_loop = [jump_object(u32::from(root_object))];
        commands.extend(ending(
            root_object,
            root_exit.as_deref().unwrap_or(&own_loop),
        )?);
        changes.push((root_object, commands));
    }
    if changes.is_empty() {
        return Ok(());
    }
    for (object, commands) in &changes {
        movie_object =
            kinodisc_hdmv::replace_movie_object_commands(&movie_object, *object, commands)
                .map_err(menu_error)?;
    }
    write_bdmv_file(&path, &movie_object)?;
    let backup = bdmv_root.join("BACKUP/MovieObject.bdmv");
    if backup.is_file() {
        write_bdmv_file(&backup, &movie_object)?;
    }
    Ok(())
}

/// Title 1 (object 0, the whole series) goes back to the root menu when the
/// series ends. A PS4 ignores it and leaves the disc; other players follow it.
fn wire_title_one(bdmv_root: &Path, root_object: u16) -> Result<(), RenderError> {
    let menu_error = |error: kinodisc_hdmv::BdmvError| RenderError::Menu(error.to_string());
    let path = bdmv_root.join("MovieObject.bdmv");
    let movie_object = read_bdmv_file(&path)?;
    let objects = kinodisc_hdmv::movie_objects(&movie_object).map_err(menu_error)?;
    let mut commands = objects
        .first()
        .map(|(_, commands)| commands.clone())
        .ok_or_else(|| RenderError::Menu("MovieObject sin el objeto del título 1".to_string()))?;
    let plays = |command: &HdmvCommand| {
        matches!(
            command.opcode(),
            kinodisc_hdmv::OP_PLAY_PLAYLIST | kinodisc_hdmv::OP_PLAY_PLAYLIST_PM
        )
    };
    // tsMuxeR ends the object with a `Break` after the playlist (the native
    // muxer does not): the jump takes its place (1.3.0 refused every
    // AVCHD/Blu-ray disc with a menu when tsMuxeR was installed).
    while commands.last().is_some_and(|command| {
        matches!(
            command.opcode(),
            kinodisc_hdmv::OP_BREAK | kinodisc_hdmv::OP_NOP
        )
    }) {
        commands.pop();
    }
    if !commands.last().is_some_and(plays) {
        return Err(RenderError::Menu(
            "el objeto del título 1 no termina reproduciendo la serie".to_string(),
        ));
    }
    commands.push(jump_object(u32::from(root_object)));
    let movie_object = kinodisc_hdmv::replace_movie_object_commands(&movie_object, 0, &commands)
        .map_err(menu_error)?;
    write_bdmv_file(&path, &movie_object)?;
    let backup = bdmv_root.join("BACKUP/MovieObject.bdmv");
    if backup.is_file() {
        write_bdmv_file(&backup, &movie_object)?;
    }
    Ok(())
}

async fn attach_native_hdmv_menu(
    bdmv_dir: &Path,
    work_dir: &Path,
    ig_packets: &[Vec<u8>],
    spec: &MenuClipSpec,
    expected_object: u16,
) -> Result<MenuAttachReport, RenderError> {
    if work_dir.exists() {
        std::fs::remove_dir_all(work_dir)?;
    }
    std::fs::create_dir_all(work_dir)?;
    let bdmv_root = bdmv_dir.join("BDMV");
    let playlist = next_bdmv_number(&bdmv_root.join("PLAYLIST"), "mpls")?;
    let stream_number = next_bdmv_number(&bdmv_root.join("STREAM"), "m2ts")?;
    let clip_number = next_bdmv_number(&bdmv_root.join("CLIPINF"), "clpi")?;
    let clip = stream_number.max(clip_number);
    let duration_secs = spec.duration_ms.max(1) as f64 / 1000.0;
    // FFmpeg 9 no longer synthesizes timestamps when stream-copying a raw
    // H.264 elementary stream ("first pts and dts value must be set"), which
    // made every native Blu-ray menu fall back to a menu-less disc. The
    // native muxer gets a Matroska file with real (B-frame aware) timestamps.
    let video_path = work_dir.join("menu.mkv");
    encode_menu_video(&video_path, spec, duration_secs).await?;
    let audio_path = work_dir.join("menu.ac3");
    encode_hd_menu_audio(&audio_path, spec, duration_secs).await?;
    let report = NativeBdmvMuxer::default()
        .with_cpu(spec.cpu)
        .attach_menu(&NativeMenuRequest {
            bdmv_dir,
            work_dir,
            video_h264: &video_path,
            audio_ac3: &audio_path,
            ig_pes_packets: ig_packets,
            width: spec.width,
            height: spec.height,
            duration_ms: spec.duration_ms.max(1),
            clip_id: clip,
            playlist_id: playlist,
            expected_object,
            video_attr: spec.video_attr,
            video_aspect: spec.video_aspect,
        })
        .await
        .map_err(|error| RenderError::Menu(error.to_string()))?;
    Ok(MenuAttachReport {
        playlist: report.playlist,
        clip: report.clip,
        object: report.object,
        ig_packets: report.ig_packets,
    })
}

fn menu_video_clip_duration(in_ms: u64, out_ms: Option<u64>) -> Option<f64> {
    out_ms
        .filter(|out| *out > in_ms)
        .map(|out| (out - in_ms) as f64 / 1000.0)
}

fn menu_overlay_filter(input: usize, overlay: &MenuClipOverlay, rate: &str) -> String {
    let loop_duration = format!("{:.3}", overlay.loop_duration_ms.max(1) as f64 / 1000.0);
    let loop_frames = ((overlay.loop_duration_ms.max(1) as f64
        * rate
            .split_once('/')
            .and_then(|(num, den)| {
                let num = num.parse::<f64>().ok()?;
                let den = den.parse::<f64>().ok()?;
                (den > 0.0).then_some(num / den)
            })
            .unwrap_or(25.0)
        / 1000.0)
        .ceil() as u64)
        .max(1);
    let head = colour_head(&overlay.colour);
    format!(
        "[{input}:v]{head}trim=duration={loop_duration},setpts=PTS-STARTPTS,fps={rate},\
loop=loop=-1:size={loop_frames},setpts=N/FRAME_RATE/TB,\
scale={}:{}:force_original_aspect_ratio=decrease,\
pad={}:{}:(ow-iw)/2:(oh-ih)/2,setsar=1[ov{}]",
        overlay.width,
        overlay.height,
        overlay.width,
        overlay.height,
        input - 1
    )
}

async fn encode_menu_video_with_transition(
    path: &Path,
    spec: &MenuClipSpec,
    duration_secs: f64,
) -> Result<(), RenderError> {
    let transition = spec
        .transition
        .as_ref()
        .expect("transition checked by caller");
    let rate = format!("{}/{}", spec.fps.num, spec.fps.den);
    // 1080p50/59.94 menus need Level 4.2 even on AVCHD (DVD) media.
    let level = if spec.capacity.is_blu_ray() || (spec.height >= 1080 && spec.fps.as_f64() > 31.0) {
        "4.2"
    } else {
        "4.1"
    };
    let keyint = (spec.fps.as_f64().round() as u32).max(24);
    let transition_secs = (transition.duration_ms as f64 / 1000.0).min(duration_secs - 0.1);
    let background_secs = (duration_secs - transition_secs).max(0.1);
    let mut command = Command::from(kinodisc_toolchain::encoder_command(
        resolve_binary("ffmpeg"),
        spec.cpu,
    ));
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    match &spec.video {
        MenuClipVideo::Black => {
            let filter = format!("color=c=black:s={}x{}:r={rate}", spec.width, spec.height);
            command.args(["-f", "lavfi", "-i", &filter]);
        }
        MenuClipVideo::Image(image) => {
            command.args(["-loop", "1", "-framerate", &rate]);
            push_file_input(&mut command, image);
        }
        MenuClipVideo::Video {
            path: source,
            in_ms,
            out_ms,
            ..
        } => {
            command.args(["-stream_loop", "-1"]);
            if *in_ms > 0 {
                command.args(["-ss", &format!("{:.3}", *in_ms as f64 / 1000.0)]);
            }
            push_file_input(&mut command, source);
            if let Some(duration) = menu_video_clip_duration(*in_ms, *out_ms) {
                command.args(["-t", &format!("{duration:.3}")]);
            }
        }
    }
    for overlay in &spec.overlays {
        command.args(["-stream_loop", "-1"]);
        if overlay.source_start_ms > 0 {
            command.args([
                "-ss",
                &format!("{:.3}", overlay.source_start_ms as f64 / 1000.0),
            ]);
        }
        push_file_input(&mut command, &overlay.path);
    }
    command.args(["-stream_loop", "-1"]);
    push_file_input(&mut command, &transition.path);
    let transition_input = spec.overlays.len() + 1;
    let fit = format!(
        "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,fps={rate},format=yuv420p",
        spec.width, spec.height, spec.width, spec.height
    );
    // FFmpeg builds in the supported matrix expose fade without a curve
    // option; easing metadata is preserved and the boundary remains a fade.
    let _easing = transition.easing;
    let fade_in = "fade=t=in:st=0:d=0.35".to_string();
    let fade_out = format!(
        "fade=t=out:st={:.3}:d=0.35",
        (transition_secs - 0.35).max(0.0)
    );
    let mut filters = vec![
        format!(
            "[{transition_input}:v]{}{fit},trim=duration={transition_secs:.3},setpts=PTS-STARTPTS,{fade_in},{fade_out}[tr]",
            colour_head(&transition.colour)
        ),
        format!(
            "[0:v]{}{fit},trim=duration={background_secs:.3},setpts=PTS-STARTPTS[bg]",
            menu_video_head(spec)
        ),
        "[tr][bg]concat=n=2:v=1:a=0[base]".to_string(),
    ];
    let mut current = "base".to_string();
    for (index, overlay) in spec.overlays.iter().enumerate() {
        filters.push(menu_overlay_filter(index + 1, overlay, &rate));
        filters.push(format!(
            "[{current}][ov{index}]overlay={}:{}:eof_action=repeat:shortest=0:enable='gte(t,{transition_secs:.3})'[v{index}]",
            overlay.x, overlay.y
        ));
        current = format!("v{index}");
    }
    filters.push(format!("[{current}]{}[out]", menu_tail(spec)));
    command.args(["-filter_complex", &filters.join(";")]);
    command.args([
        "-map",
        "[out]",
        "-t",
        &format!("{duration_secs:.3}"),
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-profile:v",
        "high",
        "-level",
        level,
        "-pix_fmt",
        "yuv420p",
        "-x264-params",
        &format!(
            "profile=high:keyint={keyint}:min-keyint={keyint}:scenecut=0:open-gop=0:bluray-compat=1{}{}",
            menu_vbv(spec),
            menu_x264_colour(spec)
        ),
    ]);
    command.args(menu_colour(spec).output_args());
    if spec.interlaced {
        command.args(["-flags", "+ildct+ilme"]);
    }
    if spec.psf {
        command.args(["-x264opts", "fake-interlaced=1:pic-struct=1"]);
    }
    command.args(["-progress", "pipe:1", "-nostats"]);
    // Matroska keeps the timestamps the muxer needs (a raw H.264 stream has none).
    command.args(["-f", "matroska"]).arg(path);
    run_menu_video(command, path).await
}

/// The menu clips' peak-rate limit (the disc maximum): a moving
/// background or the HD intro must not exceed what the player reads.
fn menu_vbv(spec: &MenuClipSpec) -> String {
    if spec.maxrate_kbps == 0 || spec.vbv_bufsize_kbps == 0 {
        return String::new();
    }
    format!(
        ":vbv-maxrate={}:vbv-bufsize={}",
        spec.maxrate_kbps, spec.vbv_bufsize_kbps
    )
}

async fn encode_menu_video(
    path: &Path,
    spec: &MenuClipSpec,
    duration_secs: f64,
) -> Result<(), RenderError> {
    let rate = format!("{}/{}", spec.fps.num, spec.fps.den);
    if spec.transition.is_some() {
        return encode_menu_video_with_transition(path, spec, duration_secs).await;
    }
    // 1080p50/59.94 menus need Level 4.2 even on AVCHD (DVD) media.
    let level = if spec.capacity.is_blu_ray() || (spec.height >= 1080 && spec.fps.as_f64() > 31.0) {
        "4.2"
    } else {
        "4.1"
    };
    let keyint = (spec.fps.as_f64().round() as u32).max(24);
    // x264 downgrades all-black ultrafast output to Constrained Baseline unless
    // the profile is pinned in x264 itself. HDMV expects High profile.
    let x264_params = format!(
        "profile=high:keyint={keyint}:min-keyint={keyint}:scenecut=0:open-gop=0:bluray-compat=1{}{}",
        menu_vbv(spec),
        menu_x264_colour(spec)
    );
    let head = menu_video_head(spec);
    let mut command = Command::from(kinodisc_toolchain::encoder_command(
        resolve_binary("ffmpeg"),
        spec.cpu,
    ));
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    match &spec.video {
        MenuClipVideo::Black => {
            let filter = format!("color=c=black:s={}x{}:r={rate}", spec.width, spec.height);
            command.args(["-f", "lavfi", "-i", &filter]);
        }
        MenuClipVideo::Image(image) => {
            command.args(["-loop", "1"]);
            push_file_input(&mut command, image);
        }
        MenuClipVideo::Video {
            path: source,
            in_ms,
            out_ms,
            ..
        } => {
            command.args(["-stream_loop", "-1"]);
            if *in_ms > 0 {
                command.args(["-ss", &format!("{:.3}", *in_ms as f64 / 1000.0)]);
            }
            push_file_input(&mut command, source);
            if let Some(duration) = menu_video_clip_duration(*in_ms, *out_ms) {
                command.args(["-t", &format!("{duration:.3}")]);
            }
        }
    }
    if spec.overlays.is_empty() {
        command.args(["-t", &format!("{duration_secs:.3}")]);
        if !matches!(spec.video, MenuClipVideo::Black) {
            let video_filter = format!(
                "{head}scale={}:{}:force_original_aspect_ratio=decrease,                 pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=black,fps={rate},{}",
                spec.width,
                spec.height,
                spec.width,
                spec.height,
                menu_tail(spec)
            );
            command.args(["-vf", &video_filter]);
        } else {
            command.args(["-vf", &menu_tail(spec)]);
        }
    } else {
        let mut filter_graph = vec![format!(
            "[0:v]{head}scale={}:{}:force_original_aspect_ratio=decrease,             pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=black,fps={rate},             format=yuv420p,trim=duration={duration_secs:.3},             setpts=PTS-STARTPTS[base]",
            spec.width, spec.height, spec.width, spec.height
        )];
        let mut current = "base".to_string();
        for (index, overlay) in spec.overlays.iter().enumerate() {
            let input = index + 1;
            command.args(["-stream_loop", "-1"]);
            if overlay.source_start_ms > 0 {
                command.args([
                    "-ss",
                    &format!("{:.3}", overlay.source_start_ms as f64 / 1000.0),
                ]);
            }
            push_file_input(&mut command, &overlay.path);
            filter_graph.push(menu_overlay_filter(input, overlay, &rate));
            filter_graph.push(format!(
                "[{current}][ov{index}]overlay={}:{}:eof_action=repeat:shortest=0[v{index}]",
                overlay.x, overlay.y
            ));
            current = format!("v{index}");
        }
        filter_graph.push(format!("[{current}]{}[out]", menu_tail(spec)));
        command.args(["-filter_complex", &filter_graph.join(";")]);
        command.args(["-map", "[out]", "-t", &format!("{duration_secs:.3}")]);
    }
    command.args([
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-profile:v",
        "high",
        "-level",
        level,
        "-pix_fmt",
        "yuv420p",
        "-x264-params",
        &x264_params,
    ]);
    command.args(menu_colour(spec).output_args());
    if spec.interlaced {
        command.args(["-flags", "+ildct+ilme"]);
    }
    if spec.psf {
        command.args(["-x264opts", "fake-interlaced=1:pic-struct=1"]);
    }
    command.args(["-progress", "pipe:1", "-nostats"]);
    // Matroska keeps the timestamps the muxer needs (a raw H.264 stream has none).
    command.args(["-f", "matroska"]).arg(path);
    run_menu_video(command, path).await
}

async fn encode_hd_menu_audio(
    path: &Path,
    spec: &MenuClipSpec,
    duration_secs: f64,
) -> Result<(), RenderError> {
    let mut command = Command::from(kinodisc_toolchain::encoder_command(
        resolve_binary("ffmpeg"),
        spec.cpu,
    ));
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    let mut filters = Vec::new();
    if let Some(audio) = &spec.audio {
        if audio.loop_audio {
            command.args(["-stream_loop", "-1"]);
        }
        if audio.start_ms > 0 {
            command.args(["-ss", &format!("{:.3}", audio.start_ms as f64 / 1000.0)]);
        }
        push_file_input(&mut command, &audio.path);
        command.args(["-t", &format!("{duration_secs:.3}")]);
        if audio.gain_db != 0.0 {
            filters.push(format!("volume={}dB", audio.gain_db));
        }
        if audio.fade_in_ms > 0 {
            filters.push(format!(
                "afade=t=in:st=0:d={:.3}",
                audio.fade_in_ms as f64 / 1000.0
            ));
        }
        if audio.fade_out_ms > 0 {
            let start = (duration_secs - audio.fade_out_ms as f64 / 1000.0).max(0.0);
            filters.push(format!(
                "afade=t=out:st={start:.3}:d={:.3}",
                audio.fade_out_ms as f64 / 1000.0
            ));
        }
        if !audio.loop_audio {
            // Keep the AC-3 track aligned with the menu clip even when the
            // configured music is shorter than the menu duration.
            filters.push("apad".to_string());
        }
    } else {
        command.args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            &format!("{duration_secs:.3}"),
        ]);
    }
    if let Some(transition) = &spec.transition {
        filters.push(format!("adelay={}:all=1", transition.duration_ms));
    }
    command.args(["-vn"]);
    filters.push(kinodisc_toolchain::channel_layout_filter(2));
    command.args(["-af", &filters.join(",")]);
    command.args(["-c:a", "ac3", "-b:a", "192k", "-ar", "48000", "-ac", "2"]);
    // Pass the OsStr path itself; never fall back to a CWD-relative name.
    command.arg(path);
    run_menu_ffmpeg(command, path, "audio").await
}

/// A menu clip that shows no new frame, time or byte for this long is stuck
/// (the DVD menus were, 1.3.0 QA). Longer than the DVD one: a 1080p menu with
/// many cards starts slowly while episodes are encoded beside it.
const HD_MENU_STALL: Duration = Duration::from_secs(180);
const HD_MENU_TRIES: u32 = 3;

/// Encodes a menu clip (`command` ends in `-progress pipe:1`), stopping and
/// repeating it when it stops advancing.
async fn run_menu_video(mut command: Command, path: &Path) -> Result<(), RenderError> {
    use std::process::Stdio;
    use std::sync::atomic::AtomicU64;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for attempt in 1..=HD_MENU_TRIES {
        let mut child = command.spawn()?;
        let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(RenderError::Encode(
                "no se pudo leer la salida de FFmpeg".to_string(),
            ));
        };
        let started = Instant::now();
        let activity = Arc::new(AtomicU64::new(0));
        let seen = Arc::clone(&activity);
        let progress = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let mut last: [String; 3] = Default::default();
            while let Ok(Some(line)) = lines.next_line().await {
                if kinodisc_dvd::progress_advanced(&line, &mut last) {
                    seen.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
                }
            }
        });
        let errors = tokio::spawn(async move {
            let mut buffer = Vec::new();
            let _ = stderr.read_to_end(&mut buffer).await;
            String::from_utf8_lossy(&buffer).into_owned()
        });
        // One wait for the whole encode: a tick must not restart it.
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        let finished = loop {
            tokio::select! {
                status = child.wait() => break Some(status?),
                _ = ticker.tick() => {
                    let elapsed = started.elapsed();
                    let quiet = elapsed
                        .saturating_sub(Duration::from_millis(activity.load(Ordering::Relaxed)));
                    if elapsed > AUX_FFMPEG_TIMEOUT || quiet > HD_MENU_STALL {
                        break None;
                    }
                }
            }
        };
        let Some(status) = finished else {
            let timed_out = started.elapsed() > AUX_FFMPEG_TIMEOUT;
            let _ = child.kill().await;
            progress.abort();
            errors.abort();
            if timed_out || attempt == HD_MENU_TRIES {
                return Err(RenderError::Encode(
                    "FFmpeg dejó de avanzar al generar el video del menú HDMV".to_string(),
                ));
            }
            continue;
        };
        let _ = progress.await;
        let stderr = errors.await.unwrap_or_default();
        if !status.success() {
            return Err(RenderError::Encode(format!(
                "FFmpeg no pudo generar el video del menú HDMV: {}",
                stderr.trim()
            )));
        }
        break;
    }
    if !path.is_file() || std::fs::metadata(path)?.len() == 0 {
        return Err(RenderError::Encode(
            "FFmpeg no generó el video del menú HDMV".to_string(),
        ));
    }
    Ok(())
}

async fn run_menu_ffmpeg(
    mut command: Command,
    path: &Path,
    label: &str,
) -> Result<(), RenderError> {
    command.kill_on_drop(true);
    let output = timeout(AUX_FFMPEG_TIMEOUT, command.output())
        .await
        .map_err(|_| {
            RenderError::Encode(format!(
                "FFmpeg agotó el tiempo al generar el {label} del menú HDMV"
            ))
        })??;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(RenderError::Encode(format!(
            "FFmpeg no pudo generar el {label} del menú HDMV: {}",
            stderr.trim()
        )));
    }
    if !path.is_file() || std::fs::metadata(path)?.len() == 0 {
        return Err(RenderError::Encode(format!(
            "FFmpeg no generó el {label} del menú HDMV"
        )));
    }
    Ok(())
}

/// Navigation files are small. Refuse unexpectedly large files so a bad path
/// can never turn into a multi-gigabyte allocation; media streams use the
/// streaming injector instead.
const MAX_BUFFERED_BDMV_NAV_BYTES: u64 = 16 * 1024 * 1024;

struct EpisodePlayback {
    episode: EpisodeId,
    object: u16,
    first_mark: u16,
    in_time: u32,
    out_time: u32,
}

/// Episode ranges from the full movie playlist, in disc order.
fn plan_episode_playback(
    bdmv_root: &Path,
    order: &[&kinodisc_domain::Episode],
    episode_marks: &HashMap<EpisodeId, u16>,
    first_object: u16,
) -> Vec<EpisodePlayback> {
    let Ok(mpls) = std::fs::read(bdmv_root.join("PLAYLIST/00000.mpls")) else {
        return Vec::new();
    };
    let Ok(timeline) = kinodisc_hdmv::episodes::read_mpls_timeline(&mpls) else {
        return Vec::new();
    };
    let mut plan = Vec::new();
    for (index, episode) in order.iter().enumerate() {
        let Some(&mark) = episode_marks.get(&episode.id) else {
            return Vec::new();
        };
        let Some(&in_time) = timeline.marks.get(mark as usize) else {
            return Vec::new();
        };
        let out_time = order
            .get(index + 1)
            .and_then(|next| episode_marks.get(&next.id))
            .and_then(|next| timeline.marks.get(*next as usize).copied())
            .unwrap_or(timeline.out_time);
        if out_time <= in_time {
            return Vec::new();
        }
        plan.push(EpisodePlayback {
            episode: episode.id,
            object: first_object.saturating_add(index as u16),
            first_mark: mark,
            in_time,
            out_time,
        });
    }
    plan
}

/// Writes one playlist and one MovieObject per planned episode. Runs after
/// the menu objects were appended (object numbers are fixed by the plan).
fn attach_episode_playback(
    bdmv_root: &Path,
    plan: &[EpisodePlayback],
    project: &Project,
    root_object: u16,
) -> Result<(), RenderError> {
    let menu_error = |error: kinodisc_hdmv::BdmvError| RenderError::Menu(error.to_string());
    let movie = read_bdmv_file(&bdmv_root.join("PLAYLIST/00000.mpls"))?;
    let movie_object_path = bdmv_root.join("MovieObject.bdmv");
    let mut movie_object = read_bdmv_file(&movie_object_path)?;
    for (index, item) in plan.iter().enumerate() {
        let playlist = next_bdmv_number(&bdmv_root.join("PLAYLIST"), "mpls")?;
        let bytes = kinodisc_hdmv::episodes::derive_range_mpls(&movie, item.in_time, item.out_time)
            .map_err(menu_error)?;
        let name = format!("{playlist:05}.mpls");
        write_bdmv_file(&bdmv_root.join("PLAYLIST").join(&name), &bytes)?;
        let backup = bdmv_root.join("BACKUP/PLAYLIST");
        if backup.is_dir() {
            write_bdmv_file(&backup.join(&name), &bytes)?;
        }
        let post = project
            .episode(item.episode)
            .map(|episode| episode.post_action)
            .unwrap_or_default();
        let exit = match (post, plan.get(index + 1)) {
            (kinodisc_domain::PostAction::NextEpisode, Some(next)) => {
                jump_object(u32::from(next.object))
            }
            _ => jump_object(u32::from(root_object)),
        };
        // A track marked «on at the start» (isDefault) is turned on when the
        // episode starts: the disc has to say so with a SetStream command (a
        // flag on the track alone is left to the player; F-601). Episodes
        // without one leave the viewer's choice as it is.
        let subtitles_on = project.episode(item.episode).and_then(|episode| {
            avchd_subtitle_tracks(project, episode)
                .iter()
                .position(|track| track.is_default)
                .and_then(|position| u8::try_from(position).ok())
        });
        let before: Vec<HdmvCommand> = subtitles_on.map(set_subtitle_stream).into_iter().collect();
        let (updated, object) = kinodisc_hdmv::episodes::append_episode_object_with(
            &movie_object,
            playlist,
            &before,
            exit,
        )
        .map_err(menu_error)?;
        if object != item.object {
            return Err(RenderError::Menu(format!(
                "el objeto de episodio esperado era {}, pero se creó {object}",
                item.object
            )));
        }
        movie_object = updated;
    }
    write_bdmv_file(&movie_object_path, &movie_object)?;
    let backup = bdmv_root.join("BACKUP/MovieObject.bdmv");
    if backup.is_file() {
        write_bdmv_file(&backup, &movie_object)?;
    }
    Ok(())
}

/// The width a TV shows a stored SD picture at (720 wide, non-square
/// pixels); `None` for HD pictures, whose pixels are square.
fn shown_width(width: u32, height: u32, aspect: kinodisc_domain::AspectRatio) -> Option<u32> {
    if width != 720 || !(height == 480 || height == 576) {
        return None;
    }
    let (wide, tall) = match aspect {
        kinodisc_domain::AspectRatio::SixteenNine => (16, 9),
        kinodisc_domain::AspectRatio::FourThree => (4, 3),
    };
    Some(height * wide / tall)
}

/// dvdauthor's and spumux's name for the disc's TV standard.
fn dvd_video_format(standard: kinodisc_domain::TvStandard) -> &'static str {
    match standard {
        kinodisc_domain::TvStandard::Ntsc => "NTSC",
        kinodisc_domain::TvStandard::Pal => "PAL",
    }
}

fn read_bdmv_file(path: &Path) -> Result<Vec<u8>, RenderError> {
    let length = std::fs::metadata(path)
        .map_err(|error| RenderError::Menu(format!("no se pudo leer {}: {error}", path.display())))?
        .len();
    if length > MAX_BUFFERED_BDMV_NAV_BYTES {
        return Err(RenderError::Menu(format!(
            "{} supera el límite de navegación BDMV de 16 MiB",
            path.display()
        )));
    }
    std::fs::read(path)
        .map_err(|error| RenderError::Menu(format!("no se pudo leer {}: {error}", path.display())))
}

fn write_bdmv_file(path: &Path, bytes: &[u8]) -> Result<(), RenderError> {
    std::fs::write(path, bytes).map_err(|error| {
        RenderError::Menu(format!("no se pudo escribir {}: {error}", path.display()))
    })
}

fn next_bdmv_number(directory: &Path, extension: &str) -> Result<u16, RenderError> {
    let mut max = None;
    if let Ok(entries) = std::fs::read_dir(directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some(extension) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
                continue;
            };
            if stem.len() != 5 || !stem.chars().all(|character| character.is_ascii_digit()) {
                continue;
            }
            if let Ok(number) = stem.parse::<u16>() {
                max = Some(max.map_or(number, |current: u16| current.max(number)));
            }
        }
    }
    let next = max.map_or(0, |value| value.saturating_add(1));
    if next == u16::MAX {
        return Err(RenderError::Menu(
            "se agotaron los números de lista de reproducción o clip BDMV".to_string(),
        ));
    }
    Ok(next)
}

fn write_placeholder_background(path: &Path, width: u32, height: u32) -> Result<(), RenderError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image::RgbaImage::from_pixel(width, height, image::Rgba([16, 24, 40, 255]))
        .save(path)
        .map_err(RenderError::from)?;
    Ok(())
}

fn write_transparent_overlay(path: &Path, width: u32, height: u32) -> Result<(), RenderError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image::RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 0]))
        .save(path)
        .map_err(RenderError::from)?;
    Ok(())
}

/// F-875: lines marked italic or bold whose face this system lacks are drawn
/// with the track's face; say so instead of changing the look in silence.
async fn warn_missing_faces(
    events: &EventSink,
    episode: u16,
    label: &str,
    cues: &[kinodisc_subtitle::SubtitleCue],
    style: &kinodisc_subtitle::SubtitleStyle,
) {
    let missing = kinodisc_subtitle::missing_faces(cues, style);
    if missing.is_empty() {
        return;
    }
    warn(
        events,
        "W_SUBTITLE_FACE_MISSING",
        format!(
            "Episodio {episode}: la pista «{label}» tiene líneas en {} y la fuente «{}» no tiene esa variante en este equipo; se dibujan con la letra normal.",
            missing.join(" y "),
            style.font_family
        ),
    )
    .await;
}

/// «Copiar» asked for but refused by the plan: the encode stage says so
/// too, not only the plan block at the top of the log (F-904, F-934).
async fn log_copy_refused(events: &EventSink, episode: &Episode) {
    if episode.video_mode == kinodisc_domain::VideoEncodeMode::Copy {
        log(
            events,
            format!(
                "«{}»: el vídeo no se puede copiar sin recodificar y se codifica (el motivo está en el aviso del plan).",
                episode.title
            ),
        )
        .await;
    }
}

async fn log(events: &EventSink, message: String) {
    let _ = events
        .send(JobEventKind::Log {
            level: kinodisc_jobs::LogLevel::Info,
            message,
        })
        .await;
}

async fn warn(events: &EventSink, code: &str, message: String) {
    let _ = events
        .send(JobEventKind::Warning {
            code: code.to_string(),
            message,
        })
        .await;
}

async fn stage(events: &EventSink, stage: JobStage, label: &str) {
    let _ = events
        .send(JobEventKind::StageStarted {
            stage,
            label: label.to_string(),
        })
        .await;
}

async fn progress(events: &EventSink, stage: JobStage, permille: u16) {
    let _ = events
        .send(JobEventKind::Progress {
            stage,
            permille,
            fps: None,
            speed: None,
            eta_secs: None,
        })
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trim_that_leaves_no_video_is_named() {
        // A start on the last instants of an 8.021 s file.
        let problem = trim_problem(1, "Playa", Some(8008), None, Some(8021)).expect("refused");
        assert!(problem.contains("episodio 1 «Playa»"), "{problem}");
        assert!(
            problem.contains("0:08.008") && problem.contains("0:08.021"),
            "{problem}"
        );
        // A trim end past the file counts as the end of the file.
        assert!(trim_problem(2, "x", Some(7800), Some(9000), Some(8021)).is_some());
        // Half a second left is enough; so is no trim, or an unknown length.
        assert!(trim_problem(1, "x", Some(7521), None, Some(8021)).is_none());
        assert!(trim_problem(1, "x", Some(1960), Some(5964), Some(8021)).is_none());
        assert!(trim_problem(1, "x", None, None, Some(8021)).is_none());
        assert!(trim_problem(1, "x", Some(0), None, Some(100)).is_none());
        assert!(trim_problem(1, "x", Some(9000), None, None).is_none());
    }

    fn test_directory(label: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "kinodisc-render-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("test directory");
        path
    }

    #[test]
    fn episodes_at_a_time_follow_the_cpu_choice() {
        // DVD: the historical quarter of the threads stays the default.
        assert_eq!(dvd_jobs_for(CpuUsage::Balanced, 12), 3);
        assert_eq!(dvd_jobs_for(CpuUsage::Balanced, 4), 1);
        assert_eq!(dvd_jobs_for(CpuUsage::Background, 32), 1);
        assert_eq!(dvd_jobs_for(CpuUsage::Full, 12), 4);
        assert_eq!(dvd_jobs_for(CpuUsage::Full, 2), 1);
        // AVCHD SD (480i/576i): two at a time from 8 threads up.
        assert_eq!(hd_jobs_for(CpuUsage::Balanced, 12, true, false), 2);
        assert_eq!(hd_jobs_for(CpuUsage::Balanced, 4, true, false), 1);
        assert_eq!(hd_jobs_for(CpuUsage::Full, 12, true, false), 3);
        assert_eq!(hd_jobs_for(CpuUsage::Full, 4, true, false), 1);
        assert_eq!(hd_jobs_for(CpuUsage::Background, 12, true, false), 1);
        // 1080: one at a time unless every core is asked for.
        assert_eq!(hd_jobs_for(CpuUsage::Balanced, 12, false, false), 1);
        assert_eq!(hd_jobs_for(CpuUsage::Full, 12, false, false), 2);
        // A GPU encoder always works alone.
        assert_eq!(hd_jobs_for(CpuUsage::Full, 32, true, true), 1);
    }

    #[test]
    fn menu_clip_out_point_and_overlay_loop_are_applied_to_filters() {
        assert_eq!(menu_video_clip_duration(1_000, Some(3_500)), Some(2.5));
        assert_eq!(menu_video_clip_duration(1_000, Some(500)), None);
        let overlay = MenuClipOverlay {
            path: PathBuf::from("/tmp/overlay.mp4"),
            source_start_ms: 2_000,
            loop_duration_ms: 1_500,
            x: 10,
            y: 20,
            width: 320,
            height: 180,
            colour: None,
        };
        let filter = menu_overlay_filter(2, &overlay, "30000/1001");
        assert!(filter.contains("trim=duration=1.500"));
        assert!(filter.contains("loop=loop=-1:size=45"));
        assert!(filter.contains("scale=320:180"));
        assert!(filter.contains("[ov1]"));
    }

    #[tokio::test]
    async fn source_fingerprint_hashes_the_whole_file_and_ignores_mtime_only() {
        let root = test_directory("fingerprint");
        let source = root.join("source.bin");
        let mut bytes = vec![1u8; 2 * 1024 * 1024 + 17];
        std::fs::write(&source, &bytes).expect("source");
        let first = source_fingerprint(&source).await.expect("fingerprint");
        assert!(first.starts_with("fp2:"));
        assert_eq!(
            first,
            source_fingerprint(&source)
                .await
                .expect("stable fingerprint")
        );

        // A change in the middle must invalidate the cache even when the file
        // size and mtime are unchanged.
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&source, &bytes).expect("changed source");
        let changed = source_fingerprint(&source)
            .await
            .expect("changed fingerprint");
        assert_ne!(first, changed);

        let handle = std::fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .expect("open source");
        handle
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(2))
            .expect("mtime");
        drop(handle);
        assert_eq!(
            changed,
            source_fingerprint(&source)
                .await
                .expect("mtime-only fingerprint")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn old_slideshows_are_known_by_their_cache_name() {
        assert!(is_old_slideshow(Path::new(
            "/cache/slideshow-bb4ca1f214a415ebe1792c1667f1c59d.mp4"
        )));
        assert!(!is_old_slideshow(Path::new(
            "/videos/slideshow-holiday.mp4"
        )));
        assert!(!is_old_slideshow(Path::new("/videos/film.mp4")));
    }

    #[tokio::test]
    async fn cached_artifact_copies_or_links_and_registers_the_blob() {
        let root = test_directory("cache");
        let store = Store::open(root.join("store.db")).expect("store");
        let source = root.join("source.mpg");
        std::fs::write(&source, b"rendered artifact").expect("source");
        let key = ArtifactKey {
            kind: CacheArtifactKind::Episode,
            source_fingerprint: "fp2:test".to_string(),
            inputs_hash: "inputs".to_string(),
            target_profile: "dvd:test:1".to_string(),
            target_bitrate: 4000,
            audio_params_hash: "audio".to_string(),
            encoder_rev: ENCODER_REV,
            toolchain_hash: "ffmpeg-test".to_string(),
        };
        let target = cached_artifact_path(&store, &key, "mpg", &source, 1234)
            .await
            .expect("cached artifact");
        assert_eq!(
            std::fs::read(&target).expect("cached bytes"),
            b"rendered artifact"
        );
        let cached = match store.lookup_artifact(&key) {
            CacheLookup::Hit(artifact) => artifact,
            other => panic!("expected cache hit, got {other:?}"),
        };
        assert_eq!(PathBuf::from(cached.artifact_path), target);
        assert_eq!(cached.duration_ms, 1234);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn episode_buttons_use_chapter_marks_before_jumping_to_the_movie() {
        let episode = EpisodeId::from_u128(7);
        let mut episode_marks = HashMap::new();
        episode_marks.insert(episode, 3);
        let chapter_marks = HashMap::new();
        let menu_objects = HashMap::new();
        let context = HdMenuContext {
            episode_marks: &episode_marks,
            chapter_marks: &chapter_marks,
            menu_objects: &menu_objects,
            episode_objects: &HashMap::new(),
            intro_object: None,
        };
        let commands = hdmv_commands(&ButtonAction::PlayEpisode { episode }, &context);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].dst, 0);
        assert_eq!(commands[0].src, 3);
        assert_eq!(commands[0].opcode(), kinodisc_hdmv::OP_SET_GPR);
        assert_eq!(commands[1].opcode(), kinodisc_hdmv::OP_JUMP_TITLE);
        assert_eq!(commands[1].dst, 1);
    }

    #[test]
    fn stream_buttons_compile_to_set_stream_commands() {
        let (episode_marks, chapter_marks) = (HashMap::new(), HashMap::new());
        let (menu_objects, episode_objects) = (HashMap::new(), HashMap::new());
        let context = HdMenuContext {
            episode_marks: &episode_marks,
            chapter_marks: &chapter_marks,
            menu_objects: &menu_objects,
            episode_objects: &episode_objects,
            intro_object: None,
        };
        let audio = hdmv_commands(&ButtonAction::SetAudioTrack { track: 1 }, &context);
        // Five commands: read PSR2, then the audio change with the subtitle
        // display flag off or on (a compare skips the other).
        assert_eq!(audio.len(), 5);
        assert_eq!(audio[2], kinodisc_hdmv::set_audio_stream(1));
        assert_eq!(
            audio[4].dst,
            kinodisc_hdmv::set_audio_stream(1).dst | 0x4000
        );
        // Stream numbers are one-based on disc; bits 15/14 select and show.
        let on = hdmv_commands(&ButtonAction::SetSubtitleTrack { track: Some(1) }, &context);
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].opcode(), kinodisc_hdmv::OP_SET_STREAM);
        assert_eq!(on[0].dst, 0x0000_C002);
        let off = hdmv_commands(&ButtonAction::SetSubtitleTrack { track: None }, &context);
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].opcode(), kinodisc_hdmv::OP_SET_STREAM);
        assert_eq!(off[0].dst & 0x0000_C000, 0);
    }

    #[test]
    fn hd_intro_returns_to_the_menu_and_an_idle_menu_plays_it() {
        use kinodisc_hdmv::native::{build_index_bdmv, build_movie_object};
        let root = std::env::temp_dir().join(format!("kinodisc-hd-intro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("BACKUP")).unwrap();
        let movie = build_movie_object(&[set_gpr(0, 0)]).unwrap();
        let (movie, menu) = kinodisc_hdmv::append_menu_movie_object(&movie, 1).unwrap();
        let (movie, intro) = kinodisc_hdmv::append_menu_movie_object(&movie, 2).unwrap();
        assert_eq!((menu, intro), (1, 2));
        for dir in [root.clone(), root.join("BACKUP")] {
            std::fs::write(dir.join("MovieObject.bdmv"), &movie).unwrap();
            std::fs::write(dir.join("index.bdmv"), build_index_bdmv(menu, menu)).unwrap();
        }
        wire_hd_intro_and_idle(&root, menu, Some((intro, true)), IdleAction::Intro).unwrap();
        for dir in [root.clone(), root.join("BACKUP")] {
            let objects =
                kinodisc_hdmv::movie_objects(&std::fs::read(dir.join("MovieObject.bdmv")).unwrap())
                    .unwrap();
            assert_eq!(
                objects[1].1.last(),
                Some(&jump_object(2)),
                "idle menu -> intro"
            );
            // The root plays the intro the first time only.
            assert_eq!(
                objects[1].1[..3],
                [
                    HdmvCommand::new(kinodisc_hdmv::OP_CMP_LT_IMM, INTRO_SEEN_GPR.into(), 1),
                    jump_object(2),
                    kinodisc_hdmv::play_playlist(1),
                ]
            );
            assert_eq!(
                objects[2].1,
                [
                    set_gpr(INTRO_SEEN_GPR, 1),
                    kinodisc_hdmv::play_playlist(2),
                    jump_object(1)
                ],
                "intro -> menu"
            );
            let index = std::fs::read(dir.join("index.bdmv")).unwrap();
            assert_eq!(
                &index[82 + 6..82 + 8],
                &1u16.to_be_bytes(),
                "First Play stays on the root menu"
            );
            assert_eq!(
                &index[94 + 6..94 + 8],
                &1u16.to_be_bytes(),
                "Top Menu = root"
            );
        }
        // Play All on idle (no intro): the root menu ends in title 1 from mark 0.
        for dir in [root.clone(), root.join("BACKUP")] {
            std::fs::write(dir.join("MovieObject.bdmv"), &movie).unwrap();
        }
        wire_hd_intro_and_idle(&root, menu, None, IdleAction::PlayAll).unwrap();
        let objects =
            kinodisc_hdmv::movie_objects(&std::fs::read(root.join("MovieObject.bdmv")).unwrap())
                .unwrap();
        assert_eq!(objects[1].1[1..], [set_gpr(0, 0), jump_title(1)]);
        assert_eq!(objects[2].1.last(), Some(&jump_object(2)), "untouched");
        // An intro only for idle menus: the root does not play it first.
        for dir in [root.clone(), root.join("BACKUP")] {
            std::fs::write(dir.join("MovieObject.bdmv"), &movie).unwrap();
        }
        wire_hd_intro_and_idle(&root, menu, Some((intro, false)), IdleAction::Intro).unwrap();
        let objects =
            kinodisc_hdmv::movie_objects(&std::fs::read(root.join("MovieObject.bdmv")).unwrap())
                .unwrap();
        assert_eq!(
            objects[1].1,
            [kinodisc_hdmv::play_playlist(1), jump_object(2)],
            "menu, then the intro when idle"
        );
        for dir in [root.clone(), root.join("BACKUP")] {
            std::fs::write(dir.join("MovieObject.bdmv"), &movie).unwrap();
        }
        // A menu object that does not loop is refused rather than broken.
        assert!(wire_hd_intro_and_idle(&root, 0, None, IdleAction::PlayAll).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn title_one_returns_to_the_menu_after_the_series() {
        use kinodisc_hdmv::native::build_movie_object;
        let root = std::env::temp_dir().join(format!("kinodisc-title-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("BACKUP")).unwrap();
        let series = kinodisc_hdmv::play_playlist_mark(0, 10);
        let movie = build_movie_object(&[series]).unwrap();
        let (movie, menu) = kinodisc_hdmv::append_menu_movie_object(&movie, 1).unwrap();
        for dir in [root.clone(), root.join("BACKUP")] {
            std::fs::write(dir.join("MovieObject.bdmv"), &movie).unwrap();
        }
        wire_title_one(&root, menu).unwrap();
        for dir in [root.clone(), root.join("BACKUP")] {
            let objects =
                kinodisc_hdmv::movie_objects(&std::fs::read(dir.join("MovieObject.bdmv")).unwrap())
                    .unwrap();
            assert_eq!(objects[0].1, [series, jump_object(menu.into())]);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn title_one_of_tsmuxer_returns_to_the_menu_too() {
        use kinodisc_hdmv::native::build_movie_object;
        // The object tsMuxeR 2.7.0 writes for title 1 (QA 1.3.1, F-50).
        let tsmuxer = [
            HdmvCommand::new(0x5000_0001, 10, 0),
            HdmvCommand::new(0x5040_0001, 0, 0),
            HdmvCommand::new(0x5040_0001, 0, 0),
            HdmvCommand::new(kinodisc_hdmv::OP_PLAY_PLAYLIST_PM, 0, 10),
            HdmvCommand::new(kinodisc_hdmv::OP_BREAK, 0, 0),
        ];
        let root = std::env::temp_dir().join(format!("kinodisc-title-ts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let movie = build_movie_object(&tsmuxer).unwrap();
        let (movie, menu) = kinodisc_hdmv::append_menu_movie_object(&movie, 1).unwrap();
        std::fs::write(root.join("MovieObject.bdmv"), &movie).unwrap();
        wire_title_one(&root, menu).unwrap();
        let objects =
            kinodisc_hdmv::movie_objects(&std::fs::read(root.join("MovieObject.bdmv")).unwrap())
                .unwrap();
        let mut expected = tsmuxer[..4].to_vec();
        expected.push(jump_object(menu.into()));
        assert_eq!(objects[0].1, expected);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn episode_buttons_jump_to_their_own_object_or_play_the_series() {
        let episode = EpisodeId::from_u128(7);
        let mut episode_marks = HashMap::new();
        episode_marks.insert(episode, 3);
        let mut chapter_marks = HashMap::new();
        chapter_marks.insert((episode, 2u16), 5u16);
        let menu_objects = HashMap::new();
        let mut episode_objects = HashMap::new();
        episode_objects.insert(episode, (9u16, 3u16));
        let context = HdMenuContext {
            episode_marks: &episode_marks,
            chapter_marks: &chapter_marks,
            menu_objects: &menu_objects,
            episode_objects: &episode_objects,
            intro_object: None,
        };
        let gpr = kinodisc_hdmv::episodes::EPISODE_MARK_GPR as u32;
        let play = hdmv_commands(&ButtonAction::PlayEpisode { episode }, &context);
        assert_eq!(play, vec![set_gpr(gpr as u16, 0), jump_object(9)]);
        // Chapter 3 of the episode is mark 5 of the movie, mark 2 of the
        // episode playlist.
        let chapter = hdmv_commands(
            &ButtonAction::JumpTitleChapter {
                episode,
                chapter: 2,
            },
            &context,
        );
        assert_eq!((chapter[0].dst, chapter[0].src), (gpr, 2));
        assert_eq!(chapter[1], jump_object(9));
        // Without its own object (an episode that goes on to the next one)
        // the button plays the whole series from the episode's mark.
        let none = HashMap::new();
        let context = HdMenuContext {
            episode_objects: &none,
            ..context
        };
        let play = hdmv_commands(&ButtonAction::PlayEpisode { episode }, &context);
        assert_eq!(play, vec![set_gpr(0, 3), jump_title(1)]);
    }

    #[test]
    fn episode_playback_plan_splits_the_movie_at_episode_marks() {
        use kinodisc_hdmv::native::{build_playlist_mpls, NativePlaylist, NativeStream};
        let root =
            std::env::temp_dir().join(format!("kinodisc-episode-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("PLAYLIST")).unwrap();
        let mpls = build_playlist_mpls(&NativePlaylist {
            clip_id: 0,
            in_time: 1_000,
            out_time: 901_000,
            streams: vec![NativeStream::video(0x1011)],
            marks: vec![1_000, 200_000, 451_000, 600_000],
            still_time: None,
        })
        .unwrap();
        std::fs::write(root.join("PLAYLIST/00000.mpls"), mpls).unwrap();
        let mut first: kinodisc_domain::Episode = serde_json::from_value(serde_json::json!({
            "id": EpisodeId::from_u128(1), "number": 1, "title": "a",
            "video": kinodisc_domain::AssetId::from_u128(1)
        }))
        .unwrap();
        let mut second = first.clone();
        second.id = EpisodeId::from_u128(2);
        second.number = 2;
        first.title = "uno".into();
        let order = vec![&first, &second];
        let mut marks = HashMap::new();
        marks.insert(first.id, 0u16);
        marks.insert(second.id, 2u16);
        let plan = plan_episode_playback(&root, &order, &marks, 4);
        assert_eq!(plan.len(), 2);
        assert_eq!(
            (plan[0].in_time, plan[0].out_time, plan[0].object),
            (1_000, 451_000, 4)
        );
        assert_eq!(
            (plan[1].in_time, plan[1].out_time, plan[1].object),
            (451_000, 901_000, 5)
        );
        // Missing marks fall back to the legacy behaviour.
        marks.remove(&second.id);
        assert!(plan_episode_playback(&root, &order, &marks, 4).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dvd_peaks_reach_8_mbps_inside_the_disc_limit() {
        assert_eq!(dvd_maxrate_kbps(2_000, 9_788), 8_000);
        assert_eq!(dvd_maxrate_kbps(6_000, 9_788), 9_000);
        assert_eq!(dvd_maxrate_kbps(9_000, 9_788), 9_788);
        // Several audio tracks leave less room.
        assert_eq!(dvd_maxrate_kbps(3_000, 7_500), 7_500);
        assert_eq!(dvd_maxrate_kbps(7_800, 7_500), 7_800);
    }

    #[test]
    fn repeated_episodes_get_their_own_file() {
        let dir = std::env::temp_dir().join(format!("kinodisc-own-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let shared = dir.join("shared.mpg");
        std::fs::write(&shared, b"episode").expect("shared");
        let mut used = HashSet::new();
        let first = distinct_episode_file(shared.clone(), &mut used, &dir.join("a.mpg"));
        assert_eq!(first.expect("first"), shared);
        let second =
            distinct_episode_file(shared.clone(), &mut used, &dir.join("b.mpg")).expect("second");
        assert_eq!(second, dir.join("b.mpg"));
        assert_eq!(std::fs::read(&second).expect("copy"), b"episode");
        assert_eq!(std::fs::read(&shared).expect("kept"), b"episode");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_fast_first_pass_changes_the_cache_key() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let mut project = kinodisc_project::load_project(path).expect("fixture");
        assert!(!full_first_pass(&project));
        assert_eq!(first_pass_profile(&project), ":p1fast");
        let VideoConfig::Dvd(config) = &mut project.disc.video else {
            panic!("DVD fixture");
        };
        config.full_first_pass = true;
        assert!(full_first_pass(&project));
        assert_eq!(first_pass_profile(&project), "");
    }

    #[test]
    fn disc_usage_keeps_the_real_size_next_to_the_plan() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let project = kinodisc_project::load_project(path).expect("fixture");
        let mut plan =
            kinodisc_plan::calculate_bitrate_plan(&project, &HashMap::new()).expect("plan");
        plan.capacity_bytes = 4_700_000_000;
        plan.fill_ppm = 990_000;
        // 1.3.0 planned 99 % of a DVD-5 and the image took 71 %.
        let usage = DiscUsage::new(&plan, 3_354_005_504);
        assert_eq!(usage.image_bytes, 3_354_005_504);
        assert_eq!(usage.planned_bytes, 4_653_000_000);
        assert_eq!(usage.capacity_bytes, 4_700_000_000);
    }

    #[tokio::test]
    async fn cancelled_render_stops_before_encoding() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let project = kinodisc_project::load_project(path).expect("fixture");
        let project_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects");
        let output = std::env::temp_dir().join(format!(
            "kinodisc-render-cancel-test-{}",
            std::process::id()
        ));
        let cancel = Arc::new(AtomicBool::new(true));
        let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
        let result = render_project_with_options(
            project,
            project_dir,
            output.clone(),
            JobId::new(),
            RenderOptions {
                cancel: Some(cancel),
                ..RenderOptions::default()
            },
            sender,
        )
        .await;
        while receiver.recv().await.is_some() {}
        assert!(matches!(result, Err(RenderError::Cancelled)));
        let _ = std::fs::remove_dir_all(output);
    }

    #[test]
    fn compiles_a_menu_to_an_hdmv_ig_pes_stream() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let project = kinodisc_project::load_project(path).expect("fixture");
        let menu = project.menu(project.root_menu).expect("root menu");
        let episode_marks = HashMap::new();
        let chapter_marks = HashMap::new();
        let menu_objects = HashMap::new();
        let compiled = compile_hd_menu(
            &project,
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects"),
            menu,
            None,
            HdMenuLayout {
                width: 1280,
                height: 720,
                pts_90k: HDMV_MENU_PTS_90K,
            },
            &HdMenuContext {
                episode_marks: &episode_marks,
                chapter_marks: &chapter_marks,
                menu_objects: &menu_objects,
                episode_objects: &HashMap::new(),
                intro_object: None,
            },
        )
        .expect("ig stream");
        assert_eq!(&compiled.pes[..4], &[0x00, 0x00, 0x01, 0xBD]);
        assert_eq!(compiled.m2ts[4], 0x47);
        assert!(compiled.pes.len() > 200);
        assert!(compiled
            .pes
            .windows(3)
            .any(|window| window == [0x00, 0x00, 0x01]));
        assert!(!compiled.pes_packets.is_empty());
    }

    #[test]
    fn all_templates_compile_to_hdmv_ig_pes() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let mut project = kinodisc_project::load_project(path).expect("fixture");
        let source = project.episodes[0].clone();
        project.episodes = (0..6)
            .map(|index| {
                let mut episode = source.clone();
                episode.id = kinodisc_domain::EpisodeId::new();
                episode.number = (index + 1) as u16;
                episode.title = format!("Episode {:02}", index + 1);
                episode
            })
            .collect();
        project.play_all.order = project.episodes.iter().map(|episode| episode.id).collect();
        let root_id = project.root_menu;
        project.menus.retain(|menu| menu.id == root_id);
        project.menus[0].buttons.clear();
        let project_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects");
        for template in kinodisc_menu::templates::all_templates() {
            let applied =
                kinodisc_menu::templates::apply_template(&project, template.id).expect("template");
            let mut candidate = project.clone();
            candidate.menus = applied.menus;
            candidate.root_menu = applied.root_menu;
            let episode_marks = HashMap::new();
            let chapter_marks = HashMap::new();
            let menu_objects = HashMap::new();
            let mut pages = 0usize;
            for menu in candidate
                .menus
                .iter()
                .filter(|menu| menu.template.is_some())
            {
                let compiled = compile_hd_menu(
                    &candidate,
                    &project_dir,
                    menu,
                    None,
                    HdMenuLayout {
                        width: 1280,
                        height: 720,
                        pts_90k: HDMV_MENU_PTS_90K,
                    },
                    &HdMenuContext {
                        episode_marks: &episode_marks,
                        chapter_marks: &chapter_marks,
                        menu_objects: &menu_objects,
                        episode_objects: &HashMap::new(),
                        intro_object: None,
                    },
                )
                .unwrap_or_else(|error| panic!("{}: {error:?}", template.name));
                assert!(!compiled.pes_packets.is_empty(), "{}", template.name);
                pages += 1;
            }
            assert!(pages > 0, "{} did not generate pages", template.name);
        }
    }

    fn menu_fixture() -> (kinodisc_domain::Project, kinodisc_domain::Menu) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let project = kinodisc_project::load_project(path).expect("fixture");
        let menu = project.menus[0].clone();
        (project, menu)
    }

    #[test]
    fn menu_cache_invalidates_motion_and_transition_changes() {
        let (mut project, mut menu) = menu_fixture();
        project.menus[0].motion_config = Some(kinodisc_domain::MotionMenuConfig::default());
        let base = menu_inputs_hash(&project, &menu, None).expect("hash");
        menu = project.menus[0].clone();
        if let Some(button) = menu.buttons.first_mut() {
            button.motion_preview = Some(kinodisc_domain::ButtonMotionConfig {
                source_start_ms: 0,
                loop_duration_ms: 2_000,
            });
        }
        project.menus[0] = menu.clone();
        let motion = menu_inputs_hash(&project, &menu, None).expect("motion hash");
        assert_ne!(base, motion);
        menu.transition = Some(kinodisc_domain::MenuTransition {
            asset: project.episodes[0].video,
            duration_ms: 1_500,
            easing: kinodisc_domain::TransitionEasing::Linear,
        });
        project.menus[0] = menu.clone();
        let transition = menu_inputs_hash(&project, &menu, None).expect("transition hash");
        assert_ne!(motion, transition);
    }

    fn audio_track(stream: u32, language: &str) -> kinodisc_domain::EpisodeAudio {
        kinodisc_domain::EpisodeAudio {
            source_stream: stream,
            source_path: None,
            language: language.to_string(),
            label: language.to_string(),
            gain_db: 0.0,
            ac3_kbps: 192,
            delay_ms: 0,
            format: kinodisc_domain::AudioFormat::Ac3Stereo,
            default: true,
            commentary: false,
            mastering: kinodisc_domain::AudioMastering::default(),
        }
    }

    fn fixture_episode() -> (Episode, MediaProbe) {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json");
        let project = kinodisc_project::load_project(path).expect("fixture");
        let episode = project.episodes[0].clone();
        let probe = project
            .asset(episode.video)
            .map(|asset| asset.probe.clone())
            .expect("asset");
        (episode, probe)
    }

    #[test]
    fn missing_audio_stream_is_remapped_to_existing_one() {
        let (mut episode, mut probe) = fixture_episode();
        probe.audio.truncate(1);
        let Some(real) = probe.audio.first().map(|stream| stream.index) else {
            return;
        };
        episode.audio = vec![audio_track(real + 7, "eng")];
        let (tracks, warnings) = reconcile_episode_audio(&episode, &probe);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].source_stream, real);
        assert!(warnings.iter().any(|w| w.code == "W_AUDIO_STREAM_REMAPPED"));
    }

    #[test]
    fn audio_tracks_on_silent_source_become_silence() {
        let (mut episode, mut probe) = fixture_episode();
        probe.audio.clear();
        episode.audio = vec![audio_track(1, "eng")];
        let (tracks, warnings) = reconcile_episode_audio(&episode, &probe);
        assert!(tracks.is_empty());
        assert!(warnings.iter().any(|w| w.code == "W_AUDIO_SOURCE_SILENT"));
    }

    fn avchd_audio(stream: u32, language: &str) -> AvchdAudioConfig {
        AvchdAudioConfig {
            source_stream: stream,
            bitrate_kbps: 192,
            channels: 2,
            sample_rate: 48_000,
            pre_filter: None,
            gain_db: 0.0,
            delay_ms: 0,
            duration_ms: 1_000,
            language: language.to_string(),
            copy: false,
            codec: kinodisc_avchd::AvchdAudioCodec::Ac3,
            default: true,
            commentary: false,
            silent: false,
        }
    }

    #[test]
    fn a_soundless_episode_gets_silent_tracks_in_the_disc_layout() {
        use kinodisc_avchd::AvchdAudioCodec::Ac3;
        let canonical = vec![("spa".to_string(), Ac3), ("eng".to_string(), Ac3)];
        let (silent, warnings) = harmonize_avchd_audio("Sin audio", &canonical, Vec::new(), 15_000);
        assert_eq!(silent.len(), 2);
        assert!(silent.iter().all(|track| track.silent && !track.copy));
        assert_eq!(silent[0].language, "spa");
        assert_eq!(silent[1].language, "eng");
        assert!(silent[0].default && !silent[1].default);
        assert_eq!(silent[0].duration_ms, 15_000);
        assert!(warnings.iter().all(|w| w.code == "W_AUDIO_LAYOUT_ADAPTED"));
    }

    #[test]
    fn a_known_language_wins_over_und_in_the_hd_layout() {
        use kinodisc_avchd::AvchdAudioCodec::Ac3;
        let unknown = vec![("und".to_string(), Ac3)];
        let english = vec![("eng".to_string(), Ac3)];
        assert_eq!(
            canonical_avchd_layout([unknown.clone(), english.clone(), unknown].into_iter()),
            Some(english)
        );
        let spanish = vec![("spa".to_string(), Ac3)];
        let other = vec![("fra".to_string(), Ac3)];
        // A real language is never replaced.
        assert_eq!(
            canonical_avchd_layout([spanish.clone(), other].into_iter()),
            Some(spanish)
        );
    }

    #[test]
    fn a_soundless_episode_makes_the_whole_hd_layout_ac3() {
        use kinodisc_avchd::AvchdAudioCodec::{Ac3, Dts, Lpcm};
        let passthrough = vec![("spa".to_string(), Dts), ("eng".to_string(), Lpcm)];
        let single = vec![("spa".to_string(), Ac3)];
        // Every episode has sound: pass-through codecs stay, most tracks win.
        assert_eq!(
            canonical_avchd_layout([single.clone(), passthrough.clone()].into_iter()),
            Some(passthrough.clone())
        );
        assert_eq!(canonical_avchd_layout(std::iter::empty()), None);
        assert_eq!(canonical_avchd_layout([Vec::new()].into_iter()), None);
        // One soundless episode (anywhere in the order): AC-3 throughout.
        let canonical =
            canonical_avchd_layout([passthrough.clone(), Vec::new(), single].into_iter()).unwrap();
        assert_eq!(
            canonical,
            vec![("spa".to_string(), Ac3), ("eng".to_string(), Ac3)]
        );
        // The soundless episode and the pass-through one end with one layout
        // (it used to abort: "AVCHD no puede concatenar layouts distintos").
        let layout = |configs: &[AvchdAudioConfig]| -> Vec<_> {
            configs
                .iter()
                .map(|config| (config.language.clone(), config.codec))
                .collect()
        };
        let (silent, _) = harmonize_avchd_audio("Sin audio", &canonical, Vec::new(), 1_000);
        assert_eq!(layout(&silent), canonical);
        let copied = |stream: u32, language: &str, codec| AvchdAudioConfig {
            copy: true,
            codec,
            ..avchd_audio(stream, language)
        };
        let (adapted, warnings) = harmonize_avchd_audio(
            "Ep 1",
            &canonical,
            vec![copied(1, "spa", Dts), copied(2, "eng", Lpcm)],
            1_000,
        );
        assert_eq!(layout(&adapted), canonical);
        assert!(adapted.iter().all(|config| !config.copy && !config.silent));
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn a_dvd_title_set_declares_one_channel_count_per_track() {
        // iso-137b: a stereo film followed by 5.1 episodes was declared
        // stereo for the whole title set while the episodes carried 5.1.
        // Owner's rule: a track that mixes stereo and 5.1 goes stereo.
        let (base, _) = fixture_episode();
        let mut film = base.clone();
        film.title = "Película".to_string();
        film.audio = vec![audio_track(1, "spa")];
        film.audio[0].format = kinodisc_domain::AudioFormat::Ac3Stereo;
        let mut series = base.clone();
        series.title = "Serie".to_string();
        series.audio = vec![audio_track(1, "spa"), audio_track(2, "eng")];
        series.audio[0].format = kinodisc_domain::AudioFormat::Ac3Surround51;
        series.audio[1].format = kinodisc_domain::AudioFormat::Ac3Stereo;
        let mut project = kinodisc_project::load_project(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/minimal.json"),
        )
        .expect("fixture");
        project.episodes = vec![film.clone(), series.clone()];
        assert_eq!(dvd_titleset_channels(&project), vec![2, 2]);
        project.episodes = vec![series.clone(), series.clone()];
        assert_eq!(dvd_titleset_channels(&project), vec![6, 2]);
        let (film_matched, none) = match_dvd_channels(&film, &[2, 2]);
        assert!(none.is_empty());
        assert_eq!(film_matched.audio[0].encoded_channels(), 2);
        let (down, warnings) = match_dvd_channels(&series, &[2, 2]);
        assert_eq!(down.audio[0].encoded_channels(), 2);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "W_DVD_AUDIO_CHANNELS_MATCHED");
        // `-ac 2` (FFmpeg's normalised downmix), no pan filter.
        assert_eq!(audio_encode_config(&down.audio[0], 1_000).pre_filter, None);
        let (same, none) = match_dvd_channels(&series, &[6, 2]);
        assert!(none.is_empty());
        assert_eq!(same.audio[0].encoded_channels(), 6);
    }

    #[test]
    fn silent_dvd_titles_key_the_cache_by_their_declared_tracks() {
        let (mut episode, _) = fixture_episode();
        episode.audio = vec![audio_track(1, "spa")];
        let one = silent_dvd_profile(&silent_dvd_audio(&episode, 1_000));
        episode.audio.push(audio_track(2, "eng"));
        let two = silent_dvd_profile(&silent_dvd_audio(&episode, 1_000));
        assert_ne!(one, two);
        episode.audio[1].ac3_kbps += 64;
        let louder = silent_dvd_profile(&silent_dvd_audio(&episode, 1_000));
        assert_ne!(two, louder);
        episode.audio[1].format = match episode.audio[1].format {
            kinodisc_domain::AudioFormat::Ac3Stereo => kinodisc_domain::AudioFormat::Ac3Surround51,
            kinodisc_domain::AudioFormat::Ac3Surround51 => kinodisc_domain::AudioFormat::Ac3Stereo,
        };
        let channels = silent_dvd_profile(&silent_dvd_audio(&episode, 1_000));
        assert_ne!(louder, channels);
        assert!(one.starts_with(":silent:1:"));
        // Same declaration, same key (the duration is hashed elsewhere).
        assert_eq!(
            channels,
            silent_dvd_profile(&silent_dvd_audio(&episode, 9_000))
        );
    }

    #[test]
    fn avchd_layouts_are_harmonized_instead_of_failing() {
        use kinodisc_avchd::AvchdAudioCodec::Ac3;
        let canonical = vec![("eng".to_string(), Ac3), ("spa".to_string(), Ac3)];
        // Different language and one track fewer than the first episode.
        let (adapted, warnings) =
            harmonize_avchd_audio("Ep 2", &canonical, vec![avchd_audio(1, "und")], 1_000);
        let layout: Vec<_> = adapted
            .iter()
            .map(|config| (config.language.clone(), config.codec))
            .collect();
        assert_eq!(layout, canonical);
        assert!(!adapted[1].default);
        assert!(warnings.iter().all(|w| w.code == "W_AUDIO_LAYOUT_ADAPTED"));
        assert!(warnings.len() >= 2);
        // Extra tracks are dropped.
        let (adapted, _) = harmonize_avchd_audio(
            "Ep 3",
            &canonical[..1],
            vec![avchd_audio(1, "eng"), avchd_audio(2, "fra")],
            1_000,
        );
        assert_eq!(adapted.len(), 1);
    }

    #[test]
    fn mastering_filter_combines_loudness_and_upmix() {
        let audio = kinodisc_domain::EpisodeAudio {
            source_stream: 1,
            source_path: None,
            language: "eng".to_string(),
            label: "English".to_string(),
            gain_db: 0.0,
            ac3_kbps: 448,
            delay_ms: 0,
            format: kinodisc_domain::AudioFormat::Ac3Stereo,
            default: true,
            commentary: false,
            mastering: kinodisc_domain::AudioMastering {
                loudness: Some(kinodisc_domain::LoudnessTarget {
                    target_lufs: -16.0,
                    true_peak_db: -1.5,
                    lra: 11.0,
                }),
                channel_mode: kinodisc_domain::ChannelMode::Upmix51,
                codec: None,
                passthrough: false,
            },
        };
        let filter = audio_pre_filter(&audio).expect("filter");
        assert!(
            filter.starts_with("loudnorm=I=-16.00:TP=-1.50:LRA=11.00"),
            "{filter}"
        );
        assert!(filter.contains("pan=5.1"), "{filter}");
        assert_eq!(target_audio_channels(&audio, 2), 6);
    }

    #[test]
    fn pass_through_requires_matching_codec_and_no_filters() {
        let mut audio = kinodisc_domain::EpisodeAudio {
            source_stream: 1,
            source_path: None,
            language: "eng".to_string(),
            label: "English".to_string(),
            gain_db: 0.0,
            ac3_kbps: 768,
            delay_ms: 0,
            format: kinodisc_domain::AudioFormat::Ac3Surround51,
            default: true,
            commentary: false,
            mastering: kinodisc_domain::AudioMastering {
                loudness: None,
                channel_mode: kinodisc_domain::ChannelMode::Source,
                codec: Some(kinodisc_domain::AudioCodec::Dts),
                passthrough: true,
            },
        };
        let probe = kinodisc_domain::AudioStreamInfo {
            index: 1,
            codec: "dts".to_string(),
            channels: 6,
            sample_rate: 48_000,
            bitrate_bps: Some(768_000),
            language: Some("eng".to_string()),
            title: None,
            default: true,
            commentary: false,
        };
        assert_eq!(
            audio_copy_codec(&audio, Some(&probe)),
            Some(kinodisc_avchd::AvchdAudioCodec::Dts)
        );
        audio.gain_db = 3.0;
        assert_eq!(audio_copy_codec(&audio, Some(&probe)), None);
        audio.gain_db = 0.0;
        audio.mastering.codec = Some(kinodisc_domain::AudioCodec::Lpcm);
        assert_eq!(audio_copy_codec(&audio, Some(&probe)), None);
        audio.mastering.codec = Some(kinodisc_domain::AudioCodec::Dts);
        audio.mastering.passthrough = false;
        assert_eq!(audio_copy_codec(&audio, Some(&probe)), None);
    }
}

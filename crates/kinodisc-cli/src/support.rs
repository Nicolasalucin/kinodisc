use kinodisc_domain::{
    AssetId, AssetSource, Diagnostic, MediaAsset, MediaKind, MediaProbe, Project,
};
use kinodisc_media::Ffprobe;
use kinodisc_plan::BitratePlan;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub async fn collect_probes(
    project: &Project,
    project_dir: &Path,
    refresh: bool,
    usage: kinodisc_toolchain::CpuUsage,
) -> (HashMap<AssetId, MediaProbe>, Vec<Diagnostic>) {
    let mut probes = HashMap::new();
    let mut warnings = Vec::new();
    // FFprobe is I/O-bound: probe up to four sources at once (as the renderer
    // does) and report results in project order.
    let ffprobe = Ffprobe::default().with_cpu(usage);
    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    let mut pending = tokio::task::JoinSet::new();

    for (order, asset) in project.assets.iter().enumerate() {
        probes.insert(asset.id, asset.probe.clone());
        if asset.kind != MediaKind::Video {
            continue;
        }
        let should_probe = refresh || asset.probe.duration_ms.is_none();
        if !should_probe {
            continue;
        }
        let Some(path) = asset_path(project_dir, asset) else {
            warnings.push(Diagnostic::warning(
                "W_PROBE_PATH_MISSING",
                format!(
                    "No se pudo resolver la ruta del asset {}.",
                    asset.display_name
                ),
            ));
            continue;
        };
        if !path.is_file() {
            warnings.push(Diagnostic::warning(
                "W_PROBE_FILE_MISSING",
                format!(
                    "No existe el archivo {}; se usan los metadatos guardados.",
                    kinodisc_domain::display_path(&path)
                ),
            ));
            continue;
        }
        let id = asset.id;
        let ffprobe = ffprobe.clone();
        let permits = std::sync::Arc::clone(&permits);
        pending.spawn(async move {
            let _permit = permits.acquire_owned().await;
            let result = ffprobe.probe(&path).await;
            (order, id, path, result)
        });
    }

    let mut finished = Vec::new();
    while let Some(joined) = pending.join_next().await {
        if let Ok(result) = joined {
            finished.push(result);
        }
    }
    finished.sort_by_key(|(order, ..)| *order);
    for (_, id, path, result) in finished {
        match result {
            Ok(probe) => {
                probes.insert(id, probe);
            }
            Err(error) => {
                warnings.push(Diagnostic::warning(
                    "W_PROBE_FALLBACK",
                    format!(
                        "FFprobe falló para {}: {error}; se usan los metadatos guardados.",
                        path.display()
                    ),
                ));
            }
        }
    }
    // MPEG-2 header facts, as the render reads them (F-900).
    kinodisc_render::complete_project_mpeg2_facts(project, project_dir, &mut probes).await;

    (probes, warnings)
}

pub fn asset_path(project_dir: &Path, asset: &MediaAsset) -> Option<PathBuf> {
    match &asset.source {
        AssetSource::Project => asset
            .relative_path
            .as_ref()
            .map(|relative| project_dir.join(relative)),
        AssetSource::External { absolute_path } => Some(PathBuf::from(absolute_path)),
    }
}

pub fn format_duration(duration_ms: u64) -> String {
    let total_seconds = duration_ms / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

pub fn print_plan_summary(plan: &BitratePlan, project: &kinodisc_domain::Project) {
    println!("Plan de bitrate");
    // The disc the project makes, by name (F-916: a Blu-ray said «Avchd»).
    let disc_name = if plan.avchd.is_none() {
        "DVD-Video"
    } else if project.disc.capacity.is_blu_ray() {
        "Blu-ray"
    } else {
        "AVCHD"
    };
    println!("  Disco: {disc_name}");
    println!(
        "  Capacidad: {} GB",
        kinodisc_domain::decimal(plan.capacity_bytes as f64 / 1e9, 2)
    );
    println!(
        "  Duración total de los episodios: {}",
        format_duration(plan.total_duration_ms)
    );
    match &plan.avchd {
        Some(avchd) => println!(
            "  Imagen: {} {}x{} a {} fps, {}",
            avchd.resolution.label(),
            avchd.width,
            avchd.height,
            kinodisc_domain::decimal(avchd.frame_rate.as_f64(), 3),
            if avchd.interlaced {
                "entrelazada"
            } else {
                "progresiva"
            }
        ),
        None => println!(
            "  Perfil: {}",
            match plan.profile {
                kinodisc_domain::DvdProfile::HalfD1 => "medio D1 (352 de ancho)",
                kinodisc_domain::DvdProfile::D1 => "D1 (720 de ancho)",
                kinodisc_domain::DvdProfile::Auto => "automático",
            }
        ),
    }
    // The rate the episodes really get, averaged by length: with every
    // episode fixed, `video_kbps` is the disc's maximum (F-1100).
    let total_ms: u64 = plan.per_episode.iter().map(|entry| entry.duration_ms).sum();
    let average_kbps = plan
        .per_episode
        .iter()
        .map(|entry| u64::from(entry.video_kbps) * entry.duration_ms)
        .sum::<u64>()
        .checked_div(total_ms)
        .unwrap_or(u64::from(plan.video_kbps));
    println!(
        "  Vídeo: hasta {} kbps de promedio",
        kinodisc_plan::grouped(average_kbps as u32)
    );
    println!(
        "  Llenado previsto: hasta {} % del disco (objetivo {} %)",
        kinodisc_domain::percent_text(plan.fill_ppm as f64 / 10_000.0),
        kinodisc_domain::decimal(project.budget.disc_fill_ppm() as f64 / 10_000.0, 1)
    );
    println!("  Viable: {}", if plan.feasible { "sí" } else { "no" });
    for warning in &plan.warnings {
        println!("  Aviso {}: {}", warning.code, warning.message);
    }
}

use kinodisc_domain::Project;
use kinodisc_store::{RecentProject, RecentProjectInput, Store};

#[tauri::command(async)]
#[specta::specta]
pub fn recent_projects_list(limit: Option<u32>) -> Result<Vec<RecentProject>, String> {
    let store = Store::open_default().map_err(|error| error.to_string())?;
    let mut recents = store
        .recent_projects(limit.unwrap_or(12))
        .map_err(|error| error.to_string())?;
    for recent in &mut recents {
        recent.missing = !std::path::Path::new(&recent.file_path).is_file();
    }
    Ok(recents)
}

#[tauri::command(async)]
#[specta::specta]
pub fn recent_project_forget(file_path: String) -> Result<(), String> {
    let store = Store::open_default().map_err(|error| error.to_string())?;
    store
        .forget_recent(&file_path)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
#[specta::specta]
pub fn job_history_list(
    limit: Option<u32>,
) -> Result<Vec<kinodisc_store::JobHistoryEntry>, String> {
    let store = Store::open_default().map_err(|error| error.to_string())?;
    store
        .job_history(limit.unwrap_or(20))
        .map_err(|error| error.to_string())
}

/// The picture of a recent-project card: the root menu's still background,
/// or else the first picture the project uses, when the file exists. Videos
/// have no picture here (it would need a frame extraction at every save).
fn project_thumbnail(path: &str, project: &Project) -> Option<String> {
    use kinodisc_domain::{AssetSource, MediaKind, MenuBackground};
    let project_dir = std::path::Path::new(path).parent()?;
    let file_of = |asset: &kinodisc_domain::MediaAsset| -> Option<std::path::PathBuf> {
        if asset.kind != MediaKind::Image {
            return None;
        }
        let file = match &asset.source {
            AssetSource::Project => project_dir.join(asset.relative_path.as_ref()?),
            AssetSource::External { absolute_path } => std::path::PathBuf::from(absolute_path),
        };
        file.is_file().then_some(file)
    };
    let root = project
        .menu(project.root_menu)
        .and_then(|menu| match &menu.background {
            MenuBackground::Static { asset } => project.asset(*asset).and_then(file_of),
            MenuBackground::VideoLoop { .. } => None,
        });
    root.or_else(|| project.assets.iter().find_map(file_of))
        .map(|file| file.display().to_string())
}

/// «DVD NTSC · DVD-5», «AVCHD 720p · DVD-5», «Blu-ray 1080p · BD-25» (F-830:
/// the recent cards said «DVD-5» for an AVCHD project).
fn disc_kind_label(project: &Project) -> String {
    use kinodisc_domain::{TvStandard, VideoConfig};
    let size = project.disc.capacity.label();
    match &project.disc.video {
        VideoConfig::Dvd(_) => {
            let standard = match project.disc.standard {
                TvStandard::Ntsc => "NTSC",
                TvStandard::Pal => "PAL",
            };
            format!("DVD {standard} · {size}")
        }
        VideoConfig::Avchd(avchd) => {
            let kind = if project.disc.capacity.is_blu_ray() {
                "Blu-ray"
            } else {
                "AVCHD"
            };
            format!("{kind} {} · {size}", avchd.resolution.label())
        }
    }
}

pub fn record_project(path: &str, project: &Project) -> Result<(), String> {
    let store = Store::open_default().map_err(|error| error.to_string())?;
    store
        .record_recent(&RecentProjectInput {
            file_path: path.to_string(),
            name: project.name.clone(),
            disc_kind: disc_kind_label(project),
            thumbnail_path: project_thumbnail(path, project),
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

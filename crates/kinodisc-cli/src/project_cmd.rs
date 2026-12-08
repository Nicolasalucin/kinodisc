//! `kinodisc-cli project …`: build a whole disc project without the app
//! (new project, episodes, menu template, background, music, intro, idle
//! action). Uses the same code as the editor: `kinodisc-project::new`,
//! `kinodisc-project::import` and `kinodisc-menu::templates`. Every write
//! validates first and never saves a project with errors.

use kinodisc_domain::{
    AspectRatio, AuthoringMode, AvchdResolution, DiscCapacity, IdleAction, MediaKind,
    MenuBackground, MenuItem, Project, TvStandard, VideoConfig,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) const USAGE: &str = "\
Uso:
  kinodisc-cli project new <proyecto.json> <vídeo|carpeta> [...] [--name <nombre>]
        [--mode dvd|avchd] [--standard ntsc|pal] [--aspect 16:9|4:3]
        [--resolution 480i|576i|720p|1080i|1080p] [--capacity dvd5|dvd9|bd25|bd50]
        [--template <plantilla>]   (por defecto cinema-dark)
  kinodisc-cli project add <proyecto.json> <vídeo|carpeta> [...]
        (una carpeta agrega sus vídeos en orden natural: «2» antes que «10»;
         la plantilla se vuelve a aplicar con los episodios nuevos)
  kinodisc-cli project menu <proyecto.json> [--template <plantilla>]
        [--background <imagen|vídeo>] [--music <audio>] [--title <texto>]
        [--idle wait|play-all|intro] [--idle-seconds <N>]
        [--animate on|off]   (miniaturas de los episodios en movimiento)
        [--popup on|off]   (AVCHD y Blu-ray, experimental: menú emergente sobre
         cada episodio con Menú, Anterior, Repetir y Siguiente; se abre con
         la tecla de menú emergente, que no todos los reproductores tienen)
  kinodisc-cli project menu <proyecto.json> --none
        (sin menú: el disco empieza solo y reproduce los episodios seguidos;
         --template le vuelve a poner menú)
        (las plantillas: kinodisc-cli template --list; la de 24 episodios por
         página es compact-index)
  kinodisc-cli project intro <proyecto.json> <vídeo> [--no-skip] [--idle-only]
  kinodisc-cli project intro <proyecto.json> --remove
  kinodisc-cli project subtitles <proyecto.json> <archivo.srt|carpeta> [...]
        [--episode <N>] [--lang <código>] [--label <texto>] [--default] [--burn]
        (.srt/.ass/.ssa/.vtt; cada archivo va al episodio cuyo vídeo tiene el
         mismo nombre: «Ep 01.mkv» con «Ep 01.spa.srt»; el idioma sale de
         --lang o del nombre; --episode lo fuerza para un solo archivo;
         empiezan apagados: --default los muestra al empezar;
         --burn los dibuja en la imagen en AVCHD y Blu-ray: se ven en
         cualquier reproductor y no se pueden apagar)
  kinodisc-cli project trim <proyecto.json> <N> <inicio> <fin>
        (recorta el episodio N: inicio y fin en segundos, por ejemplo 4 o
         12.5; «-» deja ese extremo sin recortar)
  kinodisc-cli project episodes <proyecto.json> --after next|menu|stop
        (al terminar cada episodio: el siguiente, volver al menú o parar;
         los episodios nuevos siguen con el próximo)
  kinodisc-cli project gop <proyecto.json> 1|2|3
        (AVCHD/Blu-ray: una imagen completa cada 1, 2 o 3 segundos; 2 da más
         calidad a bitrate bajo; 3 es experimental (se vio
         bien en una PS4))
  kinodisc-cli project passes <proyecto.json> fast|full
        (DVD: siempre dos pasadas; full analiza el vídeo con más detalle en
         la primera y tarda bastante más)
  kinodisc-cli project picture <proyecto.json> <N|all> --preset vhs|none
        (vhs: cinta VHS o cámara vieja: conserva el entrelazado, ruido suave,
         recorta 8 líneas abajo y prioridad alta; no está medido que mejore
         la imagen. none: imagen sin ajustes)
  kinodisc-cli project detect-intro <proyecto.json> [--apply]
        (busca la intro y los créditos que se repiten entre episodios,
         comparando el sonido de cada uno con el anterior y el siguiente,
         y los que el archivo marca como capítulos (sirve con un solo
         episodio o con series distintas); --apply recorta la intro cuando está al principio y los créditos
         desde que empiezan hasta el final, con el avance del episodio
         siguiente; una intro después de una escena previa solo se informa)
  kinodisc-cli project dvd-authoring <proyecto.json> own|dvdauthor
        (own: la autoría de DVD propia de Kinodisc, experimental, sin
         DVDAuthor; por ahora solo discos sin menú, intro ni subtítulos: los
         demás siguen con DVDAuthor y el render lo avisa)
  kinodisc-cli project bitrate <proyecto.json> <N> <kbps>|auto [--peak <kbps>]
        (tasa de vídeo fija para el episodio N; los demás se reparten lo que
         queda del disco; si pasa del máximo del disco, se baja y se avisa;
         --peak limita el pico; auto lo devuelve al reparto)
  kinodisc-cli project show <proyecto.json>
Después: kinodisc-cli render <proyecto.json> -o <carpeta>";

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "m4v", "avi", "mpg", "mpeg", "ts", "m2ts", "mts", "webm", "wmv", "vob",
    "flv",
];

pub async fn run(args: &[String]) -> ExitCode {
    let result = match args.first().map(String::as_str) {
        Some("new") => new(&args[1..]).await,
        Some("add") => add(&args[1..]).await,
        Some("menu") => menu(&args[1..]).await,
        Some("trim") => trim(&args[1..]),
        Some("intro") => intro(&args[1..]).await,
        Some("episodes") => episodes(&args[1..]),
        Some("subtitles") => subtitles(&args[1..]),
        Some("gop") => gop(&args[1..]),
        Some("passes") => passes(&args[1..]),
        Some("bitrate") => bitrate(&args[1..]),
        Some("picture") => picture(&args[1..]),
        Some("detect-intro") => detect_intro(&args[1..]).await,
        Some("dvd-authoring") => dvd_authoring(&args[1..]),
        Some("show") => show(&args[1..]),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn now() -> String {
    // RFC 3339 in UTC without a date crate: seconds since the epoch.
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let days = seconds / 86_400;
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Positional values and `--option value` pairs.
type Parsed = (Vec<String>, Vec<(String, String)>);

/// Splits `args` into positional values and `--option value` pairs; flags
/// listed in `switches` take no value.
fn parse(args: &[String], switches: &[&str]) -> Result<Parsed, String> {
    let mut positional = Vec::new();
    let mut options = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if let Some(name) = arg.strip_prefix("--") {
            if switches.contains(&name) {
                options.push((name.to_string(), String::new()));
            } else {
                index += 1;
                let value = args
                    .get(index)
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| format!("Falta el valor de --{name}.\n\n{USAGE}"))?;
                options.push((name.to_string(), value.clone()));
            }
        } else {
            positional.push(arg.clone());
        }
        index += 1;
    }
    Ok((positional, options))
}

fn option<'a>(options: &'a [(String, String)], name: &str) -> Option<&'a str> {
    options
        .iter()
        .rev()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn reject_unknown(options: &[(String, String)], known: &[&str]) -> Result<(), String> {
    match options
        .iter()
        .find(|(key, _)| !known.contains(&key.as_str()))
    {
        Some((key, _)) => Err(format!("Opción desconocida: --{key}\n\n{USAGE}")),
        None => Ok(()),
    }
}

fn load(path: &str) -> Result<Project, String> {
    kinodisc_project::load_for_editing(path)
        .map_err(|error| format!("No se pudo abrir el proyecto {path}: {error}"))
}

/// Validates and writes; a project with errors is never saved.
fn save(project: &Project, path: &str) -> Result<(), String> {
    let errors: Vec<_> = project
        .validate()
        .into_iter()
        .filter(|diagnostic| diagnostic.is_error())
        .collect();
    if !errors.is_empty() {
        let list = errors
            .iter()
            .map(|error| format!("Error {}: {}", error.code, error.message))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!("{list}\nNo se guardó el proyecto."));
    }
    kinodisc_project::save_project(project, path)
        .map_err(|error| format!("No se pudo escribir {path}: {error}"))
}

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::fs::canonicalize(path)
        .map(|path| {
            // `canonicalize` adds the `\\?\` prefix on Windows; the app
            // stores plain paths.
            let text = path.display().to_string();
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
        })
        .map_err(|error| format!("No se encuentra {path}: {error}"))
}

async fn new(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &[])?;
    reject_unknown(
        &options,
        &[
            "name",
            "mode",
            "standard",
            "aspect",
            "resolution",
            "capacity",
            "template",
        ],
    )?;
    // A project without episodes is not valid (E_NO_EPISODES), so the
    // videos come with `new`.
    let [path, inputs @ ..] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    if inputs.is_empty() {
        return Err(format!(
            "Faltan los vídeos del disco.

{USAGE}"
        ));
    }
    let template = template_id(option(&options, "template").unwrap_or("cinema-dark"))?;
    if Path::new(path).exists() {
        return Err(format!("{path} ya existe; no se sobrescribe."));
    }
    let mode = match option(&options, "mode").unwrap_or("dvd") {
        "dvd" | "dvd-video" => AuthoringMode::DvdVideo,
        "avchd" | "bluray" | "blu-ray" | "hd" => AuthoringMode::Avchd,
        other => return Err(format!("Modo desconocido: {other}. Usa dvd o avchd.")),
    };
    let standard = match option(&options, "standard").unwrap_or("ntsc") {
        "ntsc" => TvStandard::Ntsc,
        "pal" => TvStandard::Pal,
        other => return Err(format!("Norma desconocida: {other}. Usa ntsc o pal.")),
    };
    let aspect = match option(&options, "aspect").unwrap_or("16:9") {
        "16:9" | "16x9" | "wide" => AspectRatio::SixteenNine,
        "4:3" | "4x3" => AspectRatio::FourThree,
        other => return Err(format!("Aspecto desconocido: {other}. Usa 16:9 o 4:3.")),
    };
    let capacity = match option(&options, "capacity").unwrap_or("dvd5") {
        "dvd5" | "dvd" => DiscCapacity::Dvd5,
        "dvd9" => DiscCapacity::Dvd9,
        "bd25" => DiscCapacity::Bd25,
        "bd50" => DiscCapacity::Bd50,
        other => {
            return Err(format!(
                "Capacidad desconocida: {other}. Usa dvd5, dvd9, bd25 o bd50."
            ))
        }
    };
    if capacity.is_blu_ray() && mode == AuthoringMode::DvdVideo {
        return Err("Un Blu-ray se crea con --mode avchd.".to_string());
    }
    // A DVD's picture size comes from its standard: a resolution given for
    // one was dropped in silence (F-1103).
    if mode == AuthoringMode::DvdVideo && option(&options, "resolution").is_some() {
        return Err(
            "--resolution es para AVCHD y Blu-ray; un DVD usa la imagen de su norma (720x480 en NTSC, 720x576 en PAL)."
                .to_string(),
        );
    }
    let resolution = match option(&options, "resolution") {
        None if capacity.is_blu_ray() => Some(AvchdResolution::R1080p),
        None => None,
        Some("480i") => Some(AvchdResolution::Sd480i),
        Some("576i") => Some(AvchdResolution::Sd576i),
        Some("720p") => Some(AvchdResolution::R720p),
        Some("1080i") => Some(AvchdResolution::R1080i),
        Some("1080p") => Some(AvchdResolution::R1080p),
        Some(other) => return Err(format!("Resolución desconocida: {other}.")),
    };
    let name = option(&options, "name")
        .map(str::to_string)
        .unwrap_or_else(|| {
            Path::new(path)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Kinodisc".to_string())
        });
    let mut project = kinodisc_project::new::new_project(
        name,
        standard,
        aspect,
        mode,
        resolution,
        None,
        &now(),
        env!("CARGO_PKG_VERSION"),
    )?;
    // The standard asked for is kept, never changed in silence (F-965):
    // 480i is NTSC only and 576i PAL only.
    if option(&options, "standard").is_some() && project.disc.standard != standard {
        return Err(format!(
            "La resolución {} no existe en {}: usa {}.",
            option(&options, "resolution").unwrap_or_default(),
            if standard == TvStandard::Pal {
                "PAL"
            } else {
                "NTSC"
            },
            if standard == TvStandard::Pal {
                "576i"
            } else {
                "480i"
            }
        ));
    }
    project.disc.capacity = capacity;
    // The rates the editor sets for each medium (AVCHD on DVD: 18 Mb/s).
    if let VideoConfig::Avchd(config) = &mut project.disc.video {
        let (maxrate, bufsize) = if capacity.is_blu_ray() {
            (38_000, 35_000)
        } else {
            (18_000, 18_000)
        };
        config.vbv_maxrate_kbps = maxrate;
        config.vbv_bufsize_kbps = bufsize;
        config.level = config.effective_level();
        project.budget.max_video_kbps = maxrate;
    }
    let added = add_videos(&mut project, inputs).await?;
    apply_template_keeping_choices(&mut project, template)?;
    save(&project, path)?;
    println!(
        "Proyecto creado: {path} ({}, {}, {added} episodio(s), {} página(s) de menú)",
        project.disc.format_name(),
        capacity.label(),
        project.menus.len()
    );
    Ok(())
}

fn template_id(name: &str) -> Result<kinodisc_domain::MenuTemplateId, String> {
    crate::template_cmd::parse_template(name).ok_or_else(|| {
        format!("No existe la plantilla «{name}». Usa `kinodisc-cli template --list`.")
    })
}

/// Applies a template (all episodes, as many pages as needed) and keeps
/// what was chosen on the old root menu: a background picked by the user,
/// the music, the title and the idle action.
fn apply_template_keeping_choices(
    project: &mut Project,
    id: kinodisc_domain::MenuTemplateId,
) -> Result<(), String> {
    let old_root = project.menu(project.root_menu).cloned();
    let result = kinodisc_menu::templates::apply_template(project, id)
        .map_err(|error| format!("No se pudo aplicar la plantilla: {error}"))?;
    for diagnostic in &result.diagnostics {
        println!("Aviso {}: {}", diagnostic.code, diagnostic.message);
    }
    project.assets.extend(result.new_assets);
    project.menus = result.menus;
    project.root_menu = result.root_menu;
    if let Some(old) = old_root.filter(|old| old.template.is_some()) {
        // Without `tpl:bg` the background was the user's own picture.
        let own_background = !old
            .items
            .iter()
            .any(|item| matches!(item, MenuItem::Shape(shape) if shape.id == "tpl:bg"));
        let title = old.items.iter().find_map(|item| match item {
            MenuItem::Text(text) if text.id == "tpl:title" => Some(text.text.clone()),
            _ => None,
        });
        for menu in &mut project.menus {
            if own_background {
                menu.background = old.background.clone();
                menu.items
                    .retain(|item| !matches!(item, MenuItem::Shape(shape) if shape.id == "tpl:bg"));
            }
            if old.audio.is_some() {
                menu.audio = old.audio.clone();
            }
        }
        let root_id = project.root_menu;
        if let Some(root) = project.menus.iter_mut().find(|menu| menu.id == root_id) {
            root.timing = old.timing;
            if let Some(title) = title {
                for item in &mut root.items {
                    if let MenuItem::Text(text) = item {
                        if text.id == "tpl:title" {
                            text.text = title.clone();
                        }
                    }
                }
            }
        }
    }
    if let Some(intro) = &mut project.first_play {
        intro.target_menu = project.root_menu;
    }
    kinodisc_project::import::sync_play_all(project);
    Ok(())
}

/// Probes and adds every video (folders in natural order); returns how many.
async fn add_videos(project: &mut Project, inputs: &[String]) -> Result<usize, String> {
    let mut files = Vec::new();
    for input in inputs {
        let path = absolute(input)?;
        if path.is_dir() {
            let found = folder_videos(&path)?;
            if found.is_empty() {
                return Err(format!("{} no tiene vídeos.", path.display()));
            }
            files.extend(found);
        } else {
            files.push(path);
        }
    }
    let stamp = now();
    for file in &files {
        let probe = probe_kind(file, MediaKind::Video).await?;
        let asset =
            kinodisc_project::import::add_asset(project, file, probe, MediaKind::Video, &stamp);
        let id = kinodisc_project::import::add_episode(project, asset)?;
        let title = project
            .episode(id)
            .map(|episode| episode.title.clone())
            .unwrap_or_default();
        println!("+ {title}");
    }
    Ok(files.len())
}

/// Videos in a folder, in natural order ("Ep 2" before "Ep 10").
fn folder_videos(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut videos: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|error| format!("No se pudo leer {}: {error}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    VIDEO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
                })
        })
        .collect();
    videos.sort_by_key(|path| natural_key(path));
    Ok(videos)
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    Number(u128, usize),
    Text(String),
}

fn natural_key(path: &Path) -> Vec<Chunk> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut chunks = Vec::new();
    let mut digits = String::new();
    let mut text = String::new();
    for character in name.chars() {
        if character.is_ascii_digit() {
            if !text.is_empty() {
                chunks.push(Chunk::Text(std::mem::take(&mut text)));
            }
            digits.push(character);
        } else {
            if !digits.is_empty() {
                let value = digits.parse().unwrap_or(u128::MAX);
                chunks.push(Chunk::Number(value, digits.len()));
                digits.clear();
            }
            text.push(character);
        }
    }
    if !digits.is_empty() {
        chunks.push(Chunk::Number(
            digits.parse().unwrap_or(u128::MAX),
            digits.len(),
        ));
    }
    if !text.is_empty() {
        chunks.push(Chunk::Text(text));
    }
    chunks
}

async fn probe_kind(path: &Path, kind: MediaKind) -> Result<kinodisc_domain::MediaProbe, String> {
    let probe = kinodisc_render::probe_for_project(path)
        .await
        .map_err(|error| format!("No se pudo analizar {}: {error}", path.display()))?;
    match kind {
        MediaKind::Video if probe.video.is_none() => {
            Err(format!("{} no tiene vídeo.", path.display()))
        }
        MediaKind::Audio if probe.audio.is_empty() => {
            Err(format!("{} no tiene audio.", path.display()))
        }
        // A file that only has the name of a picture has no size.
        MediaKind::Image
            if !probe
                .video
                .as_ref()
                .is_some_and(|picture| picture.width > 0 && picture.height > 0) =>
        {
            Err(format!("{} no es una imagen legible.", path.display()))
        }
        _ => Ok(probe),
    }
}

async fn add(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &[])?;
    reject_unknown(&options, &[])?;
    let [project_path, inputs @ ..] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    if inputs.is_empty() {
        return Err(USAGE.to_string());
    }
    let mut project = load(project_path)?;
    let added = add_videos(&mut project, inputs).await?;
    // The menus get the new episodes: the template is applied again.
    let template = project
        .menu(project.root_menu)
        .and_then(|root| root.template)
        .map(|page| page.template);
    if let Some(template) = template {
        apply_template_keeping_choices(&mut project, template)?;
    }
    save(&project, project_path)?;
    println!(
        "{added} episodio(s) agregado(s); el proyecto tiene {} y {} página(s) de menú.",
        project.episodes.len(),
        project.menus.len()
    );
    if template.is_none() {
        println!("El menú no usa plantilla: aplica una con `kinodisc-cli project menu {project_path} --template <plantilla>`.");
    }
    Ok(())
}

/// External text subtitles, matched to episodes by file name.
fn subtitles(args: &[String]) -> Result<(), String> {
    use kinodisc_project::import::{
        add_subtitle_file, subtitle_language, subtitle_matches_episode, SUBTITLE_EXTENSIONS,
    };
    let (positional, options) = parse(args, &["burn", "default"])?;
    reject_unknown(&options, &["episode", "lang", "label", "default", "burn"])?;
    let burn = options.iter().any(|(name, _)| name == "burn");
    let shown = options.iter().any(|(name, _)| name == "default");
    let label = option(&options, "label").map(str::to_string);
    let [project_path, inputs @ ..] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    if inputs.is_empty() {
        return Err(USAGE.to_string());
    }
    let is_subtitle = |path: &Path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                SUBTITLE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
            })
    };
    let mut files = Vec::new();
    for input in inputs {
        let path = absolute(input)?;
        if path.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|file| file.is_file() && is_subtitle(file))
                .collect();
            found.sort();
            files.extend(found);
        } else if is_subtitle(&path) && path.is_file() {
            files.push(path);
        } else {
            return Err(format!(
                "{} no es un subtítulo de texto (.srt, .ass, .ssa, .vtt).",
                path.display()
            ));
        }
    }
    let mut project = load(project_path)?;
    let forced = match option(&options, "episode") {
        Some(number) => {
            let number: u32 = number
                .parse()
                .map_err(|_| format!("--episode espera un número, no «{number}»."))?;
            if files.len() != 1 {
                return Err("--episode va con un solo archivo.".to_string());
            }
            Some(
                project
                    .episodes
                    .iter()
                    .find(|episode| u32::from(episode.number) == number)
                    .map(|episode| episode.id)
                    .ok_or_else(|| format!("No hay episodio {number}."))?,
            )
        }
        None => None,
    };
    let mut added = 0;
    let mut unmatched = Vec::new();
    for file in &files {
        let episode = forced.or_else(|| {
            project
                .episodes
                .iter()
                .find(|episode| subtitle_matches_episode(&project, episode, file))
                .map(|episode| episode.id)
        });
        let Some(episode) = episode else {
            unmatched.push(file.display().to_string());
            continue;
        };
        // --lang wins over the language in the file name.
        let language = option(&options, "lang")
            .map(str::to_string)
            .or_else(|| subtitle_language(file))
            .unwrap_or_else(|| "und".to_string());
        add_subtitle_file(&mut project, episode, file, &language)?;
        if let Some(target) = project.episodes.iter_mut().find(|item| item.id == episode) {
            let last = target.subtitles.len().saturating_sub(1);
            if let Some(label) = &label {
                target.subtitles[last].label = label.clone();
            }
            if shown {
                // One track shown at the start per episode: the new one.
                for (index, track) in target.subtitles.iter_mut().enumerate() {
                    track.is_default = index == last;
                }
            }
        }
        if burn {
            // One track in the picture per episode: the new one.
            if let Some(target) = project.episodes.iter_mut().find(|item| item.id == episode) {
                let last = target.subtitles.len().saturating_sub(1);
                for (index, track) in target.subtitles.iter_mut().enumerate() {
                    track.burn_in = index == last;
                }
            }
        }
        let number = project.episode(episode).map_or(0, |episode| episode.number);
        let place = if burn { ", en la imagen" } else { "" };
        println!(
            "+ episodio {number}: {} ({language}{place})",
            file.display()
        );
        added += 1;
    }
    if added == 0 {
        return Err(format!(
            "Ningún subtítulo coincide con un episodio por nombre: {}",
            unmatched.join(", ")
        ));
    }
    save(&project, project_path)?;
    for file in &unmatched {
        println!("Sin episodio con ese nombre, no se agregó: {file}");
    }
    println!("{added} subtítulo(s) agregado(s).");
    // AVCHD/Blu-ray subtitle streams go by position (1.3.9): a stream whose
    // episodes disagree on the language is named after the first.
    if matches!(project.disc.video, VideoConfig::Avchd(_)) {
        let (slots, mixed) = project.avchd_subtitle_slots();
        for slot in mixed {
            println!(
                "Aviso: la pista de subtítulos {} tiene idiomas distintos según el episodio; el disco la anuncia como «{}».",
                slot + 1,
                slots[slot]
            );
        }
    }
    Ok(())
}

/// Key frame interval of an AVCHD/Blu-ray project.
fn gop(args: &[String]) -> Result<(), String> {
    let [project_path, seconds] = args else {
        return Err(USAGE.to_string());
    };
    let value: u8 = match seconds.as_str() {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        _ => return Err(format!("El GOP es 1, 2 o 3 segundos, no «{seconds}».")),
    };
    let mut project = load(project_path)?;
    let VideoConfig::Avchd(config) = &mut project.disc.video else {
        return Err("El GOP solo se elige en proyectos AVCHD o Blu-ray.".to_string());
    };
    config.gop_seconds = value;
    save(&project, project_path)?;
    println!(
        "GOP de {seconds} s.{}",
        if value == 3 {
            " Experimental: se vio bien en una PS4 con un disco AVCHD (una prueba)."
        } else {
            ""
        }
    );
    Ok(())
}

/// Cuts an episode: start and end in seconds, `-` for no cut on that side.
fn trim(args: &[String]) -> Result<(), String> {
    let [project_path, number, start, end] = args else {
        return Err(USAGE.to_string());
    };
    let number: u32 = number
        .parse()
        .map_err(|_| format!("El episodio es un número, no «{number}»."))?;
    let millis = |value: &str| -> Result<Option<u64>, String> {
        if value == "-" {
            return Ok(None);
        }
        let seconds: f64 = value
            .replace(',', ".")
            .parse()
            .map_err(|_| format!("«{value}» no es un tiempo en segundos."))?;
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(format!("«{value}» no es un tiempo válido."));
        }
        Ok(Some((seconds * 1000.0).round() as u64))
    };
    let (start_ms, end_ms) = (millis(start)?, millis(end)?);
    let mut project = load(project_path)?;
    let duration = {
        let episode = project
            .episodes
            .iter()
            .find(|episode| u32::from(episode.number) == number)
            .ok_or_else(|| format!("No hay episodio {number}."))?;
        project
            .asset(episode.video)
            .and_then(|asset| asset.probe.duration_ms)
    };
    let first = start_ms.unwrap_or(0);
    let last = end_ms.or(duration).unwrap_or(u64::MAX);
    // The same rule as the editor: the cut leaves half a second of video.
    if last <= first.saturating_add(500) {
        return Err("El recorte tiene que dejar al menos medio segundo de vídeo.".to_string());
    }
    if let (Some(end), Some(duration)) = (end_ms, duration) {
        if end > duration {
            return Err(format!(
                "El fin ({} s) pasa del final del vídeo ({} s).",
                kinodisc_domain::decimal(end as f64 / 1000.0, 1),
                kinodisc_domain::decimal(duration as f64 / 1000.0, 1)
            ));
        }
    }
    let episode = project
        .episodes
        .iter_mut()
        .find(|episode| u32::from(episode.number) == number)
        .ok_or_else(|| format!("No hay episodio {number}."))?;
    episode.trim_start_ms = start_ms.filter(|value| *value > 0);
    episode.trim_end_ms = end_ms;
    episode.trim = None;
    save(&project, project_path)?;
    println!(
        "Episodio {number}: de {} a {}.",
        start_ms.map_or("el principio".to_string(), |value| format!(
            "{} s",
            kinodisc_domain::decimal(value as f64 / 1000.0, 3)
        )),
        end_ms.map_or("el final".to_string(), |value| format!(
            "{} s",
            kinodisc_domain::decimal(value as f64 / 1000.0, 3)
        ))
    );
    Ok(())
}

/// The first pass of a DVD project: fast (default) or full (slower).
fn passes(args: &[String]) -> Result<(), String> {
    let [project_path, kind] = args else {
        return Err(USAGE.to_string());
    };
    let full = match kind.as_str() {
        "fast" => false,
        "full" => true,
        _ => return Err(format!("La primera pasada es fast o full, no «{kind}».")),
    };
    let mut project = load(project_path)?;
    let VideoConfig::Dvd(config) = &mut project.disc.video else {
        return Err("La primera pasada solo se elige en proyectos de DVD.".to_string());
    };
    config.full_first_pass = full;
    save(&project, project_path)?;
    println!(
        "Dos pasadas, la primera {}.",
        if full {
            "completa (más lenta)"
        } else {
            "rápida"
        }
    );
    Ok(())
}

/// Kinodisc's own DVD authoring or DVDAuthor (1.3.9, item K).
fn dvd_authoring(args: &[String]) -> Result<(), String> {
    let [project_path, choice] = args else {
        return Err(USAGE.to_string());
    };
    let own = match choice.as_str() {
        "own" => true,
        "dvdauthor" => false,
        other => return Err(format!("Elige own o dvdauthor, no «{other}».")),
    };
    let mut project = load(project_path)?;
    let VideoConfig::Dvd(config) = &mut project.disc.video else {
        return Err("La autoría de DVD es de los discos DVD-Video.".to_string());
    };
    config.own_authoring = own;
    save(&project, project_path)?;
    println!(
        "{}",
        if own {
            "Autoría de DVD propia (experimental). Un disco con menú, intro o subtítulos sigue con DVDAuthor."
        } else {
            "Autoría de DVD con DVDAuthor."
        }
    );
    Ok(())
}

/// Finds the intro and the credits the episodes share (1.3.9, item H).
async fn detect_intro(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &["apply"])?;
    reject_unknown(&options, &["apply"])?;
    let [project_path] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    let apply = option(&options, "apply").is_some();
    let mut project = load(project_path)?;
    // One episode is enough when its file marks the opening and the ending
    // as chapters; the sound needs two of the same series (nightly.4).
    let has_marks = project.episodes.iter().any(|episode| {
        project
            .asset(episode.video)
            .is_some_and(|asset| asset.probe.chapters.len() >= 2)
    });
    if project.episodes.is_empty() || (project.episodes.len() < 2 && !has_marks) {
        return Err(
            "Hacen falta dos episodios de la misma serie (la intro se reconoce porque se repite) o un vídeo con capítulos que marquen la apertura y el cierre."
                .to_string(),
        );
    }
    let project_dir = absolute(project_path)?
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut order: Vec<usize> = (0..project.episodes.len()).collect();
    order.sort_by_key(|index| project.episodes[*index].number);
    let mut sounds = Vec::with_capacity(order.len());
    let mut marks = Vec::with_capacity(order.len());
    for index in &order {
        let episode = &project.episodes[*index];
        let asset = project
            .asset(episode.video)
            .ok_or_else(|| format!("El episodio {} no tiene vídeo.", episode.number))?;
        let path = crate::support::asset_path(&project_dir, asset)
            .ok_or_else(|| format!("No se encuentra el vídeo del episodio {}.", episode.number))?;
        let duration_ms = asset.probe.duration_ms.ok_or_else(|| {
            format!(
                "El vídeo del episodio {} no tiene duración conocida.",
                episode.number
            )
        })?;
        let audio_index = episode
            .audio
            .first()
            .and_then(|audio| {
                asset
                    .probe
                    .audio
                    .iter()
                    .position(|stream| stream.index == audio.source_stream)
            })
            .unwrap_or(0) as u32;
        marks.push(kinodisc_media::chapter_marks::repeats_from_chapters(
            &asset.probe.chapters,
            duration_ms,
        ));
        sounds.push(kinodisc_media::fingerprint::EpisodeSound {
            path,
            audio_index,
            duration_ms,
        });
    }
    let found = if sounds.len() >= 2 {
        println!("Comparando el sonido de {} episodios…", sounds.len());
        kinodisc_media::fingerprint::detect_repeats(&sounds)
            .await
            .map_err(|error| format!("No se pudo leer el sonido: {error}"))?
    } else {
        vec![kinodisc_media::fingerprint::Repeats::default(); sounds.len()]
    };
    let mut changed = 0usize;
    for (position, index) in order.iter().enumerate() {
        let duration = sounds[position].duration_ms;
        let (repeats, from_marks) = with_marks(found[position], marks[position]);
        let episode = &mut project.episodes[*index];
        let (intro, credits, cuts) = cut_repeats(episode, repeats, duration, apply);
        let intro = if from_marks.0 {
            format!("{intro} (según los capítulos del archivo)")
        } else {
            intro
        };
        let credits = if from_marks.1 {
            format!("{credits} (según los capítulos del archivo)")
        } else {
            credits
        };
        changed += cuts;
        println!("Episodio {}: {intro}; {credits}.", episode.number);
    }
    if apply && changed > 0 {
        save(&project, project_path)?;
        println!("{changed} recorte(s) guardado(s). Revísalos con «project show» o en la app.");
    } else if apply {
        // A second --apply finds the trims already made (F-1347).
        println!("Nada cambió: no quedaba ninguna intro ni ningún crédito para recortar; el proyecto no se guardó.");
    } else {
        println!("Nada cambió: con --apply se recortan las intros y los créditos que no dicen «no se recorta».");
    }
    Ok(())
}

/// The sound's findings, completed with the file's chapter marks where the
/// sound found nothing; says which side came from the marks.
fn with_marks(
    sound: kinodisc_media::fingerprint::Repeats,
    marks: kinodisc_media::fingerprint::Repeats,
) -> (kinodisc_media::fingerprint::Repeats, (bool, bool)) {
    kinodisc_media::chapter_marks::fill_from_marks(sound, marks)
}

/// What `detect-intro` says and, with `apply`, does for one episode: the
/// intro and the credits lines and how many trims it made (F-1346).
fn cut_repeats(
    episode: &mut kinodisc_domain::Episode,
    repeats: kinodisc_media::fingerprint::Repeats,
    duration: u64,
    apply: bool,
) -> (String, String, usize) {
    let seconds = |ms: u64| kinodisc_domain::decimal(ms as f64 / 1_000.0, 1);
    let mut changed = 0usize;
    // A trim the episode already has is never replaced (F-1297).
    let has_start = episode.trim_start_ms.is_some_and(|ms| ms > 0) || episode.trim.is_some();
    let has_end = episode.trim_end_ms.is_some() || episode.trim.is_some();
    let intro = match (repeats.cuttable_intro(), repeats.intro) {
        (Some((start, end)), _) if has_start => format!(
            "intro {} a {} s; el episodio ya tiene un recorte al principio: no se cambia",
            seconds(start),
            seconds(end)
        ),
        (Some((start, end)), _) => {
            if apply {
                episode.trim_start_ms = Some(end);
                episode.trim = None;
                changed += 1;
            }
            // The cut starts at 0: what comes before the intro (at most
            // 15 s) goes too (F-1296).
            format!(
                "intro {} a {} s: se recorta desde el principio hasta {} s{}",
                seconds(start),
                seconds(end),
                seconds(end),
                if apply { " (recortada)" } else { "" }
            )
        }
        (None, Some((start, end))) => format!(
            "intro {} a {} s, después de una escena previa: no se recorta",
            seconds(start),
            seconds(end)
        ),
        (None, None) => "sin intro repetida ni marcada en los capítulos".to_string(),
    };
    let credits = match (repeats.cuttable_credits(duration), repeats.credits) {
        (Some((start, _)), _) if has_end => format!(
            "créditos desde {} s; el episodio ya tiene un recorte al final: no se cambia",
            seconds(start)
        ),
        (Some((start, end)), _) => {
            if apply {
                episode.trim_end_ms = Some(start);
                episode.trim = None;
                changed += 1;
            }
            let after = duration.saturating_sub(end);
            let note = if after > kinodisc_media::fingerprint::AFTER_CREDITS_NOTE_MS {
                format!(
                    "; después del cierre hay {} s más (avance o escena): revísalo",
                    seconds(after)
                )
            } else {
                String::new()
            };
            format!(
                "créditos desde {} s hasta el final del vídeo{}{note}",
                seconds(start),
                if apply { " (recortados)" } else { "" }
            )
        }
        (None, Some((start, end))) => format!(
            "un tramo repetido de {} a {} s lejos del final: no se recorta",
            seconds(start),
            seconds(end)
        ),
        // The search only looks at the last 5 minutes (F-1300).
        (None, None) => {
            "sin créditos repetidos en los últimos 5 minutos ni marcados en los capítulos"
                .to_string()
        }
    };
    (intro, credits, changed)
}

/// A picture preset for one episode or all: `vhs` (tape capture) or `none`.
fn picture(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &[])?;
    reject_unknown(&options, &["preset"])?;
    let [project_path, which] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    let preset = option(&options, "preset").ok_or_else(|| USAGE.to_string())?;
    if preset != "vhs" && preset != "none" {
        return Err(format!("--preset acepta vhs o none, no «{preset}»."));
    }
    let number: Option<u32> = if which == "all" {
        None
    } else {
        Some(
            which
                .parse()
                .map_err(|_| format!("El episodio es un número o all, no «{which}»."))?,
        )
    };
    let mut project = load(project_path)?;
    if number.is_some_and(|number| {
        !project
            .episodes
            .iter()
            .any(|episode| u32::from(episode.number) == number)
    }) {
        return Err(format!("No hay episodio {}.", number.unwrap_or_default()));
    }
    let mut changed = 0usize;
    let mut fixed = 0usize;
    for episode in &mut project.episodes {
        if number.is_some_and(|number| u32::from(episode.number) != number) {
            continue;
        }
        if preset == "vhs" {
            // A fixed rate stays (F-971): it is the user's own choice.
            episode.apply_tape_preset();
            if episode
                .encode_override
                .as_ref()
                .is_some_and(|rate| rate.video_kbps.is_some())
            {
                fixed += 1;
            }
        } else {
            // «none» undoes the whole preset, the priority too (F-972).
            episode.filters = kinodisc_domain::VideoFilters::default();
            episode.encoding_priority = kinodisc_domain::EncodingPriority::default();
        }
        changed += 1;
    }
    save(&project, project_path)?;
    println!(
        "{changed} episodio(s): {}.",
        if preset == "vhs" {
            "ajuste de cinta VHS / cámara vieja"
        } else {
            "imagen sin ajustes y prioridad normal"
        }
    );
    if fixed > 0 {
        println!("{fixed} episodio(s) conservan su tasa de vídeo fija.");
    }
    Ok(())
}

/// A fixed video rate for one episode (encodeOverride), or back to the
/// shared budget with `auto`. The plan lowers a rate above the disc's cap
/// and says so (W_ENCODE_OVERRIDE_CAPPED).
fn bitrate(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &[])?;
    reject_unknown(&options, &["peak"])?;
    let [project_path, number, rate] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    let number: u32 = number
        .parse()
        .map_err(|_| format!("El episodio es un número, no «{number}»."))?;
    let kbps = |value: &str, what: &str| -> Result<u32, String> {
        let kbps: u32 = value
            .parse()
            .map_err(|_| format!("{what} es un número de kbps, no «{value}»."))?;
        if !(BITRATE_MIN_KBPS..=BITRATE_MAX_KBPS).contains(&kbps) {
            return Err(format!(
                "{what} va de {BITRATE_MIN_KBPS} a {BITRATE_MAX_KBPS} kbps, no {kbps} (si pasa del máximo del disco, el plan la baja a ese máximo y lo avisa)."
            ));
        }
        Ok(kbps)
    };
    let fixed = match rate.as_str() {
        "auto" => {
            if option(&options, "peak").is_some() {
                return Err("--peak va con una tasa fija, no con auto.".to_string());
            }
            None
        }
        value => {
            let video = kbps(value, "La tasa")?;
            let peak = option(&options, "peak")
                .map(|value| kbps(value, "El pico"))
                .transpose()?;
            if peak.is_some_and(|peak| peak < video) {
                return Err("El pico no puede ser menor que la tasa.".to_string());
            }
            Some(kinodisc_domain::EncodeOverride {
                video_kbps: Some(video),
                maxrate_kbps: peak,
            })
        }
    };
    let mut project = load(project_path)?;
    let episode = project
        .episodes
        .iter_mut()
        .find(|episode| u32::from(episode.number) == number)
        .ok_or_else(|| format!("No hay episodio {number}."))?;
    episode.encode_override = fixed.clone();
    save(&project, project_path)?;
    match fixed {
        None => println!("Episodio {number}: tasa automática (reparto del disco)."),
        Some(fixed) => println!(
            "Episodio {number}: {} kbps de vídeo fijos{}.",
            kinodisc_plan::grouped(fixed.video_kbps.unwrap_or_default()),
            fixed
                .maxrate_kbps
                .map_or(String::new(), |peak| format!(", pico {peak} kbps"))
        ),
    }
    // Above this disc's maximum: say it now, as the help promises, not only
    // in the plan (F-1094).
    if let Ok(plan) =
        kinodisc_plan::calculate_bitrate_plan(&project, &std::collections::HashMap::new())
    {
        let prefix = format!("El episodio {number} ");
        for warning in plan
            .warnings
            .iter()
            .filter(|warning| warning.code == "W_ENCODE_OVERRIDE_CAPPED")
            .filter(|warning| warning.message.starts_with(&prefix))
        {
            println!("Aviso {}: {}", warning.code, warning.message);
        }
    }
    Ok(())
}

/// The range `project bitrate` accepts; the plan then lowers a rate above
/// the disc's own cap.
const BITRATE_MIN_KBPS: u32 = 300;
const BITRATE_MAX_KBPS: u32 = 40_000;

/// What every episode does when it ends.
fn episodes(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &[])?;
    reject_unknown(&options, &["after"])?;
    let [project_path] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    let after = match option(&options, "after") {
        Some("next") => kinodisc_domain::PostAction::NextEpisode,
        Some("menu") => kinodisc_domain::PostAction::ReturnToMenu,
        Some("stop") => kinodisc_domain::PostAction::Stop,
        Some(other) => return Err(format!("--after acepta next, menu o stop, no «{other}».")),
        None => return Err(USAGE.to_string()),
    };
    let mut project = load(project_path)?;
    for episode in &mut project.episodes {
        episode.post_action = after;
    }
    save(&project, project_path)?;
    println!(
        "{} episodio(s): al terminar, {}.",
        project.episodes.len(),
        match after {
            kinodisc_domain::PostAction::NextEpisode => "el siguiente",
            kinodisc_domain::PostAction::ReturnToMenu => "vuelven al menú",
            kinodisc_domain::PostAction::Stop => "se detienen",
        }
    );
    Ok(())
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp"
            )
        })
}

async fn menu(args: &[String]) -> Result<(), String> {
    let (positional, options) = parse(args, &["none"])?;
    reject_unknown(
        &options,
        &[
            "none",
            "template",
            "background",
            "music",
            "title",
            "idle",
            "idle-seconds",
            "animate",
            "popup",
        ],
    )?;
    let [project_path] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    if options.is_empty() {
        return Err(format!("No se pidió ningún cambio.\n\n{USAGE}"));
    }
    let mut project = load(project_path)?;
    // A disc without a menu: it starts by itself and plays the episodes in a
    // row (DVD, AVCHD and Blu-ray). `--template` gives it a menu again.
    if option(&options, "none").is_some() {
        if options.len() > 1 {
            return Err(
                "--none va solo: un disco sin menú no tiene fondo, música ni título.".to_string(),
            );
        }
        // Kept in the file, so the app's «Con menú» brings them back (F-1461).
        if !project.menus.is_empty() {
            project.hidden_menus = std::mem::take(&mut project.menus);
        }
        save(&project, project_path)?;
        println!("Sin menú: el disco empieza solo y reproduce los episodios seguidos.");
        return Ok(());
    }
    if project.menus.is_empty() && option(&options, "template").is_none() {
        return Err(
            "El disco no tiene menú: ponle uno con --template <plantilla> (kinodisc-cli template --list)."
                .to_string(),
        );
    }
    let stamp = now();
    if let Some(name) = option(&options, "template") {
        apply_template_keeping_choices(&mut project, template_id(name)?)?;
        // The new menus replace the ones kept by --none (F-1481).
        project.hidden_menus.clear();
        println!(
            "Plantilla {name}: {} página(s) de menú.",
            project.menus.len()
        );
    }
    if let Some(background) = option(&options, "background") {
        let path = absolute(background)?;
        let (kind, image) = if is_image(&path) {
            (MediaKind::Image, true)
        } else {
            (MediaKind::Video, false)
        };
        let probe = probe_kind(&path, kind).await?;
        let asset = kinodisc_project::import::add_asset(&mut project, &path, probe, kind, &stamp);
        for menu in &mut project.menus {
            menu.background = if image {
                MenuBackground::Static { asset }
            } else {
                MenuBackground::VideoLoop {
                    asset,
                    in_frame: 0,
                    out_frame: 0,
                    loop_forever: true,
                    mute_source: true,
                }
            };
            // The template's own background colour gives way to the picture.
            menu.items
                .retain(|item| !matches!(item, MenuItem::Shape(shape) if shape.id == "tpl:bg"));
        }
        println!(
            "Fondo en {} menú(s): {}",
            project.menus.len(),
            path.display()
        );
    }
    if let Some(music) = option(&options, "music") {
        let path = absolute(music)?;
        let probe = probe_kind(&path, MediaKind::Audio).await?;
        let asset = kinodisc_project::import::add_asset(
            &mut project,
            &path,
            probe,
            MediaKind::Audio,
            &stamp,
        );
        for menu in &mut project.menus {
            menu.audio = Some(kinodisc_domain::MenuAudio {
                asset,
                gain_db: 0.0,
                fade_in_ms: 0,
                fade_out_ms: 0,
                loop_audio: true,
            });
        }
        println!(
            "Música en {} menú(s): {}",
            project.menus.len(),
            path.display()
        );
    }
    let root_id = project.root_menu;
    let root = project
        .menus
        .iter_mut()
        .find(|menu| menu.id == root_id)
        .ok_or("El proyecto no tiene menú principal.")?;
    if let Some(title) = option(&options, "title") {
        let mut found = false;
        for item in &mut root.items {
            if let MenuItem::Text(text) = item {
                if text.id == "tpl:title" {
                    text.text = title.to_string();
                    found = true;
                }
            }
        }
        if !found {
            return Err("El menú principal no tiene título de plantilla: aplica una plantilla primero (--template).".to_string());
        }
        println!("Título: {title}");
    }
    if let Some(idle) = option(&options, "idle") {
        root.timing.auto_play = false;
        root.timing.idle_action = match idle {
            "wait" | "none" => IdleAction::Wait,
            "play-all" | "playall" => IdleAction::PlayAll,
            "intro" => IdleAction::Intro,
            other => {
                return Err(format!(
                    "Acción desconocida: {other}. Usa wait, play-all o intro."
                ))
            }
        };
    }
    if let Some(seconds) = option(&options, "idle-seconds") {
        let seconds: u64 = seconds
            .parse()
            .ok()
            .filter(|seconds| (10..=600).contains(seconds))
            .ok_or("--idle-seconds va de 10 a 600.")?;
        root.timing.duration_ms = seconds * 1000;
    }
    if option(&options, "idle").is_some() || option(&options, "idle-seconds").is_some() {
        println!(
            "Si nadie elige nada en {} s: {:?}",
            root.timing.duration_ms / 1000,
            root.timing.idle()
        );
    }
    if let Some(popup) = option(&options, "popup") {
        let enabled = match popup {
            "on" => true,
            "off" => false,
            other => return Err(format!("--popup acepta on u off, no «{other}».")),
        };
        let VideoConfig::Avchd(config) = &mut project.disc.video else {
            return Err("El menú emergente es de AVCHD y Blu-ray; un DVD no lo tiene.".to_string());
        };
        config.popup_menu = enabled;
        println!(
            "{}",
            if enabled {
                "Menú emergente encendido (experimental): Menú, Anterior, Repetir y Siguiente sobre cada episodio, con la tecla de menú emergente del control. No todos los reproductores la tienen."
            } else {
                "Menú emergente apagado."
            }
        );
    }
    if let Some(animate) = option(&options, "animate") {
        let enabled = match animate {
            "on" => true,
            "off" => false,
            other => return Err(format!("--animate acepta on u off, no «{other}».")),
        };
        let changed = kinodisc_menu::set_all_thumbnail_motion(&mut project, enabled, 10_000);
        println!(
            "{changed} miniatura(s) {}.",
            if enabled { "en movimiento" } else { "quietas" }
        );
        if enabled && changed == 0 {
            println!("Ninguna página tiene miniaturas: usa una plantilla con miniaturas (cinema-dark, multi-page-tv-grid…).");
        }
    }
    let root = project
        .menu(project.root_menu)
        .ok_or("El proyecto no tiene menú raíz.")?;
    if root.timing.idle() == IdleAction::Intro && project.first_play.is_none() {
        println!("Aviso: no hay intro; agrégala con `kinodisc-cli project intro {project_path} <vídeo>`.");
    }
    save(&project, project_path)
}

async fn intro(args: &[String]) -> Result<(), String> {
    let flags = ["no-skip", "remove", "idle-only"];
    let (positional, options) = parse(args, &flags)?;
    reject_unknown(&options, &flags)?;
    let mut project = load(positional.first().ok_or(USAGE)?)?;
    let project_path = positional[0].clone();
    if option(&options, "remove").is_some() {
        project.first_play = None;
        save(&project, &project_path)?;
        println!("Intro quitada.");
        return Ok(());
    }
    let [_, video] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };
    let path = absolute(video)?;
    let probe = probe_kind(&path, MediaKind::Video).await?;
    let asset =
        kinodisc_project::import::add_asset(&mut project, &path, probe, MediaKind::Video, &now());
    project.first_play = Some(
        serde_json::from_value(serde_json::json!({
            "asset": asset,
            "targetMenu": project.root_menu,
            "skippable": option(&options, "no-skip").is_none(),
            "atStart": option(&options, "idle-only").is_none(),
        }))
        .map_err(|error| error.to_string())?,
    );
    save(&project, &project_path)?;
    println!(
        "Intro: {} ({}{}).",
        path.display(),
        if option(&options, "idle-only").is_some() {
            "solo si nadie elige nada en el menú: usa `project menu --idle intro`"
        } else {
            "se reproduce al poner el disco"
        },
        if option(&options, "no-skip").is_some() {
            "; no se puede saltar"
        } else {
            "; OK la salta"
        }
    );
    Ok(())
}

fn show(args: &[String]) -> Result<(), String> {
    let [project_path] = args else {
        return Err(USAGE.to_string());
    };
    let project = load(project_path)?;
    let root = project.menu(project.root_menu);
    let summary = serde_json::json!({
        "name": project.name,
        "mode": project.disc.mode,
        "capacity": project.disc.capacity,
        "standard": project.disc.standard,
        "aspect": project.disc.aspect,
        "video": project.disc.video,
        "episodes": project.episodes.iter().map(|episode| serde_json::json!({
            "number": episode.number,
            "title": episode.title,
            "seconds": episode_seconds(&project, episode),
            // The trims, in seconds of the whole video (F-1298); null = none.
            "trimStartSeconds": episode.trim_start_ms.map(|ms| ms as f64 / 1000.0),
            "trimEndSeconds": episode.trim_end_ms.map(|ms| ms as f64 / 1000.0),
            "audioTracks": episode.audio.len(),
            "subtitles": episode.subtitles.len(),
            "chapters": episode.chapters.len(),
            "fixedVideoKbps": episode.encode_override.as_ref().and_then(|fixed| fixed.video_kbps),
        })).collect::<Vec<_>>(),
        "menus": project.menus.iter().map(|menu| serde_json::json!({
            "name": menu.name,
            "buttons": menu.buttons.len(),
            "template": menu.template.map(|page| page.template),
            "background": match &menu.background {
                MenuBackground::Static { .. } => "image",
                MenuBackground::VideoLoop { .. } => "video",
            },
            "music": menu.audio.is_some(),
        })).collect::<Vec<_>>(),
        "intro": project.first_play.as_ref().and_then(|intro| project.asset(intro.asset)).map(|asset| asset.display_name.clone()),
        "idle": root.map(|menu| menu.timing.idle()),
        "idleSeconds": root.map(|menu| menu.timing.duration_ms / 1000),
        "diagnostics": project.validate().iter().map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message)).collect::<Vec<_>>(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).map_err(|error| error.to_string())?
    );
    Ok(())
}

/// The length that goes on the disc: the cut, or the video's (picture and
/// sound), in seconds (F-712).
fn episode_seconds(project: &Project, episode: &kinodisc_domain::Episode) -> f64 {
    let source = project
        .asset(episode.video)
        .and_then(|asset| asset.probe.duration_ms)
        .unwrap_or(0);
    let start = episode.trim_start_ms.unwrap_or(0);
    let end = episode.trim_end_ms.unwrap_or(source);
    end.saturating_sub(start) as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_sort_naturally() {
        let mut names = vec!["Ep 10.mkv", "Ep 2.mkv", "ep 1.mkv", "Ep 02b.mkv"];
        names.sort_by_key(|name| natural_key(Path::new(name)));
        assert_eq!(
            names,
            vec!["ep 1.mkv", "Ep 2.mkv", "Ep 02b.mkv", "Ep 10.mkv"]
        );
    }

    #[test]
    fn options_need_values_and_unknown_ones_are_refused() {
        let args: Vec<String> = ["p.json", "--template", "cinema-dark", "--no-skip"]
            .iter()
            .map(|value| value.to_string())
            .collect();
        let (positional, options) = parse(&args, &["no-skip"]).unwrap();
        assert_eq!(positional, vec!["p.json".to_string()]);
        assert_eq!(option(&options, "template"), Some("cinema-dark"));
        assert!(option(&options, "no-skip").is_some());
        assert!(reject_unknown(&options, &["template"]).is_err());
        let missing: Vec<String> = vec!["p.json".into(), "--title".into()];
        assert!(parse(&missing, &[]).is_err());
    }

    fn episode(start: Option<u64>, end: Option<u64>) -> kinodisc_domain::Episode {
        let mut episode: kinodisc_domain::Episode = serde_json::from_value(serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "number": 1,
            "title": "Ep",
            "video": "00000000-0000-0000-0000-000000000002"
        }))
        .expect("episode");
        episode.trim_start_ms = start;
        episode.trim_end_ms = end;
        episode
    }

    #[test]
    fn chapter_marks_fill_what_the_sound_did_not_find() {
        use kinodisc_media::fingerprint::Repeats;
        let sound = Repeats {
            intro: Some((0, 89_500)),
            credits: None,
        };
        let marks = Repeats {
            intro: Some((0, 90_000)),
            credits: Some((1_330_000, 1_420_000)),
        };
        let (both, from_marks) = with_marks(sound, marks);
        assert_eq!(both.intro, Some((0, 89_500)), "the sound wins");
        assert_eq!(both.credits, Some((1_330_000, 1_420_000)));
        assert_eq!(from_marks, (false, true));
        let (none, from_marks) = with_marks(Repeats::default(), Repeats::default());
        assert_eq!(none, Repeats::default());
        assert_eq!(from_marks, (false, false));
    }

    #[test]
    fn detect_intro_apply_cuts_once_and_keeps_trims() {
        use kinodisc_media::fingerprint::Repeats;
        let found = Repeats {
            intro: Some((2_000, 92_000)),
            credits: Some((1_300_000, 1_390_000)),
        };
        let duration = 1_440_000;
        // Without --apply nothing changes.
        let mut fresh = episode(None, None);
        let (_, _, cuts) = cut_repeats(&mut fresh, found, duration, false);
        assert_eq!(
            (cuts, fresh.trim_start_ms, fresh.trim_end_ms),
            (0, None, None)
        );
        // --apply cuts from 0 to the intro's end and from the credits to the end.
        let (intro, credits, cuts) = cut_repeats(&mut fresh, found, duration, true);
        assert_eq!(cuts, 2, "{intro}; {credits}");
        // 50 s follow the credits: pointed out (owner: «cortar y avisar»).
        assert!(
            credits.contains("después del cierre hay 50,0 s más"),
            "{credits}"
        );
        assert_eq!(
            (fresh.trim_start_ms, fresh.trim_end_ms),
            (Some(92_000), Some(1_300_000))
        );
        // A second --apply finds both sides trimmed and changes nothing.
        let (_, _, again) = cut_repeats(&mut fresh, found, duration, true);
        assert_eq!(again, 0);
        assert_eq!(
            (fresh.trim_start_ms, fresh.trim_end_ms),
            (Some(92_000), Some(1_300_000))
        );
        // A hand trim at the start is kept; the credits are still cut.
        let mut hand = episode(Some(10_000), None);
        let (intro, _, cuts) = cut_repeats(&mut hand, found, duration, true);
        assert_eq!(cuts, 1);
        assert_eq!(
            (hand.trim_start_ms, hand.trim_end_ms),
            (Some(10_000), Some(1_300_000))
        );
        assert!(intro.contains("no se cambia"), "{intro}");
    }

    #[test]
    fn timestamps_are_rfc3339() {
        let stamp = now();
        assert_eq!(stamp.len(), 20, "{stamp}");
        assert!(
            stamp.ends_with('Z') && stamp.as_bytes()[10] == b'T',
            "{stamp}"
        );
    }
}

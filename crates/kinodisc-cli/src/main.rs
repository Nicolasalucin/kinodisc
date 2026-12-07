mod batch;
mod bundle;
mod chapters_cmd;
mod inspect_cmd;
mod join_cmd;
mod project_cmd;
mod render;
mod scenes_cmd;
mod slideshow_cmd;
mod split_cmd;
mod support;
mod template_cmd;
mod toolchain_cmd;

use kinodisc_burn::{platform_burner, BurnRequest, CancellationToken, DeviceId};
use kinodisc_domain::MediaProbe;
use kinodisc_media::probe;
use kinodisc_plan::calculate_bitrate_plan;
use kinodisc_project::load_and_validate;
use kinodisc_toolchain::{detect_toolchain, ToolchainReport};
use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use support::{collect_probes, format_duration, print_plan_summary};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return ExitCode::SUCCESS;
    };

    // `--help` after a subcommand shows how to use it instead of an error
    // about an unknown option. An unknown command still fails below.
    const COMMANDS: [&str; 18] = [
        "doctor",
        "plan",
        "probe",
        "render",
        "verify",
        "devices",
        "burn",
        "bundle",
        "batch",
        "toolchain",
        "split",
        "scenes",
        "template",
        "project",
        "chapters",
        "join",
        "inspect",
        "slideshow",
    ];
    if COMMANDS.contains(&command) && args[1..].iter().any(|arg| arg == "--help" || arg == "-h") {
        let words: Vec<&str> = args
            .iter()
            .map(String::as_str)
            .take_while(|arg| !arg.starts_with('-'))
            .take(2)
            .collect();
        // `project <sub> --help` names the subcommand only when it is a word.
        let words = if command == "project" {
            words
        } else {
            words[..1].to_vec()
        };
        print_command_help(&words);
        return ExitCode::SUCCESS;
    }

    match command {
        "doctor" => doctor(&args[1..]),
        "plan" => plan(&args[1..]).await,
        "probe" => probe_command(&args[1..]).await,
        "render" => render::run(&args[1..]).await,
        "verify" => verify_command(&args[1..]).await,
        "devices" => devices_command(&args[1..]).await,
        "burn" => burn_command(&args[1..]).await,
        "bundle" => bundle::run(&args[1..]),
        "batch" => batch::run(&args[1..]).await,
        "toolchain" => toolchain_cmd::run(&args[1..]),
        "split" => split_cmd::run(&args[1..]),
        "scenes" => scenes_cmd::run(&args[1..]),
        "template" => template_cmd::run(&args[1..]),
        "project" => project_cmd::run(&args[1..]).await,
        "chapters" => chapters_cmd::run(&args[1..]).await,
        "join" => join_cmd::run(&args[1..]).await,
        "inspect" => inspect_cmd::run(&args[1..]),
        "slideshow" => slideshow_cmd::run(&args[1..]).await,
        "version" | "--version" | "-V" => {
            println!("kinodisc-cli {VERSION}");
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            let words: Vec<&str> = args[1..].iter().map(String::as_str).take(2).collect();
            if words.first().is_some_and(|word| COMMANDS.contains(word)) {
                print_command_help(&words);
            } else {
                print_help();
            }
            ExitCode::SUCCESS
        }
        unknown => {
            eprintln!("Comando desconocido: {unknown}");
            eprintln!("Ejecuta `kinodisc-cli help` para ver los comandos disponibles.");
            ExitCode::FAILURE
        }
    }
}

fn doctor(args: &[String]) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    let verbose = args.iter().any(|arg| arg == "--verbose" || arg == "-v");

    if args
        .iter()
        .any(|arg| arg != "--json" && arg != "--verbose" && arg != "-v")
    {
        eprintln!("Uso: kinodisc-cli doctor [--json] [--verbose]");
        return ExitCode::FAILURE;
    }

    let report = detect_toolchain();
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(output) => println!("{output}"),
            Err(error) => {
                eprintln!("No se pudo serializar el informe: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        print_report(&report, verbose);
    }

    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[derive(Debug)]
struct PlanArgs {
    project: PathBuf,
    output: Option<PathBuf>,
    refresh_probes: bool,
}

async fn plan(args: &[String]) -> ExitCode {
    let args = match parse_plan_args(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    let project = match load_and_validate(&args.project) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("No se pudo cargar el proyecto: {error}");
            return ExitCode::FAILURE;
        }
    };

    let project_dir = args
        .project
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (probes, probe_warnings) = collect_probes(
        &project,
        project_dir,
        args.refresh_probes,
        kinodisc_toolchain::CpuUsage::default(),
    )
    .await;

    let mut plan = match calculate_bitrate_plan(&project, &probes) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("No se pudo calcular el plan: {error}");
            return ExitCode::FAILURE;
        }
    };
    plan.warnings.extend(probe_warnings);

    let json = match serde_json::to_string_pretty(&plan) {
        Ok(json) => json,
        Err(error) => {
            eprintln!("No se pudo serializar el plan: {error}");
            return ExitCode::FAILURE;
        }
    };

    match &args.output {
        Some(path) if path != Path::new("-") => {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                if let Err(error) = std::fs::create_dir_all(parent) {
                    eprintln!("No se pudo crear {}: {error}", parent.display());
                    return ExitCode::FAILURE;
                }
            }
            if let Err(error) = std::fs::write(path, format!("{json}\n")) {
                eprintln!("No se pudo escribir {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
            println!("Plan escrito en {}", path.display());
            print_plan_summary(&plan, &project);
        }
        _ => println!("{json}"),
    }

    if plan.feasible {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn parse_plan_args(args: &[String]) -> Result<PlanArgs, String> {
    let mut project = None;
    let mut output = None;
    let mut refresh_probes = false;
    let mut index = 0;

    while index < args.len() {
        match args[index].as_str() {
            "--probe" => refresh_probes = true,
            "-o" | "--output" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err("Falta el valor de -o/--output.".to_string());
                };
                output = Some(PathBuf::from(value));
            }
            value if value.starts_with('-') => {
                return Err(format!("Opción desconocida para plan: {value}"));
            }
            value => {
                if project.is_some() {
                    return Err("Solo se admite un proyecto por invocación.".to_string());
                }
                project = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }

    let project = project.ok_or_else(|| {
        "Uso: kinodisc-cli plan <project.json> [-o <plan.json>] [--probe]".to_string()
    })?;
    Ok(PlanArgs {
        project,
        output,
        refresh_probes,
    })
}

async fn probe_command(args: &[String]) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    let paths: Vec<&String> = args.iter().filter(|arg| arg.as_str() != "--json").collect();
    if paths.len() != 1 {
        eprintln!("Uso: kinodisc-cli probe <archivo> [--json]");
        return ExitCode::FAILURE;
    }
    let path = Path::new(paths[0].as_str());
    if is_optical_device_path(path) {
        return probe_optical(path, json).await;
    }
    match probe(path).await {
        Ok(media) => {
            if json {
                match serde_json::to_string_pretty(&media) {
                    Ok(output) => println!("{output}"),
                    Err(error) => {
                        eprintln!("No se pudo serializar el probe: {error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                print_probe(&media);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("FFprobe falló: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn devices_command(args: &[String]) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    if args.iter().any(|arg| arg != "--json") {
        eprintln!("Uso: kinodisc-cli devices [--json]");
        return ExitCode::FAILURE;
    }
    let burner = platform_burner();
    match burner.list_devices().await {
        Ok(devices) => {
            if json {
                match serde_json::to_string_pretty(&devices) {
                    Ok(output) => println!("{output}"),
                    Err(error) => {
                        eprintln!("No se pudo serializar la lista: {error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else if devices.is_empty() {
                println!("No se detectaron unidades ópticas.");
            } else {
                for device in &devices {
                    println!(
                        "{}  {} {}  bus={}  grabable={}",
                        device.id, device.vendor, device.model, device.bus, device.writable
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("No se pudieron listar las unidades: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn probe_optical(path: &Path, json: bool) -> ExitCode {
    let device = DeviceId::new(path.to_string_lossy().to_string());
    match platform_burner().probe_media(&device).await {
        Ok(media) => {
            if json {
                match serde_json::to_string_pretty(&media) {
                    Ok(output) => println!("{output}"),
                    Err(error) => {
                        eprintln!("No se pudo serializar el medio: {error}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                print_optical_media(&media);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("No se pudo inspeccionar {device}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_optical_media(media: &kinodisc_burn::MediaInfo) {
    println!("Tipo: {:?}", media.kind);
    println!("Estado: {:?}", media.status);
    println!("Capacidad: {} bytes", media.capacity_bytes);
    println!("Libre: {} bytes", media.free_bytes);
    println!("Grabable: {}", media.writable);
    println!("Regrabable: {}", media.rewritable);
    if let Some(speed) = media.max_speed_x {
        println!("Velocidad máxima: {speed:.1}x");
    }
}

#[derive(Debug)]
struct VerifyArgs {
    iso: PathBuf,
    deep: bool,
    json: bool,
    strict: bool,
}

async fn verify_command(args: &[String]) -> ExitCode {
    let args = match parse_verify_args(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let path = args.iso.clone();
    // A missing path says which one (F-760: it printed only the system's
    // «path not found»).
    if path.as_os_str().is_empty() {
        eprintln!("Uso: kinodisc-cli verify <iso> [--deep] [--json] [--strict]");
        return ExitCode::FAILURE;
    }
    if !path.exists() {
        eprintln!("No se encuentra la imagen de disco: «{}».", path.display());
        return ExitCode::FAILURE;
    }
    // The verifier reads disc images. A VIDEO_TS/BDMV folder used to fail with
    // the operating system's "access denied".
    if path.is_dir() {
        eprintln!(
            "verify comprueba imágenes .iso, no carpetas: {}. Para revisar una carpeta VIDEO_TS o BDMV, usa `kinodisc-cli inspect <carpeta>`.",
            path.display()
        );
        return ExitCode::FAILURE;
    }
    let deep = args.deep;
    let report =
        match tokio::task::spawn_blocking(move || kinodisc_verify::verify_iso(&path, deep)).await {
            Ok(Ok(report)) => report,
            Ok(Err(error)) => {
                eprintln!("No se pudo verificar el ISO: {error}");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("La verificación terminó inesperadamente: {error}");
                return ExitCode::FAILURE;
            }
        };

    if args.json {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(error) => {
                eprintln!("No se pudo serializar el informe: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        println!("Kinodisc verify · {}", report.iso_path);
        // A data disc (no VIDEO_TS, no BDMV) with a sound file system is not
        // a failed video disc (F-1127): the app already burns it.
        let data = report.is_data_image();
        // Plain words, not the internal names («DvdVideo», «Pass»).
        let disc = if data {
            "de datos"
        } else {
            match report.profile {
                kinodisc_verify::report::VerifyProfile::DvdVideo => "DVD-Video",
                kinodisc_verify::report::VerifyProfile::Bdmv => "Blu-ray o AVCHD",
                kinodisc_verify::report::VerifyProfile::Auto => "sin reconocer",
            }
        };
        let verdict = if data
            && !report
                .checks
                .iter()
                .any(|check| matches!(check.status, kinodisc_verify::report::CheckStatus::Warn))
        {
            "correcto"
        } else {
            match report.verdict {
                kinodisc_verify::report::VerifyVerdict::Pass => "correcto",
                kinodisc_verify::report::VerifyVerdict::Warn => "con avisos",
                kinodisc_verify::report::VerifyVerdict::Fail => "con fallos",
            }
        };
        println!(
            "Disco: {disc} · {} bytes · {verdict} · {} ms",
            report.size_bytes, report.elapsed_ms
        );
        for check in &report.checks {
            let status = match check.status {
                _ if data && check.id == "PROFILE-UNKNOWN" => "INFO",
                kinodisc_verify::report::CheckStatus::Pass => "OK  ",
                kinodisc_verify::report::CheckStatus::Warn => "WARN",
                kinodisc_verify::report::CheckStatus::Fail => "FAIL",
                kinodisc_verify::report::CheckStatus::Skipped => "SKIP",
            };
            println!("[{status}] {:<18} {}", check.id, check.message);
        }
        if report.is_data_image() {
            println!(
                "Es un disco de datos, no un disco de vídeo: su sistema de archivos es correcto y se puede grabar."
            );
        }
    }

    // The same rule as burning: «no VIDEO_TS or BDMV» alone does not fail.
    let failed = !report.burn_blockers().is_empty();
    let warned = report
        .checks
        .iter()
        .any(|check| matches!(check.status, kinodisc_verify::report::CheckStatus::Warn));
    if failed || (args.strict && warned) {
        if !failed && !args.json {
            // F-880: say why a run with only warnings ends in an error.
            println!("--strict: hay avisos (WARN), así que la verificación termina con error.");
        }
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn parse_verify_args(args: &[String]) -> Result<VerifyArgs, String> {
    let mut iso = None;
    let mut deep = false;
    let mut json = false;
    let mut strict = false;
    for arg in args {
        match arg.as_str() {
            "--deep" => deep = true,
            "--json" => json = true,
            "--strict" => strict = true,
            value if value.starts_with('-') => {
                return Err(format!("Opción desconocida para verify: {value}"));
            }
            value => {
                if iso.is_some() {
                    return Err("Solo se admite un ISO por invocación.".to_string());
                }
                iso = Some(PathBuf::from(value));
            }
        }
    }
    Ok(VerifyArgs {
        iso: iso.ok_or_else(|| {
            "Uso: kinodisc-cli verify <iso> [--deep] [--json] [--strict]".to_string()
        })?,
        deep,
        json,
        strict,
    })
}

#[derive(Debug)]
struct BurnArgs {
    iso: PathBuf,
    device: DeviceId,
    speed: Option<u16>,
    verify: bool,
    eject: bool,
    skip_verify: bool,
}

async fn burn_command(args: &[String]) -> ExitCode {
    let args = match parse_burn_args(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    if !args.skip_verify {
        let path = args.iso.clone();
        match tokio::task::spawn_blocking(move || kinodisc_verify::verify_iso(&path, false)).await {
            Ok(Ok(report)) => {
                let blockers = report.burn_blockers();
                if !blockers.is_empty() {
                    eprintln!("La verificación estructural falló; no se graba el ISO.");
                    for check in blockers {
                        eprintln!("  [{}] {}", check.id, check.message);
                    }
                    return ExitCode::FAILURE;
                }
                if report.is_data_image() {
                    eprintln!("Disco de datos: el sistema de archivos es correcto.");
                }
                if report.verdict == kinodisc_verify::report::VerifyVerdict::Warn {
                    eprintln!("Verificación estructural con avisos; se continúa.");
                }
            }
            Ok(Err(error)) => {
                eprintln!("No se pudo verificar el ISO antes de grabar: {error}");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("La verificación terminó inesperadamente: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let (sender, mut receiver) = tokio::sync::mpsc::channel(64);
    let burner = Arc::new(platform_burner());
    let cancel = CancellationToken::new();
    let signal_cancel = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("\nCancelando grabación...");
            signal_cancel.cancel();
        }
    });
    let label = args
        .iso
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("KINODISC")
        .to_string();
    let request = BurnRequest {
        iso_path: args.iso,
        device: args.device,
        speed_x: args.speed,
        verify: args.verify,
        eject: args.eject,
        close_session: true,
        simulation: false,
        label,
    };
    let task_burner = burner.clone();
    let task = tokio::spawn(async move { task_burner.burn(request, sender, cancel).await });
    let mut last_percent = -1.0f32;
    while let Some(progress) = receiver.recv().await {
        if progress.percent - last_percent >= 0.5 || progress.percent >= 100.0 {
            print!(
                "\r{:5.1}%  {} / {} bytes",
                progress.percent, progress.written_bytes, progress.total_bytes
            );
            if let Some(speed) = progress.speed_x {
                print!("  {speed:.1}x");
            }
            if let Some(eta) = progress.eta_secs {
                print!("  ETA {eta}s");
            }
            let _ = std::io::stdout().flush();
            last_percent = progress.percent;
        }
    }
    println!();
    match task.await {
        Ok(Ok(report)) => {
            println!(
                "Grabación completada con {:?}: {} ms, velocidad media {}, verificada={}",
                report.backend,
                report.elapsed_ms,
                report
                    .average_speed_x
                    .map(|speed| format!("{speed:.2}x"))
                    .unwrap_or_else(|| "desconocida".to_string()),
                report.verified
            );
            ExitCode::SUCCESS
        }
        Ok(Err(error)) => {
            eprintln!("Grabación falló: {error}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("La tarea de grabación terminó de forma inesperada: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_burn_args(args: &[String]) -> Result<BurnArgs, String> {
    let mut iso = None;
    let mut device = None;
    let mut speed = None;
    let mut verify = false;
    let mut eject = false;
    let mut skip_verify = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--device" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err("Falta el valor de --device.".to_string());
                };
                device = Some(DeviceId::new(value.clone()));
            }
            "--speed" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err("Falta el valor de --speed.".to_string());
                };
                let parsed = value
                    .parse::<u16>()
                    .map_err(|_| format!("Velocidad inválida: {value}"))?;
                speed = Some(parsed);
            }
            "--verify" => verify = true,
            "--eject" => eject = true,
            "--skip-verify" => skip_verify = true,
            value if value.starts_with('-') => {
                return Err(format!("Opción desconocida para burn: {value}"));
            }
            value => {
                if iso.is_some() {
                    return Err("Solo se admite un ISO por invocación.".to_string());
                }
                iso = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    let iso = iso.ok_or_else(|| {
        "Uso: kinodisc-cli burn <iso> --device <dev> [--speed X] [--verify] [--eject] [--skip-verify]".to_string()
    })?;
    let device = device.ok_or_else(|| "Falta --device.".to_string())?;
    Ok(BurnArgs {
        iso,
        device,
        speed,
        verify,
        eject,
        skip_verify,
    })
}

fn is_optical_device_path(path: &Path) -> bool {
    let value = path.to_string_lossy();
    value.starts_with("/dev/")
        || value.starts_with("\\\\.\\")
        || (value.len() == 2 && value.ends_with(':'))
}

fn print_probe(probe: &MediaProbe) {
    println!("Formato: {}", probe.format_name);
    if let Some(duration) = probe.duration_ms {
        println!("Duración: {}", format_duration(duration));
    }
    if let Some(video) = &probe.video {
        println!(
            "Video: {} {}x{} @ {:.3} fps, SAR {}, DAR {}",
            video.codec,
            video.width,
            video.height,
            video.frame_rate.as_f64(),
            video.sample_aspect_ratio.as_deref().unwrap_or("-"),
            video.display_aspect_ratio.as_deref().unwrap_or("-")
        );
    }
    for audio in &probe.audio {
        println!(
            "Audio #{}: {} {} canales, {} Hz, {} bps, idioma {}",
            audio.index,
            audio.codec,
            audio.channels,
            audio.sample_rate,
            audio
                .bitrate_bps
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string()),
            audio.language.as_deref().unwrap_or("-")
        );
    }
}

fn print_report(report: &ToolchainReport, verbose: bool) {
    println!("Kinodisc doctor");
    println!("Plataforma: {}", report.platform);
    println!();
    for tool in &report.tools {
        let status = if tool.found { "OK  " } else { "FALTA" };
        let version = tool.version.as_deref().unwrap_or("versión desconocida");
        let path = tool.path.as_deref().unwrap_or("-");
        println!("[{status}] {:<20} {:<16} {path}", tool.name, version);
        if verbose {
            if let Some(detail) = &tool.detail {
                println!("       {detail}");
            }
            if let Some(error) = &tool.error {
                println!("       error: {error}");
            }
        }
    }

    if !report.missing_required.is_empty() {
        println!();
        println!(
            "Herramientas requeridas ausentes: {}",
            report
                .missing_required
                .iter()
                .map(|id| id.label())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if !report.warnings.is_empty() {
        println!();
        for warning in &report.warnings {
            println!("Aviso: {warning}");
        }
    }
    println!();
    let optional: Vec<&str> = report
        .tools
        .iter()
        .filter(|tool| !tool.required && !tool.found)
        .map(|tool| tool.name.as_str())
        .collect();
    if report.ok && optional.is_empty() {
        println!("Toolchain completo.");
    } else if report.ok {
        println!(
            "Toolchain listo. Opcionales que faltan: {}.",
            optional.join(", ")
        );
    } else {
        println!("Toolchain incompleto.");
    }
}

fn help_text() -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "Kinodisc CLI {VERSION}");
    let _ = writeln!(out);
    let _ = writeln!(out, "Uso:");
    let _ = writeln!(out, "  kinodisc-cli doctor [--json] [--verbose]");
    let _ = writeln!(
        out,
        "  kinodisc-cli project new|add|menu|intro|show …   (arma un proyecto completo; `project` muestra la ayuda)");
    let _ = writeln!(
        out,
        "  kinodisc-cli plan <project.json> [-o <plan.json>] [--probe]"
    );
    let _ = writeln!(out, "  kinodisc-cli probe <archivo|/dev/srX> [--json]");
    let _ = writeln!(
        out,
        "  kinodisc-cli scenes <project.json> [-o <salida.json>]   (menús de escenas por capítulo)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli template <project.json> <plantilla> [-o <salida.json>]   (plantilla de menú; --list las muestra)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli join <vídeo> <vídeo> [...] -o <unido.mp4> [--4x3] [--fps N]   (une vídeos en uno)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli slideshow <foto> [<foto> ...] -o <carpeta> [--seconds N] [--fade N] [--fps N] [--music <audio>] [--4x3] [--motion none|soft|strong]   (presentación de fotos; --motion: acercamiento y desplazamiento lentos en cada foto)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli chapters <project.json> --scenes [--sensitivity 0..1] [-o <salida.json>]   (capítulos en los cambios de escena)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli split <project.json> [--per-episode | --discs N | --compare [N]]   (un proyecto por disco; --discs reparte en N discos parejos; --compare muestra la tasa con 1 a N discos)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli render <project.json> [-o <dir>] [--mode dvd|avchd] [--encoder <tipo>] [--cpu <uso>] [--no-film-pulldown] [--folder] [--no-probe]");
    let _ = writeln!(
        out,
        "      -o <dir>  carpeta de trabajo: el disco queda en disc.iso (y en disc/ con --folder); el resto son archivos intermedios"
    );
    let _ = writeln!(
        out,
        "      --no-film-pulldown  DVD NTSC: no guarda las películas de 24 imágenes como 24 con marcas de repetición"
    );
    let _ = writeln!(
        out,
        "                (por defecto sí: menos bits a igual calidad; sin probar en reproductores)."
    );
    let _ = writeln!(
        out,
        "      --folder  también escribe <dir>/disc con VIDEO_TS o BDMV (idéntico al ISO)"
    );
    let _ = writeln!(
        out,
        "      --encoder auto|cpu-fast|cpu-medium|cpu-slow|cpu-slower|cpu-veryslow|nvenc|qsv|amf|vaapi|videotoolbox");
    let _ = writeln!(
        out,
        "                H.264 para AVCHD/Blu-ray (auto: hardware si hay, si no cpu-medium)."
    );
    let _ = writeln!(
        out,
        "                El tamaño del disco no cambia: cambian la calidad y el tiempo."
    );
    let _ = writeln!(out, "      --cpu background|balanced|full");
    let _ = writeln!(
        out,
        "                background: un episodio a la vez, la mitad de los hilos, prioridad baja."
    );
    let _ = writeln!(
        out,
        "                balanced (por defecto) · full: todos los núcleos, varios episodios a la vez.");
    let _ = writeln!(out, "      --content film|animation|grain");
    let _ = writeln!(
        out,
        "                ajusta el codificador al tipo de imagen (por defecto film)."
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli verify <iso> [--deep] [--json] [--strict]   (--strict: un aviso también es error)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli inspect <disco.iso|carpeta> [--json] [--import <carpeta>]   (qué hay en un disco)");
    let _ = writeln!(out, "  kinodisc-cli devices [--json]");
    let _ = writeln!(
        out,
        "  kinodisc-cli burn <iso> --device <dev> [--speed X] [--verify] [--eject] [--skip-verify]"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli toolchain install <all|ffmpeg|dvdauthor>   (Windows: descarga comprobada)"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli batch <cola.json> [--json] [--resume] [--fail-fast]"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli bundle export <project.json> [-o <archivo.kinodisc>]"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli bundle import <archivo.kinodisc> -o <carpeta>"
    );
    let _ = writeln!(
        out,
        "  kinodisc-cli bundle info <archivo.kinodisc> [--json]"
    );
    let _ = writeln!(out, "  kinodisc-cli version");
    let _ = writeln!(out, "  kinodisc-cli help");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "`plan` usa los metadatos guardados por defecto; --probe los refresca con ffprobe."
    );
    let _ = writeln!(
        out,
        "`probe` usa FFprobe para archivos y dvd+rw-mediainfo para /dev/srX."
    );
    let _ = writeln!(
        out,
        "`doctor` detecta FFmpeg, FFprobe, DVDAuthor, Spumux, xorriso,"
    );
    let _ = writeln!(out, "growisofs y dvd+rw-mediainfo.");
    out
}

fn print_help() {
    print!("{}", help_text());
}

/// The lines of a help text for one command: each line that starts with
/// `prefix`, with the indented lines that follow it.
fn help_lines(text: &str, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut taking = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("kinodisc-cli ") {
            taking = trimmed == prefix.trim_end()
                || trimmed.starts_with(&format!("{} ", prefix.trim_end()));
        } else if !line.starts_with("    ") {
            taking = false;
        }
        if taking {
            out.push(line.to_string());
        }
    }
    out
}

/// The help of one command (`kinodisc-cli <command> --help` and
/// `kinodisc-cli help <command>`); `project <sub>` narrows to that
/// subcommand. Falls back to the whole help when nothing matches.
fn print_command_help(words: &[&str]) {
    let Some(command) = words.first() else {
        print_help();
        return;
    };
    let (text, prefix) = if *command == "project" {
        match words.get(1) {
            Some(sub) => (
                project_cmd::USAGE.to_string(),
                format!("kinodisc-cli project {sub}"),
            ),
            None => {
                println!("{}", project_cmd::USAGE);
                return;
            }
        }
    } else {
        (help_text(), format!("kinodisc-cli {command}"))
    };
    let lines = help_lines(&text, &prefix);
    if lines.is_empty() {
        if *command == "project" {
            println!("{}", project_cmd::USAGE);
        } else {
            print_help();
        }
        return;
    }
    println!("Uso:");
    for line in lines {
        println!("{line}");
    }
}

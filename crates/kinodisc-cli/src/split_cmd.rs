//! `kinodisc-cli split <project.json> [--per-episode | --discs N]` — writes
//! one project per disc next to the original (so relative media paths keep
//! working), ready for `render` or `batch`. `--discs N` splits into exactly
//! N discs of about the same length (1.3.9); `--compare [N]` only prints the
//! plan of 1 to N discs («¿En cuántos discos?»).

use kinodisc_render::split::{
    compare_disc_counts, split_project, split_project_even, SplitStrategy,
};
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str =
    "Uso: kinodisc-cli split <project.json> [--per-episode | --discs N | --compare [N]]";

pub fn run(args: &[String]) -> ExitCode {
    let per_episode = args.iter().any(|arg| arg == "--per-episode");
    let value_of = |name: &str| {
        args.iter()
            .position(|arg| arg == name)
            .map(|index| args.get(index + 1).filter(|value| !value.starts_with('-')))
    };
    let discs = value_of("--discs");
    let compare = value_of("--compare");
    let positional: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(index, arg)| {
            !arg.starts_with('-')
                && !(*index > 0 && matches!(args[index - 1].as_str(), "--discs" | "--compare"))
        })
        .map(|(_, arg)| arg)
        .collect();
    let [input] = positional.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    if [per_episode, discs.is_some(), compare.is_some()]
        .iter()
        .filter(|on| **on)
        .count()
        > 1
    {
        eprintln!("--per-episode, --discs y --compare van por separado.\n{USAGE}");
        return ExitCode::FAILURE;
    }
    let number = |value: Option<&String>, what: &str| -> Result<u16, String> {
        let value = value.ok_or_else(|| format!("Falta el número de {what}.\n{USAGE}"))?;
        value
            .parse::<u16>()
            .ok()
            .filter(|count| (1..=99).contains(count))
            .ok_or_else(|| format!("{what}: un número de 1 a 99, no «{value}»."))
    };
    let project = match kinodisc_project::load_and_validate(input.as_str()) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("No se pudo abrir el proyecto: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(compare) = compare {
        let max = match compare.map_or(Ok(4), |_| number(compare, "discos")) {
            Ok(max) => max,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };
        return match compare_disc_counts(&project, &HashMap::new(), max) {
            Ok(options) => {
                println!("¿En cuántos discos? (reparto parejo por duración, en orden)");
                for option in options {
                    let per_disc: Vec<String> = option
                        .episodes
                        .iter()
                        .zip(&option.video_kbps)
                        .map(|(episodes, kbps)| format!("{episodes} ep. a {kbps} kbps"))
                        .collect();
                    println!(
                        "  {} disco(s): {}; el que menos tiene: {} kbps de vídeo ({})",
                        option.discs,
                        if option.feasible { "entra" } else { "NO entra" },
                        option.lowest_video_kbps,
                        per_disc.join(" · ")
                    );
                }
                // Never more discs than episodes: say so when more were asked (F-1299).
                let episodes = project.episodes.len();
                let shown = episodes.min(12);
                if usize::from(max) > shown {
                    println!(
                        "  (se pidieron {max} discos; se comparan como mucho {shown}: uno por episodio, hasta 12; el proyecto tiene {episodes} episodio(s))"
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let result = if let Some(discs) = discs {
        match number(discs, "discos") {
            Ok(count) => split_project_even(&project, count),
            Err(message) => Err(message),
        }
    } else {
        let strategy = if per_episode {
            SplitStrategy::PerEpisode
        } else {
            SplitStrategy::FitToDisc
        };
        split_project(&project, &HashMap::new(), strategy)
    };
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    for diagnostic in &result.diagnostics {
        println!("Aviso {}: {}", diagnostic.code, diagnostic.message);
    }
    let folder = Path::new(input.as_str()).parent().unwrap_or(Path::new("."));
    for part in &result.parts {
        let name = part.file_name.trim_end_matches(".iso");
        let path = folder.join(format!("{name}.json"));
        if let Err(error) = kinodisc_project::save_project(&part.project, &path) {
            eprintln!("No se pudo escribir {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
        println!(
            "Disco {}/{}: {} episodio(s) → {}",
            part.index,
            part.count,
            part.project.episodes.len(),
            path.display()
        );
    }
    ExitCode::SUCCESS
}

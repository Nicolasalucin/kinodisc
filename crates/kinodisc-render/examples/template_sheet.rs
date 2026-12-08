//! Draws the first page of every menu template with the render engine, for
//! a visual check while designing templates (no disc is encoded).
//!
//! ```text
//! cargo run -p kinodisc-render --example template_sheet -- <project.json> <out dir> [template ...]
//! ```
//!
//! `project.json` is any project with probed episodes (for example one made
//! with `kinodisc-cli project new`). Writes `<out dir>/<template>.png`.

use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [project_path, out, wanted @ ..] = args.as_slice() else {
        eprintln!("uso: template_sheet <project.json> <out dir> [plantilla ...]");
        std::process::exit(2);
    };
    let project_path = std::fs::canonicalize(project_path)?;
    let project_dir = project_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let base = kinodisc_project::load_and_validate(&project_path)?;
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out)?;
    for info in kinodisc_menu::templates::all_templates() {
        let slug = serde_json::to_value(info.id)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        // The CLI spells ids `cinema-dark`, the project file `cinemaDark`:
        // both are taken (F-1304).
        let plain = |name: &str| name.replace('-', "").to_lowercase();
        if !wanted.is_empty() && !wanted.iter().any(|name| plain(name) == plain(&slug)) {
            continue;
        }
        let mut project = base.clone();
        let result = kinodisc_menu::templates::apply_template(&project, info.id)?;
        project.assets.extend(result.new_assets);
        project.menus = result.menus;
        project.root_menu = result.root_menu;
        let dir = out.join(&slug);
        kinodisc_render::compose::compose_project_menus(&project, &project_dir, &dir)?;
        let page = dir.join(format!("{}.png", project.root_menu));
        std::fs::copy(&page, out.join(format!("{slug}.png")))?;
        println!("{slug}");
    }
    Ok(())
}

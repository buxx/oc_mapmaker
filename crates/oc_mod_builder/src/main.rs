//! OpenCombat mod builder: graphical editor for OpenCombat mods (`mods/<name>`).
//!
//! Usage:
//! - `oc_mod_builder [MOD_DIR]`: open the editor (e.g. `third_party/OpenCombat/mods/std1`)
//! - `oc_mod_builder --check MOD_DIR`: print checks and game loader result (exit code 1 on error)
//! - `oc_mod_builder --export MOD_DIR TARGET_DIR`: load then save the mod into another directory

mod app;
mod audio;
mod model;
mod ops;
mod textures;
mod ui;
mod validate;

use std::path::PathBuf;

use eframe::egui;

const USAGE: &str = "Usage:
  oc_mod_builder [MOD_DIR]                   open the editor
  oc_mod_builder --check MOD_DIR             print checks and game loader result
  oc_mod_builder --export MOD_DIR TARGET_DIR load then save the mod into TARGET_DIR";

fn check(dir: &std::path::Path) -> anyhow::Result<bool> {
    let project = model::ModProject::load(dir)?;
    let issues = validate::validate(&project);
    for issue in &issues {
        println!(
            "{:?}\t{}\t{}",
            issue.severity,
            issue.category.label(),
            issue.message
        );
    }
    let errors = issues
        .iter()
        .filter(|i| i.severity == validate::Severity::Error)
        .count();
    let game = validate::game_check(&project);
    match &game {
        Ok(text) => println!("{text}"),
        Err(e) => println!("Game loader error: {e}"),
    }
    Ok(errors == 0 && game.is_ok())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("--check") => {
            let dir = args.get(1).ok_or_else(|| anyhow::anyhow!("{USAGE}"))?;
            if !check(std::path::Path::new(dir))? {
                std::process::exit(1);
            }
            return Ok(());
        }
        Some("--export") => {
            let (Some(source), Some(target)) = (args.get(1), args.get(2)) else {
                anyhow::bail!("{USAGE}");
            };
            let mut project = model::ModProject::load(std::path::Path::new(source))?;
            let files = project.save(std::path::Path::new(target))?;
            println!("{} files written into {target}", files.len());
            return Ok(());
        }
        _ => {}
    }
    let initial = args.first().map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenCombat mod builder")
            .with_inner_size([1600.0, 1000.0]),
        ..Default::default()
    };
    eframe::run_native(
        "oc_mod_builder",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, initial)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

//! Rublens : prix des objets en surimpression.
//!
//! Survolez un objet (ou ouvrez sa fenêtre d'inspection) et appuyez sur la
//! touche de scan (F4 par défaut) : le nom est lu à l'écran et une carte
//! affiche le prix flea récent, la moyenne 24 h et le meilleur marchand.
//!
//! L'application vit dans la zone de notification (menu : mode PvP/PvE, scan
//! automatique, panneau, réglages, journaux). Tout est réglable dans la
//! fenêtre de réglages (`--settings`) ou dans `config.toml`, rechargé à chaud.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod cards;
mod labels;
mod logging;
mod settings_ui;
mod snapshot;
mod update;

use clap::Parser;
use std::process::ExitCode;
use ts_config::AppPaths;

#[derive(Parser)]
#[command(name = "rublens", version, about = "Prix des objets d'Escape from Tarkov en surimpression")]
struct Cli {
    /// Affiche aussi le journal dans la console.
    #[arg(long)]
    console: bool,
    /// Vérifie l'installation (configuration, données, OCR) puis quitte, sans
    /// rien afficher ni enregistrer de raccourci.
    #[arg(long)]
    check: bool,
    /// Dessine hors écran la carte de l'objet le plus proche de NOM dans
    /// FICHIER.png (aperçu du rendu avec les vrais prix), puis quitte.
    #[arg(long, num_args = 2, value_names = ["NOM", "FICHIER"])]
    preview: Option<Vec<String>>,
    /// Ouvre la fenêtre de réglages (aussi depuis l'icône de notification).
    #[arg(long)]
    settings: bool,
    /// Usage interne : relancé par une mise à jour, attend la fin de
    /// l'ancienne version (PID) avant de démarrer.
    #[arg(long, value_name = "PID", hide = true)]
    after_update: Option<u32>,
    /// Usage interne : génère les images du README dans DOSSIER, sans rien
    /// afficher.
    #[arg(long, value_name = "DOSSIER", hide = true)]
    readme_images: Option<std::path::PathBuf>,
}

fn main() -> ExitCode {
    ts_platform::system::attach_parent_console();
    let cli = Cli::parse();
    ts_platform::dpi::init_per_monitor_v2();

    let paths = match AppPaths::resolve().and_then(|p| p.ensure_dirs().map(|_| p)) {
        Ok(p) => p,
        Err(e) => return fatal(&format!("dossiers de l'application inaccessibles : {e}")),
    };
    let log = logging::init(&paths.logs_dir, cli.console || cli.check || cfg!(debug_assertions));
    tracing::info!(
        "Rublens {} (journal : {})",
        env!("CARGO_PKG_VERSION"),
        log.as_deref().map_or_else(|| "console".into(), |p| p.display().to_string())
    );
    for m in &paths.migrated {
        match m {
            ts_config::Migration::Moved { from, to } => tracing::info!("ancien dossier repris : {} → {}", from.display(), to.display()),
            ts_config::Migration::ConfigCopied { from, to, error } => {
                tracing::warn!("{} non déplaçable ({error}) : configuration copiée dans {}", from.display(), to.display())
            }
            ts_config::Migration::Failed { from, error } => tracing::warn!("ancien dossier {} non repris : {error}", from.display()),
        }
    }

    if let Some(args) = &cli.preview {
        return match app::preview(&paths, &args[0], std::path::Path::new(&args[1])) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("échec : {e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if cli.check {
        return match app::check(&paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("échec : {e:#}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(dir) = &cli.readme_images {
        let run = || -> anyhow::Result<()> {
            std::fs::create_dir_all(dir)?;
            settings_ui::readme_shots(dir)?;
            app::readme_cards(
                &paths,
                dir,
                &[
                    ("Graphics card", "card-flea.png"),
                    ("LEDX Skin Transilluminator", "card-trader.png"),
                    ("Metal cutting scissors", "card-scissors.png"),
                ],
            )
        };
        return match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("échec : {e:#}");
                ExitCode::FAILURE
            }
        };
    }

    if cli.settings {
        return match settings_ui::run(paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fatal(&format!("{e:#}")),
        };
    }

    if let Some(pid) = cli.after_update {
        tracing::info!("mise à jour installée : attente de la fin de l'ancienne version ({pid})");
        if !ts_platform::system::wait_for_process(pid, std::time::Duration::from_secs(15)) {
            tracing::warn!("l'ancienne version tourne encore");
        }
    }
    let Some(_instance) = ts_platform::system::single_instance("Rublens") else {
        tracing::warn!("déjà lancé");
        ts_platform::system::error_dialog("Rublens", "Rublens est déjà lancé (icône dans la zone de notification, près de l'horloge).");
        return ExitCode::SUCCESS;
    };
    match app::run(paths, cli.after_update.is_some()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fatal(&format!("{e:#}")),
    }
}

fn fatal(message: &str) -> ExitCode {
    tracing::error!("{message}");
    ts_platform::system::error_dialog("Rublens", &format!("Rublens ne peut pas démarrer :\n\n{message}"));
    ExitCode::FAILURE
}

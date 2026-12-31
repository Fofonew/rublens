//! Rublens: item prices in an overlay.
//!
//! Hover over an item (or open its inspect window) and press the scan key
//! (F4 by default). The name is read from the screen and a card shows the
//! recent flea price, the 24 h average and the best trader. Another key (F5)
//! opens the ammo chart (`--ammo`).
//!
//! The application lives in the notification area (menu: PvP/PvE mode, auto
//! scan, panel, settings, logs). Everything can be set in the settings window
//! (`--settings`) or in `config.toml`, which is reloaded live.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ammo_ui;
mod app;
mod cards;
mod i18n;
mod labels;
mod logging;
mod map;
mod report_ui;
mod settings_ui;
mod snapshot;
mod stash;
mod theme;
mod ui;
mod update;
mod window;
mod window_place;

use clap::Parser;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use ts_config::AppPaths;

#[derive(Parser)]
#[command(name = "rublens", version, about = "Escape from Tarkov item prices in an overlay")]
struct Cli {
    /// Also shows the log in the console.
    #[arg(long)]
    console: bool,
    /// Checks the installation (configuration, data, OCR) then exits, without
    /// showing anything or registering a shortcut.
    #[arg(long)]
    check: bool,
    /// Draws off screen the card of the item closest to NAME into FILE.png
    /// (preview of the rendering with real prices), then exits.
    #[arg(long, num_args = 2, value_names = ["NAME", "FILE"])]
    preview: Option<Vec<String>>,
    /// Opens the settings window (also available from the notification icon).
    #[arg(long)]
    settings: bool,
    /// Opens the ammo chart (damage and penetration), over the game if it is
    /// running.
    #[arg(long)]
    ammo: bool,
    /// Internal use: shows the report left by the shortcut, to send it.
    #[arg(long, hide = true)]
    report: bool,
    /// Opens the raid map: position from the screenshots, layers, squad.
    #[arg(long)]
    map: bool,
    /// Internal use: draws the map KEY into FILE.png with the positions of the
    /// SCREENSHOT names, without showing anything.
    #[arg(long, num_args = 2.., value_names = ["KEY", "FILE", "SCREENSHOT"], hide = true)]
    map_preview: Option<Vec<String>>,
    /// Closes the running application and waits for it to exit (used by the
    /// installer).
    #[arg(long)]
    quit: bool,
    /// Internal use: started by the installer at the end of an update.
    #[arg(long, hide = true)]
    updated: bool,
    /// Internal use: draws the item prices on a full-screen capture IN.png of
    /// the game into OUT.png, without showing anything.
    #[arg(long, num_args = 2, value_names = ["IN", "OUT"], hide = true)]
    stash_preview: Option<Vec<std::path::PathBuf>>,
    /// Internal use: remembers the stash from the captures of FOLDER, one after
    /// the other, and prints what it holds. LANGUAGE: that of the game (en, fr…).
    #[arg(long, num_args = 2, value_names = ["LANGUAGE", "FOLDER"], hide = true)]
    inventory_preview: Option<Vec<String>>,
    /// Internal use: prints the levels of the traders on a full-screen capture
    /// IN.png of the page of a trader. LANGUAGE: that of the game (en, fr…).
    #[arg(long, num_args = 2, value_names = ["LANGUAGE", "IN"], hide = true)]
    traders_preview: Option<Vec<String>>,
    /// Internal use: draws the card shown for the cursor at X Y on a full-screen
    /// capture IN.png of the game into OUT.png, without showing anything.
    #[arg(long, num_args = 4, value_names = ["IN", "X", "Y", "OUT"], hide = true)]
    scene_preview: Option<Vec<String>>,
    /// Internal use, with the previews: the capture shows a game that draws at
    /// this size, stretched to the screen (2560x1440).
    #[arg(long, value_name = "WxH", value_parser = size, hide = true)]
    drawn_at: Option<(u32, u32)>,
    /// Internal use: generates the README images into FOLDER, without showing
    /// anything.
    #[arg(long, value_name = "FOLDER", hide = true)]
    readme_images: Option<std::path::PathBuf>,
    #[cfg(debug_assertions)]
    #[arg(long, hide = true)]
    gallery: bool,
}

/// "2560x1440".
fn size(s: &str) -> Result<(u32, u32), String> {
    let parts = s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    parts.ok_or_else(|| format!("{s}: not a size such as 2560x1440"))
}

fn main() -> ExitCode {
    ts_platform::system::attach_parent_console();
    let cli = Cli::parse();
    if cli.quit {
        return quit_running();
    }
    ts_platform::dpi::init_per_monitor_v2();

    #[cfg(debug_assertions)]
    if cli.gallery {
        return ui::gallery::run().map_or_else(|e| fatal(&format!("{e:#}")), |()| ExitCode::SUCCESS);
    }

    let paths = match AppPaths::resolve_migrating().and_then(|p| p.ensure_dirs().map(|_| p)) {
        Ok(p) => p,
        Err(e) => return fatal(&format!("application folders unavailable: {e}")),
    };
    let log = logging::init(&paths.logs_dir, cli.console || cli.check || cfg!(debug_assertions));
    tracing::info!(
        "Rublens {} (log: {})",
        env!("CARGO_PKG_VERSION"),
        log.as_deref().map_or_else(|| "console".into(), |p| p.display().to_string())
    );
    for m in &paths.migrated {
        match m {
            ts_config::Migration::Moved { from, to } => tracing::info!("old folder taken over: {} → {}", from.display(), to.display()),
            ts_config::Migration::ConfigCopied { from, to, error } => {
                tracing::warn!("{} cannot be moved ({error}): configuration copied to {}", from.display(), to.display())
            }
            ts_config::Migration::Failed { from, error } => tracing::warn!("old folder {} not taken over: {error}", from.display()),
        }
    }

    if let Some(args) = &cli.preview {
        return match app::preview(&paths, &args[0], std::path::Path::new(&args[1])) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed: {e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if cli.check {
        return match app::check(&paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed: {e:#}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some(files) = &cli.stash_preview {
        return match app::stash_preview(&paths, &files[0], &files[1], cli.drawn_at) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some([language, folder]) = cli.inventory_preview.as_deref() {
        return match app::inventory_preview(&paths, language, std::path::Path::new(folder)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some([language, file]) = cli.traders_preview.as_deref() {
        return match app::traders_preview(&paths, language, std::path::Path::new(file), cli.drawn_at) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some([input, x, y, output]) = cli.scene_preview.as_deref() {
        let run = || -> anyhow::Result<()> {
            let cursor = ts_platform::Point::new(x.parse()?, y.parse()?);
            app::scene_preview(&paths, input.as_ref(), cursor, output.as_ref(), cli.drawn_at)
        };
        return match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed: {e:#}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(dir) = &cli.readme_images {
        let run = || -> anyhow::Result<()> {
            std::fs::create_dir_all(dir)?;
            settings_ui::readme_shots(dir)?;
            ammo_ui::readme_shot(&paths, dir)?;
            app::readme_cards(&paths, dir, &[("Graphics card", "card-flea.png"), ("LEDX Skin Transilluminator", "card-trader.png")])
        };
        return match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed: {e:#}");
                ExitCode::FAILURE
            }
        };
    }

    if let Some([key, file, shots @ ..]) = cli.map_preview.as_deref() {
        return match map::preview(&paths, key, shots, file.as_ref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("failed: {e:#}");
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

    if cli.ammo {
        return match ammo_ui::run(paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fatal(&format!("{e:#}")),
        };
    }

    if cli.report {
        return match report_ui::run(paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fatal(&format!("{e:#}")),
        };
    }

    if cli.map {
        return match map::run(paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fatal(&format!("{e:#}")),
        };
    }

    let Some(_instance) = ts_platform::system::single_instance(&paths.lock_name("Rublens")) else {
        // Started again from the Start menu: the application has no main
        // window, the settings are what there is to open.
        tracing::info!("already running: opening the settings");
        return match settings_ui::run(paths) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fatal(&format!("{e:#}")),
        };
    };
    report_ui::discard_draft(&paths);
    match app::run(paths, cli.updated) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fatal(&format!("{e:#}")),
    }
}

/// Asks the running application to exit, then closes a settings window or a
/// map left open. Creates no file: the installer runs it from a temporary copy.
fn quit_running() -> ExitCode {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let Ok(paths) = AppPaths::resolve() else { return ExitCode::FAILURE };
    let lock = paths.lock_name("Rublens");
    let start = Instant::now();
    // The lock, not the window: an application that has just started holds the
    // lock but has no window yet to receive the message.
    while ts_platform::system::instance_running(&lock) && start.elapsed() < TIMEOUT {
        match ts_overlay::running_pid() {
            Some(pid) if ts_overlay::notify_running(ts_overlay::external::QUIT) => {
                ts_platform::system::wait_for_process(pid, TIMEOUT.saturating_sub(start.elapsed()));
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    settings_ui::close_open(TIMEOUT);
    report_ui::close_open(TIMEOUT);
    map::close_open(TIMEOUT);
    if ts_platform::system::instance_running(&lock) { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Texts in the system language: this dialog may come before the settings are
/// read.
fn system_texts() -> &'static i18n::Texts {
    i18n::texts(ts_platform::system::user_locale().unwrap_or(ts_core::Locale::En))
}

fn fatal(message: &str) -> ExitCode {
    tracing::error!("{message}");
    ts_platform::system::error_dialog("Rublens", &system_texts().get("app.cannot_start").replace("{}", message));
    ExitCode::FAILURE
}

//! Collecteur de captures pour la phase 0.
//!
//! Laissez-le tourner pendant que vous jouez (jeu en « Fenêtré sans bordure »).
//!
//! **Mode automatique** (`--auto`) : dès que le curseur s'immobilise dans un
//! menu du jeu, la zone autour de lui est analysée. Chaque nouvelle infobulle
//! ou fenêtre d'inspection est enregistrée, et l'écran entier de temps en
//! temps. Aucune touche n'est simulée et rien n'est capturé en raid ni quand
//! le jeu n'est pas au premier plan.
//!
//! **Raccourcis** (toujours actifs, réglables dans `config.toml`, section
//! `[collector]`) :
//! - F7  : infobulle (survolez un objet, attendez l'infobulle, appuyez) ;
//! - F8  : fenêtre d'inspection (curseur sur la fenêtre) ;
//! - F9  : icône (curseur sur l'objet dans l'inventaire) ;
//! - F10 : écran entier.
//!
//! Chaque capture produit un PNG, un JSON de métadonnées (échelle de l'UI, DPI,
//! HDR, langue, curseur, détections…) et une ligne de `manifest.jsonl`. Les
//! captures sont toujours limitées à la fenêtre du jeu.

mod auto;
mod session;

use anyhow::{Context, Result};
use clap::Parser;
use crossbeam_channel::{select, tick};
use session::{Detections, Env, Kind, Session, Shot, Trigger};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use ts_capture::{GdiCapturer, ScreenCapturer};
use ts_config::{AppPaths, ConfigStore, Hotkey, Settings};
use ts_input::HotkeyListener;
use ts_vision::{UiTheme, find_inspect_windows, find_tooltip};

#[derive(Parser)]
#[command(name = "ts-collector", about = "Collecte de captures en jeu pour Rublens")]
struct Cli {
    /// Dossier de sortie (sinon : réglage `collector.output_dir`, puis `./captures`).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Collecte automatique (sinon : réglage `collector.auto.enabled`).
    #[arg(long)]
    auto: bool,
    /// Désactive le bip de confirmation des raccourcis.
    #[arg(long)]
    no_beep: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).with_target(false).init();
    ts_platform::dpi::init_per_monitor_v2();

    let paths = AppPaths::resolve()?;
    paths.ensure_dirs()?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();

    let game_settings = ts_platform::game_settings::read();
    let locale = settings.general.game_language.resolve(game_settings.language.or_else(ts_platform::system::user_locale));
    let out_root = cli.out.clone().or_else(|| settings.collector.output_dir.clone()).unwrap_or_else(|| PathBuf::from("captures"));
    let fullscreen_mode = game_settings.fullscreen_mode;
    let mut session = Session::create(&out_root, game_settings, locale.code(), settings.general.game_mode.api_path())?;
    let beep = settings.collector.beep && !cli.no_beep;
    let auto_enabled = cli.auto || settings.collector.auto.enabled;

    let bindings: Vec<(Kind, Hotkey)> = vec![
        (Kind::Tooltip, settings.collector.tooltip.hotkey),
        (Kind::Inspect, settings.collector.inspect.hotkey),
        (Kind::Icon, settings.collector.icon.hotkey),
        (Kind::Fullscreen, settings.collector.fullscreen),
    ];
    let (listener, failures) = HotkeyListener::start(bindings.clone())?;

    println!("Rublens — collecteur de captures");
    println!("  sortie   : {}", session.dir.display());
    println!("  langue   : {locale}   mode : {}", settings.general.game_mode);
    if fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        println!("  ⚠ le jeu est en plein écran exclusif : passez en « Fenêtré sans bordure »");
    }
    for (kind, hk) in &bindings {
        let ok = !failures.iter().any(|f| f.hotkey == *hk);
        println!("  {:<6} : {}{}", hk, kind.label(), if ok { "" } else { "  (NON DISPONIBLE)" });
    }
    let a = &settings.collector.auto;
    if auto_enabled {
        println!(
            "  auto     : ACTIVE — capture après {} ms d'immobilité dans un menu, écran entier au plus toutes les {} s, limite {} Mo",
            a.rest_ms, a.fullscreen_interval_secs, a.max_session_mb
        );
    } else {
        println!("  auto     : désactivée (option --auto)");
    }
    println!("  Ctrl+C pour quitter.\n");

    let mut capturer = GdiCapturer::new();
    let mut auto = auto::AutoCollector::new(&settings);
    let ticker = if auto_enabled { tick(auto.poll_interval()) } else { crossbeam_channel::never() };
    // Bilan fréquent au début (pour vérifier que tout marche), puis espacé.
    let report = tick(Duration::from_secs(60));
    let mut reports = 0u32;
    let started = Instant::now();

    loop {
        select! {
            recv(listener.events()) -> ev => {
                let Ok(ev) = ev else { break };
                match capture_hotkey(ev.action, &settings, &mut session, &mut capturer) {
                    Ok(image) => {
                        if beep {
                            ts_platform::system::beep();
                        }
                        println!("[{:>4}] {:<15} {}  ({} ms)", session.count(), ev.action.label(), image, ev.at.elapsed().as_millis());
                    }
                    Err(e) => eprintln!("capture impossible : {e:#}"),
                }
            }
            recv(ticker) -> _ => {
                match auto.tick(&mut session, &mut capturer) {
                    Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                    Err(e) => eprintln!("collecte automatique : {e:#}"),
                }
            }
            recv(report) -> _ => {
                reports += 1;
                if auto_enabled && (reports <= 5 || reports.is_multiple_of(5)) {
                    println!(
                        "— {} min : {} captures ({:.0} Mo) ; {}",
                        started.elapsed().as_secs() / 60,
                        session.count(),
                        session.bytes() as f64 / 1e6,
                        auto.stats.summary()
                    );
                }
            }
        }
    }
    Ok(())
}

fn capture_hotkey(kind: Kind, settings: &Settings, session: &mut Session, capturer: &mut dyn ScreenCapturer) -> Result<String> {
    let cursor = ts_platform::system::cursor_pos().context("position du curseur")?;
    let env = Env::new(cursor, ts_platform::game::find_game_window()).context("aucun écran trouvé")?;
    let c = &settings.collector;
    let requested = match kind {
        Kind::Tooltip => env.region(c.tooltip.region),
        Kind::Inspect => env.region(c.inspect.region),
        Kind::Icon => env.region(c.icon.region),
        Kind::Fullscreen => Some(env.bounds),
    }
    .context("zone hors de la fenêtre du jeu")?;

    let t = Instant::now();
    let frame = capturer.capture(requested)?;
    let capture_ms = t.elapsed().as_secs_f64() * 1000.0;
    let theme = UiTheme::default();
    let det = Detections {
        tooltip: find_tooltip(&frame, cursor, env.ui_scale, &theme),
        inspect: find_inspect_windows(&frame, env.ui_scale, &theme),
    };
    let shot = Shot {
        kind,
        trigger: Trigger::Hotkey,
        frame: &frame,
        env: &env,
        requested,
        backend: capturer.name(),
        capture_ms,
        detections: Some(&det),
    };
    session.save(&shot)
}

//! Capture collector for phase 0.
//!
//! Leave it running while you play (game in borderless windowed mode).
//!
//! **Automatic mode** (`--auto`): as soon as the cursor stops in a game
//! menu, the region around it is analyzed. Each new tooltip or inspection
//! window is saved, and the full screen from time to time. No key is
//! simulated, and nothing is captured in raid or when the game is not in the
//! foreground.
//!
//! **Hotkeys** (always active, configurable in `config.toml`, section
//! `[collector]`):
//! - F7: tooltip (hover an item, wait for the tooltip, press);
//! - F8: inspection window (cursor on the window);
//! - F9: icon (cursor on the item in the inventory);
//! - F10: full screen.
//!
//! Each capture produces a PNG, a metadata JSON (UI scale, DPI, HDR,
//! language, cursor, detections…) and a line in `manifest.jsonl`. Captures
//! are always limited to the game window.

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
#[command(name = "ts-collector", about = "In-game capture collection for Rublens")]
struct Cli {
    /// Output folder (otherwise: setting `collector.output_dir`, then `./captures`).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Automatic collection (otherwise: setting `collector.auto.enabled`).
    #[arg(long)]
    auto: bool,
    /// Disables the hotkey confirmation beep.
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
    let (listener, failures) = HotkeyListener::start(bindings.clone(), Vec::new())?;

    println!("Rublens — capture collector");
    println!("  output   : {}", session.dir.display());
    println!("  language : {locale}   mode: {}", settings.general.game_mode);
    if fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        println!("  ⚠ the game is in exclusive fullscreen: switch to borderless windowed");
    }
    for (kind, hk) in &bindings {
        let ok = !failures.iter().any(|f| f.hotkey == *hk);
        println!("  {:<6} : {}{}", hk, kind.label(), if ok { "" } else { "  (NOT AVAILABLE)" });
    }
    let a = &settings.collector.auto;
    if auto_enabled {
        println!(
            "  auto     : ON — capture after {} ms at rest in a menu, full screen at most every {} s, limit {} MB",
            a.rest_ms, a.fullscreen_interval_secs, a.max_session_mb
        );
    } else {
        println!("  auto     : off (--auto option)");
    }
    println!("  Ctrl+C to quit.\n");

    let mut capturer = GdiCapturer::new();
    let mut auto = auto::AutoCollector::new(&settings);
    let ticker = if auto_enabled { tick(auto.poll_interval()) } else { crossbeam_channel::never() };
    // Frequent reports at the start (to check that everything works), then spaced out.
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
                    Err(e) => eprintln!("capture failed: {e:#}"),
                }
            }
            recv(ticker) -> _ => {
                match auto.tick(&mut session, &mut capturer) {
                    Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                    Err(e) => eprintln!("automatic collection: {e:#}"),
                }
            }
            recv(report) -> _ => {
                reports += 1;
                if auto_enabled && (reports <= 5 || reports.is_multiple_of(5)) {
                    println!(
                        "— {} min: {} captures ({:.0} MB); {}",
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
    let cursor = ts_platform::system::cursor_pos().context("cursor position")?;
    let env = Env::new(cursor, ts_platform::game::find_game_window()).context("no monitor found")?;
    let c = &settings.collector;
    let requested = match kind {
        Kind::Tooltip => env.region(c.tooltip.region),
        Kind::Inspect => env.region(c.inspect.region),
        Kind::Icon => env.region(c.icon.region),
        Kind::Fullscreen => Some(env.bounds),
    }
    .context("region outside the game window")?;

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

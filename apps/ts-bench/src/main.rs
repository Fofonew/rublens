//! Rublens test bench.
//!
//! ```text
//! ts-bench env                      detected environment (game, monitors, HDR, language)
//! ts-bench data                     downloads / revalidates the data and prints the timings
//! ts-bench search "Salewa"          fuzzy search (as after an OCR read)
//! ts-bench price "M4A1"             full prices of the matched item
//! ts-bench match-bench              search robustness against OCR noise (synthetic)
//! ts-bench snapshot                 generates the snapshot embedded in the executable
//! ts-bench icon                     draws the application icon files
//! ts-bench log rublens.log          automatic reads of a log that showed no card
//! ```
//! Common options: `--mode regular|pve|season`, `--lang fr` (otherwise: settings, then detection).

mod hover;
mod icon;
mod log_review;
mod maps;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ts_config::{AppPaths, ConfigStore, Settings};
use ts_core::matcher::FieldFilter;
use ts_core::pricing::{BestSale, PriceSummary, summarize};
use ts_core::{Catalog, GameMode, Locale, SearchOptions};
use ts_data::{DiskCache, HttpSource, Loader, RemoteSource, ResourceKey};

use ts_core::format as fmt;
mod noise;

#[derive(Parser)]
#[command(name = "ts-bench", about = "Rublens test bench")]
struct Cli {
    /// Game mode (otherwise: settings).
    #[arg(long, global = true)]
    mode: Option<GameModeArg>,
    /// Game language, e.g. `fr` (otherwise: settings, then automatic detection).
    #[arg(long, global = true)]
    lang: Option<String>,
    /// Verbose logs.
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum GameModeArg {
    Regular,
    Pve,
    Season,
}

#[derive(Subcommand)]
enum Cmd {
    /// Size the game seems to draw at, from each part of full-screen captures.
    Size { png: Vec<std::path::PathBuf> },
    /// Prints the detected environment.
    Env,
    /// Downloads / revalidates the data and prints the timings.
    Data {
        /// Uses local data only (cache, snapshot).
        #[arg(long)]
        offline: bool,
    },
    /// Fuzzy search in item names.
    Search {
        query: String,
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// Searches short names only (text printed on the icons).
        #[arg(long)]
        short: bool,
    },
    /// Prices of the item closest to the query.
    Price { query: String },
    /// Measures the search robustness against synthetic OCR noise.
    MatchBench {
        #[arg(long, default_value_t = 3000)]
        samples: usize,
        /// Error probability per character.
        #[arg(long, default_value_t = 0.08)]
        noise: f64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Compares OCR settings on the tooltips and titles of a capture folder.
    Ocr {
        dir: PathBuf,
        /// OCR engine language (otherwise: game language).
        #[arg(long)]
        ocr_lang: Option<String>,
    },
    /// Shows what the automatic collection sees (read-only).
    Probe {
        #[arg(long, default_value_t = 5)]
        secs: u64,
    },
    /// Runs the detectors (tooltip, inspection) on a capture folder.
    Detect { dir: PathBuf },
    /// Replays the application pipeline (scan → identification) on a
    /// capture folder, with the real cursor position.
    Scan {
        dir: PathBuf,
        /// Item frame first, then the tooltip, like the automatic scan.
        #[arg(long)]
        quick: bool,
    },
    /// Quick read (short name on the icons) on a full-screen capture, at the
    /// given points (`x,y` in image pixels) or, without points, on a grid of
    /// points covering the image.
    Cells {
        png: PathBuf,
        points: Vec<String>,
        /// UI scale (otherwise: derived from the image size).
        #[arg(long)]
        scale: Option<f32>,
        /// Saves the images sent to the OCR into this folder.
        #[arg(long)]
        dump: Option<PathBuf>,
        /// Settles doubtful reads with the reference icons (downloaded into
        /// the cache folder).
        #[arg(long)]
        icons: bool,
        /// Short-name preparation to measure: `stretch` or `no-stretch` (default: the
        /// application's).
        #[arg(long)]
        prep: Vec<String>,
    },
    /// Puts the cursor at random points of every item of full-screen captures:
    /// the same item must come out wherever it is.
    Hover {
        png: Vec<PathBuf>,
        /// Points in each item.
        #[arg(long, default_value_t = 12)]
        points: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Lists every item, not only the names in doubt.
        #[arg(long)]
        all: bool,
    },
    /// Reads every item of a full-screen capture at once, like the stash
    /// prices, and prints the time each step takes.
    Stash {
        png: PathBuf,
        /// UI scale (otherwise: derived from the image size).
        #[arg(long)]
        scale: Option<f32>,
    },
    /// Reads the price at the given points (`x,y`) of full-screen captures,
    /// like Ctrl+C in the application. Without points: every price found on a
    /// grid of points.
    Amount {
        png: PathBuf,
        #[arg(value_parser = parse_point)]
        points: Vec<(i32, i32)>,
        /// UI scale (otherwise: derived from the image size).
        #[arg(long)]
        scale: Option<f32>,
    },
    /// Reads the quest at the given points (`x,y`) of a full-screen capture,
    /// like F7 in the application.
    Quest { png: PathBuf, points: Vec<String> },
    /// Generates the embedded snapshot files.
    Snapshot {
        #[arg(long, default_value = "crates/ts-data/snapshot")]
        out: PathBuf,
        /// Languages to embed (`all` or a list: `en,fr,ru`). Default: English
        /// only. The other languages are downloaded at first launch
        /// (~250 KB), with an English fallback meanwhile.
        #[arg(long, default_value = "en")]
        langs: String,
    },
    /// Reads a Rublens log again and lists the automatic reads that showed no
    /// card: unknown names, and doubtful ones that nothing settled.
    Log {
        file: PathBuf,
        /// Lists every read, not only those without a card.
        #[arg(long)]
        all: bool,
    },
    /// Writes the map list of `ts-map` from `src/data/maps.json` of the
    /// tarkov-dev repository, downloaded beforehand.
    Maps {
        source: PathBuf,
        #[arg(long, default_value = "crates/ts-map/data/maps.json")]
        out: PathBuf,
    },
    /// Draws the application icon: `rublens.ico` for the executable and the
    /// installer, and the pictures of the installer.
    Icon {
        #[arg(long, default_value = "apps/rublens/assets")]
        out: PathBuf,
    },
}

struct Ctx {
    settings: Arc<Settings>,
    paths: AppPaths,
    mode: GameMode,
    locale: Locale,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_max_level(if cli.verbose { tracing::Level::DEBUG } else { tracing::Level::WARN })
        .with_target(false)
        .init();
    ts_platform::dpi::init_per_monitor_v2();

    let paths = AppPaths::resolve().context("application folders")?;
    paths.ensure_dirs()?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();
    let mode = match cli.mode {
        Some(GameModeArg::Regular) => GameMode::Regular,
        Some(GameModeArg::Pve) => GameMode::Pve,
        Some(GameModeArg::Season) => GameMode::Season,
        None => settings.general.game_mode,
    };
    let locale = match &cli.lang {
        Some(l) => l.parse::<Locale>()?,
        None => settings.general.game_language.resolve(ts_platform::system::detect_game_locale()),
    };
    // Intelligence Center level of the character of this mode.
    let mut settings = (*settings).clone();
    settings.general.game_mode = mode;
    let settings = std::sync::Arc::new(settings.with_progress(None));
    let ctx = Ctx { settings, paths, mode, locale };

    match cli.cmd {
        Cmd::Env => env(&ctx),
        Cmd::Data { offline } => data(&ctx, offline),
        Cmd::Search { query, limit, short } => search(&ctx, &query, limit, short),
        Cmd::Price { query } => price(&ctx, &query),
        Cmd::MatchBench { samples, noise, seed } => match_bench(&ctx, samples, noise, seed),
        Cmd::Snapshot { out, langs } => snapshot(&ctx, &out, &langs),
        Cmd::Icon { out } => icon::write(&out),
        Cmd::Maps { source, out } => maps::write(&source, &out),
        Cmd::Log { file, all } => log_review::run(&catalog(&ctx)?, &file, all),
        Cmd::Detect { dir } => detect(&dir),
        Cmd::Scan { dir, quick } => scan_replay(&ctx, &dir, quick),
        Cmd::Cells { png, points, scale, dump, icons, prep } => cells(&ctx, &png, &points, scale, dump.as_deref(), icons, &prep),
        Cmd::Size { png } => drawn_size(&png),
        Cmd::Hover { png, points, seed, all } => hover::run(&std::sync::Arc::new(catalog(&ctx)?), &png, points, seed, all),
        Cmd::Amount { png, points, scale } => amount(&png, &points, scale),
        Cmd::Quest { png, points } => quest(&ctx, &png, &points),
        Cmd::Stash { png, scale } => stash(&ctx, &png, scale),
        Cmd::Probe { secs } => probe(secs),
        Cmd::Ocr { dir, ocr_lang } => ocr_bench(&ctx, &dir, ocr_lang.as_deref()),
    }
}

fn source(ctx: &Ctx) -> Arc<dyn RemoteSource> {
    Arc::new(HttpSource::new(
        &ctx.settings.data.base_url,
        Duration::from_secs(ctx.settings.data.request_timeout_secs),
        &ts_data::default_user_agent(),
    ))
}

/// Local catalog if available, otherwise downloaded.
fn catalog(ctx: &Ctx) -> Result<Catalog> {
    let mut loader = Loader::new(source(ctx), DiskCache::new(&ctx.paths.cache_dir));
    let t = Instant::now();
    match loader.load_local(ctx.mode, ctx.locale) {
        Some(c) if c.locale() == ctx.locale => {
            eprintln!("local catalog ({:?}) loaded in {} ms", c.origin(), t.elapsed().as_millis());
            return Ok(c);
        }
        Some(c) => eprintln!("\"{}\" names not available locally (fallback \"{}\"), downloading…", ctx.locale, c.locale()),
        None => eprintln!("no local data, downloading…"),
    }
    Ok(loader.refresh(ctx.mode, ctx.locale)?.0)
}

fn env(ctx: &Ctx) -> Result<()> {
    println!("== Settings");
    println!("  file              : {}", ctx.paths.config_file.display());
    println!("  cache             : {}", ctx.paths.cache_dir.display());
    let logs = ts_platform::game_logs::logs_dir(&ctx.settings.general.game_dir);
    let mode = logs.as_deref().and_then(|l| ts_platform::game_logs::GameWatcher::new().poll(l));
    println!("  game logs         : {}", logs.map(|p| p.display().to_string()).unwrap_or_else(|| "not found".into()));
    println!("  game mode (logs)  : {}", mode.map(|m| format!("{m:?}")).unwrap_or_else(|| "unknown".into()));
    println!("  portable mode     : {}", ctx.paths.portable);
    println!("  game mode         : {}", ctx.mode);
    println!("  language setting  : {:?}", ctx.settings.general.game_language);
    println!("  language in use   : {} ({})", ctx.locale, ctx.locale.native_name());

    println!("\n== Game (settings files)");
    let gs = ts_platform::game_settings::read();
    match ts_platform::game_settings::settings_dir() {
        Some(d) => println!("  folder            : {}", d.display()),
        None => println!("  folder            : not found"),
    }
    println!("  game language     : {:?} → {:?}", gs.language_code, gs.language);
    println!("  display mode      : {:?}", gs.fullscreen_mode);
    if gs.fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        println!("  ⚠ exclusive fullscreen: the overlay cannot be shown, switch to borderless windowed");
    }
    println!("  resolution        : {:?}", gs.resolution);
    println!("  system language   : {:?}", ts_platform::system::user_locale_tag());

    println!("\n== Game window");
    match ts_platform::game::find_game_window() {
        Some(w) => {
            println!("  client area       : {:?} ({}x{})", w.client_rect, w.client_rect.width(), w.client_rect.height());
            println!("  foreground        : {}", w.foreground);
            println!("  minimized         : {}", w.minimized);
            println!("  UI scale          : {:.3}", w.ui_scale());
            if let Some(m) = &w.monitor {
                println!("  monitor           : {} {:?} ({:.0} %, HDR {:?})", m.device_name, m.rect, m.scale * 100.0, m.advanced_color);
            }
        }
        None => println!("  game not running"),
    }

    println!("\n== Monitors");
    for (name, hdr) in ts_platform::display::advanced_color_by_device() {
        println!("  {name} : advanced color (HDR) = {hdr}");
    }
    if let Some(p) = ts_platform::system::cursor_pos()
        && let Some(m) = ts_platform::display::monitor_at(p)
    {
        println!("  under the cursor  : {} {:?} DPI {} ({:.0} %)", m.device_name, m.rect, m.dpi, m.scale * 100.0);
    }
    println!("  virtual desktop   : {:?}", ts_platform::display::virtual_screen());

    let (n, bytes) = ts_data::snapshot::summary();
    println!("\n== Embedded snapshot: {n} files, {:.1} MB", bytes as f64 / 1e6);
    Ok(())
}

fn data(ctx: &Ctx, offline: bool) -> Result<()> {
    let mut loader = Loader::new(source(ctx), DiskCache::new(&ctx.paths.cache_dir));
    let t = Instant::now();
    let local = loader.load_local(ctx.mode, ctx.locale);
    println!(
        "local    : {} in {} ms",
        local.as_ref().map_or("no data".to_string(), |c| format!("{} items ({:?})", c.items().len(), c.origin())),
        t.elapsed().as_millis()
    );
    if offline {
        return Ok(());
    }
    let (cat, report) = loader.refresh(ctx.mode, ctx.locale)?;
    for r in &report.resources {
        println!("{:<22} {:>6} ms  {:?}", r.key.url_path(), r.elapsed_ms, r.outcome);
    }
    println!("index    : {} ms", report.build_ms);
    println!("total    : {} ms", report.total_ms);
    println!(
        "catalog  : {} items, {} traders, {} search entries ({:?})",
        cat.items().len(),
        cat.traders().len(),
        cat.name_index().len(),
        cat.origin()
    );
    if let Some(u) = cat.prices_updated_at() {
        println!("latest prices: {} ago", fmt::ago(u, "d"));
    }
    Ok(())
}

fn search(ctx: &Ctx, query: &str, limit: usize, short: bool) -> Result<()> {
    let cat = std::sync::Arc::new(catalog(ctx)?);
    let opts = SearchOptions { limit, fields: if short { FieldFilter::ShortNameOnly } else { FieldFilter::Any }, ..Default::default() };
    // Warm-up (allocations), then measure.
    let _ = cat.search(query, &opts);
    let t = Instant::now();
    let res = cat.search(query, &opts);
    let us = t.elapsed().as_micros();
    for m in &res {
        let it = cat.item(m.item_index).unwrap();
        println!("{:.3}  {:<9} {}  [{}]", m.score, format!("{:?}", m.field), it.display_name(), it.short_name);
    }
    println!("({} results in {us} µs)", res.len());
    Ok(())
}

fn price(ctx: &Ctx, query: &str) -> Result<()> {
    let cat = std::sync::Arc::new(catalog(ctx)?);
    let Some(m) = cat.search(query, &SearchOptions::default()).into_iter().next() else {
        bail!("no item matches \"{query}\"");
    };
    let item = cat.item(m.item_index).unwrap();
    let s = summarize(item, &cat, &ctx.settings.sell_rules(), None);
    print_summary(&cat, item, &s, m.score);
    Ok(())
}

fn print_summary(cat: &Catalog, item: &ts_core::Item, s: &PriceSummary, score: f32) {
    println!("{}  [{}]   (confidence {:.0} %, {}; {} slot(s))", item.display_name(), item.short_name, score * 100.0, cat.mode(), s.slots);
    match &s.flea {
        Some(f) => {
            println!("  Recent flea      : {}", fmt::rub(f.last_low.unwrap_or(f.reference)));
            if let Some(a) = f.avg24h {
                println!("  24 h average     : {}", fmt::rub(a));
            }
            if let Some(c) = f.change_48h_percent {
                println!("  48 h trend       : {c:+.1} %");
            }
            if let Some(fee) = f.fee {
                println!("  Selling fee      : {}  → net {}  ({} / slot)", fmt::rub(fee), fmt::rub(f.net), fmt::rub(f.net_per_slot));
            }
            if let Some(u) = f.updated {
                println!("  Updated          : {} ago", fmt::ago(u, "d"));
            }
        }
        None if s.flea_banned => println!("  Flea             : banned from sale"),
        None => println!("  Flea             : no price"),
    }
    match &s.best_trader {
        Some(t) => {
            let native = if t.currency != "RUB" { format!(" ({} {})", t.price, t.currency) } else { String::new() };
            println!(
                "  Best trader      : {} → {}{native}  ({} / slot)",
                t.trader_name,
                fmt::rub(t.price_rub),
                fmt::rub(t.price_rub_per_slot)
            );
        }
        None => println!("  Traders          : no buyback"),
    }
    let verdict = match s.best {
        BestSale::Flea => "sell on the flea",
        BestSale::Trader => "sell to the trader",
        BestSale::None => "unsellable",
    };
    let gap = match (s.advice.flea_gain, s.advice.flea_gain_percent) {
        (Some(g), Some(p)) => format!(" (flea {g:+} ₽ net, {p:+.1} %; reason: {:?})", s.advice.reason),
        _ => format!(" (reason: {:?})", s.advice.reason),
    };
    println!("  ⇒ {verdict}{gap}");
}

fn match_bench(ctx: &Ctx, samples: usize, noise_p: f64, seed: u64) -> Result<()> {
    let cat = std::sync::Arc::new(catalog(ctx)?);
    let named: Vec<usize> = (0..cat.items().len()).filter(|&i| !cat.items()[i].name.is_empty()).collect();
    if named.is_empty() {
        bail!("catalog without names");
    }
    let mut rng = noise::Rng::new(seed);
    let opts = SearchOptions::default();
    let (mut ok, mut ok_top3) = (0usize, 0usize);
    let mut times = Vec::with_capacity(samples);
    let mut failures = Vec::new();
    for _ in 0..samples {
        let idx = named[rng.below(named.len())];
        let truth = &cat.items()[idx];
        let noisy = noise::corrupt(&truth.name, noise_p, &mut rng);
        let t = Instant::now();
        let res = cat.search(&noisy, &opts);
        times.push(t.elapsed().as_micros() as u64);
        // Distinct items can share the same name (presets…): compare the
        // names, not the ids.
        let same = |m: &ts_core::Match| cat.item(m.item_index).is_some_and(|it| it.name == truth.name);
        if res.first().is_some_and(same) {
            ok += 1;
        } else if failures.len() < 8 {
            failures.push((noisy.clone(), truth.name.clone(), res.first().map(|m| cat.items()[m.item_index].name.clone())));
        }
        if res.iter().take(3).any(same) {
            ok_top3 += 1;
        }
    }
    times.sort_unstable();
    let pct = |q: f64| times[((times.len() as f64 - 1.0) * q) as usize];
    println!("{} ({}): {samples} queries, noise {:.0} % per character", cat.locale(), cat.mode(), noise_p * 100.0);
    println!("  top-1 accuracy  : {:.2} %", ok as f64 * 100.0 / samples as f64);
    println!("  top-3 accuracy  : {:.2} %", ok_top3 as f64 * 100.0 / samples as f64);
    println!("  latency         : median {} µs, p95 {} µs, p99 {} µs, max {} µs", pct(0.5), pct(0.95), pct(0.99), times[times.len() - 1]);
    if !failures.is_empty() {
        println!("  failure examples:");
        for (noisy, truth, got) in failures {
            println!("    \"{noisy}\" → {:?} (expected \"{truth}\")", got.unwrap_or_default());
        }
    }
    Ok(())
}

fn snapshot(ctx: &Ctx, out: &PathBuf, langs: &str) -> Result<()> {
    let locales: Vec<Locale> = if langs.eq_ignore_ascii_case("all") {
        Locale::ALL.to_vec()
    } else {
        langs.split(',').map(|l| l.trim().parse::<Locale>()).collect::<Result<_, _>>()?
    };
    std::fs::create_dir_all(out)?;
    // Start from scratch so that no stale file gets embedded.
    for e in std::fs::read_dir(out)? {
        let p = e?.path();
        if p.to_string_lossy().ends_with(".json.gz") {
            std::fs::remove_file(p)?;
        }
    }
    let src = source(ctx);
    let mut total = 0usize;
    for mode in GameMode::ALL {
        let mut keys = vec![ResourceKey::Items(mode), ResourceKey::Traders(mode), ResourceKey::Quests(mode), ResourceKey::Hideout(mode)];
        for &l in &locales {
            keys.push(ResourceKey::ItemNames(mode, l));
            keys.push(ResourceKey::TraderNames(mode, l));
            keys.push(ResourceKey::QuestNames(mode, l));
            keys.push(ResourceKey::StationNames(mode, l));
        }
        for key in keys {
            let t = Instant::now();
            let bytes = ts_data::loader::fetch_entry(&*src, key).with_context(|| key.url_path())?;
            std::fs::write(out.join(key.file_name()), &bytes)?;
            total += bytes.len();
            println!("{:<24} {:>8.1} KB  {:>5} ms", key.url_path(), bytes.len() as f64 / 1024.0, t.elapsed().as_millis());
        }
    }
    println!("snapshot: {:.2} MB in {}", total as f64 / 1e6, out.display());
    println!("rebuild to embed it (cargo build --release).");
    Ok(())
}

fn quest(ctx: &Ctx, png: &std::path::Path, points: &[String]) -> Result<()> {
    let catalog = catalog(ctx)?;
    let quests = catalog.needs().quests();
    let frame = ts_capture::Frame::load_png(png, ts_platform::Point::new(0, 0))?;
    let mut scanner = ts_scan::Scanner::new(ts_scan::open_ocr(ctx.locale)?.engine, ts_scan::ScannerConfig::default());
    for p in points {
        let (x, y) = p.split_once(',').context("expected x,y")?;
        let cursor = ts_platform::Point::new(x.trim().parse()?, y.trim().parse()?);
        let scan =
            ts_scan::ScanContext { cursor, bounds: frame.rect(), ui_scale: ts_platform::game::ui_scale_for(frame.width, frame.height) };
        let t = Instant::now();
        let read = scanner.quest(&frame, &scan, quests)?;
        let ms = t.elapsed().as_millis();
        let text = match read {
            Some(ts_scan::QuestRead::Known(i)) => format!("{} → {}", quests[i].name, quests[i].wiki_page.as_deref().unwrap_or("-")),
            Some(ts_scan::QuestRead::Unknown(name)) => format!("not in the data: {name:?}"),
            None => "—".into(),
        };
        println!("({x:>4},{y:>4}) {ms:>4} ms  {text}");
    }
    Ok(())
}

fn detect(dir: &std::path::Path) -> Result<()> {
    use ts_platform::Point;
    let theme = ts_vision::UiTheme::default();
    let mut metas: Vec<_> =
        std::fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    metas.sort();
    let (mut n, mut tips, mut wins) = (0, 0, 0);
    let mut times = Vec::new();
    for m in metas {
        let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&m)?)?;
        let image = dir.join(meta["image"].as_str().unwrap_or_default());
        let scale = meta["ui_scale"].as_f64().unwrap_or(1.0) as f32;
        let cur = Point::new(
            meta["cursor_in_image"]["x"].as_i64().unwrap_or(0) as i32,
            meta["cursor_in_image"]["y"].as_i64().unwrap_or(0) as i32,
        );
        let frame = ts_capture::Frame::load_png(&image, Point::new(0, 0)).with_context(|| image.display().to_string())?;
        let t = Instant::now();
        let tip = ts_vision::find_tooltip(&frame, cur, scale, &theme);
        let t_tip = t.elapsed();
        let insp = ts_vision::find_inspect_windows(&frame, scale, &theme);
        let t_all = t.elapsed();
        times.push((frame.width * frame.height, t_tip, t_all));
        n += 1;
        tips += tip.is_some() as usize;
        wins += insp.len();
        let tip_s = tip.map_or("-".into(), |b| {
            format!("{}x{} at ({:+},{:+})", b.rect.width(), b.rect.height(), b.rect.left - cur.x, b.rect.top - cur.y)
        });
        println!(
            "{:<34} {:>9}  tooltip {:<26} inspection {}  ({:.2} ms / {:.2} ms)",
            image.file_name().unwrap().to_string_lossy(),
            format!("{}x{}", frame.width, frame.height),
            tip_s,
            insp.len(),
            t_tip.as_secs_f64() * 1e3,
            t_all.as_secs_f64() * 1e3
        );
        for w in &insp {
            let b = w.title_bar;
            println!(
                "      bar ({},{})-({},{}) {}x{}  {}",
                b.left,
                b.top,
                b.right,
                b.bottom,
                b.width(),
                b.height(),
                if w.close_button.is_some() { "button" } else { "magnifier" }
            );
        }
    }
    println!("{n} images: {tips} tooltips, {wins} inspection windows");
    Ok(())
}

fn probe(secs: u64) -> Result<()> {
    let game = ts_platform::game::find_game_window();
    println!("game window: {:?}", game.as_ref().map(|g| (g.hwnd, g.client_rect)));
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        let cur = ts_platform::system::cursor_pos();
        println!(
            "cursor {:?}  state {:?}  button {:5}  game in foreground {}",
            cur.map(|p| (p.x, p.y)),
            ts_platform::system::cursor_state(),
            ts_platform::system::mouse_button_down(),
            game.as_ref().is_some_and(|g| ts_platform::game::is_foreground(g.hwnd)),
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Text regions detected in a capture folder: (image, kind, region).
fn text_regions(dir: &std::path::Path) -> Result<Vec<(String, &'static str, ts_capture::Frame, ts_platform::Rect)>> {
    use ts_platform::Point;
    let theme = ts_vision::UiTheme::default();
    let mut metas: Vec<_> =
        std::fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    metas.sort();
    let mut out = Vec::new();
    for m in metas {
        let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&m)?)?;
        let name = meta["image"].as_str().unwrap_or_default().to_owned();
        let scale = meta["ui_scale"].as_f64().unwrap_or(1.0) as f32;
        let cur = Point::new(
            meta["cursor_in_image"]["x"].as_i64().unwrap_or(0) as i32,
            meta["cursor_in_image"]["y"].as_i64().unwrap_or(0) as i32,
        );
        let frame = ts_capture::Frame::load_png(&dir.join(&name), Point::new(0, 0))?;
        if let Some(t) = ts_vision::find_tooltip(&frame, cur, scale, &theme) {
            out.push((name.clone(), "tooltip", frame.clone(), t.text));
        }
        for w in ts_vision::find_inspect_windows(&frame, scale, &theme) {
            out.push((name.clone(), "inspection", frame.clone(), w.title_text));
        }
    }
    Ok(out)
}

fn ocr_bench(ctx: &Ctx, dir: &std::path::Path, ocr_lang: Option<&str>) -> Result<()> {
    use ts_ocr::{Prepare, TextRecognizer, WinOcr};
    println!("Windows OCR available for: {:?}", WinOcr::available_languages());
    let tag = ocr_lang.map(str::to_owned).unwrap_or_else(|| match ctx.locale {
        Locale::En => "en-US".into(),
        l => l.code().into(),
    });
    let mut engine = match WinOcr::new(&tag) {
        Ok(e) => e,
        Err(e) => {
            println!("{e}; falling back to the Windows profile languages");
            WinOcr::from_user_profile()?
        }
    };
    println!("engine: {}", engine.name());
    let cat = std::sync::Arc::new(catalog(ctx)?);
    let regions = text_regions(dir)?;
    println!("{} text regions detected\n", regions.len());

    let variants = [
        Prepare { upscale: 1, invert: false, padding: 6, min_channel: false },
        Prepare { upscale: 1, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 2, invert: false, padding: 6, min_channel: false },
        Prepare { upscale: 2, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 3, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 3, invert: true, padding: 8, min_channel: true },
    ];
    // Per variant: (time in µs, found name, score, OCR text).
    let mut results: Vec<Vec<(u64, String, f32, String)>> = vec![Vec::new(); variants.len()];
    for (name, kind, frame, rect) in &regions {
        println!("{} ({kind}, {}x{} px)", &name[..name.len().min(30)], rect.width(), rect.height());
        for (vi, v) in variants.iter().enumerate() {
            let t = Instant::now();
            let Some(img) = ts_ocr::prepare(frame, *rect, *v) else { continue };
            let text = engine.recognize(&img).map(|o| ts_ocr::clean_text(&o.text())).unwrap_or_else(|e| format!("<{e}>"));
            let ocr_us = t.elapsed().as_micros() as u64;
            let m = cat.search(&text, &SearchOptions::default()).into_iter().next();
            let (found, score) = m.map_or((String::new(), 0.0), |m| (cat.items()[m.item_index].name.clone(), m.score));
            println!("   {:<7} {:>6.1} ms  \"{}\" → {} ({:.2})", v.label(), ocr_us as f64 / 1000.0, text, found, score);
            results[vi].push((ocr_us, found, score, text));
        }
    }
    // Approximate ground truth: the name found most often for each region.
    let truth: Vec<String> = (0..regions.len())
        .map(|i| {
            let mut votes: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
            for r in &results {
                if let Some((_, f, s, _)) = r.get(i)
                    && *s >= 0.5
                {
                    *votes.entry(f.as_str()).or_default() += 1;
                }
            }
            votes.into_iter().max_by_key(|(_, n)| *n).map(|(f, _)| f.to_owned()).unwrap_or_default()
        })
        .collect();
    println!("\n{:<8} {:>9} {:>9} {:>14} {:>16}", "setting", "med. ms", "max ms", "right item", "exact text");
    for (vi, v) in variants.iter().enumerate() {
        let r = &results[vi];
        let mut times: Vec<u64> = r.iter().map(|x| x.0).collect();
        times.sort_unstable();
        let ok = r.iter().zip(&truth).filter(|((_, f, _, _), t)| !t.is_empty() && f == *t).count();
        let exact = r
            .iter()
            .zip(&truth)
            .filter(|((_, _, _, txt), t)| !t.is_empty() && ts_core::text::normalize(txt) == ts_core::text::normalize(t))
            .count();
        println!(
            "{:<8} {:>9.1} {:>9.1} {:>9}/{:<4} {:>11}/{:<4}",
            v.label(),
            times.get(times.len() / 2).copied().unwrap_or(0) as f64 / 1000.0,
            times.last().copied().unwrap_or(0) as f64 / 1000.0,
            ok,
            r.len(),
            exact,
            r.len()
        );
    }
    Ok(())
}

/// Replays `ts_scan` on captures: each image stands in for the screen.
fn scan_replay(ctx: &Ctx, dir: &std::path::Path, quick: bool) -> Result<()> {
    use ts_platform::{Point, Rect};
    use ts_scan::{MatchPolicy, ScanContext, ScanKind, ScanTimings, Scanner, ScannerConfig};

    struct Still(ts_capture::Frame);
    impl ts_capture::ScreenCapturer for Still {
        fn name(&self) -> &'static str {
            "image"
        }
        fn capture(&mut self, region: Rect) -> Result<ts_capture::Frame, ts_capture::CaptureError> {
            let r = region.intersect(&self.0.rect()).ok_or(ts_capture::CaptureError::OutsideScreen(region))?;
            self.0.crop(r).ok_or(ts_capture::CaptureError::OutsideScreen(region))
        }
    }

    let cat = std::sync::Arc::new(catalog(ctx)?);
    let ocr = ts_scan::open_ocr(ctx.locale)?;
    println!("engine: {}{}", ocr.engine.language(), ocr.warning.map(|w| format!(" ⚠ {w}")).unwrap_or_default());
    let mut scanner = Scanner::new(ocr.engine, ScannerConfig::default());
    scanner.know(&cat);
    let policy = MatchPolicy::default();
    let mut metas: Vec<_> =
        std::fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    metas.sort();
    let (mut found, mut sure, mut total_ms) = (0, 0, Vec::new());
    let kind = if quick { ScanKind::Quick } else { ScanKind::Hover };
    for m in &metas {
        let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(m)?)?;
        let name = meta["image"].as_str().unwrap_or_default();
        let scale = meta["ui_scale"].as_f64().unwrap_or(1.0) as f32;
        let cursor = Point::new(
            meta["cursor_in_image"]["x"].as_i64().unwrap_or(0) as i32,
            meta["cursor_in_image"]["y"].as_i64().unwrap_or(0) as i32,
        );
        let frame = ts_capture::Frame::load_png(&dir.join(name), Point::new(0, 0))?;
        let sctx = ScanContext { cursor, bounds: frame.rect(), ui_scale: scale };
        let mut screen = Still(frame);
        let mut t = ScanTimings::default();
        let started = std::time::Instant::now();
        let line = match scanner.scan(&mut screen, &sctx, kind, &mut t) {
            Ok(r) => {
                found += 1;
                let ident = match r.target {
                    ts_scan::Target::Cell => ts_scan::identify_short(&cat, &r.text, r.cells, &policy),
                    _ => ts_scan::identify_lines(&cat, &r.lines, r.clipped, &policy),
                };
                match ident {
                    Some(id) => {
                        if id.confidence == ts_scan::Confidence::High {
                            sure += 1;
                        }
                        let item = cat.item(id.item_index).map(|i| i.display_name()).unwrap_or_default();
                        format!(
                            "{:?} \"{}\" → {item} ({:.0} %{})",
                            r.target,
                            r.lines.join(" | "),
                            id.score * 100.0,
                            id.doubt.map(|d| format!(", {d:?}")).unwrap_or_default()
                        )
                    }
                    None => format!("{:?} \"{}\" → unknown", r.target, r.lines.join(" | ")),
                }
            }
            Err(e) => format!("— {e}"),
        };
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        total_ms.push(ms);
        println!(
            "{name:<28} {ms:>6.1} ms (detection {:.1}, OCR {:.1})  {line}",
            t.detect.as_secs_f64() * 1000.0,
            t.ocr.as_secs_f64() * 1000.0
        );
    }
    total_ms.sort_by(f64::total_cmp);
    let median = total_ms.get(total_ms.len() / 2).copied().unwrap_or(0.0);
    println!("\n{} captures: {found} reads, {sure} of them certain; median {median:.1} ms (excluding screen capture)", metas.len());
    Ok(())
}

/// Quick read (grid item → short name → item) on a capture.
fn cells(
    ctx: &Ctx,
    png: &std::path::Path,
    points: &[String],
    scale: Option<f32>,
    dump: Option<&std::path::Path>,
    icons: bool,
    prep: &[String],
) -> Result<()> {
    use ts_platform::Point;
    use ts_scan::{Confidence, MatchPolicy, ScanContext, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};

    let cat = std::sync::Arc::new(catalog(ctx)?);
    let ocr = ts_scan::open_ocr(ctx.locale)?;
    let mut config = ScannerConfig::default();
    for p in prep {
        match p.as_str() {
            "stretch" => config.cell_stretch = true,
            "no-stretch" => config.cell_stretch = false,
            _ => anyhow::bail!("--prep: stretch or no-stretch"),
        }
    }
    let mut scanner = Scanner::new(ocr.engine, config);
    scanner.know(&cat);
    let policy = MatchPolicy::default();
    let frame = ts_capture::Frame::load_png(png, Point::new(0, 0))?;
    let scale = scale.unwrap_or_else(|| ts_platform::game::ui_scale_for(frame.width, frame.height));
    let pts: Vec<Point> = if points.is_empty() {
        let step = (40.0 * scale) as usize;
        (0..frame.height as i32).step_by(step).flat_map(|y| (0..frame.width as i32).step_by(step).map(move |x| Point::new(x, y))).collect()
    } else {
        points
            .iter()
            .filter_map(|p| p.split_once(',').and_then(|(x, y)| Some(Point::new(x.trim().parse().ok()?, y.trim().parse().ok()?))))
            .collect()
    };
    if let Some(d) = dump {
        std::fs::create_dir_all(d)?;
    }
    let ctx_for = |cursor| ScanContext { cursor, bounds: frame.rect(), ui_scale: scale };
    let store = icons.then(|| icon_store(ctx));
    let mut seen = std::collections::HashSet::new();
    let (mut items, mut sure, mut settled, mut times) = (0, 0, 0, Vec::new());
    for p in pts {
        let mut t = ScanTimings::default();
        let started = Instant::now();
        let sctx = ctx_for(p);
        let mut still = Still(&frame);
        let Ok(Some(found)) = scanner.locate(&mut still, &sctx, &[Target::Cell], &mut t) else { continue };
        // On a grid of points, each item is read only once.
        if points.is_empty() && !seen.insert(found.anchor) {
            continue;
        }
        items += 1;
        if let (Some(d), Some(r)) = (dump, found.text_rect)
            && let Some(mut img) = ts_ocr::prepare(&found.frame, r, scanner.config().cell_prepare)
        {
            if scanner.config().cell_stretch {
                ts_ocr::stretch_levels(&mut img);
            }
            img.save_png(&d.join(format!("cell_{}_{}.png", p.x, p.y)))?;
        }
        let line = match scanner.read(&found, &mut t) {
            Ok(r) => match ts_scan::identify_short(&cat, &r.text, r.cells, &policy) {
                Some(id) => {
                    if id.confidence == Confidence::High {
                        sure += 1;
                    }
                    let item =
                        cat.item(id.item_index).map(|i| format!("{} ({}×{})", i.display_name(), i.width, i.height)).unwrap_or_default();
                    let mut line = format!(
                        "\"{}\" → {item} {:.0} %{}",
                        r.text,
                        id.score * 100.0,
                        id.doubt.map(|d| format!(" {d:?}")).unwrap_or_default()
                    );
                    if let Some(store) = store.as_ref().filter(|_| id.confidence != Confidence::High) {
                        let (verdict, detail) = settle_with_icons(&cat, store, &found, &id);
                        if let Some(v) = &verdict {
                            settled += 1;
                            line.push_str(&format!(
                                "\n{:>34}icon → {}",
                                "",
                                cat.item(v.item_index).map(|i| i.display_name()).unwrap_or_default()
                            ));
                        }
                        line.push_str(&format!("\n{:>34}{detail}", ""));
                    }
                    line
                }
                None => format!("\"{}\" → unknown", r.text),
            },
            Err(e) => format!("— {e}"),
        };
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        times.push(ms);
        let c = found.cells.unwrap_or_default();
        let a = found.anchor;
        println!("({:>4},{:>4}) {}×{} [{},{},{},{}] {:>5.1} ms  {line}", p.x, p.y, c.0, c.1, a.left, a.top, a.right, a.bottom, ms);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "\n{items} items, {sure} identified with certainty; median {:.1} ms (excluding screen capture)",
        times.get(times.len() / 2).copied().unwrap_or(0.0)
    );
    if icons {
        println!("icons: {settled} doubtful reads settled");
    }
    let _ = ScanKind::Quick;
    Ok(())
}

fn parse_point(s: &str) -> Result<(i32, i32), String> {
    let (x, y) = s.split_once(',').ok_or("expected x,y")?;
    Ok((x.trim().parse().map_err(|_| "bad x")?, y.trim().parse().map_err(|_| "bad y")?))
}

fn amount(png: &std::path::Path, points: &[(i32, i32)], scale: Option<f32>) -> Result<()> {
    let frame = ts_capture::Frame::load_png(png, ts_platform::Point::new(0, 0))?;
    let scale = scale.unwrap_or_else(|| ts_platform::game::ui_scale_for(frame.width, frame.height));
    let grid: Vec<(i32, i32)> =
        (0..frame.height as i32).step_by(8).flat_map(|y| (0..frame.width as i32).step_by(24).map(move |x| (x, y))).collect();
    let t = Instant::now();
    let mut found = std::collections::BTreeMap::new();
    let tried = if points.is_empty() { &grid } else { points };
    for &(x, y) in tried {
        match ts_vision::read_amount(&frame, ts_platform::Point::new(x, y), scale) {
            Some((v, r)) => {
                found.insert((r.left, r.top, v), r);
            }
            None if !points.is_empty() => println!("({x:4},{y:4}) no amount"),
            None => {}
        }
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / tried.len() as f64;
    for ((x, y, v), r) in &found {
        println!("({x:4},{y:4}) {v:>9} → {:>9}  {}×{}", ts_core::amount::undercut(*v, 100), r.width(), r.height());
    }
    println!("{} amounts, {ms:.2} ms per point", found.len());
    Ok(())
}

fn icon_store(ctx: &Ctx) -> ts_data::IconStore {
    let config = ts_data::IconConfig {
        base_url: ctx.settings.data.icons_url.clone(),
        dir: ctx.paths.cache_dir.join("icons"),
        user_agent: ts_data::default_user_agent(),
        timeout: Duration::from_secs(ctx.settings.data.request_timeout_secs),
    };
    ts_data::IconStore::start(&config, |b| ts_platform::image::decode(b).ok())
}

fn stash(ctx: &Ctx, png: &std::path::Path, scale: Option<f32>) -> Result<()> {
    let frame = ts_capture::Frame::load_png(png, ts_platform::Point::new(0, 0))?;
    let scale = scale.unwrap_or_else(|| ts_platform::game::ui_scale_for(frame.width, frame.height));
    let theme = ts_vision::UiTheme::default();
    let t = Instant::now();
    let cells = ts_vision::find_item_cells(&frame, scale, &theme);
    println!(
        "{} items ({} with a name) in {:.0} ms",
        cells.len(),
        cells.iter().filter(|c| c.name.is_some()).count(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    let cat = std::sync::Arc::new(catalog(ctx)?);
    let store = icon_store(ctx);
    let mut scanner = ts_scan::Scanner::new(ts_scan::open_ocr(ctx.locale)?.engine, ts_scan::ScannerConfig::default());
    scanner.know(&cat);
    for c in scanner.locate_all(&frame, scale) {
        let r = c.anchor;
        let text = scanner.read(&c, &mut ts_scan::ScanTimings::default()).map(|r| r.text).unwrap_or_else(|e| format!("<{e}>"));
        let ident = ts_scan::identify_short(&cat, &text, c.cells, &ts_scan::MatchPolicy::default());
        let (w, h) = c.cells.unwrap_or_default();
        let name = |i: &ts_scan::Identification| cat.item(i.item_index).map(|it| it.display_name()).unwrap_or_default();
        let item = ident.map_or_else(
            || "unknown".into(),
            |i| {
                let mut line = format!("{} ({:.2}, {:?})", name(&i), i.score, i.confidence);
                if i.confidence != ts_scan::Confidence::High {
                    let (verdict, detail) = settle_with_icons(&cat, &store, &c, &i);
                    line.push_str(&format!(" icon → {} [{detail}]", verdict.map_or_else(|| "?".into(), |v| name(&v))));
                }
                line
            },
        );
        println!("({:4},{:4}) {w}×{h} \"{text}\" → {item}", r.left, r.top);
    }
    Ok(())
}

/// Icon decision for a doubtful cell read, waiting for the downloads.
fn settle_with_icons(
    cat: &ts_core::Catalog,
    store: &ts_data::IconStore,
    found: &ts_scan::Located,
    ident: &ts_scan::Identification,
) -> (Option<ts_scan::Identification>, String) {
    use ts_data::IconLookup;
    let policy = ts_scan::IconPolicy::default();
    let candidates = ts_scan::icon_candidates(cat, ident, found.cells, &policy);
    let Some(sample) = found.cells.and_then(|c| ts_scan::IconSample::from_frame(&found.frame, found.anchor, c)) else {
        return (None, "no icon sample".into());
    };
    let mut scores = Vec::new();
    for _ in 0..=candidates.len() {
        let mut pending = false;
        scores = candidates
            .iter()
            .map(|&i| match cat.item(i).map(|it| store.get(&it.id)) {
                Some(IconLookup::Ready(img)) => (i, sample.similarity(&img)),
                Some(IconLookup::Pending) => {
                    pending = true;
                    (i, None)
                }
                _ => (i, None),
            })
            .collect();
        if !pending {
            break;
        }
        let _ = store.events().recv_timeout(Duration::from_secs(15));
    }
    let mut shown: Vec<_> = scores
        .iter()
        .map(|&(i, s)| {
            let it = cat.item(i);
            let why = match (s, it.map(|it| store.get(&it.id))) {
                (Some(_), _) => String::new(),
                (None, Some(IconLookup::Ready(_))) => format!(" [{}×{} shape]", it.map_or(0, |i| i.width), it.map_or(0, |i| i.height)),
                (None, Some(IconLookup::Missing)) => format!(" [no icon {}]", it.map(|i| i.id.as_str()).unwrap_or_default()),
                (None, _) => " [pending]".into(),
            };
            (s.unwrap_or(f32::NAN), format!("{}{why}", it.map(|it| it.short_name.clone()).unwrap_or_default()))
        })
        .collect();
    shown.sort_by(|a, b| b.0.total_cmp(&a.0));
    let detail = shown.iter().take(4).map(|(s, n)| format!("{n} {s:.2}")).collect::<Vec<_>>().join(", ");
    (ts_scan::resolve_with_icons(ident, &scores, &policy), detail)
}

/// A still image stands in for the screen.
struct Still<'a>(&'a ts_capture::Frame);

impl ts_capture::ScreenCapturer for Still<'_> {
    fn name(&self) -> &'static str {
        "image"
    }
    fn capture(&mut self, region: ts_platform::Rect) -> Result<ts_capture::Frame, ts_capture::CaptureError> {
        let r = region.intersect(&self.0.rect()).ok_or(ts_capture::CaptureError::OutsideScreen(region))?;
        self.0.crop(r).ok_or(ts_capture::CaptureError::OutsideScreen(region))
    }
}

/// What [`ts_capture::Stretch::seen`] says of each part of these captures, as
/// they are, then shown on a larger screen.
fn drawn_size(files: &[std::path::PathBuf]) -> Result<()> {
    use ts_capture::{Frame, Stretch};
    use ts_platform::{Point, Rect};
    let (mut native, mut stretched) = ([0; 3], [0; 3]);
    let mut slowest = std::time::Duration::ZERO;
    for file in files {
        let frame = Frame::load_png(file, Point::new(0, 0))?;
        let window = Rect::from_xywh(0, 0, frame.width * 3 / 2, frame.height * 3 / 2);
        let larger = Stretch::new(window, (frame.width, frame.height));
        for (x, y) in (0..frame.height as i32 / 200).flat_map(|y| (0..frame.width as i32 / 300).map(move |x| (x * 300, y * 200))) {
            let region = Rect::from_xywh(x, y, 300, 200);
            let Some(part) = frame.crop(region) else { continue };
            let started = std::time::Instant::now();
            // As a 16:9 window: the usual sizes have this shape.
            let as_window = Rect::from_xywh(0, 0, (frame.height * 16 / 9).max(x as u32 + 300), frame.height);
            let as_window = if as_window.width() * 9 == frame.height * 16 { as_window } else { frame.rect() };
            let seen = Stretch::seen(as_window, None, &part);
            slowest = slowest.max(started.elapsed());
            native[seen.map_or(0, |s| if s.is_none() { 1 } else { 2 })] += 1;
            if let Some(Some(s)) = seen {
                println!(
                    "{} {x},{y}: taken for {}x{}, error {:.2}",
                    file.display(),
                    s.bounds().width(),
                    s.bounds().height(),
                    s.error(&part)
                );
            }
            if let Some(s) = larger {
                let seen = Stretch::seen(window, None, &s.show(&frame, region));
                stretched[seen.map_or(0, |found| if found == Some(s) { 1 } else { 2 })] += 1;
            }
        }
    }
    println!("as is: {} too plain, {} right, {} wrong", native[0], native[1], native[2]);
    println!("stretched 1.5 times: {} too plain, {} right, {} wrong", stretched[0], stretched[1], stretched[2]);
    // What a read under the cursor costs more, on a 4K screen showing 1440p.
    let window = Rect::from_xywh(0, 0, 3840, 2160);
    if let Some(s) = Stretch::new(window, (2560, 1440)) {
        for (name, w, h) in [("item", 400, 400), ("tooltip", 2600, 560), ("whole window", 3840, 2160)] {
            let shown = Frame { width: w, height: h, origin: Point::new(0, 0), bgra: vec![90; (w * h * 4) as usize] };
            let started = std::time::Instant::now();
            (0..5).for_each(|_| drop(std::hint::black_box(s.restore(&shown))));
            println!("restore, {name}: {:.1} ms", started.elapsed().as_secs_f64() * 200.0);
        }
    }
    println!("slowest look: {:.1} ms", slowest.as_secs_f64() * 1000.0);
    Ok(())
}

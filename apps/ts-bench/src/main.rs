//! Banc d'essai de Rublens.
//!
//! ```text
//! ts-bench env                      environnement détecté (jeu, écrans, HDR, langue)
//! ts-bench data                     télécharge / revalide les données et affiche les temps
//! ts-bench search "Salewa"          recherche floue (comme après un OCR)
//! ts-bench price "M4A1"             prix complets de l'objet trouvé
//! ts-bench match-bench              robustesse de la recherche face au bruit OCR (synthétique)
//! ts-bench snapshot                 génère le snapshot embarqué dans l'exécutable
//! ```
//! Options communes : `--mode regular|pve`, `--lang fr` (sinon : réglages, puis détection).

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
#[command(name = "ts-bench", about = "Banc d'essai de Rublens")]
struct Cli {
    /// Mode de jeu (sinon : réglages).
    #[arg(long, global = true)]
    mode: Option<GameModeArg>,
    /// Langue du jeu, ex. `fr` (sinon : réglages, puis détection automatique).
    #[arg(long, global = true)]
    lang: Option<String>,
    /// Journaux détaillés.
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum GameModeArg {
    Regular,
    Pve,
}

#[derive(Subcommand)]
enum Cmd {
    /// Affiche l'environnement détecté.
    Env,
    /// Télécharge / revalide les données et affiche les temps.
    Data {
        /// N'utilise que les données locales (cache, snapshot).
        #[arg(long)]
        offline: bool,
    },
    /// Recherche floue dans les noms d'objets.
    Search {
        query: String,
        #[arg(long, default_value_t = 5)]
        limit: usize,
        /// Cherche uniquement dans les noms courts (texte imprimé sur les icônes).
        #[arg(long)]
        short: bool,
    },
    /// Prix de l'objet le plus proche de la requête.
    Price { query: String },
    /// Mesure la robustesse de la recherche face à un bruit d'OCR synthétique.
    MatchBench {
        #[arg(long, default_value_t = 3000)]
        samples: usize,
        /// Probabilité d'erreur par caractère.
        #[arg(long, default_value_t = 0.08)]
        noise: f64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Compare les réglages d'OCR sur les infobulles et titres d'un dossier de captures.
    Ocr {
        dir: PathBuf,
        /// Langue du moteur OCR (sinon : langue du jeu).
        #[arg(long)]
        ocr_lang: Option<String>,
    },
    /// Affiche ce que voit la collecte automatique (lecture seule).
    Probe {
        #[arg(long, default_value_t = 5)]
        secs: u64,
    },
    /// Lance les détecteurs (infobulle, inspection) sur un dossier de captures.
    Detect { dir: PathBuf },
    /// Rejoue la chaîne de l'application (scan → identification) sur un
    /// dossier de captures, avec la vraie position du curseur.
    Scan { dir: PathBuf },
    /// Lecture rapide (nom court des icônes) sur une capture d'écran entier, aux
    /// points donnés (`x,y` en pixels de l'image) ou, sans point, sur une grille
    /// de points couvrant l'image.
    Cells {
        png: PathBuf,
        points: Vec<String>,
        /// Échelle de l'UI (sinon : déduite de la taille de l'image).
        #[arg(long)]
        scale: Option<f32>,
        /// Enregistre les images envoyées à l'OCR dans ce dossier.
        #[arg(long)]
        dump: Option<PathBuf>,
    },
    /// Génère les fichiers du snapshot embarqué.
    Snapshot {
        #[arg(long, default_value = "crates/ts-data/snapshot")]
        out: PathBuf,
        /// Langues à embarquer (`all` ou liste : `en,fr,ru`). Par défaut l'anglais
        /// seul : les autres langues se téléchargent au premier lancement
        /// (~250 Ko), avec repli sur l'anglais en attendant.
        #[arg(long, default_value = "en")]
        langs: String,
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

    let paths = AppPaths::resolve().context("dossiers de l'application")?;
    paths.ensure_dirs()?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();
    let mode = match cli.mode {
        Some(GameModeArg::Regular) => GameMode::Regular,
        Some(GameModeArg::Pve) => GameMode::Pve,
        None => settings.general.game_mode,
    };
    let locale = match &cli.lang {
        Some(l) => l.parse::<Locale>()?,
        None => settings.general.game_language.resolve(ts_platform::system::detect_game_locale()),
    };
    let ctx = Ctx { settings, paths, mode, locale };

    match cli.cmd {
        Cmd::Env => env(&ctx),
        Cmd::Data { offline } => data(&ctx, offline),
        Cmd::Search { query, limit, short } => search(&ctx, &query, limit, short),
        Cmd::Price { query } => price(&ctx, &query),
        Cmd::MatchBench { samples, noise, seed } => match_bench(&ctx, samples, noise, seed),
        Cmd::Snapshot { out, langs } => snapshot(&ctx, &out, &langs),
        Cmd::Detect { dir } => detect(&dir),
        Cmd::Scan { dir } => scan_replay(&ctx, &dir),
        Cmd::Cells { png, points, scale, dump } => cells(&ctx, &png, &points, scale, dump.as_deref()),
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

/// Catalogue local si disponible, sinon téléchargé.
fn catalog(ctx: &Ctx) -> Result<Catalog> {
    let mut loader = Loader::new(source(ctx), DiskCache::new(&ctx.paths.cache_dir));
    let t = Instant::now();
    match loader.load_local(ctx.mode, ctx.locale) {
        Some(c) if c.locale() == ctx.locale => {
            eprintln!("catalogue local ({:?}) chargé en {} ms", c.origin(), t.elapsed().as_millis());
            return Ok(c);
        }
        Some(c) => eprintln!("noms « {} » absents en local (repli « {} »), téléchargement…", ctx.locale, c.locale()),
        None => eprintln!("aucune donnée locale, téléchargement…"),
    }
    Ok(loader.refresh(ctx.mode, ctx.locale)?.0)
}

fn env(ctx: &Ctx) -> Result<()> {
    println!("== Réglages");
    println!("  fichier           : {}", ctx.paths.config_file.display());
    println!("  cache             : {}", ctx.paths.cache_dir.display());
    println!("  mode portable     : {}", ctx.paths.portable);
    println!("  mode de jeu       : {}", ctx.mode);
    println!("  langue (réglage)  : {:?}", ctx.settings.general.game_language);
    println!("  langue effective  : {} ({})", ctx.locale, ctx.locale.native_name());

    println!("\n== Jeu (fichiers de réglages)");
    let gs = ts_platform::game_settings::read();
    match ts_platform::game_settings::settings_dir() {
        Some(d) => println!("  dossier           : {}", d.display()),
        None => println!("  dossier           : introuvable"),
    }
    println!("  langue du jeu     : {:?} → {:?}", gs.language_code, gs.language);
    println!("  mode d'affichage  : {:?}", gs.fullscreen_mode);
    if gs.fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        println!("  ⚠ plein écran exclusif : l'overlay ne pourra pas s'afficher, passez en « Fenêtré sans bordure »");
    }
    println!("  résolution        : {:?}", gs.resolution);
    println!("  langue système    : {:?}", ts_platform::system::user_locale_tag());

    println!("\n== Fenêtre du jeu");
    match ts_platform::game::find_game_window() {
        Some(w) => {
            println!("  zone cliente      : {:?} ({}x{})", w.client_rect, w.client_rect.width(), w.client_rect.height());
            println!("  au premier plan   : {}", w.foreground);
            println!("  réduite           : {}", w.minimized);
            println!("  échelle de l'UI   : {:.3}", w.ui_scale());
            if let Some(m) = &w.monitor {
                println!("  écran             : {} {:?} ({:.0} %, HDR {:?})", m.device_name, m.rect, m.scale * 100.0, m.advanced_color);
            }
        }
        None => println!("  jeu non lancé"),
    }

    println!("\n== Écrans");
    for (name, hdr) in ts_platform::display::advanced_color_by_device() {
        println!("  {name} : couleurs avancées (HDR) = {hdr}");
    }
    if let Some(p) = ts_platform::system::cursor_pos()
        && let Some(m) = ts_platform::display::monitor_at(p)
    {
        println!("  sous le curseur   : {} {:?} DPI {} ({:.0} %)", m.device_name, m.rect, m.dpi, m.scale * 100.0);
    }
    println!("  bureau virtuel    : {:?}", ts_platform::display::virtual_screen());

    let (n, bytes) = ts_data::snapshot::summary();
    println!("\n== Snapshot embarqué : {n} fichiers, {:.1} Mo", bytes as f64 / 1e6);
    Ok(())
}

fn data(ctx: &Ctx, offline: bool) -> Result<()> {
    let mut loader = Loader::new(source(ctx), DiskCache::new(&ctx.paths.cache_dir));
    let t = Instant::now();
    let local = loader.load_local(ctx.mode, ctx.locale);
    println!(
        "local    : {} en {} ms",
        local.as_ref().map_or("aucune donnée".to_string(), |c| format!("{} objets ({:?})", c.items().len(), c.origin())),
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
        "catalogue: {} objets, {} marchands, {} entrées de recherche ({:?})",
        cat.items().len(),
        cat.traders().len(),
        cat.name_index().len(),
        cat.origin()
    );
    if let Some(u) = cat.prices_updated_at() {
        println!("prix les plus récents : il y a {}", fmt::ago(u));
    }
    Ok(())
}

fn search(ctx: &Ctx, query: &str, limit: usize, short: bool) -> Result<()> {
    let cat = catalog(ctx)?;
    let opts = SearchOptions { limit, fields: if short { FieldFilter::ShortNameOnly } else { FieldFilter::Any }, ..Default::default() };
    // Chauffe (allocations), puis mesure.
    let _ = cat.search(query, &opts);
    let t = Instant::now();
    let res = cat.search(query, &opts);
    let us = t.elapsed().as_micros();
    for m in &res {
        let it = cat.item(m.item_index).unwrap();
        println!("{:.3}  {:<9} {}  [{}]", m.score, format!("{:?}", m.field), it.display_name(), it.short_name);
    }
    println!("({} résultats en {us} µs)", res.len());
    Ok(())
}

fn price(ctx: &Ctx, query: &str) -> Result<()> {
    let cat = catalog(ctx)?;
    let Some(m) = cat.search(query, &SearchOptions::default()).into_iter().next() else {
        bail!("aucun objet ne correspond à « {query} »");
    };
    let item = cat.item(m.item_index).unwrap();
    let s = summarize(item, &cat, &ctx.settings.sell_rules());
    print_summary(&cat, item, &s, m.score);
    Ok(())
}

fn print_summary(cat: &Catalog, item: &ts_core::Item, s: &PriceSummary, score: f32) {
    println!("{}  [{}]   (confiance {:.0} %, {} ; {} case(s))", item.display_name(), item.short_name, score * 100.0, cat.mode(), s.slots);
    match &s.flea {
        Some(f) => {
            println!("  Flea récent      : {}", fmt::rub(f.last_low.unwrap_or(f.reference)));
            if let Some(a) = f.avg24h {
                println!("  Moyenne 24 h     : {}", fmt::rub(a));
            }
            if let Some(c) = f.change_48h_percent {
                println!("  Tendance 48 h    : {c:+.1} %");
            }
            if let Some(fee) = f.fee {
                println!("  Frais de vente   : {}  → net {}  ({} / case)", fmt::rub(fee), fmt::rub(f.net), fmt::rub(f.net_per_slot));
            }
            if let Some(u) = f.updated {
                println!("  Relevé           : il y a {}", fmt::ago(u));
            }
        }
        None if s.flea_banned => println!("  Flea             : interdit à la vente"),
        None => println!("  Flea             : pas de prix"),
    }
    match &s.best_trader {
        Some(t) => {
            let native = if t.currency != "RUB" { format!(" ({} {})", t.price, t.currency) } else { String::new() };
            println!(
                "  Meilleur marchand: {} → {}{native}  ({} / case)",
                t.trader_name,
                fmt::rub(t.price_rub),
                fmt::rub(t.price_rub_per_slot)
            );
        }
        None => println!("  Marchands        : aucun rachat"),
    }
    let verdict = match s.best {
        BestSale::Flea => "vendre au flea",
        BestSale::Trader => "vendre au marchand",
        BestSale::None => "invendable",
    };
    let gap = match (s.advice.flea_gain, s.advice.flea_gain_percent) {
        (Some(g), Some(p)) => format!(" (flea {g:+} ₽ net, {p:+.1} % ; raison : {:?})", s.advice.reason),
        _ => format!(" (raison : {:?})", s.advice.reason),
    };
    println!("  ⇒ {verdict}{gap}");
}

fn match_bench(ctx: &Ctx, samples: usize, noise_p: f64, seed: u64) -> Result<()> {
    let cat = catalog(ctx)?;
    let named: Vec<usize> = (0..cat.items().len()).filter(|&i| !cat.items()[i].name.is_empty()).collect();
    if named.is_empty() {
        bail!("catalogue sans noms");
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
        // Des objets distincts peuvent porter le même nom (présets…) : on
        // compare les noms, pas les identifiants.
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
    println!("{} ({}) : {samples} requêtes, bruit {:.0} % par caractère", cat.locale(), cat.mode(), noise_p * 100.0);
    println!("  précision top-1 : {:.2} %", ok as f64 * 100.0 / samples as f64);
    println!("  précision top-3 : {:.2} %", ok_top3 as f64 * 100.0 / samples as f64);
    println!("  latence         : médiane {} µs, p95 {} µs, p99 {} µs, max {} µs", pct(0.5), pct(0.95), pct(0.99), times[times.len() - 1]);
    if !failures.is_empty() {
        println!("  exemples d'échecs :");
        for (noisy, truth, got) in failures {
            println!("    « {noisy} » → {:?} (attendu « {truth} »)", got.unwrap_or_default());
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
    // On repart de zéro pour ne pas embarquer des fichiers obsolètes.
    for e in std::fs::read_dir(out)? {
        let p = e?.path();
        if p.to_string_lossy().ends_with(".json.gz") {
            std::fs::remove_file(p)?;
        }
    }
    let src = source(ctx);
    let mut total = 0usize;
    for mode in GameMode::ALL {
        let mut keys = vec![ResourceKey::Items(mode), ResourceKey::Traders(mode)];
        for &l in &locales {
            keys.push(ResourceKey::ItemNames(mode, l));
            keys.push(ResourceKey::TraderNames(mode, l));
        }
        for key in keys {
            let t = Instant::now();
            let bytes = ts_data::loader::fetch_entry(&*src, key).with_context(|| key.url_path())?;
            std::fs::write(out.join(key.file_name()), &bytes)?;
            total += bytes.len();
            println!("{:<24} {:>8.1} Ko  {:>5} ms", key.url_path(), bytes.len() as f64 / 1024.0, t.elapsed().as_millis());
        }
    }
    println!("snapshot : {:.2} Mo dans {}", total as f64 / 1e6, out.display());
    println!("recompilez pour l'embarquer (cargo build --release).");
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
            format!("{}x{} en ({:+},{:+})", b.rect.width(), b.rect.height(), b.rect.left - cur.x, b.rect.top - cur.y)
        });
        println!(
            "{:<34} {:>9}  infobulle {:<26} inspection {}  ({:.2} ms / {:.2} ms)",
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
                "      barre ({},{})-({},{}) {}x{}  {}",
                b.left,
                b.top,
                b.right,
                b.bottom,
                b.width(),
                b.height(),
                if w.close_button.is_some() { "bouton" } else { "loupe" }
            );
        }
    }
    println!("{n} images : {tips} infobulles, {wins} fenêtres d'inspection");
    Ok(())
}

fn probe(secs: u64) -> Result<()> {
    let game = ts_platform::game::find_game_window();
    println!("fenêtre du jeu : {:?}", game.as_ref().map(|g| (g.hwnd, g.client_rect)));
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        let cur = ts_platform::system::cursor_pos();
        println!(
            "curseur {:?}  état {:?}  bouton {:5}  jeu au premier plan {}",
            cur.map(|p| (p.x, p.y)),
            ts_platform::system::cursor_state(),
            ts_platform::system::mouse_button_down(),
            game.as_ref().is_some_and(|g| ts_platform::game::is_foreground(g.hwnd)),
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Zones de texte détectées dans un dossier de captures : (image, type, zone).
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
            out.push((name.clone(), "infobulle", frame.clone(), t.text));
        }
        for w in ts_vision::find_inspect_windows(&frame, scale, &theme) {
            out.push((name.clone(), "inspection", frame.clone(), w.title_text));
        }
    }
    Ok(out)
}

fn ocr_bench(ctx: &Ctx, dir: &std::path::Path, ocr_lang: Option<&str>) -> Result<()> {
    use ts_ocr::{Prepare, TextRecognizer, WinOcr};
    println!("OCR Windows disponible pour : {:?}", WinOcr::available_languages());
    let tag = ocr_lang.map(str::to_owned).unwrap_or_else(|| match ctx.locale {
        Locale::En => "en-US".into(),
        l => l.code().into(),
    });
    let mut engine = match WinOcr::new(&tag) {
        Ok(e) => e,
        Err(e) => {
            println!("{e} ; repli sur les langues du profil Windows");
            WinOcr::from_user_profile()?
        }
    };
    println!("moteur : {}", engine.name());
    let cat = catalog(ctx)?;
    let regions = text_regions(dir)?;
    println!("{} zones de texte détectées\n", regions.len());

    let variants = [
        Prepare { upscale: 1, invert: false, padding: 6, min_channel: false },
        Prepare { upscale: 1, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 2, invert: false, padding: 6, min_channel: false },
        Prepare { upscale: 2, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 3, invert: true, padding: 6, min_channel: false },
        Prepare { upscale: 3, invert: true, padding: 8, min_channel: true },
    ];
    // Par variante : (temps en µs, nom trouvé, score)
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
            println!("   {:<7} {:>6.1} ms  « {} » → {} ({:.2})", v.label(), ocr_us as f64 / 1000.0, text, found, score);
            results[vi].push((ocr_us, found, score, text));
        }
    }
    // Vérité terrain approchée : le nom le plus souvent trouvé pour chaque zone.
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
    println!("\n{:<8} {:>9} {:>9} {:>14} {:>16}", "réglage", "méd. ms", "max ms", "bon objet", "texte exact");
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

/// Rejoue `ts_scan` sur des captures : chaque image fait office d'écran.
fn scan_replay(ctx: &Ctx, dir: &std::path::Path) -> Result<()> {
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

    let cat = catalog(ctx)?;
    let ocr = ts_scan::open_ocr(ctx.locale)?;
    println!("moteur : {}{}", ocr.engine.language(), ocr.warning.map(|w| format!(" ⚠ {w}")).unwrap_or_default());
    let mut scanner = Scanner::new(ocr.engine, ScannerConfig::default());
    let policy = MatchPolicy::default();
    let mut metas: Vec<_> =
        std::fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    metas.sort();
    let (mut found, mut sure, mut total_ms) = (0, 0, Vec::new());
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
        let line = match scanner.scan(&mut screen, &sctx, ScanKind::Hover, &mut t) {
            Ok(r) => {
                found += 1;
                match ts_scan::identify(&cat, &r.text, r.clipped, &policy) {
                    Some(id) => {
                        if id.confidence == ts_scan::Confidence::High {
                            sure += 1;
                        }
                        let item = cat.item(id.item_index).map(|i| i.display_name()).unwrap_or_default();
                        format!(
                            "{:?} « {} » → {item} ({:.0} %{})",
                            r.target,
                            r.text,
                            id.score * 100.0,
                            id.doubt.map(|d| format!(", {d:?}")).unwrap_or_default()
                        )
                    }
                    None => format!("{:?} « {} » → inconnu", r.target, r.text),
                }
            }
            Err(e) => format!("— {e}"),
        };
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        total_ms.push(ms);
        println!(
            "{name:<28} {ms:>6.1} ms (détection {:.1}, OCR {:.1})  {line}",
            t.detect.as_secs_f64() * 1000.0,
            t.ocr.as_secs_f64() * 1000.0
        );
    }
    total_ms.sort_by(f64::total_cmp);
    let median = total_ms.get(total_ms.len() / 2).copied().unwrap_or(0.0);
    println!("\n{} captures : {found} lectures, dont {sure} sûres ; médiane {median:.1} ms (hors capture d'écran)", metas.len());
    Ok(())
}

/// Lecture rapide (objet de grille → nom court → objet) sur une capture.
fn cells(ctx: &Ctx, png: &std::path::Path, points: &[String], scale: Option<f32>, dump: Option<&std::path::Path>) -> Result<()> {
    use ts_platform::Point;
    use ts_scan::{Confidence, MatchPolicy, ScanContext, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};

    let cat = catalog(ctx)?;
    let ocr = ts_scan::open_ocr(ctx.locale)?;
    let mut scanner = Scanner::new(ocr.engine, ScannerConfig::default());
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
    let mut seen = std::collections::HashSet::new();
    let (mut items, mut sure, mut times) = (0, 0, Vec::new());
    for p in pts {
        let mut t = ScanTimings::default();
        let started = Instant::now();
        let sctx = ctx_for(p);
        let mut still = Still(&frame);
        let Ok(Some(found)) = scanner.locate(&mut still, &sctx, &[Target::Cell], &mut t) else { continue };
        // Sur une grille de points, chaque objet n'est lu qu'une fois.
        if points.is_empty() && !seen.insert(found.anchor) {
            continue;
        }
        items += 1;
        if let (Some(d), Some(r)) = (dump, found.text_rect)
            && let Some(img) = ts_ocr::prepare(&found.frame, r, scanner.config().cell_prepare)
        {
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
                    format!("« {} » → {item} {:.0} %{}", r.text, id.score * 100.0, id.doubt.map(|d| format!(" {d:?}")).unwrap_or_default())
                }
                None => format!("« {} » → inconnu", r.text),
            },
            Err(e) => format!("— {e}"),
        };
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        times.push(ms);
        let c = found.cells.unwrap_or_default();
        println!("({:>4},{:>4}) {}×{} {:>5.1} ms  {line}", p.x, p.y, c.0, c.1, ms);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "\n{items} objets, {sure} identifiés avec certitude ; médiane {:.1} ms (hors capture d'écran)",
        times.get(times.len() / 2).copied().unwrap_or(0.0)
    );
    let _ = ScanKind::Quick;
    Ok(())
}

/// Une image fixe fait office d'écran.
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

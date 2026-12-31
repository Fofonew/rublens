//! Image and markers of a map, read on their own thread.

use anyhow::{Context, Result, anyhow};
use eframe::egui::{Color32, ColorImage};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;
use ts_core::{GameMode, Locale, Progress};
use ts_data::resource::{NamesPayload, ResourceKey};
use ts_data::{DiskCache, FileCache};
use ts_map::meta::{MapMeta, TILE_SIZE};
use ts_map::{MapData, Marker, Mesh, Projection, extracts, markers, meta};

/// The maps change with the game patches: asked for again once a day.
const FRESH: Duration = Duration::from_secs(24 * 3600);
const EXTRACTS: &str = "extracts.json";
const EXTRACT_RULES: &str = "extract-rules.json";
/// Zoom level of the tiles: 8 × 8 of them, 16 MB on the graphics card.
const TILE_ZOOM: u32 = 3;
/// Enough for the small pictures.
const SMALL_ZOOM: u32 = 1;
/// Portraits and items hardly ever change.
const PICTURES_FRESH: Duration = Duration::from_secs(30 * 24 * 3600);

/// Where the data comes from.
#[derive(Clone, PartialEq)]
pub struct Source {
    pub base_url: String,
    /// Conditions of the extracts, kept up to date in the repository.
    pub extracts_url: String,
    /// The same as the game defines them.
    pub extract_rules_url: String,
    /// Quests of TarkovTracker.org.
    pub quests_url: String,
    /// Portraits of the traders, pictures of the items.
    pub icons_url: String,
    pub cache_dir: PathBuf,
    pub timeout: Duration,
    pub mode: GameMode,
    /// Language of the interface.
    pub locale: Locale,
    /// `None`: the quests of the player are not known. Without the objectives,
    /// which change nothing to what is loaded.
    pub progress: Option<Progress>,
}

/// Image made of tiles, for the maps without a drawing.
pub struct TileImage {
    pub image: ColorImage,
    /// Left, top, right, bottom, in map units.
    pub area: [f32; 4],
}

pub enum Picture {
    Drawing(Mesh),
    Tiles(TileImage),
}

pub struct Loaded {
    pub key: String,
    pub name: String,
    pub meta: &'static MapMeta,
    pub projection: Projection,
    /// Size of the map, in map units.
    pub area: [f32; 4],
    pub picture: Result<Picture, String>,
    pub markers: Vec<Marker>,
    /// Name of every map, by key.
    pub all_names: HashMap<String, String>,
    pub quests: Vec<markers::Quest>,
    /// Quests of every map that are not over, by key. Their places are not
    /// those of the markers above.
    pub by_map: BTreeMap<String, Vec<markers::Quest>>,
    /// The data could not be read: the image is alone.
    pub no_data: bool,
    /// Are the exits of the season all described?
    pub season_complete: bool,
}

impl Source {
    fn files(&self) -> FileCache {
        FileCache::new(self.cache_dir.join("maps"), self.timeout, &ts_data::default_user_agent(), FRESH)
    }

    pub fn load(&self, key: &str) -> Result<Loaded> {
        let meta = meta::by_key(key).ok_or_else(|| anyhow!("no map for {key}"))?;
        let files = self.files();
        let picture = match &meta.svg {
            Some(url) => drawing(&files, url).map(Picture::Drawing),
            None => tiles(&files, meta, meta.tiles.as_deref().unwrap_or_default(), TILE_ZOOM).map(Picture::Tiles),
        };
        let size = match &picture {
            Ok(Picture::Drawing(m)) => m.size,
            _ => [1000.0, 1000.0],
        };
        let projection = meta.projection(size);
        let area = if meta.svg.is_some() { [0.0, 0.0, size[0], size[1]] } else { ground(meta, &projection) };
        let downloaded = files.get(&self.extracts_url, EXTRACTS).map_err(anyhow::Error::from);
        let downloaded = downloaded.and_then(|json| Ok(readable(&files, EXTRACTS, extracts::read(&json))?));
        if let Err(e) = &downloaded {
            tracing::info!("built-in conditions of the extracts used: {e:#}");
        }
        let table = extracts::newest(downloaded.as_ref().ok());
        let definitions = files.get(&self.extract_rules_url, EXTRACT_RULES).map_err(anyhow::Error::from);
        let definitions = definitions.and_then(|json| Ok(readable(&files, EXTRACT_RULES, extracts::read_definitions(&json))?));
        if let Err(e) = &definitions {
            tracing::info!("extracts without the definitions of the game: {e:#}");
        }
        let definitions = definitions.ok();
        let mut by_map = BTreeMap::new();
        let data = self.data(&files, key, table, definitions.as_ref(), &mut by_map);
        if let Err(e) = &data {
            tracing::warn!("markers of {key}: {e:#}");
        }
        let no_data = data.is_err();
        let MapData { name, markers, all_names, quests, .. } = data.unwrap_or_default();
        Ok(Loaded {
            key: key.to_owned(),
            name: if name.is_empty() { key.replace('-', " ") } else { name },
            meta,
            projection,
            area,
            picture: picture.map_err(|e| {
                tracing::warn!("image of {key}: {e:#}");
                format!("{e:#}")
            }),
            markers,
            all_names,
            quests,
            by_map,
            no_data,
            season_complete: table.season_complete,
        })
    }

    /// Picture called `name` on the site.
    pub fn picture(&self, name: &str) -> Result<ColorImage> {
        let files = FileCache::new(self.cache_dir.join("pictures"), self.timeout, &ts_data::default_user_agent(), PICTURES_FRESH);
        let read = |extension: &str| -> Result<ColorImage> {
            let file = format!("{name}.{extension}");
            let bytes = files.get(&format!("{}/{file}", self.icons_url), &file)?;
            let image = readable(&files, &file, ts_platform::image::decode(&bytes).map_err(|e| anyhow!(e)))?;
            Ok(ColorImage::from_rgb([image.width as usize, image.height as usize], &image.pixels))
        };
        read("webp").or_else(|_| read("jpg"))
    }

    /// Small picture of a map, made once in a while.
    pub fn small(&self, meta: &MapMeta) -> Result<ColorImage> {
        let file = self.cache_dir.join("maps").join(format!("small_{}.png", meta.key));
        let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a < PICTURES_FRESH)
            && let Ok(image) = std::fs::read(&file).and_then(|b| ts_capture::Frame::from_png(&b))
        {
            let size = [image.width as usize, image.height as usize];
            return Ok(ColorImage::from_rgba_unmultiplied(size, &image.to_rgba()));
        }
        let files = self.files();
        let image = match &meta.svg {
            Some(url) => {
                let floors: Vec<&str> = meta.floors.iter().filter_map(|f| f.svg.as_deref()).collect();
                super::overview::small(&drawing(&files, url)?, &floors)
            }
            None => {
                let tiles = tiles(&files, meta, meta.tiles.as_deref().unwrap_or_default(), SMALL_ZOOM)?;
                let [l, t, r, b] = tiles.area;
                let scale = [tiles.image.resolution()[0] as f32 / (r - l), tiles.image.resolution()[1] as f32 / (b - t)];
                let [gl, gt, gr, gb] = ground(meta, &meta.projection([TILE_SIZE; 2]));
                let area = [(gl - l) * scale[0], (gt - t) * scale[1], (gr - l) * scale[0], (gb - t) * scale[1]];
                super::overview::smaller(&tiles.image, area)
            }
        };
        let bgra = image.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect::<Vec<u8>>();
        let bgra = bgra.as_chunks::<4>().0.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]).collect();
        let [width, height] = image.resolution().map(|v| v as u32);
        let frame = ts_capture::Frame { width, height, origin: ts_platform::Point::new(0, 0), bgra };
        if let Err(e) = frame.save_png(&file) {
            tracing::debug!("small picture of {} not kept: {e}", meta.key);
        }
        Ok(image)
    }

    /// Image of another floor, for the tiled maps.
    pub fn floor(&self, meta: &'static MapMeta, floor: usize) -> Result<TileImage> {
        let url = meta.floors.get(floor).and_then(|f| f.tiles.as_deref()).context("no image")?;
        tiles(&self.files(), meta, url, TILE_ZOOM)
    }

    fn data(
        &self,
        files: &FileCache,
        key: &str,
        table: &extracts::Table,
        definitions: Option<&extracts::Definitions>,
        by_map: &mut BTreeMap<String, Vec<markers::Quest>>,
    ) -> Result<MapData> {
        let mode = self.mode.api_path();
        let file = |name: &str| format!("{mode}_{name}.json");
        let get = |name: &str| files.get(&format!("{}/{mode}/{name}", self.base_url), &file(name));
        let names_in = |name: &str, locales: &[Locale]| -> markers::Names {
            locales
                .iter()
                .find_map(|l| {
                    let name = format!("{name}_{}", l.code());
                    readable(files, &file(&name), markers::read_names(&get(&name).ok()?)).ok()
                })
                .unwrap_or_default()
        };
        // Without a translation, the English names.
        let names = |name: &str| names_in(name, &[self.locale, Locale::En]);
        // The application keeps the item names in the language of the game: the
        // interface may be in another one.
        let items = [self.mode, GameMode::Regular]
            .iter()
            .find_map(|m| DiskCache::new(&self.cache_dir).read::<NamesPayload>(&ResourceKey::ItemNames(*m, self.locale)))
            .map_or_else(|| NamesPayload { names: names("items") }, |e| e.payload);
        let exits = extracts::Reader { table, definitions, mode, language: self.locale.code() };
        let maps = get("maps")?;
        let read = markers::read_map(&maps, key, &names("maps"), &exits, &|id| items.get(id, "Name").map(str::to_owned));
        let mut map = readable(files, &file("maps"), read)?.with_context(|| format!("{key} is not in the data"))?;
        drop(maps);
        // Those of the tracker; without them, those of tarkov.dev.
        let (tasks, own_names, own_english) = match self.tracker_quests() {
            Ok((tasks, names, english)) => (Ok(tasks), names, english),
            Err(e) => {
                tracing::info!("quests without the tracker: {e:#}");
                let read = |json: Vec<u8>| Ok(readable(files, &file("tasks"), markers::read_tasks(&json))?);
                (get("tasks").map_err(anyhow::Error::from).and_then(read), markers::Names::new(), markers::Names::new())
            }
        };
        match tasks {
            Ok(tasks) => {
                let mut shown = names("tasks");
                shown.extend(own_names);
                let mut english = names_in("tasks", &[Locale::En]);
                english.extend(own_english);
                // English only where nothing is translated.
                for (key, text) in &english {
                    if !shown.contains_key(key) {
                        shown.insert(key.clone(), text.clone());
                    }
                }
                let texts = markers::QuestNames {
                    shown: &shown,
                    english: &english,
                    traders: &names("traders"),
                    item: &|id| items.get(id, "Name").map(str::to_owned),
                };
                let (quests, places) = markers::read_quests(&tasks, &map.id, &texts, self.progress.as_ref(), map.markers.len());
                map.markers.extend(places);
                map.quests = quests;
                for m in meta::all() {
                    let Some(id) = map.all_ids.get(&m.key) else { continue };
                    let (mut quests, _) = markers::read_quests(&tasks, id, &texts, self.progress.as_ref(), 0);
                    quests.retain(|q| !q.is_over());
                    by_map.insert(m.key.clone(), quests);
                }
            }
            Err(e) => tracing::warn!("quests: {e:#}"),
        }
        Ok(map)
    }
}

impl Source {
    /// Quests of TarkovTracker.org, with their texts in the language of the
    /// interface and in English. It has its own cache: its silence must not
    /// stop the downloads from tarkov.dev. A file that cannot be read is kept
    /// for the day, so as not to ask for it at each map.
    fn tracker_quests(&self) -> Result<(markers::Tasks, markers::Names, markers::Names)> {
        let (files, mode) = (self.files(), self.mode.api_path());
        let get = |path: &str, name: &str| -> Result<Vec<u8>> { Ok(files.get(&format!("{}/{path}", self.quests_url), name)?) };
        let quests = get(&format!("tasks-core?gameMode={mode}"), &format!("tracker_{mode}_core.json"))?;
        let objectives = get(&format!("tasks-objectives?gameMode={mode}"), &format!("tracker_{mode}_objectives.json"))?;
        let tasks = markers::read_tracker_tasks(&quests, &objectives, mode)?;
        let names = |l: Locale| -> Result<markers::Names> {
            let json = get(&format!("strings?lang={}", l.code()), &format!("tracker_texts_{}.json", l.code()))?;
            Ok(markers::read_tracker_names(&json, mode)?)
        };
        let shown = if self.locale == Locale::En { Ok(markers::Names::new()) } else { names(self.locale) };
        // One of the two is enough.
        Ok(match (shown, names(Locale::En)) {
            (Ok(shown), Ok(english)) => (tasks, shown, english),
            (Ok(shown), Err(_)) if !shown.is_empty() => (tasks, shown, markers::Names::new()),
            (Err(_), Ok(english)) => (tasks, markers::Names::new(), english),
            (_, Err(e)) => return Err(e),
        })
    }
}

fn drawing(files: &FileCache, url: &str) -> Result<Mesh> {
    let name = url.rsplit('/').next().unwrap_or("map.svg");
    let bytes = files.get(url, name)?;
    let read = || -> Result<Mesh> { Ok(Mesh::from_svg(std::str::from_utf8(&bytes)?)?) };
    readable(files, name, read())
}

/// Passes on what came of reading a file; an unreadable one is not kept.
fn readable<T, E>(files: &FileCache, name: &str, read: Result<T, E>) -> Result<T, E> {
    if read.is_err() {
        files.forget(name);
    }
    read
}

/// Map of each key, from the file of the raid map.
pub fn key_maps(base_url: &str, cache_dir: PathBuf, timeout: Duration, mode: GameMode, locale: Locale) -> Result<ts_map::KeyMaps> {
    let files = FileCache::new(cache_dir.join("maps"), timeout, &ts_data::default_user_agent(), FRESH);
    let mode = mode.api_path();
    let get = |name: &str| files.get(&format!("{base_url}/{mode}/{name}"), &format!("{mode}_{name}.json"));
    let names = [locale, Locale::En].into_iter().find_map(|l| {
        let name = format!("maps_{}", l.code());
        readable(&files, &format!("{mode}_{name}.json"), markers::read_names(&get(&name).ok()?)).ok()
    });
    let maps = get("maps")?;
    Ok(readable(&files, &format!("{mode}_maps.json"), ts_map::KeyMaps::read(&maps, &names.unwrap_or_default()))?)
}

/// Ground covered by a tiled map.
fn ground(meta: &MapMeta, projection: &Projection) -> [f32; 4] {
    let [a, b] = meta.bounds.map(|c| projection.to_map(ts_map::Vec3::new(c[0], 0.0, c[1])));
    [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

/// Puts the tiles that cover the map side by side.
fn tiles(files: &FileCache, meta: &MapMeta, url: &str, zoom: u32) -> Result<TileImage> {
    let count = 1u32 << zoom;
    let units = meta.tile_size / count as f32;
    let area = ground(meta, &meta.projection([TILE_SIZE; 2]));
    let index = |v: f32, up: bool| {
        let t = v / units;
        (if up { t.ceil() } else { t.floor() }).clamp(0.0, count as f32) as u32
    };
    let (x0, y0, x1, y1) = (index(area[0], false), index(area[1], false), index(area[2], true), index(area[3], true));
    let side = TILE_SIZE as usize;
    let (w, h) = ((x1.saturating_sub(x0)) as usize * side, (y1.saturating_sub(y0)) as usize * side);
    let mut pixels = vec![Color32::TRANSPARENT; w * h];
    let folder = url.trim_start_matches("https://").replace(['/', '{', '}', '.'], "_");
    let mut found = 0;
    let mut last = None;
    for y in y0..y1 {
        for x in x0..x1 {
            let address = url.replace("{z}", &zoom.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
            // Empty tiles are missing on the server.
            let name = format!("{folder}_{zoom}_{x}_{y}.png");
            let tile = files.get(&address, &name).map_err(anyhow::Error::from);
            let tile = match tile.and_then(|bytes| Ok(readable(files, &name, ts_capture::Frame::from_png(&bytes))?)) {
                Ok(tile) => tile,
                Err(e) => {
                    last = Some(e);
                    continue;
                }
            };
            found += 1;
            let (left, top) = ((x - x0) as usize * side, (y - y0) as usize * side);
            for (row, line) in tile.bgra.chunks_exact(tile.width as usize * 4).take(side).enumerate() {
                for (col, p) in line.as_chunks::<4>().0.iter().take(side).enumerate() {
                    pixels[(top + row) * w + left + col] = Color32::from_rgba_unmultiplied(p[2], p[1], p[0], p[3]);
                }
            }
        }
    }
    if found == 0 {
        return Err(last.unwrap_or_else(|| anyhow!("no tile")));
    }
    let edge = |i: u32| i as f32 * units;
    let image = ColorImage::new([w, h], pixels);
    Ok(TileImage { image, area: [edge(x0), edge(y0), edge(x1), edge(y1)] })
}

/// Loads on a thread, then calls `done`.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name("map-load".into()).spawn(move || done(work())) {
        tracing::warn!("map not loaded: {e}");
    }
}

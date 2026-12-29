//! Prices on every item on screen (stash, containers, backpack).
//!
//! Reading a whole screen takes a few hundred milliseconds the first time, so
//! it runs on its own thread, with its own OCR engine: the hover scan and the
//! shortcuts are never held up. The application asks for a read at regular
//! intervals while the prices are shown; names already read are not read again.
//!
//! A second reader remembers what the stash holds, row by row as the player
//! scrolls ([`Task::Remember`]). It only looks where the stash is.

use crossbeam_channel::{Receiver, Sender, bounded};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ts_capture::{Frame, ScreenCapturer, Stretch, Unstretch};
use ts_core::progress::SeenTraders;
use ts_core::{Catalog, Locale};
use ts_data::{IconLookup, IconStore};
use ts_ocr::TextRecognizer;
use ts_platform::{Point, Rect};
use ts_scan::{
    Confidence, IconPolicy, IconSample, Identification, Look, MatchPolicy, ScanTimings, Scanner, ScannerConfig, Slot, icon_candidates,
    identify_short, resolve_with_icons, text_signature,
};
use ts_vision::{NameRead, Names, Portrait, TextSize, find_stash, find_traders};

/// The whole screen is searched again at least this often, even when no known
/// item changed: new ones may have come into empty slots.
const FULL_READ: Duration = Duration::from_millis(1500);
/// Same for the memory of the stash: moved items change the names on screen.
const FULL_LOOK: Duration = Duration::from_secs(4);
/// Reads kept in memory.
const CACHE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// Every item on screen, for the labels.
    Labels,
    /// The rows of the stash. `bounds` is then [`ts_vision::stash_area`].
    Remember,
    /// The levels of the traders. `bounds` is then [`ts_vision::traders_area`].
    Traders,
}

/// What to read, and with what.
pub struct Job {
    pub task: Task,
    pub bounds: Rect,
    pub ui_scale: f32,
    /// The places are then in pixels of the game.
    pub stretch: Option<Stretch>,
    pub cursor: Point,
    pub catalog: Arc<Catalog>,
    pub icons: Option<Arc<IconStore>>,
    pub policy: MatchPolicy,
    pub icon_policy: IconPolicy,
}

/// Item found on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashItem {
    pub cell: Rect,
    /// Index in the catalog of the job.
    pub item: usize,
    /// Other items with the same name that the icon does not rule out (the
    /// same helmet in another color). Empty: the item is certain.
    pub twins: Vec<usize>,
}

/// Item in a cell, and its possible twins.
type Found = (usize, Vec<usize>);

/// Answer to a [`Job`].
pub enum Outcome {
    Items {
        items: Vec<StashItem>,
        catalog: Arc<Catalog>,
        /// Of the job: the places are in these pixels.
        stretch: Option<Stretch>,
    },
    /// Visible part of the stash.
    Stash(Look),
    /// Levels of the traders on screen.
    Traders(SeenTraders),
    /// Same items at the same places as last time, or no stash on screen.
    Unchanged,
    Failed(String),
}

/// Reading thread. It ends when this is dropped.
pub struct StashReader {
    jobs: Sender<Job>,
    outcomes: Receiver<Outcome>,
}

impl StashReader {
    pub fn start(locale: Locale) -> std::io::Result<StashReader> {
        let (jobs, job_queue) = bounded::<Job>(1);
        let (done, outcomes) = bounded::<Outcome>(1);
        std::thread::Builder::new().name("ts-stash".into()).spawn(move || {
            let mut engine = match ts_scan::open_ocr(locale) {
                Ok(ocr) => Engine::new(ts_capture::GdiCapturer::new(), ocr.engine),
                Err(e) => {
                    let _ = done.send(Outcome::Failed(e.to_string()));
                    return;
                }
            };
            for job in job_queue {
                if done.send(engine.run(&job)).is_err() {
                    break;
                }
            }
        })?;
        Ok(StashReader { jobs, outcomes })
    }

    /// `false` if the thread is still busy with the previous job.
    pub fn ask(&self, job: Job) -> bool {
        self.jobs.try_send(job).is_ok()
    }

    pub fn outcomes(&self) -> &Receiver<Outcome> {
        &self.outcomes
    }
}

/// Similarity of a captured icon with the reference icon of each candidate,
/// and whether some icons are still downloading.
pub fn compare_icons(store: &IconStore, catalog: &Catalog, sample: &IconSample, candidates: &[usize]) -> (Vec<(usize, Option<f32>)>, bool) {
    let mut pending = false;
    let scores = candidates
        .iter()
        .map(|&i| {
            let score = match catalog.item(i).map(|it| store.get(&it.id)) {
                Some(IconLookup::Ready(img)) => sample.similarity(&img),
                Some(IconLookup::Pending) => {
                    pending = true;
                    None
                }
                Some(IconLookup::Missing) | None => None,
            };
            (i, score)
        })
        .collect();
    (scores, pending)
}

/// Item read, and its fingerprint to notice a change.
#[derive(Debug, Clone)]
struct Seen {
    item: StashItem,
    name: Rect,
    signature: u64,
}

/// Reads the screen, and remembers what was read.
pub struct Engine<C, R> {
    capturer: Unstretch<C>,
    scanner: Scanner<R>,
    /// Names shared by no other item: fingerprint of the name → item.
    names: HashMap<u64, Option<Identification>>,
    /// Shared or doubtful names: the icon counts too.
    settled: HashMap<(u64, u64), Option<Found>>,
    catalog: Option<Arc<Catalog>>,
    /// Names of the traders, once their screen was met.
    traders: Option<Names>,
    seen: Vec<Seen>,
    bounds: Option<Rect>,
    /// First row of the stash at the last look.
    first_row: Option<i32>,
    full_read: Option<Instant>,
    /// Reference icons are on their way: read again soon.
    pending: bool,
}

impl<C: ScreenCapturer, R: TextRecognizer> Engine<C, R> {
    pub fn new(capturer: C, ocr: R) -> Self {
        Engine {
            capturer: Unstretch::new(capturer),
            scanner: Scanner::new(ocr, ScannerConfig::default()),
            names: HashMap::new(),
            settled: HashMap::new(),
            catalog: None,
            traders: None,
            seen: Vec::new(),
            bounds: None,
            first_row: None,
            full_read: None,
            pending: false,
        }
    }

    /// Reference icons are still downloading for some items.
    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn run(&mut self, job: &Job) -> Outcome {
        // New data: the item numbers changed.
        if !self.catalog.as_ref().is_some_and(|c| Arc::ptr_eq(c, &job.catalog)) {
            self.catalog = Some(Arc::clone(&job.catalog));
            self.traders = None;
            self.names.clear();
            self.settled.clear();
            self.seen.clear();
            self.full_read = None;
        }
        self.capturer.stretch = job.stretch;
        let frame = match self.capturer.capture(job.bounds) {
            Ok(f) => f,
            Err(e) => return Outcome::Failed(e.to_string()),
        };
        if job.task == Task::Remember {
            return self.look(&frame, job).map_or(Outcome::Unchanged, Outcome::Stash);
        }
        if job.task == Task::Traders {
            // Empty too: two equal reads count when nothing came between them.
            return Outcome::Traders(self.trader_levels(&frame, job));
        }
        let recent = self.full_read.is_some_and(|t| t.elapsed() < FULL_READ) && self.bounds == Some(job.bounds);
        if recent && !self.pending && !self.seen.is_empty() && self.seen.iter().all(|s| text_signature(&frame, s.name) == s.signature) {
            return Outcome::Unchanged;
        }
        self.full_read = Some(Instant::now());
        self.bounds = Some(job.bounds);
        self.pending = false;
        if self.names.len() + self.settled.len() > CACHE {
            self.names.clear();
            self.settled.clear();
        }

        let mut now = Vec::new();
        for cell in self.scanner.locate_all(&frame, job.ui_scale) {
            let Some(name) = cell.text_rect else { continue };
            let signature = cell.signature();
            if let Some((item, twins)) = self.identify(&cell, signature, job) {
                now.push(Seen { item: StashItem { cell: cell.anchor, item, twins }, name, signature });
            }
        }
        // The tooltip and the light on the hovered item hide names already read.
        let tooltip = self.scanner.tooltip(&frame, job.cursor, job.ui_scale);
        let hidden = |r: Rect| r.contains(job.cursor) || tooltip.is_some_and(|t| t.intersect(&r).is_some());
        let before = self.items();
        self.seen = keep_hidden(&self.seen, now, hidden);
        let items = self.items();
        if items == before && !items.is_empty() {
            return Outcome::Unchanged;
        }
        Outcome::Items { items, catalog: Arc::clone(&job.catalog), stretch: job.stretch }
    }

    /// Level of each trader whose name is read for certain.
    fn trader_levels(&mut self, frame: &Frame, job: &Job) -> SeenTraders {
        let found = find_traders(frame, job.ui_scale);
        if found.is_empty() {
            return SeenTraders::new();
        }
        let traders = job.catalog.traders();
        let names = self.traders.get_or_insert_with(|| Names::new(traders.iter().map(|t| t.display_name())));
        let read = |p: &Portrait| {
            let name = names.read(frame, &p.name, p.name_scale, TextSize::Full, None).filter(NameRead::is_sure)?;
            Some((traders.get(name.index)?.id.clone(), p.level))
        };
        found.iter().filter_map(read).collect()
    }

    /// Visible rows of the stash; `None` if there is none, or nothing new.
    fn look(&mut self, frame: &Frame, job: &Job) -> Option<Look> {
        let Some(grid) = find_stash(frame, job.ui_scale) else {
            self.first_row = None;
            return None;
        };
        let recent = self.full_read.is_some_and(|t| t.elapsed() < FULL_LOOK) && self.first_row == Some(grid.first_row);
        if recent
            && !self.pending
            && self.seen.iter().all(|s| s.item.cell.contains(job.cursor) || text_signature(frame, s.name) == s.signature)
        {
            return None;
        }
        self.full_read = Some(Instant::now());
        self.first_row = Some(grid.first_row);
        self.pending = false;
        if self.names.len() + self.settled.len() > CACHE {
            self.names.clear();
            self.settled.clear();
        }
        let tooltip = self.scanner.tooltip(frame, job.cursor, job.ui_scale);
        let hidden = |r: Rect| r.contains(job.cursor) || tooltip.is_some_and(|t| t.intersect(&r).is_some());
        let mut look = Look::default();
        let mut covered = std::collections::HashSet::new();
        self.seen.clear();
        for cell in self.scanner.locate_all(frame, job.ui_scale) {
            let (Some((row, col)), Some((w, h))) = (grid.place(cell.anchor), cell.cells) else { continue };
            // An empty cell has borders too.
            let name = cell.text_rect;
            if name.is_none() && (w, h) == (1, 1) {
                continue;
            }
            covered.extend((0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (row + y, col + x))));
            let signature = cell.signature();
            let found = name.and_then(|_| self.identify(&cell, signature, job)).filter(|(_, twins)| twins.is_empty());
            if let Some(name) = name {
                let item = StashItem { cell: cell.anchor, item: found.as_ref().map_or(usize::MAX, |f| f.0), twins: Vec::new() };
                self.seen.push(Seen { item, name, signature });
            }
            // Under the light of the cursor, a name may read as another one.
            if hidden(cell.anchor) {
                look.hidden.push(((row, col), (w as u8, h as u8)));
                continue;
            }
            look.items.push((
                (row, col),
                Slot {
                    item: found.and_then(|(i, _)| job.catalog.item(i)).map(|i| i.id.clone()),
                    cells: (w as u8, h as u8),
                    count: ts_vision::stash::stack(frame, cell.anchor, job.ui_scale).unwrap_or(1),
                    found_in_raid: ts_vision::stash::found_in_raid(frame, cell.anchor, job.ui_scale),
                },
            ));
        }
        for row in grid.first_row..grid.first_row + grid.rows {
            for col in 0..ts_vision::stash::COLUMNS {
                let cell = grid.cell(row, col);
                if !covered.contains(&(row, col)) && !hidden(cell) && ts_vision::stash::is_empty(frame, cell) {
                    look.empty.push((row, col));
                }
            }
        }
        Some(look)
    }

    fn items(&self) -> Vec<StashItem> {
        self.seen.iter().map(|s| s.item.clone()).collect()
    }

    /// Item in a cell. `None`: unreadable, unknown or too doubtful.
    fn identify(&mut self, cell: &ts_scan::Located, signature: u64, job: &Job) -> Option<Found> {
        let ident = match self.names.get(&signature) {
            Some(known) => known.clone(),
            None => {
                self.scanner.know(&job.catalog);
                let read = self.scanner.read(cell, &mut ScanTimings::default()).ok();
                let ident = read.and_then(|r| identify_short(&job.catalog, &r.text, cell.cells, &job.policy));
                self.names.insert(signature, ident.clone());
                ident
            }
        }?;
        if ident.confidence == Confidence::High {
            return Some((ident.item_index, Vec::new()));
        }
        let key = (signature, text_signature(&cell.frame, cell.anchor));
        if let Some(known) = self.settled.get(&key) {
            return known.clone();
        }
        let (found, pending) = settle(cell, &ident, job);
        if pending {
            self.pending = true;
        } else {
            self.settled.insert(key, found.clone());
        }
        found
    }
}

/// Settles a doubtful name with the icon; also tells whether reference icons
/// are still downloading.
fn settle(cell: &ts_scan::Located, ident: &Identification, job: &Job) -> (Option<Found>, bool) {
    if ts_scan::only_the_number_tells(&job.catalog, ident) {
        return (None, false);
    }
    let candidates = icon_candidates(&job.catalog, ident, cell.cells, &job.icon_policy);
    if candidates.is_empty() {
        // Too many share the name: any price would be a guess.
        return (None, false);
    }
    let sample = cell.cells.and_then(|cells| IconSample::from_frame(&cell.frame, cell.anchor, cells));
    let (scores, pending) = match (job.icons.as_ref(), sample) {
        (Some(store), Some(sample)) => compare_icons(store, &job.catalog, &sample, &candidates),
        _ => (candidates.iter().map(|&i| (i, None)).collect(), false),
    };
    if let Some(sure) = resolve_with_icons(ident, &scores, &job.icon_policy) {
        return (Some((sure.item_index, Vec::new())), false);
    }
    // The text alone says which name it is, but several items share it.
    let found = (ident.score >= job.policy.confident_score).then(|| {
        let name = |i: usize| job.catalog.item(i).map(|it| it.short_name.as_str());
        let same_name: Vec<_> = scores.into_iter().filter(|&(i, _)| name(i) == name(ident.item_index)).collect();
        split_twins(ident.item_index, &same_name, job.icon_policy.min_similarity)
    });
    (found, pending)
}

/// An icon this far behind the closest one is another item.
const TWIN_GAP: f32 = 0.15;

/// Closest item by its icon, and those that cannot be told from it. Without a
/// good match (a weapon with its attachments, a missing icon), any of the items
/// may be the right one.
fn split_twins(text_choice: usize, scores: &[(usize, Option<f32>)], min_similarity: f32) -> Found {
    let best = scores.iter().filter_map(|&(i, s)| Some((i, s?))).max_by(|a, b| a.1.total_cmp(&b.1));
    let (item, floor) = match best {
        Some((i, s)) if s >= min_similarity => (i, s - TWIN_GAP),
        Some((i, _)) => (i, f32::MIN),
        None => (text_choice, f32::MIN),
    };
    let twins = scores.iter().filter(|&&(i, s)| i != item && s.is_none_or(|s| s >= floor)).map(|&(i, _)| i).collect();
    (item, twins)
}

/// Items read now, plus those read before whose name is hidden for the moment.
/// Once most of the others are gone (scrolling, closed container), nothing old
/// is kept.
fn keep_hidden(before: &[Seen], mut now: Vec<Seen>, hidden: impl Fn(Rect) -> bool) -> Vec<Seen> {
    let near = |a: Rect, b: Rect| (a.left - b.left).abs() <= 2 && (a.top - b.top).abs() <= 2;
    let still = |s: &Seen| now.iter().any(|n| near(n.item.cell, s.item.cell) && n.item.item == s.item.item);
    let (mut there, mut gone) = (0, 0);
    for s in before.iter().filter(|s| !hidden(s.item.cell)) {
        if still(s) { there += 1 } else { gone += 1 }
    }
    if gone > there {
        return now;
    }
    for s in before.iter().filter(|s| hidden(s.item.cell)) {
        match now.iter().position(|n| n.item.cell.intersect(&s.item.cell).is_some()) {
            // Read through the highlight: the earlier read was clearer.
            Some(i) if near(now[i].item.cell, s.item.cell) => now[i].item = s.item.clone(),
            Some(_) => {}
            None => now.push(s.clone()),
        }
    }
    now.sort_by_key(|s| (s.item.cell.top, s.item.cell.left));
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(x: i32, y: i32, item: usize) -> Seen {
        let cell = Rect::from_xywh(x * 84, y * 84, 83, 83);
        Seen { item: StashItem { cell, item, twins: Vec::new() }, name: cell, signature: item as u64 }
    }

    fn items(v: &[Seen]) -> Vec<usize> {
        v.iter().map(|s| s.item.item).collect()
    }

    /// 49 sealed weapons have the same name: none of them is certain.
    #[test]
    fn a_name_too_many_items_share_is_not_settled() {
        let settled = |count: usize| {
            let items = (0..count)
                .map(|i| ts_core::Item {
                    id: format!("weapon {i}"),
                    name: format!("Weapon {i}"),
                    short_name: "Weapon".into(),
                    ..crate::cards::tests::item()
                })
                .collect();
            let catalog = Catalog::new(
                ts_core::GameMode::Regular,
                Locale::En,
                ts_core::DataOrigin::Network,
                0,
                items,
                vec![],
                ts_core::FleaMarket::default(),
            );
            let frame = Frame { width: 84, height: 84, origin: ts_platform::Point::new(0, 0), bgra: vec![0; 84 * 84 * 4] };
            let job = Job {
                task: Task::Labels,
                bounds: frame.rect(),
                ui_scale: 4.0 / 3.0,
                stretch: None,
                cursor: ts_platform::Point::new(0, 0),
                catalog: Arc::new(catalog),
                icons: None,
                policy: MatchPolicy::default(),
                icon_policy: IconPolicy::default(),
            };
            let ident = identify_short(&job.catalog, "Weapon", None, &job.policy).unwrap();
            let cell = ts_scan::Located {
                target: ts_scan::Target::Cell,
                anchor: frame.rect(),
                frame,
                text_rect: None,
                clipped: false,
                cells: None,
                ui_scale: job.ui_scale,
            };
            settle(&cell, &ident, &job).0
        };
        assert_eq!(settled(5).map(|(_, twins)| twins.len()), Some(4), "any of the five");
        assert_eq!(settled(49), None);
    }

    #[test]
    fn an_item_under_the_tooltip_keeps_its_price() {
        let before = [seen(0, 0, 1), seen(1, 0, 2), seen(2, 0, 3)];
        let tooltip = before[1].item.cell;
        let kept = keep_hidden(&before, vec![before[0].clone(), before[2].clone()], |r| r == tooltip);
        assert_eq!(items(&kept), [1, 2, 3]);
        // Same place, nothing over it: the item was moved.
        let moved = keep_hidden(&before, vec![before[0].clone(), before[2].clone()], |_| false);
        assert_eq!(items(&moved), [1, 3]);
    }

    #[test]
    fn the_highlight_does_not_change_an_item() {
        let before = [seen(0, 0, 1), seen(1, 0, 2)];
        let hovered = before[0].item.cell;
        let kept = keep_hidden(&before, vec![seen(0, 0, 9), before[1].clone()], |r| r == hovered);
        assert_eq!(items(&kept), [1, 2]);
    }

    #[test]
    fn nothing_old_stays_after_scrolling() {
        let before = [seen(0, 0, 1), seen(1, 0, 2), seen(2, 0, 3)];
        let hovered = before[1].item.cell;
        let kept = keep_hidden(&before, vec![seen(0, 1, 1), seen(2, 1, 3)], |r| r == hovered);
        assert_eq!(items(&kept), [1, 3]);
        assert!(kept.iter().all(|s| s.item.cell.top == 84));
    }

    #[test]
    fn only_close_icons_are_twins() {
        // The same helmet in three colors, one of them clearly different.
        assert_eq!(split_twins(1, &[(1, Some(0.78)), (2, Some(0.89)), (3, Some(0.61))], 0.5), (2, vec![1]));
        // No icon looks like it: nothing is ruled out.
        assert_eq!(split_twins(1, &[(1, Some(0.11)), (2, Some(0.24)), (3, Some(0.02))], 0.5), (2, vec![1, 3]));
        // A missing icon may be the right one.
        assert_eq!(split_twins(1, &[(1, Some(0.9)), (2, None)], 0.5), (1, vec![2]));
        assert_eq!(split_twins(1, &[(1, None), (2, None)], 0.5), (1, vec![2]));
    }
}

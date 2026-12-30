//! Quest under the cursor, on the two screens that list them: the Tasks tab of
//! the character, and the Tasks tab of a trader.
//!
//! Both have a fixed layout, measured on 1.4 captures in pixels of a 1080p
//! interface centered in the window. A name is only taken from the place where
//! the game writes one: a wrong page is worse than no page.

use crate::identify::{edit_distance, folded_name};
use crate::pipeline::{ScanError, Scanner};
use crate::region::ScanContext;
use ts_capture::Frame;
use ts_core::needs::Quest;
use ts_ocr::{Prepare, TextRecognizer};
use ts_platform::Rect;

/// Rectangle of the interface: left, top, right, bottom.
type Area = (f32, f32, f32, f32);

const WIDTH: f32 = 1920.0;
/// Blank part of the active tab, light when the screen is open.
const TRADER_TAB: Area = (245.0, 26.0, 266.0, 40.0);
/// Above it: light under the "Gear" tab of the character, which is higher.
const ABOVE_TRADER_TAB: Area = (245.0, 12.0, 266.0, 17.0);
const CHARACTER_TAB: Area = (1195.0, 15.0, 1240.0, 36.0);
/// Trader: list of the quests, and title of the open one.
const TRADER_LIST: Area = (55.0, 345.0, 480.0, 1035.0);
const TRADER_TITLE: Area = (612.0, 238.0, 1150.0, 288.0);
/// Where their names start, 55 to 62 and 620 to 622 as read.
const TRADER_LIST_LEFT: f32 = 59.0;
const TRADER_TITLE_LEFT: f32 = 621.0;
/// Between the list and the open quest.
const TRADER_SPLIT: f32 = 570.0;
const TRADER_HALF_ROW: f32 = 34.0;
/// Character: column of the names, and right end of the table.
const NAMES: Area = (258.0, 140.0, 762.0, 1035.0);
const NAMES_LEFT: f32 = 271.0;
const TABLE_RIGHT: f32 = 1265.0;
const HALF_ROW: f32 = 51.0;
/// Dark lines between the columns of a row. The text of an open quest has none.
const SEPARATORS: [f32; 3] = [764.5, 914.5, 1065.5];
/// Median level of a light area: 148 and more when selected, 43 at most when not.
const LIGHT: u8 = 100;
/// Between the middles of two parts of one line. Lines of text are 18 apart.
const SAME_LINE: f32 = 7.0;
/// Between the two lines of a long name, 21 as measured. Names of two rows are
/// 48 apart at least.
const NEXT_LINE: f32 = 30.0;
/// Reads of a name alone, until one is whole: half height and upscaling.
const ALONE: [(f32, u32); 3] = [(22.0, 2), (33.0, 2), (22.0, 3)];
/// Share of a name that may be misread.
const MAX_WRONG: f32 = 0.15;
/// Same for what follows the dash, which tells the quests of a series apart:
/// "Gunsmith - AKM" allows no error, "Gunsmith - AKS-74U" one.
const MAX_WRONG_END: f32 = 0.2;

/// What F7 found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestRead {
    /// Position in the list of quests.
    Known(usize),
    /// Name read where quests are, but not in the data: a new quest, or one the
    /// data leaves out.
    Unknown(String),
}

/// Line of text, in pixels of the interface.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    text: String,
    left: f32,
    middle: f32,
}

/// Quest with this name. `None` when no name is close, or when two are:
/// "Part 1" and "Part 2" differ by one character.
pub fn identify_quest(quests: &[Quest], text: &str) -> Option<usize> {
    let read = folded_name(text);
    // A "U" of the game font may be read "1J": "AKS-741J".
    closest(quests, &read).or_else(|| {
        let u = ["1j", "ij", "lj"].iter().fold(read.clone(), |r, pair| r.replace(pair, "u"));
        if u == read { None } else { closest(quests, &u) }
    })
}

fn closest(quests: &[Quest], read: &str) -> Option<usize> {
    let read: Vec<char> = read.chars().collect();
    if read.len() < 3 {
        return None;
    }
    let (mut best, mut second): (Option<(usize, usize)>, usize) = (None, usize::MAX);
    for (i, q) in quests.iter().enumerate().filter(|(_, q)| !q.name.is_empty()) {
        // "[PVP ZONE]" is in the data, not always on screen.
        let whole = distance(&read, &q.name);
        let wrong = q.name.split_once(" [").map_or(whole, |(name, _)| whole.min(distance(&read, name)));
        match best {
            Some((b, _)) if quests[b].wiki_page == q.wiki_page && quests[b].name == q.name => {}
            Some((_, w)) if wrong >= w => second = second.min(wrong),
            _ => {
                second = best.map_or(second, |(_, w)| w.min(second));
                best = Some((i, wrong));
            }
        }
    }
    let allowed = |i: usize| {
        let end = quests[i].name.rsplit_once(" - ").map_or(f32::MAX, |(_, end)| MAX_WRONG_END * folded_name(end).chars().count() as f32);
        end.min(MAX_WRONG * read.len() as f32)
    };
    best.filter(|&(i, wrong)| wrong < second && wrong as f32 <= allowed(i)).map(|(i, _)| i)
}

fn distance(read: &[char], name: &str) -> usize {
    edit_distance(read, &folded_name(name).chars().collect::<Vec<_>>())
}

impl<R: TextRecognizer> Scanner<R> {
    /// Quest under the cursor in `frame`, a capture of the whole game window.
    /// `None`: no quest there, or not surely.
    pub fn quest(&mut self, frame: &Frame, ctx: &ScanContext, quests: &[Quest]) -> Result<Option<QuestRead>, ScanError> {
        let screen = Screen {
            origin: (ctx.bounds.left as f32 + (ctx.bounds.width() as f32 - WIDTH * ctx.ui_scale) / 2.0, ctx.bounds.top as f32),
            scale: ctx.ui_scale,
        };
        let (x, y) = screen.to_ui(ctx.cursor.x as f32, ctx.cursor.y as f32);
        let light = |a: Area| median(frame, screen.rect(a)).is_some_and(|l| l >= LIGHT);
        if light(TRADER_TAB) && !light(ABOVE_TRADER_TAB) {
            let title = x >= TRADER_SPLIT;
            let (area, left, upscales): (Area, f32, &[u32]) =
                if title { (TRADER_TITLE, TRADER_TITLE_LEFT, &[1, 2, 3]) } else { (TRADER_LIST, TRADER_LIST_LEFT, &[1, 2]) };
            if y < area.1 {
                return Ok(None);
            }
            // The engine misses or misreads some words at one size.
            let mut unknown: Option<Line> = None;
            for &upscale in upscales {
                let lines = self.lines(frame, &screen, area, upscale)?;
                let line = if title { lines.into_iter().next() } else { nearest(&whole_names(lines), y, TRADER_HALF_ROW).cloned() };
                let Some(l) = line else { continue };
                match identify_quest(quests, &l.text) {
                    Some(i) => return Ok(Some(QuestRead::Known(i))),
                    None if (l.left - left).abs() > 9.0 => {}
                    None => unknown = unknown.or(Some(l)),
                }
            }
            return match unknown {
                Some(l) => self.name_alone(frame, &screen, (area.0, area.2), &l, quests),
                None => Ok(None),
            };
        }
        if !(0.0..TABLE_RIGHT).contains(&x) || y < NAMES.1 {
            return Ok(None);
        }
        let is_row = |y: f32| screen.is_row(frame, y);
        let mut unknown: Option<Line> = None;
        let mut area = NAMES;
        for upscale in [1, 2] {
            let lines = self.lines(frame, &screen, area, upscale)?;
            let names = whole_names(lines.into_iter().filter(|l| (l.left - NAMES_LEFT).abs() <= 5.0 && is_row(l.middle)).collect());
            let line = match nearest(&names, y, HALF_ROW) {
                Some(l) => Some(l),
                // A row whose name was not read.
                None if is_row(y) => None,
                // The text of the open quest, right under its row, which is light.
                None => names.iter().rev().find(|l| l.middle < y).filter(|l| light((640.0, l.middle - 12.0, 745.0, l.middle + 12.0))),
            };
            // Read again larger: this name only.
            let (middle, half) = match line {
                Some(l) => (l.middle, 24.0),
                None if is_row(y) => (y, HALF_ROW),
                None => break,
            };
            area = (NAMES.0, (middle - half).max(NAMES.1), NAMES.2, (middle + half).min(NAMES.3));
            // Without the tab to prove it, other text could be taken for a new quest.
            if let Some(i) = line.and_then(|l| identify_quest(quests, &l.text)) {
                return Ok(Some(QuestRead::Known(i)));
            }
            if !light(CHARACTER_TAB) {
                break;
            }
            unknown = unknown.or(line.cloned());
        }
        match unknown {
            Some(l) => self.name_alone(frame, &screen, (NAMES.0, NAMES.2), &l, quests),
            None => Ok(None),
        }
    }

    /// Reads again, alone, a name that no quest has. In a whole list the engine
    /// drops words, above all on the light row under the cursor.
    fn name_alone(
        &mut self,
        frame: &Frame,
        screen: &Screen,
        (left, right): (f32, f32),
        first: &Line,
        quests: &[Quest],
    ) -> Result<Option<QuestRead>, ScanError> {
        for (half, upscale) in ALONE {
            let area = (left, first.middle - half, right, first.middle + half);
            let invert = median(frame, screen.rect(area)).is_none_or(|l| l < LIGHT);
            let opts = Prepare { upscale, invert, padding: 6, min_channel: false };
            let mut lines = self.lines_as(frame, screen, area, opts, true)?;
            lines.retain(|l| (l.middle - first.middle).abs() <= half && (l.left - first.left).abs() <= 9.0);
            let Some(l) = nearest(&whole_names(lines), first.middle, half).cloned() else { continue };
            match named(quests, &l.text) {
                QuestRead::Unknown(name) if is_cut(quests, &name) => {}
                read => return Ok(Some(read)),
            }
        }
        Ok((!is_cut(quests, &first.text)).then(|| QuestRead::Unknown(first.text.clone())))
    }

    /// Lines of text of an area, from top to bottom.
    fn lines(&mut self, frame: &Frame, screen: &Screen, area: Area, upscale: u32) -> Result<Vec<Line>, ScanError> {
        self.lines_as(frame, screen, area, Prepare { upscale, invert: true, padding: 0, min_channel: false }, false)
    }

    fn lines_as(&mut self, frame: &Frame, screen: &Screen, area: Area, opts: Prepare, stretch: bool) -> Result<Vec<Line>, ScanError> {
        let Some(rect) = screen.rect(area).intersect(&frame.rect()) else { return Ok(Vec::new()) };
        let parts: Vec<Line> = self
            .recognize_area(frame, rect, opts, stretch)?
            .into_iter()
            .map(|l| {
                let at = |v: f32| v / opts.upscale as f32 - opts.padding as f32;
                let (left, middle) = screen.to_ui(rect.left as f32 + at(l.left), rect.top as f32 + at(l.top + l.height / 2.0));
                Line { text: ts_ocr::clean_text(&l.text), left, middle }
            })
            .collect();
        let mut lines = joined(parts);
        lines.retain(|l| l.text.chars().filter(|c| c.is_alphanumeric()).count() >= 3);
        Ok(lines)
    }
}

fn named(quests: &[Quest], text: &str) -> QuestRead {
    identify_quest(quests, text).map_or_else(|| QuestRead::Unknown(text.to_owned()), QuestRead::Known)
}

/// Lines from top to bottom, whole: the engine may cut one at a dash,
/// "Gunsmith" then "- AKS-74U".
fn joined(mut parts: Vec<Line>) -> Vec<Line> {
    parts.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut lines: Vec<Line> = Vec::new();
    for part in parts {
        match lines.iter_mut().find(|l| (l.middle - part.middle).abs() <= SAME_LINE) {
            Some(l) => l.text = format!("{} {}", l.text, part.text),
            None => lines.push(part),
        }
    }
    lines.sort_by(|a, b| a.middle.total_cmp(&b.middle));
    lines
}

/// Names from top to bottom, those written on two lines made whole. Their
/// middle is the one of the row.
fn whole_names(lines: Vec<Line>) -> Vec<Line> {
    let mut names: Vec<Line> = Vec::new();
    let mut last = f32::MIN;
    for l in lines {
        let middle = l.middle;
        match names.last_mut() {
            Some(n) if middle - last <= NEXT_LINE && (n.left - l.left).abs() <= 5.0 => {
                n.text = format!("{} {}", n.text, l.text);
                n.middle = f32::midpoint(n.middle, middle);
            }
            _ => names.push(l),
        }
        last = middle;
    }
    names
}

/// Is it only the beginning of quest names, as "Gunsmith" or "Textile", or the
/// group in front of one, as "[UNTAR Control]"? The rest was not read, and a
/// search would open the page of another quest.
fn is_cut(quests: &[Quest], text: &str) -> bool {
    if text.starts_with('[') && !text.split_once(']').is_some_and(|(_, name)| name.contains(char::is_alphanumeric)) {
        return true;
    }
    let read = folded_name(text);
    quests.iter().any(|q| q.name.split_once(" - ").is_some_and(|(start, _)| folded_name(start) == read))
}

/// Line of the row at height `y`.
fn nearest(lines: &[Line], y: f32, half_row: f32) -> Option<&Line> {
    let gap = |l: &Line| (l.middle - y).abs();
    lines.iter().filter(|l| gap(l) <= half_row).min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

/// Interface of the game in the desktop.
struct Screen {
    origin: (f32, f32),
    scale: f32,
}

impl Screen {
    fn to_ui(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.origin.0) / self.scale, (y - self.origin.1) / self.scale)
    }

    fn rect(&self, a: Area) -> Rect {
        let at = |v: f32, origin: f32| (origin + v * self.scale).round() as i32;
        Rect::new(at(a.0, self.origin.0), at(a.1, self.origin.1), at(a.2, self.origin.0), at(a.3, self.origin.1))
    }
}

impl Screen {
    /// Is there a row of the table at height `y`?
    fn is_row(&self, frame: &Frame, y: f32) -> bool {
        // One pixel wide columns, `x` in pixels of the desktop.
        let level = |x: i32| {
            let r = self.rect((0.0, y - 15.0, 0.0, y + 15.0));
            median(frame, Rect::new(x, r.top, x + 1, r.bottom)).unwrap_or(0)
        };
        SEPARATORS.iter().all(|&s| {
            let at = |v: f32| (self.origin.0 + v * self.scale).round() as i32;
            let line = (at(s - 3.0)..=at(s + 3.0)).map(level).min().unwrap_or(0);
            level(at(s - 9.0)).min(level(at(s + 9.0))) >= line.saturating_add(8)
        })
    }
}

/// Median grey level of an area.
fn median(frame: &Frame, area: Rect) -> Option<u8> {
    let crop = frame.crop(area)?;
    let mut levels: Vec<u8> = crop
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((u32::from(p[2]) * 299 + u32::from(p[1]) * 587 + u32::from(p[0]) * 114) / 1000) as u8)
        .collect();
    let middle = levels.len() / 2;
    (!levels.is_empty()).then(|| *levels.select_nth_unstable(middle).1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScannerConfig;
    use ts_ocr::{OcrError, OcrLine, OcrOutput};
    use ts_platform::Point;

    fn quests(names: &[(&str, &str)]) -> Vec<Quest> {
        names.iter().map(|&(name, page)| Quest { name: name.into(), wiki_page: Some(page.into()), ..Quest::default() }).collect()
    }

    #[test]
    fn a_quest_is_named_only_when_no_other_is_as_close() {
        let q = quests(&[
            ("Textile - Part 1", "t1"),
            ("Textile - Part 2", "t2"),
            ("Shortage", "s"),
            ("Fuel Shortage", "f"),
            ("Surprise [PVP ZONE]", "z"),
            ("New Beginning", "n1"),
            ("New Beginning", "n2"),
            ("Battery Change", "b"),
            ("Battery Change", "b"),
        ]);
        let found = |text: &str| identify_quest(&q, text);
        assert_eq!(found("Textile - Part l"), Some(0));
        assert_eq!(found("Textlle - Part 2"), Some(1));
        // The number is lost: either could be the one.
        assert_eq!(found("Textile - Part ?"), None);
        assert_eq!((found("Shortage"), found("Fuel Shortage")), (Some(2), Some(3)));
        assert_eq!((found("Surprise"), found("Surprise [PVP ZONE]")), (Some(4), Some(4)));
        // Same name, different pages; same name, same page.
        assert_eq!((found("New Beginning"), found("Battery Change")), (None, Some(7)));
        // The end of a name of a series is what matters.
        let gun = quests(&[("Gunsmith - AKM", "m"), ("Gunsmith - AKS-74U", "u"), ("Gunsmith - AK-105", "a")]);
        let gun = |text: &str| identify_quest(&gun, text);
        assert_eq!((gun("Gunsmith - AKS"), gun("Gunsmith - AKN"), gun("Gunsmith")), (None, None, None));
        assert_eq!((gun("Gunsmlth - • AKS-741J"), gun("Gunsmith AKS ¯ 741_J")), (Some(1), Some(1)));
        assert_eq!((gun("Gunsmith - AKS-74J"), gun("Gunsmith AKM")), (Some(1), Some(0)));
        assert_eq!((found("Lay the Cable"), found("ab"), found("")), (None, None, None));
    }

    #[test]
    fn a_row_is_the_nearest_one_within_its_height() {
        let line = |middle| Line { text: "x".into(), left: 0.0, middle };
        let lines = [line(100.0), line(200.0)];
        assert_eq!(nearest(&lines, 149.0, 51.0), Some(&lines[0]));
        assert_eq!(nearest(&lines, 152.0, 51.0), Some(&lines[1]));
        assert_eq!(nearest(&lines, 260.0, 51.0), None);
    }

    #[test]
    fn a_name_on_two_lines_is_one_name() {
        let line = |text: &str, middle| Line { text: text.into(), left: 59.0, middle };
        let names = whole_names(vec![
            line("[UNTAR Control] Rerouting...", 509.0),
            line("Who's in Charge Here [WINTER", 568.0),
            line("DROPS 2027]", 588.0),
            line("Shortage", 647.0),
        ]);
        assert_eq!(
            names,
            [line("[UNTAR Control] Rerouting...", 509.0), line("Who's in Charge Here [WINTER DROPS 2027]", 578.0), line("Shortage", 647.0)]
        );
    }

    #[test]
    fn a_group_without_a_name_is_not_a_quest() {
        assert!(is_cut(&[], "[UNTAR Control]") && is_cut(&[], "[UNTAR Controll") && is_cut(&[], "[UNTAR Control] ..."));
        assert!(!is_cut(&[], "[UNTAR Control] Rerouting...") && !is_cut(&[], "Shortage [WINTER DROPS 2027]"));
    }

    /// Gives the same lines whatever the image: text, left and middle in it.
    struct Lines(Vec<(&'static str, f32, f32)>);

    impl TextRecognizer for Lines {
        fn name(&self) -> String {
            "lines".into()
        }
        fn recognize(&mut self, _: &Frame) -> Result<OcrOutput, OcrError> {
            let line = |&(text, left, middle): &(&str, f32, f32)| OcrLine {
                text: text.into(),
                left,
                top: middle - 8.0,
                width: 100.0,
                height: 16.0,
            };
            Ok(OcrOutput { lines: self.0.iter().map(line).collect() })
        }
    }

    fn fill(frame: &mut Frame, area: Area, level: u8) {
        for y in area.1 as u32..area.3 as u32 {
            for x in area.0 as u32..area.2 as u32 {
                let at = ((y * frame.width + x) * 4) as usize;
                frame.bgra[at..at + 4].copy_from_slice(&[level, level, level, 255]);
            }
        }
    }

    fn screen() -> Frame {
        let mut f = Frame { width: 1920, height: 1080, origin: Point::new(0, 0), bgra: vec![0; 1920 * 1080 * 4] };
        fill(&mut f, (0.0, 0.0, 1920.0, 1080.0), 24);
        f
    }

    fn read(frame: &Frame, lines: &[(&'static str, f32, f32)], x: i32, y: i32) -> Option<QuestRead> {
        let quests = quests(&[("Audit", "Audit"), ("Dandies", "Dandies")]);
        let ctx = ScanContext { cursor: Point::new(x, y), bounds: frame.rect(), ui_scale: 1.0 };
        Scanner::new(Lines(lines.to_vec()), ScannerConfig::default()).quest(frame, &ctx, &quests).unwrap()
    }

    #[test]
    fn the_text_of_an_open_quest_belongs_to_its_row() {
        let mut f = screen();
        fill(&mut f, CHARACTER_TAB, 226);
        // An open quest, its text down to 890, then a closed one.
        fill(&mut f, (258.0, 142.0, TABLE_RIGHT, 239.0), 150);
        for s in SEPARATORS {
            fill(&mut f, (s - 1.0, 142.0, s + 2.0, 239.0), 2);
            fill(&mut f, (s - 1.0, 892.0, s + 2.0, 989.0), 2);
        }
        // The objective of the text starts where the names do.
        let lines = [("Audit", 13.0, 50.0), ("Locate the Dandies", 13.0, 500.0), ("Dandies", 13.0, 800.0)];
        assert_eq!(read(&f, &lines, 600, 190), Some(QuestRead::Known(0)));
        assert_eq!(read(&f, &lines, 600, 640), Some(QuestRead::Known(0)));
        assert_eq!(read(&f, &lines, 600, 940), Some(QuestRead::Known(1)));
        // The open row has scrolled out, or a name was not read.
        assert_eq!(read(&f, &lines[1..], 600, 640), None);
        assert_eq!(read(&f, &lines[..2], 600, 940), None);
        // Outside the table.
        assert_eq!(read(&f, &lines, 1500, 190), None);
        // A name out of the data counts only with the tab open.
        let new = [("Lay the Cable", 13.0, 50.0)];
        assert_eq!(read(&f, &new, 600, 190), Some(QuestRead::Unknown("Lay the Cable".into())));
        fill(&mut f, CHARACTER_TAB, 24);
        assert_eq!(read(&f, &new, 600, 190), None);
    }

    #[test]
    fn a_name_cut_at_its_dash_is_whole_again() {
        let mut f = screen();
        fill(&mut f, TRADER_TAB, 190);
        let gun = quests(&[("Gunsmith - AKS-74U", "u"), ("Gunsmith - AKS-74N", "n"), ("Gunsmith - AKM", "m")]);
        let read = |lines: &[(&'static str, f32, f32)]| {
            let ctx = ScanContext { cursor: Point::new(300, 392), bounds: f.rect(), ui_scale: 1.0 };
            Scanner::new(Lines(lines.to_vec()), ScannerConfig::default()).quest(&f, &ctx, &gun).unwrap()
        };
        let (start, next_row) = (("Gunsmith", 5.0, 47.0), ("Gunsmith - AKM", 5.0, 300.0));
        assert_eq!(read(&[("AKS-74U", 120.0, 46.0), start, ("-", 100.0, 49.0), next_row]), Some(QuestRead::Known(0)));
        // The end is lost: no search, it would open another page.
        assert_eq!(read(&[start, next_row]), None);
    }

    #[test]
    fn a_trader_has_a_list_and_an_open_quest() {
        let mut f = screen();
        fill(&mut f, TRADER_TAB, 190);
        let list = [("Audit", 40.0, 47.0), ("Dandies", 40.0, 116.0)];
        assert_eq!(read(&f, &list, 300, 392), Some(QuestRead::Known(0)));
        assert_eq!(read(&f, &list, 300, 461), Some(QuestRead::Known(1)));
        assert_eq!(read(&f, &list, 300, 800), None);
        assert_eq!(read(&f, &[("Dandies", 20.0, 24.0)], 1200, 700), Some(QuestRead::Known(1)));
        // A name out of the data counts only where the names start.
        let new = Some(QuestRead::Unknown("Lay the Cable".into()));
        assert_eq!(read(&f, &[("Lay the Cable", 9.0, 24.0)], 1200, 700), new);
        assert_eq!(read(&f, &[("Lay the Cable", 90.0, 24.0)], 1200, 700), None);
        // A name on two lines, pointed at on the first one.
        assert_eq!(read(&f, &[("Dan", 9.0, 37.0), ("dies", 9.0, 58.0)], 300, 380), Some(QuestRead::Known(1)));
        // The group of a name, whose rest was not read.
        assert_eq!(read(&f, &[("[UNTAR Control]", 5.0, 47.0)], 300, 392), None);
        // Above the quests: the traders.
        assert_eq!(read(&f, &list, 300, 100), None);
        // The "Gear" tab of the character is light at the same place, and higher.
        fill(&mut f, ABOVE_TRADER_TAB, 250);
        assert_eq!(read(&f, &list, 300, 392), None);
    }
}

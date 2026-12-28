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
/// Share of a name that may be misread.
const MAX_WRONG: f32 = 0.15;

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
    let read: Vec<char> = folded_name(text).chars().collect();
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
    best.filter(|&(_, wrong)| wrong < second && wrong as f32 <= MAX_WRONG * read.len() as f32).map(|(i, _)| i)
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
            let mut unknown = None;
            for &upscale in upscales {
                let lines = self.lines(frame, &screen, area, upscale)?;
                let line = if title { lines.first() } else { nearest(&lines, y, TRADER_HALF_ROW) };
                let Some(l) = line else { continue };
                match named(quests, &l.text) {
                    QuestRead::Unknown(_) if (l.left - left).abs() > 9.0 => {}
                    QuestRead::Unknown(name) => unknown = unknown.or(Some(QuestRead::Unknown(name))),
                    known => return Ok(Some(known)),
                }
            }
            return Ok(unknown);
        }
        if !(0.0..TABLE_RIGHT).contains(&x) || y < NAMES.1 {
            return Ok(None);
        }
        let is_row = |y: f32| screen.is_row(frame, y);
        let lines = self.lines(frame, &screen, NAMES, 1)?;
        let names: Vec<Line> = lines.into_iter().filter(|l| (l.left - NAMES_LEFT).abs() <= 5.0 && is_row(l.middle)).collect();
        let line = match nearest(&names, y, HALF_ROW) {
            Some(l) => Some(l),
            // A row whose name was not read.
            None if is_row(y) => None,
            // The text of the open quest, right under its row, which is light.
            None => names.iter().rev().find(|l| l.middle < y).filter(|l| light((640.0, l.middle - 12.0, 745.0, l.middle + 12.0))),
        };
        let read = line.map(|l| named(quests, &l.text));
        // Without the tab to prove it, other text could be taken for a new quest.
        Ok(read.filter(|r| matches!(r, QuestRead::Known(_)) || light(CHARACTER_TAB)))
    }

    /// Lines of text of an area, from top to bottom.
    fn lines(&mut self, frame: &Frame, screen: &Screen, area: Area, upscale: u32) -> Result<Vec<Line>, ScanError> {
        let Some(rect) = screen.rect(area).intersect(&frame.rect()) else { return Ok(Vec::new()) };
        let opts = Prepare { upscale, invert: true, padding: 0, min_channel: false };
        let mut lines: Vec<Line> = self
            .recognize_area(frame, rect, opts)?
            .into_iter()
            .map(|l| {
                let k = upscale as f32;
                let (left, middle) = screen.to_ui(rect.left as f32 + l.left / k, rect.top as f32 + (l.top + l.height / 2.0) / k);
                Line { text: ts_ocr::clean_text(&l.text), left, middle }
            })
            .filter(|l| l.text.chars().filter(|c| c.is_alphanumeric()).count() >= 3)
            .collect();
        lines.sort_by(|a, b| a.middle.total_cmp(&b.middle));
        Ok(lines)
    }
}

fn named(quests: &[Quest], text: &str) -> QuestRead {
    identify_quest(quests, text).map_or_else(|| QuestRead::Unknown(text.to_owned()), QuestRead::Known)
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
        // Above the quests: the traders.
        assert_eq!(read(&f, &list, 300, 100), None);
        // The "Gear" tab of the character is light at the same place, and higher.
        fill(&mut f, ABOVE_TRADER_TAB, 250);
        assert_eq!(read(&f, &list, 300, 392), None);
    }
}

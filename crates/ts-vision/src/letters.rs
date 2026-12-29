//! Reads a name of a known list, written in the font of the game.
//!
//! A general OCR does not know this font: it reads "M80" as "Maa", "UH-1" as
//! "LIH—I", and nothing at all in some short names. Here the picture is
//! compared with the letters of the game themselves ([`LETTERS`]), and only the
//! names of the list are tried. What comes out is a name that exists, or
//! nothing.
//!
//! The list is walked as a tree: names that start alike share the work, and a
//! start that does not look like the picture is left at once. Letters are not
//! expected at fixed places, as the game tightens some pairs ("AV").

use crate::Frame;
use ts_platform::Rect;

const LETTERS: &str = include_str!("letters.txt");
/// Rows of a letter: above the baseline, and in all.
const ABOVE: usize = 13;
const ROWS: usize = 18;
/// Columns around the ink of a letter.
const AROUND: usize = 3;
/// Interface scale the letters were taken at.
const LETTERS_SCALE: f32 = 4.0 / 3.0;
/// Size of the letters of the item frames, compared with the tooltips and the
/// titles.
const FULL_NAME_ZOOM: f32 = 0.8;
/// Likeness under which a letter speaks against the name.
const NEUTRAL: f32 = 0.55;
/// Likeness of a sign the font file does not have, whatever the picture: it
/// says nothing for the name nor against it.
const UNKNOWN_SIGN: f32 = NEUTRAL;
const UNKNOWN_WIDTH: usize = 7;
/// Contrast under which there is nothing to compare.
const MIN_CONTRAST: f32 = 0.35;
/// Likeness from which something next to the name is a letter too.
const NEIGHBOUR: f32 = 0.75;
/// Weight of such a letter: on an item frame, where the icon may look like one,
/// and in a tooltip or a title, where there is nothing but the text.
const BESIDE_SHORT: f32 = 5.0;
const BESIDE_FULL: f32 = 40.0;
/// Columns between the ink of two letters, and of two words.
const GAP: std::ops::RangeInclusive<usize> = 0..=4;
const SPACE: std::ops::RangeInclusive<usize> = 4..=8;
/// Empty columns before the text, and after it.
const BEFORE: usize = 4;
const AFTER: usize = 24;
/// Cost of a name taken as cut by the edge of its frame.
const CUT: f32 = 1.0;
/// Fewest letters of a cut name.
const CUT_LETTERS: usize = 3;

/// Columns a dot goes back under the letter before it.
const TUCKED: usize = 3;

const SPACE_CODE: u8 = 0;
const UNKNOWN_CODE: u8 = 255;

/// One line of text to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLine {
    pub area: Rect,
    /// Rows the letters may stand on (the lowest and the highest tried).
    pub baseline: (i32, i32),
}

/// Kind of text, with its own size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    /// Short name on an item frame.
    Short,
    /// Full name in a tooltip or a title.
    Full,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NameRead {
    /// Position in the list given to [`Names::new`].
    pub index: usize,
    /// Share of the best possible likeness, up to 1.
    pub fit: f32,
    /// Lead over the closest other name, in likeness times columns: about 2
    /// for a letter that clearly differs.
    pub lead: f32,
    /// Only the start of the name is visible.
    pub cut: bool,
    /// Most the likeness fell along the name: a part of it is not in the
    /// picture.
    pub drop: f32,
}

impl NameRead {
    /// No other name of the list could be written there, and the name accounts
    /// for the picture. Measured on 541 names of real captures.
    pub fn is_sure(&self) -> bool {
        // The clearer the text, the smaller the lead it takes.
        let lead = match self.fit {
            0.7.. => 0.5,
            0.55.. => 1.0,
            0.3.. => 3.5,
            _ => return false,
        };
        // Nothing after a cut name confirms its last letter: it has to fit as
        // well as the others (0.4 at most on 14 of 15 real names, 1.1 or more
        // for a wrong letter).
        let drop = if self.cut { 0.5 } else { 1.5 };
        self.drop <= drop && self.lead >= lead
    }
}

/// Lines of a dark area with nothing but text: a tooltip, a title.
pub fn text_lines(frame: &Frame, area: Rect, scale: f32) -> Vec<TextLine> {
    /// Brightness of a letter, and least height of a line at 1080p.
    const LIT: u8 = 90;
    const MIN_HEIGHT: f32 = 6.0;
    let Some(local) = frame.to_local(area) else { return Vec::new() };
    let lit =
        |y: i32| (local.left..local.right).filter(|&x| frame.rgb(x as u32, y as u32).into_iter().min().unwrap_or(0) > LIT).count() >= 2;
    let (mut lines, mut from) = (Vec::new(), None);
    for y in local.top..=local.bottom {
        match (y < local.bottom && lit(y), from) {
            (true, None) => from = Some(y),
            (false, Some(top)) => {
                from = None;
                if (y - top) as f32 >= MIN_HEIGHT * scale {
                    // The tails of the letters go up to five pixels lower.
                    let (top, bottom) = (top + frame.origin.y, y + frame.origin.y);
                    let margin = (3.0 * scale) as i32;
                    let area = Rect::new(area.left, (top - margin).max(area.top), area.right, (bottom + margin).min(area.bottom));
                    lines.push(TextLine { area, baseline: (bottom - (4.0 * scale).round() as i32, bottom) });
                }
            }
            _ => {}
        }
    }
    lines
}

struct Letter {
    /// Columns of ink.
    ink: usize,
    /// The picture of the letter with a mean of 0 and a norm of 1, as it is and
    /// half a column to the right.
    pictures: [Vec<f32>; 2],
}

/// The names that can be read.
pub struct Names {
    letters: Vec<Letter>,
    /// For each letter, then the unknown sign: a dot or a comma.
    low: Vec<bool>,
    /// Letters of each name and its position in the list, sorted.
    names: Vec<(Box<[u8]>, u32)>,
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Names({})", self.names.len())
    }
}

impl Names {
    pub fn new<'a>(list: impl IntoIterator<Item = &'a str>) -> Names {
        let (signs, letters): (Vec<char>, Vec<Letter>) = load(LETTERS).into_iter().unzip();
        let code = |c: char| match alike(c) {
            c if c.is_whitespace() => SPACE_CODE,
            c => signs.iter().position(|&s| s == c).map_or(UNKNOWN_CODE, |i| i as u8 + 1),
        };
        let list: Vec<String> = list.into_iter().map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        let mut names: Vec<(Box<[u8]>, u32)> = list
            .iter()
            .enumerate()
            .map(|(i, n)| (n.chars().map(code).collect(), i as u32))
            .filter(|(n, _): &(Box<[u8]>, _)| !n.is_empty())
            .collect();
        names.sort();
        // Items with the very same name are one name. Two names that only
        // differ by a sign the font does not have cannot be told apart.
        names.dedup_by(|a, b| a.0 == b.0 && list[a.1 as usize] == list[b.1 as usize]);
        let low = signs.iter().map(|c| matches!(c, '.' | ',')).chain([false]).collect();
        Names { letters, low, names }
    }

    /// The name written on these lines. `left`: left edge of the frame that
    /// cuts long names, if there is one.
    pub fn read(&self, frame: &Frame, lines: &[TextLine], scale: f32, size: TextSize, left: Option<i32>) -> Option<NameRead> {
        let zoom = LETTERS_SCALE / scale * if size == TextSize::Full { FULL_NAME_ZOOM } else { 1.0 };
        let mut found = Vec::new();
        if let ([line], TextSize::Short) = (lines, size) {
            // The icon behind may look more like letters than the name: the
            // name itself tells which height is right.
            for line in Line::all(self, frame, line, zoom, size) {
                self.search(&[line], left.map(|left| (left, zoom)), &mut found);
            }
        } else {
            let lines: Vec<Line> = lines
                .iter()
                .filter_map(|l| Line::all(self, frame, l, zoom, size).into_iter().max_by(|a, b| a.clear.total_cmp(&b.clear)))
                .collect();
            self.search(&lines, left.map(|left| (left, zoom)), &mut found);
        }
        self.best(&found)
    }

    fn search(&self, lines: &[Line], left: Option<(i32, f32)>, found: &mut Vec<Found>) {
        let Some(first) = lines.first() else { return };
        // A name can only be cut when it starts at the edge.
        let starts_before = left.map(|(left, zoom)| (left - first.left) as f32 * zoom + 12.0);
        let mut search = Search { names: self, starts_before, lines, ends: Vec::new(), found };
        search.follow(0..self.names.len(), Path { at: 0, letters: 0, ink: 0, spaces: 0, spaced: false, line: 0, peak: 0.0, drop: 0.0 });
    }

    fn best(&self, found: &[Found]) -> Option<NameRead> {
        let best = found.iter().max_by(|a, b| a.score.total_cmp(&b.score))?;
        let index = self.names[best.names.start].1 as usize;
        // The start of the best name is not another name.
        let other = found.iter().filter(|f| !f.names.contains(&best.names.start)).map(|f| f.score).fold(0.0, f32::max);
        let lead = if best.names.len() > 1 || best.open { 0.0 } else { best.score - other };
        Some(NameRead { index, fit: best.score / best.ideal, lead, cut: best.cut, drop: best.drop })
    }
}

/// Letters of other alphabets drawn the same way: some names mix them.
fn alike(c: char) -> char {
    match c {
        'Т' => 'T',
        'С' => 'C',
        'с' => 'c',
        '’' => '\'',
        c => c,
    }
}

fn load(file: &str) -> Vec<(char, Letter)> {
    let mut letters = Vec::new();
    for block in file.split("\n= ").skip(1) {
        let mut rows = block.lines();
        let Some(sign) = rows.next().and_then(|r| r.chars().next()) else { continue };
        let rows: Vec<Vec<f32>> = rows.take(ROWS).map(|r| r.chars().map(|c| c.to_digit(36).unwrap_or(0) as f32 / 35.0).collect()).collect();
        let columns = rows[0].len();
        let picture = |shift: f32| {
            let mut p: Vec<f32> =
                rows.iter().flat_map(|r| (0..columns).map(move |x| r[x] * (1.0 - shift) + r[x.saturating_sub(1)] * shift)).collect();
            let mean = p.iter().sum::<f32>() / p.len() as f32;
            p.iter_mut().for_each(|v| *v -= mean);
            let norm = p.iter().map(|v| v * v).sum::<f32>().sqrt();
            p.iter_mut().for_each(|v| *v /= norm);
            p
        };
        letters.push((sign, Letter { ink: columns - AROUND, pictures: [picture(0.0), picture(0.5)] }));
    }
    letters
}

/// A line of text and how much each letter looks like it at each column.
struct Line {
    left: i32,
    /// How much the line looks like letters.
    clear: f32,
    /// Columns where a letter can start, and end.
    columns: usize,
    /// Last column of the area.
    right: usize,
    /// For each letter (then the unknown sign), the gain of putting it at each
    /// column: its likeness above [`NEUTRAL`], times its width.
    gains: Vec<Vec<f32>>,
    /// Gain of a letter that would end just before each column, start just
    /// after: a name does not stop in the middle of a word.
    before: Vec<f32>,
    after: Vec<f32>,
}

impl Line {
    /// The line read at each height its letters may stand on.
    fn all(names: &Names, frame: &Frame, line: &TextLine, zoom: f32, size: TextSize) -> Vec<Line> {
        let beside = if size == TextSize::Short { BESIDE_SHORT } else { BESIDE_FULL };
        let row = |v: i32| ((v - line.area.top) as f32 * zoom).round() as i32;
        // The text may stand between two rows.
        let images = [0.0, 0.5].map(|down| Image::new(frame, line.area, zoom, down));
        let bases = row(line.baseline.0)..=row(line.baseline.1);
        bases.flat_map(|base| images.iter().flatten().map(move |image| Line::new(names, image, base, line.area.left, beside))).collect()
    }

    fn new(names: &Names, image: &Image, base: i32, left: i32, beside: f32) -> Line {
        let columns = image.width - AFTER;
        let likeness = image.likeness(&names.letters, base, columns);
        let best = |x: usize| likeness.iter().map(|l| l[x]).fold(0.0, f32::max);
        let clear = (0..columns).map(|x| (best(x) - 0.8).max(0.0)).sum();

        let (mut before, mut after) = (vec![0.0f32; columns + 1], vec![0.0f32; columns + 1]);
        for (letter, likeness) in names.letters.iter().zip(&likeness) {
            // Dots and strokes are found in any picture.
            if letter.ink < 3 {
                continue;
            }
            for (x, &l) in likeness.iter().enumerate().filter(|(_, l)| **l > NEIGHBOUR) {
                let gain = (l - NEIGHBOUR) * letter.ink as f32 * beside;
                // A letter, or the word before.
                for gap in 0..=*SPACE.end() {
                    if let Some(b) = before.get_mut(x + letter.ink + 1 + gap) {
                        *b = b.max(gain);
                    }
                    if let Some(a) = x.checked_sub(gap).and_then(|x| after.get_mut(x)) {
                        *a = a.max(gain);
                    }
                }
            }
        }
        let gain = |l: &f32, ink: usize| (l.max(0.3) - NEUTRAL) * ink as f32;
        let mut gains: Vec<Vec<f32>> =
            likeness.iter().zip(&names.letters).map(|(l, letter)| l.iter().map(|l| gain(l, letter.ink)).collect()).collect();
        gains.push(vec![gain(&UNKNOWN_SIGN, UNKNOWN_WIDTH); columns]);
        Line { left, clear, columns, right: columns - BEFORE, gains, before, after }
    }
}

/// Smallest component of each pixel, at the size of the letters.
struct Image {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Image {
    /// `down`: part of a row the picture is moved up by.
    fn new(frame: &Frame, area: Rect, zoom: f32, down: f32) -> Option<Image> {
        let area = frame.to_local(area)?;
        let (w, h) = (area.width() as i32, area.height() as i32);
        let raw = |x: i32, y: i32| {
            let (x, y) = (area.left + x.clamp(0, w - 1), area.top + y.clamp(0, h - 1));
            f32::from(frame.rgb(x as u32, y as u32).into_iter().min().unwrap_or(0)) / 255.0
        };
        let at = |x: f32, y: f32| {
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy, x0, y0) = (x - x0, y - y0, x0 as i32, y0 as i32);
            (raw(x0, y0) * (1.0 - fx) + raw(x0 + 1, y0) * fx) * (1.0 - fy) + (raw(x0, y0 + 1) * (1.0 - fx) + raw(x0 + 1, y0 + 1) * fx) * fy
        };
        // Several samples a pixel when the picture gets smaller.
        let sub = (1.0 / zoom).round().max(1.0) as usize;
        let (columns, rows) = ((w as f32 * zoom).round() as usize, (h as f32 * zoom).round() as usize);
        if columns == 0 || rows == 0 {
            return None;
        }
        let width = columns + BEFORE + AFTER;
        let mut values = Vec::with_capacity(width * rows);
        for y in 0..rows {
            for x in 0..width {
                let x = x as f32 - BEFORE as f32;
                let mut sum = 0.0;
                for i in 0..sub * sub {
                    let part = |i: usize| (i as f32 + 0.5) / sub as f32;
                    sum += at((x + part(i % sub)) / zoom - 0.5, (y as f32 + down + part(i / sub)) / zoom - 0.5);
                }
                values.push(sum / (sub * sub) as f32);
            }
        }
        Some(Image { width, height: rows, values })
    }

    /// Correlation of each letter standing on row `base` with the picture, from
    /// each column on.
    fn likeness(&self, letters: &[Letter], base: i32, columns: usize) -> Vec<Vec<f32>> {
        let row = |r: usize| {
            let y = (base - ABOVE as i32 + r as i32).clamp(0, self.height as i32 - 1) as usize;
            &self.values[y * self.width..(y + 1) * self.width]
        };
        // Sums by column, to get the mean and the contrast behind a letter.
        let mut sums = vec![(0.0f32, 0.0f32); self.width];
        for r in 0..ROWS {
            for (s, v) in sums.iter_mut().zip(row(r)) {
                *s = (s.0 + v, s.1 + v * v);
            }
        }
        letters
            .iter()
            .map(|letter| {
                let width = letter.ink + AROUND;
                let mut best = vec![f32::MIN; columns];
                for picture in &letter.pictures {
                    let mut dot = vec![0.0f32; columns];
                    for (r, values) in picture.chunks_exact(width).enumerate() {
                        let row = row(r);
                        for (c, v) in values.iter().enumerate() {
                            for (d, p) in dot.iter_mut().zip(&row[c..]) {
                                *d += v * p;
                            }
                        }
                    }
                    best.iter_mut().zip(&dot).for_each(|(b, d)| *b = b.max(*d));
                }
                for (x, b) in best.iter_mut().enumerate() {
                    let (sum, squares) = sums[x..x + width].iter().fold((0.0, 0.0), |a, s| (a.0 + s.0, a.1 + s.1));
                    let contrast = (squares - sum * sum / (width * ROWS) as f32).max(0.0).sqrt();
                    *b /= contrast.max(MIN_CONTRAST);
                }
                best
            })
            .collect()
    }
}

/// A name, or several that start alike when cut.
struct Found {
    names: std::ops::Range<usize>,
    score: f32,
    ideal: f32,
    cut: bool,
    /// Cut in a letter, or whole when it may also be the start of a longer
    /// name of the list: nothing tells.
    open: bool,
    drop: f32,
}

#[derive(Clone, Copy)]
struct Path {
    /// Characters read, spaces included.
    at: usize,
    letters: usize,
    /// Columns of ink.
    ink: usize,
    spaces: usize,
    /// The last character is a space.
    spaced: bool,
    line: usize,
    /// Best score met, and the most it fell after that.
    peak: f32,
    drop: f32,
}

struct Search<'a> {
    names: &'a Names,
    lines: &'a [Line],
    starts_before: Option<f32>,
    /// For each letter of the current path, the line it is on and the best score of
    /// the text read so far when its ink ends at each column.
    ends: Vec<(usize, Vec<f32>)>,
    found: &'a mut Vec<Found>,
}

impl Search<'_> {
    /// Tries the names of a range, which all start with the current path.
    fn follow(&mut self, range: std::ops::Range<usize>, path: Path) {
        let names = &self.names.names;
        let whole = names[range.clone()].partition_point(|(n, _)| n.len() == path.at);
        let (done, mut rest) = (range.start..range.start + whole, range.start + whole..range.end);
        if path.letters > 0 && !path.spaced {
            self.finish(done, rest.clone(), path);
        }
        while !rest.is_empty() {
            let code = names[rest.start].0[path.at];
            let same = names[rest.clone()].partition_point(|(n, _)| n[path.at] <= code);
            let next = rest.start..rest.start + same;
            rest.start = next.end;
            if code == SPACE_CODE {
                let path = Path { at: path.at + 1, spaces: path.spaces + 1, spaced: true, ..path };
                self.follow(next.clone(), path);
                if path.line + 1 < self.lines.len() {
                    self.follow(next, Path { line: path.line + 1, ..path });
                }
            } else if let Some(path) = self.letter(code, path) {
                self.follow(next, path);
            }
        }
    }

    /// Adds a letter to the path. `None`: the picture says something else.
    fn letter(&mut self, code: u8, path: Path) -> Option<Path> {
        let line = &self.lines[path.line];
        let (index, ink) = match code {
            UNKNOWN_CODE => (self.names.letters.len(), UNKNOWN_WIDTH),
            c => (usize::from(c) - 1, self.names.letters[usize::from(c) - 1].ink),
        };
        if self.ends.len() <= path.letters {
            self.ends.push((0, Vec::new()));
        }
        let (previous, ends) = self.ends.split_at_mut(path.letters);
        let (on, ends) = &mut ends[0];
        *on = path.line;
        ends.clear();
        ends.resize(line.columns + 1, f32::NEG_INFINITY);
        // Where the ink of this letter ends when its picture starts at 0.
        let shift = ink + 1;
        let targets = &mut ends[shift.min(line.columns + 1)..];
        match previous.last() {
            None => targets.iter_mut().zip(&line.before).for_each(|(t, before)| *t = -before),
            // The last letter is at the end of the line above.
            Some((on, previous)) if *on != path.line => {
                let before = &self.lines[*on];
                let score = previous.iter().zip(&before.after).map(|(s, after)| s - after).fold(f32::NEG_INFINITY, f32::max);
                targets.iter_mut().zip(&line.before).for_each(|(t, before)| *t = score - before);
            }
            Some((_, previous)) => {
                // The game tucks a dot under the letter before it ("7.62").
                if !path.spaced && self.names.low[index.min(self.names.low.len() - 1)] {
                    for back in 1..=TUCKED {
                        targets.iter_mut().zip(&previous[back..]).for_each(|(t, s)| *t = t.max(*s));
                    }
                }
                for gap in if path.spaced { SPACE } else { GAP } {
                    targets.iter_mut().skip(gap).zip(previous).for_each(|(t, s)| *t = t.max(*s));
                }
            }
        }
        targets.iter_mut().zip(&line.gains[index]).for_each(|(t, g)| *t += g);
        let best = ends.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let path = Path {
            at: path.at + 1,
            letters: path.letters + 1,
            ink: path.ink + ink,
            spaced: false,
            peak: path.peak.max(best),
            drop: path.drop.max(path.peak - best),
            ..path
        };
        (best >= 0.5 * path.letters as f32 - 2.0).then_some(path)
    }

    fn finish(&mut self, done: std::ops::Range<usize>, longer: std::ops::Range<usize>, path: Path) {
        let line = &self.lines[path.line];
        let ends = &self.ends[path.letters - 1].1;
        let ideal = (1.0 - NEUTRAL) * path.ink as f32;
        // About two columns between letters, four more for a space.
        let length = (path.ink + 2 * path.letters + 4 * path.spaces + BEFORE) as f32;
        let at_the_edge = |end: usize| self.starts_before.is_some_and(|before| end as f32 - length <= before);
        if !done.is_empty() {
            let whole = ends.iter().zip(&line.after).map(|(s, after)| s - after).enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((end, score)) = whole.filter(|(_, score)| *score > 0.0) {
                // The game writes a name against the right edge: one that also
                // starts at the left edge fills the frame, whole or cut.
                let open = !longer.is_empty() && at_the_edge(end);
                self.found.push(Found { names: done, score, ideal, cut: false, open, drop: path.drop.max(path.peak - score) });
            }
        }
        if longer.is_empty() || path.letters < CUT_LETTERS {
            return;
        }
        let Some((end, &score)) = ends.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else { return };
        if end + 4 >= line.right && at_the_edge(end) && score > CUT {
            // Half a letter looks like another one: "A" cut in two, "F".
            let open = end >= line.right + BEFORE;
            self.found.push(Found { names: longer, score: score - CUT, ideal, cut: true, open, drop: path.drop });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ts_platform::Point;

    fn fixture(name: &str) -> Frame {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        Frame::load_png(&path, Point::new(0, 0)).expect("fixture")
    }

    /// The image at another size, as the game would draw it.
    pub(crate) fn resized(f: &Frame, zoom: f32) -> Frame {
        let (width, height) = ((f.width as f32 * zoom) as u32, (f.height as f32 * zoom) as u32);
        let mut bgra = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let at = |v: u32, max: u32| (((v as f32 + 0.5) / zoom - 0.5).max(0.0)).min(max as f32 - 1.0);
                let (sx, sy) = (at(x, f.width), at(y, f.height));
                let (x0, y0) = (sx as u32, sy as u32);
                let (x1, y1) = ((x0 + 1).min(f.width - 1), (y0 + 1).min(f.height - 1));
                let (fx, fy) = (sx.fract(), sy.fract());
                let [r, g, b] = std::array::from_fn(|c| {
                    let v = |x, y| f32::from(f.rgb(x, y)[c]);
                    ((v(x0, y0) * (1.0 - fx) + v(x1, y0) * fx) * (1.0 - fy) + (v(x0, y1) * (1.0 - fx) + v(x1, y1) * fx) * fy) as u8
                });
                bgra.extend([b, g, r, 255]);
            }
        }
        Frame { width, height, origin: f.origin, bgra }
    }

    fn read(names: &[&str], f: &Frame, text: Rect, scale: f32) -> Option<NameRead> {
        Names::new(names.iter().copied()).read(f, &text_lines(f, text, scale), scale, TextSize::Full, None)
    }

    const AMMO: [&str; 5] = [".45 ACP FMJ", ".45 ACP AP", ".45 ACP RIP", "9x19mm AP 6.3", ".45 ACP AP ammo pack (20 pcs)"];
    /// Inside of the tooltip of `tooltip_short.png`.
    const SHORT: Rect = Rect { left: 21, top: 12, right: 159, bottom: 62 };

    /// Just before its first letter.
    const CELL_LEFT: i32 = 38;

    #[test]
    fn reads_the_name_at_any_resolution() {
        let f = fixture("tooltip_short.png");
        for zoom in [0.75, 1.0, 1.5] {
            let area = Rect::new(
                (SHORT.left as f32 * zoom) as i32 + 1,
                (SHORT.top as f32 * zoom) as i32 + 1,
                (SHORT.right as f32 * zoom) as i32 - 1,
                (SHORT.bottom as f32 * zoom) as i32 - 1,
            );
            let r = read(&AMMO, &resized(&f, zoom), area, zoom * 4.0 / 3.0).unwrap();
            assert!(r.index == 1 && r.is_sure(), "{zoom}: {r:?}");
        }
    }

    #[test]
    fn another_name_is_never_sure() {
        let f = fixture("tooltip_short.png");
        // Close, shorter, longer: not what is written.
        for name in [".45 ACP FMJ", ".45 ACP", "ACP AP", "AP", ".45 ACP AP M", "9x19mm AP 6.3"] {
            let r = read(&[name], &f, SHORT, 4.0 / 3.0);
            assert!(!r.as_ref().is_some_and(NameRead::is_sure), "{name}: {r:?}");
        }
    }

    /// `tooltip_short.png` as in a cell: its name from the left edge, cut on
    /// the right after some columns.
    fn cell(names: &[&str], f: &Frame, right: i32) -> Option<NameRead> {
        let line = TextLine { area: Rect::new(CELL_LEFT, 27, right, 48), baseline: text_lines(f, SHORT, 4.0 / 3.0)[0].baseline };
        // The letters of a tooltip are larger than those of a cell.
        Names::new(names.iter().copied()).read(f, &[line], 4.0 / 3.0 / FULL_NAME_ZOOM, TextSize::Short, Some(CELL_LEFT))
    }

    #[test]
    fn a_name_that_may_be_cut_is_not_a_shorter_one() {
        let f = fixture("tooltip_short.png");
        for names in [
            &[".45 ACP", ".45 ACP AP"][..],
            &[".45 AC", ".45 ACP AP", ".45 ACP FMJ"],
            &[".45 ACP", ".45 ACP FMJ"],
            &[".45 ACP AP", ".45 ACP FMJ", ".45 ACP RIP", ".45 ACP Match", ".45 AP", ".45 CP"],
        ] {
            for right in (CELL_LEFT + 30..SHORT.right).step_by(2).chain([105, 120, 123]) {
                let r = cell(names, &f, right);
                assert!(!r.as_ref().is_some_and(|r| r.is_sure() && names[r.index] != ".45 ACP AP"), "{names:?} {right}: {r:?}");
            }
        }
        // Nothing longer starts the same way: the name is whole.
        assert!(cell(&[".45 ACP AP", ".45 ACP FMJ"], &f, SHORT.right).is_some_and(|r| r.index == 0 && r.is_sure()));
    }

    #[test]
    fn namesakes_are_one_name_and_look_alikes_are_not() {
        let f = fixture("tooltip_short.png");
        let sure = |names: &[&str]| read(names, &f, SHORT, 4.0 / 3.0).is_some_and(|r| r.is_sure());
        assert!(sure(&[".45 ACP AP", ".45 ACP AP"]));
        // Two signs the font does not have: nothing tells them apart.
        assert!(!sure(&[".45 ACP AP ◊", ".45 ACP AP ○"]));
    }

    #[test]
    fn every_letter_is_whole() {
        let letters = load(LETTERS);
        assert!(letters.len() >= 75, "{}", letters.len());
        for (sign, l) in &letters {
            assert!(l.pictures.iter().all(|p| p.len() == ROWS * (l.ink + AROUND)), "{sign}");
        }
        for sign in ('0'..='9').chain('A'..='Z').chain('a'..='z') {
            assert!(letters.iter().any(|(s, _)| *s == sign), "{sign}");
        }
    }
}

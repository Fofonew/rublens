//! Amount written under the cursor: a price of the offer window or of the flea
//! list.
//!
//! Windows OCR misreads the slashed zeros of the game font ("22 000" comes out
//! as "22 aaa", or "22"), and a price must be right or not read at all. The font
//! is always the same, so each digit is compared with a template instead. This
//! needs no OCR and does not depend on the language of the game.
//!
//! The digits are bright shapes, apart from each other. The spaces between the
//! groups of three digits are checked too. An underline is not a digit: it stays
//! out of the frame.

use crate::Frame;
use ts_platform::{Point, Rect};

/// Area searched around the cursor, at 1080p.
const HALF_WIDTH: f32 = 130.0;
const HALF_HEIGHT: f32 = 24.0;
/// Height of a digit, at 1080p.
const HEIGHT: (f32, f32) = (7.0, 24.0);
/// Width of a digit, as a share of its height.
const WIDTH: std::ops::RangeInclusive<f32> = 0.3..=0.9;
/// Farthest digit from the cursor, at 1080p.
const REACH: f32 = 8.0;
/// Widest gaps, as a share of the height of a digit: between two digits, then
/// between two groups.
const DIGIT_GAP: f32 = 0.38;
const GROUP_GAP: f32 = 0.8;
/// Currency signs are taller than the digits.
const SIGN_HEIGHT: f32 = 1.2;
/// Likeness needed with a template, and lead over the second one. Measured on
/// real prices, some of them scaled down to 1080p: 0.81 and 0.14 at worst.
const MIN_LIKENESS: f32 = 0.8;
const MIN_LEAD: f32 = 0.1;
/// Shifts tried on each axis, in pixels. The frame of a digit is a whole number
/// of pixels, the digit is not: on 13 pixels, half of one is enough to blur the
/// difference between a 6 and a 5.
const SHIFTS: [f32; 3] = [-0.5, 0.0, 0.5];
/// Fewest digits of an amount read with these shifts.
const ALIGNED_DIGITS: usize = 4;
/// Levels that separate the text from the background, as a share of the
/// brightest pixel. The second one separates digits that touch. Higher, thin
/// strokes break and pieces of digits look like something else.
const LEVELS: [f32; 2] = [0.5, 0.65];

/// Amount under the cursor and its frame, in desktop coordinates. `None`: no
/// amount there, or one that is not certain.
pub fn read_amount(frame: &Frame, cursor: Point, scale: f32) -> Option<(u64, Rect)> {
    let px = |v: f32| (v * scale).round() as i32;
    let area = Rect::new(cursor.x - px(HALF_WIDTH), cursor.y - px(HALF_HEIGHT), cursor.x + px(HALF_WIDTH), cursor.y + px(HALF_HEIGHT));
    let crop = frame.crop(area)?;
    let at = Point::new(cursor.x - crop.origin.x, cursor.y - crop.origin.y);
    let light = Light::new(&crop)?;
    let (value, r) = LEVELS.iter().find_map(|&level| {
        let (line, neighbours) = line_at(&light.shapes(level), at, scale)?;
        // Another digit close by: this is only a part of the amount.
        let aligned = line.len() >= ALIGNED_DIGITS;
        if neighbours.iter().any(|n| light.digit(*n, aligned).is_some()) {
            return None;
        }
        read_line(&light, &line)
    })?;
    let (x, y) = (crop.origin.x, crop.origin.y);
    Some((value, Rect::new(r.left + x, r.top + y, r.right + x, r.bottom + y)))
}

/// Number that ends the right side of an image: the count of a stack. `None`:
/// no number, or something else next to it ("40/40").
pub(crate) fn read_count(corner: &Frame, scale: f32) -> Option<u32> {
    let light = Light::new(corner)?;
    for level in LEVELS {
        let tall = |r: &Rect| (HEIGHT.0 * scale..=HEIGHT.1 * scale).contains(&(r.height() as f32));
        let mut shapes: Vec<Rect> = light.shapes(level).into_iter().filter(tall).collect();
        shapes.sort_by_key(|r| std::cmp::Reverse(r.right));
        let height = shapes.first()?.height() as f32;
        if (corner.width as i32 - shapes[0].right) as f32 > height {
            return None;
        }
        let (mut value, mut unit, mut left) = (0u32, 1u32, shapes[0].right);
        let mut touching = false;
        for r in shapes {
            if (left - r.right) as f32 > DIGIT_GAP * height {
                break;
            }
            match light.digit(r, true) {
                Some(d) => value = value.checked_add(unit.checked_mul(d as u32)?)?,
                // The bar of "0/30". The next level breaks it into small pieces.
                None if r.width() as f32 <= height => return None,
                None => {
                    touching = true;
                    break;
                }
            }
            unit = unit.checked_mul(10)?;
            left = r.left;
        }
        if !touching {
            return (value > 0).then_some(value);
        }
    }
    None
}

/// Shapes of the line under the cursor, from left to right, and the shapes a
/// bit too far on each side to be part of it.
fn line_at(shapes: &[Rect], at: Point, scale: f32) -> Option<(Vec<Rect>, Vec<Rect>)> {
    let tall = |r: &&Rect| (HEIGHT.0 * scale..=HEIGHT.1 * scale * SIGN_HEIGHT * 1.3).contains(&(r.height() as f32));
    let letters: Vec<Rect> = shapes.iter().filter(tall).copied().collect();
    // Distance to the cursor, vertical first: lines are close together.
    let gap = |low: i32, high: i32, v: i32| (low - v).max(v - high + 1).max(0);
    let distance = |r: &Rect| (gap(r.top, r.bottom, at.y), gap(r.left, r.right, at.x));
    // Only what is in reach on both axes: under the amount, the currency sign,
    // which goes lower, is the closest vertically but is far to the side.
    let in_reach = |r: &&Rect| {
        let (dy, dx) = distance(r);
        dy.max(dx) as f32 <= REACH * scale
    };
    let start = *letters.iter().filter(in_reach).min_by_key(|r| distance(r))?;
    // Same line: about the same place and height.
    let height = start.height() as i32;
    let aligned = |r: &&Rect| (r.top - start.top).abs() * 5 <= height * 2 && (r.bottom - start.bottom).abs() * 5 <= height * 2;
    let mut line: Vec<Rect> = letters.iter().filter(aligned).copied().collect();
    line.sort_by_key(|r| r.left);
    let from = line.iter().position(|r| *r == start)?;
    let near = |i: usize| ((line[i + 1].left - line[i].right) as f32) < GROUP_GAP * line[i].height().min(line[i + 1].height()) as f32;
    // Small shape at the foot of the line, between two others. The dot of
    // "EST." is partly under the bar of the T.
    let mark = |i: usize| {
        let (a, b) = (&line[i], &line[i + 1]);
        let foot = a.bottom.min(b.bottom) - height / 3;
        shapes.iter().find(|s| {
            s.left >= a.right - height / 4 && s.right <= b.left && s.top >= foot && s.bottom <= a.bottom.max(b.bottom) && s.height() >= 2
        })
    };
    // The dot of a label, against the label and away from the amount
    // ("MIN. 17 777"), starts the amount. Any other mark is a piece of a digit
    // or a decimal point: the amount would be wrong.
    let label = |i: usize| mark(i).is_some_and(|m| (m.left - line[i].right) * 4 <= height && (line[i + 1].left - m.right) * 3 >= height);
    let first = (0..from).rev().take_while(|&i| near(i) && !label(i)).last().unwrap_or(from);
    let last = (from..line.len() - 1).take_while(|&i| near(i)).last().map_or(from, |i| i + 1);
    if (first..last).any(|i| mark(i).is_some()) {
        return None;
    }
    let gap = |i: usize| line[i + 1].left - line[i].right;
    let mut neighbours = Vec::new();
    if first > 0 && !label(first - 1) && gap(first - 1) * 2 < height * 3 {
        neighbours.push(line[first - 1]);
    }
    if last + 1 < line.len() && gap(last) * 2 < height * 3 {
        neighbours.push(line[last + 1]);
    }
    Some((line[first..=last].to_vec(), neighbours))
}

/// Digits of a line, with an optional currency sign at one end.
fn read_line(light: &Light, line: &[Rect]) -> Option<(u64, Rect)> {
    let mut heights: Vec<u32> = line.iter().map(Rect::height).collect();
    heights.sort_unstable();
    let height = heights[(heights.len() - 1) / 2] as f32;
    let sign = |r: Option<&Rect>| r.is_some_and(|r| r.height() as f32 >= height * SIGN_HEIGHT);
    let line = if sign(line.last()) { &line[..line.len() - 1] } else { line };
    let line = if sign(line.first()) { &line[1..] } else { line };
    let (first, last) = (line.first()?, line.last()?);
    // A lone digit is more often a stroke of something else than a price.
    if line.len() < 2 {
        return None;
    }

    // Pieces of text look like short numbers: these get no second chance.
    let aligned = line.len() >= ALIGNED_DIGITS;
    let mut value = 0u64;
    // Digits in each group, separated by the wide gaps.
    let mut groups = vec![0];
    for (i, r) in line.iter().enumerate() {
        if i > 0 && (r.left - line[i - 1].right) as f32 > DIGIT_GAP * height {
            groups.push(0);
        }
        *groups.last_mut()? += 1;
        value = value.checked_mul(10)?.checked_add(light.digit(*r, aligned)?)?;
    }
    if groups[0] > 3 || groups[1..].iter().any(|&n| n != 3) || light.digit(*first, aligned) == Some(0) {
        return None;
    }
    let (top, bottom) = (line.iter().map(|r| r.top).min()?, line.iter().map(|r| r.bottom).max()?);
    Some((value, Rect::new(first.left, top, last.right, bottom)))
}

/// Brightness of an image, from 0 (background) to 1 (brightest pixel).
struct Light {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Light {
    /// `None` when nothing stands out.
    fn new(f: &Frame) -> Option<Light> {
        let (width, height) = (f.width as usize, f.height as usize);
        let raw: Vec<u8> =
            (0..width * height).map(|i| f.rgb((i % width) as u32, (i / width) as u32).into_iter().min().unwrap_or(0)).collect();
        let mut sorted = raw.clone();
        sorted.sort_unstable();
        let (background, brightest) = (f32::from(*sorted.get(sorted.len() / 2)?), f32::from(*sorted.last()?));
        if brightest - background < 60.0 {
            return None;
        }
        let values = raw.iter().map(|&v| ((f32::from(v) - background) / (brightest - background)).max(0.0)).collect();
        Some(Light { width, height, values })
    }

    /// Frames of the connected areas brighter than `level`.
    fn shapes(&self, level: f32) -> Vec<Rect> {
        let (w, h) = (self.width, self.height);
        let mut bright: Vec<bool> = self.values.iter().map(|&v| v > level).collect();
        let (mut found, mut stack) = (Vec::new(), Vec::new());
        for i in 0..w * h {
            if !std::mem::take(&mut bright[i]) {
                continue;
            }
            stack.push(i);
            let mut r = Rect::new(i32::MAX, i32::MAX, 0, 0);
            while let Some(p) = stack.pop() {
                let (x, y) = (p % w, p / w);
                r = Rect::new(r.left.min(x as i32), r.top.min(y as i32), r.right.max(x as i32 + 1), r.bottom.max(y as i32 + 1));
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        if std::mem::take(&mut bright[ny * w + nx]) {
                            stack.push(ny * w + nx);
                        }
                    }
                }
            }
            found.push(r);
        }
        found
    }

    /// Digit that fills `r`, if one template clearly matches.
    /// `aligned`: tries the [`SHIFTS`] too.
    fn digit(&self, r: Rect, aligned: bool) -> Option<u64> {
        if !WIDTH.contains(&(r.width() as f32 / r.height() as f32)) {
            return None;
        }
        let shifts: &[f32] = if aligned { &SHIFTS } else { &[0.0] };
        let shapes: Vec<_> = shifts.iter().flat_map(|&x| shifts.iter().map(move |&y| self.sample(r, x, y))).collect();
        let mut best = (0, f32::MIN);
        let mut second = f32::MIN;
        for (digit, rows) in DIGITS.iter().enumerate() {
            let template = template(rows);
            let likeness = shapes.iter().map(|s| correlation(s, &template)).fold(f32::MIN, f32::max);
            if likeness > best.1 {
                second = best.1;
                best = (digit as u64, likeness);
            } else {
                second = second.max(likeness);
            }
        }
        (best.1 >= MIN_LIKENESS && best.1 - second >= MIN_LEAD).then_some(best.0)
    }

    /// The shape on the grid of the templates: its height fills the grid, its
    /// proportions are kept. `dx`, `dy`: shift in pixels.
    fn sample(&self, r: Rect, dx: f32, dy: f32) -> [f32; COLS * ROWS] {
        const SUB: usize = 3;
        let height = r.height() as f32;
        let width = height * 0.8;
        let left = r.left as f32 + (r.width() as f32 - width) / 2.0 + dx;
        // One pixel more on each side for the soft edges, no further: the
        // neighbours stay out of it.
        let kept =
            Rect::new(r.left - 1, r.top - 1, r.right + 1, r.bottom + 1).intersect(&Rect::new(0, 0, self.width as i32, self.height as i32));
        let value = |x: i32, y: i32| match kept {
            Some(k) if k.contains(Point::new(x, y)) => self.values[y as usize * self.width + x as usize],
            _ => 0.0,
        };
        let step = |i: usize, s: usize| i as f32 + (s as f32 + 0.5) / SUB as f32;
        std::array::from_fn(|i| {
            let (col, row) = (i % COLS, i / COLS);
            let mut sum = 0.0;
            for s in 0..SUB * SUB {
                let x = left + step(col, s % SUB) * width / COLS as f32 - 0.5;
                let y = r.top as f32 + dy + step(row, s / SUB) * height / ROWS as f32 - 0.5;
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let (x0, y0) = (x0 as i32, y0 as i32);
                sum += (value(x0, y0) * (1.0 - fx) + value(x0 + 1, y0) * fx) * (1.0 - fy)
                    + (value(x0, y0 + 1) * (1.0 - fx) + value(x0 + 1, y0 + 1) * fx) * fy;
            }
            sum / (SUB * SUB) as f32
        })
    }
}

fn template(rows: &[&str; ROWS]) -> [f32; COLS * ROWS] {
    std::array::from_fn(|i| match rows[i / COLS].as_bytes()[i % COLS] {
        b'.' => 0.0,
        level => f32::from(level - b'0'),
    })
}

/// Likeness of two images, whatever their brightness: 1 for the same shape.
pub(crate) fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa <= 0.0 || bb <= 0.0 { 0.0 } else { ab / (aa * bb).sqrt() }
}

const COLS: usize = 10;
const ROWS: usize = 14;

/// Digits of the game font: mean of real prices, in ten levels.
#[rustfmt::skip]
const DIGITS: [[&str; ROWS]; 10] = [
    [
        ".37888873.",
        "2798888973",
        "6984238996",
        "696..49996",
        "695.179896",
        "6951498796",
        "6952795596",
        "6965972596",
        "697894.596",
        "698971.596",
        "69994..596",
        "5998434895",
        "2799888972",
        ".27888872.",
    ],
    [
        "..13773...",
        ".137994...",
        ".269994...",
        ".268894...",
        "..25794...",
        "...2794...",
        "...2794...",
        "...2794...",
        "...2794...",
        "...2794...",
        "...27941..",
        "..2489631.",
        ".15899872.",
        ".15777772.",
    ],
    [
        "268888872.",
        "4998888972",
        "2543334894",
        ".1....1795",
        "......1795",
        "......2895",
        ".....37972",
        "...148983.",
        "..269973..",
        "1489852...",
        "499741....",
        "5985333332",
        "5998888885",
        "4888888884",
    ],
    [
        "4888888885",
        "4888889995",
        "1333358972",
        "....27972.",
        "...27983..",
        "..169963..",
        "..2899983.",
        "..27778972",
        "...1113895",
        "......1695",
        ".1....1695",
        "2643334894",
        "5988888962",
        "368888872.",
    ],
    [
        ".....15751",
        "....148961",
        "....389961",
        "...2799961",
        "..15987961",
        ".148855961",
        "1388615961",
        "2797215961",
        "6985226973",
        "7988888997",
        "7888889997",
        "2333336973",
        ".....15961",
        "......4751",
    ],
    [
        "3888888883",
        "4998888872",
        "4983333321",
        "4971......",
        "4982111...",
        "498766651.",
        "4999999841",
        "2555557983",
        ".111112894",
        "......1794",
        ".1....1794",
        "2643335894",
        "3888888961",
        "268888872.",
    ],
    [
        ".157777641",
        "1589888983",
        "3896444562",
        "48721..111",
        "4872111...",
        "488666641.",
        "4899999851",
        "4886556984",
        "4872112795",
        "4871..1695",
        "4872..1695",
        "3896445884",
        "1599888862",
        ".15777762.",
    ],
    [
        "4777777872",
        "4999999993",
        "2444445993",
        "......5982",
        ".....2895.",
        ".....5982.",
        "....2795..",
        "....4982..",
        "...1895...",
        "...5982...",
        "...695....",
        "...794....",
        "...794....",
        "...684....",
    ],
    [
        ".27999972.",
        "2798888972",
        "4984224895",
        "5971..1795",
        "5971..1795",
        "3896446984",
        "1599999951",
        "2798888972",
        "5983113895",
        "5961..1695",
        "5961..1695",
        "5984334895",
        "2799889972",
        ".27888872.",
    ],
    [
        ".38999873.",
        "3798888972",
        "5983224895",
        "6961..1695",
        "696...1695",
        "6971..1695",
        "4996666895",
        "1599999995",
        ".156666895",
        "..11111695",
        ".1....1695",
        "2653335895",
        "4998889962",
        "367888872.",
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    const DIGIT_W: i32 = 10;

    /// Draws `text` on `f` with the templates themselves. A space separates two
    /// groups, `P` is a currency sign, `#` a shape that is no digit.
    fn write(f: &mut Frame, x: i32, y: i32, text: &str) {
        let mut x = x;
        for c in text.chars() {
            let mut dot = |x: i32, y: i32, level: u8| {
                let i = ((y as u32 * f.width + x as u32) * 4) as usize;
                f.bgra[i..i + 3].fill(level);
            };
            match c {
                ' ' => x += 5,
                '.' => {
                    (12..14).for_each(|dy| (0..2).for_each(|dx| dot(x + dx, y + dy, 230)));
                    x -= DIGIT_W - 2;
                }
                'P' => (-3..16).for_each(|dy| (0..8).for_each(|dx| dot(x + dx, y + dy, 230))),
                '#' => (0..14).for_each(|dy| (0..8).for_each(|dx| dot(x + dx, y + dy, 230))),
                _ => {
                    let cells = template(&DIGITS[c.to_digit(10).unwrap() as usize]);
                    for (i, v) in cells.iter().enumerate() {
                        dot(x + (i % COLS) as i32, y + (i / COLS) as i32, (v * 25.0) as u8);
                    }
                }
            }
            if c != ' ' {
                x += DIGIT_W + 2;
            }
        }
    }

    fn image() -> Frame {
        let (width, height) = (400u32, 120u32);
        Frame { width, height, origin: Point::new(1000, 500), bgra: [0, 0, 0, 255].repeat((width * height) as usize) }
    }

    fn amount(text: &str) -> Option<u64> {
        let mut f = image();
        write(&mut f, 100, 40, text);
        read_amount(&f, Point::new(1105, 547), 4.0 / 3.0).map(|r| r.0)
    }

    #[test]
    fn templates_are_told_apart() {
        for (a, one) in DIGITS.iter().enumerate() {
            for (b, other) in DIGITS.iter().enumerate().take(a) {
                let likeness = correlation(&template(one), &template(other));
                assert!(likeness < 0.95 - MIN_LEAD, "{a} and {b}: {likeness}");
            }
        }
    }

    #[test]
    fn prices() {
        assert_eq!(amount("17 777P"), Some(17_777));
        assert_eq!(amount("22 000P"), Some(22_000));
        assert_eq!(amount("1 234 568"), Some(1_234_568));
        assert_eq!(amount("905"), Some(905));
        // The label is close to the amount, but ends with a dot.
        let mut f = image();
        write(&mut f, 100, 40, "##. 26 693P");
        let read = |x| read_amount(&f, Point::new(x, 547), 4.0 / 3.0).map(|r| r.0);
        assert_eq!(read(1150), Some(26_693));
        assert_eq!(read(1105), None);
        // Spaces too wide to be sure that it is one amount.
        assert_eq!(amount("26   693"), None);
        // A decimal number is not a price.
        assert_eq!(amount("9.13"), None);
    }

    #[test]
    fn a_doubtful_price_is_not_read() {
        // A digit that is hidden or unknown, wrong groups, no number.
        for text in ["22 00#P", "2# 000P", "22 00P", "22 0000P", "2200 000P", "0 000", "00", "7", "###", "P", ""] {
            assert_eq!(amount(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_line_under_the_cursor() {
        let mut f = image();
        write(&mut f, 100, 20, "17 777P");
        (100..160).for_each(|x| f.bgra[((36 * f.width + x) * 4) as usize..][..3].fill(230)); // underline
        write(&mut f, 100, 45, "26 693P");
        let read = |x, y| read_amount(&f, Point::new(x, y), 4.0 / 3.0);
        for (x, y) in [(1102, 527), (1118, 533), (1160, 522), (1176, 527)] {
            assert_eq!(read(x, y).map(|r| r.0), Some(17_777), "{x},{y}");
        }
        let (value, r) = read(1130, 552).unwrap();
        assert_eq!(value, 26_693);
        assert!(r.top >= 1000 - 500 + 44 && r.contains(Point::new(1130, 552)), "{r:?}");
        assert_eq!(read(1300, 527), None);
        assert_eq!(read(1399, 619), None);
        assert_eq!(read(0, 0), None);
    }

    #[test]
    fn a_stack_is_counted_but_not_a_wear() {
        let corner = |text: &str| {
            let (width, height) = (80, 21);
            let mut f = Frame { width, height, origin: Point::new(0, 0), bgra: vec![20; (width * height * 4) as usize] };
            let long = text.chars().count() as i32 * (DIGIT_W + 1);
            write(&mut f, 78 - long, 4, text);
            read_count(&f, 4.0 / 3.0)
        };
        assert_eq!((corner("57"), corner("8"), corner("120")), (Some(57), Some(8), Some(120)));
        // "#" stands for the bar of "0/30".
        assert_eq!((corner("0#30"), corner("5#5"), corner("")), (None, None, None));
    }
}

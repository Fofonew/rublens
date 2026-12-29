//! What the stash holds, put together from the parts seen on screen.
//!
//! Each look gives the visible rows, numbered by the scroll bar. A row seen
//! again replaces what was known of it; the others keep what they had.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Shift tried when the numbers of the rows do not fit what is known.
const MAX_SHIFT: i32 = 2;
/// Items of a look that must be recognized to trust a shift.
const MIN_AGREED: usize = 4;
/// Fewer than one item in this many where it was: the stash was sorted.
const SORTED: usize = 4;

/// Item at a place of the stash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    /// Id of the item; `None` when its name could not be read for sure.
    pub item: Option<String>,
    pub cells: (u8, u8),
    /// Size of the stack.
    pub count: u32,
    pub found_in_raid: bool,
}

/// What one look at the screen shows. Places are (row, column).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub items: Vec<((i32, i32), Slot)>,
    /// Items under the cursor or a tooltip, with their size in cells.
    pub hidden: Vec<((i32, i32), (u8, u8))>,
    /// Cells that hold nothing, for sure.
    pub empty: Vec<(i32, i32)>,
}

/// How many of an item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Owned {
    pub total: u32,
    pub found_in_raid: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    slots: BTreeMap<(i32, i32), Slot>,
}

/// On disk: a list, the places are not text.
#[derive(Serialize, Deserialize)]
struct Stored {
    row: i32,
    col: i32,
    #[serde(flatten)]
    slot: Slot,
}

impl Serialize for Inventory {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.slots.iter().map(|(&(row, col), slot)| Stored { row, col, slot: slot.clone() }))
    }
}

impl<'de> Deserialize<'de> for Inventory {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let stored = Vec::<Stored>::deserialize(d)?;
        Ok(Inventory { slots: stored.into_iter().map(|s| ((s.row, s.col), s.slot)).collect() })
    }
}

impl Inventory {
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Items known, readable or not.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Adds a look; `false` when it teaches nothing.
    pub fn merge(&mut self, look: &Look) -> bool {
        let before = self.clone();
        let same = |shift: i32| {
            let known =
                |(at, s): &&((i32, i32), Slot)| s.item.is_some() && self.slots.get(&(at.0 + shift, at.1)).is_some_and(|k| k.item == s.item);
            look.items.iter().filter(known).count()
        };
        // The number of the first row is right to a tenth of a row, but a long
        // stash or another screen may be off by one: what is known decides.
        let exact = same(0);
        let shift = (-MAX_SHIFT..=MAX_SHIFT).max_by_key(|&s| (same(s), -s.abs())).unwrap_or(0);
        let shift = if same(shift) >= (exact * 2).max(MIN_AGREED) { shift } else { 0 };
        let agreed = same(shift);
        let compared = look
            .items
            .iter()
            .filter(|(at, s)| s.item.is_some() && self.slots.get(&(at.0 + shift, at.1)).is_some_and(|k| k.item.is_some()))
            .count();
        if compared >= 2 * SORTED && agreed * SORTED < compared {
            // Sorted, or another account: the rest moved too.
            self.slots.clear();
        }
        for &(row, col) in &look.empty {
            self.clear((row + shift, col), (1, 1));
        }
        for ((row, col), slot) in &look.items {
            let at = (row + shift, *col);
            self.clear(at, slot.cells);
            self.slots.insert(at, slot.clone());
        }
        for &((row, col), cells) in &look.hidden {
            let at = (row + shift, col);
            // Still the same item, as far as one can see.
            if self.slots.get(&at).is_none_or(|k| k.cells != cells) {
                self.clear(at, cells);
                self.slots.insert(at, Slot { item: None, cells, count: 1, found_in_raid: false });
            }
        }
        *self != before
    }

    /// Forgets the items that cover this area.
    fn clear(&mut self, (row, col): (i32, i32), (w, h): (u8, u8)) {
        // Kept when it is entirely above, below, left or right of the area.
        self.slots.retain(|&(r, c), s| {
            let (sw, sh) = (i32::from(s.cells.0), i32::from(s.cells.1));
            r + sh <= row || row + i32::from(h) <= r || c + sw <= col || col + i32::from(w) <= c
        });
    }

    /// How many of each item, by id.
    pub fn owned(&self) -> HashMap<String, Owned> {
        let mut all: HashMap<String, Owned> = HashMap::new();
        for s in self.slots.values() {
            if let Some(id) = &s.item {
                let o = all.entry(id.clone()).or_default();
                o.total += s.count;
                o.found_in_raid += if s.found_in_raid { s.count } else { 0 };
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(item: &str, count: u32) -> Slot {
        Slot { item: (!item.is_empty()).then(|| item.to_owned()), cells: (1, 1), count, found_in_raid: false }
    }

    /// Rows of one-letter items from `first`; '.' is an empty cell, '?' an
    /// item whose name is not readable, '*' an item under the cursor, ' ' a
    /// hidden cell.
    fn look(first: i32, rows: &[&str]) -> Look {
        let mut l = Look::default();
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let at = (first + r as i32, c as i32);
                match ch {
                    '.' => l.empty.push(at),
                    ' ' => {}
                    '*' => l.hidden.push((at, (1, 1))),
                    '?' => l.items.push((at, slot("", 1))),
                    ch => l.items.push((at, slot(&ch.to_string(), 1))),
                }
            }
        }
        l
    }

    fn total(i: &Inventory, id: &str) -> u32 {
        i.owned().get(id).map_or(0, |o| o.total)
    }

    #[test]
    fn scrolling_adds_rows_and_counts_nothing_twice() {
        let mut i = Inventory::default();
        assert!(i.merge(&look(0, &["abcd", "efgh", "ijkl"])));
        assert!(i.merge(&look(1, &["efgh", "ijkl", "aaaa"])));
        assert_eq!((i.len(), total(&i, "a"), total(&i, "e")), (16, 5, 1));
        assert!(!i.merge(&look(0, &["abcd", "efgh", "ijkl"])), "nothing new");
        // Never seen: rows 4 to 9 stay unknown.
        i.merge(&look(10, &["a..."]));
        assert_eq!(total(&i, "a"), 6);
    }

    #[test]
    fn an_item_taken_leaves_but_a_hidden_one_stays() {
        let mut i = Inventory::default();
        i.merge(&look(0, &["abcd", "efgh"]));
        i.merge(&look(0, &["a.cd", "e* h"]));
        assert_eq!((total(&i, "b"), total(&i, "f"), total(&i, "g")), (0, 1, 1));
        // Another item took its place, and its name is not certain.
        i.merge(&look(0, &["a.cd", "e?gh"]));
        assert_eq!((total(&i, "f"), i.len()), (0, 7));
    }

    #[test]
    fn rows_numbered_one_off_are_put_back() {
        let mut i = Inventory::default();
        i.merge(&look(20, &["abcd", "efgh", "ijkl"]));
        i.merge(&look(22, &["efgh", "ijkl", "mnop"]));
        assert_eq!((i.len(), total(&i, "e")), (16, 1));
    }

    #[test]
    fn a_sorted_stash_starts_again() {
        let mut i = Inventory::default();
        i.merge(&look(0, &["abcd", "efgh", "ijkl"]));
        i.merge(&look(5, &["mnop"]));
        i.merge(&look(0, &["ponm", "lkji", "hgfe"]));
        assert_eq!((i.len(), total(&i, "m"), total(&i, "a")), (12, 1, 0));
    }

    #[test]
    fn a_large_item_replaces_all_it_covers() {
        let mut i = Inventory::default();
        i.merge(&look(0, &["abcd", "efgh"]));
        let gun = Slot { cells: (3, 2), ..slot("gun", 1) };
        i.merge(&Look { items: vec![((0, 1), gun)], ..Look::default() });
        assert_eq!((i.len(), total(&i, "a"), total(&i, "e"), total(&i, "f")), (3, 1, 1, 0));
        // A cell of its area is empty: it left.
        i.merge(&Look { empty: vec![(1, 2)], ..Look::default() });
        assert_eq!((i.len(), total(&i, "gun")), (2, 0));
    }

    #[test]
    fn stacks_and_found_in_raid_are_counted_and_saved() {
        let mut i = Inventory::default();
        let raid = Slot { found_in_raid: true, ..slot("ps", 60) };
        i.merge(&Look { items: vec![((0, 0), raid), ((0, 1), slot("ps", 45)), ((0, 2), slot("", 1))], ..Look::default() });
        assert_eq!(i.owned()["ps"], Owned { total: 105, found_in_raid: 60 });
        assert_eq!(i.owned().len(), 1, "an unknown item counts for nothing");
        let saved: Inventory = serde_json::from_str(&serde_json::to_string(&i).unwrap()).unwrap();
        assert_eq!(saved, i);
    }
}

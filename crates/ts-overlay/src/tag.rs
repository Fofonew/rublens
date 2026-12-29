//! Small price label drawn on an item: where to sell it, and for how much.

use crate::{Color, Icon, Mark, Palette};
use ts_platform::Rect;

/// Meaning of a label, shown by its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    /// Better sold on the flea market.
    Flea,
    /// Better sold to a trader.
    Trader,
    /// No price anywhere.
    Worthless,
    /// Several items look like this one, at different prices.
    Unknown,
}

/// Frame around an item: what to do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outline {
    Sell,
    Quest,
    Hideout,
    Keep,
    /// Key of the chosen map.
    Here,
    /// Key of another map: the item is darkened.
    Elsewhere,
}

impl Outline {
    pub fn color(self, p: &Palette) -> Color {
        match self {
            Outline::Sell => p.bad,
            Outline::Quest => p.best,
            Outline::Hideout => p.uncertain,
            Outline::Keep => p.good,
            Outline::Here => p.title,
            Outline::Elsewhere => p.muted,
        }
    }

    /// Color laid over the item.
    pub fn veil(self, p: &Palette) -> Option<Color> {
        match self {
            Outline::Sell => Some(p.bad.with_alpha(0.28)),
            Outline::Elsewhere => Some(p.background.with_alpha(0.6)),
            _ => None,
        }
    }
}

/// Label of one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The item, in desktop pixels: the label sits in its bottom-left corner.
    pub cell: Rect,
    pub kind: TagKind,
    /// Where to sell ("Flea", a trader). Without a place, a price nor an icon,
    /// there is only the outline.
    pub place: String,
    pub price: String,
    /// Item worth keeping: the label is filled with the color of the mark.
    pub mark: Option<Mark>,
    /// What it is needed for.
    pub icons: Vec<Icon>,
    pub outline: Option<Outline>,
}

impl TagKind {
    pub fn color(self, p: &Palette) -> Color {
        match self {
            TagKind::Flea => p.best,
            TagKind::Trader => p.good,
            TagKind::Worthless => p.muted,
            TagKind::Unknown => p.uncertain,
        }
    }
}

/// Smallest area that holds the items of all the labels.
pub fn tags_area(tags: &[Tag]) -> Option<Rect> {
    tags.iter().map(|t| t.cell).reduce(|a, b| Rect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)))
}

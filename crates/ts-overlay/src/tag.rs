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

/// Label of one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The item, in desktop pixels: the label sits in its bottom-left corner.
    pub cell: Rect,
    pub kind: TagKind,
    /// Where to sell ("Flea", a trader).
    pub place: String,
    pub price: String,
    /// Item worth keeping: the label is filled with the color of the mark.
    pub mark: Option<Mark>,
    /// What it is needed for.
    pub icons: Vec<Icon>,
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

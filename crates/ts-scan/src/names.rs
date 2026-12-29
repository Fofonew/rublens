//! Names of the catalog, read in the font of the game.

use std::sync::Arc;

use crate::{Located, Target};
use ts_core::Catalog;
use ts_platform::Rect;
use ts_vision::{Names, TextLine, TextSize, text_lines};

/// Top part of an item frame where its short name is, and rows its letters may
/// stand on, from the top of the frame, at 1080p.
const NAME_HEIGHT: f32 = 17.0;
const BASELINE: (f32, f32) = (9.75, 12.0);
/// Columns kept around the text, at 1080p.
const MARGIN: f32 = 2.0;

pub(crate) struct ItemNames {
    catalog: Arc<Catalog>,
    short: Names,
    full: Names,
}

impl ItemNames {
    pub fn new(catalog: &Arc<Catalog>) -> ItemNames {
        let full: Vec<String> = catalog.items().iter().map(|i| i.display_name().to_string()).collect();
        ItemNames {
            short: Names::new(catalog.items().iter().map(|i| i.short_name.as_str())),
            full: Names::new(full.iter().map(String::as_str)),
            catalog: Arc::clone(catalog),
        }
    }

    pub fn is_of(&self, catalog: &Arc<Catalog>) -> bool {
        Arc::ptr_eq(&self.catalog, catalog)
    }

    /// Name of the catalog written on a located element. `None`: it is not one
    /// of them, or it is not certain.
    pub fn read(&self, found: &Located) -> Option<String> {
        let (text, scale) = (found.text_rect?, found.ui_scale);
        let px = |v: f32| (v * scale).round() as i32;
        if found.target == Target::Cell {
            let top = found.anchor.top;
            let area = Rect::new(text.left - px(MARGIN), top, text.right + px(MARGIN), top + px(NAME_HEIGHT));
            let area = area.intersect(&found.frame.rect())?;
            let line = TextLine { area, baseline: (top + px(BASELINE.0), top + px(BASELINE.1)) };
            let read = self.short.read(&found.frame, &[line], scale, TextSize::Short, Some(found.anchor.left))?;
            return read.is_sure().then(|| self.catalog.item(read.index).map(|i| i.short_name.clone()))?;
        }
        let read = self.full.read(&found.frame, &text_lines(&found.frame, text, scale), scale, TextSize::Full, None)?;
        read.is_sure().then(|| self.catalog.item(read.index).map(|i| i.display_name().to_string()))?
    }
}

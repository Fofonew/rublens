//! Locates Tarkov interface elements in a capture.
//!
//! No OCR here: we only locate the areas to read, very fast (under a
//! millisecond), from the exact interface colors sampled on 1.3.5 captures:
//! - [`tooltip`]: the hover tooltip (grey frame, black fill, full name);
//! - [`inspect`]: the inspection windows (title bar, red button);
//! - [`digits`]: the price under the cursor;
//! - [`cell`]: the grid item under the cursor and its short name;
//! - [`letters`]: a name of a known list, in the font of the game;
//! - [`traders`]: loyalty levels on the screen of a trader;
//! - [`stash`]: the visible rows of the stash, the counts of its stacks.
//!
//! The colors are grouped in [`UiTheme`]: if a patch changes them, or in HDR,
//! we adjust the theme without touching the algorithms.
//!
//! All coordinates are virtual desktop coordinates (like [`Frame::origin`]).

pub mod cell;
pub mod digits;
pub mod icon;
pub mod inspect;
pub mod letters;
pub mod signature;
pub mod stash;
pub mod theme;
pub mod tooltip;
pub mod traders;

pub use cell::{ItemCell, find_item_cell, find_item_cells};
pub use digits::read_amount;
pub use icon::{ICON_CELL_PX, IconSample};
pub use inspect::{InspectWindow, find_inspect_windows};
pub use letters::{NameRead, Names, TextLine, TextSize, text_lines};
pub use signature::signature;
pub use stash::{StashGrid, find_stash, stash_area};
pub use theme::{ColorRange, UiTheme};
pub use tooltip::{TooltipBox, find_tooltip, tooltip_over};
pub use traders::{Portrait, find_traders, traders_area};

#[doc(no_inline)]
pub use ts_capture::Frame;

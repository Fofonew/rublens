//! Scan chain, independent of the interface:
//!
//! 1. [`region`]: region to capture around the cursor, at the game's UI scale
//!    and limited to its window;
//! 2. [`pipeline`]: capture, locating the tooltip or the inspect window
//!    ([`ts_vision`]), reading the name ([`ts_ocr`]);
//! 3. [`identify`]: matching the read text against the catalogue, with a
//!    confidence level and the other candidates in case of doubt.
//!
//! [`inventory`] remembers what the stash holds from the parts seen on screen.
//! [`quests`] reads the quest under the cursor on the screens that list them.
//!
//! Everything is configurable (geometry, OCR preparation, thresholds), with
//! defaults measured on real 1.3.5 captures.

pub mod auto;
pub mod icons;
pub mod identify;
pub mod inventory;
mod names;
pub mod pipeline;
pub mod quests;
pub mod region;

pub use auto::{AutoTiming, Dwell, INSPECT_LOOKS, InspectLooks, Step, card_gone, cursor_locked, same_slot};
pub use icons::{IconPolicy, icon_candidates, only_the_number_tells, resolve_with_icons};
pub use identify::{Confidence, Identification, MatchPolicy, identify, identify_lines, identify_short};
pub use inventory::{Inventory, Look, Owned, Slot};
pub use pipeline::{Located, Reading, ScanError, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};
pub use quests::QuestRead;
pub use region::{RelRect, ScanContext, ScanGeometry};
pub use ts_vision::{IconSample, signature as text_signature};

#[cfg(windows)]
pub use pipeline::{OcrChoice, OcrMismatch, open_ocr};

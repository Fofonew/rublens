//! Full settings structure.
//!
//! Every section uses `#[serde(default)]`: a partial file, or one written by
//! an older version, loads without error, and missing fields take their
//! default value. Unknown fields (file written by a newer version) are
//! ignored.

use crate::hotkey::Hotkey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::path::PathBuf;
use ts_core::progress::MAX_TRADER_LEVEL;
use ts_core::{FeeContext, FleaReference, GameMode, Locale, Manual, NeedMode, Progress, SellRules};

/// Configuration schema version, for future migrations.
pub const SCHEMA_VERSION: u32 = 7;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub general: GeneralSettings,
    pub data: DataSettings,
    pub fees: FeeSettings,
    pub sell: SellSettings,
    pub progress: ProgressSettings,
    pub scan: ScanSettings,
    pub overlay: OverlaySettings,
    pub ammo: AmmoSettings,
    pub map: MapSettings,
    pub stash: StashSettings,
    pub price_copy: PriceCopySettings,
    pub wiki: WikiSettings,
    pub report: ReportSettings,
    pub needs: NeedSettings,
    pub update: UpdateSettings,
    pub collector: CollectorSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            schema_version: SCHEMA_VERSION,
            general: GeneralSettings::default(),
            data: DataSettings::default(),
            fees: FeeSettings::default(),
            sell: SellSettings::default(),
            progress: ProgressSettings::default(),
            scan: ScanSettings::default(),
            overlay: OverlaySettings::default(),
            ammo: AmmoSettings::default(),
            map: MapSettings::default(),
            stash: StashSettings::default(),
            price_copy: PriceCopySettings::default(),
            wiki: WikiSettings::default(),
            report: ReportSettings::default(),
            needs: NeedSettings::default(),
            update: UpdateSettings::default(),
            collector: CollectorSettings::default(),
        }
    }
}

/// Language: detected automatically or forced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageSetting {
    #[default]
    Auto,
    Fixed(Locale),
}

impl LanguageSetting {
    /// Effective language: the forced language, else the detected language, else English.
    pub fn resolve(self, detected: Option<Locale>) -> Locale {
        match self {
            LanguageSetting::Fixed(l) => l,
            LanguageSetting::Auto => detected.unwrap_or(Locale::En),
        }
    }

    /// Is this a choice made by hand that the program itself contradicts?
    pub fn contradicts(self, detected: Locale) -> bool {
        matches!(self, LanguageSetting::Fixed(l) if l != detected)
    }
}

impl Serialize for LanguageSetting {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            LanguageSetting::Auto => s.serialize_str("auto"),
            LanguageSetting::Fixed(l) => s.serialize_str(l.code()),
        }
    }
}

impl<'de> Deserialize<'de> for LanguageSetting {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.trim().eq_ignore_ascii_case("auto") {
            return Ok(LanguageSetting::Auto);
        }
        s.parse::<Locale>().map(LanguageSetting::Fixed).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// Game language: decides the item names and the OCR engine.
    pub game_language: LanguageSetting,
    /// Rublens interface language (independent of the game language).
    pub ui_language: LanguageSetting,
    pub game_mode: GameMode,
    /// Switches `game_mode` when the game reports the mode the player picked
    /// (from its logs). A manual switch holds until the game reports a mode
    /// again.
    pub follow_game_mode: bool,
    /// Folder of the game, or its `Logs` folder. Empty: found automatically.
    pub game_dir: String,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        GeneralSettings {
            game_language: LanguageSetting::Auto,
            ui_language: LanguageSetting::Auto,
            game_mode: GameMode::Regular,
            follow_game_mode: true,
            game_dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataSettings {
    /// Root of the JSON dumps (`{base_url}/{regular|pve|pvp-season}/{items|traders...}`).
    pub base_url: String,
    /// Interval between two price checks.
    pub refresh_interval_secs: u64,
    pub request_timeout_secs: u64,
    /// Root of the reference item icons (`{icons_url}/{id}-grid-image.jpg`).
    pub icons_url: String,
    /// Conditions of the raid extracts.
    pub extracts_url: String,
    /// Conditions of the extracts as the game defines them.
    pub extract_rules_url: String,
    /// Root of the quests of TarkovTracker.org, for the map.
    pub quests_url: String,
}

/// Default address of the conditions of the raid extracts.
pub const DEFAULT_EXTRACTS_URL: &str = "https://raw.githubusercontent.com/Fofonew/rublens/main/crates/ts-map/data/extracts.json";

/// Default address of the definitions of the extracts.
pub const DEFAULT_EXTRACT_RULES_URL: &str = "https://tarkovtracker.org/api/tarkov/extract-requirements";

/// Default root of the quests of the map.
pub const DEFAULT_QUESTS_URL: &str = "https://tarkovtracker.org/api/tarkov";

/// Default root of the reference item icons.
pub const DEFAULT_ICONS_URL: &str = "https://assets.tarkov.dev";

impl Default for DataSettings {
    fn default() -> Self {
        DataSettings {
            base_url: "https://json.tarkov.dev".into(),
            refresh_interval_secs: 300,
            request_timeout_secs: 30,
            icons_url: DEFAULT_ICONS_URL.into(),
            extracts_url: DEFAULT_EXTRACTS_URL.into(),
            extract_rules_url: DEFAULT_EXTRACT_RULES_URL.into(),
            quests_url: DEFAULT_QUESTS_URL.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeeSettings {
    /// Intelligence Center level (0 to 3) of the character in use, filled in
    /// by [`Settings::with_progress`]. `None` while it is not known: the
    /// flea-or-trader advice stays off meanwhile, since the fee depends on it.
    /// Set per mode in [`ModeProgress`]; only read here from files older than
    /// schema 4.
    #[serde(skip_serializing)]
    pub intel_center_level: Option<u8>,
    /// Level of the "Hideout management" skill (0 to 51) of the character in
    /// use. Like the level above, it is set per mode; only read here from
    /// files older than schema 5.
    #[serde(skip_serializing)]
    pub hideout_management_level: u8,
    /// Flea fee discount at Intelligence Center level 3, in %
    /// (30 in the game).
    pub intel_center_discount_percent: u8,
}

impl Default for FeeSettings {
    fn default() -> Self {
        FeeSettings {
            intel_center_level: None,
            hideout_management_level: 0,
            intel_center_discount_percent: ts_core::pricing::INTEL_CENTER_DISCOUNT_PERCENT,
        }
    }
}

impl From<FeeSettings> for FeeContext {
    fn from(f: FeeSettings) -> Self {
        FeeContext {
            intel_center_level: f.intel_center_level.unwrap_or(0),
            hideout_management_level: f.hideout_management_level,
            intel_center_discount_percent: f.intel_center_discount_percent,
        }
    }
}

/// Default address of the update manifest (latest release).
pub const DEFAULT_UPDATE_URL: &str = "https://github.com/Fofonew/rublens/releases/latest/download/latest.json";

/// Application updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Check for updates at startup, then regularly.
    pub check: bool,
    /// Download an update as soon as it is found, and install it at the next
    /// start. Otherwise it waits for a click. Installed copy only.
    pub auto_install: bool,
    pub interval_hours: u64,
    /// `latest.json` manifest of the latest release (HTTPS).
    pub manifest_url: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings { check: true, auto_install: true, interval_hours: 12, manifest_url: DEFAULT_UPDATE_URL.into() }
    }
}

/// Sale advice: from what point the flea is worth it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SellSettings {
    /// Flea price used: `last` (last low price), `average` (24 h average)
    /// or `lowest` (the lower of the two, cautious).
    pub flea_reference: FleaReference,
    /// The flea is advised if, after the fee, it pays at least this
    /// percentage more than the best trader...
    pub min_gain_percent: f32,
    /// ... and at least this amount more (0: no minimum).
    pub min_gain_rub: u64,
}

impl Default for SellSettings {
    fn default() -> Self {
        let r = SellRules::default();
        SellSettings { flea_reference: r.reference, min_gain_percent: r.min_gain_percent, min_gain_rub: r.min_gain_rub }
    }
}

/// Default address of the TarkovTracker API.
pub const DEFAULT_TRACKER_URL: &str = "https://api.tarkovtracker.org";

/// Progress of the player, to tell which rounds are worth keeping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressSettings {
    /// TarkovTracker API (HTTPS).
    pub tracker_url: String,
    /// Interval between two reads (the tracker asks for 60 s or more, and
    /// allows 1,000 reads a day).
    pub refresh_interval_secs: u64,
    /// Reads the levels of the traders when the game shows them. They replace
    /// the ones set by hand.
    pub read_traders: bool,
    /// Tells the tracker the objectives ticked on the raid map. Its token needs
    /// the right to write.
    pub send_objectives: bool,
    pub pvp: ModeProgress,
    pub pve: ModeProgress,
    pub season: ModeProgress,
}

impl Default for ProgressSettings {
    fn default() -> Self {
        ProgressSettings {
            tracker_url: DEFAULT_TRACKER_URL.into(),
            refresh_interval_secs: 300,
            read_traders: true,
            send_objectives: true,
            pvp: ModeProgress::default(),
            pve: ModeProgress::default(),
            season: ModeProgress::default(),
        }
    }
}

impl ProgressSettings {
    pub fn mode(&self, mode: GameMode) -> &ModeProgress {
        match mode {
            GameMode::Regular => &self.pvp,
            GameMode::Pve => &self.pve,
            GameMode::Season => &self.season,
        }
    }

    pub fn mode_mut(&mut self, mode: GameMode) -> &mut ModeProgress {
        match mode {
            GameMode::Regular => &mut self.pvp,
            GameMode::Pve => &mut self.pve,
            GameMode::Season => &mut self.season,
        }
    }
}

/// Progress in one game mode: each mode has its own character.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeProgress {
    /// TarkovTracker token. Empty: no tracker.
    pub token: Secret,
    /// Intelligence Center level set by hand (0 to 3): it wins over the tracker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intel_center_level: Option<u8>,
    /// Level of the "Hideout management" skill (0 to 51).
    pub hideout_management_level: u8,
    /// Which needs of the hideout and the quests are shown.
    pub needs: ModeNeeds,
    /// Trader levels set by hand (`prapor = 3`): they win over the tracker.
    pub traders: BTreeMap<String, u8>,
    /// Quests set by hand as completed or not, by identifier.
    pub quests: BTreeMap<String, bool>,
}

impl ModeProgress {
    pub fn manual(&self) -> Manual<'_> {
        Manual { traders: &self.traders, quests: &self.quests }
    }
}

/// A shortcut turned off is written as an empty text: left out of the file, it
/// would come back to its default value.
mod optional_hotkey {
    use super::{Deserialize, Deserializer, Hotkey, Serializer};

    pub fn serialize<S: Serializer>(hotkey: &Option<Hotkey>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hotkey.map(|h| h.to_string()).unwrap_or_default())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Hotkey>, D::Error> {
        let text = String::deserialize(d)?;
        if text.trim().is_empty() {
            return Ok(None);
        }
        text.parse().map(Some).map_err(serde::de::Error::custom)
    }
}

/// Text that must not end up in the logs.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_empty() { "(empty)" } else { "(hidden)" })
    }
}

impl Secret {
    /// The token, if it can be one of `mode`. The tracker names the mode at the
    /// start of its tokens.
    pub fn token_for(&self, mode: GameMode) -> Option<&str> {
        let valid = self.0.starts_with(Self::prefix(mode)) && self.0.bytes().all(|b| b.is_ascii_graphic());
        valid.then_some(self.0.as_str())
    }

    /// Mode a pasted token belongs to; `None` if it is not a token.
    pub fn mode_of(text: &str) -> Option<GameMode> {
        let token = Secret(text.trim().to_owned());
        GameMode::ALL.into_iter().find(|&m| token.token_for(m).is_some_and(|t| t.len() > Self::prefix(m).len()))
    }

    /// Start of the tokens of `mode`.
    pub const fn prefix(mode: GameMode) -> &'static str {
        match mode {
            GameMode::Regular => "PVP_",
            GameMode::Pve => "PVE_",
            GameMode::Season => "SZN_",
        }
    }
}

/// Most calibers the ammo chart compares at once: beyond three, their colors
/// can no longer be told apart by everyone.
pub const MAX_AMMO_CALIBERS: usize = 3;

/// Ammo chart: damage and penetration of the rounds, over the game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmmoSettings {
    /// Opens and closes the chart.
    #[serde(with = "optional_hotkey")]
    pub toggle: Option<Hotkey>,
    /// Height of the window, as a share of the game screen (0.4 to 1).
    pub size: f32,
    /// Calibers compared last time (game identifiers): the chart opens on
    /// them again. Empty: all calibers.
    pub calibers: Vec<String>,
}

impl Default for AmmoSettings {
    fn default() -> Self {
        AmmoSettings { toggle: Some(Hotkey::must("F5")), size: 0.7, calibers: Vec::new() }
    }
}

/// Default relay of the squads: the ntfy server of the project.
pub const DEFAULT_RELAY_URL: &str = "https://rublens-relay.fofow.fr";
/// The one before schema 7: 250 messages a day per address.
const OLD_RELAY_URL: &str = "https://ntfy.sh";
/// Layers shown until the player chooses.
const DEFAULT_LAYERS: [&str; 4] = ["extract_pmc", "extract_scav", "transit", "quest"];

/// Raid map: position from the screenshots, layers, squad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSettings {
    /// Shows and hides the map.
    #[serde(with = "optional_hotkey")]
    pub toggle: Option<Hotkey>,
    /// Open the map when a raid loads, close it when the raid ends.
    pub auto_open: bool,
    /// Keep the map over the other windows, the game included.
    pub on_top: bool,
    /// Frame, title bar and focus of any other window. Off: the map never takes
    /// the keyboard from the game.
    pub standard_window: bool,
    /// Alt+Tab goes from the game to the map once the shortcut has shown it.
    /// The game loses the focus for an instant.
    pub alt_tab: bool,
    /// Map shown last: the window opens on it, and the keys of the stash stand
    /// out for it. Empty: none.
    pub shown: String,
    /// Out of a raid, show every map with its quests above the map.
    pub overview: bool,
    /// Center the map on the player at each screenshot.
    pub follow: bool,
    /// Zoom in on the player when the map is centered at a screenshot.
    pub zoom: bool,
    /// Place names written on the map.
    pub place_names: bool,
    /// Line between the screenshots of the raid.
    pub path: bool,
    /// Size of the markers and of their names (0.6 to 2).
    pub marker_size: f32,
    pub marker_style: MarkerStyle,
    /// Layers shown (`extract_pmc`, `boss`...).
    pub layers: Vec<String>,
    /// Quests shown on the map or hidden by hand, by game mode (`pvp-season`)
    /// then identifier. The others follow the tracker.
    pub quests: BTreeMap<String, BTreeMap<String, bool>>,
    /// Where the window was left. `None`: another screen than the game, if
    /// there is one, else a corner of the game.
    pub window: Option<WindowPlace>,
    /// Folder of the game screenshots. Empty: found automatically.
    pub screenshots_dir: String,
    /// At the end of a raid, move its screenshots to the Recycle Bin.
    pub purge_screenshots: bool,
    pub squad: SquadSettings,
}

impl Default for MapSettings {
    fn default() -> Self {
        MapSettings {
            toggle: Some(Hotkey::must("F8")),
            auto_open: true,
            on_top: true,
            standard_window: false,
            alt_tab: false,
            shown: String::new(),
            overview: true,
            follow: true,
            zoom: true,
            place_names: true,
            path: true,
            marker_size: 1.0,
            marker_style: MarkerStyle::default(),
            layers: DEFAULT_LAYERS.map(str::to_owned).to_vec(),
            quests: BTreeMap::new(),
            window: None,
            screenshots_dir: String::new(),
            purge_screenshots: false,
            squad: SquadSettings::default(),
        }
    }
}

/// How the markers of the map are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkerStyle {
    /// Small colored shapes, one per place, with their names.
    #[default]
    Shapes,
    /// Pins with an icon. Those that are close become one, with their number.
    Icons,
}

/// Place of a window, in physical pixels of the whole desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Players who see each other on the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SquadSettings {
    /// Name the mates see.
    pub name: String,
    /// Invite code of the current squad; empty when alone.
    pub code: Secret,
    /// Random identifier of this player in the squad.
    pub member: String,
    /// ntfy server the encrypted messages go through (HTTPS).
    pub relay_url: String,
}

impl Default for SquadSettings {
    fn default() -> Self {
        SquadSettings { name: String::new(), code: Secret::default(), member: String::new(), relay_url: DEFAULT_RELAY_URL.into() }
    }
}

/// Prices on every item on screen: where to sell it, and for how much.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StashSettings {
    /// Shows and hides the prices.
    #[serde(with = "optional_hotkey")]
    pub toggle: Option<Hotkey>,
    /// Shows and hides what to keep and what to sell.
    #[serde(with = "optional_hotkey")]
    pub sort: Option<Hotkey>,
    /// Shows and hides the map of each key.
    #[serde(with = "optional_hotkey")]
    pub keys: Option<Hotkey>,
    /// Weapon parts are to sell too, not only the loot.
    pub sell_mods: bool,
    /// Remembers what the stash holds, out of raid, to count what is missing.
    pub remember: bool,
    /// Size of the labels (0.7 to 1.6; 1 fits a one-slot item).
    pub size: f32,
    /// Time between two looks at the screen while the prices are shown.
    pub refresh_ms: u64,
    /// Time between two looks at the stash to remember it.
    pub remember_ms: u64,
}

impl Default for StashSettings {
    fn default() -> Self {
        StashSettings {
            toggle: Some(Hotkey::must("F6")),
            sort: Some(Hotkey::must("Shift+F6")),
            keys: Some(Hotkey::must("Ctrl+F6")),
            sell_mods: false,
            remember: true,
            size: 1.0,
            refresh_ms: 300,
            remember_ms: 500,
        }
    }
}

/// Copy of a price just below the one under the cursor, to paste in an offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceCopySettings {
    /// The game keeps receiving this combination.
    #[serde(with = "optional_hotkey")]
    pub hotkey: Option<Hotkey>,
    /// The copied price is the first multiple of this below the price read
    /// (0: the price read).
    pub step: u64,
}

impl Default for PriceCopySettings {
    fn default() -> Self {
        PriceCopySettings { hotkey: Some(Hotkey::must("Ctrl+C")), step: 100 }
    }
}

/// What an item is needed for, by character: `off`, `always` (every quest or
/// level) or `tracker` (only what TarkovTracker says is left).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeNeeds {
    pub hideout: NeedMode,
    pub quests: NeedMode,
}

/// How the needs are shown. What is shown is set per mode in [`ModeNeeds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NeedSettings {
    /// Only read from files older than schema 5: one choice for every mode.
    #[serde(skip_serializing)]
    hideout: Option<NeedMode>,
    #[serde(skip_serializing)]
    quests: Option<NeedMode>,
    /// Icons on the item prices too, not only on the card.
    pub labels: bool,
    /// Tell on the card whether the items must be found in raid.
    pub found_in_raid: bool,
    /// "Keep" band, and one line per quest or level, for the items the tracker
    /// says are still needed.
    pub band: bool,
    /// Most lines of quests and levels under that band.
    pub lines: u8,
}

pub const NEED_LINES: std::ops::RangeInclusive<u8> = 1..=8;

impl Default for NeedSettings {
    fn default() -> Self {
        NeedSettings { hideout: None, quests: None, labels: true, found_in_raid: true, band: true, lines: 4 }
    }
}

/// Wiki page of the item under the cursor, in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WikiSettings {
    #[serde(with = "optional_hotkey")]
    pub hotkey: Option<Hotkey>,
    /// Language of the pages of the quests. `auto`: the one of the interface;
    /// English when a page is not translated.
    pub quest_language: LanguageSetting,
}

impl WikiSettings {
    /// Language of the quest pages, `interface` being the one of Rublens.
    pub fn quest_locale(&self, interface: Locale) -> Locale {
        self.quest_language.resolve(Some(interface))
    }
}

impl Default for WikiSettings {
    fn default() -> Self {
        WikiSettings { hotkey: Some(Hotkey::must("F7")), quest_language: LanguageSetting::Auto }
    }
}

/// Address of the reports service.
pub const DEFAULT_REPORT_URL: &str = "https://rublens-reports.fofow.fr";

/// Report of an item that is read wrong. Nothing is sent without a click on
/// "Send", in a window that shows all of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportSettings {
    #[serde(with = "optional_hotkey")]
    pub hotkey: Option<Hotkey>,
    /// Address of the service (`server/`), in https.
    pub url: String,
}

impl Default for ReportSettings {
    fn default() -> Self {
        ReportSettings { hotkey: Some(Hotkey::must("Shift+F7")), url: DEFAULT_REPORT_URL.into() }
    }
}

/// A scan mode and its hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanBinding {
    pub enabled: bool,
    pub hotkey: Hotkey,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanSettings {
    /// Hovering an item + key: reads the game tooltip (or, if it is not
    /// shown yet, the short name on the icon).
    pub hover: ScanBinding,
    /// Immediate read of the short name printed on the icon, without waiting
    /// for the tooltip (Shift+click by default, like RatScanner). The click
    /// is not consumed: the game receives it normally. Ignored in raid.
    pub quick: ScanBinding,
    /// Inspection window open + key: reads the title.
    pub inspect: ScanBinding,
    /// Icon under the cursor + key: visual recognition.
    pub icon: ScanBinding,
    /// Next game mode: PvP, PvE, seasonal PvP.
    #[serde(with = "optional_hotkey")]
    pub toggle_game_mode: Option<Hotkey>,
    /// Registers the hotkeys only while the game is in the foreground:
    /// F4 and co. stay usable in other applications.
    pub hotkeys_only_in_game: bool,
    /// Automatic scan on hover (no key).
    pub auto: AutoScanSettings,
    /// Settles doubtful icon-name reads by comparing item icons.
    pub icons: IconMatchSettings,
}

/// Icon comparison for doubtful short-name reads (shared names, OCR noise).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IconMatchSettings {
    pub enabled: bool,
    /// Minimum similarity of the chosen icon (-1 to 1).
    pub min_similarity: f32,
    /// Minimum lead over the next candidate.
    pub min_margin: f32,
}

impl Default for IconMatchSettings {
    fn default() -> Self {
        IconMatchSettings { enabled: true, min_similarity: 0.55, min_margin: 0.12 }
    }
}

impl Default for ScanSettings {
    fn default() -> Self {
        ScanSettings {
            hover: ScanBinding { enabled: true, hotkey: Hotkey::must("F4") },
            quick: ScanBinding { enabled: true, hotkey: Hotkey::must("Shift+MouseLeft") },
            inspect: ScanBinding { enabled: true, hotkey: Hotkey::must("Shift+F4") },
            icon: ScanBinding { enabled: true, hotkey: Hotkey::must("Ctrl+F4") },
            toggle_game_mode: Some(Hotkey::must("Ctrl+Alt+P")),
            hotkeys_only_in_game: true,
            auto: AutoScanSettings::default(),
            icons: IconMatchSettings::default(),
        }
    }
}

/// Automatic scan: when the cursor stops on an item in the game, the tooltip
/// area is read and the card shows by itself. It goes away with the tooltip.
/// The scan keys stay usable.
///
/// Nothing is read if the game is not in the foreground, in raid (cursor
/// locked at the center) or during a drag and drop. No key is simulated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoScanSettings {
    pub enabled: bool,
    /// Turns the automatic scan on or off.
    #[serde(with = "optional_hotkey")]
    pub toggle: Option<Hotkey>,
    /// Cursor rest time before the first read (ms).
    pub rest_ms: u64,
    /// New attempt while the tooltip has not appeared (ms).
    pub retry_ms: u64,
    /// Gives up if no tooltip after this rest time (ms).
    pub search_ms: u64,
    /// Checks that the tooltip is still there while the card is shown (ms):
    /// the card goes away with it, or changes if the item under the cursor
    /// changes (mouse wheel).
    pub confirm_ms: u64,
    /// Spaces the checks out after this time on the same item (ms).
    pub hold_ms: u64,
    /// Cursor position polling (ms). Read only, negligible cost.
    pub poll_ms: u64,
    /// Reads the short name printed on the icon: fastest, no tooltip needed.
    pub icon_name: bool,
    /// Reads the game tooltip: slower, but covers equipment slots and
    /// doubtful icon names.
    pub tooltip: bool,
    /// Thin loading bar on the item while it is being read.
    pub progress: bool,
    /// A card read from a tooltip alone goes away when the cursor moves this
    /// far (pixels at 1080p): the item's own frame is unknown.
    pub leave_px: u32,
    /// Reads an inspect window as soon as it opens and shows the card next to
    /// it, until it closes.
    pub inspect: bool,
}

impl Default for AutoScanSettings {
    fn default() -> Self {
        AutoScanSettings {
            enabled: false,
            toggle: Some(Hotkey::must("Ctrl+Alt+A")),
            rest_ms: 150,
            retry_ms: 100,
            search_ms: 2500,
            confirm_ms: 400,
            hold_ms: 20_000,
            poll_ms: 40,
            icon_name: true,
            tooltip: true,
            progress: true,
            leave_px: 48,
            inspect: true,
        }
    }
}

/// Fields shown in the overlay card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayFields {
    pub flea_recent: bool,
    pub avg24h: bool,
    pub change_48h: bool,
    pub best_trader: bool,
    pub per_slot: bool,
    pub flea_fee: bool,
    /// Advice: sell on the flea or to a trader.
    pub advice: bool,
    /// Rounds and ammo packs worth keeping.
    pub ammo_keep: bool,
    /// Subtitle: short name, size, mode.
    pub subtitle: bool,
    /// Price age and offline data.
    pub freshness: bool,
}

impl Default for OverlayFields {
    fn default() -> Self {
        OverlayFields {
            flea_recent: true,
            avg24h: true,
            change_48h: true,
            best_trader: true,
            per_slot: true,
            flea_fee: false,
            advice: true,
            ammo_keep: true,
            subtitle: true,
            freshness: true,
        }
    }
}

/// Longest text of a band, in characters: one line of the card.
pub const MAX_BAND_TEXT: usize = 60;

/// Band at the top of the card of a round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    pub show: bool,
    /// Empty: the text of Rublens, in its language.
    pub text: String,
}

impl Default for Band {
    fn default() -> Self {
        Band { show: true, text: String::new() }
    }
}

impl Band {
    /// The text chosen by the player, or `default`.
    pub fn text_or<'a>(&'a self, default: &'a str) -> &'a str {
        Some(self.text.trim()).filter(|t| !t.is_empty()).unwrap_or(default)
    }
}

/// What the card and the item prices say of a round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmmoCardSettings {
    /// Not on sale for the player, better than all they can buy.
    pub rare: Band,
    /// The best one on sale.
    pub best: Band,
    /// The player can buy better.
    pub skip: Band,
    /// Row: penetration, next to the best round on sale.
    pub penetration: bool,
    /// Rows around it: the round just better, and the one just worse.
    pub neighbors: bool,
    /// Row: who sells a round that is not unlocked.
    pub seller: bool,
    /// Marks on the item prices, for the bands shown.
    pub labels: bool,
}

impl Default for AmmoCardSettings {
    fn default() -> Self {
        AmmoCardSettings {
            rare: Band::default(),
            best: Band::default(),
            skip: Band::default(),
            penetration: true,
            neighbors: true,
            seller: true,
            labels: true,
        }
    }
}

/// Where the prices are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    /// Card next to the element read (tooltip, inspection window).
    #[default]
    Card,
    /// Fixed panel, placed anywhere, updated on each scan.
    Panel,
}

/// Preferred side of the card relative to the element read. If the card does
/// not fit there, the other sides are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Above,
    Below,
    Left,
    Right,
    /// Left or right, on the side with the most room, aligned at the top.
    Beside,
}

/// Card spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Fixed panel ([`DisplayMode::Panel`] mode).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSettings {
    /// Position in the game window, from 0 (left/top) to 1 (right/bottom).
    /// The panel edge closest to the screen edge is the anchor: a panel
    /// pinned to the right grows to the left.
    pub x: f32,
    pub y: f32,
    /// Locked: click-through. Unlocked: can be moved with the mouse.
    pub locked: bool,
}

impl Default for PanelSettings {
    fn default() -> Self {
        PanelSettings { x: 0.985, y: 0.1, locked: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    pub display: DisplayMode,
    /// Background opacity (0.2 to 1).
    pub opacity: f32,
    /// Display time after a scan.
    pub duration_ms: u64,
    /// Size factor applied on top of the automatic scaling.
    pub scale: f32,
    /// Hides the card when the cursor moves farther than this distance
    /// (pixels of a 1080p interface; 0 = never).
    pub hide_on_move_px: u32,
    /// Keeps the card out of screen captures, so that a read never sees it
    /// over the game's text. Turn off to see the card in screenshots and
    /// streams.
    pub hide_from_captures: bool,
    /// Display time of failure messages (nothing found, unreadable).
    pub error_duration_ms: u64,
    /// Preferred side for a tooltip.
    pub tooltip_side: Side,
    /// Preferred side for an inspection window.
    pub inspect_side: Side,
    /// Gap between the card and the element read (1080p pixels).
    pub gap_px: u32,
    /// Font (the system font if it is not installed).
    pub font_family: String,
    pub density: Density,
    pub fields: OverlayFields,
    /// Details of `fields.ammo_keep`.
    pub ammo: AmmoCardSettings,
    pub panel: PanelSettings,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        OverlaySettings {
            display: DisplayMode::Card,
            opacity: 0.94,
            duration_ms: 4000,
            scale: 1.0,
            hide_on_move_px: 180,
            hide_from_captures: true,
            error_duration_ms: 1800,
            tooltip_side: Side::Above,
            inspect_side: Side::Beside,
            gap_px: 6,
            font_family: DEFAULT_FONT.into(),
            density: Density::Comfortable,
            fields: OverlayFields::default(),
            ammo: AmmoCardSettings::default(),
            panel: PanelSettings::default(),
        }
    }
}

pub const DEFAULT_FONT: &str = "Bahnschrift";
/// Default font before schema 6.
const OLD_FONT: &str = "Segoe UI";

/// Captured area, relative to the cursor, in pixels of a 1080p interface
/// (scaled automatically to the game resolution).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionSpec {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureBinding {
    pub hotkey: Hotkey,
    pub region: RegionSpec,
}

/// Screenshot collection tool (phase 0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectorSettings {
    /// Output folder. Defaults to `captures` in the current folder.
    pub output_dir: Option<PathBuf>,
    /// Confirmation beep (useful mid-game).
    pub beep: bool,
    pub tooltip: CaptureBinding,
    pub inspect: CaptureBinding,
    pub icon: CaptureBinding,
    pub fullscreen: Hotkey,
    /// Automatic collection, without a hotkey.
    pub auto: AutoCollectSettings,
}

/// Automatic collection: the collector saves by itself the tooltips and
/// inspection windows detected while you play.
///
/// Nothing is captured if the game is not in the foreground or if the cursor
/// is hidden (in raid). No key is simulated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoCollectSettings {
    /// On by default when the collector starts (otherwise: `--auto` option).
    pub enabled: bool,
    /// Cursor polling rate (ms). Read only, negligible cost.
    pub poll_ms: u64,
    /// Cursor rest time required before a capture (ms).
    pub rest_ms: u64,
    /// New check while the cursor stays still (ms).
    pub recheck_ms: u64,
    /// Full screen at most every N seconds, only in menus (a tooltip or an
    /// inspection window was just seen) and if the screen changed.
    /// 0 = never.
    pub fullscreen_interval_secs: u64,
    /// Stops the automatic collection beyond this session size (MB).
    pub max_session_mb: u64,
}

impl Default for AutoCollectSettings {
    fn default() -> Self {
        AutoCollectSettings {
            enabled: false,
            poll_ms: 50,
            rest_ms: 450,
            recheck_ms: 1500,
            fullscreen_interval_secs: 90,
            max_session_mb: 2048,
        }
    }
}

impl Default for CollectorSettings {
    fn default() -> Self {
        CollectorSettings {
            output_dir: None,
            beep: true,
            tooltip: CaptureBinding { hotkey: Hotkey::must("F7"), region: RegionSpec { left: -300, top: -200, width: 1100, height: 400 } },
            inspect: CaptureBinding { hotkey: Hotkey::must("F8"), region: RegionSpec { left: -700, top: -300, width: 1400, height: 600 } },
            icon: CaptureBinding { hotkey: Hotkey::must("F9"), region: RegionSpec { left: -300, top: -300, width: 600, height: 600 } },
            fullscreen: Hotkey::must("F10"),
            auto: AutoCollectSettings::default(),
        }
    }
}

impl Settings {
    /// Fixes out-of-range values and returns the list of fixes, for logging.
    /// Never makes loading fail.
    pub fn validate(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        let defaults = Settings::default();

        if self.schema_version > SCHEMA_VERSION {
            warnings.push(format!("configuration written by a newer version (schema {}), unknown fields ignored", self.schema_version));
        }
        let lines = self.needs.lines.clamp(*NEED_LINES.start(), *NEED_LINES.end());
        if lines != self.needs.lines {
            warnings.push(format!("needs.lines = {} out of range, {lines} used", self.needs.lines));
            self.needs.lines = lines;
        }
        // The default font is always written: the old one was not a choice.
        if self.schema_version < 6 && self.overlay.font_family == OLD_FONT {
            self.overlay.font_family = DEFAULT_FONT.into();
        }
        // The address of the relay is always written too. A squad meets on one
        // relay: everyone moves, unless they had chosen their own.
        if self.schema_version < 7 && self.map.squad.relay_url.trim().trim_end_matches('/') == OLD_RELAY_URL {
            self.map.squad.relay_url = DEFAULT_RELAY_URL.into();
        }
        // The views of the stash came with schema 6: their keys do not take
        // over a shortcut the player chose before.
        if self.schema_version < 6 {
            for (name, theirs) in [("stash.sort", |s: &mut Settings| &mut s.stash.sort), ("stash.keys", |s| &mut s.stash.keys)]
                as [(&str, fn(&mut Settings) -> &mut Option<Hotkey>); 2]
            {
                if self.duplicate_hotkeys().iter().any(|(a, b, _)| *a == name || *b == name) {
                    *theirs(self) = None;
                }
            }
        }
        // Schema 1 always wrote `intel_center_level = 0`, set or not: 0 now
        // means "not set yet", other levels were chosen by the player.
        if self.schema_version < 2 && self.fees.intel_center_level == Some(0) {
            self.fees.intel_center_level = None;
        }
        // Before schema 3, the seasonal character was entered as the PvP one.
        let was_seasonal = self.schema_version < 3
            && self.progress.pvp.token.0.trim().starts_with(Secret::prefix(GameMode::Season))
            && self.progress.season == ModeProgress::default();
        if was_seasonal {
            self.progress.season = std::mem::take(&mut self.progress.pvp);
        }
        // Before schema 4, one level counted for every mode. The seasonal
        // character starts from nothing: its level has to be set, unless it
        // was the one entered as PvP.
        if let Some(level) = self.fees.intel_center_level.take() {
            let first = if was_seasonal { &mut self.progress.season } else { &mut self.progress.pvp };
            for mode in [first, &mut self.progress.pve] {
                mode.intel_center_level.get_or_insert(level);
            }
        }
        // Before schema 5, the skill and the needs were shared by every mode.
        let skill = std::mem::take(&mut self.fees.hideout_management_level);
        let (hideout, quests) = (self.needs.hideout.take(), self.needs.quests.take());
        if self.schema_version < 5 {
            for mode in GameMode::ALL {
                let mode = self.progress.mode_mut(mode);
                mode.hideout_management_level = skill;
                mode.needs = ModeNeeds { hideout: hideout.unwrap_or_default(), quests: quests.unwrap_or_default() };
            }
        }
        self.schema_version = SCHEMA_VERSION;

        let url = self.data.base_url.trim().trim_end_matches('/').to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("data.base_url \"{}\" must use https, default used", self.data.base_url));
            self.data.base_url = defaults.data.base_url.clone();
        } else {
            self.data.base_url = url;
        }

        clamp_u64(&mut self.data.refresh_interval_secs, 60, 86_400, "data.refresh_interval_secs", &mut warnings);
        clamp_u64(&mut self.data.request_timeout_secs, 5, 300, "data.request_timeout_secs", &mut warnings);
        self.data.extracts_url = self.data.extracts_url.trim().to_owned();
        if !self.data.extracts_url.starts_with("https://") {
            warnings.push(format!("data.extracts_url \"{}\" must use https, default used", self.data.extracts_url));
            self.data.extracts_url = DEFAULT_EXTRACTS_URL.into();
        }
        self.data.extract_rules_url = self.data.extract_rules_url.trim().to_owned();
        if !self.data.extract_rules_url.starts_with("https://") {
            warnings.push(format!("data.extract_rules_url \"{}\" must use https, default used", self.data.extract_rules_url));
            self.data.extract_rules_url = DEFAULT_EXTRACT_RULES_URL.into();
        }
        self.data.quests_url = self.data.quests_url.trim().trim_end_matches('/').to_owned();
        if !self.data.quests_url.starts_with("https://") {
            warnings.push(format!("data.quests_url \"{}\" must use https, default used", self.data.quests_url));
            self.data.quests_url = DEFAULT_QUESTS_URL.into();
        }
        let icons = self.data.icons_url.trim().trim_end_matches('/').to_owned();
        if !icons.starts_with("https://") {
            warnings.push(format!("data.icons_url \"{}\" must use https, default used", self.data.icons_url));
            self.data.icons_url = DEFAULT_ICONS_URL.into();
        } else {
            self.data.icons_url = icons;
        }
        clamp_f32(&mut self.scan.icons.min_similarity, 0.0, 1.0, "scan.icons.min_similarity", &mut warnings);
        clamp_f32(&mut self.scan.icons.min_margin, 0.0, 1.0, "scan.icons.min_margin", &mut warnings);
        clamp_u32(&mut self.scan.auto.leave_px, 16, 400, "scan.auto.leave_px", &mut warnings);
        if !self.scan.auto.icon_name && !self.scan.auto.tooltip {
            warnings.push("scan.auto reads neither the icon name nor the tooltip: tooltip enabled".into());
            self.scan.auto.tooltip = true;
        }
        clamp_u8(&mut self.fees.intel_center_discount_percent, 0, 100, "fees.intel_center_discount_percent", &mut warnings);
        clamp_f32(&mut self.sell.min_gain_percent, 0.0, 1000.0, "sell.min_gain_percent", &mut warnings);
        clamp_u64(&mut self.update.interval_hours, 1, 168, "update.interval_hours", &mut warnings);
        let url = self.update.manifest_url.trim().to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("update.manifest_url \"{}\" must use https, default used", self.update.manifest_url));
            self.update.manifest_url = DEFAULT_UPDATE_URL.into();
        } else {
            self.update.manifest_url = url;
        }
        let url = self.progress.tracker_url.trim().trim_end_matches('/').to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("progress.tracker_url \"{}\" must use https, default used", self.progress.tracker_url));
            self.progress.tracker_url = DEFAULT_TRACKER_URL.into();
        } else {
            self.progress.tracker_url = url;
        }
        clamp_u64(&mut self.progress.refresh_interval_secs, 120, 86_400, "progress.refresh_interval_secs", &mut warnings);
        let progress = &mut self.progress;
        for (name, mode) in [("pvp", &mut progress.pvp), ("pve", &mut progress.pve), ("season", &mut progress.season)] {
            mode.token.0 = mode.token.0.trim().to_owned();
            if let Some(level) = &mut mode.intel_center_level {
                clamp_u8(level, 0, 3, &format!("progress.{name}.intel_center_level"), &mut warnings);
            }
            let skill = &mut mode.hideout_management_level;
            clamp_u8(skill, 0, 51, &format!("progress.{name}.hideout_management_level"), &mut warnings);
            for (trader, level) in &mut mode.traders {
                clamp_u8(level, 1, MAX_TRADER_LEVEL, &format!("progress.{name}.traders.{trader}"), &mut warnings);
            }
        }
        clamp_u64(&mut self.sell.min_gain_rub, 0, 100_000_000, "sell.min_gain_rub", &mut warnings);
        clamp_f32(&mut self.overlay.opacity, 0.2, 1.0, "overlay.opacity", &mut warnings);
        clamp_f32(&mut self.overlay.scale, 0.5, 3.0, "overlay.scale", &mut warnings);
        clamp_u64(&mut self.overlay.duration_ms, 500, 60_000, "overlay.duration_ms", &mut warnings);
        clamp_u64(&mut self.overlay.error_duration_ms, 300, 10_000, "overlay.error_duration_ms", &mut warnings);
        let hide = self.overlay.hide_on_move_px.min(4000);
        if hide != self.overlay.hide_on_move_px {
            warnings.push(format!("overlay.hide_on_move_px corrected to {hide}"));
            self.overlay.hide_on_move_px = hide;
        }
        let gap = self.overlay.gap_px.min(200);
        if gap != self.overlay.gap_px {
            warnings.push(format!("overlay.gap_px corrected to {gap}"));
            self.overlay.gap_px = gap;
        }
        let font = self.overlay.font_family.trim();
        if font.is_empty() || font.chars().count() > 64 {
            warnings.push(format!("overlay.font_family \"{}\" is invalid, \"{DEFAULT_FONT}\" used", self.overlay.font_family));
            self.overlay.font_family = DEFAULT_FONT.into();
        } else if font.len() != self.overlay.font_family.len() {
            self.overlay.font_family = font.to_owned();
        }
        let ammo = &mut self.overlay.ammo;
        for (band, name) in [(&mut ammo.rare, "rare"), (&mut ammo.best, "best"), (&mut ammo.skip, "skip")] {
            // Not trimmed here: it would eat the spaces while they are typed.
            let text: String = band.text.chars().filter(|c| !c.is_control()).take(MAX_BAND_TEXT).collect();
            if text != band.text {
                warnings.push(format!("overlay.ammo.{name}.text cut to one line of {MAX_BAND_TEXT} characters"));
                band.text = text;
            }
        }
        clamp_f32(&mut self.overlay.panel.x, 0.0, 1.0, "overlay.panel.x", &mut warnings);
        clamp_f32(&mut self.overlay.panel.y, 0.0, 1.0, "overlay.panel.y", &mut warnings);

        clamp_f32(&mut self.ammo.size, 0.4, 1.0, "ammo.size", &mut warnings);
        let mut calibers: Vec<String> = Vec::new();
        for c in &self.ammo.calibers {
            let c = c.trim();
            if !c.is_empty() && !calibers.iter().any(|k| k == c) && calibers.len() < MAX_AMMO_CALIBERS {
                calibers.push(c.to_owned());
            }
        }
        if calibers != self.ammo.calibers {
            warnings.push(format!("ammo.calibers corrected to {calibers:?} (at most {MAX_AMMO_CALIBERS}, no duplicate)"));
            self.ammo.calibers = calibers;
        }

        let map = &mut self.map;
        clamp_f32(&mut map.marker_size, 0.6, 2.0, "map.marker_size", &mut warnings);
        let mut layers: Vec<String> = Vec::new();
        for l in map.layers.iter().map(|l| l.trim()) {
            if !l.is_empty() && !layers.iter().any(|k| k == l) {
                layers.push(l.to_owned());
            }
        }
        map.layers = layers;
        if let Some(w) = &mut map.window {
            (w.width, w.height) = (w.width.clamp(200, 16_000), w.height.clamp(200, 16_000));
        }
        map.squad.code.0 = map.squad.code.0.trim().to_owned();
        let url = map.squad.relay_url.trim().trim_end_matches('/').to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("map.squad.relay_url \"{}\" must use https, default used", map.squad.relay_url));
            map.squad.relay_url = DEFAULT_RELAY_URL.into();
        } else {
            map.squad.relay_url = url;
        }

        let url = self.report.url.trim().trim_end_matches('/').to_owned();
        if url.is_empty() || url.starts_with("https://") {
            self.report.url = url;
        } else {
            warnings.push(format!("report.url \"{}\" must use https, default used", self.report.url));
            self.report.url = DEFAULT_REPORT_URL.into();
        }

        clamp_f32(&mut self.stash.size, 0.7, 1.6, "stash.size", &mut warnings);
        clamp_u64(&mut self.stash.refresh_ms, 100, 5000, "stash.refresh_ms", &mut warnings);
        clamp_u64(&mut self.stash.remember_ms, 200, 10_000, "stash.remember_ms", &mut warnings);
        clamp_u64(&mut self.price_copy.step, 0, 100_000, "price_copy.step", &mut warnings);

        let a = &mut self.scan.auto;
        clamp_u64(&mut a.poll_ms, 10, 500, "scan.auto.poll_ms", &mut warnings);
        clamp_u64(&mut a.rest_ms, 0, 5000, "scan.auto.rest_ms", &mut warnings);
        clamp_u64(&mut a.retry_ms, 30, 2000, "scan.auto.retry_ms", &mut warnings);
        clamp_u64(&mut a.search_ms, 200, 30_000, "scan.auto.search_ms", &mut warnings);
        clamp_u64(&mut a.confirm_ms, 100, 5000, "scan.auto.confirm_ms", &mut warnings);
        clamp_u64(&mut a.hold_ms, 1000, 600_000, "scan.auto.hold_ms", &mut warnings);

        for (name, binding) in [
            ("collector.tooltip", &mut self.collector.tooltip),
            ("collector.inspect", &mut self.collector.inspect),
            ("collector.icon", &mut self.collector.icon),
        ] {
            let r = &mut binding.region;
            let (w, h) = (r.width, r.height);
            r.width = w.clamp(16, 8000);
            r.height = h.clamp(16, 8000);
            if (w, h) != (r.width, r.height) {
                warnings.push(format!("{name}.region corrected to {}x{}", r.width, r.height));
            }
        }

        let auto = &mut self.collector.auto;
        clamp_u64(&mut auto.poll_ms, 10, 1000, "collector.auto.poll_ms", &mut warnings);
        clamp_u64(&mut auto.rest_ms, 100, 10_000, "collector.auto.rest_ms", &mut warnings);
        clamp_u64(&mut auto.recheck_ms, 250, 60_000, "collector.auto.recheck_ms", &mut warnings);
        if auto.fullscreen_interval_secs != 0 {
            clamp_u64(&mut auto.fullscreen_interval_secs, 10, 86_400, "collector.auto.fullscreen_interval_secs", &mut warnings);
        }
        clamp_u64(&mut auto.max_session_mb, 10, 1_000_000, "collector.auto.max_session_mb", &mut warnings);

        warnings.extend(self.duplicate_hotkeys().into_iter().map(|(a, b, hk)| format!("hotkey {hk} used by both {a} and {b}")));
        warnings
    }

    /// Pairs of active settings that use the same hotkey (within the same
    /// tool).
    pub fn duplicate_hotkeys(&self) -> Vec<(&'static str, &'static str, Hotkey)> {
        let scan: Vec<(&'static str, Hotkey)> = [
            ("scan.hover", self.scan.hover.enabled.then_some(self.scan.hover.hotkey)),
            ("scan.quick", self.scan.quick.enabled.then_some(self.scan.quick.hotkey)),
            ("scan.inspect", self.scan.inspect.enabled.then_some(self.scan.inspect.hotkey)),
            ("scan.icon", self.scan.icon.enabled.then_some(self.scan.icon.hotkey)),
            ("scan.toggle_game_mode", self.scan.toggle_game_mode),
            ("scan.auto.toggle", self.scan.auto.toggle),
            ("ammo.toggle", self.ammo.toggle),
            ("map.toggle", self.map.toggle),
            ("stash.toggle", self.stash.toggle),
            ("stash.sort", self.stash.sort),
            ("stash.keys", self.stash.keys),
            ("price_copy.hotkey", self.price_copy.hotkey),
            ("wiki.hotkey", self.wiki.hotkey),
            ("report.hotkey", self.report.hotkey),
        ]
        .into_iter()
        .filter_map(|(n, h)| h.map(|h| (n, h)))
        .collect();
        let collector: Vec<(&'static str, Hotkey)> = vec![
            ("collector.tooltip", self.collector.tooltip.hotkey),
            ("collector.inspect", self.collector.inspect.hotkey),
            ("collector.icon", self.collector.icon.hotkey),
            ("collector.fullscreen", self.collector.fullscreen),
        ];
        let mut dups = Vec::new();
        for group in [scan, collector] {
            for i in 0..group.len() {
                for j in i + 1..group.len() {
                    if group[i].1 == group[j].1 {
                        dups.push((group[i].0, group[j].0, group[i].1));
                    }
                }
            }
        }
        dups
    }

    /// The flea-or-trader advice needs the Intelligence Center level.
    pub fn advice_available(&self) -> bool {
        self.fees.intel_center_level.is_some()
    }

    /// What is set for the character of the current mode.
    pub fn character(&self) -> &ModeProgress {
        self.progress.mode(self.general.game_mode)
    }

    /// These settings, with the skill and the Intelligence Center level of the
    /// current mode: the latter set by hand, else read by the tracker. The result is for use, not for
    /// saving.
    pub fn with_progress(&self, progress: Option<&Progress>) -> Settings {
        let mut s = self.clone();
        let by_hand = self.character().intel_center_level;
        s.fees.hideout_management_level = self.character().hideout_management_level;
        s.fees.intel_center_level = by_hand.or(progress.and_then(|p| p.intel_center_level));
        s
    }

    /// Rows to show: the advice needs the Intelligence Center level.
    pub fn effective_fields(&self) -> OverlayFields {
        OverlayFields { advice: self.overlay.fields.advice && self.advice_available(), ..self.overlay.fields }
    }

    pub fn fee_context(&self) -> FeeContext {
        self.fees.into()
    }

    /// Fees and thresholds of the sale advice.
    pub fn sell_rules(&self) -> SellRules {
        SellRules {
            fees: self.fee_context(),
            reference: self.sell.flea_reference,
            min_gain_percent: self.sell.min_gain_percent,
            min_gain_rub: self.sell.min_gain_rub,
        }
    }
}

fn clamp_u64(v: &mut u64, min: u64, max: u64, name: &str, w: &mut Vec<String>) {
    let c = (*v).clamp(min, max);
    if c != *v {
        w.push(format!("{name} = {} out of range [{min}, {max}], corrected to {c}", *v));
        *v = c;
    }
}

fn clamp_u32(v: &mut u32, min: u32, max: u32, name: &str, w: &mut Vec<String>) {
    let mut wide = u64::from(*v);
    clamp_u64(&mut wide, u64::from(min), u64::from(max), name, w);
    *v = wide as u32;
}

fn clamp_u8(v: &mut u8, min: u8, max: u8, name: &str, w: &mut Vec<String>) {
    let c = (*v).clamp(min, max);
    if c != *v {
        w.push(format!("{name} = {} out of range [{min}, {max}], corrected to {c}", *v));
        *v = c;
    }
}

fn clamp_f32(v: &mut f32, min: f32, max: f32, name: &str, w: &mut Vec<String>) {
    let c = if v.is_finite() { v.clamp(min, max) } else { max };
    if c != *v {
        w.push(format!("{name} = {} out of range [{min}, {max}], corrected to {c}", *v));
        *v = c;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let s = Settings::default();
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let s: Settings = toml::from_str(
            r#"
            [general]
            game_language = "fr"
            game_mode = "pve"
            [fees]
            intel_center_level = 3
            "#,
        )
        .unwrap();
        assert_eq!(s.general.game_language, LanguageSetting::Fixed(Locale::Fr));
        assert_eq!(s.general.game_mode, GameMode::Pve);
        assert_eq!(s.fees.intel_center_level, Some(3));
        assert_eq!(s.data, DataSettings::default());
        assert_eq!(s.scan, ScanSettings::default());
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let s: Settings = toml::from_str("future_section = 1\n[general]\nnew_thing = true\n").unwrap();
        assert_eq!(s.general, GeneralSettings::default());
    }

    #[test]
    fn invalid_language_is_an_error() {
        let chosen = LanguageSetting::Fixed(Locale::Fr);
        assert!(chosen.contradicts(Locale::En) && !chosen.contradicts(Locale::Fr));
        assert!(!LanguageSetting::Auto.contradicts(Locale::En));
        assert!(toml::from_str::<Settings>("[general]\ngame_language = \"klingon\"\n").is_err());
    }

    #[test]
    fn validation_clamps_and_reports() {
        let mut s = Settings::default();
        s.data.refresh_interval_secs = 1;
        s.data.base_url = "http://insecure".into();
        s.overlay.opacity = 7.0;
        s.progress.pve.intel_center_level = Some(9);
        let w = s.validate();
        assert_eq!(s.data.refresh_interval_secs, 60);
        assert_eq!(s.data.base_url, "https://json.tarkov.dev");
        assert_eq!(s.overlay.opacity, 1.0);
        assert_eq!(s.progress.pve.intel_center_level, Some(3));
        assert_eq!(w.len(), 4, "{w:?}");
        // A valid configuration produces no warning.
        assert!(Settings::default().validate().is_empty());
    }

    #[test]
    fn duplicate_hotkeys_are_detected() {
        let mut s = Settings::default();
        s.scan.icon.hotkey = s.scan.hover.hotkey;
        assert_eq!(s.duplicate_hotkeys().len(), 1);
        s.scan.icon.enabled = false;
        assert!(s.duplicate_hotkeys().is_empty());
    }

    #[test]
    fn price_copy_settings_are_bounded() {
        let mut s: Settings = toml::from_str("[price_copy]\nstep = 5000000\n").unwrap();
        assert_eq!(s.price_copy.hotkey.unwrap().to_string(), "Ctrl+C");
        assert_eq!(s.validate().len(), 1);
        assert_eq!(s.price_copy.step, 100_000);
        s.price_copy.hotkey = s.stash.toggle;
        assert_eq!(s.duplicate_hotkeys()[0].1, "price_copy.hotkey");
    }

    #[test]
    fn stash_price_settings_are_bounded() {
        let mut s: Settings = toml::from_str("[stash]\nsize = 9.0\nrefresh_ms = 1\n").unwrap();
        assert_eq!(s.stash.toggle.unwrap().to_string(), "F6");
        assert_eq!(s.validate().len(), 2);
        assert_eq!((s.stash.size, s.stash.refresh_ms), (1.6, 100));
        assert!(Settings::default().duplicate_hotkeys().is_empty());
        s.stash.toggle = s.ammo.toggle;
        assert_eq!(s.duplicate_hotkeys()[0].1, "stash.toggle");
    }

    #[test]
    fn wiki_shortcut() {
        let mut s: Settings = toml::from_str("").unwrap();
        assert_eq!(s.wiki.hotkey.unwrap().to_string(), "F7");
        assert_eq!(s.wiki.quest_locale(Locale::Fr), Locale::Fr, "the language of the interface");
        s.wiki.quest_language = LanguageSetting::Fixed(Locale::En);
        assert_eq!(s.wiki.quest_locale(Locale::Fr), Locale::En);
        s.wiki.hotkey = s.stash.toggle;
        assert_eq!(s.duplicate_hotkeys()[0].1, "wiki.hotkey");
    }

    #[test]
    fn reports_go_to_an_https_address() {
        let mut s: Settings = toml::from_str("[report]\nurl = \" https://reports.test/ \"\n").unwrap();
        assert_eq!(s.report.hotkey.unwrap().to_string(), "Shift+F7");
        assert!(s.validate().is_empty());
        assert_eq!(s.report.url, "https://reports.test");
        s.report.url = "http://reports.test".into();
        assert!(s.validate()[0].contains("report.url"));
        assert_eq!(s.report.url, DEFAULT_REPORT_URL);
    }

    #[test]
    fn a_shortcut_turned_off_stays_off() {
        let mut s = Settings::default();
        (s.map.toggle, s.ammo.toggle, s.scan.toggle_game_mode) = (None, None, None);
        let text = toml::to_string(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
    }

    #[test]
    fn map_settings_are_checked() {
        let mut s: Settings = toml::from_str(
            "[map]\nmarker_size = 9.0\nlayers = [\"boss\", \" boss \", \"\"]\nwindow = { x = -5, y = 3, width = 1, height = 700 }\n\
             [map.squad]\ncode = \" AAAA \"\nrelay_url = \"http://relay\"\n",
        )
        .unwrap();
        assert_eq!(s.map.toggle.unwrap().to_string(), "F8");
        assert!(s.validate().iter().any(|w| w.contains("relay_url")));
        assert_eq!((s.map.marker_size, s.map.layers.as_slice()), (2.0, &["boss".to_owned()][..]));
        assert_eq!(s.map.window, Some(WindowPlace { x: -5, y: 3, width: 200, height: 700 }));
        assert_eq!((s.map.squad.code.0.as_str(), s.map.squad.relay_url.as_str()), ("AAAA", DEFAULT_RELAY_URL));
        assert!(!format!("{s:?}").contains("AAAA"), "the code stays out of the logs");
        // The defaults, an unset window included, survive the file.
        let text = toml::to_string(&Settings::default()).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), Settings::default());
    }

    #[test]
    fn ammo_chart_settings_are_bounded() {
        let mut s: Settings = toml::from_str("[ammo]\nsize = 9.0\ncalibers = [\"a\", \" a \", \"b\", \"\", \"c\", \"d\"]\n").unwrap();
        assert_eq!(s.ammo.toggle.unwrap().to_string(), "F5");
        assert_eq!(s.validate().len(), 2);
        assert_eq!(s.ammo.size, 1.0);
        assert_eq!(s.ammo.calibers, ["a", "b", "c"]);
        assert!(s.validate().is_empty(), "stable once corrected");
        // Same key as the scan: reported.
        s.ammo.toggle = Some(s.scan.hover.hotkey);
        assert_eq!(s.duplicate_hotkeys()[0].1, "ammo.toggle");
    }

    #[test]
    fn display_settings_in_toml() {
        let s: Settings = toml::from_str(
            r#"
            [overlay]
            display = "panel"
            tooltip_side = "right"
            inspect_side = "beside"
            density = "compact"
            font_family = "  Bahnschrift "
            [overlay.panel]
            x = 1.7
            locked = false
            [scan.auto]
            enabled = true
            rest_ms = 99999
            "#,
        )
        .unwrap();
        assert_eq!(s.overlay.display, DisplayMode::Panel);
        assert_eq!(s.overlay.tooltip_side, Side::Right);
        assert_eq!(s.overlay.density, Density::Compact);
        assert!(!s.overlay.panel.locked);
        assert!(s.scan.auto.enabled);
        let mut s = s;
        let w = s.validate();
        assert_eq!(s.overlay.font_family, "Bahnschrift");
        assert_eq!(s.overlay.panel.x, 1.0);
        assert_eq!(s.scan.auto.rest_ms, 5000);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(toml::from_str::<Settings>("[overlay]\ntooltip_side = \"diagonal\"\n").is_err());
    }

    #[test]
    fn sell_settings_in_toml() {
        let s: Settings = toml::from_str(
            r#"
            [fees]
            intel_center_level = 3
            [sell]
            flea_reference = "lowest"
            min_gain_percent = 25
            min_gain_rub = 5000
            "#,
        )
        .unwrap();
        let r = s.sell_rules();
        assert_eq!(r.reference, FleaReference::Lowest);
        assert_eq!(r.min_gain_percent, 25.0);
        assert_eq!(r.min_gain_rub, 5000);
        assert_eq!(r.fees.intel_center_level, 3);
        assert_eq!(r.fees.intel_center_discount_percent, 30, "default game value");
        assert!(s.overlay.fields.advice);

        let mut bad = s.clone();
        bad.sell.min_gain_percent = f32::NAN;
        bad.fees.intel_center_discount_percent = 250;
        assert_eq!(bad.validate().len(), 2);
        assert_eq!(bad.fees.intel_center_discount_percent, 100);
    }

    #[test]
    fn the_advice_waits_for_the_intelligence_center_level() {
        let mut fresh = Settings::default();
        assert!(fresh.validate().is_empty());
        assert!(!fresh.advice_available());
        let text = toml::to_string(&fresh).unwrap();
        assert!(!text.contains("intel_center_level"), "an unset level is not written");

        // Schema 1 wrote the old default 0 whether the player set it or not.
        let mut old: Settings = toml::from_str("schema_version = 1\n[fees]\nintel_center_level = 0").unwrap();
        old.validate();
        let old = old.with_progress(None);
        assert_eq!(old.fees.intel_center_level, None);
        // A level the player chose is kept.
        let mut chosen: Settings = toml::from_str("schema_version = 1\n[fees]\nintel_center_level = 2").unwrap();
        chosen.validate();
        let chosen = chosen.with_progress(None);
        assert_eq!(chosen.fees.intel_center_level, Some(2));
        assert!(chosen.advice_available());
        assert!(chosen.effective_fields().advice);
        assert!(!old.effective_fields().advice, "no advice until the level is set");
        // From schema 2 on, 0 is a real level.
        let mut zero: Settings = toml::from_str("schema_version = 2\n[fees]\nintel_center_level = 0").unwrap();
        zero.validate();
        assert_eq!(zero.with_progress(None).fees.intel_center_level, Some(0));
    }

    #[test]
    fn each_mode_has_its_intelligence_center_level() {
        // The single level of the old files goes to the two characters it was
        // set for. The seasonal one starts from nothing.
        let mut s: Settings =
            toml::from_str("schema_version = 3\n[fees]\nintel_center_level = 2\n[progress.pve]\nintel_center_level = 1").unwrap();
        assert!(s.validate().is_empty());
        let level = |s: &Settings, mode| {
            let mut s = s.clone();
            s.general.game_mode = mode;
            s.with_progress(None).fees.intel_center_level
        };
        assert_eq!(GameMode::ALL.map(|m| level(&s, m)), [Some(2), Some(1), None]);
        // The seasonal character entered as the PvP one keeps its level.
        let mut old: Settings =
            toml::from_str("schema_version = 2\n[fees]\nintel_center_level = 2\n[progress.pvp]\ntoken = \"SZN_abc\"").unwrap();
        old.validate();
        assert_eq!(GameMode::ALL.map(|m| level(&old, m)), [None, Some(2), Some(2)]);
        // Written with the mode, and read back the same.
        s.progress.season.intel_center_level = Some(0);
        let mut back: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert!(back.validate().is_empty());
        assert_eq!(back, s);
        assert_eq!(GameMode::ALL.map(|m| level(&back, m)), [Some(2), Some(1), Some(0)]);
        // What the tracker adds is not saved.
        let tracker = Progress { intel_center_level: Some(3), ..Progress::default() };
        let used = Settings::default().with_progress(Some(&tracker));
        assert!(!toml::to_string(&used).unwrap().contains("intel_center_level"));
    }

    #[test]
    fn progress_is_validated_and_the_token_stays_out_of_the_logs() {
        let mut s: Settings = toml::from_str(
            "[progress]\ntracker_url = \"http://x\"\nrefresh_interval_secs = 1\n[progress.pvp]\ntoken = \" PVP_abc \"\ntraders = { prapor = 9, jaeger = 0, skier = 2 }",
        )
        .unwrap();
        assert_eq!(s.validate().len(), 4);
        assert_eq!((s.progress.tracker_url.as_str(), s.progress.refresh_interval_secs), (DEFAULT_TRACKER_URL, 120));
        let pvp = s.progress.mode(GameMode::Regular);
        assert_eq!(pvp.traders.values().copied().collect::<Vec<_>>(), [1, 4, 2]);
        assert_eq!(pvp.token.token_for(GameMode::Regular), Some("PVP_abc"));
        assert_eq!(pvp.token.token_for(GameMode::Pve), None);
        assert_eq!(Secret("PVP_a\r\nX: y".into()).token_for(GameMode::Regular), None);
        assert_eq!(["PVP_a", " PVE_a\n", "SZN_a"].map(Secret::mode_of), GameMode::ALL.map(Some));
        assert_eq!(["", "PVP_", "abc", "PVP_a b"].map(Secret::mode_of), [None; 4]);
        assert!(!format!("{s:?}").contains("PVP_abc"));
        let back: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn the_seasonal_character_has_its_own_progress() {
        let read = |schema: u32, token: &str| {
            let mut s: Settings =
                toml::from_str(&format!("schema_version = {schema}\n[progress.pvp]\ntoken = \"{token}\"\ntraders = {{ prapor = 2 }}"))
                    .unwrap();
            s.validate();
            s
        };
        // It used to be entered as the PvP one: moved once, corrections included.
        let s = read(2, "SZN_abc");
        assert_eq!(s.progress.pvp, ModeProgress::default());
        assert_eq!(s.progress.season.token.token_for(GameMode::Season), Some("SZN_abc"));
        assert_eq!(s.progress.season.traders["prapor"], 2);
        assert_eq!(read(2, "PVP_abc").progress.season, ModeProgress::default());
        // Later, a token pasted in the wrong mode is refused, not moved.
        let s = read(3, "SZN_abc");
        assert_eq!(s.progress.season, ModeProgress::default());
        assert_eq!(s.progress.pvp.token.token_for(GameMode::Regular), None);

        let mut s: Settings = toml::from_str("[general]\ngame_mode = \"season\"\n[progress.season]\ntraders = { prapor = 9 }").unwrap();
        assert_eq!(s.validate().len(), 1);
        assert_eq!((s.general.game_mode, s.progress.season.traders["prapor"]), (GameMode::Season, 4));
    }

    #[test]
    fn each_mode_has_its_skill_and_its_needs() {
        // The shared choices of the old files go to every character.
        let old =
            "schema_version = 4\n[fees]\nhideout_management_level = 12\n[needs]\nhideout = \"off\"\nquests = \"always\"\nlabels = false";
        let mut s: Settings = toml::from_str(old).unwrap();
        assert!(s.validate().is_empty());
        let shared = ModeNeeds { hideout: NeedMode::Off, quests: NeedMode::Always };
        assert!(GameMode::ALL.iter().all(|&m| s.progress.mode(m).needs == shared && !s.needs.labels));
        // Then each mode has its own, kept across a save.
        s.progress.season.needs.hideout = NeedMode::Always;
        s.progress.season.hideout_management_level = 3;
        let mut back: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert!(back.validate().is_empty());
        assert_eq!(back, s);
        assert_eq!((back.character().needs, back.with_progress(None).fees.hideout_management_level), (shared, 12));
        back.general.game_mode = GameMode::Season;
        assert_eq!((back.character().needs.hideout, back.with_progress(None).fees.hideout_management_level), (NeedMode::Always, 3));
        back.progress.season.hideout_management_level = 90;
        assert_eq!(back.validate().len(), 1);
    }

    #[test]
    fn the_level_set_by_hand_wins_over_the_tracker() {
        let tracker = Progress { intel_center_level: Some(2), ..Progress::default() };
        let mut s = Settings::default();
        assert_eq!(s.with_progress(None).fees.intel_center_level, None);
        assert_eq!(s.with_progress(Some(&tracker)).fees.intel_center_level, Some(2));
        s.progress.pvp.intel_center_level = Some(3);
        assert_eq!(s.with_progress(Some(&tracker)).fees.intel_center_level, Some(3));
    }

    #[test]
    fn auto_scan_always_reads_something() {
        let mut s = Settings::default();
        assert!(s.scan.auto.icon_name && s.scan.auto.tooltip && s.scan.auto.progress);
        s.scan.auto.icon_name = false;
        s.scan.auto.tooltip = false;
        s.data.icons_url = "http://example.com".into();
        s.data.extracts_url = "file:///x".into();
        s.data.extract_rules_url = "http://x".into();
        s.data.quests_url = "http://x".into();
        let warnings = s.validate();
        assert_eq!(s.data.extracts_url, DEFAULT_EXTRACTS_URL);
        assert_eq!(s.data.extract_rules_url, DEFAULT_EXTRACT_RULES_URL);
        assert_eq!(s.data.quests_url, DEFAULT_QUESTS_URL);
        assert_eq!(warnings.len(), 5, "{warnings:?}");
        assert!(s.scan.auto.tooltip);
        assert_eq!(s.data.icons_url, DEFAULT_ICONS_URL);
    }

    #[test]
    fn update_url_must_be_https() {
        let mut s = Settings::default();
        assert!(s.update.check);
        s.update.manifest_url = "http://example.com/latest.json".into();
        s.update.interval_hours = 0;
        let w = s.validate();
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!(s.update.manifest_url, DEFAULT_UPDATE_URL);
        assert_eq!(s.update.interval_hours, 1);
    }

    #[test]
    fn a_band_text_stays_on_one_line() {
        let mut s = Settings::default();
        assert_eq!(s.overlay.ammo.rare.text_or("Keep"), "Keep");
        s.overlay.ammo.rare.text = "  ".into();
        s.overlay.ammo.best.text = "Mine ".into();
        assert!(s.validate().is_empty());
        assert_eq!((s.overlay.ammo.rare.text_or("Keep"), s.overlay.ammo.best.text_or("Keep")), ("Keep", "Mine"));
        s.overlay.ammo.skip.text = format!("no\n{}", "é".repeat(200));
        assert_eq!(s.validate().len(), 1);
        assert_eq!(s.overlay.ammo.skip.text.chars().count(), MAX_BAND_TEXT);
        assert!(!s.overlay.ammo.skip.text.contains('\n'));
    }

    #[test]
    fn empty_font_falls_back() {
        let mut s = Settings::default();
        s.overlay.font_family = "   ".into();
        assert_eq!(s.validate().len(), 1);
        assert_eq!(s.overlay.font_family, DEFAULT_FONT);
    }

    #[test]
    fn language_resolution() {
        assert_eq!(LanguageSetting::Auto.resolve(Some(Locale::Fr)), Locale::Fr);
        assert_eq!(LanguageSetting::Auto.resolve(None), Locale::En);
        assert_eq!(LanguageSetting::Fixed(Locale::Ru).resolve(Some(Locale::Fr)), Locale::Ru);
    }

    #[test]
    fn the_old_default_font_becomes_the_new_one_once() {
        let font = |schema: u32, font: &str| {
            let mut s: Settings = toml::from_str(&format!("schema_version = {schema}\n[overlay]\nfont_family = \"{font}\"")).unwrap();
            s.validate();
            s.overlay.font_family
        };
        assert_eq!(font(5, "Segoe UI"), DEFAULT_FONT);
        assert_eq!(font(5, "Verdana"), "Verdana");
        // Chosen since.
        assert_eq!(font(6, "Segoe UI"), "Segoe UI");
    }

    #[test]
    fn everyone_moves_to_the_new_relay_once() {
        let relay = |schema: u32, url: &str| {
            let mut s: Settings = toml::from_str(&format!("schema_version = {schema}\n[map.squad]\nrelay_url = \"{url}\"")).unwrap();
            assert!(s.validate().is_empty());
            s.map.squad.relay_url
        };
        assert_eq!(relay(6, "https://ntfy.sh"), DEFAULT_RELAY_URL);
        assert_eq!(relay(6, "https://ntfy.sh/"), DEFAULT_RELAY_URL);
        assert_eq!(relay(6, "https://ntfy.example.org"), "https://ntfy.example.org", "their own");
        assert_eq!(relay(7, "https://ntfy.sh"), "https://ntfy.sh", "chosen since");
    }

    #[test]
    fn new_shortcuts_leave_the_old_ones_alone() {
        let file = |schema: u32| format!("schema_version = {schema}\n[price_copy]\nhotkey = \"Shift+F6\"");
        let mut s: Settings = toml::from_str(&file(5)).unwrap();
        assert!(s.validate().is_empty());
        assert_eq!((s.stash.sort, s.stash.keys), (None, StashSettings::default().keys));
        // Chosen since: said, not changed.
        let mut s: Settings = toml::from_str(&file(6)).unwrap();
        assert_eq!(s.validate().len(), 1);
        assert_eq!(s.stash.sort, StashSettings::default().sort);
    }

    #[test]
    fn the_lines_of_the_needs_are_bounded() {
        for (written, kept) in [(0, 1), (3, 3), (200, 8)] {
            let mut s: Settings = toml::from_str(&format!("[needs]\nlines = {written}")).unwrap();
            assert_eq!(s.validate().len(), usize::from(written != kept));
            assert_eq!(s.needs.lines, kept);
        }
    }
}

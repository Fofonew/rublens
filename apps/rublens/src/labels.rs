//! Texts of the cards, tray menu and notifications, from the language files
//! (`locales/<code>.toml`, section `[card]`).

use crate::i18n::{self, Texts};
use std::collections::HashMap;
use std::sync::OnceLock;
use ts_core::{GameMode, Locale};

macro_rules! labels {
    ($($field:ident),* $(,)?) => {
        pub struct Labels {
            /// Decimal comma ("3,4 %") rather than point.
            pub decimal_comma: bool,
            $(pub $field: &'static str,)*
        }

        impl Labels {
            fn from_texts(t: &'static Texts) -> Labels {
                Labels {
                    decimal_comma: t.get("card.decimal_comma") == "true",
                    $($field: t.get(concat!("card.", stringify!($field))),)*
                }
            }
        }
    };
}

labels!(
    colon,
    quoted,
    days,
    settings_title,
    ammo_title,
    penetration,
    ammo_keep_rare,
    ammo_keep_locked,
    ammo_sold_by,
    ammo_quest_left,
    ammo_level_left,
    ammo_keep_best,
    ammo_skip,
    ammo_not_judged,
    need_hideout,
    need_quests,
    need_key,
    need_fir,
    need_not_fir,
    need_keep,
    need_enough,
    need_more,
    ammo_on_sale,
    ammo_none_on_sale,
    stash_keep_rare,
    stash_keep_best,
    price_copied,
    price_read,
    stash_empty,
    keys_unavailable,
    stash_hover,
    stash_needs_level,
    stash_needs_level_hint,
    ocr_missing,
    flea_recent,
    avg24h,
    flea_fee,
    flea,
    flea_banned,
    no_price,
    no_trader,
    traders,
    per_slot,
    net,
    sell,
    version,
    just_updated,
    update_available,
    update_hint,
    update_downloading,
    update_ready,
    update_ready_hint,
    up_to_date,
    update_failed,
    update_installing,
    no_release,
    menu_install_update,
    menu_check_update,
    threshold,
    no_trader_short,
    updated_ago,
    offline_data,
    uncertain,
    others,
    nothing_found,
    nothing_hint,
    unreadable,
    unreadable_hint,
    unknown_item,
    data_loading,
    outside_game,
    capture_failed,
    ready,
    scan_key,
    mode,
    mode_season,
    game_language,
    items,
    menu_refresh,
    menu_settings,
    menu_ammo,
    menu_map,
    menu_logs,
    menu_quit,
    menu_auto,
    menu_panel,
    menu_move_panel,
    quick_key,
    auto_scan,
    on,
    off,
    panel_hint,
    click,
    right_click,
    middle_click,
);

/// Labels of `locale` (English when the language has no file).
pub fn for_locale(locale: Locale) -> &'static Labels {
    static CACHE: OnceLock<HashMap<&'static str, &'static Labels>> = OnceLock::new();
    let texts = i18n::texts(locale);
    let cache = CACHE.get_or_init(|| {
        i18n::available()
            .into_iter()
            .map(|l| {
                let t = i18n::texts(l);
                (t.code(), &*Box::leak(Box::new(Labels::from_texts(t))))
            })
            .collect()
    });
    cache.get(texts.code()).copied().unwrap_or_else(|| Box::leak(Box::new(Labels::from_texts(texts))))
}

impl Labels {
    /// Name of a game mode.
    pub fn game_mode(&self, mode: GameMode) -> &'static str {
        match mode {
            GameMode::Regular | GameMode::Pve => mode.label(),
            GameMode::Season => self.mode_season,
        }
    }

    /// Readable shortcut: "Shift+click" rather than "Shift+MouseLeft".
    pub fn key(&self, hotkey: &ts_config::Hotkey) -> String {
        hotkey
            .to_string()
            .replace("MouseLeft", self.click)
            .replace("MouseRight", self.right_click)
            .replace("MouseMiddle", self.middle_click)
    }

    pub fn on_off(&self, on: bool) -> &'static str {
        if on { self.on } else { self.off }
    }

    /// `label: value`, with the language's punctuation.
    pub fn pair(&self, label: &str, value: &str) -> String {
        format!("{label}{}{value}", self.colon)
    }

    /// `text` between the language's quotation marks.
    pub fn quote(&self, text: &str) -> String {
        self.quoted.replace("{}", text)
    }

    /// Time since a Unix timestamp ("6 min", "2 h 05 min", "3 d").
    pub fn elapsed(&self, unix: i64, now: i64) -> String {
        ts_core::format::ago_at(unix, now, self.days)
    }

    /// The OCR engine cannot read the game's script.
    pub fn ocr_missing(&self, engine: &str, game: &str) -> String {
        self.ocr_missing.replace("{engine}", engine).replace("{game}", game)
    }

    /// "Prices from 6 min ago".
    pub fn ago(&self, duration: &str) -> String {
        self.updated_ago.replace("{}", duration)
    }
}

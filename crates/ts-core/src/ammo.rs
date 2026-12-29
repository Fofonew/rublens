//! Ammunition statistics (ammo chart), and which rounds are worth keeping.

use crate::catalog::Catalog;
use crate::model::Item;
use crate::progress::Buyer;
use serde::{Deserialize, Serialize};

/// Ballistic statistics of a round (bullets and buckshot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AmmoStats {
    /// Game identifier (`Caliber556x45NATO`): stable, used in the settings.
    pub caliber: String,
    /// Projectiles per shot (buckshot); the damage is per projectile.
    pub projectiles: u32,
    pub damage: u32,
    pub penetration: u32,
    /// Armor durability damage (%).
    pub armor_damage: u32,
    /// Fragmentation chance (0 to 1).
    pub fragmentation: f32,
    /// Muzzle velocity (m/s).
    pub speed: u32,
    /// Traders who sell the round for money. Barters and crafts do not count:
    /// they cost other items or time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<AmmoOffer>,
}

/// A round sold by a trader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmmoOffer {
    pub trader_id: String,
    /// Loyalty level required.
    pub level: u8,
    /// Quest to complete first, by identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest: Option<String>,
    /// Name of that quest, in the catalog language.
    #[serde(skip)]
    pub quest_name: Option<String>,
}

/// Highest armor class of the game.
pub const MAX_ARMOR_CLASS: u32 = 6;
/// Penetration points per armor class (community rule of thumb).
pub const PENETRATION_PER_CLASS: u32 = 10;

impl AmmoStats {
    /// Highest armor class the round goes through reliably, by the rule of
    /// thumb of 10 penetration points per class; `None` below class 1.
    pub fn armor_class(&self) -> Option<u32> {
        Some((self.penetration / PENETRATION_PER_CLASS).min(MAX_ARMOR_CLASS)).filter(|&c| c > 0)
    }

    fn is_compared(&self) -> bool {
        self.penetration > 0 && self.damage > 0
    }

    /// Order of the rounds of a caliber: penetration first, then the damage of
    /// a whole shot.
    fn rank(&self) -> (u32, u32) {
        (self.penetration, self.damage.saturating_mul(self.projectiles))
    }
}

/// Is a round worth keeping?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmmoVerdict {
    /// Not on sale for the player, and better than all they can buy.
    Rare,
    /// The best round of its caliber the player can buy.
    BestOnSale,
    /// The player can buy better.
    Ordinary,
}

/// Verdict on a round, with what it is compared to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmmoAdvice<'a> {
    pub verdict: AmmoVerdict,
    pub stats: &'a AmmoStats,
    /// Best round of the caliber the player can buy.
    pub best: Option<(&'a Item, &'a AmmoStats)>,
    /// Offer the player has not unlocked, for a [`AmmoVerdict::Rare`] round.
    /// Shown, so that a tracker that is not up to date is noticed.
    pub locked: Option<LockedOffer<'a>>,
    /// The round just above it in its caliber, and the one just below.
    pub better: Option<Neighbor<'a>>,
    pub worse: Option<Neighbor<'a>>,
}

/// A round next to the judged one, with its own verdict.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Neighbor<'a> {
    pub item: &'a Item,
    pub stats: &'a AmmoStats,
    pub verdict: AmmoVerdict,
}

/// What an offer still asks from the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedOffer<'a> {
    pub trader: &'a str,
    pub level: u8,
    /// Name of the quest left to do ("?" when unknown).
    pub quest: Option<&'a str>,
}

/// The round of an item: itself, or the one inside an ammo pack. `None` for
/// other items and for the rounds that are not compared (flares, grenades).
pub fn compared_round<'a>(item: &'a Item, catalog: &'a Catalog) -> Option<&'a AmmoStats> {
    let round = match &item.pack_of {
        Some(id) => catalog.item_by_id(id)?,
        None => item,
    };
    round.ammo.as_ref().filter(|a| a.is_compared())
}

/// Judges the [`compared_round`] of an item.
pub fn judge<'a>(item: &'a Item, catalog: &'a Catalog, buyer: &Buyer) -> Option<AmmoAdvice<'a>> {
    let stats = compared_round(item, catalog)?;
    let on_sale = |s: &AmmoStats| s.offers.iter().any(|o| buyer.can_buy(o));
    let caliber = || rounds(catalog.items()).filter(|(_, s)| s.caliber == stats.caliber);
    let best = caliber().filter(|(_, s)| on_sale(s)).max_by_key(|(_, s)| s.rank());
    let verdict_of = |stats: &AmmoStats| match best {
        Some((_, b)) if on_sale(stats) => {
            if stats.rank() == b.rank() {
                AmmoVerdict::BestOnSale
            } else {
                AmmoVerdict::Ordinary
            }
        }
        Some((_, b)) if stats.rank() <= b.rank() => AmmoVerdict::Ordinary,
        _ => AmmoVerdict::Rare,
    };
    let verdict = verdict_of(stats);
    let neighbor = |(item, stats): (&'a Item, &'a AmmoStats)| Neighbor { item, stats, verdict: verdict_of(stats) };
    let better = caliber().filter(|(_, s)| s.rank() > stats.rank()).min_by_key(|(_, s)| s.rank()).map(neighbor);
    let worse = caliber().filter(|(_, s)| s.rank() < stats.rank()).max_by_key(|(_, s)| s.rank()).map(neighbor);
    let locked = stats.offers.iter().filter(|_| verdict == AmmoVerdict::Rare).min_by_key(|o| o.level).map(|o| LockedOffer {
        trader: catalog.trader_by_id(&o.trader_id).map_or("?", |t| t.display_name()),
        level: o.level,
        quest: buyer.lacks_quest(o).then(|| o.quest_name.as_deref().unwrap_or("?")),
    });
    Some(AmmoAdvice { verdict, stats, best, locked, better, worse })
}

/// Rounds worth comparing: flares and toys (no penetration) are left out.
pub fn rounds(items: &[Item]) -> impl Iterator<Item = (&Item, &AmmoStats)> {
    items.iter().filter_map(|i| i.ammo.as_ref().map(|a| (i, a))).filter(|(_, a)| a.is_compared())
}

/// Usual names of the calibers, by game identifier (without `Caliber`).
const CALIBERS: &[(&str, &str)] = &[
    ("1143x23ACP", ".45 ACP"),
    ("127x33", ".50 AE"),
    ("127x55", "12.7x55"),
    ("127x99", ".50 BMG"),
    ("12g", "12/70"),
    ("20g", "20/70"),
    ("366TKM", ".366 TKM"),
    ("46x30", "4.6x30"),
    ("545x39", "5.45x39"),
    ("556x45NATO", "5.56x45"),
    ("57x28", "5.7x28"),
    ("58x42", "5.8x42"),
    ("68x51", "6.8x51"),
    ("762x25TT", "7.62x25 TT"),
    ("762x35", ".300 Blackout"),
    ("762x39", "7.62x39"),
    ("762x51", "7.62x51"),
    ("762x54R", "7.62x54R"),
    ("784x49", ".308 ME"),
    ("86x70", ".338 LM"),
    ("93x64", "9.3x64"),
    ("9x18PM", "9x18 PM"),
    ("9x19PARA", "9x19"),
    ("9x33R", ".357 Magnum"),
];

/// Readable caliber name; an unknown caliber (new patch) shows its game
/// identifier without the prefix.
pub fn caliber_label(code: &str) -> &str {
    let short = code.strip_prefix("Caliber").unwrap_or(code);
    CALIBERS.iter().find(|(k, _)| *k == short).map_or(short, |(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(penetration: u32) -> AmmoStats {
        AmmoStats {
            caliber: "Caliber556x45NATO".into(),
            projectiles: 1,
            damage: 50,
            penetration,
            armor_damage: 40,
            fragmentation: 0.2,
            speed: 900,
            offers: Vec::new(),
        }
    }

    /// Prapor sells `a` (level 1), `b` (level 3) and `q` (level 1, after a
    /// quest); nobody sells `top` nor `weak`. `pack` holds `top`.
    fn catalog() -> Catalog {
        let item = |id: &str, ammo: Option<AmmoStats>, pack_of: Option<&str>| Item {
            id: id.into(),
            name: id.into(),
            short_name: id.into(),
            normalized_name: id.into(),
            width: 1,
            height: 1,
            base_price: 1,
            flags: crate::ItemFlags::empty(),
            last_low_price: None,
            avg24h_price: None,
            low24h_price: None,
            high24h_price: None,
            change_last48h_percent: None,
            last_offer_count: None,
            updated: None,
            min_level_for_flea: None,
            sell_to_trader: vec![],
            grid_image_link: None,
            icon_link: None,
            background_color: None,
            wiki_page: None,
            ammo,
            pack_of: pack_of.map(Into::into),
            default_preset: None,
        };
        let round = |id: &str, pen: u32, offer: Option<(u8, Option<&str>)>| {
            let offers = offer
                .map(|(level, quest)| AmmoOffer { trader_id: "p".into(), level, quest: quest.map(Into::into), quest_name: None })
                .into_iter()
                .collect();
            item(id, Some(AmmoStats { offers, ..stats(pen) }), None)
        };
        let mut other = round("other", 5, None);
        other.ammo.as_mut().unwrap().caliber = "Caliber12g".into();
        let items = vec![
            round("a", 20, Some((1, None))),
            round("b", 40, Some((3, None))),
            round("q", 45, Some((1, Some("quest")))),
            round("top", 53, None),
            round("weak", 11, None),
            item("pack", None, Some("top")),
            item("salewa", None, None),
            other,
        ];
        let trader = crate::Trader {
            id: "p".into(),
            name: "Prapor".into(),
            normalized_name: "prapor".into(),
            image_link: None,
            pay_rates: vec![],
            levels: vec![],
        };
        Catalog::new(
            crate::GameMode::Regular,
            crate::Locale::En,
            crate::DataOrigin::Network,
            0,
            items,
            vec![trader],
            crate::FleaMarket::default(),
        )
    }

    fn verdicts(c: &Catalog, buyer: &Buyer) -> Vec<(String, AmmoVerdict)> {
        c.items().iter().filter_map(|i| judge(i, c, buyer).map(|a| (i.id.clone(), a.verdict))).collect()
    }

    #[test]
    fn the_verdict_follows_what_the_player_can_buy() {
        use crate::progress::{Manual, Progress, SeenTraders};
        use AmmoVerdict::*;
        use std::collections::BTreeMap;
        let c = catalog();
        let (no_level, no_quest) = (BTreeMap::new(), BTreeMap::new());
        let buyer = |tracker: Option<&Progress>, level: Option<u8>, quest: Option<bool>| {
            let traders = level.map(|l| ("prapor".to_owned(), l)).into_iter().collect();
            let quests = quest.map(|q| ("quest".to_owned(), q)).into_iter().collect();
            Buyer::new(&c, tracker, &SeenTraders::new(), Manual { traders: &traders, quests: &quests })
        };
        let is = |b: &Buyer, expected: [AmmoVerdict; 7]| {
            let ids = ["a", "b", "q", "top", "weak", "pack", "other"];
            let expected: Vec<_> = ids.iter().map(|i| i.to_string()).zip(expected).collect();
            assert_eq!(verdicts(&c, b), expected);
        };
        // Level 1: "b" is out of reach, "q" is behind its quest.
        is(&buyer(None, Some(1), None).unwrap(), [BestOnSale, Rare, Rare, Rare, Ordinary, Rare, Rare]);
        is(&buyer(None, Some(3), None).unwrap(), [Ordinary, BestOnSale, Rare, Rare, Ordinary, Rare, Rare]);
        is(&buyer(None, Some(3), Some(true)).unwrap(), [Ordinary, Ordinary, BestOnSale, Rare, Ordinary, Rare, Rare]);

        // The tracker gives the same answers, and the corrections win over it.
        let tracker = Progress { traders: [("p".to_owned(), 1)].into(), quests: ["quest".to_owned()].into(), ..Progress::default() };
        assert_eq!(buyer(Some(&tracker), None, None), buyer(None, Some(1), Some(true)));
        assert_eq!(buyer(Some(&tracker), Some(3), Some(false)), buyer(None, Some(3), None));

        // Nothing known about the traders: no verdict at all.
        assert_eq!(Buyer::new(&c, Some(&Progress::default()), &SeenTraders::new(), Manual { traders: &no_level, quests: &no_quest }), None);
        // What the game showed wins over the tracker, not over the player.
        let seen = [("p".to_owned(), 3)].into();
        let by_hand = BTreeMap::from([("prapor".to_owned(), 2)]);
        let level = |traders| Buyer::new(&c, Some(&tracker), &seen, Manual { traders, quests: &no_quest }).unwrap().level("p");
        assert_eq!((level(&no_level), level(&by_hand)), (3, 2));
        // An offer not unlocked yet is told, with what it asks.
        let locked = |b: &Buyer, id: &str| judge(c.item_by_id(id).unwrap(), &c, b).unwrap().locked.map(|o| (o.level, o.quest.is_some()));
        assert_eq!(locked(&buyer(None, Some(1), None).unwrap(), "b"), Some((3, false)));
        assert_eq!(locked(&buyer(None, Some(3), None).unwrap(), "q"), Some((1, true)));
        assert_eq!(locked(&buyer(None, Some(3), None).unwrap(), "b"), None);
        assert_eq!(locked(&buyer(None, Some(3), None).unwrap(), "top"), None);

        // Its neighbors in the caliber, each with its own verdict.
        let b3 = buyer(None, Some(3), None).unwrap();
        let next = |id: &str| {
            let a = judge(c.item_by_id(id).unwrap(), &c, &b3).unwrap();
            let name = |n: Option<Neighbor>| n.map(|n| (n.item.id.clone(), n.verdict));
            (name(a.better), name(a.worse))
        };
        assert_eq!(next("b"), (Some(("q".into(), Rare)), Some(("a".into(), Ordinary))));
        assert_eq!(next("pack"), (None, Some(("q".into(), Rare))));
        assert_eq!(next("weak"), (Some(("a".into(), Ordinary)), None));

        // The round to compare with is named.
        let b = buyer(None, Some(3), None).unwrap();
        assert_eq!(judge(c.item_by_id("pack").unwrap(), &c, &b).unwrap().best.unwrap().0.id, "b");
        assert_eq!(judge(c.item_by_id("other").unwrap(), &c, &b).unwrap().best, None);
    }

    #[test]
    fn armor_class_follows_the_penetration() {
        assert_eq!(stats(7).armor_class(), None);
        assert_eq!(stats(31).armor_class(), Some(3));
        assert_eq!(stats(40).armor_class(), Some(4));
        assert_eq!(stats(115).armor_class(), Some(MAX_ARMOR_CLASS));
    }

    #[test]
    fn unknown_calibers_keep_a_readable_name() {
        assert_eq!(caliber_label("Caliber556x45NATO"), "5.56x45");
        assert_eq!(caliber_label("Caliber999x1NEW"), "999x1NEW");
        assert_eq!(caliber_label("odd"), "odd");
    }
}

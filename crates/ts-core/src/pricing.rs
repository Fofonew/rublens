//! Calculation of the displayed prices: recent flea, average, best trader,
//! fees and sale advice (flea or trader, based on an adjustable threshold).

use crate::catalog::Catalog;
use crate::model::{FleaMarket, Item};
use serde::{Deserialize, Serialize};

/// Player parameters that affect the flea fees (user settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeContext {
    /// Intelligence Center level in the hideout.
    pub intel_center_level: u8,
    /// Level of the "Hideout management" skill.
    pub hideout_management_level: u8,
    /// Fee discount at Intelligence Center level 3, in %
    /// (30 in the game; adjustable in case it changes).
    pub intel_center_discount_percent: u8,
}

/// Flea fee discount at Intelligence Center level 3.
pub const INTEL_CENTER_DISCOUNT_PERCENT: u8 = 30;

impl Default for FeeContext {
    fn default() -> Self {
        FeeContext { intel_center_level: 0, hideout_management_level: 0, intel_center_discount_percent: INTEL_CENTER_DISCOUNT_PERCENT }
    }
}

/// Flea price used to estimate a sale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FleaReference {
    /// Last low price read (24 h average if missing).
    #[default]
    Last,
    /// 24 h average (last price if missing).
    Average,
    /// The lower of the two: cautious estimate.
    Lowest,
}

impl FleaReference {
    pub fn pick(self, last: Option<u64>, avg: Option<u64>) -> Option<u64> {
        let (last, avg) = (last.filter(|&p| p > 0), avg.filter(|&p| p > 0));
        match self {
            FleaReference::Last => last.or(avg),
            FleaReference::Average => avg.or(last),
            FleaReference::Lowest => match (last, avg) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }
}

/// Sale rules: the player's fees and the threshold above which the flea is
/// worth it (a listing takes time and a slot, and the price can drop: a
/// trader who pays almost as much is better).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SellRules {
    pub fees: FeeContext,
    pub reference: FleaReference,
    /// The flea is advised only if, after the fee, it pays at least this
    /// percentage more than the best trader...
    pub min_gain_percent: f32,
    /// ... and at least this amount more.
    pub min_gain_rub: u64,
}

impl Default for SellRules {
    fn default() -> Self {
        SellRules { fees: FeeContext::default(), reference: FleaReference::Last, min_gain_percent: 10.0, min_gain_rub: 0 }
    }
}

/// Listing fee on the flea market.
///
/// Exact port of the tarkov.dev API formula (`fleaMarketFee`,
/// `resolvers/itemResolver.mjs`). Returns `None` if the calculation makes no
/// sense (zero base price or zero asking price).
pub fn flea_fee(base_price: u64, price: u64, count: u32, require_all: bool, flea: &FleaMarket, ctx: &FeeContext) -> Option<u64> {
    if base_price == 0 || price == 0 || count == 0 {
        return None;
    }
    let count = f64::from(count);
    let q = if require_all { 1.0 } else { count };
    let vo = base_price as f64 * (count / q);
    let vr = price as f64;
    let mut po = (vo / vr).log10();
    if vr < vo {
        po = po.powf(1.08);
    }
    let mut pr = (vr / vo).log10();
    if vr >= vo {
        pr = pr.powf(1.08);
    }
    let mut fee = vo * flea.sell_offer_fee_rate * 4f64.powf(po) * q + vr * flea.sell_requirement_fee_rate * 4f64.powf(pr) * q;
    if ctx.intel_center_level >= 3 {
        let mut discount = f64::from(ctx.intel_center_discount_percent.min(100)) / 100.0;
        discount += discount * f64::from(ctx.hideout_management_level) * 0.01;
        fee -= fee * discount;
    }
    if !fee.is_finite() || fee < 0.0 {
        return None;
    }
    Some(fee.round().min(u64::MAX as f64) as u64)
}

/// Flea market quote.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FleaQuote {
    /// Reference price for the sale (see [`FleaReference`]).
    pub reference: u64,
    pub last_low: Option<u64>,
    pub avg24h: Option<u64>,
    pub low24h: Option<u64>,
    pub change_48h_percent: Option<f32>,
    pub offer_count: Option<u32>,
    /// Listing fee at the reference price.
    pub fee: Option<u64>,
    /// Net gain (reference price minus fee).
    pub net: u64,
    pub net_per_slot: u64,
    pub updated: Option<i64>,
}

/// Best buy offer from a trader.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraderQuote {
    pub trader_id: String,
    pub trader_name: String,
    pub price: u64,
    pub currency: String,
    pub price_rub: u64,
    pub price_rub_per_slot: u64,
}

/// Where to sell to earn the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BestSale {
    Flea,
    Trader,
    /// Neither flea nor trader.
    None,
}

/// Why this sale advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AdviceReason {
    /// The flea pays clearly more (thresholds met).
    FleaWorthIt,
    /// The flea pays more, but less than the required percentage.
    BelowPercent,
    /// The flea pays more, but less than the required amount.
    BelowAmount,
    /// The trader pays as much as or more than the flea, after the fee.
    TraderPaysMore,
    FleaBanned,
    NoFleaPrice,
    NoTrader,
    NoPrice,
}

/// Where to sell, and by what margin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SellAdvice {
    pub sell: BestSale,
    pub reason: AdviceReason,
    /// Net flea gain (after the fee) over the best trader. Negative if the
    /// trader pays more. `None` if one of the two sales is missing.
    pub flea_gain: Option<i64>,
    /// The same margin, in % of the trader price.
    pub flea_gain_percent: Option<f32>,
}

/// Sale advice from the net gains.
pub fn advise(flea_net: Option<u64>, flea_banned: bool, trader: Option<u64>, rules: &SellRules) -> SellAdvice {
    let flea_net = flea_net.filter(|&n| n > 0);
    let trader = trader.filter(|&t| t > 0);
    let advice = |sell, reason| SellAdvice { sell, reason, flea_gain: None, flea_gain_percent: None };
    match (flea_net, trader) {
        (Some(f), Some(t)) => {
            let gain = f as i64 - t as i64;
            let percent = gain as f32 / t as f32 * 100.0;
            let reason = if gain <= 0 {
                AdviceReason::TraderPaysMore
            } else if percent + 1e-4 < rules.min_gain_percent {
                AdviceReason::BelowPercent
            } else if (gain as u64) < rules.min_gain_rub {
                AdviceReason::BelowAmount
            } else {
                AdviceReason::FleaWorthIt
            };
            let sell = if reason == AdviceReason::FleaWorthIt { BestSale::Flea } else { BestSale::Trader };
            SellAdvice { sell, reason, flea_gain: Some(gain), flea_gain_percent: Some(percent) }
        }
        (Some(_), None) => advice(BestSale::Flea, AdviceReason::NoTrader),
        (None, Some(_)) if flea_banned => advice(BestSale::Trader, AdviceReason::FleaBanned),
        (None, Some(_)) => advice(BestSale::Trader, AdviceReason::NoFleaPrice),
        (None, None) => advice(BestSale::None, AdviceReason::NoPrice),
    }
}

/// Everything the overlay shows for an item.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceSummary {
    pub item_id: String,
    pub slots: u32,
    /// `None` if the item is banned from the flea or has no price there.
    pub flea: Option<FleaQuote>,
    pub flea_banned: bool,
    pub best_trader: Option<TraderQuote>,
    /// Advised sale (equal to `advice.sell`).
    pub best: BestSale,
    pub advice: SellAdvice,
}

impl PriceSummary {
    /// Value of the best sale, in roubles.
    pub fn best_value(&self) -> Option<u64> {
        match self.best {
            BestSale::Flea => self.flea.as_ref().map(|f| f.net),
            BestSale::Trader => self.best_trader.as_ref().map(|t| t.price_rub),
            BestSale::None => None,
        }
    }
}

/// Computes the price summary of an item.
pub fn summarize(item: &Item, catalog: &Catalog, rules: &SellRules) -> PriceSummary {
    let ctx = &rules.fees;
    let slots = item.slots();
    let flea_banned = !item.can_sell_on_flea() || !catalog.flea().enabled;

    let flea = if flea_banned {
        None
    } else {
        rules.reference.pick(item.last_low_price, item.avg24h_price).map(|reference| {
            let fee = flea_fee(item.base_price, reference, 1, false, catalog.flea(), ctx);
            let net = reference.saturating_sub(fee.unwrap_or(0));
            FleaQuote {
                reference,
                last_low: item.last_low_price,
                avg24h: item.avg24h_price,
                low24h: item.low24h_price,
                change_48h_percent: item.change_last48h_percent,
                offer_count: item.last_offer_count,
                fee,
                net,
                net_per_slot: net / u64::from(slots),
                updated: item.updated,
            }
        })
    };

    let best_trader = item.sell_to_trader.iter().filter(|o| o.price_rub > 0).max_by_key(|o| o.price_rub).map(|o| TraderQuote {
        trader_id: o.trader_id.clone(),
        trader_name: catalog.trader_by_id(&o.trader_id).map(|t| t.display_name().to_owned()).unwrap_or_else(|| o.trader_id.clone()),
        price: o.price,
        currency: o.currency.clone(),
        price_rub: o.price_rub,
        price_rub_per_slot: o.price_rub / u64::from(slots),
    });

    let advice = advise(flea.as_ref().map(|f| f.net), flea_banned, best_trader.as_ref().map(|t| t.price_rub), rules);

    PriceSummary { item_id: item.id.clone(), slots, flea, flea_banned, best_trader, best: advice.sell, advice }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::DataOrigin;
    use crate::locale::Locale;
    use crate::model::{GameMode, ItemFlags, Trader, TraderOffer};

    fn flea() -> FleaMarket {
        FleaMarket::default()
    }

    /// Reference values computed with the tarkov.dev JavaScript formula.
    #[test]
    fn fee_matches_tarkov_dev_formula() {
        let ctx = FeeContext::default();
        // VR == VO: po = 0, pr = 0 → 1000*0.05 + 1000*0.05 = 100
        assert_eq!(flea_fee(1000, 1000, 1, false, &flea(), &ctx), Some(100));
        // M4A1: base 18,397, price 88,888 → ~25,000+ in fees
        let fee = flea_fee(18_397, 88_888, 1, false, &flea(), &ctx).unwrap();
        let expected = {
            let (vo, vr) = (18_397f64, 88_888f64);
            let po = (vo / vr).log10();
            let pr = (vr / vo).log10().powf(1.08);
            (vo * 0.05 * 4f64.powf(po) + vr * 0.05 * 4f64.powf(pr)).round() as u64
        };
        assert_eq!(fee, expected);
        // Sale below the base price: po^1.08 branch.
        let low = flea_fee(10_000, 2_000, 1, false, &flea(), &ctx).unwrap();
        assert!(low > 0 && low < 10_000);
    }

    #[test]
    fn intel_center_discount() {
        let base = flea_fee(1000, 1000, 1, false, &flea(), &FeeContext::default()).unwrap();
        let ic = |level, hm| FeeContext { intel_center_level: level, hideout_management_level: hm, ..FeeContext::default() };
        let ic2 = flea_fee(1000, 1000, 1, false, &flea(), &ic(2, 50)).unwrap();
        let ic3 = flea_fee(1000, 1000, 1, false, &flea(), &ic(3, 0)).unwrap();
        let ic3_hm50 = flea_fee(1000, 1000, 1, false, &flea(), &ic(3, 50)).unwrap();
        let custom = flea_fee(1000, 1000, 1, false, &flea(), &FeeContext { intel_center_discount_percent: 50, ..ic(3, 0) }).unwrap();
        assert_eq!(base, 100);
        assert_eq!(ic2, 100, "discount only at level 3");
        assert_eq!(ic3, 70);
        assert_eq!(ic3_hm50, 55);
        assert_eq!(custom, 50);
    }

    #[test]
    fn fee_degenerate_inputs() {
        let ctx = FeeContext::default();
        assert_eq!(flea_fee(0, 1000, 1, false, &flea(), &ctx), None);
        assert_eq!(flea_fee(1000, 0, 1, false, &flea(), &ctx), None);
    }

    fn catalog_with(item: Item) -> Catalog {
        Catalog::new(
            GameMode::Regular,
            Locale::En,
            DataOrigin::Network,
            0,
            vec![item],
            vec![Trader { id: "t1".into(), name: "Prapor".into(), normalized_name: "prapor".into(), image_link: None }],
            FleaMarket::default(),
        )
    }

    fn base_item() -> Item {
        Item {
            id: "x".into(),
            name: "Thing".into(),
            short_name: "T".into(),
            normalized_name: "thing".into(),
            width: 2,
            height: 1,
            base_price: 10_000,
            flags: ItemFlags::empty(),
            last_low_price: Some(30_000),
            avg24h_price: Some(32_000),
            low24h_price: Some(28_000),
            high24h_price: None,
            change_last48h_percent: Some(-3.5),
            last_offer_count: Some(12),
            updated: Some(1),
            min_level_for_flea: None,
            sell_to_trader: vec![
                TraderOffer { trader_id: "t1".into(), price: 4_000, currency: "RUB".into(), price_rub: 4_000 },
                TraderOffer { trader_id: "t2".into(), price: 40, currency: "USD".into(), price_rub: 5_000 },
            ],
            grid_image_link: None,
            icon_link: None,
            background_color: None,
            wiki_page: None,
            ammo: None,
            pack_of: None,
        }
    }

    #[test]
    fn summary_prefers_flea_when_net_is_higher() {
        let it = base_item();
        let c = catalog_with(it.clone());
        let s = summarize(&it, &c, &SellRules { min_gain_percent: 0.0, ..SellRules::default() });
        let f = s.flea.as_ref().unwrap();
        assert_eq!(f.reference, 30_000);
        assert!(f.fee.unwrap() > 0);
        assert_eq!(f.net, 30_000 - f.fee.unwrap());
        assert_eq!(f.net_per_slot, f.net / 2);
        let t = s.best_trader.as_ref().unwrap();
        assert_eq!(t.trader_id, "t2");
        assert_eq!(t.trader_name, "t2"); // unknown trader → falls back to the id
        assert_eq!(t.price_rub_per_slot, 2_500);
        assert_eq!(s.best, BestSale::Flea);
    }

    #[test]
    fn flea_banned_items_go_to_traders() {
        let mut it = base_item();
        it.flags.insert(ItemFlags::NO_FLEA);
        let c = catalog_with(it.clone());
        let s = summarize(&it, &c, &SellRules::default());
        assert!(s.flea_banned);
        assert!(s.flea.is_none());
        assert_eq!(s.best, BestSale::Trader);
        assert_eq!(s.best_value(), Some(5_000));
    }

    fn rules(percent: f32, rub: u64) -> SellRules {
        SellRules { min_gain_percent: percent, min_gain_rub: rub, ..SellRules::default() }
    }

    #[test]
    fn advice_respects_the_percent_threshold() {
        // Flea +8 %: below a 10 % threshold, the trader wins.
        let a = advise(Some(10_800), false, Some(10_000), &rules(10.0, 0));
        assert_eq!((a.sell, a.reason), (BestSale::Trader, AdviceReason::BelowPercent));
        assert_eq!(a.flea_gain, Some(800));
        assert!((a.flea_gain_percent.unwrap() - 8.0).abs() < 1e-3);
        // Exactly at the threshold: flea.
        let a = advise(Some(11_000), false, Some(10_000), &rules(10.0, 0));
        assert_eq!((a.sell, a.reason), (BestSale::Flea, AdviceReason::FleaWorthIt));
        // Zero threshold: the smallest gain is enough.
        assert_eq!(advise(Some(10_001), false, Some(10_000), &rules(0.0, 0)).sell, BestSale::Flea);
    }

    #[test]
    fn advice_respects_the_amount_threshold() {
        let a = advise(Some(1_500), false, Some(1_000), &rules(10.0, 2_000));
        assert_eq!((a.sell, a.reason), (BestSale::Trader, AdviceReason::BelowAmount));
        let a = advise(Some(13_000), false, Some(10_000), &rules(10.0, 2_000));
        assert_eq!(a.sell, BestSale::Flea);
    }

    #[test]
    fn advice_edge_cases() {
        let r = rules(10.0, 0);
        let a = advise(Some(9_000), false, Some(10_000), &r);
        assert_eq!((a.sell, a.reason, a.flea_gain), (BestSale::Trader, AdviceReason::TraderPaysMore, Some(-1_000)));
        assert_eq!(advise(Some(10_000), false, Some(10_000), &r).reason, AdviceReason::TraderPaysMore);
        assert_eq!(advise(Some(5_000), false, None, &r).reason, AdviceReason::NoTrader);
        assert_eq!(advise(None, true, Some(5_000), &r).reason, AdviceReason::FleaBanned);
        assert_eq!(advise(None, false, Some(5_000), &r).reason, AdviceReason::NoFleaPrice);
        // Fee above the price: the flea pays nothing.
        assert_eq!(advise(Some(0), false, Some(5_000), &r).reason, AdviceReason::NoFleaPrice);
        assert_eq!(advise(None, false, None, &r).sell, BestSale::None);
    }

    #[test]
    fn the_fee_and_threshold_decide_together() {
        // Flea 30,000 gross; trader 5,000. After the fee, the flea wins by far.
        let mut it = base_item();
        let c = catalog_with(it.clone());
        let s = summarize(&it, &c, &rules(10.0, 0));
        assert_eq!(s.advice.reason, AdviceReason::FleaWorthIt);
        // Trader at 27,000: the gross flea price is 11 % higher, but the fee
        // puts it below the trader.
        it.sell_to_trader[1].price_rub = 27_000;
        let c = catalog_with(it.clone());
        let s = summarize(&it, &c, &rules(10.0, 0));
        assert_eq!(s.best, BestSale::Trader);
        assert_eq!(s.advice.reason, AdviceReason::TraderPaysMore);
        // With IC3, the fee drops, but not enough to pass the threshold.
        let ic3 = SellRules { fees: FeeContext { intel_center_level: 3, ..FeeContext::default() }, ..rules(10.0, 0) };
        let s3 = summarize(&it, &c, &ic3);
        assert!(s3.flea.as_ref().unwrap().fee < s.flea.as_ref().unwrap().fee);
    }

    #[test]
    fn flea_reference_choice() {
        assert_eq!(FleaReference::Last.pick(Some(100), Some(120)), Some(100));
        assert_eq!(FleaReference::Average.pick(Some(100), Some(120)), Some(120));
        assert_eq!(FleaReference::Lowest.pick(Some(130), Some(120)), Some(120));
        assert_eq!(FleaReference::Average.pick(Some(100), None), Some(100));
        assert_eq!(FleaReference::Last.pick(Some(0), Some(90)), Some(90));
        assert_eq!(FleaReference::Lowest.pick(None, None), None);
    }

    #[test]
    fn no_prices_at_all() {
        let mut it = base_item();
        it.last_low_price = None;
        it.avg24h_price = None;
        it.sell_to_trader.clear();
        let c = catalog_with(it.clone());
        let s = summarize(&it, &c, &SellRules::default());
        assert_eq!(s.best, BestSale::None);
        assert_eq!(s.best_value(), None);
    }
}

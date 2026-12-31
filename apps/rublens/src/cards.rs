//! Card contents from the prices and the scan result (pure logic, with no
//! dependency on the Windows display).

use crate::labels::Labels;
use ts_config::{AmmoCardSettings, Band, OverlayFields};
use ts_core::format::{compact, group_thousands, money, rub};
use ts_core::{
    AdviceReason, AmmoAdvice, AmmoVerdict, BestSale, Catalog, DataOrigin, GameMode, Item, Locale, Neighbor, PriceSummary, SellRules, Want,
};
use ts_data::DataStatus;
use ts_overlay::{Accent, Card, Icon, Mark, Outline, Row, Tag, TagKind, Tone};
use ts_platform::Rect;
use ts_scan::{Confidence, Identification, Owned};

pub struct PriceInput<'a> {
    pub item: &'a Item,
    pub summary: &'a PriceSummary,
    pub ident: &'a Identification,
    pub catalog: &'a Catalog,
    pub fields: OverlayFields,
    /// Advice thresholds (to explain the advice when a threshold is not met).
    pub rules: &'a SellRules,
    /// Verdict on a round or an ammo pack. `None` for a round: no trader level
    /// is known, and the card says so.
    pub ammo: Option<AmmoAdvice<'a>>,
    /// The verdict holds even if the read is doubtful (see `app::sure_verdict`).
    pub ammo_sure: bool,
    pub ammo_card: &'a AmmoCardSettings,
    /// What the item is still needed for.
    pub wanted: &'a Wanted,
    pub labels: &'a Labels,
    pub now: i64,
}

/// Hideout levels and quests that want an item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    pub hideout: Vec<Want>,
    pub quests: Vec<Want>,
    /// Tell whether they must be found in raid.
    pub fir: bool,
    /// The tracker confirms the hideout levels, the quests: what is done is
    /// left out.
    pub known: (bool, bool),
    /// Most lines, one per level or quest.
    pub lines: usize,
    /// "Keep" band above what the tracker confirms.
    pub band: bool,
    /// How many are in the stash, as far as it was seen.
    pub have: Option<Owned>,
}

impl Wanted {
    /// Those in the stash that count for these uses: when all of them must be
    /// found in raid, the others do not.
    fn stock(&self, wants: &[&[Want]]) -> Option<u32> {
        let sum = |f: fn(&Want) -> u32| wants.iter().copied().flatten().filter(|w| !w.key).map(f).sum::<u32>();
        let (count, in_raid) = (sum(|w| w.count), sum(|w| w.in_raid));
        let have = self.have.filter(|_| count > 0)?;
        Some(if in_raid == count { have.found_in_raid } else { have.total })
    }

    /// How many the player has: seen in the stash, or gathered according to the
    /// tracker, which also knows those the stash was not seen with.
    fn held(&self, wants: &[&[Want]]) -> Option<u32> {
        let gathered: u32 = wants.iter().copied().flatten().map(|w| w.gathered).sum();
        self.stock(wants).max((gathered > 0).then_some(gathered))
    }

    /// "3/10": those the player has, out of what is to be kept. "×10" when
    /// nothing tells how many they have.
    pub fn progress(&self) -> String {
        let count = ts_core::needs::total(&self.quests) + ts_core::needs::total(&self.hideout);
        match self.held(&[&self.quests, &self.hideout]) {
            _ if count == 0 => String::new(),
            Some(have) => format!("{}/{}", compact(u64::from(have), '.'), compact(u64::from(count), '.')),
            None => format!("×{}", compact(u64::from(count), '.')),
        }
    }

    pub fn icons(&self) -> Vec<Icon> {
        [(Icon::Hideout, &self.hideout), (Icon::Quest, &self.quests)].into_iter().filter(|(_, w)| !w.is_empty()).map(|(i, _)| i).collect()
    }
}

/// "Keep" band, for what the tracker says is still needed.
fn keep(w: &Wanted, l: &Labels) -> Option<String> {
    let kept = |known: bool, wants| if known { wants } else { &[][..] };
    let (hideout, quests) = (kept(w.known.0, &w.hideout), kept(w.known.1, &w.quests));
    if !w.band || (hideout.is_empty() && quests.is_empty()) {
        return None;
    }
    let total = ts_core::needs::total(hideout) + ts_core::needs::total(quests);
    let count = |n: u32| group_thousands(u64::from(n));
    // "Enough in the stash" is only said of what was seen there.
    let enough = w.stock(&[hideout, quests]).is_some_and(|have| have >= total);
    Some(match w.held(&[hideout, quests]) {
        _ if total == 0 => l.need_keep.to_owned(),
        Some(have) => format!("{} · {} / {}", if enough { l.need_enough } else { l.need_keep }, count(have), count(total)),
        None => format!("{} · ×{}", l.need_keep, count(total)),
    })
}

/// One line per hideout level and per quest: "⌂ Vents 2  3/5", or "×5" when
/// nothing tells how many the player has. The last line adds up those left out.
fn uses(w: &Wanted, l: &Labels) -> Vec<Row> {
    let shares = w.have.map(|have| shares(have, &w.hideout, &w.quests));
    let share = |i: usize| shares.as_ref().map(|s| s[i]);
    let amount = |got: Option<u32>, count: u32| {
        let count = group_thousands(u64::from(count));
        got.map_or_else(|| format!("×{count}"), |got| format!("{}/{count}", group_thousands(u64::from(got))))
    };
    let all: Vec<(Icon, &Want, Option<u32>)> = std::iter::repeat_n(Icon::Hideout, w.hideout.len())
        .chain(std::iter::repeat_n(Icon::Quest, w.quests.len()))
        .zip(w.hideout.iter().chain(&w.quests))
        .enumerate()
        .map(|(i, (icon, want))| (icon, want, share(i).or((want.gathered > 0).then_some(want.gathered))))
        .collect();
    // Room for both kinds.
    let levels = w.hideout.len().min(w.lines.saturating_sub(w.quests.len()).max(w.lines / 2));
    let quests = w.hideout.len()..w.hideout.len() + w.quests.len().min(w.lines - levels);
    let (shown, others): (Vec<_>, Vec<_>) = all.into_iter().enumerate().partition(|(i, _)| *i < levels || quests.contains(i));
    let mut rows: Vec<Row> = shown
        .into_iter()
        .map(|(_, (icon, want, got))| {
            let value = if want.key { l.need_key.to_owned() } else { amount(got, want.count) };
            let row = Row::new(&want.name, value).icon(icon);
            // A key is never handed over.
            match want.in_raid {
                _ if !w.fir || want.key => row,
                0 => row.badge(l.need_not_fir, Accent::Muted),
                n if n == want.count => row.badge(l.need_fir, Accent::Best),
                n => row.badge(format!("{n} {}", l.need_fir), Accent::Best),
            }
        })
        .collect();
    if !others.is_empty() {
        let wants = || others.iter().map(|(_, o)| o).filter(|(_, want, _)| !want.key);
        let count: u32 = wants().map(|(_, want, _)| want.count).sum();
        let got = wants().filter_map(|(_, _, got)| *got).reduce(|a, b| a + b);
        let value = if count > 0 { amount(got, count) } else { String::new() };
        rows.push(Row::new(l.need_more.replace("{}", &others.len().to_string()), value));
    }
    rows
}

/// How many each level, then each quest, has: what the tracker says is gathered,
/// then the rest of the stash, the first ones first. What must be found in raid
/// takes only such items, and the other uses leave them for it as long as they
/// can.
fn shares(have: Owned, hideout: &[Want], quests: &[Want]) -> Vec<u32> {
    let wants: Vec<&Want> = hideout.iter().chain(quests).collect();
    let mut found = have.found_in_raid.min(have.total);
    let mut others = have.total - found;
    let mut take = |from_found: bool, n: u32| {
        let pool = if from_found { &mut found } else { &mut others };
        let got = n.min(*pool);
        *pool -= got;
        got
    };
    // Gathered: those to find in raid, and the others.
    let gathered = |w: &Want| (w.gathered.min(w.in_raid), w.gathered.saturating_sub(w.in_raid));
    let mut shares: Vec<u32> = wants.iter().map(|w| w.gathered).collect();
    // The items already gathered are in the stash too: they serve only once.
    let mut unseen: Vec<u32> = Vec::new();
    for w in &wants {
        let (in_raid, any) = gathered(w);
        take(true, in_raid);
        unseen.push(any - take(false, any));
    }
    for (w, share) in wants.iter().zip(&mut shares).filter(|(w, _)| !w.key) {
        *share += take(true, w.in_raid - gathered(w).0);
    }
    for n in unseen {
        take(true, n);
    }
    for (w, share) in wants.iter().zip(&mut shares).filter(|(w, _)| !w.key) {
        let missing = w.count - w.in_raid - gathered(w).1;
        let got = take(false, missing);
        *share += got + take(true, missing - got);
    }
    shares
}

/// Price card of an identified item.
pub fn price_card(p: &PriceInput) -> Card {
    let (l, s, item) = (p.labels, p.summary, p.item);
    let slots = u64::from(s.slots.max(1));
    let per_slot = |v: u64| format!("{}{}", rub(v / slots), l.per_slot);
    let mut rows = Vec::new();
    let ammo = p.ammo.as_ref().filter(|_| p.fields.ammo_keep);
    if let Some(a) = ammo {
        if p.ammo_card.penetration {
            let around = p.ammo_card.neighbors;
            rows.extend(a.better.filter(|_| around).map(|n| neighbor_row("▲", &n)));
            rows.push(ammo_row(a, around, l));
            rows.extend(a.worse.filter(|_| around).map(|n| neighbor_row("▼", &n)));
        }
        if p.ammo_card.seller {
            rows.extend(locked_row(a, l));
        }
    }
    rows.extend(uses(p.wanted, l));
    let needed = keep(p.wanted, l).filter(|_| p.ident.confidence == Confidence::High).map(|text| (Mark::Needed, text));
    // A doubt on the round marks nothing: the same short name exists in several
    // calibers. A doubt that does not change the verdict does not matter here.
    let banner = ammo.filter(|_| p.ammo_sure).and_then(|a| {
        let text = match (a.verdict, a.locked) {
            (AmmoVerdict::Rare, Some(_)) => l.ammo_keep_locked,
            (AmmoVerdict::Rare, None) => l.ammo_keep_rare,
            (AmmoVerdict::BestOnSale, _) => l.ammo_keep_best,
            (AmmoVerdict::Ordinary, _) => l.ammo_skip,
        };
        let band = band(p.ammo_card, a.verdict);
        band.show.then(|| (mark(a.verdict).unwrap_or(Mark::Skip), band.text_or(text).to_owned()))
    });
    // A round to keep anyway says why first; one to leave does not hide a need.
    let banner = match banner {
        Some((Mark::Skip, _)) | None => needed.or(banner),
        keep => keep,
    };
    // No "sell" under "keep".
    if p.fields.advice
        && banner.as_ref().is_none_or(|(mark, _)| *mark == Mark::Skip)
        && let Some(row) = advice_row(s, p.rules, l)
    {
        rows.push(row);
    }

    match &s.flea {
        Some(f) => {
            if p.fields.flea_recent {
                let v = f.last_low.unwrap_or(f.reference);
                let mut row = Row::new(l.flea_recent, rub(v));
                if s.best == BestSale::Flea {
                    row = row.accent(Accent::Best);
                }
                if p.fields.per_slot && slots > 1 {
                    row = row.detail(per_slot(v));
                }
                rows.push(row);
            }
            if p.fields.avg24h
                && let Some(avg) = f.avg24h
            {
                let mut row = Row::new(l.avg24h, rub(avg));
                if p.fields.change_48h
                    && let Some(c) = f.change_48h_percent
                {
                    row = row.detail(trend(c, l));
                }
                rows.push(row);
            }
            if p.fields.flea_fee
                && let Some(fee) = f.fee
            {
                rows.push(Row::new(l.flea_fee, rub(fee)).detail(format!("{} {}", l.net, rub(f.net))));
            }
        }
        None if s.flea_banned => rows.push(Row::new(l.flea, l.flea_banned).accent(Accent::Bad)),
        None => rows.push(Row::new(l.flea, l.no_price).accent(Accent::Muted)),
    }

    if p.fields.best_trader {
        match &s.best_trader {
            Some(t) => {
                let price = money(t.price, &t.currency);
                let mut row = Row::new(t.trader_name.clone(), if t.estimate { format!("≈ {price}") } else { price });
                if s.best == BestSale::Trader {
                    row = row.accent(Accent::Best);
                }
                if t.currency != "RUB" {
                    row = row.detail(format!("≈ {}", rub(t.price_rub)));
                } else if p.fields.per_slot && slots > 1 {
                    row = row.detail(per_slot(t.price_rub));
                }
                rows.push(row);
            }
            None => rows.push(Row::new(l.traders, l.no_trader).accent(Accent::Muted)),
        }
    }

    let mut subtitle = Vec::new();
    if p.fields.subtitle {
        if !item.short_name.is_empty() && item.short_name != item.display_name() {
            subtitle.push(item.short_name.clone());
        }
        subtitle.push(format!("{}×{}", item.width.max(1), item.height.max(1)));
        subtitle.push(l.game_mode(p.catalog.mode()).to_owned());
    }

    let mut footer = Vec::new();
    if p.ident.confidence == Confidence::Low {
        let mut line = format!("{} ({}\u{202F}%)", l.uncertain, (p.ident.score * 100.0).round());
        let others: Vec<String> =
            p.ident.alternatives.iter().filter_map(|m| p.catalog.item(m.item_index)).map(|i| i.display_name()).take(2).collect();
        if !others.is_empty() {
            line.push_str(&format!(" · {}", l.pair(l.others, &others.join(", "))));
        }
        footer.push(line);
    }
    if p.fields.ammo_keep && p.ammo.is_none() && p.ident.sure_round(p.catalog) && ts_core::ammo::compared_round(item, p.catalog).is_some() {
        footer.push(format!("{} ({})", l.ammo_not_judged, l.game_mode(p.catalog.mode())));
    }
    let mut freshness = Vec::new();
    if p.fields.freshness
        && let Some(u) = s.flea.as_ref().and_then(|f| f.updated).or(item.updated)
    {
        freshness.push(l.ago(&l.elapsed(u, p.now)));
    }
    if p.fields.freshness && p.catalog.origin() == DataOrigin::Snapshot {
        freshness.push(l.offline_data.to_owned());
    }
    if !freshness.is_empty() {
        footer.push(freshness.join(" · "));
    }

    Card {
        banner,
        title: item.display_name(),
        subtitle: (!subtitle.is_empty()).then(|| subtitle.join(" · ")),
        rows,
        footer: (!footer.is_empty()).then(|| footer.join("\n")),
        tone: if p.ident.confidence == Confidence::High { Tone::Normal } else { Tone::Uncertain },
    }
}

/// Mark of the rounds worth keeping. The others are only told on the card: a
/// mark on every label would hide the useful ones.
pub fn mark(v: AmmoVerdict) -> Option<Mark> {
    match v {
        AmmoVerdict::Rare => Some(Mark::Rare),
        AmmoVerdict::BestOnSale => Some(Mark::BestOnSale),
        AmmoVerdict::Ordinary => None,
    }
}

/// Settings of the band of a verdict.
pub fn band(s: &AmmoCardSettings, v: AmmoVerdict) -> &Band {
    match v {
        AmmoVerdict::Rare => &s.rare,
        AmmoVerdict::BestOnSale => &s.best,
        AmmoVerdict::Ordinary => &s.skip,
    }
}

/// Color of a round: the one of its band.
fn accent(v: AmmoVerdict) -> Accent {
    match v {
        AmmoVerdict::Rare => Accent::Best,
        AmmoVerdict::BestOnSale => Accent::Good,
        AmmoVerdict::Ordinary => Accent::Muted,
    }
}

/// The round just better or just worse: "▲ BS   54".
fn neighbor_row(arrow: &str, n: &Neighbor) -> Row {
    Row::new(format!("{arrow} {}", n.item.short_name), n.stats.penetration.to_string()).colored(accent(n.verdict))
}

/// Penetration of the round, next to the best one on sale: "44 · on sale: 31 (M855)".
/// Not repeated when that one is already a line `around` it.
fn ammo_row(a: &AmmoAdvice, around: bool, l: &Labels) -> Row {
    let row = Row::new(l.penetration, a.stats.penetration.to_string());
    let row = if a.verdict == AmmoVerdict::Ordinary { row } else { row.colored(accent(a.verdict)) };
    let shown = |best: &Item| around && [a.better, a.worse].into_iter().flatten().any(|n| n.item.id == best.id);
    match (a.verdict, a.best) {
        (AmmoVerdict::BestOnSale, _) => row,
        (_, Some((best, _))) if shown(best) => row,
        (_, None) => row.detail(l.ammo_none_on_sale),
        (_, Some((best, stats))) => row.detail(l.pair(l.ammo_on_sale, &format!("{} ({})", stats.penetration, best.short_name))),
    }
}

/// Who sells the round once unlocked: "Sold by   Peacekeeper 4 · quest not done: The Cleaner".
fn locked_row(a: &AmmoAdvice, l: &Labels) -> Option<Row> {
    let offer = a.locked?;
    let row = Row::new(l.ammo_sold_by, format!("{} {}", offer.trader, offer.level));
    Some(match offer.quest {
        Some(quest) => row.detail(l.pair(l.ammo_quest_left, quest)),
        None => row.detail(l.ammo_level_left),
    })
}

/// Confirms the price put on the clipboard.
pub fn copied_card(read: u64, copied: u64, l: &Labels) -> Card {
    let footer = (read != copied).then(|| format!("{} {}", l.price_read, group_thousands(read)));
    Card::message(format!("{} {}", group_thousands(copied), l.price_copied), footer, Tone::Normal)
}

/// Twins whose prices are further apart than this get no price.
const TWIN_SPREAD: f64 = 1.25;

/// Label of an item of the stash: where to sell it, and the price there.
/// `twins`: other items it may be. With about the same price, the label shows
/// it as uncertain; otherwise only the tooltip can tell, and the label says so.
pub fn price_tag(cell: Rect, s: &PriceSummary, twins: &[PriceSummary], mark: Option<Mark>, icons: Vec<Icon>, l: &Labels) -> Tag {
    let (kind, mut place, value) = sale(s, l);
    if let Some(m) = mark {
        place = if m == Mark::Rare { l.stash_keep_rare } else { l.stash_keep_best }.to_owned();
    }
    if !twins.iter().map(|t| sale(t, l)).all(|(k, _, v)| k == kind && close(v, value)) {
        return Tag {
            cell,
            kind: TagKind::Unknown,
            place: if mark.is_some() { place } else { l.stash_hover.to_owned() },
            price: "?".to_owned(),
            mark,
            icons,
            outline: None,
        };
    }
    let mut price = value.map_or_else(|| "–".to_owned(), |v| compact(v, if l.decimal_comma { ',' } else { '.' }));
    if !twins.is_empty() {
        price.push_str(" ?");
    }
    Tag { cell, kind, place, price, mark, icons, outline: None }
}

/// What to do with an item of the stash.
pub fn sort(item: &Item, w: &Wanted, round: Option<AmmoVerdict>, sell_mods: bool) -> Outline {
    use ts_core::ItemFlags as F;
    if !w.quests.is_empty() {
        return Outline::Quest;
    }
    if !w.hideout.is_empty() {
        return Outline::Hideout;
    }
    // Weapons, gear, medicine, food, keys, containers: up to the player.
    let loot = item.flags.contains(F::BARTER) || (sell_mods && item.flags.contains(F::MODS));
    let poor_round = round == Some(AmmoVerdict::Ordinary);
    let kept = [F::KEYS, F::CONTAINER, F::GUN].into_iter().any(|f| item.flags.contains(f));
    if (loot || poor_round) && !kept { Outline::Sell } else { Outline::Keep }
}

/// Label of the "what to sell" view. `price`: label of the same item with its
/// price; `gathered`: [`Wanted::progress`].
pub fn sort_tag(price: Tag, outline: Outline, gathered: String) -> Tag {
    let price = Tag { mark: None, outline: Some(outline), ..price };
    match outline {
        // Nobody buys it: only the frame.
        Outline::Sell if price.kind == TagKind::Worthless => Tag { place: String::new(), price: String::new(), icons: Vec::new(), ..price },
        Outline::Sell => Tag { icons: Vec::new(), ..price },
        Outline::Quest | Outline::Hideout => Tag { place: gathered, price: String::new(), ..price },
        _ => Tag { place: String::new(), price: String::new(), icons: Vec::new(), ..price },
    }
}

/// Label of a key: the maps it is for. `next`: map of the next raid, `quest`:
/// a quest still wants the key.
pub fn key_tag(cell: Rect, maps: &[&str], here: Option<bool>, quest: bool) -> Tag {
    let outline = match (here, quest) {
        (Some(false), _) => Some(Outline::Elsewhere),
        (_, true) => Some(Outline::Quest),
        (Some(true), false) => Some(Outline::Here),
        (None, false) => None,
    };
    let place = match maps {
        [] => "?".to_owned(),
        // Told by the frame.
        _ if here == Some(true) => String::new(),
        [first] => (*first).to_owned(),
        [first, others @ ..] => format!("{first} +{}", others.len()),
    };
    let icons = if quest { vec![Icon::Quest] } else { Vec::new() };
    Tag { cell, kind: TagKind::Unknown, place, price: String::new(), mark: None, icons, outline }
}

/// Where an item sells best, and its price there.
fn sale(s: &PriceSummary, l: &Labels) -> (TagKind, String, Option<u64>) {
    match (s.advice.sell, &s.flea, &s.best_trader) {
        (BestSale::Flea, Some(f), _) => (TagKind::Flea, l.flea.to_owned(), Some(f.reference)),
        (BestSale::Trader, _, Some(t)) => (TagKind::Trader, t.trader_name.clone(), Some(t.price_rub)),
        _ => (TagKind::Worthless, l.no_price.to_owned(), None),
    }
}

fn close(a: Option<u64>, b: Option<u64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.max(b) as f64 <= a.min(b) as f64 * TWIN_SPREAD,
        (a, b) => a == b,
    }
}

/// Sale advice, at the top of the card: "Sell  Flea  +12 400 ₽ net · +38 %"
/// or "Sell  Therapist  flea +6 % (threshold 10 %)".
fn advice_row(s: &PriceSummary, rules: &SellRules, l: &Labels) -> Option<Row> {
    let a = &s.advice;
    let trader = s.best_trader.as_ref().map(|t| t.trader_name.clone());
    let gain = a.flea_gain.unwrap_or(0);
    let pct = a.flea_gain_percent.unwrap_or(0.0);
    let signed_rub = |v: i64| format!("{}{}", if v < 0 { "−" } else { "+" }, rub(v.unsigned_abs()));
    let (value, detail) = match a.reason {
        AdviceReason::FleaWorthIt => (l.flea.to_owned(), Some(format!("{} {} · {}", signed_rub(gain), l.net, percent(pct, true, l)))),
        AdviceReason::NoTrader => (l.flea.to_owned(), Some(l.no_trader_short.to_owned())),
        AdviceReason::BelowPercent => (
            trader?,
            Some(format!(
                "{} {} ({} {})",
                l.flea.to_lowercase(),
                percent(pct, true, l),
                l.threshold,
                percent(rules.min_gain_percent, false, l)
            )),
        ),
        AdviceReason::BelowAmount => {
            (trader?, Some(format!("{} {} ({} {})", l.flea.to_lowercase(), signed_rub(gain), l.threshold, rub(rules.min_gain_rub))))
        }
        AdviceReason::TraderPaysMore => (trader?, Some(format!("{} {} {}", l.flea.to_lowercase(), signed_rub(gain), l.net))),
        // The flea row right below already says why.
        AdviceReason::FleaBanned | AdviceReason::NoFleaPrice => (trader?, None),
        AdviceReason::NoPrice => return None,
    };
    let row = Row::new(l.sell, value).accent(Accent::Best);
    Some(match detail {
        Some(d) => row.detail(d),
        None => row,
    })
}

/// "+38 %" (or "10 %" without a sign), with a decimal only below 10 %.
fn percent(v: f32, signed: bool, l: &Labels) -> String {
    let sign = match (signed, v < 0.0) {
        (true, true) => "−",
        (true, false) => "+",
        _ => "",
    };
    let a = v.abs();
    let n = if a < 9.95 && a.fract() > 0.05 { format!("{a:.1}") } else { format!("{a:.0}") };
    format!("{sign}{}\u{202F}%", if l.decimal_comma { n.replace('.', ",") } else { n })
}

/// 48 h trend: "▲ 3,4 %".
fn trend(change: f32, l: &Labels) -> String {
    let (arrow, v) = match change {
        c if c >= 0.05 => ("▲", c),
        c if c <= -0.05 => ("▼", -c),
        _ => ("=", 0.0),
    };
    let n = format!("{v:.1}");
    format!("{arrow} {}\u{202F}%", if l.decimal_comma { n.replace('.', ",") } else { n })
}

/// Why no price can be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    NothingFound,
    Unreadable,
    /// Several items could match: the tooltip settles it.
    Doubtful,
    Unknown(String),
    DataLoading,
    OutsideGame,
    Capture,
}

pub fn failure_card(f: &Failure, l: &Labels) -> Card {
    let (title, footer) = match f {
        Failure::NothingFound => (l.nothing_found.to_owned(), Some(l.nothing_hint.to_owned())),
        Failure::Unreadable => (l.unreadable.to_owned(), Some(l.unreadable_hint.to_owned())),
        Failure::Doubtful => (l.uncertain.to_owned(), Some(l.unreadable_hint.to_owned())),
        Failure::Unknown(text) => (l.unknown_item.to_owned(), Some(l.quote(text))),
        Failure::DataLoading => (l.data_loading.to_owned(), None),
        Failure::OutsideGame => (l.outside_game.to_owned(), None),
        Failure::Capture => (l.capture_failed.to_owned(), None),
    };
    Card::message(title, footer, Tone::Error)
}

/// Startup card: shortcuts, mode, language, data status.
pub struct ReadyInput<'a> {
    pub labels: &'a Labels,
    pub scan_key: String,
    pub quick_key: Option<String>,
    pub auto: bool,
    pub mode: GameMode,
    pub game_language: Locale,
    pub status: &'a DataStatus,
    pub warning: Option<&'a str>,
    pub now: i64,
    pub version: &'a str,
    /// Started right after an update.
    pub just_updated: bool,
}

pub fn ready_card(r: &ReadyInput) -> Card {
    let l = r.labels;
    let mut rows = vec![Row::new(l.scan_key, r.scan_key.clone()).accent(Accent::Best)];
    if let Some(k) = &r.quick_key {
        rows.push(Row::new(l.quick_key, k.clone()).accent(Accent::Best));
    }
    rows.push(Row::new(l.auto_scan, l.on_off(r.auto)).accent(if r.auto { Accent::Good } else { Accent::Muted }));
    rows.push(Row::new(l.mode, l.game_mode(r.mode)));
    rows.push(Row::new(l.game_language, r.game_language.native_name()));
    let mut version = Row::new(l.version, r.version);
    if r.just_updated {
        version = version.accent(Accent::Good).detail(l.just_updated);
    }
    rows.push(version);
    let mut footer = vec![data_line(l, r.status, r.now)];
    if let Some(w) = r.warning {
        footer.push(w.to_owned());
    }
    Card {
        banner: None,
        title: l.ready.to_owned(),
        subtitle: None,
        rows,
        footer: Some(footer.join("\n")),
        tone: if r.warning.is_some() || r.status.items == 0 { Tone::Uncertain } else { Tone::Normal },
    }
}

/// "5 462 items · Prices from 3 min ago" (also used for the icon).
pub fn data_line(l: &Labels, s: &DataStatus, now: i64) -> String {
    if s.items == 0 {
        return l.data_loading.to_owned();
    }
    let mut line = format!("{} {}", group_thousands(s.items as u64), l.items);
    if let Some(t) = s.fetched_at {
        line.push_str(" · ");
        line.push_str(&l.ago(&l.elapsed(t, now)));
    }
    if s.origin == DataOrigin::Snapshot {
        line.push_str(" · ");
        line.push_str(l.offline_data);
    }
    line
}

/// Sample card (settings preview), with plausible prices.
pub fn sample_card(fields: OverlayFields, rules: &SellRules, labels: &Labels, mode: GameMode) -> Card {
    use ts_core::{FleaMarket, ItemFlags, Trader, TraderOffer};
    let item = Item {
        id: "sample".into(),
        name: "Graphics card".into(),
        short_name: "GPU".into(),
        normalized_name: "graphics-card".into(),
        width: 2,
        height: 1,
        base_price: 120_000,
        flags: ItemFlags::empty(),
        last_low_price: Some(468_000),
        avg24h_price: Some(472_500),
        low24h_price: None,
        high24h_price: None,
        change_last48h_percent: Some(-1.8),
        last_offer_count: Some(120),
        updated: Some(1_000),
        min_level_for_flea: None,
        sell_to_trader: vec![TraderOffer { trader_id: "t".into(), price: 1_850, currency: "USD".into(), price_rub: 262_700 }],
        grid_image_link: None,
        icon_link: None,
        background_color: None,
        wiki_page: None,
        ammo: None,
        pack_of: None,
        default_preset: None,
    };
    let traders = vec![Trader {
        id: "t".into(),
        name: "Peacekeeper".into(),
        normalized_name: "peacekeeper".into(),
        image_link: None,
        pay_rates: vec![],
        levels: vec![],
    }];
    let catalog = Catalog::new(mode, Locale::En, ts_core::DataOrigin::Network, 1_000, vec![item], traders, FleaMarket::default());
    let it = catalog.item(0).expect("sample item");
    let summary = ts_core::pricing::summarize(it, &catalog, rules, None);
    let ident = Identification { item_index: 0, score: 1.0, confidence: Confidence::High, doubt: None, alternatives: vec![] };
    price_card(&PriceInput {
        item: it,
        summary: &summary,
        ident: &ident,
        catalog: &catalog,
        fields,
        rules,
        ammo: None,
        ammo_sure: false,
        ammo_card: &AmmoCardSettings::default(),
        wanted: &Wanted::default(),
        labels,
        now: 1_000 + 180,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::labels::for_locale;
    use ts_core::matcher::NameField;
    use ts_core::{FleaMarket, ItemFlags, Match, Trader, TraderOffer};

    pub(crate) fn item() -> Item {
        Item {
            id: "salewa".into(),
            name: "Salewa first aid kit".into(),
            short_name: "Salewa".into(),
            normalized_name: "salewa-first-aid-kit".into(),
            width: 1,
            height: 2,
            base_price: 21_000,
            flags: ItemFlags::empty(),
            last_low_price: Some(21_500),
            avg24h_price: Some(22_870),
            low24h_price: None,
            high24h_price: None,
            change_last48h_percent: Some(3.44),
            last_offer_count: Some(40),
            updated: Some(1_000),
            min_level_for_flea: None,
            sell_to_trader: vec![TraderOffer { trader_id: "t".into(), price: 14_200, currency: "RUB".into(), price_rub: 14_200 }],
            grid_image_link: None,
            icon_link: None,
            background_color: None,
            wiki_page: None,
            ammo: None,
            pack_of: None,
            default_preset: None,
        }
    }

    fn catalog(items: Vec<Item>) -> Catalog {
        let traders = vec![Trader {
            id: "t".into(),
            name: "Therapist".into(),
            normalized_name: "therapist".into(),
            image_link: None,
            pay_rates: vec![],
            levels: vec![],
        }];
        Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 1_000, items, traders, FleaMarket::default())
    }

    fn ident(confidence: Confidence, alternatives: Vec<Match>) -> Identification {
        Identification {
            item_index: 0,
            score: if confidence == Confidence::High { 0.97 } else { 0.71 },
            confidence,
            doubt: None,
            alternatives,
        }
    }

    #[test]
    fn copied_price() {
        let fr = for_locale(Locale::Fr);
        let card = copied_card(49_233, 49_200, fr);
        assert_eq!(card.title, "49\u{202F}200 copié");
        assert_eq!(card.footer.as_deref(), Some("Prix lu : 49\u{202F}233"));
        // Already round: nothing more to say.
        assert_eq!(copied_card(500, 500, fr).footer, None);
    }

    #[test]
    fn stash_labels() {
        let rules = SellRules::default();
        let trader_only = |price: u64| Item {
            last_low_price: None,
            avg24h_price: None,
            sell_to_trader: vec![TraderOffer { trader_id: "t".into(), price, currency: "RUB".into(), price_rub: price }],
            ..item()
        };
        let worthless = Item { last_low_price: None, avg24h_price: None, sell_to_trader: vec![], ..item() };
        let c = catalog(vec![item(), trader_only(46_900), trader_only(52_000), trader_only(90_000), worthless]);
        let price = |i: usize| ts_core::pricing::summarize(c.item(i).unwrap(), &c, &rules, None);
        let fr = for_locale(Locale::Fr);
        let label = |i: usize, twins: &[usize]| {
            let twins: Vec<_> = twins.iter().map(|&t| price(t)).collect();
            let t = price_tag(Rect::new(0, 0, 84, 84), &price(i), &twins, None, Vec::new(), fr);
            (t.kind, t.place, t.price)
        };
        assert_eq!(label(0, &[]), (TagKind::Flea, "Flea".into(), "21,5k".into()));
        assert_eq!(label(1, &[]), (TagKind::Trader, "Therapist".into(), "46,9k".into()));
        assert_eq!(label(4, &[]).0, TagKind::Worthless);
        // A twin at about the same price: shown, as uncertain.
        assert_eq!(label(1, &[2]), (TagKind::Trader, "Therapist".into(), "46,9k ?".into()));
        // Twice the price, or another place to sell: no price at all.
        assert_eq!(label(1, &[2, 3]), (TagKind::Unknown, "Survoler".into(), "?".into()));
        assert_eq!(label(1, &[0]).0, TagKind::Unknown);
        assert_eq!(label(1, &[4]).0, TagKind::Unknown);
    }

    #[test]
    fn rounds_worth_keeping_have_a_banner() {
        let stats = |penetration| ts_core::AmmoStats {
            caliber: "Caliber545x39".into(),
            projectiles: 1,
            damage: 45,
            penetration,
            armor_damage: 40,
            fragmentation: 0.2,
            speed: 900,
            offers: vec![],
        };
        let c = catalog(vec![item(), Item { short_name: "BT".into(), ..item() }]);
        let (rare, sold) = (stats(54), stats(37));
        let custom = |ammo_card: &AmmoCardSettings, verdict, known: bool, confidence, fields| {
            let best = known.then(|| (c.item(1).unwrap(), &sold));
            let worse = best.map(|(item, stats)| Neighbor { item, stats, verdict: AmmoVerdict::BestOnSale });
            price_card(&PriceInput {
                item: c.item(0).unwrap(),
                summary: &ts_core::pricing::summarize(c.item(0).unwrap(), &c, &SellRules::default(), None),
                ident: &ident(confidence, vec![]),
                catalog: &c,
                fields,
                rules: &SellRules::default(),
                ammo: Some(AmmoAdvice { verdict, stats: &rare, best, locked: None, better: None, worse }),
                ammo_sure: confidence == Confidence::High,
                ammo_card,
                wanted: &Wanted::default(),
                labels: for_locale(Locale::Fr),
                now: 1_000,
            })
        };
        // No trader level known: the missing band is explained.
        let unjudged = |fields, confidence| {
            let c = catalog(vec![Item { ammo: Some(rare.clone()), ..item() }]);
            let item = c.item(0).unwrap();
            price_card(&PriceInput {
                item,
                summary: &ts_core::pricing::summarize(item, &c, &SellRules::default(), None),
                ident: &ident(confidence, vec![]),
                catalog: &c,
                fields,
                rules: &SellRules::default(),
                ammo: None,
                ammo_sure: false,
                ammo_card: &AmmoCardSettings::default(),
                wanted: &Wanted::default(),
                labels: for_locale(Locale::Fr),
                now: 1_000,
            })
        };
        let says = |card: &Card| card.footer.as_deref().unwrap_or_default().contains("niveau de marchand inconnu (PvP)");
        let silent = unjudged(OverlayFields::default(), Confidence::High);
        assert!(silent.banner.is_none() && says(&silent), "{:?}", silent.footer);
        assert!(!says(&unjudged(OverlayFields { ammo_keep: false, ..OverlayFields::default() }, Confidence::High)));

        let default = AmmoCardSettings::default();
        let card = |verdict, known, confidence, fields| custom(&default, verdict, known, confidence, fields);
        let all = OverlayFields::default();
        // Each band can be hidden or reworded, and the rows can go.
        let mine = AmmoCardSettings {
            rare: Band { show: true, text: " Mine ".into() },
            skip: Band { show: false, ..Band::default() },
            penetration: false,
            ..AmmoCardSettings::default()
        };
        let of = |verdict| custom(&mine, verdict, true, Confidence::High, all);
        assert_eq!(of(AmmoVerdict::Rare).banner, Some((Mark::Rare, "Mine".into())));
        assert_eq!(of(AmmoVerdict::Ordinary).banner, None);
        assert_eq!(of(AmmoVerdict::BestOnSale).banner, card(AmmoVerdict::BestOnSale, true, Confidence::High, all).banner);
        assert!(of(AmmoVerdict::Rare).rows.iter().all(|r| r.label != "Pénétration"));
        let keep = card(AmmoVerdict::Rare, true, Confidence::High, all);
        assert_eq!(keep.banner.as_ref().unwrap().0, Mark::Rare);
        // The best round on sale is said once: as a neighbor, or as a detail.
        assert_eq!((keep.rows[0].value.as_str(), keep.rows[0].detail.as_deref()), ("54", None));
        let alone = AmmoCardSettings { neighbors: false, ..AmmoCardSettings::default() };
        let alone = custom(&alone, AmmoVerdict::Rare, true, Confidence::High, all);
        assert_eq!(alone.rows[0].detail.as_deref(), Some("max. en vente : 37 (BT)"));
        assert!(alone.rows.iter().all(|r| !r.label.contains('▼')));
        assert_eq!(card(AmmoVerdict::Rare, false, Confidence::High, all).rows[0].detail.as_deref(), Some("aucune en vente"));
        assert_eq!(card(AmmoVerdict::BestOnSale, true, Confidence::High, all).banner.unwrap().0, Mark::BestOnSale);
        // The round below it, in the color of its own band.
        assert_eq!(keep.rows[1], Row::new("▼ BT", "37").colored(Accent::Good));
        // "Keep" and "sell" never show together.
        assert!(keep.rows.iter().all(|r| r.label != "Vendre"));
        let ordinary = card(AmmoVerdict::Ordinary, true, Confidence::High, all);
        assert_eq!(ordinary.banner.as_ref().unwrap().0, Mark::Skip);
        assert!(ordinary.rows.iter().any(|r| r.label == "Vendre"));
        // A doubtful read marks nothing, and the option turns it all off.
        assert_eq!(card(AmmoVerdict::Rare, true, Confidence::Low, all).banner, None);
        let off = card(AmmoVerdict::Rare, true, Confidence::High, OverlayFields { ammo_keep: false, ..all });
        assert!(off.banner.is_none() && off.rows.iter().all(|r| r.label != "Pénétration"));
    }

    #[test]
    fn price_card_in_french() {
        let c = catalog(vec![item()]);
        let it = c.item(0).unwrap();
        let summary = ts_core::pricing::summarize(it, &c, &SellRules::default(), None);
        let id = ident(Confidence::High, vec![]);
        let card = price_card(&PriceInput {
            item: it,
            summary: &summary,
            ident: &id,
            catalog: &c,
            fields: OverlayFields::default(),
            rules: &SellRules::default(),
            ammo: None,
            ammo_sure: false,
            ammo_card: &AmmoCardSettings::default(),
            wanted: &Wanted::default(),
            labels: for_locale(Locale::Fr),
            now: 1_000 + 360,
        });
        assert_eq!(card.title, "Salewa first aid kit");
        assert_eq!(card.subtitle.as_deref(), Some("Salewa · 1×2 · PvP"));
        let seasonal = Catalog::empty(GameMode::Season, Locale::Fr);
        let card_of = |labels| {
            price_card(&PriceInput {
                item: it,
                summary: &summary,
                ident: &id,
                catalog: &seasonal,
                fields: OverlayFields::default(),
                rules: &SellRules::default(),
                ammo: None,
                ammo_sure: false,
                ammo_card: &AmmoCardSettings::default(),
                wanted: &Wanted::default(),
                labels,
                now: 1_000 + 360,
            })
        };
        assert_eq!(card_of(for_locale(Locale::Fr)).subtitle.as_deref(), Some("Salewa · 1×2 · PvP saisonnier"));
        assert_eq!(card.tone, Tone::Normal);
        // Advice at the top: after the fee, the flea pays well above the 10 % threshold.
        let advice = &card.rows[0];
        assert_eq!((advice.label.as_str(), advice.value.as_str()), ("Vendre", "Flea"));
        let f = summary.flea.as_ref().unwrap();
        let gain = f.net - 14_200;
        let detail = advice.detail.clone().unwrap();
        assert!(detail.starts_with(&format!("+{} net · +", ts_core::format::rub(gain))), "{detail}");
        let flea = &card.rows[1];
        assert_eq!(flea.value, "21\u{202F}500 ₽");
        assert_eq!(flea.detail.as_deref(), Some("10\u{202F}750 ₽/case"));
        assert_eq!(card.rows[2].detail.as_deref(), Some("▲ 3,4\u{202F}%"));
        let trader = card.rows.iter().find(|r| r.label == "Therapist").unwrap();
        assert_eq!(trader.value, "14\u{202F}200 ₽");
        // The flea pays more than the trader, even after the fees.
        assert_eq!(flea.accent, Accent::Best);
        assert_eq!(card.footer.as_deref(), Some("Prix relevés il y a 6 min"));
    }

    #[test]
    fn uncertain_card_lists_other_candidates() {
        let mut other = item();
        other.id = "grizzly".into();
        other.name = "Grizzly medical kit".into();
        let c = catalog(vec![item(), other]);
        let it = c.item(0).unwrap();
        let summary = ts_core::pricing::summarize(it, &c, &SellRules::default(), None);
        let id = ident(Confidence::Low, vec![Match { item_index: 1, field: NameField::Name, score: 0.68 }]);
        let card = price_card(&PriceInput {
            item: it,
            summary: &summary,
            ident: &id,
            catalog: &c,
            fields: OverlayFields::default(),
            rules: &SellRules::default(),
            ammo: None,
            ammo_sure: false,
            ammo_card: &AmmoCardSettings::default(),
            wanted: &Wanted::default(),
            labels: for_locale(Locale::En),
            now: 1_000,
        });
        assert_eq!(card.tone, Tone::Uncertain);
        let footer = card.footer.unwrap();
        assert!(footer.starts_with("Uncertain read (71\u{202F}%) · others: Grizzly medical kit"), "{footer}");
    }

    #[test]
    fn banned_items_say_so() {
        let mut banned = item();
        banned.flags.insert(ItemFlags::NO_FLEA);
        let c = catalog(vec![banned]);
        let it = c.item(0).unwrap();
        let summary = ts_core::pricing::summarize(it, &c, &SellRules::default(), None);
        let id = ident(Confidence::High, vec![]);
        let card = price_card(&PriceInput {
            item: it,
            summary: &summary,
            ident: &id,
            catalog: &c,
            fields: OverlayFields::default(),
            rules: &SellRules::default(),
            ammo: None,
            ammo_sure: false,
            ammo_card: &AmmoCardSettings::default(),
            wanted: &Wanted::default(),
            labels: for_locale(Locale::Fr),
            now: 1_000,
        });
        assert_eq!(card.rows[0].value, "Therapist");
        // Said once, on the flea row.
        assert_eq!(card.rows[0].detail, None);
        assert_eq!(card.rows[1].value, "Interdit");
        assert_eq!(card.rows[1].accent, Accent::Bad);
        assert_eq!(card.rows[2].accent, Accent::Best);
    }

    #[test]
    fn below_threshold_recommends_the_trader() {
        let c = catalog(vec![item()]);
        let it = c.item(0).unwrap();
        let rules = SellRules { min_gain_percent: 50.0, ..SellRules::default() };
        let summary = ts_core::pricing::summarize(it, &c, &rules, None);
        let id = ident(Confidence::High, vec![]);
        let card = price_card(&PriceInput {
            item: it,
            summary: &summary,
            ident: &id,
            catalog: &c,
            fields: OverlayFields::default(),
            rules: &rules,
            ammo: None,
            ammo_sure: false,
            ammo_card: &AmmoCardSettings::default(),
            wanted: &Wanted::default(),
            labels: for_locale(Locale::Fr),
            now: 1_000,
        });
        let advice = &card.rows[0];
        assert_eq!(advice.value, "Therapist");
        let pct = summary.advice.flea_gain_percent.unwrap().round();
        assert_eq!(advice.detail.as_deref(), Some(format!("flea +{pct}\u{202F}% (seuil 50\u{202F}%)").as_str()));
        // The trader row turns gold, the flea row no longer does.
        assert_eq!(card.rows.iter().find(|r| r.label == "Therapist").unwrap().accent, Accent::Best);
        assert_eq!(card.rows[1].accent, Accent::Normal);

        // The advice can be hidden.
        let fields = OverlayFields { advice: false, ..OverlayFields::default() };
        let card = price_card(&PriceInput {
            item: it,
            summary: &summary,
            ident: &id,
            catalog: &c,
            fields,
            rules: &rules,
            ammo: None,
            ammo_sure: false,
            ammo_card: &AmmoCardSettings::default(),
            wanted: &Wanted::default(),
            labels: for_locale(Locale::Fr),
            now: 1_000,
        });
        assert_ne!(card.rows[0].label, "Vendre");
    }

    #[test]
    fn failures_have_a_hint() {
        let card = failure_card(&Failure::Unknown("Sa1ewa".into()), for_locale(Locale::Fr));
        assert_eq!(card.tone, Tone::Error);
        assert_eq!(card.footer.as_deref(), Some("« Sa1ewa »"));
    }

    /// Every kind of card, in both languages, for a manual review.
    #[test]
    #[ignore = "writes images for a manual review"]
    fn review_cards() {
        let dir = std::path::PathBuf::from(std::env::var("RUBLENS_SHOTS").expect("RUBLENS_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = ts_config::Settings::default();
        let mut compact = settings.clone();
        compact.overlay.density = ts_config::Density::Compact;
        let save = |card: &Card, s: &ts_config::Settings, name: &str| {
            crate::app::save_card(card, &crate::app::style(s), &dir.join(format!("{name}.png"))).unwrap();
        };
        let mut other = item();
        other.id = "grizzly".into();
        other.name = "Grizzly medical kit".into();
        let mut banned = item();
        banned.id = "banned".into();
        banned.flags.insert(ItemFlags::NO_FLEA);
        let c = catalog(vec![item(), other, banned]);
        for locale in [Locale::En, Locale::Fr] {
            let l = for_locale(locale);
            let code = locale.code();
            let price = |index: usize, id: &Identification| {
                let it = c.item(index).unwrap();
                let summary = ts_core::pricing::summarize(it, &c, &SellRules::default(), None);
                price_card(&PriceInput {
                    item: it,
                    summary: &summary,
                    ident: id,
                    catalog: &c,
                    fields: OverlayFields::default(),
                    rules: &SellRules::default(),
                    ammo: None,
                    ammo_sure: false,
                    ammo_card: &AmmoCardSettings::default(),
                    wanted: &Wanted::default(),
                    labels: l,
                    now: 1_000 + 360,
                })
            };
            save(&price(0, &ident(Confidence::High, vec![])), &settings, &format!("{code}-price"));
            save(&price(0, &ident(Confidence::High, vec![])), &compact, &format!("{code}-price-compact"));
            let summary = ts_core::pricing::summarize(c.item(0).unwrap(), &c, &SellRules::default(), None);
            let needed = price_card(&PriceInput {
                item: c.item(0).unwrap(),
                summary: &summary,
                ident: &ident(Confidence::High, vec![]),
                catalog: &c,
                fields: OverlayFields::default(),
                rules: &SellRules::default(),
                ammo: None,
                ammo_sure: false,
                ammo_card: &AmmoCardSettings::default(),
                wanted: &needed_for_all(),
                labels: l,
                now: 1_000 + 360,
            });
            save(&needed, &settings, &format!("{code}-needed"));
            let doubt = ident(Confidence::Low, vec![Match { item_index: 1, field: NameField::Name, score: 0.68 }]);
            save(&price(0, &doubt), &settings, &format!("{code}-uncertain"));
            let mut banned_id = ident(Confidence::High, vec![]);
            banned_id.item_index = 2;
            save(&price(2, &banned_id), &settings, &format!("{code}-banned"));
            save(&sample_card(OverlayFields::default(), &SellRules::default(), l, GameMode::Pve), &settings, &format!("{code}-sample"));
            for (f, name) in [
                (Failure::NothingFound, "nothing"),
                (Failure::Unreadable, "unreadable"),
                (Failure::Unknown("Sa1ewa".into()), "unknown"),
                (Failure::DataLoading, "loading"),
            ] {
                save(&failure_card(&f, l), &settings, &format!("{code}-fail-{name}"));
            }
            let status = DataStatus {
                mode: GameMode::Regular,
                locale: Locale::En,
                origin: DataOrigin::Network,
                items: 5_462,
                fetched_at: Some(1_000),
                last_attempt: None,
                last_error: None,
                consecutive_failures: 0,
            };
            let ready = |warning| {
                ready_card(&ReadyInput {
                    labels: l,
                    scan_key: "F4".into(),
                    quick_key: Some("Shift+click".into()),
                    auto: true,
                    mode: GameMode::Regular,
                    game_language: Locale::En,
                    status: &status,
                    warning,
                    now: 1_000 + 180,
                    version: "0.1.0",
                    just_updated: false,
                })
            };
            save(&ready(None), &settings, &format!("{code}-ready"));
            save(&ready(Some(&l.ocr_missing("fr-FR", "English"))), &settings, &format!("{code}-ready-warning"));
            save(&Card::message(l.pair(l.mode, l.game_mode(GameMode::Season)), None, Tone::Normal), &settings, &format!("{code}-toast"));
        }
    }

    fn needed_for_all() -> Wanted {
        let want = |name: &str, count, in_raid| Want { name: name.into(), count, gathered: 0, in_raid, key: false };
        Wanted {
            hideout: vec![want("Vents 2", 5, 0), want("Bitcoin Farm 1", 15, 0), want("Bitcoin Farm 2", 15, 0)],
            quests: vec![want("Semiconductor Crisis", 2, 2), want("Half-Empty", 10, 10)],
            fir: true,
            known: (true, true),
            lines: 4,
            band: true,
            have: None,
        }
    }

    #[test]
    fn an_item_still_needed_says_keep_and_for_what() {
        let l = crate::labels::for_locale(ts_core::Locale::En);
        let all = needed_for_all();
        let band = |w: Wanted| keep(&w, l).unwrap_or_default();
        assert_eq!(band(all.clone()), "Keep · ×47");
        // Without the tracker, a quest done long ago would say "keep".
        assert_eq!(band(Wanted { known: (false, false), ..all.clone() }), "");
        assert_eq!(band(Wanted { known: (true, false), ..all.clone() }), "Keep · ×35");
        // What the stash holds: out of raid, it only counts for the hideout.
        let have = |total, found_in_raid| Wanted { have: Some(Owned { total, found_in_raid }), ..all.clone() };
        assert_eq!(band(have(12, 3)), "Keep · 12 / 47");
        assert_eq!(band(have(50, 3)), "Enough · 50 / 47");
        let quests = Wanted { hideout: Vec::new(), ..have(50, 3) };
        assert_eq!((quests.progress(), band(quests)), ("3/12".into(), "Keep · 3 / 12".into()));
        assert_eq!((all.progress().as_str(), Wanted::default().progress().as_str()), ("×47", ""));
        assert_eq!(band(Wanted { band: false, ..all }), "");
        assert_eq!(band(Wanted { known: (true, true), band: true, ..Wanted::default() }), "");
    }

    #[test]
    fn each_level_and_quest_has_its_line_and_amount() {
        let l = crate::labels::for_locale(ts_core::Locale::En);
        let all = needed_for_all();
        let lines = |w: &Wanted| -> Vec<(String, String)> { uses(w, l).into_iter().map(|r| (r.label, r.value)).collect() };
        let told = |lines: &[(&str, &str)]| -> Vec<(String, String)> { lines.iter().map(|&(a, b)| (a.into(), b.into())).collect() };
        // Both kinds have their place, and what is left out is counted. The
        // same lines whether the tracker confirms the needs or not.
        let expected = told(&[
            ("Vents 2", "×5"),
            ("Bitcoin Farm 1", "×15"),
            ("Semiconductor Crisis", "×2"),
            ("Half-Empty", "×10"),
            ("Others (1)", "×15"),
        ]);
        assert_eq!(lines(&all), expected);
        assert_eq!(lines(&Wanted { known: (false, false), band: false, ..all.clone() }), expected);
        for n in 1..=8 {
            assert!(uses(&Wanted { lines: n, ..all.clone() }, l).len() <= n + 1, "{n}");
        }
        // The stash fills the first level first. The quests only take what was
        // found in raid.
        let have = Wanted { have: Some(Owned { total: 12, found_in_raid: 3 }), ..all };
        assert_eq!(
            lines(&have),
            told(&[
                ("Vents 2", "5/5"),
                ("Bitcoin Farm 1", "4/15"),
                ("Semiconductor Crisis", "2/2"),
                ("Half-Empty", "1/10"),
                ("Others (1)", "0/15"),
            ])
        );
    }

    #[test]
    fn what_the_tracker_says_is_gathered_still_shows() {
        let l = crate::labels::for_locale(ts_core::Locale::En);
        let want = |name: &str, gathered, count, in_raid| Want { name: name.into(), count, gathered, in_raid, key: false };
        // A real case: every sewing kit gathered, no level built.
        let kits = |total: Option<u32>| Wanted {
            hideout: vec![want("Gear Rack 1", 1, 1, 1), want("Lavatory 2", 2, 2, 0)],
            have: total.map(|total| Owned { total, found_in_raid: 0 }),
            quests: Vec::new(),
            ..needed_for_all()
        };
        let told = |w: &Wanted| (keep(w, l).unwrap_or_default(), uses(w, l).into_iter().map(|r| r.value).collect::<Vec<_>>(), w.progress());
        let expected = |band: &str, progress: &str| (band.to_owned(), vec!["1/1".to_owned(), "2/2".to_owned()], progress.to_owned());
        assert_eq!(told(&kits(None)), expected("Keep · 3 / 3", "3/3"));
        // The stash was only seen in part, then holds more than needed.
        assert_eq!(told(&kits(Some(1))), expected("Keep · 3 / 3", "3/3"));
        assert_eq!(told(&kits(Some(6))), expected("Enough · 6 / 3", "6/3"));
        // Nothing gathered for one of the lines left out: the others count.
        let mut some = Wanted { lines: 1, ..kits(None) };
        some.hideout.push(want("Vents 3", 0, 4, 0));
        assert_eq!(uses(&some, l).last().map(|r| r.value.clone()), Some("2/6".into()));
    }

    #[test]
    fn an_item_of_the_stash_serves_only_once() {
        let want = |gathered, count, in_raid| Want { name: String::new(), count, gathered, in_raid, key: false };
        let of = |total, found_in_raid, wants: &[Want]| shares(Owned { total, found_in_raid }, wants, &[]);
        // The three of the stash are those ticked for the second level.
        assert_eq!(of(3, 0, &[want(0, 3, 0), want(3, 3, 0)]), [0, 3]);
        assert_eq!(of(5, 0, &[want(0, 3, 0), want(3, 3, 0)]), [2, 3]);
        // Same for those found in raid, which the other uses leave alone.
        assert_eq!(of(2, 2, &[want(0, 2, 2), want(2, 2, 2)]), [0, 2]);
        assert_eq!(of(4, 2, &[want(2, 2, 0), want(0, 2, 2)]), [2, 2]);
        assert_eq!(of(3, 3, &[want(1, 2, 0), want(0, 2, 2)]), [1, 2]);
        // Ticked, but not seen in the stash.
        assert_eq!(of(1, 0, &[want(2, 4, 0), want(0, 2, 0)]), [2, 0]);
        // More than what is needed, and a key among them.
        let key = Want { key: true, ..want(0, 1, 0) };
        assert_eq!(of(9, 1, &[key, want(1, 2, 1), want(0, 3, 0)]), [0, 2, 3]);
    }

    #[test]
    fn only_loot_nobody_needs_is_to_sell() {
        let with = |flag| {
            let mut i = item();
            i.flags = ItemFlags::empty();
            i.flags.insert(flag);
            i
        };
        let none = Wanted::default();
        let (loot, part, key) = (with(ItemFlags::BARTER), with(ItemFlags::MODS), with(ItemFlags::KEYS));
        assert_eq!(sort(&loot, &none, None, false), Outline::Sell);
        let all = needed_for_all();
        assert_eq!(sort(&loot, &all, None, false), Outline::Quest);
        assert_eq!(sort(&loot, &Wanted { quests: Vec::new(), ..all }, None, false), Outline::Hideout);
        assert_eq!((sort(&part, &none, None, false), sort(&part, &none, None, true)), (Outline::Keep, Outline::Sell));
        assert_eq!(sort(&key, &none, None, true), Outline::Keep);
        // A medical kit has none of these flags.
        assert_eq!(sort(&with(ItemFlags::empty()), &none, None, true), Outline::Keep);
        let round = with(ItemFlags::AMMO);
        assert_eq!(sort(&round, &none, Some(AmmoVerdict::Ordinary), false), Outline::Sell);
        assert_eq!(sort(&round, &none, Some(AmmoVerdict::Rare), false), Outline::Keep);
    }

    #[test]
    fn a_key_shows_its_map_and_stands_out_on_the_chosen_one() {
        let cell = Rect::from_xywh(0, 0, 63, 63);
        let tag = |maps: &[&str], here, quest| {
            let t = key_tag(cell, maps, here, quest);
            (t.outline, t.place)
        };
        assert_eq!(tag(&["Customs"], None, false), (None, "Customs".into()));
        assert_eq!(tag(&["Customs"], Some(true), false), (Some(Outline::Here), String::new()));
        assert_eq!(tag(&["Customs"], Some(true), true), (Some(Outline::Quest), String::new()));
        // Of no use in the next raid, quest or not.
        assert_eq!(tag(&["Customs", "Woods"], Some(false), true), (Some(Outline::Elsewhere), "Customs +1".into()));
        assert_eq!(tag(&[], Some(false), false).1, "?");
    }

    #[test]
    fn found_in_raid_is_said_only_for_those_that_must_be() {
        let want = |count, in_raid| Want { name: "Q".into(), count, gathered: 0, in_raid, key: false };
        let l = crate::labels::for_locale(ts_core::Locale::En);
        let badge = |fir, wants: &[Want]| uses(&Wanted { quests: wants.to_vec(), fir, lines: 4, ..Wanted::default() }, l).remove(0).badge;
        let told = |text: &str, accent| Some((text.to_owned(), accent));
        assert_eq!(badge(true, &[want(4, 0)]), told("not FIR", Accent::Muted));
        assert_eq!(badge(true, &[want(4, 4)]), told("FIR", Accent::Best));
        assert_eq!(badge(true, &[want(4, 2)]), told("2 FIR", Accent::Best));
        // Turned off, or a key: nothing.
        assert_eq!(badge(false, &[want(4, 4)]), None);
        assert_eq!(badge(true, &[Want { key: true, ..want(1, 0) }]), None);
    }
}

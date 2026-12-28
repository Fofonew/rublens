//! Builds a catalogue from the 8 resources, from the network, the disk cache
//! or the snapshot.

use crate::cache::DiskCache;
use crate::raw::{HideoutFile, ItemsFile, NamesFile, QuestsFile, TradersFile};
use crate::resource::{
    CacheEntry, FORMAT_VERSION, HideoutPayload, ItemsPayload, NamesPayload, QuestsPayload, ResourceKey, TradersPayload, Validators,
};
use crate::source::{Fetched, RemoteSource};
use crate::{DataError, snapshot};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::Read;
use std::sync::Arc;
use std::time::Instant;
use ts_core::needs::Needs;
use ts_core::{Catalog, DataOrigin, GameMode, Locale};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provenance {
    Disk,
    Snapshot,
    Network,
}

struct Slot<T> {
    entry: CacheEntry<T>,
    from: Provenance,
}

#[derive(Default)]
struct Parts {
    items: Option<Slot<ItemsPayload>>,
    traders: Option<Slot<TradersPayload>>,
    item_names: Option<Slot<NamesPayload>>,
    trader_names: Option<Slot<NamesPayload>>,
    quest_names: Option<Slot<NamesPayload>>,
    quests: Option<Slot<QuestsPayload>>,
    hideout: Option<Slot<HideoutPayload>>,
    station_names: Option<Slot<NamesPayload>>,
}

/// Result of refreshing one resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceOutcome {
    /// New content downloaded and parsed.
    Downloaded,
    /// 304: the local copy is up to date.
    NotModified,
    /// Failure; the local copy (if any) stays in use.
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ResourceReport {
    pub key: ResourceKey,
    pub outcome: ResourceOutcome,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone)]
pub struct RefreshReport {
    pub resources: Vec<ResourceReport>,
    /// Building the catalogue and its indexes.
    pub build_ms: u128,
    pub total_ms: u128,
}

impl RefreshReport {
    pub fn all_ok(&self) -> bool {
        self.resources.iter().all(|r| !matches!(r.outcome, ResourceOutcome::Failed(_)))
    }

    pub fn errors(&self) -> Vec<String> {
        self.resources
            .iter()
            .filter_map(|r| match &r.outcome {
                ResourceOutcome::Failed(e) => Some(format!("{}: {e}", r.key)),
                _ => None,
            })
            .collect()
    }
}

/// Data loader (no thread: used by the service and by the test bench).
pub struct Loader {
    source: Arc<dyn RemoteSource>,
    cache: DiskCache,
    target: Option<(GameMode, Locale)>,
    parts: Parts,
    use_snapshot: bool,
}

impl Loader {
    pub fn new(source: Arc<dyn RemoteSource>, cache: DiskCache) -> Self {
        Loader { source, cache, target: None, parts: Parts::default(), use_snapshot: true }
    }

    /// Enables or disables the fallback to the embedded snapshot (disabled in
    /// tests so they do not depend on real data).
    pub fn with_snapshot(mut self, enabled: bool) -> Self {
        self.use_snapshot = enabled;
        self
    }

    pub fn cache(&self) -> &DiskCache {
        &self.cache
    }

    /// Catalogue built only from local data (disk cache, else snapshot).
    /// Fast: use it at startup.
    pub fn load_local(&mut self, mode: GameMode, locale: Locale) -> Option<Catalog> {
        self.switch_target(mode, locale);
        self.build(mode, locale)
    }

    /// Revalidates / downloads the 8 resources, then builds the catalogue.
    ///
    /// A failed resource does not block the others: the local copy is kept.
    /// Error only if no item data is available.
    pub fn refresh(&mut self, mode: GameMode, locale: Locale) -> Result<(Catalog, RefreshReport), DataError> {
        let t0 = Instant::now();
        if self.target != Some((mode, locale)) {
            self.switch_target(mode, locale);
        }
        let mut reports = Vec::with_capacity(8);
        let src = &*self.source;
        let cache = &self.cache;
        refresh_slot(
            src,
            cache,
            ResourceKey::Items(mode),
            &mut self.parts.items,
            |r| serde_json::from_reader::<_, ItemsFile>(r).map(ItemsFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::Traders(mode),
            &mut self.parts.traders,
            |r| serde_json::from_reader::<_, TradersFile>(r).map(TradersFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::ItemNames(mode, locale),
            &mut self.parts.item_names,
            |r| serde_json::from_reader::<_, NamesFile>(r).map(NamesFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::TraderNames(mode, locale),
            &mut self.parts.trader_names,
            |r| serde_json::from_reader::<_, NamesFile>(r).map(NamesFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::QuestNames(mode, locale),
            &mut self.parts.quest_names,
            |r| serde_json::from_reader::<_, NamesFile>(r).map(NamesFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::Quests(mode),
            &mut self.parts.quests,
            |r| serde_json::from_reader::<_, QuestsFile>(r).map(QuestsFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::Hideout(mode),
            &mut self.parts.hideout,
            |r| serde_json::from_reader::<_, HideoutFile>(r).map(HideoutFile::into_payload),
            &mut reports,
        );
        refresh_slot(
            src,
            cache,
            ResourceKey::StationNames(mode, locale),
            &mut self.parts.station_names,
            |r| serde_json::from_reader::<_, NamesFile>(r).map(NamesFile::into_payload),
            &mut reports,
        );

        let b0 = Instant::now();
        let catalog = self.build(mode, locale).ok_or_else(|| {
            let errors: Vec<String> = reports
                .iter()
                .filter_map(|r| match &r.outcome {
                    ResourceOutcome::Failed(e) => Some(e.clone()),
                    _ => None,
                })
                .collect();
            DataError::Missing(format!("{} ({})", ResourceKey::Items(mode), errors.join("; ")))
        })?;
        let report = RefreshReport { resources: reports, build_ms: b0.elapsed().as_millis(), total_ms: t0.elapsed().as_millis() };
        Ok((catalog, report))
    }

    fn switch_target(&mut self, mode: GameMode, locale: Locale) {
        let (cache, snap) = (&self.cache, self.use_snapshot);
        self.parts = Parts {
            items: load_slot(cache, snap, &ResourceKey::Items(mode)),
            traders: load_slot(cache, snap, &ResourceKey::Traders(mode)),
            // Fall back to English if the requested language is not available yet.
            item_names: load_slot(cache, snap, &ResourceKey::ItemNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::ItemNames(mode, Locale::En))),
            trader_names: load_slot(cache, snap, &ResourceKey::TraderNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::TraderNames(mode, Locale::En))),
            quest_names: load_slot(cache, snap, &ResourceKey::QuestNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::QuestNames(mode, Locale::En))),
            quests: load_slot(cache, snap, &ResourceKey::Quests(mode)),
            hideout: load_slot(cache, snap, &ResourceKey::Hideout(mode)),
            station_names: load_slot(cache, snap, &ResourceKey::StationNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::StationNames(mode, Locale::En))),
        };
        self.target = Some((mode, locale));
    }

    fn build(&self, mode: GameMode, locale: Locale) -> Option<Catalog> {
        let items_slot = self.parts.items.as_ref()?;
        let item_names = self.parts.item_names.as_ref().map(|s| &s.entry.payload);
        let trader_names = self.parts.trader_names.as_ref().map(|s| &s.entry.payload);

        let mut items = items_slot.entry.payload.items.clone();
        if let Some(names) = item_names {
            for it in &mut items {
                if let Some(n) = names.get(&it.id, "Name") {
                    it.name = n.to_owned();
                }
                if let Some(n) = names.get(&it.id, "ShortName") {
                    it.short_name = n.to_owned();
                }
            }
        }
        if let Some(names) = self.parts.quest_names.as_ref().map(|s| &s.entry.payload) {
            for offer in items.iter_mut().filter_map(|i| i.ammo.as_mut()).flat_map(|a| &mut a.offers) {
                offer.quest_name = offer.quest.as_ref().and_then(|q| names.get(q, "name")).map(str::to_owned);
            }
        }
        let mut traders = self.parts.traders.as_ref().map(|s| s.entry.payload.traders.clone()).unwrap_or_default();
        if let Some(names) = trader_names {
            for t in &mut traders {
                if let Some(n) = names.get(&t.id, "Nickname") {
                    t.name = n.to_owned();
                }
            }
        }
        let origin = match items_slot.from {
            Provenance::Network => DataOrigin::Network,
            Provenance::Disk => DataOrigin::Cache,
            Provenance::Snapshot => DataOrigin::Snapshot,
        };
        // The catalogue reports the language of its **actual** names: on a
        // fallback to English, it says so (the caller then knows it must
        // download the requested language).
        let wanted = ResourceKey::ItemNames(mode, locale).url_path();
        let actual_locale = match self.parts.item_names.as_ref() {
            Some(s) if s.entry.resource == wanted => locale,
            _ => Locale::En,
        };
        let flea = items_slot.entry.payload.flea.clone();
        let catalog = Catalog::new(mode, actual_locale, origin, items_slot.entry.fetched_at, items, traders, flea);
        Some(catalog.with_needs(self.needs()))
    }

    /// Quests and hideout levels, named in the language of the catalogue.
    fn needs(&self) -> Needs {
        let mut quests = self.parts.quests.as_ref().map(|s| s.entry.payload.quests.clone()).unwrap_or_default();
        if let Some(names) = self.parts.quest_names.as_ref().map(|s| &s.entry.payload) {
            for q in &mut quests {
                q.name = names.get(&q.id, "name").unwrap_or_default().to_owned();
            }
        }
        let mut hideout = self.parts.hideout.as_ref().map(|s| s.entry.payload.levels.clone()).unwrap_or_default();
        if let Some(names) = self.parts.station_names.as_ref().map(|s| &s.entry.payload.names) {
            for l in &mut hideout {
                if let Some(n) = names.get(&l.station_key) {
                    l.station.clone_from(n);
                }
            }
        }
        Needs::new(quests, hideout)
    }
}

/// Reads a local resource: the newer of the disk cache and the snapshot.
fn load_slot<T: DeserializeOwned>(cache: &DiskCache, use_snapshot: bool, key: &ResourceKey) -> Option<Slot<T>> {
    let disk = cache.read::<T>(key).map(|entry| Slot { entry, from: Provenance::Disk });
    let snap = if use_snapshot { snapshot::read::<T>(key).map(|entry| Slot { entry, from: Provenance::Snapshot }) } else { None };
    match (disk, snap) {
        (Some(d), Some(s)) => Some(if s.entry.fetched_at > d.entry.fetched_at { s } else { d }),
        (d, s) => d.or(s),
    }
}

fn refresh_slot<T: Serialize>(
    source: &dyn RemoteSource,
    cache: &DiskCache,
    key: ResourceKey,
    slot: &mut Option<Slot<T>>,
    parse: impl FnOnce(Box<dyn Read + Send>) -> Result<T, serde_json::Error>,
    reports: &mut Vec<ResourceReport>,
) {
    let start = Instant::now();
    let path = key.url_path();
    // The validators of a fallback resource (English names) do not apply
    // to the requested resource.
    let validators = slot.as_ref().filter(|s| s.entry.resource == path).map(|s| s.entry.validators.clone()).unwrap_or_default();
    let now = ts_core::time::now_unix();

    let outcome = match source.get(&path, &validators) {
        Ok(Fetched::NotModified) => match slot.as_mut() {
            Some(s) => {
                s.entry.fetched_at = now;
                s.from = Provenance::Network;
                ResourceOutcome::NotModified
            }
            None => ResourceOutcome::Failed("304 received without a local copy".into()),
        },
        Ok(Fetched::Body { body, validators }) => match parse(body) {
            Ok(payload) => {
                let entry = CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload };
                if let Err(e) = cache.write(&key, &entry) {
                    tracing::warn!("cannot write cache {key}: {e}");
                }
                *slot = Some(Slot { entry, from: Provenance::Network });
                ResourceOutcome::Downloaded
            }
            Err(e) => ResourceOutcome::Failed(format!("parse: {e}")),
        },
        Err(e) => ResourceOutcome::Failed(e.to_string()),
    };
    match &outcome {
        ResourceOutcome::Failed(e) => tracing::warn!("{key}: {e}"),
        o => tracing::debug!("{key}: {o:?} in {} ms", start.elapsed().as_millis()),
    }
    reports.push(ResourceReport { key, outcome, elapsed_ms: start.elapsed().as_millis() });
}

/// Downloads a resource without validators and returns the entry ready to be
/// written (snapshot generation).
pub fn fetch_entry(source: &dyn RemoteSource, key: ResourceKey) -> Result<Vec<u8>, DataError> {
    let path = key.url_path();
    let (body, validators) = match source.get(&path, &Validators::default())? {
        Fetched::Body { body, validators } => (body, validators),
        Fetched::NotModified => return Err(DataError::Missing(path)),
    };
    let parse_err = |e: serde_json::Error| DataError::Parse { resource: path.clone(), message: e.to_string() };
    let now = ts_core::time::now_unix();
    let bytes = match key {
        ResourceKey::Items(_) => {
            let payload = serde_json::from_reader::<_, ItemsFile>(body).map_err(parse_err)?.into_payload();
            crate::cache::encode(&CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload })?
        }
        ResourceKey::Traders(_) => {
            let payload = serde_json::from_reader::<_, TradersFile>(body).map_err(parse_err)?.into_payload();
            crate::cache::encode(&CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload })?
        }
        ResourceKey::Quests(_) => {
            let payload = serde_json::from_reader::<_, QuestsFile>(body).map_err(parse_err)?.into_payload();
            crate::cache::encode(&CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload })?
        }
        ResourceKey::Hideout(_) => {
            let payload = serde_json::from_reader::<_, HideoutFile>(body).map_err(parse_err)?.into_payload();
            crate::cache::encode(&CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload })?
        }
        ResourceKey::ItemNames(..) | ResourceKey::TraderNames(..) | ResourceKey::QuestNames(..) | ResourceKey::StationNames(..) => {
            let payload = serde_json::from_reader::<_, NamesFile>(body).map_err(parse_err)?.into_payload();
            crate::cache::encode(&CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload })?
        }
    };
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Fake server: content, ETag and call count per path.
    #[derive(Default)]
    pub struct FakeSource {
        pub files: Mutex<HashMap<String, (String, String)>>, // path → (etag, body)
        pub calls: Mutex<Vec<(String, Option<String>)>>,
        pub offline: Mutex<bool>,
    }

    impl FakeSource {
        pub fn put(&self, path: &str, etag: &str, body: &str) {
            self.files.lock().unwrap().insert(path.into(), (etag.into(), body.into()));
        }
    }

    impl RemoteSource for FakeSource {
        fn get(&self, path: &str, v: &Validators) -> Result<Fetched, DataError> {
            self.calls.lock().unwrap().push((path.into(), v.etag.clone()));
            if *self.offline.lock().unwrap() {
                return Err(DataError::Network("offline".into()));
            }
            let files = self.files.lock().unwrap();
            let (etag, body) = files.get(path).ok_or(DataError::Http { status: 404, url: path.into() })?;
            if v.etag.as_deref() == Some(etag.as_str()) {
                return Ok(Fetched::NotModified);
            }
            Ok(Fetched::Body {
                body: Box::new(std::io::Cursor::new(body.clone().into_bytes())),
                validators: Validators { etag: Some(etag.clone()), last_modified: None },
            })
        }
    }

    pub fn items_json(price: u64) -> String {
        format!(
            r#"{{"data":{{"items":{{
              "i1":{{"id":"i1","normalizedName":"salewa-first-aid-kit","width":1,"height":2,"types":["meds"],
                     "basePrice":5000,"lastLowPrice":{price},"avg24hPrice":21000,
                     "sellToTrader":[{{"trader":"t1","price":3000,"priceRUB":3000,"currency":"RUB"}}]}},
              "i2":{{"id":"i2","normalizedName":"grizzly-medical-kit","width":2,"height":2,"types":["meds","noFlea"],"basePrice":20000}}
            }},"fleaMarket":{{"enabled":true,"minPlayerLevel":15,"sellOfferFeeRate":0.05,"sellRequirementFeeRate":0.05}}}}}}"#
        )
    }

    pub fn fake_server() -> Arc<FakeSource> {
        let s = Arc::new(FakeSource::default());
        s.put("regular/items", "\"e1\"", &items_json(20000));
        s.put("regular/traders", "\"t\"", r#"{"data":{"t1":{"id":"t1","normalizedName":"therapist"}}}"#);
        s.put("regular/items_fr", "\"n\"", r#"{"data":{"i1 Name":"Trousse de secours Salewa","i1 ShortName":"Salewa","i2 Name":"Trousse médicale Grizzly","i2 ShortName":"Grizzly"}}"#);
        s.put("regular/tasks_fr", "\"qn\"", r#"{"data":{"q1 name":"Réglage","q1 description":"…"}}"#);
        s.put(
            "regular/tasks",
            "\"q\"",
            r#"{"data":{"tasks":{"q1":{"id":"q1","objectives":[{"id":"o","type":"giveItem","count":2,"items":["i1"]}]}}}}"#,
        );
        s.put(
            "regular/hideout",
            "\"h\"",
            r#"{"data":{"s":{"name":"hideout_area_7_name","normalizedName":"medstation","levels":[
                {"id":"s-1","level":1,"itemRequirements":[{"id":"s-1-0","item":"i1","count":3}]}]}}}"#,
        );
        s.put("regular/hideout_fr", "\"hn\"", r#"{"data":{"hideout_area_7_name":"Unité de soins"}}"#);
        s.put("regular/traders_fr", "\"tn\"", r#"{"data":{"t1 Nickname":"La Toubib"}}"#);
        s
    }

    fn temp_cache(name: &str) -> DiskCache {
        let d = std::env::temp_dir().join(format!("ts-loader-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        DiskCache::new(d)
    }

    #[test]
    fn full_refresh_then_conditional_revalidation() {
        let server = fake_server();
        let mut loader = Loader::new(server.clone(), temp_cache("full")).with_snapshot(false);
        let (cat, report) = loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        assert!(report.all_ok(), "{:?}", report.errors());
        assert_eq!(cat.origin(), DataOrigin::Network);
        assert_eq!(cat.items().len(), 2);
        let salewa = cat.item_by_id("i1").unwrap();
        assert_eq!(salewa.name, "Trousse de secours Salewa");
        assert_eq!(cat.trader_by_id("t1").unwrap().name, "La Toubib");
        let m = cat.search("Trousse de secour Salewa", &Default::default());
        assert_eq!(cat.item(m[0].item_index).unwrap().id, "i1");

        use ts_core::NeedMode::Always;
        assert_eq!(cat.needs().for_quests("i1", Always, None, &Default::default())[0].name, "Réglage");
        assert_eq!(cat.needs().for_hideout("i1", Always, None)[0].name, "Unité de soins 1");

        // Second pass: everything is revalidated by ETag (304), nothing is downloaded again.
        let (_, report) = loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        assert!(report.resources.iter().all(|r| r.outcome == ResourceOutcome::NotModified), "{report:?}");
        let calls = server.calls.lock().unwrap();
        assert_eq!(calls[8], ("regular/items".into(), Some("\"e1\"".into())));
    }

    #[test]
    fn price_update_is_picked_up() {
        let server = fake_server();
        let mut loader = Loader::new(server.clone(), temp_cache("update")).with_snapshot(false);
        loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        server.put("regular/items", "\"e2\"", &items_json(25000));
        let (cat, report) = loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        assert_eq!(report.resources[0].outcome, ResourceOutcome::Downloaded);
        assert_eq!(cat.item_by_id("i1").unwrap().last_low_price, Some(25000));
        // The names did not change: 304, but still applied.
        assert_eq!(report.resources[2].outcome, ResourceOutcome::NotModified);
        assert_eq!(cat.item_by_id("i1").unwrap().short_name, "Salewa");
    }

    #[test]
    fn offline_restart_uses_disk_cache() {
        let server = fake_server();
        let cache_dir = temp_cache("offline").dir().to_path_buf();
        Loader::new(server.clone(), DiskCache::new(&cache_dir)).with_snapshot(false).refresh(GameMode::Regular, Locale::Fr).unwrap();

        // Offline "restart".
        *server.offline.lock().unwrap() = true;
        let mut loader = Loader::new(server.clone(), DiskCache::new(&cache_dir)).with_snapshot(false);
        let local = loader.load_local(GameMode::Regular, Locale::Fr).unwrap();
        assert_eq!(local.origin(), DataOrigin::Cache);
        assert_eq!(local.item_by_id("i1").unwrap().name, "Trousse de secours Salewa");
        // The refresh fails everywhere but still returns the local data.
        let (cat, report) = loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        assert!(!report.all_ok());
        assert_eq!(cat.origin(), DataOrigin::Cache);
    }

    #[test]
    fn no_data_at_all_is_an_error_not_a_panic() {
        let server = Arc::new(FakeSource::default());
        *server.offline.lock().unwrap() = true;
        let mut loader = Loader::new(server, temp_cache("nodata")).with_snapshot(false);
        assert!(loader.load_local(GameMode::Pve, Locale::Ja).is_none());
        assert!(matches!(loader.refresh(GameMode::Pve, Locale::Ja), Err(DataError::Missing(_))));
    }

    #[test]
    fn missing_locale_falls_back_to_english_names() {
        let server = fake_server();
        server.put("regular/items_en", "\"en\"", r#"{"data":{"i1 Name":"Salewa first aid kit","i1 ShortName":"Salewa"}}"#);
        server.put("regular/traders_en", "\"ten\"", r#"{"data":{"t1 Nickname":"Therapist"}}"#);
        let cache_dir = temp_cache("fallback").dir().to_path_buf();
        Loader::new(server.clone(), DiskCache::new(&cache_dir)).with_snapshot(false).refresh(GameMode::Regular, Locale::En).unwrap();
        // Switch to German while offline: no "de" names in cache → English.
        *server.offline.lock().unwrap() = true;
        let mut loader = Loader::new(server, DiskCache::new(&cache_dir)).with_snapshot(false);
        let cat = loader.load_local(GameMode::Regular, Locale::De).unwrap();
        assert_eq!(cat.item_by_id("i1").unwrap().name, "Salewa first aid kit");
        // The catalogue reports the fallback: it holds English names.
        assert_eq!(cat.locale(), Locale::En);
    }
}

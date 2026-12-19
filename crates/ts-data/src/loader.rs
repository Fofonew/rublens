//! Assemble un catalogue à partir des 4 ressources, depuis le réseau, le cache
//! disque ou le snapshot.

use crate::cache::DiskCache;
use crate::raw::{ItemsFile, NamesFile, TradersFile};
use crate::resource::{CacheEntry, FORMAT_VERSION, ItemsPayload, NamesPayload, ResourceKey, TradersPayload, Validators};
use crate::source::{Fetched, RemoteSource};
use crate::{DataError, snapshot};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::Read;
use std::sync::Arc;
use std::time::Instant;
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
}

/// Résultat du rafraîchissement d'une ressource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceOutcome {
    /// Nouveau contenu téléchargé et analysé.
    Downloaded,
    /// 304 : la copie locale est à jour.
    NotModified,
    /// Échec ; la copie locale (si elle existe) reste utilisée.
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
    /// Construction du catalogue et de ses index.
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
                ResourceOutcome::Failed(e) => Some(format!("{} : {e}", r.key)),
                _ => None,
            })
            .collect()
    }
}

/// Chargeur de données (sans thread : utilisé par le service et par le banc d'essai).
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

    /// Active ou non le repli sur le snapshot embarqué (désactivé dans les tests
    /// pour ne pas dépendre des données réelles).
    pub fn with_snapshot(mut self, enabled: bool) -> Self {
        self.use_snapshot = enabled;
        self
    }

    pub fn cache(&self) -> &DiskCache {
        &self.cache
    }

    /// Catalogue construit uniquement à partir des données locales (cache
    /// disque, sinon snapshot). Rapide : à utiliser au démarrage.
    pub fn load_local(&mut self, mode: GameMode, locale: Locale) -> Option<Catalog> {
        self.switch_target(mode, locale);
        self.build(mode, locale)
    }

    /// Revalide / télécharge les 4 ressources puis construit le catalogue.
    ///
    /// Une ressource en échec n'empêche pas les autres : la copie locale est
    /// conservée. Erreur seulement si aucune donnée d'objets n'est disponible.
    pub fn refresh(&mut self, mode: GameMode, locale: Locale) -> Result<(Catalog, RefreshReport), DataError> {
        let t0 = Instant::now();
        if self.target != Some((mode, locale)) {
            self.switch_target(mode, locale);
        }
        let mut reports = Vec::with_capacity(4);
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

        let b0 = Instant::now();
        let catalog = self.build(mode, locale).ok_or_else(|| {
            let errors: Vec<String> = reports
                .iter()
                .filter_map(|r| match &r.outcome {
                    ResourceOutcome::Failed(e) => Some(e.clone()),
                    _ => None,
                })
                .collect();
            DataError::Missing(format!("{} ({})", ResourceKey::Items(mode), errors.join(" ; ")))
        })?;
        let report = RefreshReport { resources: reports, build_ms: b0.elapsed().as_millis(), total_ms: t0.elapsed().as_millis() };
        Ok((catalog, report))
    }

    fn switch_target(&mut self, mode: GameMode, locale: Locale) {
        let (cache, snap) = (&self.cache, self.use_snapshot);
        self.parts = Parts {
            items: load_slot(cache, snap, &ResourceKey::Items(mode)),
            traders: load_slot(cache, snap, &ResourceKey::Traders(mode)),
            // Repli sur l'anglais si la langue demandée n'est pas encore disponible.
            item_names: load_slot(cache, snap, &ResourceKey::ItemNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::ItemNames(mode, Locale::En))),
            trader_names: load_slot(cache, snap, &ResourceKey::TraderNames(mode, locale))
                .or_else(|| load_slot(cache, snap, &ResourceKey::TraderNames(mode, Locale::En))),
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
        // Le catalogue annonce la langue de ses noms **réels** : en cas de
        // repli sur l'anglais, il le dit (l'appelant sait alors qu'il faut
        // télécharger la langue demandée).
        let wanted = ResourceKey::ItemNames(mode, locale).url_path();
        let actual_locale = match self.parts.item_names.as_ref() {
            Some(s) if s.entry.resource == wanted => locale,
            _ => Locale::En,
        };
        Some(Catalog::new(mode, actual_locale, origin, items_slot.entry.fetched_at, items, traders, items_slot.entry.payload.flea.clone()))
    }
}

/// Lit une ressource locale : la plus récente entre le cache disque et le snapshot.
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
    // Les validateurs d'une ressource de repli (noms anglais) ne valent pas
    // pour la ressource demandée.
    let validators = slot.as_ref().filter(|s| s.entry.resource == path).map(|s| s.entry.validators.clone()).unwrap_or_default();
    let now = ts_core::time::now_unix();

    let outcome = match source.get(&path, &validators) {
        Ok(Fetched::NotModified) => match slot.as_mut() {
            Some(s) => {
                s.entry.fetched_at = now;
                s.from = Provenance::Network;
                ResourceOutcome::NotModified
            }
            None => ResourceOutcome::Failed("304 reçu sans copie locale".into()),
        },
        Ok(Fetched::Body { body, validators }) => match parse(body) {
            Ok(payload) => {
                let entry = CacheEntry { format: FORMAT_VERSION, resource: path.clone(), validators, fetched_at: now, payload };
                if let Err(e) = cache.write(&key, &entry) {
                    tracing::warn!("écriture du cache {key} impossible : {e}");
                }
                *slot = Some(Slot { entry, from: Provenance::Network });
                ResourceOutcome::Downloaded
            }
            Err(e) => ResourceOutcome::Failed(format!("analyse : {e}")),
        },
        Err(e) => ResourceOutcome::Failed(e.to_string()),
    };
    match &outcome {
        ResourceOutcome::Failed(e) => tracing::warn!("{key} : {e}"),
        o => tracing::debug!("{key} : {o:?} en {} ms", start.elapsed().as_millis()),
    }
    reports.push(ResourceReport { key, outcome, elapsed_ms: start.elapsed().as_millis() });
}

/// Télécharge une ressource sans validateurs et renvoie l'entrée prête à être
/// écrite (génération du snapshot).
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
        ResourceKey::ItemNames(..) | ResourceKey::TraderNames(..) => {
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

    /// Faux serveur : contenu, ETag et compteur d'appels par chemin.
    #[derive(Default)]
    pub struct FakeSource {
        pub files: Mutex<HashMap<String, (String, String)>>, // chemin → (etag, corps)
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
                return Err(DataError::Network("hors ligne".into()));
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

        // Deuxième passage : tout est revalidé par ETag (304), rien n'est retéléchargé.
        let (_, report) = loader.refresh(GameMode::Regular, Locale::Fr).unwrap();
        assert!(report.resources.iter().all(|r| r.outcome == ResourceOutcome::NotModified), "{report:?}");
        let calls = server.calls.lock().unwrap();
        assert_eq!(calls[4], ("regular/items".into(), Some("\"e1\"".into())));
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
        // Les noms n'ont pas changé : 304, mais toujours appliqués.
        assert_eq!(report.resources[2].outcome, ResourceOutcome::NotModified);
        assert_eq!(cat.item_by_id("i1").unwrap().short_name, "Salewa");
    }

    #[test]
    fn offline_restart_uses_disk_cache() {
        let server = fake_server();
        let cache_dir = temp_cache("offline").dir().to_path_buf();
        Loader::new(server.clone(), DiskCache::new(&cache_dir)).with_snapshot(false).refresh(GameMode::Regular, Locale::Fr).unwrap();

        // « Redémarrage » hors ligne.
        *server.offline.lock().unwrap() = true;
        let mut loader = Loader::new(server.clone(), DiskCache::new(&cache_dir)).with_snapshot(false);
        let local = loader.load_local(GameMode::Regular, Locale::Fr).unwrap();
        assert_eq!(local.origin(), DataOrigin::Cache);
        assert_eq!(local.item_by_id("i1").unwrap().name, "Trousse de secours Salewa");
        // Le rafraîchissement échoue partout mais renvoie quand même les données locales.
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
        // Passage en allemand hors ligne : pas de noms « de » en cache → anglais.
        *server.offline.lock().unwrap() = true;
        let mut loader = Loader::new(server, DiskCache::new(&cache_dir)).with_snapshot(false);
        let cat = loader.load_local(GameMode::Regular, Locale::De).unwrap();
        assert_eq!(cat.item_by_id("i1").unwrap().name, "Salewa first aid kit");
        // Le catalogue signale le repli : il contient des noms anglais.
        assert_eq!(cat.locale(), Locale::En);
    }
}

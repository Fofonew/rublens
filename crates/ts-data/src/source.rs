//! Récupération des ressources distantes.

use crate::DataError;
use crate::resource::Validators;
use std::io::Read;
use std::time::Duration;

/// Taille maximale acceptée pour une ressource décompressée (le fichier
/// `items` fait ~17 Mo en décembre 2026) : protège contre une réponse aberrante.
pub const MAX_BODY_BYTES: u64 = 256 * 1024 * 1024;

/// Résultat d'une requête conditionnelle.
pub enum Fetched {
    /// 304 : la copie locale est toujours à jour.
    NotModified,
    /// 200 : nouveau contenu, lu en flux par l'appelant.
    Body { body: Box<dyn Read + Send>, validators: Validators },
}

/// Source de ressources (HTTP en production, faux serveur en test).
pub trait RemoteSource: Send + Sync {
    /// `path` est relatif à la racine de l'API (`regular/items`).
    fn get(&self, path: &str, validators: &Validators) -> Result<Fetched, DataError>;
}

/// Client HTTP pour json.tarkov.dev.
pub struct HttpSource {
    agent: ureq::Agent,
    base_url: String,
}

impl HttpSource {
    pub fn new(base_url: &str, timeout: Duration, user_agent: &str) -> Self {
        // TLS natif de Windows (SChannel) et magasin de certificats du système :
        // pas de bibliothèque cryptographique embarquée, binaire plus léger.
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(user_agent)
            .timeout_connect(Some(Duration::from_secs(10).min(timeout)))
            .timeout_recv_response(Some(timeout))
            // Le corps peut être gros : budget global plus large que la réponse.
            .timeout_global(Some(timeout * 4))
            .build()
            .into();
        HttpSource { agent, base_url: base_url.trim_end_matches('/').to_owned() }
    }
}

impl RemoteSource for HttpSource {
    fn get(&self, path: &str, validators: &Validators) -> Result<Fetched, DataError> {
        let url = format!("{}/{}", self.base_url, path);
        let mut req = self.agent.get(&url);
        if let Some(etag) = &validators.etag {
            req = req.header("If-None-Match", etag.as_str());
        }
        if let Some(lm) = &validators.last_modified {
            req = req.header("If-Modified-Since", lm.as_str());
        }
        let resp = req.call().map_err(|e| DataError::Network(format!("{url} : {e}")))?;
        match resp.status().as_u16() {
            304 => Ok(Fetched::NotModified),
            200 => {
                let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
                let validators = Validators { etag: header("etag"), last_modified: header("last-modified") };
                let body = resp.into_body().into_with_config().limit(MAX_BODY_BYTES).reader();
                Ok(Fetched::Body { body: Box::new(body), validators })
            }
            status => Err(DataError::Http { status, url }),
        }
    }
}

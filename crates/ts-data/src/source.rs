//! Fetching remote resources.

use crate::DataError;
use crate::resource::Validators;
use std::io::Read;
use std::time::Duration;

/// Largest accepted size for a decompressed resource (the `items` file is
/// ~17 MB in December 2026): guards against an aberrant response.
pub const MAX_BODY_BYTES: u64 = 256 * 1024 * 1024;

/// Result of a conditional request.
pub enum Fetched {
    /// 304: the local copy is still up to date.
    NotModified,
    /// 200: new content, streamed by the caller.
    Body { body: Box<dyn Read + Send>, validators: Validators },
}

/// Resource source (HTTP in production, fake server in tests).
pub trait RemoteSource: Send + Sync {
    /// `path` is relative to the API root (`regular/items`).
    fn get(&self, path: &str, validators: &Validators) -> Result<Fetched, DataError>;
}

/// HTTP client for json.tarkov.dev.
pub struct HttpSource {
    agent: ureq::Agent,
    base_url: String,
}

impl HttpSource {
    pub fn new(base_url: &str, timeout: Duration, user_agent: &str) -> Self {
        HttpSource { agent: Self::agent(timeout, user_agent), base_url: base_url.trim_end_matches('/').to_owned() }
    }

    /// HTTPS client with the settings shared by all our requests.
    pub(crate) fn agent(timeout: Duration, user_agent: &str) -> ureq::Agent {
        // Native Windows TLS (SChannel) and the system certificate store:
        // no embedded crypto library, smaller binary.
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(user_agent)
            .timeout_connect(Some(Duration::from_secs(10).min(timeout)))
            .timeout_recv_response(Some(timeout))
            // The body can be large: the global budget is wider than the response one.
            .timeout_global(Some(timeout * 4))
            .build()
            .into()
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
        let resp = req.call().map_err(|e| DataError::Network(format!("{url}: {e}")))?;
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

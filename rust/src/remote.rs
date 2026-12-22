//! Config-driven provider catalog loading.
//!
//! The provider catalog is data, not code: it is published as a static JSON file
//! (GitHub Pages). Applications call [`refresh_provider_catalog`] at startup and
//! keep using the normal lookup / resolve / list_models functions -- no new
//! routerplus release is needed when the catalog changes.
//!
//! Resolution order on refresh:
//!
//! 1. fresh local cache (unless `force`)
//! 2. network (conditional GET with ETag; 304 reuses the cache)
//! 3. stale local cache (network / validation failure)
//! 4. the catalog already active in this process (bundled or earlier)

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::catalog::{self, CatalogMeta, CatalogSnapshot, CatalogSource};
use crate::error::ModelConfigError;
use crate::model::HeaderMap;

/// The published catalog used when no explicit `url` is given.
pub const DEFAULT_CATALOG_URL: &str = "https://eccstartup.github.io/routerplus/catalog.json";

const CACHE_VERSION: u64 = 1;
const DEFAULT_TTL_SECONDS: u64 = 6 * 60 * 60;
const DEFAULT_TIMEOUT_SECONDS: u64 = 10;
const MAX_CATALOG_BYTES: usize = 10 * 1024 * 1024;

/// One response returned by a catalog fetch implementation.
#[derive(Debug, Clone)]
pub struct CatalogHttpResponse {
    pub status: u16,
    pub etag: Option<String>,
    pub body: String,
}

impl CatalogHttpResponse {
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        CatalogHttpResponse {
            status,
            etag: None,
            body: body.into(),
        }
    }

    pub fn with_etag(mut self, etag: impl Into<String>) -> Self {
        self.etag = Some(etag.into());
        self
    }
}

/// Options accepted by [`refresh_provider_catalog`] / [`refresh_provider_catalog_with`].
#[derive(Debug, Clone)]
pub struct RefreshCatalogOptions {
    /// Catalog document URL. Defaults to [`DEFAULT_CATALOG_URL`].
    pub url: Option<String>,
    /// Optional JSON cache file. Recommended outside browsers.
    pub cache_path: Option<PathBuf>,
    /// How long a cached copy is considered fresh. Default 6 hours; `0` always revalidates.
    pub ttl_seconds: Option<u64>,
    /// Network timeout in seconds (used by the built-in `ureq` fetcher). Default 10.
    pub timeout_seconds: Option<u64>,
    /// Ignore the TTL and contact the network (ETag revalidation still applies).
    pub force: bool,
    /// When every source fails, keep serving the active / stale catalog instead of returning an error.
    pub fallback: bool,
}

impl Default for RefreshCatalogOptions {
    fn default() -> Self {
        RefreshCatalogOptions {
            url: None,
            cache_path: None,
            ttl_seconds: None,
            timeout_seconds: None,
            force: false,
            fallback: true,
        }
    }
}

impl RefreshCatalogOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    pub fn with_cache_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.cache_path = Some(path.into());
        self
    }

    pub fn with_force(mut self, force: bool) -> Self {
        self.force = force;
        self
    }

    pub fn with_fallback(mut self, fallback: bool) -> Self {
        self.fallback = fallback;
        self
    }

    pub fn with_ttl_seconds(mut self, ttl_seconds: u64) -> Self {
        self.ttl_seconds = Some(ttl_seconds);
        self
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    url: String,
    etag: Option<String>,
    fetched_at: u64,
    revision: Option<String>,
    catalog: Value,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn is_localhost_http(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    for prefix in ["http://localhost", "http://127.0.0.1", "http://[::1]"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.is_empty() || rest.starts_with(':') || rest.starts_with('/') {
                return true;
            }
        }
    }
    false
}

fn validate_catalog_url(url: &str) -> Result<(), ModelConfigError> {
    if url.to_ascii_lowercase().starts_with("https://") || is_localhost_http(url) {
        return Ok(());
    }
    Err(ModelConfigError::invalid_param(format!(
        "Catalog URL must use https (got \"{url}\"); plain http is only allowed for localhost development"
    )))
}

fn read_cache(path: &Path, url: &str) -> Option<CacheEntry> {
    let text = fs::read_to_string(path).ok()?;
    let raw: Value = serde_json::from_str(&text).ok()?;
    let object = raw.as_object()?;
    if object.get("cache_version").and_then(Value::as_u64) != Some(CACHE_VERSION) {
        return None;
    }
    if object.get("url").and_then(Value::as_str) != Some(url) {
        return None;
    }
    let fetched_at = object.get("fetched_at").and_then(Value::as_u64)?;
    let etag = match object.get("etag") {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Null) | None => None,
        _ => return None,
    };
    let revision = match object.get("revision") {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Null) | None => None,
        _ => return None,
    };
    let catalog = object.get("catalog")?.clone();
    Some(CacheEntry {
        url: url.to_string(),
        etag,
        fetched_at,
        revision,
        catalog,
    })
}

fn write_cache(path: &Path, entry: &CacheEntry) -> Result<(), ModelConfigError> {
    let payload = json!({
        "cache_version": CACHE_VERSION,
        "url": entry.url,
        "etag": entry.etag,
        "fetched_at": entry.fetched_at,
        "revision": entry.revision,
        "catalog": entry.catalog,
    });
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|err| ModelConfigError::invalid_provider(format!("Could not serialize catalog cache: {err}")))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| ModelConfigError::io_error(format!("Could not create catalog cache directory: {err}")))?;
        }
    }
    let tmp = path.with_file_name(format!(
        "{}.{}.tmp",
        path.file_name().and_then(|name| name.to_str()).unwrap_or("catalog.json"),
        std::process::id()
    ));
    fs::write(&tmp, text + "\n")
        .map_err(|err| ModelConfigError::io_error(format!("Could not write catalog cache: {err}")))?;
    fs::rename(&tmp, path)
        .map_err(|err| ModelConfigError::io_error(format!("Could not replace catalog cache: {err}")))?;
    Ok(())
}

fn install_cache_entry(
    entry: &CacheEntry,
    url: &str,
    stale: bool,
    error: Option<String>,
) -> Result<CatalogSnapshot, ModelConfigError> {
    let text = serde_json::to_string(&entry.catalog)
        .map_err(|err| ModelConfigError::invalid_provider(format!("Invalid catalog cache: {err}")))?;
    let providers = crate::config::parse_provider_catalog(&text)?;
    let meta = CatalogMeta {
        source: CatalogSource::Cache,
        url: Some(url.to_string()),
        fetched_at: Some(entry.fetched_at),
        etag: entry.etag.clone(),
        revision: entry.revision.clone(),
        stale,
        error,
    };
    Ok(catalog::install_providers(providers, &meta))
}

fn refresh_attempt<F>(
    options: &RefreshCatalogOptions,
    url: &str,
    ttl_seconds: u64,
    now: u64,
    fetch: &mut F,
    cache_slot: &mut Option<CacheEntry>,
) -> Result<CatalogSnapshot, ModelConfigError>
where
    F: FnMut(&str, &HeaderMap) -> Result<CatalogHttpResponse, ModelConfigError>,
{
    validate_catalog_url(url)?;

    if let Some(path) = options.cache_path.as_deref() {
        *cache_slot = read_cache(path, url);
    }

    if let Some(entry) = cache_slot.clone() {
        if !options.force
            && ttl_seconds > 0
            && now >= entry.fetched_at
            && now - entry.fetched_at < ttl_seconds
        {
            match install_cache_entry(&entry, url, false, None) {
                Ok(snapshot) => return Ok(snapshot),
                Err(_) => *cache_slot = None,
            }
        }
    }

    let mut headers = HeaderMap::new();
    headers.insert("accept".to_string(), "application/json".to_string());
    headers.insert("cache-control".to_string(), "no-cache".to_string());
    if let Some(entry) = cache_slot.as_ref() {
        if let Some(etag) = &entry.etag {
            headers.insert("if-none-match".to_string(), etag.clone());
        }
    }

    let response = fetch(url, &headers)?;

    if response.status == 304 {
        let entry = cache_slot.as_ref().ok_or_else(|| {
            ModelConfigError::http_error("Catalog server returned HTTP 304 without a cached copy")
        })?;
        let updated = CacheEntry {
            fetched_at: now,
            ..entry.clone()
        };
        let snapshot = install_cache_entry(&updated, url, false, None)?;
        if let Some(path) = options.cache_path.as_deref() {
            let _ = write_cache(path, &updated);
        }
        return Ok(snapshot);
    }
    if !(200..300).contains(&response.status) {
        return Err(ModelConfigError::http_error(format!(
            "Catalog request failed with HTTP {}",
            response.status
        )));
    }
    if response.body.len() > MAX_CATALOG_BYTES {
        return Err(ModelConfigError::invalid_response(format!(
            "Catalog response is too large (limit {MAX_CATALOG_BYTES} bytes)"
        )));
    }
    let document: Value = serde_json::from_str(&response.body).map_err(|err| {
        ModelConfigError::invalid_response(format!("Catalog response is not valid JSON: {err}"))
    })?;
    let providers = crate::config::parse_provider_catalog(&response.body)?;
    let revision = sha256_hex(&response.body);
    let meta = CatalogMeta {
        source: CatalogSource::Network,
        url: Some(url.to_string()),
        fetched_at: Some(now),
        etag: response.etag.clone(),
        revision: Some(revision.clone()),
        stale: false,
        error: None,
    };
    let snapshot = catalog::install_providers(providers, &meta);
    if let Some(path) = options.cache_path.as_deref() {
        let entry = CacheEntry {
            url: url.to_string(),
            etag: response.etag,
            fetched_at: now,
            revision: Some(revision),
            catalog: document,
        };
        let _ = write_cache(path, &entry);
    }
    Ok(snapshot)
}

/// Refresh the provider catalog using a caller-supplied fetch implementation.
///
/// This is available without the `http` feature. `fetch` receives the URL and
/// request headers and returns [`CatalogHttpResponse`]. Returns metadata for the
/// catalog now in use; it does not return an error when a usable fallback exists
/// (the default, see [`RefreshCatalogOptions::fallback`]).
pub fn refresh_provider_catalog_with<F>(
    options: &RefreshCatalogOptions,
    mut fetch: F,
) -> Result<CatalogSnapshot, ModelConfigError>
where
    F: FnMut(&str, &HeaderMap) -> Result<CatalogHttpResponse, ModelConfigError>,
{
    let url = options
        .url
        .clone()
        .unwrap_or_else(|| DEFAULT_CATALOG_URL.to_string());
    let ttl_seconds = options.ttl_seconds.unwrap_or(DEFAULT_TTL_SECONDS);
    let now = now_unix();
    let mut cache: Option<CacheEntry> = None;

    let error = match refresh_attempt(options, &url, ttl_seconds, now, &mut fetch, &mut cache) {
        Ok(snapshot) => return Ok(snapshot),
        Err(error) => error,
    };

    if let Some(entry) = cache.as_ref() {
        if let Ok(snapshot) = install_cache_entry(entry, &url, true, Some(error.message.clone())) {
            return Ok(snapshot);
        }
    }

    if options.fallback {
        let current = catalog::catalog_snapshot();
        let meta = CatalogMeta {
            source: current.source,
            url: current.url.clone(),
            fetched_at: current.fetched_at,
            etag: current.etag.clone(),
            revision: current.revision.clone(),
            stale: true,
            error: Some(error.message.clone()),
        };
        return Ok(catalog::install_providers(catalog::providers().to_vec(), &meta));
    }

    Err(error)
}

/// Fetch the latest provider catalog over HTTP and make it active.
///
/// Requires the default `http` feature (backed by `ureq`).
#[cfg(feature = "http")]
pub fn refresh_provider_catalog(
    options: &RefreshCatalogOptions,
) -> Result<CatalogSnapshot, ModelConfigError> {
    let timeout = std::time::Duration::from_secs(options.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS));
    refresh_provider_catalog_with(options, |url, headers| ureq_fetch(url, headers, timeout))
}

#[cfg(feature = "http")]
fn ureq_fetch(
    url: &str,
    headers: &HeaderMap,
    timeout: std::time::Duration,
) -> Result<CatalogHttpResponse, ModelConfigError> {
    let agent = ureq::AgentBuilder::new().timeout(timeout).build();
    let mut request = agent.get(url);
    for (name, value) in headers {
        request = request.set(name, value);
    }
    match request.call() {
        Ok(response) => {
            let status = response.status();
            let etag = response.header("etag").map(str::to_string);
            let body = response
                .into_string()
                .map_err(|err| ModelConfigError::http_error(format!("Provider catalog request failed: {err}")))?;
            Ok(CatalogHttpResponse { status, etag, body })
        }
        Err(ureq::Error::Status(status, response)) => {
            let etag = response.header("etag").map(str::to_string);
            let body = response.into_string().unwrap_or_default();
            Ok(CatalogHttpResponse { status, etag, body })
        }
        Err(ureq::Error::Transport(transport)) => Err(ModelConfigError::http_error(format!(
            "Provider catalog request failed: {transport}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Small dependency-free SHA-256 (used only for the catalog content revision).
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_hex(input: &str) -> String {
    let mut data = input.as_bytes().to_vec();
    let bit_length = (data.len() as u64) * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_length.to_be_bytes());

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];

    for chunk in data.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (index, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7) ^ w[index - 15].rotate_right(18) ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17) ^ w[index - 2].rotate_right(19) ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    state.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::sha256_hex;

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

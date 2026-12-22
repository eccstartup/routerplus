//! Provider catalog registry.
//!
//! The bundled catalog is generated from provider preset YAML files. At runtime
//! a different catalog (for example one fetched from the static catalog service)
//! can be installed without replacing the crate; every lookup helper reads the
//! currently active catalog.

use std::collections::HashSet;
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;

use crate::error::ModelConfigError;
use crate::model::{LocalizedText, Provider};

#[derive(Deserialize)]
struct CatalogFile {
    providers: Vec<Provider>,
}

/// Where the currently active catalog came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSource {
    Bundled,
    Network,
    Cache,
    Custom,
}

impl CatalogSource {
    pub fn as_str(self) -> &'static str {
        match self {
            CatalogSource::Bundled => "bundled",
            CatalogSource::Network => "network",
            CatalogSource::Cache => "cache",
            CatalogSource::Custom => "custom",
        }
    }
}

/// Metadata about the currently active provider catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshot {
    pub source: CatalogSource,
    pub url: Option<String>,
    /// Unix time in seconds when this snapshot was fetched/written.
    pub fetched_at: Option<u64>,
    pub etag: Option<String>,
    pub revision: Option<String>,
    /// True when the last refresh failed and an older snapshot is being served.
    pub stale: bool,
    pub error: Option<String>,
    pub provider_count: usize,
    pub endpoint_count: usize,
}

/// Internal metadata used when installing a catalog.
#[derive(Debug, Clone)]
pub(crate) struct CatalogMeta {
    pub source: CatalogSource,
    pub url: Option<String>,
    pub fetched_at: Option<u64>,
    pub etag: Option<String>,
    pub revision: Option<String>,
    pub stale: bool,
    pub error: Option<String>,
}

impl CatalogMeta {
    pub(crate) fn bundled() -> Self {
        CatalogMeta {
            source: CatalogSource::Bundled,
            url: None,
            fetched_at: None,
            etag: None,
            revision: None,
            stale: false,
            error: None,
        }
    }

    pub(crate) fn custom() -> Self {
        CatalogMeta {
            source: CatalogSource::Custom,
            ..CatalogMeta::bundled()
        }
    }
}

struct ActiveCatalog {
    providers: Vec<Provider>,
    snapshot: CatalogSnapshot,
}

static ACTIVE: OnceLock<RwLock<&'static ActiveCatalog>> = OnceLock::new();

fn bundled_providers() -> Vec<Provider> {
    let raw = include_str!("../data/catalog.json");
    let parsed: CatalogFile =
        serde_json::from_str(raw).expect("embedded catalog.json must be valid");
    parsed.providers
}

fn snapshot_for(providers: &[Provider], meta: &CatalogMeta) -> CatalogSnapshot {
    CatalogSnapshot {
        source: meta.source,
        url: meta.url.clone(),
        fetched_at: meta.fetched_at,
        etag: meta.etag.clone(),
        revision: meta.revision.clone(),
        stale: meta.stale,
        error: meta.error.clone(),
        provider_count: providers.len(),
        endpoint_count: providers.iter().map(|p| p.endpoints.len()).sum(),
    }
}

fn active_lock() -> &'static RwLock<&'static ActiveCatalog> {
    ACTIVE.get_or_init(|| {
        let providers = bundled_providers();
        let snapshot = snapshot_for(&providers, &CatalogMeta::bundled());
        let state: &'static ActiveCatalog = Box::leak(Box::new(ActiveCatalog {
            providers,
            snapshot,
        }));
        RwLock::new(state)
    })
}

fn active_catalog() -> &'static ActiveCatalog {
    let lock = active_lock();
    let guard = lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard
}

fn install(providers: Vec<Provider>, meta: &CatalogMeta) -> CatalogSnapshot {
    let snapshot = snapshot_for(&providers, meta);
    let state: &'static ActiveCatalog = Box::leak(Box::new(ActiveCatalog {
        providers,
        snapshot: snapshot.clone(),
    }));
    let lock = active_lock();
    let mut guard = lock.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = state;
    snapshot
}

/// Metadata for the catalog currently used by the lookup / resolve functions.
pub fn catalog_snapshot() -> CatalogSnapshot {
    active_catalog().snapshot.clone()
}

/// Install an already-decoded provider list (internal; used by the loader).
pub(crate) fn install_providers(providers: Vec<Provider>, meta: &CatalogMeta) -> CatalogSnapshot {
    install(providers, meta)
}

/// Make a catalog document (shared snake_case format) the active catalog.
///
/// Parse/validation failures return `INVALID_PROVIDER` and leave the active
/// catalog untouched. After success, `providers`, `get_provider`,
/// `resolve_connection` and the other helpers use the new data.
pub fn install_provider_catalog(input: &str) -> Result<CatalogSnapshot, ModelConfigError> {
    let providers = crate::config::parse_provider_catalog(input)?;
    Ok(install(providers, &CatalogMeta::custom()))
}

/// Restore the provider catalog bundled with this crate.
pub fn reset_provider_catalog() -> CatalogSnapshot {
    install(bundled_providers(), &CatalogMeta::bundled())
}

/// A catalog example model matched by [`find_models`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelMatch {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
}

/// All providers of the currently active catalog, in catalog order.
pub fn providers() -> &'static [Provider] {
    &active_catalog().providers
}

/// Provider ids in catalog order.
pub fn provider_ids() -> Vec<&'static str> {
    providers().iter().map(|p| p.id.as_str()).collect()
}

/// Normalize a provider id: trim, lowercase, turn hyphens into underscores.
pub fn normalize_provider_id(id: &str) -> String {
    id.trim().to_lowercase().replace('-', "_")
}

/// Look up a provider by id. Ids are case-insensitive and accept hyphens in place
/// of underscores (`google-ai-studio` -> `google_ai_studio`).
pub fn get_provider(id: &str) -> Option<&'static Provider> {
    let catalog = providers();
    if let Some(found) = catalog.iter().find(|p| p.id == id) {
        return Some(found);
    }
    let normalized = normalize_provider_id(id);
    catalog.iter().find(|p| p.id == normalized)
}

/// Like [`get_provider`], but returns `PROVIDER_NOT_FOUND` when the id is unknown.
pub fn require_provider(id: &str) -> Result<&'static Provider, ModelConfigError> {
    get_provider(id).ok_or_else(|| {
        let known: Vec<&str> = provider_ids();
        ModelConfigError::provider_not_found(format!(
            "Unknown provider \"{}\". Known providers: {}",
            id,
            known.join(", ")
        ))
    })
}

/// Pick one language from a [`LocalizedText`] (falls back to English for unknown codes).
pub fn localized_text<'a>(text: &'a LocalizedText, language: &str) -> &'a str {
    text.get(language).unwrap_or(&text.en)
}

/// Search the example models in the currently active catalog.
///
/// Case-insensitive substring match; an empty query returns every known example.
pub fn find_models(query: &str) -> Vec<ModelMatch> {
    let needle = query.trim().to_lowercase();
    let mut matches = Vec::new();
    for provider in providers() {
        let mut seen: HashSet<&str> = HashSet::new();
        let provider_models = provider
            .model_discovery
            .example_models
            .iter()
            .map(String::as_str)
            .chain(
                provider
                    .endpoints
                    .iter()
                    .flat_map(|e| e.example_models.iter().map(String::as_str)),
            );
        for model in provider_models {
            if !seen.insert(model) {
                continue;
            }
            if needle.is_empty() || model.to_lowercase().contains(&needle) {
                matches.push(ModelMatch {
                    provider_id: provider.id.clone(),
                    provider_name: provider.display_name.en.clone(),
                    model: model.to_string(),
                });
            }
        }
    }
    matches
}

//! Built-in provider catalog, generated from provider preset YAML files.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::error::ModelConfigError;
use crate::model::{LocalizedText, Provider};

#[derive(Deserialize)]
struct CatalogFile {
    providers: Vec<Provider>,
}

static CATALOG: OnceLock<Vec<Provider>> = OnceLock::new();

fn all() -> &'static [Provider] {
    let catalog = CATALOG.get_or_init(|| {
        let raw = include_str!("../data/catalog.json");
        let parsed: CatalogFile =
            serde_json::from_str(raw).expect("embedded catalog.json must be valid");
        parsed.providers
    });
    catalog.as_slice()
}

/// A catalog example model matched by [`find_models`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelMatch {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
}

/// All built-in providers in alphabetical order.
pub fn providers() -> &'static [Provider] {
    all()
}

/// Provider ids in catalog order.
pub fn provider_ids() -> Vec<&'static str> {
    all().iter().map(|p| p.id.as_str()).collect()
}

/// Normalize a provider id: trim, lowercase, turn hyphens into underscores.
pub fn normalize_provider_id(id: &str) -> String {
    id.trim().to_lowercase().replace('-', "_")
}

/// Look up a provider by id. Ids are case-insensitive and accept hyphens in place
/// of underscores (`google-ai-studio` -> `google_ai_studio`).
pub fn get_provider(id: &str) -> Option<&'static Provider> {
    if let Some(found) = all().iter().find(|p| p.id == id) {
        return Some(found);
    }
    let normalized = normalize_provider_id(id);
    all().iter().find(|p| p.id == normalized)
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

/// Search the example models shipped with the catalog.
///
/// Case-insensitive substring match; an empty query returns every known example.
pub fn find_models(query: &str) -> Vec<ModelMatch> {
    let needle = query.trim().to_lowercase();
    let mut matches = Vec::new();
    for provider in all() {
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

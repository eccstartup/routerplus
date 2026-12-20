//! Shared configuration format (schema_version 1).
//!
//! Provider presets use the same snake_case JSON shape as `catalog/providers.json`.
//! Connection configs are snake_case JSON objects with `provider`, `api_key` and
//! optional `endpoint`, `model`, `params`, `extra_headers`. The TypeScript, Python
//! and Rust packages accept identical documents.

use serde::de;
use serde::{Deserialize, Deserializer};

use crate::connection::{connect, resolve_connection, ResolveOptions};
use crate::error::ModelConfigError;
use crate::model::{HeaderMap, Params, Provider};

/// Where a [`ConnectionConfig`] gets its provider from.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectionProvider {
    /// Id of a built-in catalog provider (case-insensitive, hyphens accepted).
    Id(String),
    /// Inline provider preset in the shared configuration format.
    Provider(Provider),
}

/// Connection configuration in the shared format.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionConfig {
    /// Built-in provider id or an inline provider preset.
    pub provider: ConnectionProvider,
    /// API key (or OAuth access token).
    pub api_key: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub params: Params,
    pub extra_headers: HeaderMap,
}

impl ConnectionProvider {
    pub fn from_id(id: impl Into<String>) -> Self {
        ConnectionProvider::Id(id.into())
    }

    pub fn from_provider(provider: Provider) -> Self {
        ConnectionProvider::Provider(provider)
    }
}

impl ConnectionConfig {
    pub fn new(provider: ConnectionProvider, api_key: impl Into<String>) -> Self {
        ConnectionConfig {
            provider,
            api_key: api_key.into(),
            endpoint: None,
            model: None,
            params: Params::new(),
            extra_headers: HeaderMap::new(),
        }
    }

    pub fn from_provider_id(id: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self::new(ConnectionProvider::from_id(id), api_key)
    }

    pub fn from_provider(provider: Provider, api_key: impl Into<String>) -> Self {
        Self::new(ConnectionProvider::from_provider(provider), api_key)
    }

    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(endpoint.into());
        self
    }

    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    pub fn param(mut self, id: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(id.into(), value.into());
        self
    }

    pub fn extra_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.insert(name.into(), value.into());
        self
    }
}

#[derive(Deserialize)]
struct RawConnectionConfig {
    provider: serde_json::Value,
    api_key: String,
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    params: Params,
    #[serde(default)]
    extra_headers: HeaderMap,
}

impl<'de> Deserialize<'de> for ConnectionConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawConnectionConfig::deserialize(deserializer)?;
        let provider = match raw.provider {
            serde_json::Value::String(id) => ConnectionProvider::Id(id),
            serde_json::Value::Object(map) => {
                let provider: Provider = serde_json::from_value(serde_json::Value::Object(map))
                    .map_err(|err| de::Error::custom(format!("provider: {err}")))?;
                ConnectionProvider::Provider(provider)
            }
            _ => {
                return Err(de::Error::custom(
                    "provider must be a provider id string or a provider config object",
                ));
            }
        };
        Ok(ConnectionConfig {
            provider,
            api_key: raw.api_key,
            endpoint: raw.endpoint,
            model: raw.model,
            params: raw.params,
            extra_headers: raw.extra_headers,
        })
    }
}

/// Parse one provider preset in the shared snake_case configuration format.
pub fn parse_provider_config(input: &str) -> Result<Provider, ModelConfigError> {
    serde_json::from_str::<Provider>(input)
        .map_err(|err| ModelConfigError::invalid_provider(format!("Invalid provider config: {err}")))
}

/// Parse a catalog document (`schema_version` 1 + `providers`) or a bare array.
pub fn parse_provider_catalog(input: &str) -> Result<Vec<Provider>, ModelConfigError> {
    let value: serde_json::Value = serde_json::from_str(input)
        .map_err(|err| ModelConfigError::invalid_provider(format!("Invalid provider catalog JSON: {err}")))?;
    let items = match value {
        serde_json::Value::Array(items) => items,
        serde_json::Value::Object(mut map) => {
            if let Some(version) = map.get("schema_version") {
                if version.as_f64() != Some(1.0) {
                    return Err(ModelConfigError::invalid_provider(format!(
                        "catalog.schema_version: unsupported version {version}"
                    )));
                }
            }
            match map.remove("providers") {
                Some(serde_json::Value::Array(items)) => items,
                _ => {
                    return Err(ModelConfigError::invalid_provider(
                        "catalog.providers: must be an array",
                    ));
                }
            }
        }
        _ => {
            return Err(ModelConfigError::invalid_provider(
                "catalog: must be an object or an array",
            ));
        }
    };
    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            serde_json::from_value::<Provider>(item).map_err(|err| {
                ModelConfigError::invalid_provider(format!(
                    "Invalid provider config at catalog.providers[{index}]: {err}"
                ))
            })
        })
        .collect()
}

/// Parse a shared snake_case connection config JSON string.
pub fn parse_connection_config(input: &str) -> Result<ConnectionConfig, ModelConfigError> {
    serde_json::from_str::<ConnectionConfig>(input).map_err(|err| {
        ModelConfigError::invalid_provider(format!("Invalid connection config: {err}"))
    })
}

fn options_from_config(config: &ConnectionConfig) -> ResolveOptions {
    let mut options = ResolveOptions::new(config.api_key.clone());
    options.endpoint = config.endpoint.clone();
    options.model = config.model.clone();
    options.params = config.params.clone();
    options.extra_headers = config.extra_headers.clone();
    options
}

/// Resolve a connection from a shared connection config.
///
/// `provider` may be a built-in id or an inline provider preset.
pub fn resolve_connection_from_config(
    config: &ConnectionConfig,
) -> Result<crate::connection::Connection, ModelConfigError> {
    let options = options_from_config(config);
    match &config.provider {
        ConnectionProvider::Id(id) => connect(id, &options),
        ConnectionProvider::Provider(provider) => resolve_connection(provider, &options),
    }
}

#[cfg(feature = "http")]
mod http_impl {
    use crate::connection::resolve_connection_for_discovery;
    use crate::discovery::{list_models_from_connection_with, ModelInfo};
    use crate::error::ModelConfigError;
    use crate::model::HeaderMap;

    use super::{options_from_config, ConnectionConfig, ConnectionProvider};

    /// Resolve a shared connection config and fetch the provider's model list
    /// with a caller-supplied fetcher.
    pub fn list_models_from_config_with<F>(
        config: &ConnectionConfig,
        fetch: F,
    ) -> Result<Vec<ModelInfo>, ModelConfigError>
    where
        F: FnOnce(&str, &HeaderMap) -> Result<String, ModelConfigError>,
    {
        let options = options_from_config(config);
        let connection = match &config.provider {
            ConnectionProvider::Id(id) => {
                let provider = crate::catalog::require_provider(id)?;
                resolve_connection_for_discovery(provider, &options)?
            }
            ConnectionProvider::Provider(provider) => {
                resolve_connection_for_discovery(provider, &options)?
            }
        };
        list_models_from_connection_with(&connection, fetch)
    }

    /// Resolve a shared connection config and fetch the provider's model list.
    pub fn list_models_from_config(
        config: &ConnectionConfig,
    ) -> Result<Vec<ModelInfo>, ModelConfigError> {
        list_models_from_config_with(config, crate::discovery::fetch_models)
    }
}

#[cfg(feature = "http")]
pub use http_impl::{list_models_from_config, list_models_from_config_with};

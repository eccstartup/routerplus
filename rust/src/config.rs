//! Shared configuration format (schema_version 1).
//!
//! Provider presets use the same snake_case JSON shape as `catalog/providers.json`.
//! Connection configs are snake_case JSON objects with `provider`, `api_key` and
//! optional `endpoint`, `model`, `params`, `extra_headers`. The TypeScript, Python
//! and Rust packages accept identical documents.

use std::collections::BTreeMap;

use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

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

impl From<&str> for ConnectionProvider {
    fn from(id: &str) -> Self {
        ConnectionProvider::Id(id.to_string())
    }
}

impl From<String> for ConnectionProvider {
    fn from(id: String) -> Self {
        ConnectionProvider::Id(id)
    }
}

impl From<Provider> for ConnectionProvider {
    fn from(provider: Provider) -> Self {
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

/// One named connection in the Connection Catalog: a shared
/// [`ConnectionConfig`] plus a stable `id` and an optional display `label`.
///
/// Catalog entries never store a model. The application chooses
/// `(connection id, model)` in its own config and passes the model explicitly
/// to [`resolve_connection_from_catalog`] / [`list_models_from_catalog`].
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionCatalogEntry {
    pub id: String,
    pub label: Option<String>,
    pub provider: ConnectionProvider,
    pub api_key: String,
    pub endpoint: Option<String>,
    pub params: Params,
    pub extra_headers: HeaderMap,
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

#[derive(Serialize)]
#[serde(untagged)]
enum ConnectionProviderRef<'a> {
    Id(&'a str),
    Provider(&'a Provider),
}

#[derive(Serialize)]
struct ConnectionConfigRef<'a> {
    provider: ConnectionProviderRef<'a>,
    api_key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a Params>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extra_headers: Option<&'a HeaderMap>,
}

impl<'a> ConnectionConfigRef<'a> {
    fn new(config: &'a ConnectionConfig) -> Self {
        let provider = match &config.provider {
            ConnectionProvider::Id(id) => ConnectionProviderRef::Id(id),
            ConnectionProvider::Provider(provider) => ConnectionProviderRef::Provider(provider),
        };
        ConnectionConfigRef {
            provider,
            api_key: &config.api_key,
            endpoint: config.endpoint.as_deref(),
            model: config.model.as_deref(),
            params: if config.params.is_empty() {
                None
            } else {
                Some(&config.params)
            },
            extra_headers: if config.extra_headers.is_empty() {
                None
            } else {
                Some(&config.extra_headers)
            },
        }
    }
}

impl Serialize for ConnectionConfig {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ConnectionConfigRef::new(self).serialize(serializer)
    }
}

#[derive(Serialize)]
struct ConnectionCatalogEntryRef<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'a str>,
    provider: ConnectionProviderRef<'a>,
    api_key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a Params>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extra_headers: Option<&'a HeaderMap>,
}

impl Serialize for ConnectionCatalogEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let provider = match &self.provider {
            ConnectionProvider::Id(id) => ConnectionProviderRef::Id(id),
            ConnectionProvider::Provider(provider) => ConnectionProviderRef::Provider(provider),
        };
        ConnectionCatalogEntryRef {
            id: &self.id,
            label: self.label.as_deref(),
            provider,
            api_key: &self.api_key,
            endpoint: self.endpoint.as_deref(),
            params: if self.params.is_empty() {
                None
            } else {
                Some(&self.params)
            },
            extra_headers: if self.extra_headers.is_empty() {
                None
            } else {
                Some(&self.extra_headers)
            },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ConnectionCatalogEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        decode_connection_catalog_entry(&value, "connection").map_err(de::Error::custom)
    }
}

/// Serialize a provider preset to the canonical snake_case JSON value.
pub fn provider_to_value(provider: &Provider) -> Value {
    serde_json::to_value(provider).expect("Provider always serializes to JSON")
}

/// Serialize a provider catalog document (`schema_version: 1`) to JSON.
pub fn provider_catalog_to_value(providers: &[Provider], source: Option<&str>) -> Value {
    let mut map = Map::new();
    map.insert("schema_version".to_string(), Value::from(1));
    if let Some(source) = source {
        map.insert("source".to_string(), Value::String(source.to_string()));
    }
    map.insert(
        "providers".to_string(),
        Value::Array(providers.iter().map(provider_to_value).collect()),
    );
    Value::Object(map)
}

/// Serialize a connection config to the canonical snake_case JSON value.
///
/// `endpoint` / `model` are included only when set; `params` / `extra_headers`
/// are included only when non-empty.
pub fn connection_config_to_value(config: &ConnectionConfig) -> Value {
    serde_json::to_value(config).expect("ConnectionConfig always serializes to JSON")
}

fn valid_connection_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => chars
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'),
        _ => false,
    }
}

fn decode_catalog_string_map(
    value: Option<&Value>,
    path: &str,
) -> Result<Params, ModelConfigError> {
    match value {
        None => Ok(Params::new()),
        Some(Value::Object(map)) => {
            let mut out = Params::new();
            for (key, item) in map {
                match item {
                    Value::String(text) => {
                        out.insert(key.clone(), text.clone());
                    }
                    _ => {
                        return Err(ModelConfigError::invalid_provider(format!(
                            "{path}.{key}: must be a string"
                        )));
                    }
                }
            }
            Ok(out)
        }
        Some(_) => Err(ModelConfigError::invalid_provider(format!(
            "{path}: must be an object"
        ))),
    }
}

fn decode_connection_catalog_entry(
    value: &Value,
    path: &str,
) -> Result<ConnectionCatalogEntry, ModelConfigError> {
    let map = value.as_object().ok_or_else(|| {
        ModelConfigError::invalid_provider(format!("{path}: must be an object"))
    })?;
    let id = match map.get("id") {
        Some(Value::String(id)) => id.clone(),
        _ => {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.id: must be a string"
            )));
        }
    };
    if !valid_connection_id(&id) {
        return Err(ModelConfigError::invalid_provider(format!(
            "{path}.id: must match ^[A-Za-z0-9][A-Za-z0-9_-]*$"
        )));
    }
    let label = match map.get("label") {
        None | Some(Value::Null) => None,
        Some(Value::String(label)) => Some(label.clone()),
        Some(_) => {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.label: must be a string"
            )));
        }
    };
    let provider = match map.get("provider") {
        Some(Value::String(id)) => ConnectionProvider::Id(id.clone()),
        Some(Value::Object(object)) => {
            let provider: Provider =
                serde_json::from_value(Value::Object(object.clone())).map_err(|err| {
                    ModelConfigError::invalid_provider(format!("{path}.provider: {err}"))
                })?;
            ConnectionProvider::Provider(provider)
        }
        _ => {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.provider: must be a provider id string or a provider config object"
            )));
        }
    };
    let api_key = match map.get("api_key") {
        None => String::new(),
        Some(Value::String(key)) => key.clone(),
        Some(_) => {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.api_key: must be a string"
            )));
        }
    };
    let endpoint = match map.get("endpoint") {
        None | Some(Value::Null) => None,
        Some(Value::String(endpoint)) => Some(endpoint.clone()),
        Some(_) => {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.endpoint: must be a string or null"
            )));
        }
    };
    let params = decode_catalog_string_map(map.get("params"), &format!("{path}.params"))?;
    let extra_headers =
        decode_catalog_string_map(map.get("extra_headers"), &format!("{path}.extra_headers"))?;
    Ok(ConnectionCatalogEntry {
        id,
        label,
        provider,
        api_key,
        endpoint,
        params,
        extra_headers,
    })
}

/// Parse a Connection Catalog document (`schema_version` 1 + `connections`) or
/// a bare array of catalog entries.
///
/// A catalog entry has no `model` field: any supplied `model` is ignored.
/// `api_key` may be omitted or empty; unknown fields are ignored.
pub fn parse_connection_catalog(
    input: &str,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let value: Value = serde_json::from_str(input).map_err(|err| {
        ModelConfigError::invalid_provider(format!("Invalid connection catalog JSON: {err}"))
    })?;
    let items = match value {
        Value::Array(items) => items,
        Value::Object(mut map) => {
            if let Some(version) = map.get("schema_version") {
                if version.as_f64() != Some(1.0) {
                    return Err(ModelConfigError::invalid_provider(format!(
                        "connection_catalog.schema_version: unsupported version {version}"
                    )));
                }
            }
            match map.remove("connections") {
                Some(Value::Array(items)) => items,
                _ => {
                    return Err(ModelConfigError::invalid_provider(
                        "connection_catalog.connections: must be an array",
                    ));
                }
            }
        }
        _ => {
            return Err(ModelConfigError::invalid_provider(
                "connection_catalog: must be an object or an array",
            ));
        }
    };
    let mut seen = std::collections::HashSet::new();
    let mut entries = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let path = format!("connections[{index}]");
        let entry = decode_connection_catalog_entry(item, &path)?;
        if !seen.insert(entry.id.clone()) {
            return Err(ModelConfigError::invalid_provider(format!(
                "{path}.id: duplicate id \"{}\"",
                entry.id
            )));
        }
        entries.push(entry);
    }
    Ok(entries)
}

/// Serialize a Connection Catalog to the canonical `schema_version: 1` JSON value.
pub fn connection_catalog_to_value(entries: &[ConnectionCatalogEntry]) -> Value {
    let mut map = Map::new();
    map.insert("schema_version".to_string(), Value::from(1));
    map.insert(
        "connections".to_string(),
        Value::Array(
            entries
                .iter()
                .map(|entry| {
                    serde_json::to_value(entry)
                        .expect("ConnectionCatalogEntry always serializes to JSON")
                })
                .collect(),
        ),
    );
    Value::Object(map)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct MapPatch {
    clear: bool,
    values: BTreeMap<String, Option<String>>,
}

/// Partial update for a [`ConnectionConfig`], built with the builder methods
/// or parsed from a snake_case JSON patch with [`parse_connection_config_patch`].
///
/// Omitted fields stay unchanged. `endpoint` / `model` can be cleared; map
/// fields merge entries and can remove individual keys or clear the map.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConnectionConfigPatch {
    provider: Option<ConnectionProvider>,
    api_key: Option<String>,
    endpoint: Option<Option<String>>,
    model: Option<Option<String>>,
    params: Option<MapPatch>,
    extra_headers: Option<MapPatch>,
}

impl ConnectionConfigPatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn provider(mut self, provider: impl Into<ConnectionProvider>) -> Self {
        self.provider = Some(provider.into());
        self
    }

    pub fn provider_id(self, id: impl Into<String>) -> Self {
        self.provider(ConnectionProvider::Id(id.into()))
    }

    pub fn inline_provider(self, provider: Provider) -> Self {
        self.provider(ConnectionProvider::Provider(provider))
    }

    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(Some(endpoint.into()));
        self
    }

    pub fn clear_endpoint(mut self) -> Self {
        self.endpoint = Some(None);
        self
    }

    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(Some(model.into()));
        self
    }

    pub fn clear_model(mut self) -> Self {
        self.model = Some(None);
        self
    }

    pub fn param(mut self, id: impl Into<String>, value: impl Into<String>) -> Self {
        self.params
            .get_or_insert_with(MapPatch::default)
            .values
            .insert(id.into(), Some(value.into()));
        self
    }

    pub fn remove_param(mut self, id: impl Into<String>) -> Self {
        self.params
            .get_or_insert_with(MapPatch::default)
            .values
            .insert(id.into(), None);
        self
    }

    pub fn clear_params(mut self) -> Self {
        self.params = Some(MapPatch {
            clear: true,
            values: BTreeMap::new(),
        });
        self
    }

    pub fn extra_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers
            .get_or_insert_with(MapPatch::default)
            .values
            .insert(name.into(), Some(value.into()));
        self
    }

    pub fn remove_extra_header(mut self, name: impl Into<String>) -> Self {
        self.extra_headers
            .get_or_insert_with(MapPatch::default)
            .values
            .insert(name.into(), None);
        self
    }

    pub fn clear_extra_headers(mut self) -> Self {
        self.extra_headers = Some(MapPatch {
            clear: true,
            values: BTreeMap::new(),
        });
        self
    }
}

fn parse_patch_nullable_string(
    value: &Value,
    path: &str,
) -> Result<Option<String>, ModelConfigError> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        _ => Err(ModelConfigError::invalid_provider(format!(
            "{path}: must be a string or null"
        ))),
    }
}

fn parse_patch_map(value: &Value, path: &str) -> Result<MapPatch, ModelConfigError> {
    match value {
        Value::Null => Ok(MapPatch {
            clear: true,
            values: BTreeMap::new(),
        }),
        Value::Object(map) => {
            let mut patch = MapPatch::default();
            for (key, item) in map {
                match item {
                    Value::Null => {
                        patch.values.insert(key.clone(), None);
                    }
                    Value::String(text) => {
                        patch.values.insert(key.clone(), Some(text.clone()));
                    }
                    _ => {
                        return Err(ModelConfigError::invalid_provider(format!(
                            "{path}.{key}: must be a string or null"
                        )));
                    }
                }
            }
            Ok(patch)
        }
        _ => Err(ModelConfigError::invalid_provider(format!(
            "{path}: must be an object or null"
        ))),
    }
}

/// Parse a snake_case JSON connection config patch.
///
/// Unknown keys are ignored. `null` clears `endpoint`, `model`, `params` or
/// `extra_headers`; map patches merge entries and `null` values remove keys.
pub fn parse_connection_config_patch(
    input: &str,
) -> Result<ConnectionConfigPatch, ModelConfigError> {
    let value: Value = serde_json::from_str(input).map_err(|err| {
        ModelConfigError::invalid_provider(format!("Invalid connection config patch JSON: {err}"))
    })?;
    let object = value.as_object().ok_or_else(|| {
        ModelConfigError::invalid_provider("patch: must be an object")
    })?;
    let mut patch = ConnectionConfigPatch::new();
    for (key, item) in object {
        match key.as_str() {
            "provider" => {
                let provider = match item {
                    Value::String(id) => ConnectionProvider::Id(id.clone()),
                    Value::Object(_) => {
                        let provider: Provider =
                            serde_json::from_value(item.clone()).map_err(|err| {
                                ModelConfigError::invalid_provider(format!(
                                    "patch.provider: {err}"
                                ))
                            })?;
                        ConnectionProvider::Provider(provider)
                    }
                    _ => {
                        return Err(ModelConfigError::invalid_provider(
                            "patch.provider: must be a provider id string or a provider config object",
                        ));
                    }
                };
                patch.provider = Some(provider);
            }
            "api_key" => match item {
                Value::String(api_key) => patch.api_key = Some(api_key.clone()),
                _ => {
                    return Err(ModelConfigError::invalid_provider(
                        "patch.api_key: must be a string",
                    ));
                }
            },
            "endpoint" => {
                patch.endpoint = Some(parse_patch_nullable_string(item, "patch.endpoint")?);
            }
            "model" => {
                patch.model = Some(parse_patch_nullable_string(item, "patch.model")?);
            }
            "params" => {
                patch.params = Some(parse_patch_map(item, "patch.params")?);
            }
            "extra_headers" => {
                patch.extra_headers = Some(parse_patch_map(item, "patch.extra_headers")?);
            }
            _ => {}
        }
    }
    Ok(patch)
}

fn apply_map_patch(map: &mut BTreeMap<String, String>, patch: &MapPatch) {
    if patch.clear {
        map.clear();
    }
    for (key, value) in &patch.values {
        match value {
            Some(value) => {
                map.insert(key.clone(), value.clone());
            }
            None => {
                map.remove(key);
            }
        }
    }
}

/// Return a new connection config with the patch applied.
pub fn update_connection_config(
    config: &ConnectionConfig,
    patch: &ConnectionConfigPatch,
) -> ConnectionConfig {
    let mut next = config.clone();
    if let Some(provider) = &patch.provider {
        next.provider = provider.clone();
    }
    if let Some(api_key) = &patch.api_key {
        next.api_key = api_key.clone();
    }
    if let Some(endpoint) = &patch.endpoint {
        next.endpoint = endpoint.clone();
    }
    if let Some(model) = &patch.model {
        next.model = model.clone();
    }
    if let Some(params) = &patch.params {
        apply_map_patch(&mut next.params, params);
    }
    if let Some(extra_headers) = &patch.extra_headers {
        apply_map_patch(&mut next.extra_headers, extra_headers);
    }
    next
}

pub(crate) fn merge_config_patch(target: &Value, patch: &Map<String, Value>) -> Value {
    let mut result = match target {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    for (key, value) in patch {
        match value {
            Value::Null => {
                result.remove(key);
            }
            Value::Object(nested) => {
                let existing = result.get(key).cloned().unwrap_or(Value::Null);
                result.insert(key.clone(), merge_config_patch(&existing, nested));
            }
            other => {
                result.insert(key.clone(), other.clone());
            }
        }
    }
    Value::Object(result)
}

/// Apply a JSON Merge Patch (RFC 7396 style) to a provider preset.
///
/// `null` deletes a field; objects merge recursively; arrays and scalars
/// replace the existing value. Returns the validated, decoded provider.
pub fn update_provider_config(
    provider: &Provider,
    patch: &Value,
) -> Result<Provider, ModelConfigError> {
    let patch_object = patch.as_object().ok_or_else(|| {
        ModelConfigError::invalid_provider("patch: must be an object")
    })?;
    let base = provider_to_value(provider);
    let merged = merge_config_patch(&base, patch_object);
    let text = serde_json::to_string(&merged).map_err(|err| {
        ModelConfigError::invalid_provider(format!("Invalid provider config JSON: {err}"))
    })?;
    parse_provider_config(&text)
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

fn catalog_resolve_options(
    entry: &ConnectionCatalogEntry,
    model: Option<&str>,
) -> ResolveOptions {
    let mut options = ResolveOptions::new(entry.api_key.clone());
    options.endpoint = entry.endpoint.clone();
    options.model = model.map(str::to_string);
    options.params = entry.params.clone();
    options.extra_headers = entry.extra_headers.clone();
    options
}

fn find_connection_catalog_entry<'a>(
    entries: &'a [ConnectionCatalogEntry],
    connection_id: &str,
) -> Result<&'a ConnectionCatalogEntry, ModelConfigError> {
    entries.iter().find(|entry| entry.id == connection_id).ok_or_else(|| {
        ModelConfigError::provider_not_found(format!(
            "Connection \"{connection_id}\" was not found in connection catalog"
        ))
    })
}

/// Resolve one Connection Catalog entry by id, with the application-chosen model.
pub fn resolve_connection_from_catalog(
    entries: &[ConnectionCatalogEntry],
    connection_id: &str,
    model: Option<&str>,
) -> Result<crate::connection::Connection, ModelConfigError> {
    let entry = find_connection_catalog_entry(entries, connection_id)?;
    let options = catalog_resolve_options(entry, model);
    match &entry.provider {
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
    use super::{catalog_resolve_options, find_connection_catalog_entry, ConnectionCatalogEntry};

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

    /// Fetch the model list for one Connection Catalog entry with a supplied fetcher.
    pub fn list_models_from_catalog_with<F>(
        entries: &[ConnectionCatalogEntry],
        connection_id: &str,
        fetch: F,
    ) -> Result<Vec<ModelInfo>, ModelConfigError>
    where
        F: FnOnce(&str, &HeaderMap) -> Result<String, ModelConfigError>,
    {
        let entry = find_connection_catalog_entry(entries, connection_id)?;
        let options = catalog_resolve_options(entry, None);
        let connection = match &entry.provider {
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

    /// Fetch the model list for one Connection Catalog entry.
    /// An empty `api_key` raises `MISSING_API_KEY`.
    pub fn list_models_from_catalog(
        entries: &[ConnectionCatalogEntry],
        connection_id: &str,
    ) -> Result<Vec<ModelInfo>, ModelConfigError> {
        list_models_from_catalog_with(entries, connection_id, crate::discovery::fetch_models)
    }
}

#[cfg(feature = "http")]
pub use http_impl::{
    list_models_from_catalog, list_models_from_catalog_with, list_models_from_config,
    list_models_from_config_with,
};

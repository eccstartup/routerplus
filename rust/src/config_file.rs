//! Helpers for creating, reading, writing and updating config files.
//!
//! Files use the shared snake_case JSON format (schema_version 1). Writes are
//! UTF-8: pretty-printed with two-space indentation and a trailing newline by
//! default, or compact with [`WriteOptions::pretty`] disabled.

use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::config::{
    parse_connection_config, parse_provider_catalog, parse_provider_config,
    update_connection_config, update_provider_config, ConnectionConfig, ConnectionConfigPatch,
};
use crate::error::ModelConfigError;
use crate::model::Provider;

/// Options for `write*` and `update*` file helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    /// Pretty-print with two-space indentation and a trailing newline (default `true`).
    pub pretty: bool,
    /// Create missing parent directories (default `true`).
    pub create_directories: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            pretty: true,
            create_directories: true,
        }
    }
}

impl WriteOptions {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Options for `create*` file helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateOptions {
    /// Replace an existing file instead of failing with `FILE_EXISTS` (default `false`).
    pub overwrite: bool,
    /// Pretty-print with two-space indentation and a trailing newline (default `true`).
    pub pretty: bool,
    /// Create missing parent directories (default `true`).
    pub create_directories: bool,
}

impl Default for CreateOptions {
    fn default() -> Self {
        CreateOptions {
            overwrite: false,
            pretty: true,
            create_directories: true,
        }
    }
}

impl CreateOptions {
    pub fn new() -> Self {
        Self::default()
    }
}

#[derive(Serialize)]
struct CatalogDocumentRef<'a> {
    schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'a str>,
    providers: &'a [Provider],
}

fn read_text(path: &Path) -> Result<String, ModelConfigError> {
    std::fs::read_to_string(path).map_err(|err| {
        ModelConfigError::io_error(format!("Failed to read {}: {err}", path.display()))
    })
}

fn write_text(path: &Path, text: &str, create_directories: bool) -> Result<(), ModelConfigError> {
    if create_directories {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|err| {
                    ModelConfigError::io_error(format!(
                        "Failed to create directory {}: {err}",
                        parent.display()
                    ))
                })?;
            }
        }
    }
    std::fs::write(path, text).map_err(|err| {
        ModelConfigError::io_error(format!("Failed to write {}: {err}", path.display()))
    })
}

fn ensure_create_target(path: &Path, overwrite: bool) -> Result<(), ModelConfigError> {
    if !overwrite && path.exists() {
        return Err(ModelConfigError::file_exists(format!(
            "Config file already exists: {}",
            path.display()
        )));
    }
    Ok(())
}

fn format_json<T: Serialize>(value: &T, pretty: bool) -> Result<String, ModelConfigError> {
    let text = if pretty {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    }
    .map_err(|err| {
        ModelConfigError::invalid_provider(format!("Failed to serialize config: {err}"))
    })?;
    if pretty {
        Ok(format!("{text}\n"))
    } else {
        Ok(text)
    }
}

fn normalize_provider(provider: &Provider) -> Result<Provider, ModelConfigError> {
    let compact = format_json(provider, false)?;
    parse_provider_config(&compact)
}

fn normalize_connection(config: &ConnectionConfig) -> Result<ConnectionConfig, ModelConfigError> {
    let compact = format_json(config, false)?;
    parse_connection_config(&compact)
}

fn catalog_text(
    providers: &[Provider],
    source: Option<&str>,
    pretty: bool,
) -> Result<String, ModelConfigError> {
    format_json(
        &CatalogDocumentRef {
            schema_version: 1,
            source,
            providers,
        },
        pretty,
    )
}

fn normalize_catalog(
    providers: &[Provider],
    source: Option<&str>,
    pretty: bool,
) -> Result<(String, Vec<Provider>), ModelConfigError> {
    let text = catalog_text(providers, source, pretty)?;
    let normalized = parse_provider_catalog(&text)?;
    Ok((text, normalized))
}

fn read_catalog_document(path: &Path) -> Result<(Option<String>, Vec<Provider>), ModelConfigError> {
    let text = read_text(path)?;
    let value: Value = serde_json::from_str(&text).map_err(|err| {
        ModelConfigError::invalid_provider(format!("Invalid provider catalog JSON: {err}"))
    })?;
    let source = match &value {
        Value::Object(map) => map.get("source").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    };
    let providers = parse_provider_catalog(&text)?;
    Ok((source, providers))
}

/// Read and parse a connection config file.
pub fn read_connection_config_file(path: &Path) -> Result<ConnectionConfig, ModelConfigError> {
    let text = read_text(path)?;
    parse_connection_config(&text)
}

/// Create a connection config file with default options (`overwrite: false`).
pub fn create_connection_config_file(
    path: &Path,
    config: &ConnectionConfig,
) -> Result<ConnectionConfig, ModelConfigError> {
    create_connection_config_file_with(path, config, &CreateOptions::default())
}

/// Create a connection config file; fails with `FILE_EXISTS` if present unless
/// `options.overwrite` is set.
pub fn create_connection_config_file_with(
    path: &Path,
    config: &ConnectionConfig,
    options: &CreateOptions,
) -> Result<ConnectionConfig, ModelConfigError> {
    let normalized = normalize_connection(config)?;
    let text = format_json(&normalized, options.pretty)?;
    ensure_create_target(path, options.overwrite)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Create or replace a connection config file with default options.
pub fn write_connection_config_file(
    path: &Path,
    config: &ConnectionConfig,
) -> Result<ConnectionConfig, ModelConfigError> {
    write_connection_config_file_with(path, config, &WriteOptions::default())
}

/// Create or replace a connection config file.
pub fn write_connection_config_file_with(
    path: &Path,
    config: &ConnectionConfig,
    options: &WriteOptions,
) -> Result<ConnectionConfig, ModelConfigError> {
    let normalized = normalize_connection(config)?;
    let text = format_json(&normalized, options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Read, patch, validate and rewrite a connection config file with default options.
pub fn update_connection_config_file(
    path: &Path,
    patch: &ConnectionConfigPatch,
) -> Result<ConnectionConfig, ModelConfigError> {
    update_connection_config_file_with(path, patch, &WriteOptions::default())
}

/// Read, patch, validate and rewrite a connection config file.
pub fn update_connection_config_file_with(
    path: &Path,
    patch: &ConnectionConfigPatch,
    options: &WriteOptions,
) -> Result<ConnectionConfig, ModelConfigError> {
    let current = read_connection_config_file(path)?;
    let updated = update_connection_config(&current, patch);
    let text = format_json(&updated, options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(updated)
}

/// Read and parse a single provider preset file.
pub fn read_provider_config_file(path: &Path) -> Result<Provider, ModelConfigError> {
    let text = read_text(path)?;
    parse_provider_config(&text)
}

/// Create a provider preset file with default options (`overwrite: false`).
pub fn create_provider_config_file(
    path: &Path,
    provider: &Provider,
) -> Result<Provider, ModelConfigError> {
    create_provider_config_file_with(path, provider, &CreateOptions::default())
}

/// Create a provider preset file; fails with `FILE_EXISTS` if present unless
/// `options.overwrite` is set.
pub fn create_provider_config_file_with(
    path: &Path,
    provider: &Provider,
    options: &CreateOptions,
) -> Result<Provider, ModelConfigError> {
    let normalized = normalize_provider(provider)?;
    let text = format_json(&normalized, options.pretty)?;
    ensure_create_target(path, options.overwrite)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Create or replace a provider preset file with default options.
pub fn write_provider_config_file(
    path: &Path,
    provider: &Provider,
) -> Result<Provider, ModelConfigError> {
    write_provider_config_file_with(path, provider, &WriteOptions::default())
}

/// Create or replace a provider preset file.
pub fn write_provider_config_file_with(
    path: &Path,
    provider: &Provider,
    options: &WriteOptions,
) -> Result<Provider, ModelConfigError> {
    let normalized = normalize_provider(provider)?;
    let text = format_json(&normalized, options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Read a provider preset file, apply a JSON Merge Patch, and rewrite it with
/// default options.
pub fn update_provider_config_file(
    path: &Path,
    patch: &Value,
) -> Result<Provider, ModelConfigError> {
    update_provider_config_file_with(path, patch, &WriteOptions::default())
}

/// Read a provider preset file, apply a JSON Merge Patch, and rewrite it.
pub fn update_provider_config_file_with(
    path: &Path,
    patch: &Value,
    options: &WriteOptions,
) -> Result<Provider, ModelConfigError> {
    let current = read_provider_config_file(path)?;
    let updated = update_provider_config(&current, patch)?;
    let text = format_json(&updated, options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(updated)
}

/// Read and parse a provider catalog file (object document or bare array).
pub fn read_provider_catalog_file(path: &Path) -> Result<Vec<Provider>, ModelConfigError> {
    let text = read_text(path)?;
    parse_provider_catalog(&text)
}

/// Create a provider catalog file (`schema_version: 1`) with default options.
pub fn create_provider_catalog_file(
    path: &Path,
    providers: &[Provider],
    source: Option<&str>,
) -> Result<Vec<Provider>, ModelConfigError> {
    create_provider_catalog_file_with(path, providers, source, &CreateOptions::default())
}

/// Create a provider catalog file (`schema_version: 1`); fails with
/// `FILE_EXISTS` if present unless `options.overwrite` is set.
pub fn create_provider_catalog_file_with(
    path: &Path,
    providers: &[Provider],
    source: Option<&str>,
    options: &CreateOptions,
) -> Result<Vec<Provider>, ModelConfigError> {
    let (text, normalized) = normalize_catalog(providers, source, options.pretty)?;
    ensure_create_target(path, options.overwrite)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Create or replace a provider catalog file (`schema_version: 1`) with
/// default options.
pub fn write_provider_catalog_file(
    path: &Path,
    providers: &[Provider],
    source: Option<&str>,
) -> Result<Vec<Provider>, ModelConfigError> {
    write_provider_catalog_file_with(path, providers, source, &WriteOptions::default())
}

/// Create or replace a provider catalog file (`schema_version: 1`).
pub fn write_provider_catalog_file_with(
    path: &Path,
    providers: &[Provider],
    source: Option<&str>,
    options: &WriteOptions,
) -> Result<Vec<Provider>, ModelConfigError> {
    let (text, normalized) = normalize_catalog(providers, source, options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Insert or replace a provider (matched by `id`) in an existing catalog file,
/// preserving the catalog `source`.
pub fn set_provider_in_catalog_file(
    path: &Path,
    provider: &Provider,
) -> Result<Vec<Provider>, ModelConfigError> {
    set_provider_in_catalog_file_with(path, provider, &WriteOptions::default())
}

/// Insert or replace a provider (matched by `id`) in an existing catalog file,
/// preserving the catalog `source`.
pub fn set_provider_in_catalog_file_with(
    path: &Path,
    provider: &Provider,
    options: &WriteOptions,
) -> Result<Vec<Provider>, ModelConfigError> {
    let (source, providers) = read_catalog_document(path)?;
    let normalized = normalize_provider(provider)?;
    let mut items = providers;
    if let Some(index) = items.iter().position(|item| item.id == normalized.id) {
        items[index] = normalized;
    } else {
        items.push(normalized);
    }
    let (text, result) = normalize_catalog(&items, source.as_deref(), options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(result)
}

/// Apply a JSON Merge Patch to one provider (matched by `id`) in an existing
/// catalog file, preserving the catalog `source`.
pub fn update_provider_in_catalog_file(
    path: &Path,
    provider_id: &str,
    patch: &Value,
) -> Result<Vec<Provider>, ModelConfigError> {
    update_provider_in_catalog_file_with(path, provider_id, patch, &WriteOptions::default())
}

/// Apply a JSON Merge Patch to one provider (matched by `id`) in an existing
/// catalog file, preserving the catalog `source`.
pub fn update_provider_in_catalog_file_with(
    path: &Path,
    provider_id: &str,
    patch: &Value,
    options: &WriteOptions,
) -> Result<Vec<Provider>, ModelConfigError> {
    let (source, providers) = read_catalog_document(path)?;
    let mut items = providers;
    match items.iter().position(|item| item.id == provider_id) {
        Some(index) => {
            let updated = update_provider_config(&items[index], patch)?;
            items[index] = updated;
        }
        None => {
            return Err(ModelConfigError::provider_not_found(format!(
                "Provider \"{provider_id}\" was not found in catalog file {}",
                path.display()
            )));
        }
    }
    let (text, result) = normalize_catalog(&items, source.as_deref(), options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(result)
}

/// Remove a provider (matched by `id`) from an existing catalog file,
/// preserving the catalog `source`.
pub fn remove_provider_from_catalog_file(
    path: &Path,
    provider_id: &str,
) -> Result<Vec<Provider>, ModelConfigError> {
    remove_provider_from_catalog_file_with(path, provider_id, &WriteOptions::default())
}

/// Remove a provider (matched by `id`) from an existing catalog file,
/// preserving the catalog `source`.
pub fn remove_provider_from_catalog_file_with(
    path: &Path,
    provider_id: &str,
    options: &WriteOptions,
) -> Result<Vec<Provider>, ModelConfigError> {
    let (source, providers) = read_catalog_document(path)?;
    let mut items = providers;
    match items.iter().position(|item| item.id == provider_id) {
        Some(index) => {
            items.remove(index);
        }
        None => {
            return Err(ModelConfigError::provider_not_found(format!(
                "Provider \"{provider_id}\" was not found in catalog file {}",
                path.display()
            )));
        }
    }
    let (text, result) = normalize_catalog(&items, source.as_deref(), options.pretty)?;
    write_text(path, &text, options.create_directories)?;
    Ok(result)
}

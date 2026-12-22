//! Helpers for creating, reading, writing and updating config files.
//!
//! Files use the shared snake_case JSON format (schema_version 1). Writes are
//! UTF-8: pretty-printed with two-space indentation and a trailing newline by
//! default, or compact with [`WriteOptions::pretty`] disabled.

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::config::{
    connection_catalog_to_value, merge_config_patch, parse_connection_catalog,
    parse_connection_config, parse_provider_catalog, parse_provider_config,
    update_connection_config, update_provider_config, ConnectionCatalogEntry, ConnectionConfig,
    ConnectionConfigPatch,
};
use crate::connection_template::list_connection_catalog_template;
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
    // Config files may contain a plaintext api_key: create and overwrite with 0600.
    let mut open_options = std::fs::OpenOptions::new();
    open_options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::fs::PermissionsExt;
        open_options.mode(0o600);
        let mut file = open_options.open(path).map_err(|err| {
            ModelConfigError::io_error(format!("Failed to write {}: {err}", path.display()))
        })?;
        file.write_all(text.as_bytes()).map_err(|err| {
            ModelConfigError::io_error(format!("Failed to write {}: {err}", path.display()))
        })?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|err| {
                ModelConfigError::io_error(format!(
                    "Failed to set permissions on {}: {err}",
                    path.display()
                ))
            })?;
    }
    #[cfg(not(unix))]
    {
        let mut file = open_options.open(path).map_err(|err| {
            ModelConfigError::io_error(format!("Failed to write {}: {err}", path.display()))
        })?;
        file.write_all(text.as_bytes()).map_err(|err| {
            ModelConfigError::io_error(format!("Failed to write {}: {err}", path.display()))
        })?;
    }
    Ok(())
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

fn normalize_connection_catalog_entry(
    entry: &ConnectionCatalogEntry,
) -> Result<ConnectionCatalogEntry, ModelConfigError> {
    let value = serde_json::to_value(entry).map_err(|err| {
        ModelConfigError::invalid_provider(format!(
            "Failed to serialize connection catalog entry: {err}"
        ))
    })?;
    let text = serde_json::to_string(&Value::Array(vec![value])).map_err(|err| {
        ModelConfigError::invalid_provider(format!(
            "Failed to serialize connection catalog entry: {err}"
        ))
    })?;
    let mut entries = parse_connection_catalog(&text)?;
    Ok(entries.remove(0))
}

fn write_connection_catalog(
    path: &Path,
    entries: Vec<ConnectionCatalogEntry>,
    pretty: bool,
    create_directories: bool,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let value = connection_catalog_to_value(&entries);
    let text = format_json(&value, pretty)?;
    let normalized = parse_connection_catalog(&text)?;
    write_text(path, &text, create_directories)?;
    Ok(normalized)
}

/// Read and parse a Connection Catalog file (object document or bare array).
pub fn read_connection_catalog_file(
    path: &Path,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let text = read_text(path)?;
    parse_connection_catalog(&text)
}

/// Create a Connection Catalog file (`schema_version: 1`) with default options.
pub fn create_connection_catalog_file(
    path: &Path,
    entries: &[ConnectionCatalogEntry],
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    create_connection_catalog_file_with(path, entries, &CreateOptions::default())
}

/// Create a Connection Catalog file (`schema_version: 1`); fails with
/// `FILE_EXISTS` if present unless `options.overwrite` is set.
pub fn create_connection_catalog_file_with(
    path: &Path,
    entries: &[ConnectionCatalogEntry],
    options: &CreateOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let value = connection_catalog_to_value(entries);
    let text = format_json(&value, options.pretty)?;
    let normalized = parse_connection_catalog(&text)?;
    ensure_create_target(path, options.overwrite)?;
    write_text(path, &text, options.create_directories)?;
    Ok(normalized)
}

/// Create or replace a Connection Catalog file (`schema_version: 1`) with
/// default options.
pub fn write_connection_catalog_file(
    path: &Path,
    entries: &[ConnectionCatalogEntry],
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    write_connection_catalog_file_with(path, entries, &WriteOptions::default())
}

/// Create or replace a Connection Catalog file (`schema_version: 1`).
pub fn write_connection_catalog_file_with(
    path: &Path,
    entries: &[ConnectionCatalogEntry],
    options: &WriteOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    write_connection_catalog(
        path,
        entries.to_vec(),
        options.pretty,
        options.create_directories,
    )
}

/// Insert or replace a connection (matched by `id`) in a Connection Catalog file.
pub fn set_connection_in_catalog_file(
    path: &Path,
    entry: &ConnectionCatalogEntry,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    set_connection_in_catalog_file_with(path, entry, &WriteOptions::default())
}

/// Insert or replace a connection (matched by `id`) in a Connection Catalog file.
pub fn set_connection_in_catalog_file_with(
    path: &Path,
    entry: &ConnectionCatalogEntry,
    options: &WriteOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let mut items = read_connection_catalog_file(path)?;
    let normalized = normalize_connection_catalog_entry(entry)?;
    if let Some(index) = items
        .iter()
        .position(|item| item.id == normalized.id)
    {
        items[index] = normalized;
    } else {
        items.push(normalized);
    }
    write_connection_catalog(
        path,
        items,
        options.pretty,
        options.create_directories,
    )
}

fn update_catalog_entry(
    entry: &ConnectionCatalogEntry,
    patch: &Value,
) -> Result<ConnectionCatalogEntry, ModelConfigError> {
    let patch_object = patch.as_object().ok_or_else(|| {
        ModelConfigError::invalid_provider("patch: must be an object")
    })?;
    if let Some(id) = patch_object.get("id") {
        if id != &Value::String(entry.id.clone()) {
            return Err(ModelConfigError::invalid_provider(
                "patch.id: connection id cannot be changed",
            ));
        }
    }
    let base = serde_json::to_value(entry).map_err(|err| {
        ModelConfigError::invalid_provider(format!(
            "Failed to serialize connection catalog entry: {err}"
        ))
    })?;
    let merged = merge_config_patch(&base, patch_object);
    let text = serde_json::to_string(&Value::Array(vec![merged])).map_err(|err| {
        ModelConfigError::invalid_provider(format!(
            "Failed to serialize connection catalog entry: {err}"
        ))
    })?;
    let mut entries = parse_connection_catalog(&text)?;
    Ok(entries.remove(0))
}

/// Apply a JSON Merge Patch to one connection (matched by `id`) in a
/// Connection Catalog file. `null` deletes a field; the `id` cannot be changed.
pub fn update_connection_in_catalog_file(
    path: &Path,
    connection_id: &str,
    patch: &Value,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    update_connection_in_catalog_file_with(path, connection_id, patch, &WriteOptions::default())
}

/// Apply a JSON Merge Patch to one connection (matched by `id`) in a
/// Connection Catalog file.
pub fn update_connection_in_catalog_file_with(
    path: &Path,
    connection_id: &str,
    patch: &Value,
    options: &WriteOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let mut items = read_connection_catalog_file(path)?;
    match items.iter().position(|item| item.id == connection_id) {
        Some(index) => {
            items[index] = update_catalog_entry(&items[index], patch)?;
        }
        None => {
            return Err(ModelConfigError::provider_not_found(format!(
                "Connection \"{connection_id}\" was not found in catalog file {}",
                path.display()
            )));
        }
    }
    write_connection_catalog(
        path,
        items,
        options.pretty,
        options.create_directories,
    )
}

/// Remove a connection (matched by `id`) from a Connection Catalog file.
pub fn remove_connection_from_catalog_file(
    path: &Path,
    connection_id: &str,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    remove_connection_from_catalog_file_with(path, connection_id, &WriteOptions::default())
}

/// Remove a connection (matched by `id`) from a Connection Catalog file.
pub fn remove_connection_from_catalog_file_with(
    path: &Path,
    connection_id: &str,
    options: &WriteOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let mut items = read_connection_catalog_file(path)?;
    match items.iter().position(|item| item.id == connection_id) {
        Some(index) => {
            items.remove(index);
        }
        None => {
            return Err(ModelConfigError::provider_not_found(format!(
                "Connection \"{connection_id}\" was not found in catalog file {}",
                path.display()
            )));
        }
    }
    write_connection_catalog(
        path,
        items,
        options.pretty,
        options.create_directories,
    )
}

/// Ensure a Connection Catalog file exists. When missing, create it from the
/// built-in provider/endpoint template with empty API keys. When present, read
/// and return it unchanged (templates are never appended automatically).
pub fn ensure_connection_catalog_file(
    path: &Path,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    ensure_connection_catalog_file_with(path, &WriteOptions::default())
}

/// Ensure a Connection Catalog file exists with explicit write options.
pub fn ensure_connection_catalog_file_with(
    path: &Path,
    options: &WriteOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    if path.exists() {
        return read_connection_catalog_file(path);
    }
    write_connection_catalog_file_with(path, list_connection_catalog_template(), options)
}

/// Options for `sync_connection_catalog_file_with_template_with`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionCatalogTemplateSyncOptions {
    /// Pretty-print with two-space indentation and a trailing newline (default `true`).
    pub pretty: bool,
    /// Create missing parent directories (default `true`).
    pub create_directories: bool,
    /// Restrict the append operation to these template ids (default: all).
    pub ids: Option<Vec<String>>,
}

impl Default for ConnectionCatalogTemplateSyncOptions {
    fn default() -> Self {
        ConnectionCatalogTemplateSyncOptions {
            pretty: true,
            create_directories: true,
            ids: None,
        }
    }
}

impl ConnectionCatalogTemplateSyncOptions {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Append built-in template connections whose `id` is not yet present in the
/// file. Existing entries are never overwritten, user-owned connections are
/// kept, and nothing is removed.
pub fn sync_connection_catalog_file_with_template(
    path: &Path,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    sync_connection_catalog_file_with_template_with(
        path,
        &ConnectionCatalogTemplateSyncOptions::default(),
    )
}

/// Append built-in template connections with explicit sync options.
pub fn sync_connection_catalog_file_with_template_with(
    path: &Path,
    options: &ConnectionCatalogTemplateSyncOptions,
) -> Result<Vec<ConnectionCatalogEntry>, ModelConfigError> {
    let template = list_connection_catalog_template();
    let selected: Vec<ConnectionCatalogEntry> = if let Some(ids) = &options.ids {
        let known: HashSet<&str> = template.iter().map(|entry| entry.id.as_str()).collect();
        let mut wanted: HashSet<&str> = HashSet::new();
        for id in ids {
            if !known.contains(id.as_str()) {
                return Err(ModelConfigError::invalid_provider(format!(
                    "options.ids: unknown connection template id \"{id}\""
                )));
            }
            wanted.insert(id.as_str());
        }
        template
            .iter()
            .filter(|entry| wanted.contains(entry.id.as_str()))
            .cloned()
            .collect()
    } else {
        template.to_vec()
    };
    let existed = path.exists();
    let existing = if existed {
        read_connection_catalog_file(path)?
    } else {
        Vec::new()
    };
    let present: HashSet<&str> = existing.iter().map(|entry| entry.id.as_str()).collect();
    let additions: Vec<ConnectionCatalogEntry> = selected
        .into_iter()
        .filter(|entry| !present.contains(entry.id.as_str()))
        .collect();
    if additions.is_empty() && existed {
        return Ok(existing);
    }
    let mut merged = existing;
    merged.extend(additions);
    write_connection_catalog(
        path,
        merged,
        options.pretty,
        options.create_directories,
    )
}

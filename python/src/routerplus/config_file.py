"""Helpers for creating, reading, writing and updating config files.

Files use the shared snake_case JSON format (schema_version 1). Writes are
UTF-8 with ``\\n`` line endings: pretty-printed with two-space indentation and a
trailing newline by default, or compact when ``pretty=False``.
"""

from __future__ import annotations

import json
import os
from typing import Any, Iterable, Mapping, Optional, Tuple, Union

from .config import (
    ConnectionConfig,
    connection_config_to_json,
    create_connection_config,
    parse_connection_config,
    parse_provider_catalog,
    parse_provider_config,
    provider_catalog_to_json,
    provider_to_json,
    update_connection_config,
    update_provider_config,
)
from .errors import ModelConfigError
from .models import Provider

PathLike = Union[str, os.PathLike]


def _path_str(path: PathLike) -> str:
    return os.fspath(path)


def _io_error(action: str, path: str, exc: OSError) -> ModelConfigError:
    return ModelConfigError("IO_ERROR", "Failed to %s %s: %s" % (action, path, exc))


def _read_text(path: PathLike) -> str:
    resolved = _path_str(path)
    try:
        with open(resolved, "r", encoding="utf-8") as handle:
            return handle.read()
    except OSError as exc:
        raise _io_error("read", resolved, exc) from exc


def _format_json(value: Any, pretty: bool) -> str:
    if pretty:
        return json.dumps(value, ensure_ascii=False, indent=2) + "\n"
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def _write_text(path: PathLike, text: str, create_directories: bool) -> None:
    resolved = _path_str(path)
    try:
        if create_directories:
            parent = os.path.dirname(resolved)
            if parent and not os.path.isdir(parent):
                os.makedirs(parent, exist_ok=True)
        with open(resolved, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
    except OSError as exc:
        raise _io_error("write", resolved, exc) from exc


def _ensure_create_target(path: PathLike, overwrite: bool) -> None:
    resolved = _path_str(path)
    if not overwrite and os.path.exists(resolved):
        raise ModelConfigError(
            "FILE_EXISTS", "Config file already exists: %s" % resolved
        )


def _write_connection(
    path: PathLike,
    json_value: Mapping[str, Any],
    config: ConnectionConfig,
    pretty: bool,
    create_directories: bool,
) -> ConnectionConfig:
    _write_text(path, _format_json(json_value, pretty), create_directories)
    return config


def _normalize_provider(input: Any) -> Provider:
    return parse_provider_config(provider_to_json(input))


def _read_catalog_document(path: PathLike) -> Tuple[Optional[str], Tuple[Provider, ...]]:
    text = _read_text(path)
    try:
        raw = json.loads(text)
    except ValueError as exc:
        raise ModelConfigError(
            "INVALID_PROVIDER", "Invalid provider catalog JSON: %s" % exc
        ) from exc
    providers = parse_provider_catalog(raw)
    source: Optional[str] = None
    if isinstance(raw, Mapping) and isinstance(raw.get("source"), str):
        source = raw["source"]
    return source, providers


def _write_catalog(
    path: PathLike,
    providers: Iterable[Any],
    source: Optional[str],
    pretty: bool,
    create_directories: bool,
) -> Tuple[Provider, ...]:
    json_value = provider_catalog_to_json(providers, source=source)
    normalized = parse_provider_catalog(json_value)
    _write_text(path, _format_json(json_value, pretty), create_directories)
    return normalized


def read_connection_config_file(path: PathLike) -> ConnectionConfig:
    """Read and parse a connection config file."""
    return parse_connection_config(_read_text(path))


def create_connection_config_file(
    path: PathLike,
    config: Any,
    *,
    overwrite: bool = False,
    pretty: bool = True,
    create_directories: bool = True,
) -> ConnectionConfig:
    """Create a connection config file; fails with ``FILE_EXISTS`` if present."""
    json_value = connection_config_to_json(config)
    normalized = parse_connection_config(json_value)
    _ensure_create_target(path, overwrite)
    return _write_connection(path, json_value, normalized, pretty, create_directories)


def write_connection_config_file(
    path: PathLike,
    config: Any,
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> ConnectionConfig:
    """Create or replace a connection config file."""
    json_value = connection_config_to_json(config)
    normalized = parse_connection_config(json_value)
    return _write_connection(path, json_value, normalized, pretty, create_directories)


def update_connection_config_file(
    path: PathLike,
    patch: Mapping[str, Any],
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> ConnectionConfig:
    """Read, patch, validate and rewrite a connection config file."""
    current = read_connection_config_file(path)
    updated = update_connection_config(current, patch)
    json_value = connection_config_to_json(updated)
    return _write_connection(path, json_value, updated, pretty, create_directories)


def read_provider_config_file(path: PathLike) -> Provider:
    """Read and parse a single provider preset file."""
    return parse_provider_config(_read_text(path))


def create_provider_config_file(
    path: PathLike,
    provider: Any,
    *,
    overwrite: bool = False,
    pretty: bool = True,
    create_directories: bool = True,
) -> Provider:
    """Create a provider preset file; fails with ``FILE_EXISTS`` if present."""
    normalized = _normalize_provider(provider)
    json_value = provider_to_json(normalized)
    _ensure_create_target(path, overwrite)
    _write_text(path, _format_json(json_value, pretty), create_directories)
    return normalized


def write_provider_config_file(
    path: PathLike,
    provider: Any,
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> Provider:
    """Create or replace a provider preset file."""
    normalized = _normalize_provider(provider)
    json_value = provider_to_json(normalized)
    _write_text(path, _format_json(json_value, pretty), create_directories)
    return normalized


def update_provider_config_file(
    path: PathLike,
    patch: Mapping[str, Any],
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> Provider:
    """Read a provider preset file, apply a JSON Merge Patch, and rewrite it."""
    current = read_provider_config_file(path)
    updated = update_provider_config(current, patch)
    _write_text(path, _format_json(provider_to_json(updated), pretty), create_directories)
    return updated


def read_provider_catalog_file(path: PathLike) -> Tuple[Provider, ...]:
    """Read and parse a provider catalog file (object document or bare array)."""
    return parse_provider_catalog(_read_text(path))


def create_provider_catalog_file(
    path: PathLike,
    providers: Iterable[Any],
    *,
    source: Optional[str] = None,
    overwrite: bool = False,
    pretty: bool = True,
    create_directories: bool = True,
) -> Tuple[Provider, ...]:
    """Create a provider catalog file (``schema_version`` 1)."""
    json_value = provider_catalog_to_json(providers, source=source)
    normalized = parse_provider_catalog(json_value)
    _ensure_create_target(path, overwrite)
    _write_text(path, _format_json(json_value, pretty), create_directories)
    return normalized


def write_provider_catalog_file(
    path: PathLike,
    providers: Iterable[Any],
    *,
    source: Optional[str] = None,
    pretty: bool = True,
    create_directories: bool = True,
) -> Tuple[Provider, ...]:
    """Create or replace a provider catalog file (``schema_version`` 1)."""
    return _write_catalog(path, providers, source, pretty, create_directories)


def set_provider_in_catalog_file(
    path: PathLike,
    provider: Any,
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> Tuple[Provider, ...]:
    """Insert or replace a provider (matched by ``id``) in a catalog file."""
    source, providers = _read_catalog_document(path)
    normalized = _normalize_provider(provider)
    items = list(providers)
    for index, item in enumerate(items):
        if item.id == normalized.id:
            items[index] = normalized
            break
    else:
        items.append(normalized)
    return _write_catalog(path, items, source, pretty, create_directories)


def _require_provider_id(provider_id: Any) -> str:
    if not isinstance(provider_id, str):
        raise ModelConfigError("INVALID_PROVIDER", "providerId: must be a string")
    return provider_id


def update_provider_in_catalog_file(
    path: PathLike,
    provider_id: str,
    patch: Mapping[str, Any],
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> Tuple[Provider, ...]:
    """Apply a JSON Merge Patch to one provider (matched by ``id``)."""
    wanted = _require_provider_id(provider_id)
    source, providers = _read_catalog_document(path)
    items = list(providers)
    for index, item in enumerate(items):
        if item.id == wanted:
            items[index] = update_provider_config(item, patch)
            break
    else:
        raise ModelConfigError(
            "PROVIDER_NOT_FOUND",
            'Provider "%s" was not found in catalog file %s' % (wanted, _path_str(path)),
        )
    return _write_catalog(path, items, source, pretty, create_directories)


def remove_provider_from_catalog_file(
    path: PathLike,
    provider_id: str,
    *,
    pretty: bool = True,
    create_directories: bool = True,
) -> Tuple[Provider, ...]:
    """Remove a provider (matched by ``id``) from a catalog file."""
    wanted = _require_provider_id(provider_id)
    source, providers = _read_catalog_document(path)
    items = list(providers)
    for index, item in enumerate(items):
        if item.id == wanted:
            del items[index]
            break
    else:
        raise ModelConfigError(
            "PROVIDER_NOT_FOUND",
            'Provider "%s" was not found in catalog file %s' % (wanted, _path_str(path)),
        )
    return _write_catalog(path, items, source, pretty, create_directories)


__all__ = [
    "PathLike",
    "read_connection_config_file",
    "create_connection_config_file",
    "write_connection_config_file",
    "update_connection_config_file",
    "read_provider_config_file",
    "create_provider_config_file",
    "write_provider_config_file",
    "update_provider_config_file",
    "read_provider_catalog_file",
    "create_provider_catalog_file",
    "write_provider_catalog_file",
    "set_provider_in_catalog_file",
    "update_provider_in_catalog_file",
    "remove_provider_from_catalog_file",
]

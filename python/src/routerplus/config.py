"""Shared configuration format (schema_version 1).

Provider presets use the same snake_case JSON shape as ``catalog/providers.json``.
Connection configs are snake_case JSON objects with ``provider``, ``api_key`` and
optional ``endpoint``, ``model``, ``params``, ``extra_headers``. The TypeScript,
Python and Rust packages accept identical documents.
"""

from __future__ import annotations

import copy
import json
import re
from collections.abc import Iterable
from dataclasses import dataclass, field
from types import MappingProxyType
from typing import Any, Dict, List, Mapping, Optional, Tuple, Union

from .connection import resolve_connection
from .discovery import FetchLike, list_models
from .errors import ModelConfigError
from .models import ModelInfo, Provider, ResolveOptions, provider_from_json

_EMPTY: Mapping[str, str] = MappingProxyType({})
_MISSING = object()


def _invalid(message: str) -> ModelConfigError:
    return ModelConfigError("INVALID_PROVIDER", message)


@dataclass(frozen=True)
class ConnectionConfig:
    """Connection configuration in the shared format, decoded into Python names."""

    provider: Union[str, Provider]
    api_key: str
    endpoint: Optional[str] = None
    model: Optional[str] = None
    params: Mapping[str, str] = field(default_factory=lambda: _EMPTY)
    extra_headers: Mapping[str, str] = field(default_factory=lambda: _EMPTY)


@dataclass(frozen=True)
class ConnectionCatalogEntry(ConnectionConfig):
    """A named shared ConnectionConfig: adds a stable ``id`` and optional ``label``.

    Catalog entries never store a model. The application chooses
    ``(connection id, model)`` in its own config and passes the model explicitly
    to :func:`resolve_connection_from_catalog` / :func:`list_models_from_catalog`.
    """

    id: str = ""
    label: Optional[str] = None


_CONNECTION_ID_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")


def _decode_json(input: Any, what: str) -> Any:
    if isinstance(input, str):
        try:
            return json.loads(input)
        except ValueError as exc:
            raise _invalid("Invalid %s JSON: %s" % (what, exc)) from exc
    return input


def _decode_provider(raw: Any, path: str) -> Provider:
    if not isinstance(raw, Mapping):
        raise _invalid("%s: must be an object" % path)
    try:
        return provider_from_json(dict(raw))
    except (ValueError, TypeError, KeyError) as exc:
        raise _invalid("Invalid provider config: %s" % exc) from exc


def parse_provider_config(input: Any) -> Provider:
    """Parse one provider preset in the shared snake_case configuration format."""
    raw = _decode_json(input, "provider config")
    return _decode_provider(raw, "provider")


def parse_provider_catalog(input: Any) -> Tuple[Provider, ...]:
    """Parse a catalog document (``schema_version`` 1 + ``providers``) or a bare array."""
    raw = _decode_json(input, "provider catalog")
    if isinstance(raw, (list, tuple)):
        items: Any = raw
    elif isinstance(raw, Mapping):
        version = raw.get("schema_version", _MISSING)
        if version is not _MISSING:
            if isinstance(version, bool) or version != 1:
                raise _invalid("catalog.schema_version: unsupported version %r" % (version,))
        providers = raw.get("providers", _MISSING)
        if not isinstance(providers, (list, tuple)):
            raise _invalid("catalog.providers: must be an array")
        items = providers
    else:
        raise _invalid("catalog: must be an object or an array")
    return tuple(
        _decode_provider(item, "catalog.providers[%d]" % index)
        for index, item in enumerate(items)
    )


def _required_str(obj: Mapping[str, Any], key: str, path: str) -> str:
    value = obj.get(key, _MISSING)
    if not isinstance(value, str):
        raise _invalid("%s.%s: must be a string" % (path, key))
    return value


def _optional_str(obj: Mapping[str, Any], key: str, path: str) -> Optional[str]:
    if key not in obj or obj[key] is None:
        return None
    value = obj[key]
    if not isinstance(value, str):
        raise _invalid("%s.%s: must be a string or null" % (path, key))
    return value


def _string_map(obj: Mapping[str, Any], key: str, path: str) -> Mapping[str, str]:
    if key not in obj:
        return _EMPTY
    value = obj[key]
    if not isinstance(value, Mapping):
        raise _invalid("%s.%s: must be an object" % (path, key))
    out: Dict[str, str] = {}
    for name, item in value.items():
        if not isinstance(name, str):
            raise _invalid("%s.%s: keys must be strings" % (path, key))
        if not isinstance(item, str):
            raise _invalid("%s.%s.%s: must be a string" % (path, key, name))
        out[name] = item
    return MappingProxyType(out)


def parse_connection_config(input: Any) -> ConnectionConfig:
    """Parse a shared snake_case connection config object or its JSON string."""
    raw = _decode_json(input, "connection config")
    if not isinstance(raw, Mapping):
        raise _invalid("config: must be an object")
    raw_provider = raw.get("provider", _MISSING)
    if isinstance(raw_provider, str):
        provider: Union[str, Provider] = raw_provider
    elif isinstance(raw_provider, Mapping):
        provider = _decode_provider(raw_provider, "config.provider")
    else:
        raise _invalid(
            "config.provider: must be a provider id string or a provider config object"
        )
    api_key = _required_str(raw, "api_key", "config")
    endpoint = _optional_str(raw, "endpoint", "config")
    model = _optional_str(raw, "model", "config")
    params = _string_map(raw, "params", "config")
    extra_headers = _string_map(raw, "extra_headers", "config")
    return ConnectionConfig(
        provider=provider,
        api_key=api_key,
        endpoint=endpoint,
        model=model,
        params=params,
        extra_headers=extra_headers,
    )


def _coerce_connection_config(input: Any) -> ConnectionConfig:
    if isinstance(input, ConnectionConfig):
        return input
    return parse_connection_config(input)


def _options_from_config(config: ConnectionConfig) -> ResolveOptions:
    return ResolveOptions(
        provider=config.provider,
        api_key=config.api_key,
        endpoint=config.endpoint,
        model=config.model,
        params=config.params,
        extra_headers=config.extra_headers,
    )


def resolve_connection_from_config(input: Any) -> Any:
    """Resolve a connection from a :class:`ConnectionConfig`, dict, or JSON string."""
    config = _coerce_connection_config(input)
    return resolve_connection(_options_from_config(config))


def list_models_from_config(
    input: Any, fetch_impl: Optional[FetchLike] = None
) -> List[ModelInfo]:
    """Resolve a shared connection config and fetch the provider's model list."""
    config = _coerce_connection_config(input)
    return list_models(_options_from_config(config), fetch_impl)


def _decode_catalog_provider(value: Any, path: str) -> Union[str, Provider]:
    if isinstance(value, str):
        return value
    if isinstance(value, Provider):
        return value
    if isinstance(value, Mapping):
        try:
            return provider_from_json(dict(value))
        except (ValueError, TypeError, KeyError) as exc:
            raise _invalid("%s: %s" % (path, exc)) from exc
    raise _invalid(
        "%s: must be a provider id string or a provider config object" % path
    )


def _connection_catalog_entry_to_json(entry: ConnectionCatalogEntry) -> Dict[str, Any]:
    out: Dict[str, Any] = {"id": entry.id}
    if entry.label is not None:
        out["label"] = entry.label
    if isinstance(entry.provider, str):
        out["provider"] = entry.provider
    elif isinstance(entry.provider, Provider):
        out["provider"] = _canonical_provider_json(entry.provider)
    else:
        raise _invalid(
            "connections.provider: must be a provider id string or a provider config object"
        )
    out["api_key"] = entry.api_key
    if entry.endpoint is not None:
        out["endpoint"] = entry.endpoint
    params = entry.params or {}
    if len(params) > 0:
        out["params"] = dict(params)
    extra_headers = entry.extra_headers or {}
    if len(extra_headers) > 0:
        out["extra_headers"] = dict(extra_headers)
    return out


def _decode_connection_catalog_entry(value: Any, path: str) -> ConnectionCatalogEntry:
    if isinstance(value, ConnectionCatalogEntry):
        value = _connection_catalog_entry_to_json(value)
    if not isinstance(value, Mapping):
        raise _invalid("%s: must be an object" % path)
    connection_id = value.get("id", _MISSING)
    if not isinstance(connection_id, str):
        raise _invalid("%s.id: must be a string" % path)
    if _CONNECTION_ID_PATTERN.fullmatch(connection_id) is None:
        raise _invalid(
            "%s.id: must match ^[A-Za-z0-9][A-Za-z0-9_-]*$" % path
        )
    label = value.get("label")
    if label is not None and not isinstance(label, str):
        raise _invalid("%s.label: must be a string" % path)
    provider = _decode_catalog_provider(
        value.get("provider", _MISSING), "%s.provider" % path
    )
    if "api_key" in value:
        api_key = value["api_key"]
        if not isinstance(api_key, str):
            raise _invalid("%s.api_key: must be a string" % path)
    else:
        api_key = ""
    endpoint = _optional_str(value, "endpoint", path)
    params = _string_map(value, "params", path)
    extra_headers = _string_map(value, "extra_headers", path)
    return ConnectionCatalogEntry(
        id=connection_id,
        label=label,
        provider=provider,
        api_key=api_key,
        endpoint=endpoint,
        model=None,
        params=params,
        extra_headers=extra_headers,
    )


def parse_connection_catalog(input: Any) -> Tuple[ConnectionCatalogEntry, ...]:
    """Parse a Connection Catalog document, bare array, or JSON string.

    Accepts ``{schema_version: 1, connections: [...]}`` or a bare array of
    connections. A connection entry has no ``model`` field (any supplied
    ``model`` is ignored); ``api_key`` may be omitted or empty. Unknown fields
    are ignored. Duplicate or malformed ids raise ``INVALID_PROVIDER``.
    """
    raw = _decode_json(input, "connection catalog")
    if isinstance(raw, (list, tuple)):
        items: Any = raw
    elif isinstance(raw, Mapping):
        if "schema_version" in raw:
            version = raw["schema_version"]
            if isinstance(version, bool) or version != 1:
                raise _invalid(
                    "connection_catalog.schema_version: unsupported version %r"
                    % (version,)
                )
        connections = raw.get("connections", _MISSING)
        if not isinstance(connections, (list, tuple)):
            raise _invalid("connection_catalog.connections: must be an array")
        items = connections
    else:
        raise _invalid("connection_catalog: must be an object or an array")
    seen = set()
    entries = []
    for index, item in enumerate(items):
        path = "connections[%d]" % index
        entry = _decode_connection_catalog_entry(item, path)
        if entry.id in seen:
            raise _invalid("%s.id: duplicate id %r" % (path, entry.id))
        seen.add(entry.id)
        entries.append(entry)
    return tuple(entries)


def connection_catalog_to_json(entries: Any) -> Dict[str, Any]:
    """Serialize a Connection Catalog to canonical ``schema_version 1`` JSON."""
    parsed = parse_connection_catalog(entries)
    return {
        "schema_version": 1,
        "connections": [_connection_catalog_entry_to_json(entry) for entry in parsed],
    }


def _find_connection_entry(
    entries: Tuple[ConnectionCatalogEntry, ...], connection_id: str
) -> ConnectionCatalogEntry:
    if not isinstance(connection_id, str):
        raise _invalid("id: must be a string")
    for entry in entries:
        if entry.id == connection_id:
            return entry
    raise ModelConfigError(
        "PROVIDER_NOT_FOUND",
        'Connection "%s" was not found in connection catalog' % connection_id,
    )


def _catalog_resolve_options(
    entry: ConnectionCatalogEntry, model: Optional[str] = None
) -> ResolveOptions:
    return ResolveOptions(
        provider=entry.provider,
        api_key=entry.api_key,
        endpoint=entry.endpoint,
        model=model,
        params=entry.params,
        extra_headers=entry.extra_headers,
    )


def resolve_connection_from_catalog(
    entries: Any, connection_id: str, model: Optional[str] = None
) -> Any:
    """Resolve one catalog entry by id, with the application-chosen model."""
    catalog = parse_connection_catalog(entries)
    entry = _find_connection_entry(catalog, connection_id)
    return resolve_connection(_catalog_resolve_options(entry, model))


def list_models_from_catalog(
    entries: Any,
    connection_id: str,
    fetch_impl: Optional[FetchLike] = None,
) -> List[ModelInfo]:
    """Fetch the model list for one catalog entry (empty key -> MISSING_API_KEY)."""
    catalog = parse_connection_catalog(entries)
    entry = _find_connection_entry(catalog, connection_id)
    return list_models(_catalog_resolve_options(entry), fetch_impl)


def _canonical_provider_json(provider: Provider) -> Dict[str, Any]:
    return {
        "id": provider.id,
        "display_name": provider.display_name.to_json(),
        "description": (
            None if provider.description is None else provider.description.to_json()
        ),
        "homepage": provider.homepage,
        "docs_url": provider.docs_url,
        "api_key_url": provider.api_key_url,
        "compatibility": provider.compatibility,
        "compatibility_notes": (
            None
            if provider.compatibility_notes is None
            else provider.compatibility_notes.to_json()
        ),
        "category": provider.category,
        "url_params": [
            {
                "id": param.id,
                "label": param.label.to_json(),
                "placeholder": (
                    None if param.placeholder is None else param.placeholder.to_json()
                ),
                "pattern": param.pattern,
            }
            for param in provider.url_params
        ],
        "endpoints": [
            {
                "id": endpoint.id,
                "label": endpoint.label.to_json(),
                "description": (
                    None
                    if endpoint.description is None
                    else endpoint.description.to_json()
                ),
                "family": endpoint.family,
                "transport": endpoint.transport,
                "base_url": endpoint.base_url,
                "path": endpoint.path,
                "region": endpoint.region,
                "billing": endpoint.billing,
                "protocol": endpoint.protocol,
                "api_style": endpoint.api_style,
                "auth": (
                    None
                    if endpoint.auth is None
                    else {
                        "type": endpoint.auth.type,
                        "header_name": endpoint.auth.header_name,
                        "header_format": endpoint.auth.header_format,
                    }
                ),
                "example_models": list(endpoint.example_models),
                "headers": dict(endpoint.headers),
                "systemone_wire": endpoint.systemone_wire,
                "source_url": endpoint.source_url,
                "verified_at": endpoint.verified_at,
            }
            for endpoint in provider.endpoints
        ],
        "default_endpoint": provider.default_endpoint,
        "auth": {
            "type": provider.auth.type,
            "header_name": provider.auth.header_name,
            "header_format": provider.auth.header_format,
        },
        "required_headers": dict(provider.required_headers),
        "forward_headers": list(provider.forward_headers),
        "model_discovery": {
            "enabled": provider.model_discovery.enabled,
            "path": provider.model_discovery.path,
            "url": provider.model_discovery.url,
            "cache_ttl_hours": provider.model_discovery.cache_ttl_hours,
            "example_models": list(provider.model_discovery.example_models),
            "envelope": provider.model_discovery.envelope,
        },
        "balance_discovery": (
            None
            if provider.balance_discovery is None
            else {
                "enabled": provider.balance_discovery.enabled,
                "url": provider.balance_discovery.url,
                "method": provider.balance_discovery.method,
                "parser": provider.balance_discovery.parser,
                "cache_ttl_minutes": provider.balance_discovery.cache_ttl_minutes,
                "json": (
                    None
                    if provider.balance_discovery.json is None
                    else {
                        "remaining": provider.balance_discovery.json.remaining,
                        "used": provider.balance_discovery.json.used,
                        "available": provider.balance_discovery.json.available,
                        "divisor": provider.balance_discovery.json.divisor,
                        "unit": provider.balance_discovery.json.unit,
                        "low_below": provider.balance_discovery.json.low_below,
                    }
                ),
            }
        ),
        "expose_reasoning": provider.expose_reasoning,
        "default_reasoning_effort": provider.default_reasoning_effort,
        "inject_missing_thinking_placeholder": (
            provider.inject_missing_thinking_placeholder
        ),
        "server_tools": list(provider.server_tools),
    }


def _normalize_provider(input: Any) -> Provider:
    if isinstance(input, Provider):
        return input
    return parse_provider_config(input)


def provider_to_json(input: Any) -> Dict[str, Any]:
    """Serialize a provider preset to the canonical snake_case JSON shape.

    Accepts a :class:`Provider`, a shared-format mapping, or a JSON string.
    """
    return _canonical_provider_json(_normalize_provider(input))


def provider_catalog_to_json(
    providers: Iterable[Any], *, source: Optional[str] = None
) -> Dict[str, Any]:
    """Serialize a catalog document (``schema_version`` 1 + ``providers``)."""
    if source is not None and not isinstance(source, str):
        raise _invalid("catalog.source: must be a string")
    if isinstance(providers, (str, bytes, Mapping)) or not isinstance(
        providers, Iterable
    ):
        raise _invalid("catalog.providers: must be an array")
    out: Dict[str, Any] = {"schema_version": 1}
    if source is not None:
        out["source"] = source
    out["providers"] = [provider_to_json(item) for item in providers]
    return out


def _connection_config_object(config: ConnectionConfig) -> Dict[str, Any]:
    if isinstance(config.provider, str):
        provider: Any = config.provider
    elif isinstance(config.provider, Provider):
        provider = _canonical_provider_json(config.provider)
    else:
        raise _invalid(
            "config.provider: must be a provider id string or a provider config object"
        )
    out: Dict[str, Any] = {"provider": provider, "api_key": config.api_key}
    if config.endpoint is not None:
        out["endpoint"] = config.endpoint
    if config.model is not None:
        out["model"] = config.model
    params = config.params or {}
    if len(params) > 0:
        out["params"] = dict(params)
    extra_headers = config.extra_headers or {}
    if len(extra_headers) > 0:
        out["extra_headers"] = dict(extra_headers)
    return out


def _normalize_connection_config(input: Any) -> ConnectionConfig:
    if isinstance(input, ConnectionConfig):
        return parse_connection_config(_connection_config_object(input))
    return parse_connection_config(input)


def connection_config_to_json(input: Any) -> Dict[str, Any]:
    """Serialize a connection config to the canonical snake_case JSON shape.

    Accepts a :class:`ConnectionConfig`, a shared-format mapping, or a JSON
    string. ``endpoint`` / ``model`` are included only when set; ``params`` /
    ``extra_headers`` are included only when non-empty.
    """
    return _connection_config_object(_normalize_connection_config(input))


def create_connection_config(
    provider: Union[str, Provider, Mapping[str, Any]],
    api_key: str,
    *,
    endpoint: Optional[str] = None,
    model: Optional[str] = None,
    params: Optional[Mapping[str, str]] = None,
    extra_headers: Optional[Mapping[str, str]] = None,
) -> ConnectionConfig:
    """Create a validated :class:`ConnectionConfig` from Python keyword options."""
    if isinstance(provider, str):
        raw_provider: Any = provider
    elif isinstance(provider, Provider):
        raw_provider = _canonical_provider_json(provider)
    elif isinstance(provider, Mapping):
        raw_provider = provider_to_json(provider)
    else:
        raise _invalid(
            "config.provider: must be a provider id string or a provider config object"
        )
    raw: Dict[str, Any] = {"provider": raw_provider, "api_key": api_key}
    if endpoint is not None:
        raw["endpoint"] = endpoint
    if model is not None:
        raw["model"] = model
    if params is not None:
        raw["params"] = params
    if extra_headers is not None:
        raw["extra_headers"] = extra_headers
    return parse_connection_config(raw)


def _apply_map_patch(
    current: Mapping[str, str], value: Any, path: str
) -> Dict[str, str]:
    if value is None:
        return {}
    if not isinstance(value, Mapping):
        raise _invalid("%s: must be an object or null" % path)
    out: Dict[str, str] = dict(current)
    for key, item in value.items():
        if not isinstance(key, str):
            raise _invalid("%s: keys must be strings" % path)
        if item is None:
            out.pop(key, None)
        elif isinstance(item, str):
            out[key] = item
        else:
            raise _invalid("%s.%s: must be a string or null" % (path, key))
    return out


def update_connection_config(config: Any, patch: Mapping[str, Any]) -> ConnectionConfig:
    """Return a new connection config with a snake_case partial patch applied.

    Omitted keys stay unchanged. ``endpoint`` / ``model`` set to ``None`` are
    cleared; ``params`` / ``extra_headers`` set to ``None`` clear the map, while
    a mapping merges into the existing map and removes keys whose value is
    ``None``.
    """
    current = _normalize_connection_config(config)
    if not isinstance(patch, Mapping):
        raise _invalid("patch: must be an object")
    for key in patch:
        if not isinstance(key, str):
            raise _invalid("patch: keys must be strings")

    provider: Union[str, Provider] = current.provider
    api_key = current.api_key
    endpoint = current.endpoint
    model = current.model
    params: Mapping[str, str] = dict(current.params)
    extra_headers: Mapping[str, str] = dict(current.extra_headers)

    if "provider" in patch:
        value = patch["provider"]
        if isinstance(value, str) or isinstance(value, Provider):
            provider = value
        elif isinstance(value, Mapping):
            provider = parse_provider_config(value)
        else:
            raise _invalid(
                "patch.provider: must be a provider id string or a provider config object"
            )
    if "api_key" in patch:
        value = patch["api_key"]
        if not isinstance(value, str):
            raise _invalid("patch.api_key: must be a string")
        api_key = value
    if "endpoint" in patch:
        value = patch["endpoint"]
        if value is None:
            endpoint = None
        elif isinstance(value, str):
            endpoint = value
        else:
            raise _invalid("patch.endpoint: must be a string or null")
    if "model" in patch:
        value = patch["model"]
        if value is None:
            model = None
        elif isinstance(value, str):
            model = value
        else:
            raise _invalid("patch.model: must be a string or null")
    if "params" in patch:
        params = _apply_map_patch(params, patch["params"], "patch.params")
    if "extra_headers" in patch:
        extra_headers = _apply_map_patch(
            extra_headers, patch["extra_headers"], "patch.extra_headers"
        )

    raw_provider: Any
    if isinstance(provider, Provider):
        raw_provider = _canonical_provider_json(provider)
    else:
        raw_provider = provider
    raw: Dict[str, Any] = {"provider": raw_provider, "api_key": api_key}
    if endpoint is not None:
        raw["endpoint"] = endpoint
    if model is not None:
        raw["model"] = model
    raw["params"] = params
    raw["extra_headers"] = extra_headers
    return parse_connection_config(raw)


def _merge_config_patch(target: Any, patch: Mapping[str, Any]) -> Any:
    result: Dict[str, Any] = copy.deepcopy(target) if isinstance(target, dict) else {}
    for key, value in patch.items():
        if not isinstance(key, str):
            raise _invalid("patch: keys must be strings")
        if value is None:
            result.pop(key, None)
        elif isinstance(value, Mapping):
            result[key] = _merge_config_patch(result.get(key), value)
        else:
            result[key] = copy.deepcopy(value)
    return result


def update_provider_config(input: Any, patch: Mapping[str, Any]) -> Provider:
    """Apply a JSON Merge Patch (RFC 7396 style) to a provider preset.

    ``None`` deletes a field; objects merge recursively; arrays and scalars
    replace the existing value. Returns the validated, decoded provider.
    """
    base = provider_to_json(input)
    if not isinstance(patch, Mapping):
        raise _invalid("patch: must be an object")
    return parse_provider_config(_merge_config_patch(base, patch))


__all__ = [
    "ConnectionConfig",
    "ConnectionCatalogEntry",
    "parse_provider_config",
    "parse_provider_catalog",
    "parse_connection_config",
    "parse_connection_catalog",
    "provider_to_json",
    "provider_catalog_to_json",
    "connection_config_to_json",
    "connection_catalog_to_json",
    "create_connection_config",
    "update_connection_config",
    "update_provider_config",
    "resolve_connection_from_config",
    "list_models_from_config",
    "resolve_connection_from_catalog",
    "list_models_from_catalog",
]

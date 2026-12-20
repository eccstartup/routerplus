"""Shared configuration format (schema_version 1).

Provider presets use the same snake_case JSON shape as ``catalog/providers.json``.
Connection configs are snake_case JSON objects with ``provider``, ``api_key`` and
optional ``endpoint``, ``model``, ``params``, ``extra_headers``. The TypeScript,
Python and Rust packages accept identical documents.
"""

from __future__ import annotations

import json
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


__all__ = [
    "ConnectionConfig",
    "parse_provider_config",
    "parse_provider_catalog",
    "parse_connection_config",
    "resolve_connection_from_config",
    "list_models_from_config",
]

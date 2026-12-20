"""Shared configuration format (schema_version 1).

Provider presets use the same snake_case JSON shape as ``catalog/providers.json``.
Connection configs are snake_case JSON objects with ``provider``, ``api_key`` and
optional ``endpoint``, ``model``, ``params``, ``extra_headers``. The TypeScript,
Python and Rust packages accept identical documents.
"""

from __future__ import annotations

import copy
import json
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
                "base_url": endpoint.base_url,
                "messages_path": endpoint.messages_path,
                "region": endpoint.region,
                "billing": endpoint.billing,
                "protocol": endpoint.protocol,
                "example_models": list(endpoint.example_models),
                "headers": dict(endpoint.headers),
                "systemone_wire": endpoint.systemone_wire,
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
    "parse_provider_config",
    "parse_provider_catalog",
    "parse_connection_config",
    "provider_to_json",
    "provider_catalog_to_json",
    "connection_config_to_json",
    "create_connection_config",
    "update_connection_config",
    "update_provider_config",
    "resolve_connection_from_config",
    "list_models_from_config",
]

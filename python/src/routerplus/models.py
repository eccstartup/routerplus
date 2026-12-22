"""Data model for the routerplus provider catalog.

Field names are snake_case counterparts of the JSON catalog and of the
TypeScript API. All dataclasses are frozen; header maps are read-only proxies.
"""

from __future__ import annotations

import math
from dataclasses import dataclass
from types import MappingProxyType
from typing import Any, Dict, Mapping, Optional, Tuple, Union

Language = str  # "zh" | "zh-Hant" | "en" | "ja"

_LANG_ATTRS = {"zh": "zh", "zh-Hant": "zh_hant", "en": "en", "ja": "ja"}


@dataclass(frozen=True)
class LocalizedText:
    zh: str
    zh_hant: str
    en: str
    ja: str

    def get(self, language: Language = "en") -> str:
        try:
            attr = _LANG_ATTRS[language]
        except KeyError as exc:
            raise ValueError("unknown language: %r" % (language,)) from exc
        return getattr(self, attr)

    def to_json(self) -> Dict[str, str]:
        return {"zh": self.zh, "zh-Hant": self.zh_hant, "en": self.en, "ja": self.ja}

    @classmethod
    def from_json(cls, data: Any) -> "LocalizedText":
        if isinstance(data, str):
            return cls(zh=data, zh_hant=data, en=data, ja=data)
        if not isinstance(data, dict):
            raise ValueError("localized text must be a string or an object")
        zh: Optional[str] = None
        zh_hant: Optional[str] = None
        en: Optional[str] = None
        ja: Optional[str] = None
        for key, value in data.items():
            if not isinstance(value, str):
                raise ValueError("localized text field %r must be a string" % (key,))
            if key == "zh":
                zh = value
            elif key in ("zh-Hant", "zh_hant"):
                zh_hant = value
            elif key == "en":
                en = value
            elif key == "ja":
                ja = value
        english = "" if en is None else en
        return cls(
            zh=english if zh is None else zh,
            zh_hant=english if zh_hant is None else zh_hant,
            en=english,
            ja="" if ja is None else ja,
        )


@dataclass(frozen=True)
class UrlParam:
    id: str
    label: LocalizedText
    placeholder: Optional[LocalizedText]
    pattern: str


@dataclass(frozen=True)
class ProviderEndpoint:
    id: str
    label: LocalizedText
    description: Optional[LocalizedText]
    family: str  # "chat" | "realtime" | ... | "other"
    transport: str  # "http" | "websocket"
    base_url: str
    path: str
    messages_path: str
    region: Optional[str]
    billing: Optional[str]
    protocol: str  # "messages" | "systemone" | "other"
    api_style: Optional[str]
    auth: Optional["Auth"]
    example_models: Tuple[str, ...]
    headers: Mapping[str, str]
    systemone_wire: str  # "standard" | "cloudflare_run"
    source_url: Optional[str]
    verified_at: Optional[str]


@dataclass(frozen=True)
class Auth:
    type: str
    header_name: str
    header_format: str  # "raw" | "bearer" | "token" | "key"


@dataclass(frozen=True)
class ModelDiscovery:
    enabled: bool
    path: str
    url: Optional[str]
    cache_ttl_hours: int
    example_models: Tuple[str, ...]
    envelope: Optional[str]  # "openai" | "gemini" | "cloudflare" | None


@dataclass(frozen=True)
class JsonBalanceSpec:
    remaining: str
    used: Optional[str]
    available: Optional[str]
    divisor: Optional[float]
    unit: str
    low_below: Optional[float]


@dataclass(frozen=True)
class BalanceDiscovery:
    enabled: bool
    url: str
    method: str  # "GET" | "POST"
    parser: str  # "deepseek" | "openrouter" | "json"
    cache_ttl_minutes: int
    json: Optional[JsonBalanceSpec]


@dataclass(frozen=True)
class Provider:
    id: str
    display_name: LocalizedText
    description: Optional[LocalizedText]
    homepage: Optional[str]
    docs_url: Optional[str]
    api_key_url: Optional[str]
    compatibility: str  # "verified" | "partial" | "untested"
    compatibility_notes: Optional[LocalizedText]
    category: str  # "first_party" | "second_party" | "aggregator"
    url_params: Tuple[UrlParam, ...]
    endpoints: Tuple[ProviderEndpoint, ...]
    default_endpoint: Optional[str]
    auth: Auth
    required_headers: Mapping[str, str]
    forward_headers: Tuple[str, ...]
    model_discovery: ModelDiscovery
    balance_discovery: Optional[BalanceDiscovery]
    expose_reasoning: bool
    default_reasoning_effort: Optional[str]
    inject_missing_thinking_placeholder: bool
    server_tools: Tuple[str, ...]


@dataclass(frozen=True)
class ResolveOptions:
    """Options accepted by :func:`resolve_connection` / :func:`list_models`."""

    provider: Union[str, Provider]
    api_key: str
    endpoint: Optional[str] = None
    model: Optional[str] = None
    params: Optional[Mapping[str, str]] = None
    extra_headers: Optional[Mapping[str, str]] = None


@dataclass(frozen=True)
class ModelDiscoveryTarget:
    url: str
    headers: Mapping[str, str]
    envelope: str
    cache_ttl_hours: int
    example_models: Tuple[str, ...]


@dataclass(frozen=True)
class Connection:
    provider_id: str
    provider_name: LocalizedText
    provider: Provider
    endpoint_id: str
    endpoint: ProviderEndpoint
    family: str
    transport: str
    auth_type: str
    api_style: str
    protocol: str
    systemone_wire: str
    api_key: str
    model: Optional[str]
    params: Mapping[str, str]
    base_url: str
    path: str
    messages_path: str
    url: str
    headers: Mapping[str, str]
    model_discovery: Optional[ModelDiscoveryTarget]
    example_models: Tuple[str, ...]
    expose_reasoning: bool
    default_reasoning_effort: Optional[str]
    inject_missing_thinking_placeholder: bool
    server_tools: Tuple[str, ...]
    forward_headers: Tuple[str, ...]


@dataclass(frozen=True)
class ModelInfo:
    id: str
    display_name: Optional[str] = None


@dataclass(frozen=True)
class ModelMatch:
    provider_id: str
    provider_name: str
    model: str


_MISSING = object()
_UINT32_MAX = 4294967295
_AUTH_TYPES = (
    "api_key",
    "chatgpt_oauth",
    "kiro_oauth",
    "gemini_api_key",
    "openai_responses_api_key",
    "openai_chat_completions_api_key",
    "gemini_interactions_api_key",
    "bearer",
    "header",
    "query",
)
_AUTH_HEADER_FORMATS = ("raw", "bearer", "token", "key")
_ENDPOINT_PROTOCOLS = ("messages", "systemone", "other")
_ENDPOINT_FAMILIES = (
    "chat",
    "realtime",
    "speech_to_text",
    "speech_translation",
    "text_to_speech",
    "embeddings",
    "rerank",
    "image_generation",
    "image_edit",
    "video_generation",
    "music_generation",
    "moderation",
    "ocr",
    "3d_generation",
    "other",
)
_ENDPOINT_TRANSPORTS = ("http", "websocket")
_SYSTEMONE_WIRES = ("standard", "cloudflare_run")
_MODELS_ENVELOPES = ("openai", "gemini", "cloudflare")
_COMPATIBILITIES = ("verified", "partial", "untested")
_PROVIDER_CATEGORIES = ("first_party", "second_party", "aggregator")
_BALANCE_PARSERS = ("deepseek", "openrouter", "json")
_BALANCE_METHODS = ("GET", "POST")
_REASONING_EFFORTS = ("minimal", "low", "medium", "high", "xhigh", "max")
_SERVER_TOOLS = ("web_search",)
_EMPTY_TEXT = LocalizedText("", "", "", "")
_EMPTY_HEADERS: Mapping[str, str] = MappingProxyType({})


def _invalid(path: str, message: str) -> None:
    raise ValueError("%s: %s" % (path, message))


def _mapping(value: Any, path: str) -> Dict[str, Any]:
    if not isinstance(value, dict):
        _invalid(path, "must be an object")
    return value


def _required_str(obj: Dict[str, Any], key: str, path: str) -> str:
    value = obj.get(key, _MISSING)
    if not isinstance(value, str):
        _invalid("%s.%s" % (path, key), "must be a string")
    return value


def _optional_str(obj: Dict[str, Any], key: str, path: str) -> Optional[str]:
    if key not in obj or obj[key] is None:
        return None
    value = obj[key]
    if not isinstance(value, str):
        _invalid("%s.%s" % (path, key), "must be a string or null")
    return value


def _optional_bool(obj: Dict[str, Any], key: str, path: str, fallback: bool) -> bool:
    if key not in obj:
        return fallback
    value = obj[key]
    if not isinstance(value, bool):
        _invalid("%s.%s" % (path, key), "must be a boolean")
    return value


def _required_number(obj: Dict[str, Any], key: str, path: str) -> float:
    value = obj.get(key, _MISSING)
    if (
        isinstance(value, bool)
        or not isinstance(value, (int, float))
        or not math.isfinite(value)
    ):
        _invalid("%s.%s" % (path, key), "must be a number")
    return float(value)


def _optional_number(obj: Dict[str, Any], key: str, path: str) -> Optional[float]:
    if key not in obj or obj[key] is None:
        return None
    return _required_number(obj, key, path)


def _optional_uint32(obj: Dict[str, Any], key: str, path: str, fallback: int) -> int:
    if key not in obj:
        return fallback
    value = obj[key]
    if (
        isinstance(value, bool)
        or not isinstance(value, int)
        or value < 0
        or value > _UINT32_MAX
    ):
        _invalid("%s.%s" % (path, key), "must be a non-negative integer")
    return value


def _required_enum(value: Any, allowed: Tuple[str, ...], path: str) -> str:
    if not isinstance(value, str) or value not in allowed:
        _invalid(path, "must be one of %s" % ", ".join(allowed))
    return value


def _optional_enum(
    obj: Dict[str, Any], key: str, path: str, allowed: Tuple[str, ...], fallback: str
) -> str:
    if key not in obj:
        return fallback
    return _required_enum(obj[key], allowed, "%s.%s" % (path, key))


def _localized(value: Any, path: str) -> LocalizedText:
    try:
        return LocalizedText.from_json(value)
    except ValueError as exc:
        raise ValueError("%s: %s" % (path, exc)) from exc


def _required_localized(obj: Dict[str, Any], key: str, path: str) -> LocalizedText:
    if key not in obj:
        _invalid("%s.%s" % (path, key), "is required")
    if obj[key] is None:
        _invalid("%s.%s" % (path, key), "must be a string or an object")
    return _localized(obj[key], "%s.%s" % (path, key))


def _optional_localized(obj: Dict[str, Any], key: str, path: str) -> Optional[LocalizedText]:
    if key not in obj or obj[key] is None:
        return None
    return _localized(obj[key], "%s.%s" % (path, key))


def _string_list(obj: Dict[str, Any], key: str, path: str) -> Tuple[str, ...]:
    if key not in obj:
        return ()
    value = obj[key]
    if not isinstance(value, (list, tuple)):
        _invalid("%s.%s" % (path, key), "must be an array of strings")
    for index, item in enumerate(value):
        if not isinstance(item, str):
            _invalid("%s.%s[%d]" % (path, key, index), "must be a string")
    return tuple(value)


def _string_map(obj: Dict[str, Any], key: str, path: str) -> Mapping[str, str]:
    if key not in obj:
        return _EMPTY_HEADERS
    value = obj[key]
    if not isinstance(value, dict):
        _invalid("%s.%s" % (path, key), "must be an object")
    out: Dict[str, str] = {}
    for name, item in value.items():
        if not isinstance(name, str):
            _invalid("%s.%s" % (path, key), "keys must be strings")
        if not isinstance(item, str):
            _invalid("%s.%s.%s" % (path, key, name), "must be a string")
        out[name] = item
    return MappingProxyType(out)


def _label(obj: Dict[str, Any], path: str) -> LocalizedText:
    if "label" not in obj:
        return _EMPTY_TEXT
    if obj["label"] is None:
        _invalid("%s.label" % path, "must be a string or an object")
    return _localized(obj["label"], "%s.label" % path)


def _load_url_param(data: Any, path: str) -> UrlParam:
    obj = _mapping(data, path)
    return UrlParam(
        id=_required_str(obj, "id", path),
        label=_label(obj, path),
        placeholder=_optional_localized(obj, "placeholder", path),
        pattern=_required_str(obj, "pattern", path),
    )


def _load_endpoint(data: Any, path: str) -> ProviderEndpoint:
    obj = _mapping(data, path)
    if "path" in obj:
        endpoint_path = _required_str(obj, "path", path)
        if "messages_path" in obj and obj["messages_path"] != endpoint_path:
            _invalid("%s.path" % path, "path and messages_path must match when both are present")
    else:
        endpoint_path = _required_str(obj, "messages_path", path)
    auth = None
    if "auth" in obj and obj["auth"] is not None:
        auth = _load_auth(obj["auth"], "%s.auth" % path)
    return ProviderEndpoint(
        id=_required_str(obj, "id", path),
        label=_label(obj, path),
        description=_optional_localized(obj, "description", path),
        family=_optional_enum(obj, "family", path, _ENDPOINT_FAMILIES, "chat"),
        transport=_optional_enum(obj, "transport", path, _ENDPOINT_TRANSPORTS, "http"),
        base_url=_required_str(obj, "base_url", path),
        path=endpoint_path,
        messages_path=endpoint_path,
        region=_optional_str(obj, "region", path),
        billing=_optional_str(obj, "billing", path),
        protocol=_optional_enum(obj, "protocol", path, _ENDPOINT_PROTOCOLS, "messages"),
        api_style=_optional_str(obj, "api_style", path),
        auth=auth,
        example_models=_string_list(obj, "example_models", path),
        headers=_string_map(obj, "headers", path),
        systemone_wire=_optional_enum(obj, "systemone_wire", path, _SYSTEMONE_WIRES, "standard"),
        source_url=_optional_str(obj, "source_url", path),
        verified_at=_optional_str(obj, "verified_at", path),
    )


def _load_json_balance(data: Any, path: str) -> JsonBalanceSpec:
    obj = _mapping(data, path)
    return JsonBalanceSpec(
        remaining=_required_str(obj, "remaining", path),
        used=_optional_str(obj, "used", path),
        available=_optional_str(obj, "available", path),
        divisor=_optional_number(obj, "divisor", path),
        unit=_required_str(obj, "unit", path),
        low_below=_optional_number(obj, "low_below", path),
    )


def _load_balance(obj: Dict[str, Any], path: str) -> Optional[BalanceDiscovery]:
    if "balance_discovery" not in obj or obj["balance_discovery"] is None:
        return None
    balance_path = "%s.balance_discovery" % path
    data = _mapping(obj["balance_discovery"], balance_path)
    raw_json = data.get("json")
    spec = (
        None
        if raw_json is None
        else _load_json_balance(raw_json, "%s.json" % balance_path)
    )
    return BalanceDiscovery(
        enabled=_optional_bool(data, "enabled", balance_path, True),
        url=_required_str(data, "url", balance_path),
        method=_optional_enum(data, "method", balance_path, _BALANCE_METHODS, "GET"),
        parser=_optional_enum(data, "parser", balance_path, _BALANCE_PARSERS, "deepseek"),
        cache_ttl_minutes=_optional_uint32(data, "cache_ttl_minutes", balance_path, 10),
        json=spec,
    )


def _load_model_discovery(obj: Dict[str, Any], path: str) -> ModelDiscovery:
    if "model_discovery" not in obj:
        return ModelDiscovery(
            enabled=True,
            path="/v1/models",
            url=None,
            cache_ttl_hours=24,
            example_models=(),
            envelope=None,
        )
    md_path = "%s.model_discovery" % path
    md = _mapping(obj["model_discovery"], md_path)
    envelope = None
    if "envelope" in md and md["envelope"] is not None:
        envelope = _required_enum(md["envelope"], _MODELS_ENVELOPES, "%s.envelope" % md_path)
    return ModelDiscovery(
        enabled=_optional_bool(md, "enabled", md_path, True),
        path=(
            _required_str(md, "path", md_path)
            if "path" in md
            else "/v1/models"
        ),
        url=_optional_str(md, "url", md_path),
        cache_ttl_hours=_optional_uint32(md, "cache_ttl_hours", md_path, 24),
        example_models=_string_list(md, "example_models", md_path),
        envelope=envelope,
    )


def _load_auth(obj: Dict[str, Any], path: str) -> Auth:
    auth_path = path
    auth = _mapping(obj, auth_path)
    return Auth(
        type=_required_enum(auth.get("type", _MISSING), _AUTH_TYPES, "%s.type" % auth_path),
        header_name=_required_str(auth, "header_name", auth_path),
        header_format=_optional_enum(auth, "header_format", auth_path, _AUTH_HEADER_FORMATS, "raw"),
    )


def provider_from_json(data: Dict[str, Any]) -> Provider:
    """Build a frozen :class:`Provider` from one shared-format JSON provider preset."""
    obj = _mapping(data, "provider")
    path = "provider"
    default_effort = _optional_str(obj, "default_reasoning_effort", path)
    if default_effort is not None:
        _required_enum(
            default_effort, _REASONING_EFFORTS, "%s.default_reasoning_effort" % path
        )
    server_tools = _string_list(obj, "server_tools", path)
    for index, tool in enumerate(server_tools):
        _required_enum(tool, _SERVER_TOOLS, "%s.server_tools[%d]" % (path, index))
    if "auth" not in obj or obj["auth"] is None:
        _invalid("%s.auth" % path, "is required")

    raw_url_params = obj.get("url_params", _MISSING)
    if raw_url_params is _MISSING:
        url_params: Tuple[UrlParam, ...] = ()
    else:
        if not isinstance(raw_url_params, list):
            _invalid("%s.url_params" % path, "must be an array")
        url_params = tuple(
            _load_url_param(item, "%s.url_params[%d]" % (path, index))
            for index, item in enumerate(raw_url_params)
        )

    raw_endpoints = obj.get("endpoints", _MISSING)
    if raw_endpoints is _MISSING:
        endpoints: Tuple[ProviderEndpoint, ...] = ()
    else:
        if not isinstance(raw_endpoints, list):
            _invalid("%s.endpoints" % path, "must be an array")
        endpoints = tuple(
            _load_endpoint(item, "%s.endpoints[%d]" % (path, index))
            for index, item in enumerate(raw_endpoints)
        )

    return Provider(
        id=_required_str(obj, "id", path),
        display_name=_required_localized(obj, "display_name", path),
        description=_optional_localized(obj, "description", path),
        homepage=_optional_str(obj, "homepage", path),
        docs_url=_optional_str(obj, "docs_url", path),
        api_key_url=_optional_str(obj, "api_key_url", path),
        compatibility=_optional_enum(obj, "compatibility", path, _COMPATIBILITIES, "untested"),
        compatibility_notes=_optional_localized(obj, "compatibility_notes", path),
        category=_optional_enum(obj, "category", path, _PROVIDER_CATEGORIES, "first_party"),
        url_params=url_params,
        endpoints=endpoints,
        default_endpoint=_optional_str(obj, "default_endpoint", path),
        auth=_load_auth(obj["auth"], "%s.auth" % path),
        required_headers=_string_map(obj, "required_headers", path),
        forward_headers=_string_list(obj, "forward_headers", path),
        model_discovery=_load_model_discovery(obj, path),
        balance_discovery=_load_balance(obj, path),
        expose_reasoning=_optional_bool(obj, "expose_reasoning", path, False),
        default_reasoning_effort=default_effort,
        inject_missing_thinking_placeholder=_optional_bool(
            obj, "inject_missing_thinking_placeholder", path, False
        ),
        server_tools=server_tools,
    )


__all__ = [
    "Language",
    "LocalizedText",
    "UrlParam",
    "ProviderEndpoint",
    "Auth",
    "ModelDiscovery",
    "JsonBalanceSpec",
    "BalanceDiscovery",
    "Provider",
    "ResolveOptions",
    "ModelDiscoveryTarget",
    "Connection",
    "ModelInfo",
    "ModelMatch",
    "provider_from_json",
]

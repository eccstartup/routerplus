"""Connection resolution: provider + endpoint + credentials -> concrete URLs and headers."""

from __future__ import annotations

import re
from types import MappingProxyType
from typing import Dict, List, Mapping, Optional, Tuple
from urllib.parse import quote

from .catalog import require_provider
from .errors import ModelConfigError
from .models import (
    Auth,
    Connection,
    ModelDiscoveryTarget,
    Provider,
    ProviderEndpoint,
    ResolveOptions,
)
from .template import fill_api_key, fill_model, join_base_path, placeholders, resolve_template

AUTH_TYPES: Tuple[str, ...] = (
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

_OAUTH_AUTH_TYPES = ("chatgpt_oauth", "kiro_oauth")
_GEMINI_AUTH_TYPES = ("gemini_api_key", "gemini_interactions_api_key")


def auth_header_value(auth: Auth, api_key: str) -> str:
    """Format an API key according to the provider's ``auth.header_format``."""
    if auth.header_format == "bearer":
        return "Bearer %s" % api_key
    if auth.header_format == "token":
        return "Token %s" % api_key
    if auth.header_format == "key":
        return "Key %s" % api_key
    return api_key


def api_style_for(auth_type: str, protocol: str = "messages", explicit: Optional[str] = None) -> str:
    """Protocol family a caller must speak for this upstream."""
    if explicit:
        return explicit
    if protocol == "systemone":
        return "systemone"
    if auth_type == "api_key":
        return "anthropic_messages"
    if auth_type in ("openai_responses_api_key", "chatgpt_oauth"):
        return "openai_responses"
    if auth_type == "openai_chat_completions_api_key":
        return "openai_chat_completions"
    if auth_type == "gemini_api_key":
        return "gemini_generate_content"
    if auth_type == "gemini_interactions_api_key":
        return "gemini_interactions"
    if auth_type == "kiro_oauth":
        return "kiro_codewhisperer"
    if auth_type in ("bearer", "header", "query"):
        return "other"
    raise ValueError("unknown auth type: %r" % (auth_type,))


def with_query_auth(url: str, auth: Auth, api_key: str) -> str:
    """Append a ``query``-authenticated key to a URL. Other auth types are untouched."""
    if auth.type != "query":
        return url
    pair = "%s=%s" % (
        quote(auth.header_name, safe=""),
        quote(api_key, safe=""),
    )
    if "#" in url:
        base, hash_part = url.split("#", 1)
        hash_part = "#" + hash_part
    else:
        base, hash_part = url, ""
    return "%s%s%s%s" % (base, "&" if "?" in base else "?", pair, hash_part)


def default_models_path(auth_type: str) -> str:
    """Conventional model-list path for an auth type when ``modelDiscovery.path`` is empty."""
    return "/v1beta/models" if auth_type in _GEMINI_AUTH_TYPES else "/v1/models"


def resolve_models_envelope(auth_type: str, explicit: Optional[str]) -> str:
    """Response envelope for a provider: explicit config wins, else chosen by auth type."""
    if explicit:
        return explicit
    return "gemini" if auth_type in _GEMINI_AUTH_TYPES else "openai"


def params_used(provider: Provider, endpoint: ProviderEndpoint) -> List[str]:
    """Declared url_params referenced by this endpoint, in declaration order."""
    found: List[str] = []
    found.extend(placeholders(endpoint.base_url))
    found.extend(placeholders(endpoint.messages_path))
    for value in endpoint.headers.values():
        found.extend(placeholders(value))
    for value in provider.required_headers.values():
        found.extend(placeholders(value))
    if provider.model_discovery.url is not None:
        found.extend(placeholders(provider.model_discovery.url))
    return [p.id for p in provider.url_params if p.id in found]


def _set_header(target: Dict[str, str], name: str, value: str) -> None:
    lower = name.lower()
    for existing in [k for k in target if k.lower() == lower]:
        del target[existing]
    target[name] = value


def _build_model_discovery(
    provider: Provider,
    base_url: str,
    base_headers: Mapping[str, str],
    resolved_params: Mapping[str, str],
    example_models: Tuple[str, ...],
    auth: Auth,
    api_key: str,
) -> Optional[ModelDiscoveryTarget]:
    # OAuth providers (ChatGPT subscription, Kiro) discover models through their
    # own OAuth flows; the generic base_url + path rule does not apply to them.
    if auth.type in _OAUTH_AUTH_TYPES:
        return None
    md = provider.model_discovery
    if not md.enabled:
        return None

    if md.url is not None:
        url = resolve_template(md.url, resolved_params)
    else:
        trimmed_path = md.path.strip()
        path = default_models_path(auth.type) if trimmed_path == "" else trimmed_path
        url = join_base_path(base_url, path)
    url = with_query_auth(url, auth, api_key)

    return ModelDiscoveryTarget(
        url=url,
        headers=MappingProxyType(dict(base_headers)),
        envelope=resolve_models_envelope(auth.type, md.envelope),
        cache_ttl_hours=md.cache_ttl_hours,
        example_models=example_models,
    )


def _resolve_connection_impl(options: ResolveOptions, allow_unfilled_model: bool) -> Connection:
    provider: object = (
        require_provider(options.provider) if isinstance(options.provider, str) else options.provider
    )
    if not isinstance(provider, Provider) or len(provider.endpoints) == 0:
        raise ModelConfigError("INVALID_PROVIDER", "Provider must define at least one endpoint")

    endpoint: Optional[ProviderEndpoint] = None
    if options.endpoint is not None:
        for candidate in provider.endpoints:
            if candidate.id == options.endpoint:
                endpoint = candidate
                break
        if endpoint is None:
            known = ", ".join(e.id for e in provider.endpoints)
            raise ModelConfigError(
                "ENDPOINT_NOT_FOUND",
                'Unknown endpoint "%s" for provider "%s". Known endpoints: %s'
                % (options.endpoint, provider.id, known),
            )
    elif provider.default_endpoint is not None:
        for candidate in provider.endpoints:
            if candidate.id == provider.default_endpoint:
                endpoint = candidate
                break
        if endpoint is None:
            raise ModelConfigError(
                "ENDPOINT_NOT_FOUND",
                'Provider "%s" declares default endpoint "%s" which is not in its endpoints'
                % (provider.id, provider.default_endpoint),
            )
    else:
        endpoint = provider.endpoints[0]
    if endpoint is None:
        raise ModelConfigError("INVALID_PROVIDER", 'Provider "%s" has no usable endpoint' % provider.id)
    auth = endpoint.auth if endpoint.auth is not None else provider.auth

    api_key = options.api_key
    if not isinstance(api_key, str) or api_key.strip() == "":
        raise ModelConfigError("MISSING_API_KEY", "apiKey must be a non-empty string")

    # 1. Validate and collect the url_params this endpoint references.
    supplied_params = options.params or {}
    resolved_params: Dict[str, str] = {}
    for param_id in params_used(provider, endpoint):
        decl = next((p for p in provider.url_params if p.id == param_id), None)
        if decl is None:
            continue
        raw_value = supplied_params.get(param_id)
        value = "" if raw_value is None else str(raw_value).strip()
        label = decl.label.en or decl.label.zh or param_id
        if value == "":
            raise ModelConfigError(
                "MISSING_PARAM",
                'Missing required URL parameter "%s" (%s)' % (param_id, label),
            )
        try:
            pattern = re.compile(decl.pattern)
        except re.error as exc:
            raise ModelConfigError(
                "INVALID_PROVIDER",
                'Provider "%s" has an invalid pattern for URL parameter "%s": %s'
                % (provider.id, param_id, decl.pattern),
            ) from exc
        if pattern.search(value) is None:
            raise ModelConfigError(
                "INVALID_PARAM",
                'Invalid value for URL parameter "%s" (%s): does not match %s'
                % (param_id, label, decl.pattern),
            )
        resolved_params[param_id] = value

    # 2. Resolve the endpoint URLs (url_params first, then the {model} placeholder).
    base_url = fill_api_key(resolve_template(endpoint.base_url, resolved_params), api_key)
    messages_path = fill_api_key(resolve_template(endpoint.messages_path, resolved_params), api_key)
    if "{model}" in messages_path:
        if options.model is None or options.model == "":
            if not allow_unfilled_model:
                raise ModelConfigError(
                    "MISSING_MODEL",
                    'Endpoint "%s" of provider "%s" requires a model (its messages path contains {model})'
                    % (endpoint.id, provider.id),
                )
        else:
            messages_path = fill_model(messages_path, options.model)
    url = with_query_auth(join_base_path(base_url, messages_path), auth, api_key)

    # 3. Build outbound headers: provider headers < endpoint headers < extra headers < auth header.
    base_headers: Dict[str, str] = {}
    for name, template in provider.required_headers.items():
        _set_header(
            base_headers,
            name,
            fill_api_key(resolve_template(template, resolved_params), api_key),
        )
    for name, template in endpoint.headers.items():
        _set_header(
            base_headers,
            name,
            fill_api_key(resolve_template(template, resolved_params), api_key),
        )
    for name, value in (options.extra_headers or {}).items():
        _set_header(base_headers, name, fill_api_key(value, api_key))
    if auth.type != "query":
        _set_header(base_headers, auth.header_name, auth_header_value(auth, api_key))

    headers: Dict[str, str] = dict(base_headers)
    _set_header(headers, "content-type", "application/json")

    # 4. Effective example models and model discovery target.
    if len(endpoint.example_models) > 0:
        example_models = tuple(endpoint.example_models)
    else:
        example_models = tuple(provider.model_discovery.example_models)
    # The generic model-list endpoints are chat-model lists; non-chat families
    # rely on their curated ``example_models`` until family-specific discovery lands.
    model_discovery = (
        _build_model_discovery(
            provider, base_url, base_headers, resolved_params, example_models, auth, api_key
        )
        if endpoint.family == "chat"
        else None
    )

    return Connection(
        provider_id=provider.id,
        provider_name=provider.display_name,
        provider=provider,
        endpoint_id=endpoint.id,
        endpoint=endpoint,
        family=endpoint.family,
        transport=endpoint.transport,
        auth_type=auth.type,
        api_style=api_style_for(auth.type, endpoint.protocol, endpoint.api_style),
        protocol=endpoint.protocol,
        systemone_wire=endpoint.systemone_wire,
        api_key=api_key,
        model=options.model,
        params=MappingProxyType(dict(resolved_params)),
        base_url=base_url,
        path=messages_path,
        messages_path=messages_path,
        url=url,
        headers=MappingProxyType(headers),
        model_discovery=model_discovery,
        example_models=example_models,
        expose_reasoning=provider.expose_reasoning,
        default_reasoning_effort=provider.default_reasoning_effort,
        inject_missing_thinking_placeholder=provider.inject_missing_thinking_placeholder,
        server_tools=provider.server_tools,
        forward_headers=provider.forward_headers,
    )


def resolve_connection_for_discovery(options: ResolveOptions) -> Connection:
    """Resolve a connection for model discovery, where a ``{model}`` path placeholder does not matter."""
    return _resolve_connection_impl(options, True)


def resolve_connection(options: ResolveOptions) -> Connection:
    """Resolve a provider + endpoint + credentials into concrete connection details.

    Raises :class:`ModelConfigError` with a stable ``code`` when the
    provider/endpoint is unknown, a required url_param is missing or malformed,
    the API key is empty, or a ``{model}`` path placeholder was not filled.
    """
    return _resolve_connection_impl(options, False)


__all__ = [
    "AUTH_TYPES",
    "auth_header_value",
    "api_style_for",
    "default_models_path",
    "resolve_models_envelope",
    "params_used",
    "resolve_connection",
    "resolve_connection_for_discovery",
]

"""routerplus: LLM provider presets and connection resolution.

Quick start::

    from routerplus import resolve_connection, ResolveOptions

    conn = resolve_connection(ResolveOptions(provider="deepseek", api_key="sk-..."))
    print(conn.url, conn.headers["Authorization"], conn.example_models)
"""

from .catalog import (
    find_models,
    get_provider,
    localized_text,
    normalize_provider_id,
    provider_ids,
    providers,
    require_provider,
)
from .connection import (
    AUTH_TYPES,
    api_style_for,
    auth_header_value,
    default_models_path,
    params_used,
    resolve_connection,
    resolve_models_envelope,
)
from .discovery import (
    FetchResponse,
    list_models,
    list_models_from_connection,
    parse_models_response,
)
from .config import (
    ConnectionConfig,
    list_models_from_config,
    parse_connection_config,
    parse_provider_catalog,
    parse_provider_config,
    resolve_connection_from_config,
)
from .errors import ModelConfigError
from .models import (
    Auth,
    BalanceDiscovery,
    Connection,
    JsonBalanceSpec,
    LocalizedText,
    ModelDiscovery,
    ModelDiscoveryTarget,
    ModelInfo,
    ModelMatch,
    Provider,
    ProviderEndpoint,
    ResolveOptions,
    UrlParam,
)
from .template import (
    RESERVED_API_KEY,
    RESERVED_MODEL,
    fill_api_key,
    fill_model,
    join_base_path,
    placeholders,
    resolve_template,
)
from .validate import validate_json_path, validate_provider

__version__ = "0.1.0"

__all__ = [
    "__version__",
    "ModelConfigError",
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
    "FetchResponse",
    "providers",
    "provider_ids",
    "get_provider",
    "require_provider",
    "normalize_provider_id",
    "localized_text",
    "find_models",
    "RESERVED_MODEL",
    "RESERVED_API_KEY",
    "placeholders",
    "resolve_template",
    "fill_model",
    "fill_api_key",
    "join_base_path",
    "AUTH_TYPES",
    "auth_header_value",
    "api_style_for",
    "default_models_path",
    "resolve_models_envelope",
    "params_used",
    "resolve_connection",
    "validate_provider",
    "validate_json_path",
    "parse_models_response",
    "list_models_from_connection",
    "list_models",
    "ConnectionConfig",
    "parse_provider_config",
    "parse_provider_catalog",
    "parse_connection_config",
    "resolve_connection_from_config",
    "list_models_from_config",
]

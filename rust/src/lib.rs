//! # routerplus
//!
//! LLM provider presets and connection resolution for routerplus. Configure one
//! provider id plus an API key and get back the exact messages URL, outbound
//! headers, model-list endpoint, example models and protocol hints — no need to
//! look up each vendor's API details.
//!
//! ```
//! use routerplus::{connect, ResolveOptions};
//!
//! let conn = connect("deepseek", &ResolveOptions::new("sk-test")).unwrap();
//! assert_eq!(conn.url, "https://api.deepseek.com/anthropic/v1/messages");
//! assert_eq!(conn.headers["Authorization"], "Bearer sk-test");
//! ```
//!
//! The built-in catalog contains 48 providers and 331 endpoints, generated from
//! provider preset YAML files. The same catalog and configuration format ship as
//! a TypeScript and a Python package with identical semantics.
//!
//! ## Features
//!
//! - `http` (default): enables [`list_models`], [`fetch_models`], and the
//!   transport-backed model call helpers ([`call_model`], [`stream_model`],
//!   [`call_system_one`]) backed by `ureq`. Disable default features for a
//!   zero-network core crate that still builds requests and parses responses.

pub mod call;
pub mod call_builder;
pub mod call_protocols;
pub mod call_types;
pub mod catalog;
pub mod config;
pub mod config_file;
pub mod connection;
pub mod connection_template;
pub mod discovery;
pub mod endpoint;
pub mod error;
pub mod model;
pub mod remote;
pub mod template;
pub mod validate;

pub use call::{
    create_chat_stream_decoder, parse_chat_response, prepare_chat_request, stream_model_events_with,
    stream_model_events_from_config_with, stream_model_with, stream_model_with_config,
    call_model_from_config_json_with, call_model_from_config_with, call_model_with,
    call_system_one_from_config_text_with, call_system_one_from_config_with,
    call_system_one_text_with, call_system_one_with,
};
#[cfg(feature = "http")]
pub use call::{
    call_model, call_model_from_config, call_model_from_config_json, call_system_one,
    call_system_one_from_config, call_system_one_from_config_text, call_system_one_text,
    stream_model, stream_model_events, stream_model_from_config, stream_model_from_config_json,
    UreqTransport,
};
pub use call_builder::{SseFrame, SseParser};
pub use call_protocols::{
    create_protocol_decoder, interpret_system_one_response, interpret_system_one_response_text,
    parse_protocol_response, parse_protocol_response_text, prepare_protocol_request,
    prepare_system_one_request, prepare_system_one_request_text,
};
pub use call_types::{
    chat_request_to_value, chat_response_to_value, parse_chat_request, parse_chat_request_value,
    stream_event_to_value, validate_chat_request, ChatMessage, ChatRequest, ChatResponse,
    ChatStreamDecoder, ContentBlock, HttpRequest, HttpResponse, HttpTransport, MessageContent,
    PreparedChatRequest, ResponseContentBlock, StreamEvent, ToolChoice, ToolDefinition,
    ToolResultContent, Usage,
};
pub use catalog::{
    catalog_snapshot, find_models, get_provider, install_provider_catalog, localized_text,
    normalize_provider_id, provider_ids, providers, require_provider, reset_provider_catalog,
    CatalogSnapshot, CatalogSource, ModelMatch,
};
pub use remote::{
    refresh_provider_catalog_with, CatalogHttpResponse, RefreshCatalogOptions,
    DEFAULT_CATALOG_URL,
};
pub use config::{
    connection_catalog_to_value, connection_config_to_value, parse_connection_catalog,
    parse_connection_config, parse_connection_config_patch, parse_provider_catalog,
    parse_provider_config, provider_catalog_to_value, provider_to_value,
    resolve_connection_from_catalog, resolve_connection_from_config, update_connection_config,
    update_provider_config, ConnectionCatalogEntry, ConnectionConfig, ConnectionConfigPatch,
    ConnectionProvider,
};
pub use config_file::{
    create_connection_catalog_file, create_connection_catalog_file_with,
    create_connection_config_file, create_connection_config_file_with,
    create_provider_catalog_file, create_provider_catalog_file_with,
    create_provider_config_file, create_provider_config_file_with,
    ensure_connection_catalog_file, ensure_connection_catalog_file_with,
    read_connection_catalog_file, read_connection_config_file, read_provider_catalog_file,
    read_provider_config_file, remove_connection_from_catalog_file,
    remove_connection_from_catalog_file_with, remove_provider_from_catalog_file,
    remove_provider_from_catalog_file_with, set_connection_in_catalog_file,
    set_connection_in_catalog_file_with, set_provider_in_catalog_file,
    set_provider_in_catalog_file_with, sync_connection_catalog_file_with_template,
    sync_connection_catalog_file_with_template_with, update_connection_config_file,
    update_connection_config_file_with, update_connection_in_catalog_file,
    update_connection_in_catalog_file_with, update_provider_config_file,
    update_provider_config_file_with, update_provider_in_catalog_file,
    update_provider_in_catalog_file_with, write_connection_catalog_file,
    write_connection_catalog_file_with, write_connection_config_file,
    write_connection_config_file_with, write_provider_catalog_file,
    write_provider_catalog_file_with, write_provider_config_file,
    write_provider_config_file_with, ConnectionCatalogTemplateSyncOptions, CreateOptions,
    WriteOptions,
};
pub use connection_template::list_connection_catalog_template;
pub use connection::{
    api_style_for, auth_header_value, connect, default_models_path, params_used,
    resolve_connection, resolve_models_envelope, Connection, ModelDiscoveryTarget, ResolveOptions,
};
pub use discovery::{parse_models_response, parse_models_value, ModelInfo};
pub use endpoint::{
    call_endpoint_with, prepare_endpoint_request, EndpointHttpRequest, EndpointRequest,
    EndpointResponse,
};
#[cfg(feature = "http")]
pub use endpoint::call_endpoint;
pub use error::{ErrorCode, ModelConfigError};
pub use model::{
    ApiStyle, Auth, AuthHeaderFormat, AuthType, BalanceDiscovery, EndpointProtocol, HeaderMap,
    JsonBalanceSpec, LocalizedText, ModelDiscovery, ModelsEnvelopeKind, Params, Provider,
    ProviderEndpoint, SystemoneWire, UrlParam,
};
pub use template::{
    fill_api_key, fill_model, join_base_path, placeholders, resolve_template, RESERVED_API_KEY,
    RESERVED_MODEL,
};
pub use validate::{validate_json_path, validate_provider};

#[cfg(feature = "http")]
pub use config::{
    list_models_from_catalog, list_models_from_catalog_with, list_models_from_config,
    list_models_from_config_with,
};
#[cfg(feature = "http")]
pub use discovery::{
    fetch_models, list_models, list_models_from_connection, list_models_from_connection_with,
    list_models_with,
};
#[cfg(feature = "http")]
pub use remote::refresh_provider_catalog;

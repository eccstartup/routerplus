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
//! The built-in catalog contains 28 providers and 60 endpoints, generated from
//! provider preset YAML files. The same catalog and configuration format ship as
//! a TypeScript and a Python package with identical semantics.
//!
//! ## Features
//!
//! - `http` (default): enables [`list_models`] and [`fetch_models`] backed by `ureq`.
//!   Disable default features for a zero-network core crate.

pub mod catalog;
pub mod config;
pub mod connection;
pub mod discovery;
pub mod error;
pub mod model;
pub mod template;
pub mod validate;

pub use catalog::{
    find_models, get_provider, localized_text, normalize_provider_id, provider_ids, providers,
    require_provider, ModelMatch,
};
pub use config::{
    parse_connection_config, parse_provider_catalog, parse_provider_config,
    resolve_connection_from_config, ConnectionConfig, ConnectionProvider,
};
pub use connection::{
    api_style_for, auth_header_value, connect, default_models_path, params_used,
    resolve_connection, resolve_models_envelope, Connection, ModelDiscoveryTarget, ResolveOptions,
};
pub use discovery::{parse_models_response, parse_models_value, ModelInfo};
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
pub use config::{list_models_from_config, list_models_from_config_with};
#[cfg(feature = "http")]
pub use discovery::{
    fetch_models, list_models, list_models_from_connection, list_models_from_connection_with,
    list_models_with,
};

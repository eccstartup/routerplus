//! Connection resolution: provider + endpoint + credentials -> concrete URLs and headers.

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::catalog::require_provider;
use crate::error::ModelConfigError;
use crate::model::{
    ApiStyle, Auth, AuthType, EndpointFamily, EndpointProtocol, EndpointTransport, HeaderMap,
    LocalizedText, ModelsEnvelopeKind, Params, Provider, ProviderEndpoint, SystemoneWire,
};
use crate::template::{fill_api_key, fill_model, join_base_path, placeholders, resolve_template};

/// Format an API key according to the provider's `auth.header_format`.
pub fn auth_header_value(auth: &Auth, api_key: &str) -> String {
    match auth.header_format {
        crate::model::AuthHeaderFormat::Bearer => format!("Bearer {api_key}"),
        crate::model::AuthHeaderFormat::Token => format!("Token {api_key}"),
        crate::model::AuthHeaderFormat::Key => format!("Key {api_key}"),
        crate::model::AuthHeaderFormat::Raw => api_key.to_string(),
    }
}

/// Protocol family a caller must speak for this upstream: only `api_key` is
/// Anthropic Messages passthrough; the others use protocol translation.
pub fn api_style_for(auth_type: AuthType, protocol: EndpointProtocol) -> ApiStyle {
    resolve_api_style(auth_type, protocol, None)
}

/// Like [`api_style_for`], but an endpoint-level `api_style` wins when present.
pub fn resolve_api_style(
    auth_type: AuthType,
    protocol: EndpointProtocol,
    explicit: Option<&str>,
) -> ApiStyle {
    if let Some(api_style) = explicit {
        if !api_style.is_empty() {
            return ApiStyle::parse(api_style);
        }
    }
    if protocol == EndpointProtocol::Systemone {
        return ApiStyle::Systemone;
    }
    match auth_type {
        AuthType::ApiKey => ApiStyle::AnthropicMessages,
        AuthType::OpenaiResponsesApiKey | AuthType::ChatgptOauth => ApiStyle::OpenaiResponses,
        AuthType::OpenaiChatCompletionsApiKey => ApiStyle::OpenaiChatCompletions,
        AuthType::GeminiApiKey => ApiStyle::GeminiGenerateContent,
        AuthType::GeminiInteractionsApiKey => ApiStyle::GeminiInteractions,
        AuthType::KiroOauth => ApiStyle::KiroCodewhisperer,
        AuthType::Bearer | AuthType::Header | AuthType::Query => ApiStyle::Other("other".to_string()),
    }
}

/// Append a `query`-authenticated key to a URL. Other auth types are untouched.
fn with_query_auth(url: &str, auth: &Auth, api_key: &str) -> String {
    if auth.auth_type != AuthType::Query {
        return url.to_string();
    }
    let pair = format!("{}={}", encode_query_part(&auth.header_name), encode_query_part(api_key));
    match url.split_once('#') {
        Some((base, fragment)) => format!(
            "{}{}{}#{}",
            base,
            if base.contains('?') { '&' } else { '?' },
            pair,
            fragment
        ),
        None => format!(
            "{}{}{}",
            url,
            if url.contains('?') { '&' } else { '?' },
            pair
        ),
    }
}

fn encode_query_part(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Conventional model-list path for an auth type when `model_discovery.path` is empty.
pub fn default_models_path(auth_type: AuthType) -> &'static str {
    if auth_type.is_gemini() {
        "/v1beta/models"
    } else {
        "/v1/models"
    }
}

/// Response envelope for a provider: explicit config wins, else chosen by auth type.
pub fn resolve_models_envelope(
    auth_type: AuthType,
    explicit: Option<ModelsEnvelopeKind>,
) -> ModelsEnvelopeKind {
    if let Some(kind) = explicit {
        return kind;
    }
    if auth_type.is_gemini() {
        ModelsEnvelopeKind::Gemini
    } else {
        ModelsEnvelopeKind::Openai
    }
}

/// Declared url_params referenced by this endpoint, in declaration order.
pub fn params_used(provider: &Provider, endpoint: &ProviderEndpoint) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    found.extend(placeholders(&endpoint.base_url));
    found.extend(placeholders(&endpoint.messages_path));
    for value in endpoint.headers.values() {
        found.extend(placeholders(value));
    }
    for value in provider.required_headers.values() {
        found.extend(placeholders(value));
    }
    if let Some(url) = &provider.model_discovery.url {
        found.extend(placeholders(url));
    }
    provider
        .url_params
        .iter()
        .filter(|p| found.iter().any(|name| name == &p.id))
        .map(|p| p.id.clone())
        .collect()
}

fn set_header(target: &mut HeaderMap, name: &str, value: String) {
    let lower = name.to_lowercase();
    target.retain(|existing, _| existing.to_lowercase() != lower);
    target.insert(name.to_string(), value);
}

/// Options accepted by [`resolve_connection`] / [`connect`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolveOptions {
    /// API key, or an OAuth access token for OAuth providers. Must be non-empty.
    pub api_key: String,
    /// Endpoint id. Defaults to `provider.default_endpoint`.
    pub endpoint: Option<String>,
    /// Model id. Required when the endpoint path contains `{model}` (e.g. System One).
    pub model: Option<String>,
    /// Values for the provider's `url_params` (e.g. `account_id`).
    pub params: Params,
    /// Extra outbound headers. Override provider headers case-insensitively; the auth header still wins.
    pub extra_headers: HeaderMap,
}

impl ResolveOptions {
    /// Start a builder with the required API key (or OAuth access token).
    pub fn new(api_key: impl Into<String>) -> Self {
        ResolveOptions {
            api_key: api_key.into(),
            ..ResolveOptions::default()
        }
    }

    pub fn endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = Some(endpoint.into());
        self
    }

    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    pub fn param(mut self, id: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(id.into(), value.into());
        self
    }

    pub fn params(mut self, params: Params) -> Self {
        self.params = params;
        self
    }

    pub fn extra_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.insert(name.into(), value.into());
        self
    }
}

/// Ready-to-use model discovery request for a resolved connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDiscoveryTarget {
    pub url: String,
    /// Auth + required + endpoint + extra headers (no content-type).
    pub headers: HeaderMap,
    pub envelope: ModelsEnvelopeKind,
    pub cache_ttl_hours: u32,
    pub example_models: Vec<String>,
}

/// Result of resolving a provider + endpoint + credentials into concrete connection details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub provider_id: String,
    pub provider_name: LocalizedText,
    pub endpoint_id: String,
    pub family: EndpointFamily,
    pub transport: EndpointTransport,
    pub auth_type: AuthType,
    pub api_style: ApiStyle,
    pub protocol: EndpointProtocol,
    pub systemone_wire: SystemoneWire,
    pub api_key: String,
    pub model: Option<String>,
    /// Only the url params actually used by the chosen endpoint (trimmed).
    pub params: Params,
    pub base_url: String,
    pub messages_path: String,
    /// Raw endpoint base URL template (before url params are substituted).
    pub base_url_template: String,
    /// Raw endpoint messages path template (may still contain `{model}`).
    pub messages_path_template: String,
    /// Full URL for the messages call (base_url + messages_path, params and `{model}` filled).
    pub url: String,
    /// Outbound headers for a messages call, including `content-type: application/json`.
    pub headers: HeaderMap,
    /// Model list endpoint, or `None` when discovery is unavailable/disabled.
    pub model_discovery: Option<ModelDiscoveryTarget>,
    pub example_models: Vec<String>,
    pub expose_reasoning: bool,
    pub default_reasoning_effort: Option<String>,
    pub inject_missing_thinking_placeholder: bool,
    pub server_tools: Vec<String>,
    pub forward_headers: Vec<String>,
}

fn build_model_discovery(
    provider: &Provider,
    base_url: &str,
    base_headers: &HeaderMap,
    resolved_params: &Params,
    example_models: &[String],
    auth: &Auth,
    api_key: &str,
) -> Option<ModelDiscoveryTarget> {
    // OAuth providers (ChatGPT subscription, Kiro) discover models through their
    // own OAuth flows; the generic base_url + path rule does not apply to them.
    if auth.auth_type.is_oauth() {
        return None;
    }
    let md = &provider.model_discovery;
    if !md.enabled {
        return None;
    }

    let mut url = match &md.url {
        Some(template) => resolve_template(template, resolved_params),
        None => {
            let trimmed_path = md.path.trim();
            let path = if trimmed_path.is_empty() {
                default_models_path(auth.auth_type)
            } else {
                trimmed_path
            };
            join_base_path(base_url, path)
        }
    };
    url = with_query_auth(&url, auth, api_key);

    Some(ModelDiscoveryTarget {
        url,
        headers: base_headers.clone(),
        envelope: resolve_models_envelope(auth.auth_type, md.envelope),
        cache_ttl_hours: md.cache_ttl_hours,
        example_models: example_models.to_vec(),
    })
}

fn resolve_connection_impl(
    provider: &Provider,
    options: &ResolveOptions,
    allow_unfilled_model: bool,
) -> Result<Connection, ModelConfigError> {
    if provider.endpoints.is_empty() {
        return Err(ModelConfigError::invalid_provider(
            "Provider must define at least one endpoint",
        ));
    }

    let endpoint: &ProviderEndpoint = if let Some(requested) = &options.endpoint {
        provider
            .endpoints
            .iter()
            .find(|e| &e.id == requested)
            .ok_or_else(|| {
                let known: Vec<&str> = provider.endpoints.iter().map(|e| e.id.as_str()).collect();
                ModelConfigError::endpoint_not_found(format!(
                    "Unknown endpoint \"{}\" for provider \"{}\". Known endpoints: {}",
                    requested,
                    provider.id,
                    known.join(", ")
                ))
            })?
    } else if let Some(default_id) = &provider.default_endpoint {
        provider
            .endpoints
            .iter()
            .find(|e| &e.id == default_id)
            .ok_or_else(|| {
                ModelConfigError::endpoint_not_found(format!(
                    "Provider \"{}\" declares default endpoint \"{}\" which is not in its endpoints",
                    provider.id, default_id
                ))
            })?
    } else {
        &provider.endpoints[0]
    };
    let auth: &Auth = endpoint.auth.as_ref().unwrap_or(&provider.auth);

    if options.api_key.trim().is_empty() {
        return Err(ModelConfigError::missing_api_key(
            "api_key must be a non-empty string",
        ));
    }
    let api_key = options.api_key.as_str();

    // 1. Validate and collect the url_params this endpoint references.
    let mut resolved_params = Params::new();
    for param_id in params_used(provider, endpoint) {
        let Some(decl) = provider.url_params.iter().find(|p| p.id == param_id) else {
            continue;
        };
        let value = options
            .params
            .get(&param_id)
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        let label = if !decl.label.en.is_empty() {
            decl.label.en.as_str()
        } else if !decl.label.zh.is_empty() {
            decl.label.zh.as_str()
        } else {
            param_id.as_str()
        };
        if value.is_empty() {
            return Err(ModelConfigError::missing_param(format!(
                "Missing required URL parameter \"{}\" ({})",
                param_id, label
            )));
        }
        let pattern = Regex::new(&decl.pattern).map_err(|_| {
            ModelConfigError::invalid_provider(format!(
                "Provider \"{}\" has an invalid pattern for URL parameter \"{}\": {}",
                provider.id, param_id, decl.pattern
            ))
        })?;
        if !pattern.is_match(&value) {
            return Err(ModelConfigError::invalid_param(format!(
                "Invalid value for URL parameter \"{}\" ({}): does not match {}",
                param_id, label, decl.pattern
            )));
        }
        resolved_params.insert(param_id, value);
    }

    // 2. Resolve the endpoint URLs (url_params first, then the `{model}` placeholder).
    let base_url = fill_api_key(&resolve_template(&endpoint.base_url, &resolved_params), api_key);
    let mut messages_path = fill_api_key(
        &resolve_template(&endpoint.messages_path, &resolved_params),
        api_key,
    );
    if messages_path.contains("{model}") {
        match options.model.as_deref() {
            Some(model) if !model.is_empty() => {
                messages_path = fill_model(&messages_path, model);
            }
            _ if allow_unfilled_model => {}
            _ => {
                return Err(ModelConfigError::missing_model(format!(
                    "Endpoint \"{}\" of provider \"{}\" requires a model (its messages path contains {{model}})",
                    endpoint.id, provider.id
                )));
            }
        }
    }
    let url = with_query_auth(&join_base_path(&base_url, &messages_path), auth, api_key);

    // 3. Build outbound headers: provider headers < endpoint headers < extra headers < auth header.
    let mut base_headers = HeaderMap::new();
    for (name, template) in &provider.required_headers {
        let value = fill_api_key(&resolve_template(template, &resolved_params), api_key);
        set_header(&mut base_headers, name, value);
    }
    for (name, template) in &endpoint.headers {
        let value = fill_api_key(&resolve_template(template, &resolved_params), api_key);
        set_header(&mut base_headers, name, value);
    }
    for (name, value) in &options.extra_headers {
        set_header(&mut base_headers, name, fill_api_key(value, api_key));
    }
    if auth.auth_type != AuthType::Query {
        set_header(
            &mut base_headers,
            &auth.header_name,
            auth_header_value(auth, api_key),
        );
    }

    let mut headers = base_headers.clone();
    set_header(&mut headers, "content-type", "application/json".to_string());

    // 4. Effective example models and model discovery target.
    let example_models: Vec<String> = if !endpoint.example_models.is_empty() {
        endpoint.example_models.clone()
    } else {
        provider.model_discovery.example_models.clone()
    };
    // The generic model-list endpoints are chat-model lists; non-chat families
    // rely on their curated `example_models` until family-specific discovery lands.
    let model_discovery = if endpoint.family == EndpointFamily::Chat {
        build_model_discovery(
            provider,
            &base_url,
            &base_headers,
            &resolved_params,
            &example_models,
            auth,
            api_key,
        )
    } else {
        None
    };

    Ok(Connection {
        provider_id: provider.id.clone(),
        provider_name: provider.display_name.clone(),
        endpoint_id: endpoint.id.clone(),
        family: endpoint.family,
        transport: endpoint.transport,
        auth_type: auth.auth_type,
        api_style: resolve_api_style(
            auth.auth_type,
            endpoint.protocol,
            endpoint.api_style.as_deref(),
        ),
        protocol: endpoint.protocol,
        systemone_wire: endpoint.systemone_wire,
        api_key: api_key.to_string(),
        model: options.model.clone(),
        params: resolved_params,
        base_url,
        messages_path,
        base_url_template: endpoint.base_url.clone(),
        messages_path_template: endpoint.messages_path.clone(),
        url,
        headers,
        model_discovery,
        example_models,
        expose_reasoning: provider.expose_reasoning,
        default_reasoning_effort: provider.default_reasoning_effort.clone(),
        inject_missing_thinking_placeholder: provider.inject_missing_thinking_placeholder,
        server_tools: provider.server_tools.clone(),
        forward_headers: provider.forward_headers.clone(),
    })
}

/// Resolve a provider + endpoint + credentials into everything needed to call it.
///
/// Returns `MISSING_MODEL` when the chosen endpoint's messages path contains
/// `{model}` and `options.model` is not set.
pub fn resolve_connection(
    provider: &Provider,
    options: &ResolveOptions,
) -> Result<Connection, ModelConfigError> {
    resolve_connection_impl(provider, options, false)
}

/// Like [`resolve_connection`], but looks the provider up by id (case-insensitive,
/// hyphens accepted as underscores).
pub fn connect(provider_id: &str, options: &ResolveOptions) -> Result<Connection, ModelConfigError> {
    let provider = require_provider(provider_id)?;
    resolve_connection(provider, options)
}

/// Resolve a connection for model discovery, where a `{model}` path placeholder
/// does not matter (the model-list URL never contains it).
#[cfg_attr(not(feature = "http"), allow(dead_code))]
pub(crate) fn resolve_connection_for_discovery(
    provider: &Provider,
    options: &ResolveOptions,
) -> Result<Connection, ModelConfigError> {
    resolve_connection_impl(provider, options, true)
}

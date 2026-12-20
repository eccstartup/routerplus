use std::collections::BTreeMap;

use routerplus::{
    connect, params_used, require_provider, resolve_connection, Auth, AuthHeaderFormat, AuthType,
    Connection, ErrorCode, HeaderMap, Params, Provider, ResolveOptions,
};

fn dummy_params(provider: &Provider) -> Params {
    let mut params = Params::new();
    for param in &provider.url_params {
        let value = if param.id == "account_id" {
            "0123456789abcdef0123456789abcdef"
        } else {
            "abc123"
        };
        params.insert(param.id.clone(), value.to_string());
    }
    params
}

fn custom_anthropic() -> Provider {
    let mut provider = require_provider("anthropic").unwrap().clone();
    provider.id = "custom".to_string();
    provider
}

#[test]
fn every_endpoint_of_sample_providers_resolves() {
    for provider_id in [
        "aiberm",
        "anthropic",
        "cloudflare",
        "deepseek",
        "google_ai_studio",
        "openrouter",
        "zhipu",
    ] {
        let provider = require_provider(provider_id).unwrap();
        for endpoint in &provider.endpoints {
            let options = ResolveOptions::new("sk-test")
                .endpoint(&endpoint.id)
                .model("test-model")
                .params(dummy_params(provider));
            let conn = resolve_connection(provider, &options)
                .unwrap_or_else(|e| panic!("{provider_id}/{}: {e}", endpoint.id));
            assert_eq!(conn.endpoint_id, endpoint.id);
            assert!(
                !conn.url.contains('{'),
                "{provider_id}/{} left placeholder in {}",
                endpoint.id,
                conn.url
            );
            assert!(
                !conn
                    .headers
                    .values()
                    .any(|v| v.contains("{api_key}") || v.contains("{model}")),
                "{provider_id}/{} left placeholder in headers",
                endpoint.id
            );
            if let Some(md) = &conn.model_discovery {
                assert!(!md.url.contains('{'), "{provider_id}/{}: {}", endpoint.id, md.url);
            }
        }
    }
}

#[test]
fn default_endpoint_and_first_endpoint_fallback() {
    let conn = connect("anthropic", &ResolveOptions::new("k")).unwrap();
    assert_eq!(conn.endpoint_id, "api_paygo");

    let mut provider = custom_anthropic();
    provider.default_endpoint = None;
    let conn2 = resolve_connection(&provider, &ResolveOptions::new("k")).unwrap();
    assert_eq!(conn2.endpoint_id, provider.endpoints[0].id);
}

#[test]
fn missing_default_endpoint_is_endpoint_not_found() {
    let mut provider = custom_anthropic();
    provider.default_endpoint = Some("nope".to_string());
    let err = resolve_connection(&provider, &ResolveOptions::new("k")).unwrap_err();
    assert_eq!(err.code, ErrorCode::EndpointNotFound);
}

#[test]
fn provider_without_endpoints_is_invalid_provider() {
    let mut provider = custom_anthropic();
    provider.endpoints.clear();
    provider.default_endpoint = None;
    let err = resolve_connection(&provider, &ResolveOptions::new("k")).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidProvider);
}

#[test]
fn url_params_are_trimmed_validated_and_filtered() {
    let account_id = "0123456789abcdef0123456789abcdef";
    let options = ResolveOptions::new("k")
        .endpoint("direct")
        .param("account_id", format!("  {account_id}  "))
        .param("gateway_id", "unused");
    let conn = connect("cloudflare", &options).unwrap();
    assert_eq!(
        conn.url,
        format!("https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/v1/chat/completions")
    );
    assert_eq!(conn.params.len(), 1);
    assert_eq!(conn.params["account_id"], account_id);

    let err = connect("cloudflare", &ResolveOptions::new("k").endpoint("direct").param("account_id", "bad"))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidParam);

    let err = connect("cloudflare", &ResolveOptions::new("k").endpoint("direct").param("account_id", "   "))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::MissingParam);
}

#[test]
fn model_placeholder_is_filled_and_required() {
    let account_id = "0123456789abcdef0123456789abcdef";
    let options = ResolveOptions::new("k")
        .model("clef-flash")
        .param("account_id", account_id);
    let conn = connect("cloudflare_clef", &options).unwrap();
    assert!(conn.messages_path.ends_with("/clef-flash"));
    assert!(!conn.url.contains("{model}"));

    let missing = ResolveOptions::new("k").param("account_id", account_id);
    let err = connect("cloudflare_clef", &missing).unwrap_err();
    assert_eq!(err.code, ErrorCode::MissingModel);

    let empty_model = ResolveOptions::new("k").model("").param("account_id", account_id);
    let err = connect("cloudflare_clef", &empty_model).unwrap_err();
    assert_eq!(err.code, ErrorCode::MissingModel);
}

#[test]
fn auth_header_wins_over_extra_headers() {
    let options = ResolveOptions::new("secret")
        .extra_header("X-CUSTOM", "1")
        .extra_header("x-api-key", "spoofed")
        .extra_header("Content-Type", "text/plain");
    let conn = connect("anthropic", &options).unwrap();
    assert_eq!(conn.headers["x-api-key"], "secret");
    assert_eq!(conn.headers["X-CUSTOM"], "1");
    let content_type_keys: Vec<&String> = conn
        .headers
        .keys()
        .filter(|k| k.eq_ignore_ascii_case("content-type"))
        .collect();
    assert_eq!(content_type_keys, vec!["content-type"]);
    assert_eq!(conn.headers["content-type"], "application/json");

    let md = conn.model_discovery.as_ref().expect("anthropic discovery");
    assert!(!md.headers.contains_key("content-type"));
    assert_eq!(md.headers["X-CUSTOM"], "1");
    assert_eq!(md.headers["x-api-key"], "secret");
}

#[test]
fn endpoint_headers_override_provider_headers_case_insensitively() {
    let mut provider = custom_anthropic();
    let mut required = HeaderMap::new();
    required.insert("X-Title".to_string(), "Base".to_string());
    required.insert("HTTP-Referer".to_string(), "https://base.example".to_string());
    provider.required_headers = required;
    provider.auth = Auth {
        auth_type: AuthType::ApiKey,
        header_name: "x-api-key".to_string(),
        header_format: AuthHeaderFormat::Raw,
    };
    let mut endpoint = provider.endpoints[0].clone();
    let mut headers = HeaderMap::new();
    headers.insert("x-title".to_string(), "Endpoint".to_string());
    endpoint.headers = headers;
    provider.default_endpoint = Some(endpoint.id.clone());
    provider.endpoints = vec![endpoint];
    provider.url_params.clear();

    let conn = resolve_connection(&provider, &ResolveOptions::new("k")).unwrap();
    let title_keys: Vec<&String> = conn
        .headers
        .keys()
        .filter(|k| k.eq_ignore_ascii_case("x-title"))
        .collect();
    assert_eq!(title_keys, vec!["x-title"]);
    assert_eq!(conn.headers["x-title"], "Endpoint");
    assert_eq!(conn.headers["HTTP-Referer"], "https://base.example");
}

#[test]
fn headers_and_params_are_filled() {
    let options = ResolveOptions::new("k-123")
        .endpoint("gateway")
        .param("account_id", "0123456789abcdef0123456789abcdef")
        .param("gateway_id", "abc123")
        .extra_header("x-trace", "key={api_key}");
    let conn = connect("cloudflare", &options).unwrap();
    assert_eq!(conn.headers["x-trace"], "key=k-123");
    assert_eq!(conn.headers["cf-aig-authorization"], "Bearer k-123");
    assert_eq!(conn.headers["cf-aig-gateway-id"], "abc123");
    assert_eq!(conn.headers["Authorization"], "Bearer k-123");
    let md = conn.model_discovery.as_ref().expect("cloudflare discovery");
    assert_eq!(
        md.url,
        "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/models/search?task=Text%20Generation&per_page=100"
    );
}

#[test]
fn oauth_providers_never_expose_generic_model_discovery() {
    for provider_id in ["openai_codex", "kiro"] {
        let conn = connect(provider_id, &ResolveOptions::new("token")).unwrap();
        assert!(conn.model_discovery.is_none(), "{provider_id}");
        assert!(!conn.example_models.is_empty(), "{provider_id}");
    }
}

#[test]
fn disabled_model_discovery_yields_none_but_examples_remain() {
    let provider = require_provider("baidu").unwrap();
    let conn = connect("baidu", &ResolveOptions::new("k")).unwrap();
    assert!(!provider.model_discovery.enabled);
    assert!(conn.model_discovery.is_none());
    assert!(!conn.example_models.is_empty());
}

#[test]
fn endpoint_example_models_override_provider_level() {
    let provider = require_provider("openrouter").unwrap();
    for endpoint in &provider.endpoints {
        let conn = connect("openrouter", &ResolveOptions::new("k").endpoint(&endpoint.id)).unwrap();
        let expected: Vec<String> = if !endpoint.example_models.is_empty() {
            endpoint.example_models.clone()
        } else {
            provider.model_discovery.example_models.clone()
        };
        assert_eq!(conn.example_models, expected);
    }
}

#[test]
fn params_used_ignores_params_of_other_endpoints() {
    let provider = require_provider("cloudflare").unwrap();
    let direct = provider.endpoints.iter().find(|e| e.id == "direct").unwrap();
    let gateway = provider.endpoints.iter().find(|e| e.id == "gateway").unwrap();
    assert_eq!(params_used(provider, direct), vec!["account_id"]);
    assert_eq!(params_used(provider, gateway), vec!["account_id", "gateway_id"]);
}

#[test]
fn connection_serializes_and_round_trips() {
    let conn = connect("deepseek", &ResolveOptions::new("sk")).unwrap();
    let json = serde_json::to_string(&conn).unwrap();
    let back: Connection = serde_json::from_str(&json).unwrap();
    assert_eq!(conn, back);
}

#[test]
fn resolve_options_builder_collects_fields() {
    let mut params = BTreeMap::new();
    params.insert("account_id".to_string(), "x".to_string());
    let options = ResolveOptions::new("k")
        .endpoint("direct")
        .model("m")
        .params(params.clone())
        .extra_header("X-Test", "1");
    assert_eq!(options.api_key, "k");
    assert_eq!(options.endpoint.as_deref(), Some("direct"));
    assert_eq!(options.model.as_deref(), Some("m"));
    assert_eq!(options.params, params);
    assert_eq!(options.extra_headers["X-Test"], "1");
}

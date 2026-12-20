#![cfg(feature = "http")]

use routerplus::{
    connect, list_models_from_connection_with, list_models_with, parse_models_response,
    parse_models_value, ErrorCode, HeaderMap, ModelConfigError, ModelInfo, ModelsEnvelopeKind,
    ResolveOptions,
};
use serde_json::json;

#[test]
fn parse_models_response_accepts_text_and_values() {
    let value = json!({"data": [{"id": "m1", "display_name": "Model One"}, {"model": "m2"}]});
    let from_value = parse_models_value(&value, ModelsEnvelopeKind::Openai).unwrap();
    let from_text =
        parse_models_response(&value.to_string(), ModelsEnvelopeKind::Openai).unwrap();
    let expected = vec![
        ModelInfo {
            id: "m1".to_string(),
            display_name: Some("Model One".to_string()),
        },
        ModelInfo {
            id: "m2".to_string(),
            display_name: None,
        },
    ];
    assert_eq!(from_value, expected);
    assert_eq!(from_text, expected);

    let err = parse_models_response("[]", ModelsEnvelopeKind::Openai).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidResponse);
    let err = parse_models_response(r#"{"data": [{}]}"#, ModelsEnvelopeKind::Openai).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidResponse);
}

#[test]
fn list_models_fetches_url_with_resolved_headers() {
    let mut calls: Vec<(String, HeaderMap)> = Vec::new();
    let options = ResolveOptions::new("sk-ds");
    let models = list_models_with("deepseek", &options, |url, headers| {
        calls.push((url.to_string(), headers.clone()));
        Ok(r#"{"data":[{"id":"deepseek-chat"},{"id":"deepseek-reasoner"}]}"#.to_string())
    })
    .unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "https://api.deepseek.com/models");
    let expected = connect("deepseek", &options).unwrap().model_discovery.unwrap();
    assert_eq!(calls[0].1, expected.headers);
    assert!(!calls[0].1.contains_key("content-type"));
    assert_eq!(calls[0].1["Authorization"], "Bearer sk-ds");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["deepseek-chat", "deepseek-reasoner"]);
}

#[test]
fn list_models_propagates_http_and_parse_errors() {
    let options = ResolveOptions::new("bad");
    let err = list_models_with("openai", &options, |_url, _headers| {
        Err(ModelConfigError::http_error(
            "Model discovery request failed with HTTP 401",
        ))
    })
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::HttpError);
    assert!(err.message.contains("401"));

    let err = list_models_with("openai", &options, |_url, _headers| Ok("<html>oops</html>".to_string()))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidResponse);

    let err = list_models_with("does_not_exist", &options, |_url, _headers| Ok(String::new()))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ProviderNotFound);
}

#[test]
fn list_models_from_connection_without_discovery_does_not_fetch() {
    let conn = connect("baidu", &ResolveOptions::new("k")).unwrap();
    let mut called = false;
    let err = list_models_from_connection_with(&conn, |_url, _headers| {
        called = true;
        Ok(String::new())
    })
    .unwrap_err();
    assert!(!called);
    assert_eq!(err.code, ErrorCode::ModelDiscoveryUnavailable);
}

#[test]
fn model_discovery_target_for_builtin_providers() {
    let gemini = connect(
        "google_ai_studio",
        &ResolveOptions::new("k").model("gemini-2.5-flash"),
    )
    .unwrap();
    let gemini_md = gemini.model_discovery.unwrap();
    assert_eq!(gemini_md.envelope, ModelsEnvelopeKind::Gemini);
    assert!(gemini_md.url.ends_with("/v1beta/models"));

    let openai = connect("openai", &ResolveOptions::new("k")).unwrap();
    let openai_md = openai.model_discovery.unwrap();
    assert_eq!(openai_md.envelope, ModelsEnvelopeKind::Openai);
    assert!(openai_md.url.ends_with("/v1/models"));

    let cloudflare = connect(
        "cloudflare",
        &ResolveOptions::new("k")
            .endpoint("gateway")
            .param("account_id", "0123456789abcdef0123456789abcdef")
            .param("gateway_id", "my-gw"),
    )
    .unwrap();
    let cf_md = cloudflare.model_discovery.unwrap();
    assert_eq!(cf_md.envelope, ModelsEnvelopeKind::Cloudflare);
    assert!(cf_md
        .url
        .contains("/accounts/0123456789abcdef0123456789abcdef/ai/models/search"));
    assert_eq!(cf_md.headers["cf-aig-gateway-id"], "my-gw");
}

#[test]
fn list_models_works_without_model_placeholder() {
    let options = ResolveOptions::new("k");
    let models = list_models_with("google_ai_studio", &options, |url, _headers| {
        assert!(url.ends_with("/v1beta/models"));
        Ok(r#"{"models":[{"name":"models/gemini-2.5-pro","supportedGenerationMethods":["generateContent"]}]}"#.to_string())
    })
    .unwrap();
    assert_eq!(
        models,
        vec![ModelInfo {
            id: "gemini-2.5-pro".to_string(),
            display_name: None,
        }]
    );
}

use std::collections::HashSet;

use routerplus::{
    api_style_for, auth_header_value, default_models_path, fill_api_key, fill_model, find_models,
    get_provider, join_base_path, localized_text, normalize_provider_id, params_used, placeholders,
    provider_ids, providers, require_provider, resolve_models_envelope, resolve_template,
    validate_json_path, validate_provider, ApiStyle, AuthType, EndpointProtocol,
    ModelsEnvelopeKind, RESERVED_API_KEY, RESERVED_MODEL,
};

#[test]
fn catalog_contains_49_providers_and_337_endpoints() {
    assert_eq!(providers().len(), 49);
    assert_eq!(
        providers().iter().map(|p| p.endpoints.len()).sum::<usize>(),
        337
    );
    let ids = provider_ids();
    let unique: HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), 49);
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    assert_eq!(providers()[0].id, "aiberm");
    assert_eq!(RESERVED_MODEL, "model");
    assert_eq!(RESERVED_API_KEY, "api_key");
}

#[test]
fn provider_lookup_normalizes_case_and_hyphens() {
    assert_eq!(get_provider("deepseek").unwrap().id, "deepseek");
    assert_eq!(get_provider("GOOGLE-AI-STUDIO").unwrap().id, "google_ai_studio");
    assert_eq!(get_provider(" Openai_Codex ").unwrap().id, "openai_codex");
    assert!(get_provider("does-not-exist").is_none());
    assert_eq!(normalize_provider_id(" Fei-Shu "), "fei_shu");
    let err = require_provider("does-not-exist").unwrap_err();
    assert_eq!(err.code, routerplus::ErrorCode::ProviderNotFound);
}

#[test]
fn localized_text_picks_requested_language() {
    let openai = require_provider("openai").unwrap();
    assert_eq!(localized_text(&openai.display_name, "en"), "OpenAI API");
    assert_eq!(localized_text(&openai.display_name, "zh"), "OpenAI 官方 API");
    assert_eq!(localized_text(&openai.display_name, "ja"), "OpenAI 公式 API");
    assert_eq!(localized_text(&openai.display_name, "zh-Hant"), "OpenAI 官方 API");
    // Unknown language codes fall back to English.
    assert_eq!(localized_text(&openai.display_name, "fr"), "OpenAI API");
}

#[test]
fn localized_text_deserializes_from_string_or_map() {
    let from_string: routerplus::LocalizedText =
        serde_json::from_str("\"Same\"").unwrap();
    assert_eq!(from_string.en, "Same");
    assert_eq!(from_string.zh, "Same");
    assert_eq!(from_string.zh_hant, "Same");
    assert_eq!(from_string.ja, "Same");

    let from_map: routerplus::LocalizedText =
        serde_json::from_str(r#"{"zh":"中","zh-Hant":"繁","en":"EN","ja":"日"}"#).unwrap();
    assert_eq!(from_map.zh, "中");
    assert_eq!(from_map.zh_hant, "繁");
    assert_eq!(from_map.en, "EN");
    assert_eq!(from_map.ja, "日");
}

#[test]
fn every_builtin_provider_passes_validation() {
    for provider in providers() {
        let problems = validate_provider(provider);
        assert!(problems.is_empty(), "provider {}: {:?}", provider.id, problems);
    }
}

#[test]
fn validate_provider_reports_broken_custom_providers() {
    let mut anthropic = require_provider("anthropic").unwrap().clone();
    anthropic.default_endpoint = Some("missing_endpoint".to_string());
    let problems = validate_provider(&anthropic);
    assert!(problems.iter().any(|p| p.contains("default_endpoint")), "{problems:?}");

    let mut openai = require_provider("openai").unwrap().clone();
    openai.auth.auth_type = AuthType::GeminiApiKey;
    openai.server_tools = vec!["web_search".to_string(), "web_search".to_string()];
    let problems = validate_provider(&openai);
    assert!(problems.iter().any(|p| p.contains("server_tools")), "{problems:?}");

    let openrouter = require_provider("openrouter").unwrap().clone();
    let systemone = openrouter.endpoints.iter().find(|e| e.id == "systemone").unwrap().clone();
    let mut bad_systemone = openrouter.clone();
    bad_systemone.auth.auth_type = AuthType::OpenaiResponsesApiKey;
    bad_systemone.endpoints = vec![systemone];
    bad_systemone.default_endpoint = Some(bad_systemone.endpoints[0].id.clone());
    bad_systemone.url_params.clear();
    let problems = validate_provider(&bad_systemone);
    assert!(problems.iter().any(|p| p.contains("protocol systemone")), "{problems:?}");
}

#[test]
fn find_models_searches_example_models() {
    let hits = find_models("gemini-2.5-flash");
    assert!(hits
        .iter()
        .any(|h| h.provider_id == "google_ai_studio" && h.model == "gemini-2.5-flash"));
    assert!(hits.iter().all(|h| h.model.to_lowercase().contains("gemini-2.5-flash")));

    let jev = find_models("TYPESAFE/JEV-1.13");
    assert!(jev.iter().any(|h| h.provider_id == "openrouter" && h.model == "typesafe/jev-1.13"));
    assert!(find_models("").len() > 100);
    assert!(find_models("no-such-model-xyz").is_empty());
}

#[test]
fn template_helpers_match_provider_preset_rules() {
    assert_eq!(
        placeholders("https://x/accounts/{account_id}/ai/run/{model}"),
        vec!["account_id", "model"]
    );
    assert!(placeholders("{\"a\":1} {Account} {a-b} {").is_empty());
    assert!(placeholders("no braces").is_empty());
    assert_eq!(placeholders("{a}{b}"), vec!["a", "b"]);

    let mut params = routerplus::Params::new();
    params.insert("account_id".to_string(), "abc".to_string());
    assert_eq!(
        resolve_template("/accounts/{account_id}/run/{model}", &params),
        "/accounts/abc/run/{model}"
    );
    let mut repeated = routerplus::Params::new();
    repeated.insert("a".to_string(), "x".to_string());
    assert_eq!(resolve_template("{a}-{a}", &repeated), "x-x");
    assert_eq!(fill_model("/run/@cf/cloudflare/{model}", "clef-flash"), "/run/@cf/cloudflare/clef-flash");
    assert_eq!(fill_api_key("Bearer {api_key}", "k1"), "Bearer k1");
    assert_eq!(fill_api_key("no template", "k1"), "no template");

    assert_eq!(
        join_base_path("https://api.example.com/", "/v1/messages"),
        "https://api.example.com/v1/messages"
    );
    assert_eq!(
        join_base_path("https://api.example.com", "v1/messages"),
        "https://api.example.com/v1/messages"
    );
    assert_eq!(join_base_path("https://api.example.com/", ""), "https://api.example.com/");
}

#[test]
fn auth_header_formatting_and_api_style_mapping() {
    let anthropic = require_provider("anthropic").unwrap();
    let openai = require_provider("openai").unwrap();
    assert_eq!(auth_header_value(&anthropic.auth, "k"), "k");
    assert_eq!(auth_header_value(&openai.auth, "k"), "Bearer k");
    assert_eq!(AuthType::ALL.len(), 10);
    let token_auth = routerplus::Auth {
        auth_type: AuthType::Header,
        header_name: "Authorization".to_string(),
        header_format: routerplus::AuthHeaderFormat::Token,
    };
    assert_eq!(auth_header_value(&token_auth, "k"), "Token k");
    let key_auth = routerplus::Auth {
        auth_type: AuthType::Header,
        header_name: "Authorization".to_string(),
        header_format: routerplus::AuthHeaderFormat::Key,
    };
    assert_eq!(auth_header_value(&key_auth, "k"), "Key k");

    assert_eq!(api_style_for(AuthType::ApiKey, EndpointProtocol::Messages), ApiStyle::AnthropicMessages);
    assert_eq!(api_style_for(AuthType::ApiKey, EndpointProtocol::Systemone), ApiStyle::Systemone);
    assert_eq!(api_style_for(AuthType::OpenaiResponsesApiKey, EndpointProtocol::Messages), ApiStyle::OpenaiResponses);
    assert_eq!(
        api_style_for(AuthType::OpenaiChatCompletionsApiKey, EndpointProtocol::Messages),
        ApiStyle::OpenaiChatCompletions
    );
    assert_eq!(api_style_for(AuthType::GeminiApiKey, EndpointProtocol::Messages), ApiStyle::GeminiGenerateContent);
    assert_eq!(
        api_style_for(AuthType::GeminiInteractionsApiKey, EndpointProtocol::Messages),
        ApiStyle::GeminiInteractions
    );
    assert_eq!(api_style_for(AuthType::ChatgptOauth, EndpointProtocol::Messages), ApiStyle::OpenaiResponses);
    assert_eq!(api_style_for(AuthType::KiroOauth, EndpointProtocol::Messages), ApiStyle::KiroCodewhisperer);
    assert_eq!(api_style_for(AuthType::Bearer, EndpointProtocol::Messages), ApiStyle::Other("other".to_string()));

    assert_eq!(default_models_path(AuthType::GeminiApiKey), "/v1beta/models");
    assert_eq!(default_models_path(AuthType::GeminiInteractionsApiKey), "/v1beta/models");
    assert_eq!(default_models_path(AuthType::ApiKey), "/v1/models");
    assert_eq!(resolve_models_envelope(AuthType::GeminiApiKey, None), ModelsEnvelopeKind::Gemini);
    assert_eq!(resolve_models_envelope(AuthType::ApiKey, None), ModelsEnvelopeKind::Openai);
    assert_eq!(
        resolve_models_envelope(AuthType::GeminiApiKey, Some(ModelsEnvelopeKind::Openai)),
        ModelsEnvelopeKind::Openai
    );
    assert_eq!(AuthType::ApiKey.as_str(), "api_key");
    assert_eq!(ApiStyle::KiroCodewhisperer.as_str(), "kiro_codewhisperer");
    assert_eq!(ModelsEnvelopeKind::Cloudflare.as_str(), "cloudflare");
    assert_eq!(EndpointProtocol::Systemone.as_str(), "systemone");
}

#[test]
fn params_used_follows_declaration_order() {
    let cloudflare = require_provider("cloudflare").unwrap();
    let direct = cloudflare.endpoints.iter().find(|e| e.id == "direct").unwrap();
    let gateway = cloudflare.endpoints.iter().find(|e| e.id == "gateway").unwrap();
    assert_eq!(params_used(cloudflare, direct), vec!["account_id"]);
    assert_eq!(params_used(cloudflare, gateway), vec!["account_id", "gateway_id"]);
    let anthropic = require_provider("anthropic").unwrap();
    assert!(params_used(anthropic, &anthropic.endpoints[0]).is_empty());
}

#[test]
fn validate_json_path_accepts_supported_subset() {
    assert_eq!(validate_json_path("$"), None);
    assert_eq!(validate_json_path("$.data.quota"), None);
    assert_eq!(validate_json_path("$.data.list[0].n"), None);
    for bad in ["data.quota", "$.", "$.a[", "$.a[x]", "$.a b", "$..a"] {
        assert!(validate_json_path(bad).is_some(), "{bad}");
    }
}

#[test]
fn balance_discovery_metadata_is_parsed() {
    let deepseek = require_provider("deepseek").unwrap();
    let balance = deepseek.balance_discovery.as_ref().expect("deepseek balance config");
    assert!(balance.enabled);
    assert_eq!(balance.url, "https://api.deepseek.com/user/balance");
    assert_eq!(balance.method, "GET");
    assert_eq!(balance.parser, "deepseek");
    assert_eq!(balance.cache_ttl_minutes, 10);
    assert!(balance.json.is_none());
    assert!(require_provider("anthropic").unwrap().balance_discovery.is_none());
}

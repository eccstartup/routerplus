//! Cross-language parity tests for the shared configuration format.

use routerplus::{
    parse_connection_config, parse_provider_catalog, parse_provider_config,
    resolve_connection_from_config, providers, Connection, ConnectionConfig, ConnectionProvider,
    ErrorCode, ModelConfigError,
};
use serde_json::{json, Value};

#[cfg(feature = "http")]
use routerplus::{list_models_from_config, list_models_from_config_with};

const CONFIG_CASES: &str = include_str!("../../testdata/config-cases.json");
const CATALOG_JSON: &str = include_str!("../../catalog/providers.json");

fn fixture() -> Value {
    serde_json::from_str(CONFIG_CASES).expect("testdata/config-cases.json must parse")
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("value must serialize")
}

fn expect_invalid_provider(result: Result<impl std::fmt::Debug, ModelConfigError>, label: &str) {
    let err = result.expect_err(&format!("{label}: expected an error"));
    assert_eq!(err.code, ErrorCode::InvalidProvider, "{label}");
    assert!(!err.message.is_empty(), "{label}");
}

fn assert_connection(conn: &Connection, expected: &Value, label: &str) {
    assert_eq!(conn.provider_id, expected["providerId"], "providerId ({label})");
    assert_eq!(conn.endpoint_id, expected["endpointId"], "endpointId ({label})");
    if !expected["family"].is_null() {
        assert_eq!(conn.family.as_str(), expected["family"], "family ({label})");
    }
    if !expected["transport"].is_null() {
        assert_eq!(conn.transport.as_str(), expected["transport"], "transport ({label})");
    }
    if !expected["path"].is_null() {
        assert_eq!(conn.messages_path, expected["path"], "path ({label})");
    }
    assert_eq!(conn.auth_type.as_str(), expected["authType"], "authType ({label})");
    assert_eq!(conn.api_style.as_str(), expected["apiStyle"], "apiStyle ({label})");
    assert_eq!(conn.protocol.as_str(), expected["protocol"], "protocol ({label})");
    assert_eq!(
        conn.systemone_wire.as_str(),
        expected["systemoneWire"],
        "systemoneWire ({label})"
    );
    assert_eq!(conn.url, expected["url"], "url ({label})");
    assert_eq!(to_json(&conn.headers), expected["headers"], "headers ({label})");
    assert_eq!(
        to_json(&conn.example_models),
        expected["exampleModels"],
        "exampleModels ({label})"
    );
    match (&conn.model_discovery, &expected["modelDiscovery"]) {
        (None, Value::Null) => {}
        (Some(md), Value::Object(_)) => {
            assert_eq!(md.url, expected["modelDiscovery"]["url"], "discovery.url ({label})");
            assert_eq!(
                to_json(&md.headers),
                expected["modelDiscovery"]["headers"],
                "discovery.headers ({label})"
            );
            assert_eq!(
                md.envelope.as_str(),
                expected["modelDiscovery"]["envelope"],
                "discovery.envelope ({label})"
            );
            assert_eq!(
                md.cache_ttl_hours,
                expected["modelDiscovery"]["cacheTtlHours"],
                "discovery.cacheTtlHours ({label})"
            );
            assert_eq!(
                to_json(&md.example_models),
                expected["modelDiscovery"]["exampleModels"],
                "discovery.exampleModels ({label})"
            );
        }
        (actual, wanted) => panic!(
            "{label}: modelDiscovery mismatch (actual present={}, expected={wanted})",
            actual.is_some()
        ),
    }
}

#[test]
fn shared_catalog_file_parses() {
    let catalog = parse_provider_catalog(CATALOG_JSON).expect("catalog must parse");
    assert_eq!(catalog.len(), 49);
    assert_eq!(catalog.iter().map(|p| p.endpoints.len()).sum::<usize>(), 337);
    assert_eq!(catalog[0].id, "aiberm");
    let ids: Vec<&str> = catalog.iter().map(|p| p.id.as_str()).collect();
    let builtin: Vec<&str> = providers().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, builtin);
}

#[test]
fn provider_configs_decode_defaults_and_localized_fallbacks() {
    let fx = fixture();
    let configs = fx["providerConfigs"].as_object().expect("providerConfigs object");
    let expectations = fx["providerExpectations"].as_object().unwrap();
    for (name, raw) in configs {
        let expected = &expectations[name.as_str()];
        let parsed = parse_provider_config(&serde_json::to_string(raw).unwrap())
            .unwrap_or_else(|e| panic!("provider {name}: {e}"));
        let from_string = parse_provider_config(&raw.to_string()).unwrap();
        assert_eq!(parsed, from_string, "provider {name}: json string vs value");
        assert_eq!(
            to_json(&parsed.display_name),
            expected["displayName"],
            "display_name ({name})"
        );
        assert_eq!(to_json(&parsed.description), expected["description"], "description ({name})");
        assert_eq!(parsed.compatibility, expected["compatibility"], "compatibility ({name})");
        assert_eq!(parsed.category, expected["category"], "category ({name})");
        assert_eq!(
            parsed.auth.auth_type.as_str(),
            expected["auth"]["type"],
            "auth.type ({name})"
        );
        assert_eq!(
            parsed.auth.header_name,
            expected["auth"]["headerName"],
            "auth.header_name ({name})"
        );
        assert_eq!(
            to_json(&parsed.auth.header_format),
            expected["auth"]["headerFormat"],
            "auth.header_format ({name})"
        );
        let md = &parsed.model_discovery;
        let actual_md = json!({
            "enabled": md.enabled,
            "path": md.path,
            "url": md.url,
            "cacheTtlHours": md.cache_ttl_hours,
            "exampleModels": md.example_models,
            "envelope": md.envelope.map(|e| e.as_str()),
        });
        assert_eq!(actual_md, expected["modelDiscovery"], "modelDiscovery ({name})");
        match (&parsed.balance_discovery, &expected["balanceDiscovery"]) {
            (None, Value::Null) => {}
            (Some(balance), wanted) if !wanted.is_null() => {
                let actual = json!({
                    "enabled": balance.enabled,
                    "url": balance.url,
                    "method": balance.method,
                    "parser": balance.parser,
                    "cacheTtlMinutes": balance.cache_ttl_minutes,
                    "json": balance.json.as_ref().map(|spec| json!({
                        "remaining": spec.remaining,
                        "used": spec.used,
                        "available": spec.available,
                        "divisor": spec.divisor,
                        "unit": spec.unit,
                        "lowBelow": spec.low_below,
                    })),
                });
                assert_eq!(&actual, wanted, "balanceDiscovery ({name})");
            }
            (actual, wanted) => panic!("{name}: balanceDiscovery mismatch: {actual:?} vs {wanted}"),
        }
        if let Some(wanted) = expected.get("apiKeyUrl") {
            assert_eq!(to_json(&parsed.api_key_url), *wanted, "apiKeyUrl ({name})");
        }
        if let Some(wanted) = expected.get("compatibilityNotes") {
            assert_eq!(
                to_json(&parsed.compatibility_notes),
                *wanted,
                "compatibilityNotes ({name})"
            );
        }
        if let Some(wanted) = expected.get("exposeReasoning") {
            assert_eq!(to_json(&parsed.expose_reasoning), *wanted, "exposeReasoning ({name})");
            assert_eq!(
                to_json(&parsed.default_reasoning_effort),
                expected["defaultReasoningEffort"],
                "defaultReasoningEffort ({name})"
            );
            assert_eq!(
                to_json(&parsed.inject_missing_thinking_placeholder),
                expected["injectMissingThinkingPlaceholder"],
                "injectMissingThinkingPlaceholder ({name})"
            );
            assert_eq!(
                to_json(&parsed.server_tools),
                expected["serverTools"],
                "serverTools ({name})"
            );
            assert_eq!(
                to_json(&parsed.forward_headers),
                expected["forwardHeaders"],
                "forwardHeaders ({name})"
            );
        }
        if let Some(defaults) = expected.get("endpointDefaults") {
            assert_eq!(parsed.endpoints.len(), 1, "endpoints ({name})");
            let endpoint = &parsed.endpoints[0];
            assert_eq!(to_json(&endpoint.label), defaults["label"], "endpoint.label ({name})");
            assert_eq!(
                endpoint.protocol.as_str(),
                defaults["protocol"],
                "endpoint.protocol ({name})"
            );
            assert_eq!(
                endpoint.systemone_wire.as_str(),
                defaults["systemoneWire"],
                "endpoint.systemone_wire ({name})"
            );
            assert_eq!(
                to_json(&endpoint.description),
                defaults["description"],
                "endpoint.description ({name})"
            );
            assert_eq!(
                to_json(&endpoint.example_models),
                defaults["exampleModels"],
                "endpoint.example_models ({name})"
            );
            assert_eq!(
                to_json(&endpoint.headers),
                defaults["headers"],
                "endpoint.headers ({name})"
            );
        }
        if let Some(endpoints) = expected.get("endpoints") {
            let wanted = endpoints.as_array().expect("expected endpoints array");
            assert_eq!(parsed.endpoints.len(), wanted.len(), "endpoints ({name})");
            for (index, (actual, ep)) in parsed.endpoints.iter().zip(wanted.iter()).enumerate() {
                let label = format!("endpoint {index} ({name})");
                assert_eq!(actual.family.as_str(), ep["family"], "family {label}");
                assert_eq!(actual.transport.as_str(), ep["transport"], "transport {label}");
                assert_eq!(actual.messages_path, ep["path"], "path {label}");
                assert_eq!(actual.protocol.as_str(), ep["protocol"], "protocol {label}");
                assert_eq!(
                    to_json(&actual.api_style),
                    ep["apiStyle"],
                    "apiStyle {label}"
                );
                let auth_json = actual.auth.as_ref().map(|auth| {
                    json!({
                        "type": auth.auth_type.as_str(),
                        "headerName": auth.header_name,
                        "headerFormat": auth.header_format,
                    })
                });
                assert_eq!(
                    auth_json.unwrap_or(Value::Null),
                    ep["auth"],
                    "auth {label}"
                );
                assert_eq!(
                    to_json(&actual.source_url),
                    ep["sourceUrl"],
                    "sourceUrl {label}"
                );
                assert_eq!(
                    to_json(&actual.verified_at),
                    ep["verifiedAt"],
                    "verifiedAt {label}"
                );
                assert_eq!(
                    to_json(&actual.example_models),
                    ep["exampleModels"],
                    "exampleModels {label}"
                );
                assert_eq!(
                    to_json(&actual.headers),
                    ep["headers"],
                    "headers {label}"
                );
            }
        }
        if let Some(params) = expected.get("urlParams") {
            let wanted = params.as_array().unwrap();
            assert_eq!(parsed.url_params.len(), wanted.len(), "urlParams ({name})");
            for (actual, param) in parsed.url_params.iter().zip(wanted) {
                assert_eq!(actual.id, param["id"], "urlParam.id ({name})");
                assert_eq!(to_json(&actual.label), param["label"], "urlParam.label ({name})");
                assert_eq!(
                    to_json(&actual.placeholder),
                    param["placeholder"],
                    "urlParam.placeholder ({name})"
                );
                assert_eq!(actual.pattern, param["pattern"], "urlParam.pattern ({name})");
            }
        }
    }
}

#[test]
fn provider_catalog_fixture_parses_object_and_bare_array() {
    let fx = fixture();
    let doc = parse_provider_catalog(&fx["providerCatalog"].to_string()).unwrap();
    let ids: Vec<&str> = doc.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["minimal", "partial"]);
    assert_eq!(
        to_json(&doc[1].display_name),
        fx["providerExpectations"]["partial"]["displayName"]
    );
    let array: Vec<Value> = fx["providerConfigs"].as_object().unwrap().values().cloned().collect();
    let parsed = parse_provider_catalog(&Value::Array(array).to_string()).unwrap();
    let mut ids: Vec<&str> = parsed.iter().map(|p| p.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["acme", "minimal", "multifamily", "partial"]);
    expect_invalid_provider(
        parse_provider_catalog(r#"{"schema_version":true,"providers":[]}"#),
        "boolean schema_version",
    );
}

#[test]
fn invalid_provider_configs_are_rejected() {
    let fx = fixture();
    for case in fx["invalidProviderConfigs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let code = case["code"].as_str().unwrap();
        assert_eq!(code, "INVALID_PROVIDER");
        let raw = case["config"].to_string();
        expect_invalid_provider(parse_provider_config(&raw), name);
        expect_invalid_provider(parse_provider_config(&serde_json::to_string(&raw).unwrap()), name);
    }
    for raw in fx["invalidProviderJson"].as_array().unwrap() {
        expect_invalid_provider(parse_provider_config(raw.as_str().unwrap()), raw.as_str().unwrap());
    }
}

#[test]
fn invalid_catalog_configs_are_rejected() {
    let fx = fixture();
    for case in fx["invalidCatalogConfigs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["code"], "INVALID_PROVIDER");
        expect_invalid_provider(parse_provider_catalog(&case["config"].to_string()), name);
    }
    for raw in fx["invalidCatalogJson"].as_array().unwrap() {
        expect_invalid_provider(parse_provider_catalog(raw.as_str().unwrap()), raw.as_str().unwrap());
    }
}

#[test]
fn connection_configs_resolve_builtin_and_inline_providers() {
    let fx = fixture();
    for case in fx["connectionConfigs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let raw = case["config"].to_string();
        let config = parse_connection_config(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        match (&config.provider, &case["config"]["provider"]) {
            (ConnectionProvider::Id(id), Value::String(expected)) => {
                assert_eq!(id, expected, "{name}: provider id");
            }
            (ConnectionProvider::Provider(provider), Value::Object(expected)) => {
                assert_eq!(provider.id, expected["id"].as_str().unwrap(), "{name}: inline id");
            }
            _ => panic!("{name}: unexpected provider shape"),
        }
        assert_eq!(config.api_key, case["config"]["api_key"].as_str().unwrap(), "{name}");
        let conn = resolve_connection_from_config(&config)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_connection(&conn, &case["expect"], name);
    }
}

#[test]
fn connection_config_errors_match_fixture_codes() {
    let fx = fixture();
    for case in fx["connectionErrors"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let raw = case["config"].to_string();
        let config = parse_connection_config(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        let err = resolve_connection_from_config(&config)
            .expect_err(&format!("{name}: resolution should fail"));
        assert_eq!(err.code.as_str(), case["code"].as_str().unwrap(), "{name}");
        assert!(!err.message.is_empty(), "{name}");
    }
}

#[test]
fn invalid_connection_configs_are_rejected() {
    let fx = fixture();
    for case in fx["invalidConnectionConfigs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["code"], "INVALID_PROVIDER");
        expect_invalid_provider(parse_connection_config(&case["config"].to_string()), name);
    }
    for raw in fx["invalidConnectionJson"].as_array().unwrap() {
        expect_invalid_provider(parse_connection_config(raw.as_str().unwrap()), raw.as_str().unwrap());
    }
}

#[cfg(feature = "http")]
#[test]
fn list_models_from_config_fixture() {
    let fx = fixture();
    let ml = &fx["modelList"];
    let expected_url = ml["expectedUrl"].as_str().unwrap();
    let expected_headers: routerplus::HeaderMap =
        serde_json::from_value(ml["expectedHeaders"].clone()).unwrap();
    let expected_ids: Vec<String> =
        serde_json::from_value(ml["expectedIds"].clone()).unwrap();
    for (label, key) in [("with model", "config"), ("without model", "configWithoutModel")] {
        let config = parse_connection_config(&ml[key].to_string()).unwrap();
        let response = ml["response"].clone();
        let mut called = false;
        let models = list_models_from_config_with(&config, |url, headers| {
            called = true;
            assert_eq!(url, expected_url, "{label}");
            assert_eq!(headers, &expected_headers, "{label}");
            Ok(response.to_string())
        })
        .unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(called, "{label}");
        let ids: Vec<String> = models.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, expected_ids, "{label}");
    }
    // Export check for the network-backed helper (not invoked in tests).
    let _network: fn(&ConnectionConfig) -> Result<Vec<routerplus::ModelInfo>, ModelConfigError> =
        list_models_from_config;
}

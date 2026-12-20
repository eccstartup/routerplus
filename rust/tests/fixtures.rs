//! Cross-language parity tests driven by `testdata/cases.json`.

use routerplus::{
    connect, parse_models_response, ApiStyle, AuthType, EndpointProtocol, HeaderMap,
    ModelsEnvelopeKind, Params, ResolveOptions, SystemoneWire,
};
#[cfg(feature = "http")]
use routerplus::{list_models_with, ErrorCode};
use serde::Deserialize;

const CASES_JSON: &str = include_str!("../../testdata/cases.json");

#[derive(Deserialize)]
struct Fixtures {
    connections: Vec<ConnectionCase>,
    errors: Vec<ErrorCase>,
    #[serde(rename = "modelResponses")]
    model_responses: Vec<ModelResponseCase>,
    #[cfg(feature = "http")]
    #[serde(rename = "modelDiscoveryUnavailable")]
    model_discovery_unavailable: Vec<UnavailableCase>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    provider: String,
    api_key: String,
    endpoint: Option<String>,
    model: Option<String>,
    params: Option<Params>,
    extra_headers: Option<HeaderMap>,
}

impl RawOptions {
    fn to_options(&self) -> ResolveOptions {
        let mut options = ResolveOptions::new(self.api_key.clone());
        options.endpoint = self.endpoint.clone();
        options.model = self.model.clone();
        if let Some(params) = &self.params {
            options.params = params.clone();
        }
        if let Some(headers) = &self.extra_headers {
            options.extra_headers = headers.clone();
        }
        options
    }
}

#[derive(Deserialize)]
struct ConnectionCase {
    name: String,
    options: RawOptions,
    expect: ExpectedConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedConnection {
    provider_id: String,
    endpoint_id: String,
    auth_type: AuthType,
    api_style: ApiStyle,
    protocol: EndpointProtocol,
    systemone_wire: SystemoneWire,
    base_url: String,
    messages_path: String,
    url: String,
    headers: HeaderMap,
    model_discovery: Option<ExpectedDiscovery>,
    example_models: Vec<String>,
    expose_reasoning: bool,
    default_reasoning_effort: Option<String>,
    inject_missing_thinking_placeholder: bool,
    server_tools: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedDiscovery {
    url: String,
    headers: HeaderMap,
    envelope: ModelsEnvelopeKind,
    cache_ttl_hours: u32,
    example_models: Vec<String>,
}

#[derive(Deserialize)]
struct ErrorCase {
    name: String,
    options: RawOptions,
    code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelResponseCase {
    name: String,
    envelope: ModelsEnvelopeKind,
    body: String,
    expect: Option<Vec<ExpectedModel>>,
    error_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedModel {
    id: String,
    display_name: Option<String>,
}

#[cfg(feature = "http")]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnavailableCase {
    provider: String,
    endpoint: Option<String>,
    api_key: String,
}

fn fixtures() -> Fixtures {
    serde_json::from_str(CASES_JSON).expect("testdata/cases.json must parse")
}

#[test]
fn connection_fixtures() {
    let fixtures = fixtures();
    assert!(!fixtures.connections.is_empty());
    for case in &fixtures.connections {
        let conn = connect(&case.options.provider, &case.options.to_options())
            .unwrap_or_else(|e| panic!("case {:?}: {e}", case.name));
        let e = &case.expect;
        let ctx = &case.name;
        assert_eq!(conn.provider_id, e.provider_id, "providerId ({ctx})");
        assert_eq!(conn.endpoint_id, e.endpoint_id, "endpointId ({ctx})");
        assert_eq!(conn.auth_type, e.auth_type, "authType ({ctx})");
        assert_eq!(conn.api_style, e.api_style, "apiStyle ({ctx})");
        assert_eq!(conn.protocol, e.protocol, "protocol ({ctx})");
        assert_eq!(conn.systemone_wire, e.systemone_wire, "systemoneWire ({ctx})");
        assert_eq!(conn.base_url, e.base_url, "baseUrl ({ctx})");
        assert_eq!(conn.messages_path, e.messages_path, "messagesPath ({ctx})");
        assert_eq!(conn.url, e.url, "url ({ctx})");
        assert_eq!(conn.headers, e.headers, "headers ({ctx})");
        assert_eq!(conn.example_models, e.example_models, "exampleModels ({ctx})");
        assert_eq!(conn.expose_reasoning, e.expose_reasoning, "exposeReasoning ({ctx})");
        assert_eq!(
            conn.default_reasoning_effort, e.default_reasoning_effort,
            "defaultReasoningEffort ({ctx})"
        );
        assert_eq!(
            conn.inject_missing_thinking_placeholder, e.inject_missing_thinking_placeholder,
            "injectMissingThinkingPlaceholder ({ctx})"
        );
        assert_eq!(conn.server_tools, e.server_tools, "serverTools ({ctx})");

        match (&conn.model_discovery, &e.model_discovery) {
            (None, None) => {}
            (Some(md), Some(exp)) => {
                assert_eq!(md.url, exp.url, "modelDiscovery.url ({ctx})");
                assert_eq!(md.headers, exp.headers, "modelDiscovery.headers ({ctx})");
                assert_eq!(md.envelope, exp.envelope, "modelDiscovery.envelope ({ctx})");
                assert_eq!(
                    md.cache_ttl_hours, exp.cache_ttl_hours,
                    "modelDiscovery.cacheTtlHours ({ctx})"
                );
                assert_eq!(
                    md.example_models, exp.example_models,
                    "modelDiscovery.exampleModels ({ctx})"
                );
            }
            (actual, expected) => panic!(
                "modelDiscovery mismatch ({ctx}): actual present={}, expected present={}",
                actual.is_some(),
                expected.is_some()
            ),
        }
    }
}

#[test]
fn error_fixtures() {
    for case in fixtures().errors {
        let err = connect(&case.options.provider, &case.options.to_options())
            .expect_err(&format!("case {:?} should fail", case.name));
        assert_eq!(err.code.as_str(), case.code, "case {:?}", case.name);
        assert!(!err.message.is_empty(), "case {:?}", case.name);
        // The wire string round-trips through ErrorCode::as_str.
        assert_eq!(err.code.as_str(), err.code.to_string());
    }
}

#[test]
fn model_response_fixtures() {
    for case in fixtures().model_responses {
        let result = parse_models_response(&case.body, case.envelope);
        match (&case.expect, &case.error_code) {
            (Some(expected), _) => {
                let models = result.unwrap_or_else(|e| panic!("case {:?}: {e}", case.name));
                let actual: Vec<(String, Option<String>)> = models
                    .into_iter()
                    .map(|m| (m.id, m.display_name))
                    .collect();
                let wanted: Vec<(String, Option<String>)> = expected
                    .iter()
                    .map(|m| (m.id.clone(), m.display_name.clone()))
                    .collect();
                assert_eq!(actual, wanted, "case {:?}", case.name);
            }
            (None, Some(code)) => {
                let err = result.expect_err(&format!("case {:?} should fail", case.name));
                assert_eq!(err.code.as_str(), code.as_str(), "case {:?}", case.name);
            }
            (None, None) => panic!("case {:?} has neither expect nor errorCode", case.name),
        }
    }
}

#[cfg(feature = "http")]
#[test]
fn model_discovery_unavailable_fixtures() {
    for case in fixtures().model_discovery_unavailable {
        let options = ResolveOptions {
            api_key: case.api_key.clone(),
            endpoint: case.endpoint.clone(),
            ..ResolveOptions::default()
        };
        let mut called = false;
        let result = list_models_with(&case.provider, &options, |_url, _headers| {
            called = true;
            Ok(String::new())
        });
        assert!(!called, "fetch must not be called for {:?}", case.provider);
        let err = result.expect_err("discovery should be unavailable");
        assert_eq!(err.code, ErrorCode::ModelDiscoveryUnavailable);
    }
}

//! Fixture-driven and edge-case tests for the unified model-call layer.

use std::cell::RefCell;
use std::collections::BTreeMap;

use routerplus::{
    call_model_from_config_json_with, call_model_from_config_with, call_model_with,
    call_system_one_from_config_with, call_system_one_text_with, call_system_one_with,
    chat_request_to_value, chat_response_to_value, create_chat_stream_decoder, parse_chat_request,
    parse_chat_request_value, parse_chat_response, parse_protocol_response,
    parse_protocol_response_text, prepare_chat_request, resolve_connection_from_config,
    stream_event_to_value, stream_model_events_from_config_with, stream_model_events_with,
    stream_model_with_config, ChatMessage, ChatRequest, ConnectionConfig, ContentBlock, ErrorCode,
    HeaderMap, HttpRequest, HttpResponse, MessageContent, ModelConfigError, StreamEvent,
};
use serde_json::{json, Value};

const FIXTURE_JSON: &str = include_str!("../../testdata/call-cases.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE_JSON).expect("call fixture parses")
}

fn config_from(value: &Value) -> ConnectionConfig {
    serde_json::from_value::<ConnectionConfig>(value.clone()).expect("config deserializes")
}

fn connection_from(value: &Value) -> routerplus::Connection {
    resolve_connection_from_config(&config_from(value)).expect("connection resolves")
}

fn lower_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .map(|(key, value)| (key.to_lowercase(), value.clone()))
        .collect()
}

fn lower_value_headers(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .expect("headers object")
        .iter()
        .map(|(key, value)| {
            (
                key.to_lowercase(),
                value.as_str().expect("header string").to_string(),
            )
        })
        .collect()
}

fn body_text(body: &Value) -> String {
    match body {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn json_response(status: u16, body: &Value) -> HttpResponse {
    let mut headers = HeaderMap::new();
    headers.insert("content-type".into(), "application/json".into());
    HttpResponse::new(status, &body_text(body)).with_headers(headers)
}

fn chunked_response(chunks: Vec<Vec<u8>>) -> HttpResponse {
    let mut headers = HeaderMap::new();
    headers.insert("content-type".into(), "text/event-stream".into());
    HttpResponse::chunks(200, chunks).with_headers(headers)
}

fn capturing<'a, F>(
    requests: &'a RefCell<Vec<HttpRequest>>,
    responder: F,
) -> impl Fn(&HttpRequest) -> Result<HttpResponse, ModelConfigError> + 'a
where
    F: Fn(&HttpRequest) -> HttpResponse + 'a,
{
    move |request: &HttpRequest| {
        requests.borrow_mut().push(request.clone());
        Ok(responder(request))
    }
}

fn hex_decode(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn fixture_chunks(case: &Value) -> Vec<Vec<u8>> {
    if let Some(chunks) = case.get("chunks_hex").and_then(Value::as_array) {
        if !chunks.is_empty() {
            return chunks
                .iter()
                .map(|chunk| hex_decode(chunk.as_str().unwrap()))
                .collect();
        }
    }
    case.get("chunks")
        .and_then(Value::as_array)
        .map(|chunks| {
            chunks
                .iter()
                .map(|chunk| chunk.as_str().unwrap().as_bytes().to_vec())
                .collect()
        })
        .unwrap_or_default()
}

fn find_case<'a>(cases: &'a [Value], name: &str) -> &'a Value {
    cases
        .iter()
        .find(|case| case["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("fixture case {name} exists"))
}

fn collect_decoder_events(
    config: &Value,
    chunks: &[Vec<u8>],
) -> Result<Vec<Value>, ModelConfigError> {
    let connection = connection_from(config);
    let mut decoder = create_chat_stream_decoder(&connection, None)?;
    let mut events = Vec::new();
    for chunk in chunks {
        events.extend(decoder.push(chunk)?);
    }
    events.extend(decoder.finish()?);
    Ok(events.iter().map(stream_event_to_value).collect())
}

// ---------------------------------------------------------------------------
// Fixture: request preparation
// ---------------------------------------------------------------------------

#[test]
fn prepare_fixtures() {
    let data = fixture();
    for case in data["prepare"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let request = parse_chat_request_value(&case["request"])
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let stream = case["stream"].as_bool().unwrap();
        let prepared = prepare_chat_request(&connection, &request, stream)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let expected = &case["expected"];
        assert_eq!(prepared.method, "POST", "{name}");
        assert_eq!(prepared.url, expected["url"].as_str().unwrap(), "{name}");
        assert_eq!(
            lower_headers(&prepared.headers),
            lower_value_headers(&expected["headers"]),
            "{name}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&prepared.body).unwrap(),
            expected["body"],
            "{name}"
        );
        assert_eq!(prepared.body_json, expected["body"], "{name}");
        assert_eq!(
            prepared.upstream_stream,
            expected["upstream_stream"].as_bool().unwrap(),
            "{name}"
        );
        assert_eq!(
            prepared.api_style.as_str(),
            expected["api_style"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(prepared.model, expected["model"].as_str().unwrap(), "{name}");
        assert_eq!(
            parse_chat_request(&case["request"].to_string()).unwrap(),
            request,
            "{name}"
        );
    }
}

// ---------------------------------------------------------------------------
// Fixture: non-streaming responses
// ---------------------------------------------------------------------------

#[test]
fn response_fixtures() {
    let data = fixture();
    for case in data["responses"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let response =
            parse_chat_response(&connection, &case["body"]).unwrap_or_else(|err| panic!("{name}: {err}"));
        let mut actual = chat_response_to_value(&response);
        assert_eq!(actual["raw"], case["body"], "{name}");
        actual.as_object_mut().unwrap().remove("raw");
        assert_eq!(actual, case["expected"], "{name}");
    }
}

#[test]
fn response_fixture_from_json_string() {
    let data = fixture();
    for case in data["responses"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let from_object =
            chat_response_to_value(&parse_chat_response(&connection, &case["body"]).unwrap());
        let from_string = chat_response_to_value(
            &parse_protocol_response_text(&connection, &case["body"].to_string())
                .unwrap_or_else(|err| panic!("{name}: {err}")),
        );
        assert_eq!(from_string, from_object, "{name}");
    }
}

// ---------------------------------------------------------------------------
// Fixture: streaming
// ---------------------------------------------------------------------------

#[test]
fn stream_fixtures() {
    let data = fixture();
    for case in data["streams"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let events = collect_decoder_events(&case["config"], &fixture_chunks(case))
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(Value::Array(events), case["expected_events"], "{name}");
    }
}

#[test]
fn stream_fixture_byte_by_byte() {
    let data = fixture();
    for case in data["streams"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let mut decoder = create_chat_stream_decoder(&connection, None).unwrap();
        let data_bytes: Vec<u8> = fixture_chunks(case).concat();
        let mut events: Vec<StreamEvent> = Vec::new();
        for byte in &data_bytes {
            events.extend(
                decoder
                    .push(std::slice::from_ref(byte))
                    .unwrap_or_else(|err| panic!("{name}: {err}")),
            );
        }
        events
            .extend(decoder.finish().unwrap_or_else(|err| panic!("{name}: {err}")));
        let values: Vec<Value> = events.iter().map(stream_event_to_value).collect();
        assert_eq!(Value::Array(values), case["expected_events"], "{name}");
    }
}

// ---------------------------------------------------------------------------
// Fixture: System One
// ---------------------------------------------------------------------------

#[test]
fn systemone_fixtures() {
    let data = fixture();
    for case in data["systemone"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let status = case["status"].as_u64().unwrap() as u16;
        let response_body = &case["response_body"];
        let requests = RefCell::new(Vec::new());
        let transport = capturing(&requests, |_| json_response(status, response_body));
        let result = call_system_one_with(&connection, &case["body"], &transport)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let sent = requests.borrow();
        assert_eq!(sent.len(), 1, "{name}");
        let sent = &sent[0];
        let expected = &case["expected"];
        assert_eq!(sent.method, "POST", "{name}");
        assert_eq!(sent.url, expected["url"].as_str().unwrap(), "{name}");
        assert_eq!(
            lower_headers(&sent.headers),
            lower_value_headers(&expected["headers"]),
            "{name}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&sent.body).unwrap(),
            expected["body"],
            "{name}"
        );
        assert_eq!(result, expected["result"], "{name}");
    }
}

#[test]
fn systemone_error_fixtures() {
    let data = fixture();
    for case in data["systemone_errors"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let connection = connection_from(&case["config"]);
        let status = case["status"].as_u64().unwrap() as u16;
        let response_body = &case["response_body"];
        let requests = RefCell::new(Vec::new());
        let transport = capturing(&requests, |_| json_response(status, response_body));
        let error = call_system_one_with(&connection, &case["body"], &transport)
            .expect_err(name);
        assert_eq!(
            error.code.as_str(),
            case["expected_code"].as_str().unwrap(),
            "{name}: {}",
            error.message
        );
    }
}

// ---------------------------------------------------------------------------
// High-level calls with injected transports
// ---------------------------------------------------------------------------

#[test]
fn call_model_returns_canonical_response_and_sends_prepared_request() {
    let data = fixture();
    let response_case = &data["responses"][0];
    let connection = connection_from(&response_case["config"]);
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let expected = prepare_chat_request(&connection, &request, false).unwrap();
    let requests = RefCell::new(Vec::new());
    let response_body = &response_case["body"];
    let transport = capturing(&requests, |_| json_response(200, response_body));
    let response = call_model_with(&connection, &request, &transport).unwrap();
    let sent = requests.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, expected.url);
    assert_eq!(sent[0].headers, expected.headers);
    assert_eq!(sent[0].body, expected.body);
    let mut actual = chat_response_to_value(&response);
    assert_eq!(actual["raw"], response_case["body"]);
    actual.as_object_mut().unwrap().remove("raw");
    assert_eq!(actual, response_case["expected"]);
}

#[test]
fn call_model_consumes_forced_upstream_streams() {
    let data = fixture();
    let streams = data["streams"].as_array().unwrap();
    let prepares = data["prepare"].as_array().unwrap();
    let pairs = [
        ("openai_codex_basic", "openai_responses_sse", "openai_responses"),
        ("google_ai_studio_basic", "gemini_sse", "gemini_generate_content"),
        (
            "google_gemini_interactions_basic",
            "gemini_interactions_sse",
            "gemini_interactions",
        ),
        ("kiro_basic", "kiro_eventstream", "kiro_codewhisperer"),
    ];
    for (prepare_name, stream_name, api_style) in pairs {
        let prepare_case = find_case(prepares, prepare_name);
        let stream_case = find_case(streams, stream_name);
        let connection = connection_from(&prepare_case["config"]);
        let request = parse_chat_request_value(&prepare_case["request"]).unwrap();
        let prepared = prepare_chat_request(&connection, &request, false).unwrap();
        assert!(prepared.upstream_stream, "{prepare_name}");
        assert_eq!(prepared.api_style.as_str(), api_style, "{prepare_name}");
        let chunks = fixture_chunks(stream_case);
        let chunks_for_transport = chunks.clone();
        let requests = RefCell::new(Vec::new());
        let transport = capturing(&requests, move |_| {
            chunked_response(chunks_for_transport.clone())
        });
        let response = call_model_with(&connection, &request, &transport)
            .unwrap_or_else(|err| panic!("{prepare_name}: {err}"));
        assert!(response.raw.is_none(), "{prepare_name}");
        let mut decoder = create_chat_stream_decoder(&connection, Some(&prepared.model)).unwrap();
        let mut expected_events: Vec<StreamEvent> = Vec::new();
        for chunk in &chunks {
            expected_events.extend(decoder.push(chunk).unwrap());
        }
        expected_events.extend(decoder.finish().unwrap());
        let done = expected_events.last().expect("done event");
        let done_value = stream_event_to_value(done);
        assert_eq!(chat_response_to_value(&response), done_value["response"]);
    }
}

#[test]
fn stream_model_yields_same_events_as_decoder() {
    let data = fixture();
    for stream_case in data["streams"].as_array().unwrap() {
        let name = stream_case["name"].as_str().unwrap();
        let connection = connection_from(&stream_case["config"]);
        let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
        let chunks = fixture_chunks(stream_case);
        let chunks_for_transport = chunks.clone();
        let requests = RefCell::new(Vec::new());
        let transport = capturing(&requests, move |_| {
            chunked_response(chunks_for_transport.clone())
        });
        let events = stream_model_events_with(&connection, &request, &transport)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(requests.borrow().len(), 1, "{name}");
        let values: Vec<Value> = events.iter().map(stream_event_to_value).collect();
        assert_eq!(Value::Array(values), stream_case["expected_events"], "{name}");
    }
}

#[test]
fn stream_model_sends_stream_true_and_emits_events() {
    let data = fixture();
    let stream_case = &data["streams"][0];
    let connection = connection_from(&stream_case["config"]);
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let prepared = prepare_chat_request(&connection, &request, true).unwrap();
    let chunks = fixture_chunks(stream_case);
    let chunks_for_transport = chunks.clone();
    let requests = RefCell::new(Vec::new());
    let transport = capturing(&requests, move |_| {
        chunked_response(chunks_for_transport.clone())
    });
    let events = stream_model_events_with(&connection, &request, &transport).unwrap();
    {
        let sent = requests.borrow();
        assert_eq!(sent[0].body, prepared.body);
        assert_eq!(
            lower_headers(&sent[0].headers).get("accept").map(String::as_str),
            Some("text/event-stream")
        );
    }
    let values: Vec<Value> = events.iter().map(stream_event_to_value).collect();
    assert_eq!(Value::Array(values), stream_case["expected_events"]);
}

#[test]
fn stream_model_callback_receives_events_in_order() {
    let data = fixture();
    let stream_case = &data["streams"][0];
    let connection = connection_from(&stream_case["config"]);
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let chunks = fixture_chunks(stream_case);
    let chunks_for_transport = chunks.clone();
    let requests = RefCell::new(Vec::new());
    let transport = capturing(&requests, move |_| {
        chunked_response(chunks_for_transport.clone())
    });
    let events = RefCell::new(Vec::new());
    stream_model_with_config(
        &config_from(&stream_case["config"]),
        &request,
        &transport,
        |event| events.borrow_mut().push(event),
    )
    .unwrap();
    let events = events.into_inner();
    let values: Vec<Value> = events.iter().map(stream_event_to_value).collect();
    assert_eq!(Value::Array(values), stream_case["expected_events"]);
    let _ = connection;
}

#[test]
fn non_2xx_responses_raise_http_error_with_upstream_detail() {
    let data = fixture();
    let connection = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
        "model": "claude-sonnet-4-5",
    }));
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let error_body = json!({
        "type": "error",
        "error": {"type": "invalid_request_error", "message": "Bad things"}
    });
    let body_for_transport = error_body.clone();
    let requests = RefCell::new(Vec::new());
    let transport = capturing(&requests, move |_| {
        json_response(400, &body_for_transport)
    });
    let error = call_model_with(&connection, &request, &transport).unwrap_err();
    assert_eq!(error.code, ErrorCode::HttpError);
    assert!(error.message.contains("HTTP 400"), "{}", error.message);
    assert!(error.message.contains("Bad things"), "{}", error.message);

    let stream_error = stream_model_events_with(&connection, &request, &transport).unwrap_err();
    assert_eq!(stream_error.code, ErrorCode::HttpError);
}

#[test]
fn transport_failures_and_invalid_json_map_to_stable_codes() {
    let data = fixture();
    let connection = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
        "model": "claude-sonnet-4-5",
    }));
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();

    let failing = |_request: &HttpRequest| -> Result<HttpResponse, ModelConfigError> {
        Err(ModelConfigError::http_error(
            "HTTP request failed: connection reset",
        ))
    };
    let error = call_model_with(&connection, &request, &failing).unwrap_err();
    assert_eq!(error.code, ErrorCode::HttpError);
    assert!(error.message.contains("connection reset"));

    let bad_json_body = json!("{not json");
    let bad_json_requests = RefCell::new(Vec::new());
    let bad_json = capturing(&bad_json_requests, move |_| {
        json_response(200, &bad_json_body)
    });
    let error = call_model_with(&connection, &request, &bad_json).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);

    let error = parse_protocol_response(&connection, &json!("not json")).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);

    let error = parse_protocol_response_text(&connection, "not json").unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);
}

// ---------------------------------------------------------------------------
// Validation and error handling
// ---------------------------------------------------------------------------

#[test]
fn missing_model_invalid_requests_and_style_mismatches() {
    let data = fixture();
    let connection = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
    }));
    assert!(connection.model.is_none());
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let error = prepare_chat_request(&connection, &request, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::MissingModel);

    let error = parse_chat_request(r#"{"messages": []}"#).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let error = parse_chat_request_value(&json!({
        "messages": [{"role": "user", "content": [{"type": "nope"}]}]
    }))
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let error = parse_chat_request_value(&json!({
        "messages": [{"role": "user", "content": "hi"}],
        "tool_choice": "sometimes"
    }))
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let with_model = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
        "model": "claude-sonnet-4-5",
    }));
    let native_invalid = ChatRequest {
        messages: vec![ChatMessage {
            role: "system".into(),
            content: MessageContent::Text("hi".into()),
        }],
        ..ChatRequest::default()
    };
    let error = prepare_chat_request(&with_model, &native_invalid, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let image_without_source = ChatRequest {
        messages: vec![ChatMessage {
            role: "user".into(),
            content: MessageContent::Blocks(vec![ContentBlock::Image {
                url: None,
                media_type: None,
                data: None,
            }]),
        }],
        ..ChatRequest::default()
    };
    let error = prepare_chat_request(&with_model, &image_without_source, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let system_one = connection_from(&json!({
        "provider": "typesafe",
        "api_key": "ts-key",
        "model": "jev-latest",
    }));
    let error = prepare_chat_request(&system_one, &request, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedApiStyle);

    let error = match create_chat_stream_decoder(&system_one, None) {
        Err(error) => error,
        Ok(_) => panic!("decoder must not be created for System One"),
    };
    assert_eq!(error.code, ErrorCode::UnsupportedApiStyle);

    let no_send = |_request: &HttpRequest| -> Result<HttpResponse, ModelConfigError> {
        panic!("transport must not be called")
    };
    let error = call_system_one_with(
        &with_model,
        &json!({"model": "claude-sonnet-4-5", "query": "x"}),
        &no_send,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedApiStyle);
}

#[test]
fn native_request_validation_rejects_malformed_values() {
    let connection = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
        "model": "claude-sonnet-4-5",
    }));
    let error = parse_chat_request_value(&json!({"messages": []})).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);
    let error = prepare_chat_request(&connection, &ChatRequest::default(), false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let mut invalid_tokens = ChatRequest {
        messages: vec![ChatMessage {
            role: "user".into(),
            content: MessageContent::Text("hi".into()),
        }],
        max_tokens: Some(serde_json::Number::from(0)),
        ..ChatRequest::default()
    };
    let error = prepare_chat_request(&connection, &invalid_tokens, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    invalid_tokens.max_tokens = Some(serde_json::Number::from(64));
    invalid_tokens.reasoning_effort = Some("extreme".into());
    let error = prepare_chat_request(&connection, &invalid_tokens, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let mut with_choice = invalid_tokens.clone();
    with_choice.reasoning_effort = None;
    with_choice.tool_choice = Some(routerplus::ToolChoice::Tool {
        name: String::new(),
    });
    let error = prepare_chat_request(&connection, &with_choice, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let request = parse_chat_request_value(&json!({
        "messages": [{"role": "user", "content": "Hi"}],
        "tools": [{"name": ""}]
    }))
    .unwrap_err();
    assert_eq!(request.code, ErrorCode::InvalidParam);
}

#[test]
fn systemone_request_validation_covers_bad_bodies_and_model_selection() {
    let connection = connection_from(&json!({
        "provider": "typesafe",
        "api_key": "ts-key",
        "model": "jev-latest",
    }));
    let no_send = |_request: &HttpRequest| -> Result<HttpResponse, ModelConfigError> {
        panic!("transport must not be called")
    };
    for body in [json!("not-json"), json!([]), json!({"model": 5})] {
        let error = call_system_one_with(&connection, &body, &no_send).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidParam, "body={body}");
    }
    let error = call_system_one_text_with(&connection, "not-json", &no_send).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let requests = RefCell::new(Vec::new());
    let transport = capturing(&requests, |_| json_response(200, &json!({"ok": true})));
    let result = call_system_one_text_with(
        &connection,
        &json!({"query": "hello"}).to_string(),
        &transport,
    )
    .unwrap();
    assert_eq!(result, json!({"ok": true}));
    assert_eq!(requests.borrow().len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&requests.borrow()[0].body).unwrap(),
        json!({"query": "hello", "model": "jev-latest"})
    );

    let no_model = connection_from(&json!({
        "provider": "typesafe",
        "api_key": "ts-key",
    }));
    let error =
        call_system_one_with(&no_model, &json!({"query": "hello"}), &transport).unwrap_err();
    assert_eq!(error.code, ErrorCode::MissingModel);

    let from_body = call_system_one_with(
        &no_model,
        &json!({"model": "jev-latest", "query": "hello"}),
        &transport,
    )
    .unwrap();
    assert_eq!(from_body, json!({"ok": true}));
}

// ---------------------------------------------------------------------------
// Protocol edge cases
// ---------------------------------------------------------------------------

#[test]
fn chat_completions_cloudflare_host_uses_empty_string_content() {
    let cloudflare = connection_from(&json!({
        "provider": "cloudflare",
        "api_key": "cf-key",
        "model": "@cf/meta/llama-3.1-8b-instruct",
        "params": {"account_id": "0123456789abcdef0123456789abcdef"},
    }));
    let request = parse_chat_request_value(&json!({
        "messages": [
            {"role": "user", "content": "Weather?"},
            {
                "role": "assistant",
                "content": [
                    {
                        "type": "tool_use",
                        "id": "toolu_1",
                        "name": "get_weather",
                        "input": {"city": "Paris"},
                    }
                ],
            },
        ]
    }))
    .unwrap();
    let cloudflare_prepared = prepare_chat_request(&cloudflare, &request, false).unwrap();
    let cloudflare_messages = &cloudflare_prepared.body_json["messages"];
    assert_eq!(cloudflare_messages[1]["role"], "assistant");
    assert_eq!(cloudflare_messages[1]["content"], "");

    let mut non_cloudflare = cloudflare.clone();
    non_cloudflare.base_url_template = "https://example.com".into();
    non_cloudflare.base_url = "https://example.com".into();
    let other_prepared = prepare_chat_request(&non_cloudflare, &request, false).unwrap();
    let other_messages = &other_prepared.body_json["messages"];
    assert_eq!(other_messages[1]["role"], "assistant");
    assert!(other_messages[1]["content"].is_null());
}

#[test]
fn chat_completions_reasoning_content_obeys_expose_reasoning() {
    let connection = connection_from(&json!({
        "provider": "cloudflare",
        "api_key": "cf-key",
        "model": "@cf/meta/llama-3.1-8b-instruct",
        "params": {"account_id": "0123456789abcdef0123456789abcdef"},
    }));
    let body = json!({
        "id": "chatcmpl-x",
        "model": "@cf/meta/llama-3.1-8b-instruct",
        "choices": [
            {
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "Answer",
                    "reasoning_content": "Hidden thoughts",
                    "tool_calls": [
                        {
                            "id": "call_1",
                            "type": "function",
                            "function": {
                                "name": "get_weather",
                                "arguments": "{\"city\":\"Paris\"}",
                            },
                        }
                    ],
                },
                "finish_reason": "tool_calls",
            }
        ],
        "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7},
    });
    let hidden = chat_response_to_value(&parse_chat_response(&connection, &body).unwrap());
    assert_eq!(
        hidden["content"],
        json!([
            {"type": "text", "text": "Answer"},
            {
                "type": "tool_use",
                "id": "call_1",
                "name": "get_weather",
                "input": {"city": "Paris"},
            },
        ])
    );
    assert_eq!(hidden["stop_reason"], "tool_use");

    let mut exposed_connection = connection.clone();
    exposed_connection.expose_reasoning = true;
    let exposed =
        chat_response_to_value(&parse_chat_response(&exposed_connection, &body).unwrap());
    assert_eq!(
        exposed["content"],
        json!([
            {"type": "thinking", "thinking": "Hidden thoughts"},
            {"type": "text", "text": "Answer"},
            {
                "type": "tool_use",
                "id": "call_1",
                "name": "get_weather",
                "input": {"city": "Paris"},
            },
        ])
    );
}

#[test]
fn chat_completions_tool_choice_and_reasoning_effort_defaults() {
    let connection = connection_from(&json!({
        "provider": "openai",
        "api_key": "sk-openai-test",
        "model": "gpt-5.1",
    }));
    let mut chat_connection = connection_from(&json!({
        "provider": "cloudflare",
        "api_key": "cf-key",
        "model": "@cf/meta/llama-3.1-8b-instruct",
        "params": {"account_id": "0123456789abcdef0123456789abcdef"},
    }));
    chat_connection.default_reasoning_effort = Some("low".into());
    let request = parse_chat_request_value(&json!({
        "messages": [{"role": "user", "content": "Hi"}],
        "tools": [{"name": "ping"}],
        "tool_choice": {"type": "tool", "name": "ping"},
    }))
    .unwrap();
    let prepared = prepare_chat_request(&chat_connection, &request, false).unwrap();
    let body = &prepared.body_json;
    assert_eq!(
        body["tool_choice"],
        json!({"type": "function", "function": {"name": "ping"}})
    );
    assert_eq!(body["reasoning_effort"], "low");
    assert_eq!(
        body["tools"],
        json!([
            {
                "type": "function",
                "function": {
                    "name": "ping",
                    "parameters": {"type": "object", "properties": {}},
                },
            }
        ])
    );

    let fixture = fixture();
    let basic = parse_chat_request_value(&fixture["requests"]["basic"]).unwrap();
    let prepared = prepare_chat_request(&connection, &basic, false).unwrap();
    assert_eq!(prepared.api_style.as_str(), "openai_responses");

    let auto_request = parse_chat_request_value(&json!({
        "messages": [{"role": "user", "content": "Hi"}],
        "tool_choice": "required",
    }))
    .unwrap();
    let auto_prepared = prepare_chat_request(&chat_connection, &auto_request, false).unwrap();
    assert_eq!(auto_prepared.body_json["tool_choice"], "required");
}

#[test]
fn gemini_model_override_recomputes_url_and_rejects_unsafe_models() {
    let fixture = fixture();
    let connection = connection_from(&json!({
        "provider": "google_ai_studio",
        "api_key": "gemini-key",
        "model": "gemini-2.5-flash",
    }));
    let request = parse_chat_request_value(&fixture["requests"]["basic"]).unwrap();
    let mut override_request = request.clone();
    override_request.model = Some("gemini-2.0-flash".into());
    let prepared = prepare_chat_request(&connection, &override_request, false).unwrap();
    assert_eq!(
        prepared.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse"
    );

    let mut bad_request = request.clone();
    bad_request.model = Some("bad/model".into());
    let error = prepare_chat_request(&connection, &bad_request, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);
}

#[test]
fn gemini_skips_url_only_images_and_sanitizes_schema() {
    let connection = connection_from(&json!({
        "provider": "google_ai_studio",
        "api_key": "gemini-key",
        "model": "gemini-2.5-flash",
    }));
    let request = parse_chat_request_value(&json!({
        "messages": [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "Describe"},
                    {"type": "image", "url": "https://example.com/cat.png"},
                ],
            }
        ],
        "tools": [
            {
                "name": "pick",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "choice": {
                            "type": "string",
                            "enum": ["a", "b"],
                            "default": "a",
                        },
                        "count": {
                            "type": "integer",
                            "exclusiveMinimum": 0,
                            "exclusiveMaximum": 10,
                        },
                        "kind": {"const": "fixed"},
                        "nested": {
                            "type": "object",
                            "properties": {"flag": {"type": "boolean"}},
                            "additionalProperties": false,
                        },
                    },
                    "required": ["choice"],
                    "additionalProperties": false,
                    "$schema": "https://json-schema.org/draft/2020-12/schema",
                },
            }
        ],
        "tool_choice": {"type": "tool", "name": "pick"},
    }))
    .unwrap();
    let prepared = prepare_chat_request(&connection, &request, false).unwrap();
    let body = &prepared.body_json;
    assert_eq!(
        body["contents"],
        json!([{"role": "user", "parts": [{"text": "Describe"}]}])
    );
    let parameters = &body["tools"][0]["functionDeclarations"][0]["parameters"];
    assert_eq!(
        parameters,
        &json!({
            "type": "object",
            "properties": {
                "choice": {
                    "type": "string",
                    "enum": ["a", "b"],
                    "default": "a",
                },
                "count": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 9,
                },
                "kind": {"enum": ["fixed"]},
                "nested": {
                    "type": "object",
                    "properties": {"flag": {"type": "boolean"}},
                },
            },
            "required": ["choice"],
        })
    );
    assert_eq!(
        body["toolConfig"],
        json!({
            "functionCallingConfig": {
                "mode": "ANY",
                "allowedFunctionNames": ["pick"],
            }
        })
    );
}

#[test]
fn gemini_blocked_prompt_feedback_maps_to_content_filter() {
    let connection = connection_from(&json!({
        "provider": "google_ai_studio",
        "api_key": "gemini-key",
        "model": "gemini-2.5-flash",
    }));
    let response = parse_chat_response(
        &connection,
        &json!({
            "responseId": "resp_block",
            "modelVersion": "gemini-2.5-flash",
            "candidates": [],
            "promptFeedback": {"blockReason": "SAFETY"},
        }),
    )
    .unwrap();
    assert_eq!(response.stop_reason, "content_filter");
    assert!(response.content.is_empty());
}

#[test]
fn interactions_skips_images_and_ignores_tool_choice_and_stop() {
    let connection = connection_from(&json!({
        "provider": "google_gemini_interactions",
        "api_key": "gemini-interactions-key",
        "model": "gemini-2.5-flash",
    }));
    let request = parse_chat_request_value(&json!({
        "messages": [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "Look"},
                    {"type": "image", "url": "https://example.com/cat.png"},
                ],
            }
        ],
        "stop": ["STOP"],
        "tool_choice": "none",
        "tools": [{"name": "ping", "description": "Ping"}],
    }))
    .unwrap();
    let prepared = prepare_chat_request(&connection, &request, false).unwrap();
    let body = &prepared.body_json;
    assert_eq!(
        body["input"],
        json!([{"type": "user_input", "content": [{"type": "text", "text": "Look"}]}])
    );
    assert!(body.get("stop").is_none());
    assert!(body.get("tool_choice").is_none());
    assert_eq!(
        body["tools"],
        json!([
            {
                "type": "function",
                "name": "ping",
                "description": "Ping",
                "parameters": {"type": "object"},
            }
        ])
    );
}

#[test]
fn responses_reasoning_visibility_incomplete_status_and_tool_args() {
    let mut connection = connection_from(&json!({
        "provider": "openai",
        "api_key": "sk-openai-test",
        "model": "gpt-5.1",
    }));
    let body = json!({
        "id": "resp_x",
        "model": "gpt-5.1",
        "status": "incomplete",
        "incomplete_details": {"reason": "content_filter"},
        "output": [
            {
                "type": "reasoning",
                "summary": [{"type": "summary_text", "text": "Plan"}],
                "encrypted_content": "enc_x",
            },
            {
                "type": "message",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "Partial"}],
            },
            {
                "type": "function_call",
                "call_id": "call_x",
                "name": "get_weather",
                "arguments": "{\"city\":\"Paris\"}",
            },
        ],
        "usage": {
            "input_tokens": 10,
            "output_tokens": 5,
            "total_tokens": 15,
            "input_tokens_details": {"cached_tokens": 2},
            "output_tokens_details": {"reasoning_tokens": 3},
        },
    });
    connection.expose_reasoning = false;
    let hidden = chat_response_to_value(&parse_chat_response(&connection, &body).unwrap());
    assert_eq!(hidden["stop_reason"], "content_filter");
    assert_eq!(
        hidden["content"],
        json!([
            {"type": "text", "text": "Partial"},
            {
                "type": "tool_use",
                "id": "call_x",
                "name": "get_weather",
                "input": {"city": "Paris"},
            },
        ])
    );
    assert_eq!(
        hidden["usage"],
        json!({
            "input_tokens": 10,
            "output_tokens": 5,
            "total_tokens": 15,
            "cache_read_input_tokens": 2,
            "reasoning_tokens": 3,
        })
    );

    let mut exposed_connection = connection.clone();
    exposed_connection.expose_reasoning = true;
    let exposed =
        chat_response_to_value(&parse_chat_response(&exposed_connection, &body).unwrap());
    assert_eq!(
        exposed["content"][0],
        json!({"type": "thinking", "thinking": "Plan", "signature": "enc_x"})
    );

    let bad_args = json!({
        "id": "resp_bad",
        "model": "gpt-5.1",
        "status": "completed",
        "output": [
            {
                "type": "function_call",
                "call_id": "c",
                "name": "f",
                "arguments": "not-json",
            }
        ],
    });
    let error = parse_chat_response(&connection, &bad_args).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);
}

#[test]
fn anthropic_errors_and_default_max_tokens() {
    let connection = connection_from(&json!({
        "provider": "anthropic",
        "api_key": "sk-ant-test",
        "model": "claude-sonnet-4-5",
    }));
    let request =
        parse_chat_request_value(&json!({"messages": [{"role": "user", "content": "Hi"}]}))
            .unwrap();
    let prepared = prepare_chat_request(&connection, &request, false).unwrap();
    assert_eq!(prepared.body_json["max_tokens"], 1024);

    let error = parse_chat_response(
        &connection,
        &json!({
            "type": "error",
            "error": {"type": "overloaded_error", "message": "Overloaded"},
        }),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::HttpError);
    assert!(error.message.contains("Overloaded"));
}

#[test]
fn kiro_validation_image_placeholders_and_stream_corruption() {
    let connection = connection_from(&json!({
        "provider": "kiro",
        "api_key": "kiro-token",
        "model": "claude-sonnet-4-5",
    }));
    let request = parse_chat_request_value(&json!({
        "messages": [{"role": "assistant", "content": "Hello"}]
    }))
    .unwrap();
    let error = prepare_chat_request(&connection, &request, false).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidParam);

    let request = parse_chat_request_value(&json!({
        "messages": [
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "See this"},
                    {"type": "image", "url": "https://example.com/cat.png"},
                ],
            }
        ]
    }))
    .unwrap();
    let prepared = prepare_chat_request(&connection, &request, false).unwrap();
    let content = prepared.body_json["conversationState"]["currentMessage"]["userInputMessage"]
        ["content"]
        .as_str()
        .unwrap();
    assert!(
        content.contains("[image: https://example.com/cat.png]"),
        "content={content}"
    );

    let fixture = fixture();
    let stream_case = find_case(fixture["streams"].as_array().unwrap(), "kiro_eventstream");
    let chunks = fixture_chunks(stream_case);
    let first_frame = chunks[0].clone();
    let mut corrupted = first_frame.clone();
    let last = corrupted.len() - 1;
    corrupted[last] ^= 0xFF;
    let error = collect_decoder_events(&stream_case["config"], &[corrupted]).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);

    let truncated = first_frame[..first_frame.len() - 3].to_vec();
    let error = collect_decoder_events(&stream_case["config"], &[truncated]).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidResponse);
}

#[test]
fn from_config_helpers() {
    let data = fixture();
    let response_case = &data["responses"][0];
    let requests = RefCell::new(Vec::new());
    let response_body = &response_case["body"];
    let transport = capturing(&requests, |_| json_response(200, response_body));
    let config = config_from(&response_case["config"]);
    let request = parse_chat_request_value(&data["requests"]["basic"]).unwrap();
    let response = call_model_from_config_with(&config, &request, &transport).unwrap();
    let mut actual = chat_response_to_value(&response);
    actual.as_object_mut().unwrap().remove("raw");
    assert_eq!(actual, response_case["expected"]);
    assert_eq!(requests.borrow().len(), 1);

    let by_json = call_model_from_config_json_with(
        &config,
        &data["requests"]["basic"].to_string(),
        &transport,
    )
    .unwrap();
    let mut actual_by_json = chat_response_to_value(&by_json);
    actual_by_json.as_object_mut().unwrap().remove("raw");
    assert_eq!(actual_by_json, response_case["expected"]);

    let stream_case = &data["streams"][0];
    let stream_chunks = fixture_chunks(stream_case);
    let chunks_for_transport = stream_chunks.clone();
    let stream_requests = RefCell::new(Vec::new());
    let stream_transport = capturing(&stream_requests, move |_| {
        chunked_response(chunks_for_transport.clone())
    });
    let stream_config = config_from(&stream_case["config"]);
    let events = RefCell::new(Vec::new());
    stream_model_with_config(&stream_config, &request, &stream_transport, |event| {
        events.borrow_mut().push(event)
    })
    .unwrap();
    let values: Vec<Value> = events
        .borrow()
        .iter()
        .map(stream_event_to_value)
        .collect();
    assert_eq!(Value::Array(values), stream_case["expected_events"]);

    let events = stream_model_events_from_config_with(&stream_config, &request, &stream_transport)
        .unwrap();
    let values: Vec<Value> = events.iter().map(stream_event_to_value).collect();
    assert_eq!(Value::Array(values), stream_case["expected_events"]);

    let system_case = &data["systemone"][0];
    let status = system_case["status"].as_u64().unwrap() as u16;
    let response_body = &system_case["response_body"];
    let system_requests = RefCell::new(Vec::new());
    let system_transport = capturing(&system_requests, |_| json_response(status, response_body));
    let system_config = config_from(&system_case["config"]);
    let result =
        call_system_one_from_config_with(&system_config, &system_case["body"], &system_transport)
            .unwrap();
    assert_eq!(result, system_case["expected"]["result"]);

    assert_eq!(
        chat_request_to_value(&request),
        data["requests"]["basic"]
    );
}

#[test]
fn http_response_text_decodes_split_utf8_chunks() {
    let payload = "你好，世界 🌍".as_bytes();
    let response = HttpResponse::chunks(
        200,
        vec![
            payload[0..1].to_vec(),
            payload[1..4].to_vec(),
            payload[4..].to_vec(),
        ],
    );
    assert_eq!(response.into_text().unwrap(), "你好，世界 🌍");
}

use serde_json::json;

use routerplus::model::EndpointFamily;

use routerplus::{
    call_endpoint_with, parse_connection_config, prepare_endpoint_request,
    resolve_connection_from_config, EndpointRequest, EndpointResponse, HeaderMap,
    ModelConfigError,
};

fn embeddings_connection() -> routerplus::Connection {
    let config = parse_connection_config(
        r#"{"provider":"openai","api_key":"sk-test","endpoint":"embeddings"}"#,
    )
    .unwrap();
    resolve_connection_from_config(&config).unwrap()
}

#[test]
fn call_endpoint_sends_json_with_connection_url_and_auth_headers() {
    let connection = embeddings_connection();
    assert_eq!(connection.family, EndpointFamily::Embeddings);
    assert_eq!(connection.api_style.as_str(), "openai_embeddings");
    let response = call_endpoint_with(
        &connection,
        &EndpointRequest::post().with_json(&json!({"model": "text-embedding-3-small", "input": "hi"})),
        |request| {
            assert_eq!(request.url, connection.url);
            assert_eq!(request.method, "POST");
            assert_eq!(request.headers.get("Authorization").unwrap(), "Bearer sk-test");
            assert_eq!(request.headers.get("content-type").unwrap(), "application/json");
            assert_eq!(
                String::from_utf8(request.body.clone().unwrap()).unwrap(),
                r#"{"input":"hi","model":"text-embedding-3-small"}"#
            );
            Ok(EndpointResponse {
                status: 200,
                headers: HeaderMap::new(),
                body: br#"{"data":[{"embedding":[0.1]}]}"#.to_vec(),
            })
        },
    )
    .unwrap();
    assert_eq!(response.status, 200);
    assert!(response.ok());
    assert_eq!(response.json().unwrap(), json!({"data":[{"embedding":[0.1]}]}));
    assert_eq!(response.text(), r#"{"data":[{"embedding":[0.1]}]}"#);
}

#[test]
fn call_endpoint_sends_binary_bodies_and_replaces_the_chat_content_type() {
    let connection = embeddings_connection();
    let response = call_endpoint_with(
        &connection,
        &EndpointRequest::post()
            .with_body(vec![1, 2, 3])
            .with_header("Content-Type", "audio/mpeg")
            .with_query("alt", "raw"),
        |request| {
            assert_eq!(request.body.as_deref(), Some(&[1u8, 2, 3][..]));
            let content_types: Vec<&String> = request
                .headers
                .keys()
                .filter(|name| name.eq_ignore_ascii_case("content-type"))
                .collect();
            assert_eq!(content_types.len(), 1);
            assert_eq!(request.headers.get(content_types[0]).unwrap(), "audio/mpeg");
            assert_eq!(request.url, format!("{}?alt=raw", connection.url));
            Ok(EndpointResponse {
                status: 200,
                headers: HeaderMap::new(),
                body: b"audio-bytes".to_vec(),
            })
        },
    )
    .unwrap();
    assert_eq!(response.text(), "audio-bytes");
}

#[test]
fn call_endpoint_returns_non_2xx_responses_and_get_omits_the_body() {
    let connection = embeddings_connection();
    let response = call_endpoint_with(
        &connection,
        &EndpointRequest::post().with_json(&json!({"input": "x"})),
        |_request| {
            Ok(EndpointResponse {
                status: 400,
                headers: HeaderMap::new(),
                body: br#"{"error":"bad"}"#.to_vec(),
            })
        },
    )
    .unwrap();
    assert!(!response.ok());
    assert_eq!(response.status, 400);

    let prepared = prepare_endpoint_request(&connection, &EndpointRequest::get()).unwrap();
    assert_eq!(prepared.method, "GET");
    assert_eq!(prepared.body, None);

    let error: ModelConfigError = call_endpoint_with(
        &connection,
        &EndpointRequest::get(),
        |_request| Err(ModelConfigError::http_error("transport down")),
    )
    .unwrap_err();
    assert_eq!(error.code, routerplus::ErrorCode::HttpError);
}

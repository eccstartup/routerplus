//! High-level model invocation: prepare upstream requests, send them through a
//! transport, and translate responses and streams into the canonical shapes.

use serde_json::Value;

use crate::call_protocols::{
    create_protocol_decoder, http_error_from_response_text, interpret_system_one_response,
    parse_protocol_response, prepare_protocol_request, prepare_system_one_request,
    prepare_system_one_request_text,
};
use crate::call_types::{
    ChatRequest, ChatResponse, ChatStreamDecoder, HttpRequest, HttpTransport, PreparedChatRequest,
    StreamEvent,
};
use crate::config::{resolve_connection_from_config, ConnectionConfig};
use crate::connection::Connection;
use crate::error::ModelConfigError;

// ---------------------------------------------------------------------------
// Protocol-level helpers
// ---------------------------------------------------------------------------

/// Build the upstream URL, headers, and wire body for a canonical request.
pub fn prepare_chat_request(
    connection: &Connection,
    request: &ChatRequest,
    stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    prepare_protocol_request(connection, request, stream)
}

/// Parse an upstream non-streaming chat response into the canonical shape.
pub fn parse_chat_response(
    connection: &Connection,
    body: &Value,
) -> Result<ChatResponse, ModelConfigError> {
    parse_protocol_response(connection, body)
}

/// Create an incremental decoder for an upstream streaming chat response.
pub fn create_chat_stream_decoder(
    connection: &Connection,
    model: Option<&str>,
) -> Result<Box<dyn ChatStreamDecoder>, ModelConfigError> {
    create_protocol_decoder(connection, model)
}

// ---------------------------------------------------------------------------
// Transport helpers
// ---------------------------------------------------------------------------

fn parse_json_response(text: &str, context: &str) -> Result<Value, ModelConfigError> {
    serde_json::from_str(text).map_err(|err| {
        ModelConfigError::invalid_response(format!(
            "{context}: response is not valid JSON ({err})"
        ))
    })
}

fn http_request_from_prepared(prepared: &PreparedChatRequest) -> HttpRequest {
    HttpRequest {
        method: prepared.method.clone(),
        url: prepared.url.clone(),
        headers: prepared.headers.clone(),
        body: prepared.body.clone(),
    }
}

fn check_status(status: u16, text: &str) -> Result<(), ModelConfigError> {
    if !(200..300).contains(&status) {
        return Err(http_error_from_response_text(status, text));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Model calls
// ---------------------------------------------------------------------------

/// Call a model once and return the complete canonical response using a custom
/// transport.
///
/// For protocols that always answer with a stream (Gemini, Interactions, Kiro,
/// and ChatGPT OAuth Responses), the stream is consumed internally and the
/// returned response has `raw = None`.
pub fn call_model_with<T>(
    connection: &Connection,
    request: &ChatRequest,
    transport: &T,
) -> Result<ChatResponse, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let prepared = prepare_chat_request(connection, request, false)?;
    let response = transport.send(&http_request_from_prepared(&prepared))?;
    if prepared.upstream_stream {
        if !response.ok() {
            let status = response.status;
            let text = response.into_text()?;
            return Err(http_error_from_response_text(status, &text));
        }
        let mut decoder = create_chat_stream_decoder(connection, Some(&prepared.model))?;
        let mut final_response: Option<ChatResponse> = None;
        for chunk in response.into_chunk_iter() {
            let chunk = chunk?;
            for event in decoder.push(&chunk)? {
                if let StreamEvent::Done { response } = event {
                    final_response = Some(response);
                }
            }
        }
        for event in decoder.finish()? {
            if let StreamEvent::Done { response } = event {
                final_response = Some(response);
            }
        }
        return final_response.ok_or_else(|| {
            ModelConfigError::invalid_response("Upstream stream ended without a final response")
        });
    }
    let status = response.status;
    let text = response.into_text()?;
    check_status(status, &text)?;
    let parsed = parse_json_response(&text, "Chat")?;
    parse_chat_response(connection, &parsed)
}

/// Stream a model call, invoking `on_event` for every canonical stream event
/// using a custom transport.
pub fn stream_model_with<T, F>(
    connection: &Connection,
    request: &ChatRequest,
    transport: &T,
    mut on_event: F,
) -> Result<(), ModelConfigError>
where
    T: HttpTransport + ?Sized,
    F: FnMut(StreamEvent),
{
    let prepared = prepare_chat_request(connection, request, true)?;
    let response = transport.send(&http_request_from_prepared(&prepared))?;
    if !response.ok() {
        let status = response.status;
        let text = response.into_text()?;
        return Err(http_error_from_response_text(status, &text));
    }
    let mut decoder = create_chat_stream_decoder(connection, Some(&prepared.model))?;
    for chunk in response.into_chunk_iter() {
        let chunk = chunk?;
        for event in decoder.push(&chunk)? {
            on_event(event);
        }
    }
    for event in decoder.finish()? {
        on_event(event);
    }
    Ok(())
}

/// Stream a model call and collect every canonical stream event using a custom
/// transport.
pub fn stream_model_events_with<T>(
    connection: &Connection,
    request: &ChatRequest,
    transport: &T,
) -> Result<Vec<StreamEvent>, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let mut events = Vec::new();
    stream_model_with(connection, request, transport, |event| {
        events.push(event)
    })?;
    Ok(events)
}

/// Send a raw System One decision-protocol request through a custom transport
/// and return the parsed JSON result.
///
/// For `cloudflare_run` endpoints the `result` field is returned; for standard
/// endpoints the response object itself is returned.
pub fn call_system_one_with<T>(
    connection: &Connection,
    body: &Value,
    transport: &T,
) -> Result<Value, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let (request, _wire) = prepare_system_one_request(connection, body)?;
    let response = transport.send(&request)?;
    let status = response.status;
    let text = response.into_text()?;
    check_status(status, &text)?;
    let parsed = parse_json_response(&text, "System One")?;
    interpret_system_one_response(connection, &parsed)
}

/// Send a raw System One request whose body is already JSON text.
pub fn call_system_one_text_with<T>(
    connection: &Connection,
    body: &str,
    transport: &T,
) -> Result<Value, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let (request, _wire) = prepare_system_one_request_text(connection, body)?;
    let response = transport.send(&request)?;
    let status = response.status;
    let text = response.into_text()?;
    check_status(status, &text)?;
    let parsed = parse_json_response(&text, "System One")?;
    interpret_system_one_response(connection, &parsed)
}

// ---------------------------------------------------------------------------
// Configuration-driven helpers
// ---------------------------------------------------------------------------

pub fn call_model_from_config_with<T>(
    config: &ConnectionConfig,
    request: &ChatRequest,
    transport: &T,
) -> Result<ChatResponse, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let connection = resolve_connection_from_config(config)?;
    call_model_with(&connection, request, transport)
}

pub fn call_model_from_config_json_with<T>(
    config: &ConnectionConfig,
    request_json: &str,
    transport: &T,
) -> Result<ChatResponse, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let request = crate::call_types::parse_chat_request(request_json)?;
    call_model_from_config_with(config, &request, transport)
}

pub fn stream_model_with_config<T, F>(
    config: &ConnectionConfig,
    request: &ChatRequest,
    transport: &T,
    on_event: F,
) -> Result<(), ModelConfigError>
where
    T: HttpTransport + ?Sized,
    F: FnMut(StreamEvent),
{
    let connection = resolve_connection_from_config(config)?;
    stream_model_with(&connection, request, transport, on_event)
}

pub fn stream_model_events_from_config_with<T>(
    config: &ConnectionConfig,
    request: &ChatRequest,
    transport: &T,
) -> Result<Vec<StreamEvent>, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let connection = resolve_connection_from_config(config)?;
    stream_model_events_with(&connection, request, transport)
}

pub fn stream_model_from_config_json_with<T, F>(
    config: &ConnectionConfig,
    request_json: &str,
    transport: &T,
    on_event: F,
) -> Result<(), ModelConfigError>
where
    T: HttpTransport + ?Sized,
    F: FnMut(StreamEvent),
{
    let request = crate::call_types::parse_chat_request(request_json)?;
    stream_model_with_config(config, &request, transport, on_event)
}

pub fn call_system_one_from_config_with<T>(
    config: &ConnectionConfig,
    body: &Value,
    transport: &T,
) -> Result<Value, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let connection = resolve_connection_from_config(config)?;
    call_system_one_with(&connection, body, transport)
}

pub fn call_system_one_from_config_text_with<T>(
    config: &ConnectionConfig,
    body: &str,
    transport: &T,
) -> Result<Value, ModelConfigError>
where
    T: HttpTransport + ?Sized,
{
    let connection = resolve_connection_from_config(config)?;
    call_system_one_text_with(&connection, body, transport)
}

// ---------------------------------------------------------------------------
// Default HTTP transport (ureq)
// ---------------------------------------------------------------------------

#[cfg(feature = "http")]
fn collect_ureq_headers(response: &ureq::Response) -> crate::model::HeaderMap {
    let mut headers = crate::model::HeaderMap::new();
    for name in response.headers_names() {
        if let Some(value) = response.header(&name) {
            headers.insert(name, value.to_string());
        }
    }
    headers
}

/// Default transport backed by `ureq`. Requires the `http` feature.
#[cfg(feature = "http")]
#[derive(Debug, Clone, Copy, Default)]
pub struct UreqTransport;

#[cfg(feature = "http")]
impl HttpTransport for UreqTransport {
    fn send(&self, request: &HttpRequest) -> Result<crate::call_types::HttpResponse, ModelConfigError> {
        let method = request.method.to_uppercase();
        let agent = ureq::agent();
        let mut builder = agent.request(&method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.set(name, value);
        }
        match builder.send_string(&request.body) {
            Ok(response) => {
                let status = response.status() as u16;
                let headers = collect_ureq_headers(&response);
                Ok(
                    crate::call_types::HttpResponse::from_reader(status, response.into_reader())
                        .with_headers(headers),
                )
            }
            Err(ureq::Error::Status(status, response)) => {
                let headers = collect_ureq_headers(&response);
                Ok(
                    crate::call_types::HttpResponse::from_reader(status as u16, response.into_reader())
                        .with_headers(headers),
                )
            }
            Err(ureq::Error::Transport(err)) => Err(ModelConfigError::http_error(format!(
                "HTTP request failed: {err}"
            ))),
        }
    }
}

/// Call a model once using the default `ureq` transport.
#[cfg(feature = "http")]
pub fn call_model(
    connection: &Connection,
    request: &ChatRequest,
) -> Result<ChatResponse, ModelConfigError> {
    call_model_with(connection, request, &UreqTransport)
}

/// Stream a model call using the default `ureq` transport.
#[cfg(feature = "http")]
pub fn stream_model<F>(
    connection: &Connection,
    request: &ChatRequest,
    on_event: F,
) -> Result<(), ModelConfigError>
where
    F: FnMut(StreamEvent),
{
    stream_model_with(connection, request, &UreqTransport, on_event)
}

/// Stream a model call using the default `ureq` transport and collect events.
#[cfg(feature = "http")]
pub fn stream_model_events(
    connection: &Connection,
    request: &ChatRequest,
) -> Result<Vec<StreamEvent>, ModelConfigError> {
    stream_model_events_with(connection, request, &UreqTransport)
}

/// Send a raw System One request using the default `ureq` transport.
#[cfg(feature = "http")]
pub fn call_system_one(
    connection: &Connection,
    body: &Value,
) -> Result<Value, ModelConfigError> {
    call_system_one_with(connection, body, &UreqTransport)
}

/// Send a raw System One request whose body is JSON text using the default
/// `ureq` transport.
#[cfg(feature = "http")]
pub fn call_system_one_text(
    connection: &Connection,
    body: &str,
) -> Result<Value, ModelConfigError> {
    call_system_one_text_with(connection, body, &UreqTransport)
}

/// Resolve a connection config then perform a non-streaming call.
#[cfg(feature = "http")]
pub fn call_model_from_config(
    config: &ConnectionConfig,
    request: &ChatRequest,
) -> Result<ChatResponse, ModelConfigError> {
    call_model_from_config_with(config, request, &UreqTransport)
}

/// Resolve a connection config then perform a non-streaming call from JSON.
#[cfg(feature = "http")]
pub fn call_model_from_config_json(
    config: &ConnectionConfig,
    request_json: &str,
) -> Result<ChatResponse, ModelConfigError> {
    call_model_from_config_json_with(config, request_json, &UreqTransport)
}

/// Resolve a connection config then stream a model call.
#[cfg(feature = "http")]
pub fn stream_model_from_config<F>(
    config: &ConnectionConfig,
    request: &ChatRequest,
    on_event: F,
) -> Result<(), ModelConfigError>
where
    F: FnMut(StreamEvent),
{
    stream_model_with_config(config, request, &UreqTransport, on_event)
}

/// Resolve a connection config then stream a model call from JSON.
#[cfg(feature = "http")]
pub fn stream_model_from_config_json<F>(
    config: &ConnectionConfig,
    request_json: &str,
    on_event: F,
) -> Result<(), ModelConfigError>
where
    F: FnMut(StreamEvent),
{
    stream_model_from_config_json_with(config, request_json, &UreqTransport, on_event)
}

/// Resolve a connection config then send a raw System One request.
#[cfg(feature = "http")]
pub fn call_system_one_from_config(
    config: &ConnectionConfig,
    body: &Value,
) -> Result<Value, ModelConfigError> {
    call_system_one_from_config_with(config, body, &UreqTransport)
}

/// Resolve a connection config then send a raw System One request from JSON.
#[cfg(feature = "http")]
pub fn call_system_one_from_config_text(
    config: &ConnectionConfig,
    body: &str,
) -> Result<Value, ModelConfigError> {
    call_system_one_from_config_text_with(config, body, &UreqTransport)
}

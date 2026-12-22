//! Generic, config-driven endpoint calls for non-chat families.
//!
//! routerplus's typed chat layer (`call_model` / `stream_model`) only understands
//! chat requests. Every other family (embeddings, rerank, image, speech, video,
//! OCR, ...) has its own request and response shape, so the crate does not try
//! to invent a unified type for it. [`call_endpoint`] sends a request to the URL
//! and auth headers already resolved from the catalog and returns the raw
//! response bytes. The caller supplies the family-specific payload; the catalog
//! (and therefore new providers/models) still updates without a new routerplus
//! release.

use std::io::Read;

use serde_json::Value;

use crate::connection::Connection;
use crate::error::ModelConfigError;
use crate::model::HeaderMap;

/// What to send to a resolved (non-chat) endpoint.
#[derive(Debug, Clone)]
pub struct EndpointRequest {
    pub method: String,
    pub headers: HeaderMap,
    pub query: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl Default for EndpointRequest {
    fn default() -> Self {
        EndpointRequest::post()
    }
}

fn set_header_case_insensitive(headers: &mut HeaderMap, name: &str, value: &str) {
    let lower = name.to_ascii_lowercase();
    let stale: Vec<String> = headers
        .keys()
        .filter(|key| key.to_ascii_lowercase() == lower)
        .cloned()
        .collect();
    for key in stale {
        headers.remove(&key);
    }
    headers.insert(name.to_string(), value.to_string());
}

fn remove_header_case_insensitive(headers: &mut HeaderMap, name: &str) {
    let lower = name.to_ascii_lowercase();
    let stale: Vec<String> = headers
        .keys()
        .filter(|key| key.to_ascii_lowercase() == lower)
        .cloned()
        .collect();
    for key in stale {
        headers.remove(&key);
    }
}

impl EndpointRequest {
    /// Start a request with an explicit HTTP method (e.g. `"GET"`, `"POST"`).
    pub fn new(method: impl Into<String>) -> Self {
        EndpointRequest {
            method: method.into().to_ascii_uppercase(),
            headers: HeaderMap::new(),
            query: Vec::new(),
            body: None,
        }
    }

    pub fn post() -> Self {
        EndpointRequest::new("POST")
    }

    pub fn get() -> Self {
        EndpointRequest::new("GET")
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(name.into(), value.into());
        self
    }

    pub fn with_query(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((name.into(), value.into()));
        self
    }

    /// Send a JSON value; sets `content-type: application/json` unless already set.
    pub fn with_json(mut self, value: &Value) -> Self {
        let body = serde_json::to_vec(value).expect("serializing a serde_json::Value cannot fail");
        self.body = Some(body);
        if !self
            .headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case("content-type"))
        {
            self.headers
                .insert("content-type".to_string(), "application/json".to_string());
        }
        self
    }

    /// Send raw bytes (binary, multipart, or a pre-serialized body).
    pub fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Send UTF-8 text as the raw body.
    pub fn with_text(self, body: &str) -> Self {
        self.with_body(body.as_bytes().to_vec())
    }
}

/// Fully prepared HTTP request, after URL, auth headers and body are assembled.
#[derive(Debug, Clone)]
pub struct EndpointHttpRequest {
    pub url: String,
    pub method: String,
    pub headers: HeaderMap,
    pub body: Option<Vec<u8>>,
}

/// A raw endpoint response. Non-2xx responses are returned, not errors.
#[derive(Debug, Clone)]
pub struct EndpointResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl EndpointResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Decode the body as lossy UTF-8 text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Parse the body as JSON.
    pub fn json(&self) -> Result<Value, ModelConfigError> {
        serde_json::from_slice(&self.body)
            .map_err(|err| ModelConfigError::invalid_response(format!("Endpoint response is not valid JSON: {err}")))
    }
}

fn percent_encode(value: &str) -> String {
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

/// Assemble the URL, headers and body for one generic endpoint request.
///
/// This works without the `http` feature and is useful for using a custom HTTP
/// client. `Connection.headers` includes the chat JSON content-type; it is
/// removed here, so the generic call can choose its own (or none).
pub fn prepare_endpoint_request(
    connection: &Connection,
    request: &EndpointRequest,
) -> Result<EndpointHttpRequest, ModelConfigError> {
    let mut headers = connection.headers.clone();
    remove_header_case_insensitive(&mut headers, "content-type");
    for (name, value) in &request.headers {
        set_header_case_insensitive(&mut headers, name, value);
    }

    let mut url = connection.url.clone();
    if !request.query.is_empty() {
        let separator = if url.contains('?') { '&' } else { '?' };
        let encoded = request
            .query
            .iter()
            .map(|(name, value)| format!("{}={}", percent_encode(name), percent_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        url.push(separator);
        url.push_str(&encoded);
    }

    Ok(EndpointHttpRequest {
        url,
        method: request.method.to_ascii_uppercase(),
        headers,
        body: request.body.clone(),
    })
}

/// Send one endpoint request using a caller-supplied transport.
///
/// The callback receives the fully prepared request and returns a raw
/// [`EndpointResponse`]. This is available without the `http` feature.
pub fn call_endpoint_with<F>(
    connection: &Connection,
    request: &EndpointRequest,
    fetch: F,
) -> Result<EndpointResponse, ModelConfigError>
where
    F: FnOnce(&EndpointHttpRequest) -> Result<EndpointResponse, ModelConfigError>,
{
    let prepared = prepare_endpoint_request(connection, request)?;
    fetch(&prepared)
}

/// Send one HTTP request to the endpoint described by a resolved connection.
///
/// Requires the default `http` feature (backed by `ureq`). Non-2xx responses
/// are returned; network failures return `HTTP_ERROR`.
#[cfg(feature = "http")]
pub fn call_endpoint(
    connection: &Connection,
    request: &EndpointRequest,
) -> Result<EndpointResponse, ModelConfigError> {
    call_endpoint_with(connection, request, ureq_endpoint_fetch)
}

#[cfg(feature = "http")]
fn ureq_endpoint_fetch(request: &EndpointHttpRequest) -> Result<EndpointResponse, ModelConfigError> {
    let agent = ureq::AgentBuilder::new().build();
    let mut builder = agent.request(&request.method, &request.url);
    for (name, value) in &request.headers {
        builder = builder.set(name, value);
    }
    let result = match &request.body {
        Some(body) => builder.send_bytes(body),
        None => builder.call(),
    };
    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(transport)) => {
            return Err(ModelConfigError::http_error(format!(
                "Endpoint request failed: {transport}"
            )));
        }
    };

    let status = response.status();
    let mut headers = HeaderMap::new();
    for name in response.headers_names() {
        if let Some(value) = response.header(&name) {
            headers.insert(name, value.to_string());
        }
    }
    let mut body = Vec::new();
    response
        .into_reader()
        .read_to_end(&mut body)
        .map_err(|err| ModelConfigError::http_error(format!("Endpoint response read failed: {err}")))?;
    Ok(EndpointResponse { status, headers, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_leaves_unreserved_characters() {
        assert_eq!(percent_encode("a b&c"), "a%20b%26c");
        assert_eq!(percent_encode("AZaz09-_.~"), "AZaz09-_.~");
    }
}

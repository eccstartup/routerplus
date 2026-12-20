//! Model discovery: parse model-list responses and (optionally) fetch them over HTTP.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ModelConfigError;
use crate::model::ModelsEnvelopeKind;

/// One model returned by a provider's model-list endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: Option<String>,
}

fn invalid(message: impl Into<String>) -> ModelConfigError {
    ModelConfigError::invalid_response(message)
}

fn parse_openai_envelope(root: &Value) -> Result<Vec<ModelInfo>, ModelConfigError> {
    let Some(data) = root.get("data").and_then(Value::as_array) else {
        return Err(invalid("OpenAI envelope: expected a non-empty \"data\" array"));
    };
    if data.is_empty() {
        return Err(invalid("OpenAI envelope: expected a non-empty \"data\" array"));
    }
    let mut models = Vec::new();
    for item in data {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(id) = obj
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| obj.get("model").and_then(Value::as_str))
        else {
            continue;
        };
        let display_name = obj
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::to_string);
        models.push(ModelInfo {
            id: id.to_string(),
            display_name,
        });
    }
    if models.is_empty() {
        return Err(invalid("OpenAI envelope: no model ids could be parsed"));
    }
    Ok(models)
}

fn parse_gemini_envelope(root: &Value) -> Result<Vec<ModelInfo>, ModelConfigError> {
    let Some(arr) = root.get("models").and_then(Value::as_array) else {
        return Err(invalid("Gemini envelope: missing \"models\" array"));
    };
    let mut models = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let supports_generate = obj
            .get("supportedGenerationMethods")
            .and_then(Value::as_array)
            .map(|methods| methods.iter().any(|m| m.as_str() == Some("generateContent")))
            .unwrap_or(false);
        if !supports_generate {
            continue;
        }
        let id = name.strip_prefix("models/").unwrap_or(name);
        let display_name = obj
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::to_string);
        models.push(ModelInfo {
            id: id.to_string(),
            display_name,
        });
    }
    if models.is_empty() {
        return Err(invalid("Gemini envelope: no models supporting generateContent"));
    }
    Ok(models)
}

fn parse_cloudflare_envelope(root: &Value) -> Result<Vec<ModelInfo>, ModelConfigError> {
    let Some(arr) = root.get("result").and_then(Value::as_array) else {
        return Err(invalid("Cloudflare envelope: missing \"result\" array"));
    };
    let mut models = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let task_name = obj
            .get("task")
            .and_then(|task| task.get("name"))
            .and_then(Value::as_str);
        if task_name != Some("Text Generation") {
            continue;
        }
        let Some(name) = obj.get("name").and_then(Value::as_str) else {
            continue;
        };
        // Clef is a System One decision model, LoRA bases need an adapter — neither works on chat.
        if name.starts_with("@cf/cloudflare/clef") || name.ends_with("-lora") {
            continue;
        }
        models.push(ModelInfo {
            id: name.to_string(),
            display_name: None,
        });
    }
    if models.is_empty() {
        return Err(invalid("Cloudflare envelope: no text-generation chat models found"));
    }
    Ok(models)
}

/// Parse an already-decoded JSON value as a model-list response.
pub fn parse_models_value(
    value: &Value,
    envelope: ModelsEnvelopeKind,
) -> Result<Vec<ModelInfo>, ModelConfigError> {
    if !value.is_object() {
        return Err(invalid("Response must be a JSON object"));
    }
    match envelope {
        ModelsEnvelopeKind::Openai => parse_openai_envelope(value),
        ModelsEnvelopeKind::Gemini => parse_gemini_envelope(value),
        ModelsEnvelopeKind::Cloudflare => parse_cloudflare_envelope(value),
    }
}

/// Parse a provider's model-list response body. Supports three envelope parsers
/// (OpenAI-compatible / Gemini / Cloudflare Workers AI).
pub fn parse_models_response(
    body: &str,
    envelope: ModelsEnvelopeKind,
) -> Result<Vec<ModelInfo>, ModelConfigError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|err| invalid(format!("Response is not valid JSON: {err}")))?;
    parse_models_value(&value, envelope)
}

#[cfg(feature = "http")]
mod http_impl {
    use super::{parse_models_response, ModelInfo};
    use crate::catalog::require_provider;
    use crate::connection::{resolve_connection_for_discovery, Connection};
    use crate::error::ModelConfigError;
    use crate::model::HeaderMap;

    /// Fetch a model-list URL with the given headers using ureq.
    pub fn fetch_models(url: &str, headers: &HeaderMap) -> Result<String, ModelConfigError> {
        let mut request = ureq::get(url);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        match request.call() {
            Ok(response) => response.into_string().map_err(|err| {
                ModelConfigError::http_error(format!("Model discovery request failed: {err}"))
            }),
            Err(ureq::Error::Status(code, _response)) => Err(ModelConfigError::http_error(format!(
                "Model discovery request failed with HTTP {code}"
            ))),
            Err(ureq::Error::Transport(transport)) => Err(ModelConfigError::http_error(format!(
                "Model discovery request failed: {transport}"
            ))),
        }
    }

    fn target_for(
        connection: &Connection,
    ) -> Result<&crate::connection::ModelDiscoveryTarget, ModelConfigError> {
        connection.model_discovery.as_ref().ok_or_else(|| {
            ModelConfigError::model_discovery_unavailable(format!(
                "Provider \"{}\" (endpoint \"{}\") has no automatic model discovery; use example_models or pass a model explicitly",
                connection.provider_id, connection.endpoint_id
            ))
        })
    }

    /// Fetch and parse the model list for a resolved connection using a caller-supplied fetcher.
    pub fn list_models_from_connection_with<F>(
        connection: &Connection,
        fetch: F,
    ) -> Result<Vec<ModelInfo>, ModelConfigError>
    where
        F: FnOnce(&str, &HeaderMap) -> Result<String, ModelConfigError>,
    {
        let target = target_for(connection)?;
        let body = fetch(&target.url, &target.headers)?;
        parse_models_response(&body, target.envelope)
    }

    /// Fetch and parse the model list for a resolved connection.
    pub fn list_models_from_connection(
        connection: &Connection,
    ) -> Result<Vec<ModelInfo>, ModelConfigError> {
        list_models_from_connection_with(connection, fetch_models)
    }

    /// Resolve options and fetch the provider's model list with a caller-supplied fetcher.
    pub fn list_models_with<F>(
        provider_id: &str,
        options: &crate::connection::ResolveOptions,
        fetch: F,
    ) -> Result<Vec<ModelInfo>, ModelConfigError>
    where
        F: FnOnce(&str, &HeaderMap) -> Result<String, ModelConfigError>,
    {
        let provider = require_provider(provider_id)?;
        let connection = resolve_connection_for_discovery(provider, options)?;
        list_models_from_connection_with(&connection, fetch)
    }

    /// Resolve options and fetch the provider's model list in one call.
    pub fn list_models(
        provider_id: &str,
        options: &crate::connection::ResolveOptions,
    ) -> Result<Vec<ModelInfo>, ModelConfigError> {
        list_models_with(provider_id, options, fetch_models)
    }
}

#[cfg(feature = "http")]
pub use http_impl::{
    fetch_models, list_models, list_models_from_connection, list_models_from_connection_with,
    list_models_with,
};

//! Canonical chat request / response / streaming types shared by every API style.
//!
//! Field names match the shared snake_case JSON format used by the TypeScript
//! and Python packages (`testdata/call-cases.json`).

use std::fmt;
use std::io::Read;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::error::ModelConfigError;
use crate::model::{ApiStyle, HeaderMap};

pub const REASONING_EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

fn invalid(message: impl Into<String>) -> ModelConfigError {
    ModelConfigError::invalid_param(message)
}

fn object_of<'a>(value: &'a Value, path: &str) -> Result<&'a Map<String, Value>, ModelConfigError> {
    value
        .as_object()
        .ok_or_else(|| invalid(format!("{path} must be an object")))
}

fn optional_str(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<String>, ModelConfigError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid(format!("{path}.{key} must be a string"))),
    }
}

fn optional_number(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<Number>, ModelConfigError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Number(number)) => {
            if let Some(value) = number.as_f64() {
                if !value.is_finite() {
                    return Err(invalid(format!("{path}.{key} must be a number")));
                }
            }
            Ok(Some(normalize_number(number)))
        }
        Some(_) => Err(invalid(format!("{path}.{key} must be a number"))),
    }
}

fn normalize_number(number: &Number) -> Number {
    if number.is_i64() || number.is_u64() {
        return number.clone();
    }
    if let Some(value) = number.as_f64() {
        if value.is_finite() && value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
            return Number::from(value as i64);
        }
    }
    number.clone()
}

// ---------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum ToolResultContent {
    Text(String),
    Blocks(Vec<String>),
}

impl Default for ToolResultContent {
    fn default() -> Self {
        ToolResultContent::Text(String::new())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Image {
        url: Option<String>,
        media_type: Option<String>,
        data: Option<String>,
    },
    ToolUse {
        id: String,
        name: String,
        input: Map<String, Value>,
    },
    ToolResult {
        tool_use_id: String,
        content: ToolResultContent,
        is_error: Option<bool>,
    },
    Thinking {
        thinking: String,
        signature: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MessageContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub role: String,
    pub content: MessageContent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Tool { name: String },
}

impl ToolChoice {
    pub fn tool_name(&self) -> &str {
        match self {
            ToolChoice::Tool { name } => name,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub model: Option<String>,
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub max_tokens: Option<Number>,
    pub temperature: Option<Number>,
    pub top_p: Option<Number>,
    pub stop: Option<Vec<String>>,
    pub reasoning_effort: Option<String>,
    pub tools: Option<Vec<ToolDefinition>>,
    pub tool_choice: Option<ToolChoice>,
}

impl Default for ChatRequest {
    fn default() -> Self {
        ChatRequest {
            model: None,
            system: None,
            messages: Vec::new(),
            max_tokens: None,
            temperature: None,
            top_p: None,
            stop: None,
            reasoning_effort: None,
            tools: None,
            tool_choice: None,
        }
    }
}

fn parse_block(value: &Value, path: &str) -> Result<ContentBlock, ModelConfigError> {
    let obj = object_of(value, path)?;
    let block_type = match obj.get("type") {
        Some(Value::String(text)) => text.as_str(),
        _ => return Err(invalid(format!("{path}.type must be a string"))),
    };
    match block_type {
        "text" => match obj.get("text") {
            Some(Value::String(text)) => Ok(ContentBlock::Text { text: text.clone() }),
            _ => Err(invalid(format!("{path}.text must be a string"))),
        },
        "image" => {
            let url = optional_str(obj, "url", path)?;
            let media_type = optional_str(obj, "media_type", path)?;
            let data = optional_str(obj, "data", path)?;
            if url.is_none() && data.is_none() {
                return Err(invalid(format!("{path} must include \"url\" or \"data\"")));
            }
            Ok(ContentBlock::Image {
                url,
                media_type,
                data,
            })
        }
        "tool_use" => {
            let id = match obj.get("id") {
                Some(Value::String(text)) => text.clone(),
                _ => return Err(invalid(format!("{path}.id must be a string"))),
            };
            let name = match obj.get("name") {
                Some(Value::String(text)) if !text.is_empty() => text.clone(),
                _ => return Err(invalid(format!("{path}.name must be a non-empty string"))),
            };
            let input = match obj.get("input") {
                None => Map::new(),
                Some(Value::Object(map)) => map.clone(),
                Some(_) => return Err(invalid(format!("{path}.input must be an object"))),
            };
            Ok(ContentBlock::ToolUse { id, name, input })
        }
        "tool_result" => {
            let tool_use_id = match obj.get("tool_use_id") {
                Some(Value::String(text)) => text.clone(),
                _ => return Err(invalid(format!("{path}.tool_use_id must be a string"))),
            };
            let content = match obj.get("content") {
                None => ToolResultContent::Text(String::new()),
                Some(Value::String(text)) => ToolResultContent::Text(text.clone()),
                Some(Value::Array(items)) => {
                    let mut blocks = Vec::with_capacity(items.len());
                    for (index, item) in items.iter().enumerate() {
                        let block = item.as_object();
                        let is_text = block
                            .map(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                            .unwrap_or(false);
                        let text = block
                            .and_then(|b| b.get("text"))
                            .and_then(Value::as_str);
                        match (is_text, text) {
                            (true, Some(text)) => blocks.push(text.to_string()),
                            _ => {
                                return Err(invalid(format!(
                                    "{path}.content[{index}] must be a text block"
                                )))
                            }
                        }
                    }
                    ToolResultContent::Blocks(blocks)
                }
                Some(_) => {
                    return Err(invalid(format!(
                        "{path}.content must be a string or an array of text blocks"
                    )))
                }
            };
            let is_error = match obj.get("is_error") {
                None => None,
                Some(Value::Bool(flag)) => Some(*flag),
                Some(_) => return Err(invalid(format!("{path}.is_error must be a boolean"))),
            };
            Ok(ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            })
        }
        "thinking" => {
            let thinking = match obj.get("thinking") {
                Some(Value::String(text)) => text.clone(),
                _ => return Err(invalid(format!("{path}.thinking must be a string"))),
            };
            let signature = optional_str(obj, "signature", path)?;
            Ok(ContentBlock::Thinking {
                thinking,
                signature,
            })
        }
        other => Err(invalid(format!(
            "{path}.type: unknown content block type \"{other}\""
        ))),
    }
}

fn parse_message(value: &Value, path: &str) -> Result<ChatMessage, ModelConfigError> {
    let obj = object_of(value, path)?;
    let role = match obj.get("role") {
        Some(Value::String(text)) if text == "user" || text == "assistant" => text.clone(),
        _ => return Err(invalid(format!("{path}.role must be \"user\" or \"assistant\""))),
    };
    let content = match obj.get("content") {
        Some(Value::String(text)) => MessageContent::Text(text.clone()),
        Some(Value::Array(items)) => {
            let mut blocks = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                blocks.push(parse_block(
                    item,
                    &format!("{path}.content[{index}]"),
                )?);
            }
            MessageContent::Blocks(blocks)
        }
        _ => {
            return Err(invalid(format!(
                "{path}.content must be a string or an array of content blocks"
            )))
        }
    };
    Ok(ChatMessage { role, content })
}

fn parse_tools(value: &Value, path: &str) -> Result<Vec<ToolDefinition>, ModelConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid(format!("{path} must be an array")))?;
    let mut tools = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let obj = object_of(item, &item_path)?;
        let name = match obj.get("name") {
            Some(Value::String(text)) if !text.is_empty() => text.clone(),
            _ => return Err(invalid(format!("{item_path}.name must be a non-empty string"))),
        };
        let description = optional_str(obj, "description", &item_path)?;
        let input_schema = match obj.get("input_schema") {
            None => None,
            Some(Value::Object(map)) => Some(map.clone()),
            Some(_) => {
                return Err(invalid(format!(
                    "{item_path}.input_schema must be an object"
                )))
            }
        };
        tools.push(ToolDefinition {
            name,
            description,
            input_schema,
        });
    }
    Ok(tools)
}

fn parse_tool_choice(value: &Value, path: &str) -> Result<ToolChoice, ModelConfigError> {
    if let Some(text) = value.as_str() {
        return match text {
            "auto" => Ok(ToolChoice::Auto),
            "none" => Ok(ToolChoice::None),
            "required" => Ok(ToolChoice::Required),
            _ => Err(invalid(format!(
                "{path} must be \"auto\", \"none\", \"required\", or {{\"type\": \"tool\", \"name\": ...}}"
            ))),
        };
    }
    if let Some(obj) = value.as_object() {
        if obj.get("type").and_then(Value::as_str) == Some("tool") {
            if let Some(Value::String(name)) = obj.get("name") {
                if !name.is_empty() {
                    return Ok(ToolChoice::Tool { name: name.clone() });
                }
            }
        }
    }
    Err(invalid(format!(
        "{path} must be \"auto\", \"none\", \"required\", or {{\"type\": \"tool\", \"name\": ...}}"
    )))
}

fn parse_string_array(value: &Value, path: &str) -> Result<Vec<String>, ModelConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid(format!("{path} must be an array of strings")))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid(format!("{path} must be an array of strings"))),
        }
    }
    Ok(out)
}

/// Parse an already-decoded JSON value as the canonical snake_case chat request.
pub fn parse_chat_request_value(value: &Value) -> Result<ChatRequest, ModelConfigError> {
    let raw = value
        .as_object()
        .ok_or_else(|| invalid("Chat request must be a JSON object"))?;
    let model = optional_str(raw, "model", "request")?;
    let system = optional_str(raw, "system", "request")?;
    let raw_messages = raw
        .get("messages")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| invalid("request.messages must be a non-empty array"))?;
    let mut messages = Vec::with_capacity(raw_messages.len());
    for (index, message) in raw_messages.iter().enumerate() {
        messages.push(parse_message(message, &format!("request.messages[{index}]"))?);
    }
    let max_tokens = optional_number(raw, "max_tokens", "request")?;
    if let Some(number) = &max_tokens {
        if number.as_f64().unwrap_or(0.0) <= 0.0 {
            return Err(invalid("request.max_tokens must be positive"));
        }
    }
    let temperature = optional_number(raw, "temperature", "request")?;
    let top_p = optional_number(raw, "top_p", "request")?;
    let stop = match raw.get("stop") {
        None => None,
        Some(value) => Some(parse_string_array(value, "request.stop")?),
    };
    let reasoning_effort = match raw.get("reasoning_effort") {
        None => None,
        Some(Value::String(text)) if REASONING_EFFORTS.contains(&text.as_str()) => {
            Some(text.clone())
        }
        Some(_) => {
            return Err(invalid(format!(
                "request.reasoning_effort must be one of {}",
                REASONING_EFFORTS.join(", ")
            )))
        }
    };
    let tools = match raw.get("tools") {
        None => None,
        Some(value) => Some(parse_tools(value, "request.tools")?),
    };
    let tool_choice = match raw.get("tool_choice") {
        None => None,
        Some(value) => Some(parse_tool_choice(value, "request.tool_choice")?),
    };
    let request = ChatRequest {
        model,
        system,
        messages,
        max_tokens,
        temperature,
        top_p,
        stop,
        reasoning_effort,
        tools,
        tool_choice,
    };
    validate_chat_request(&request)?;
    Ok(request)
}

/// Parse the canonical snake_case JSON chat request.
pub fn parse_chat_request(input: &str) -> Result<ChatRequest, ModelConfigError> {
    let value: Value = serde_json::from_str(input)
        .map_err(|err| invalid(format!("Invalid chat request JSON: {err}")))?;
    parse_chat_request_value(&value)
}

/// Runtime validation for native [`ChatRequest`] values.
pub fn validate_chat_request(request: &ChatRequest) -> Result<(), ModelConfigError> {
    if let Some(model) = &request.model {
        let _ = model;
    }
    if request.messages.is_empty() {
        return Err(invalid("request.messages must be a non-empty array"));
    }
    for (index, message) in request.messages.iter().enumerate() {
        let path = format!("request.messages[{index}]");
        if message.role != "user" && message.role != "assistant" {
            return Err(invalid(format!(
                "{path}.role must be \"user\" or \"assistant\""
            )));
        }
        if let MessageContent::Blocks(blocks) = &message.content {
            for (block_index, block) in blocks.iter().enumerate() {
                let block_path = format!("{path}.content[{block_index}]");
                match block {
                    ContentBlock::Text { .. } => {}
                    ContentBlock::Image { url, data, .. } => {
                        if url.is_none() && data.is_none() {
                            return Err(invalid(format!(
                                "{block_path} must include \"url\" or \"data\""
                            )));
                        }
                    }
                    ContentBlock::ToolUse { name, .. } => {
                        if name.is_empty() {
                            return Err(invalid(format!(
                                "{block_path}.name must be a non-empty string"
                            )));
                        }
                    }
                    ContentBlock::ToolResult { .. } => {}
                    ContentBlock::Thinking { .. } => {}
                }
            }
        }
    }
    if let Some(number) = &request.max_tokens {
        if number.as_f64().unwrap_or(0.0) <= 0.0 {
            return Err(invalid("request.max_tokens must be positive"));
        }
    }
    if let Some(effort) = &request.reasoning_effort {
        if !REASONING_EFFORTS.contains(&effort.as_str()) {
            return Err(invalid("request.reasoning_effort is invalid"));
        }
    }
    if let Some(tools) = &request.tools {
        for (index, tool) in tools.iter().enumerate() {
            if tool.name.is_empty() {
                return Err(invalid(format!(
                    "request.tools[{index}].name must be a non-empty string"
                )));
            }
        }
    }
    if let Some(ToolChoice::Tool { name }) = &request.tool_choice {
        if name.is_empty() {
            return Err(invalid("request.tool_choice is invalid"));
        }
    }
    Ok(())
}

fn block_to_value(block: &ContentBlock) -> Value {
    let mut map = Map::new();
    match block {
        ContentBlock::Text { text } => {
            map.insert("type".into(), Value::String("text".into()));
            map.insert("text".into(), Value::String(text.clone()));
        }
        ContentBlock::Image {
            url,
            media_type,
            data,
        } => {
            map.insert("type".into(), Value::String("image".into()));
            if let Some(url) = url {
                map.insert("url".into(), Value::String(url.clone()));
            }
            if let Some(media_type) = media_type {
                map.insert("media_type".into(), Value::String(media_type.clone()));
            }
            if let Some(data) = data {
                map.insert("data".into(), Value::String(data.clone()));
            }
        }
        ContentBlock::ToolUse { id, name, input } => {
            map.insert("type".into(), Value::String("tool_use".into()));
            map.insert("id".into(), Value::String(id.clone()));
            map.insert("name".into(), Value::String(name.clone()));
            map.insert("input".into(), Value::Object(input.clone()));
        }
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            map.insert("type".into(), Value::String("tool_result".into()));
            map.insert("tool_use_id".into(), Value::String(tool_use_id.clone()));
            let content_value = match content {
                ToolResultContent::Text(text) => Value::String(text.clone()),
                ToolResultContent::Blocks(blocks) => Value::Array(
                    blocks
                        .iter()
                        .map(|text| {
                            let mut item = Map::new();
                            item.insert("type".into(), Value::String("text".into()));
                            item.insert("text".into(), Value::String(text.clone()));
                            Value::Object(item)
                        })
                        .collect(),
                ),
            };
            map.insert("content".into(), content_value);
            if let Some(flag) = is_error {
                map.insert("is_error".into(), Value::Bool(*flag));
            }
        }
        ContentBlock::Thinking {
            thinking,
            signature,
        } => {
            map.insert("type".into(), Value::String("thinking".into()));
            map.insert("thinking".into(), Value::String(thinking.clone()));
            if let Some(signature) = signature {
                map.insert("signature".into(), Value::String(signature.clone()));
            }
        }
    }
    Value::Object(map)
}

fn tool_choice_to_value(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => Value::String("auto".into()),
        ToolChoice::None => Value::String("none".into()),
        ToolChoice::Required => Value::String("required".into()),
        ToolChoice::Tool { name } => {
            let mut map = Map::new();
            map.insert("type".into(), Value::String("tool".into()));
            map.insert("name".into(), Value::String(name.clone()));
            Value::Object(map)
        }
    }
}

/// Convert a native request into its canonical snake_case JSON value.
pub fn chat_request_to_value(request: &ChatRequest) -> Value {
    let mut map = Map::new();
    if let Some(model) = &request.model {
        map.insert("model".into(), Value::String(model.clone()));
    }
    if let Some(system) = &request.system {
        map.insert("system".into(), Value::String(system.clone()));
    }
    let messages = request
        .messages
        .iter()
        .map(|message| {
            let mut item = Map::new();
            item.insert("role".into(), Value::String(message.role.clone()));
            let content = match &message.content {
                MessageContent::Text(text) => Value::String(text.clone()),
                MessageContent::Blocks(blocks) => {
                    Value::Array(blocks.iter().map(block_to_value).collect())
                }
            };
            item.insert("content".into(), content);
            Value::Object(item)
        })
        .collect();
    map.insert("messages".into(), Value::Array(messages));
    if let Some(value) = &request.max_tokens {
        map.insert("max_tokens".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.temperature {
        map.insert("temperature".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.top_p {
        map.insert("top_p".into(), Value::Number(value.clone()));
    }
    if let Some(stop) = &request.stop {
        map.insert(
            "stop".into(),
            Value::Array(stop.iter().cloned().map(Value::String).collect()),
        );
    }
    if let Some(effort) = &request.reasoning_effort {
        map.insert("reasoning_effort".into(), Value::String(effort.clone()));
    }
    if let Some(tools) = &request.tools {
        let items = tools
            .iter()
            .map(|tool| {
                let mut item = Map::new();
                item.insert("name".into(), Value::String(tool.name.clone()));
                if let Some(description) = &tool.description {
                    item.insert("description".into(), Value::String(description.clone()));
                }
                if let Some(schema) = &tool.input_schema {
                    item.insert("input_schema".into(), Value::Object(schema.clone()));
                }
                Value::Object(item)
            })
            .collect();
        map.insert("tools".into(), Value::Array(items));
    }
    if let Some(choice) = &request.tool_choice {
        map.insert("tool_choice".into(), tool_choice_to_value(choice));
    }
    Value::Object(map)
}

impl Serialize for ChatRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        chat_request_to_value(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChatRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        parse_chat_request_value(&value).map_err(de::Error::custom)
    }
}

impl FromStr for ChatRequest {
    type Err = ModelConfigError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        parse_chat_request(input)
    }
}

// ---------------------------------------------------------------------------
// Prepared request
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreparedChatRequest {
    pub method: String,
    pub url: String,
    pub headers: HeaderMap,
    pub body: String,
    pub body_json: Value,
    pub upstream_stream: bool,
    pub api_style: ApiStyle,
    pub model: String,
}

// ---------------------------------------------------------------------------
// Response
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    pub cache_read_input_tokens: i64,
    pub reasoning_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResponseContentBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatResponse {
    pub id: String,
    pub model: String,
    pub provider: String,
    pub endpoint: String,
    pub api_style: ApiStyle,
    pub content: Vec<ResponseContentBlock>,
    pub stop_reason: String,
    pub usage: Usage,
    pub raw: Option<Value>,
}

impl ChatResponse {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("ChatResponse serializes")
    }
}

// ---------------------------------------------------------------------------
// Stream events
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    MessageStart { id: String, model: String },
    TextDelta { text: String },
    ThinkingDelta { thinking: String },
    SignatureDelta { signature: String },
    ToolCallStart { index: usize, id: String, name: String },
    ToolCallDelta { index: usize, arguments_delta: String },
    Done { response: ChatResponse },
}

impl StreamEvent {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("StreamEvent serializes")
    }
}

/// Convert a canonical response into its snake_case JSON value.
pub fn chat_response_to_value(response: &ChatResponse) -> Value {
    response.to_value()
}

/// Convert a canonical stream event into its snake_case JSON value.
pub fn stream_event_to_value(event: &StreamEvent) -> Value {
    event.to_value()
}

/// Incremental decoder translating one upstream protocol's stream into events.
pub trait ChatStreamDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError>;
    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError>;
}

// ---------------------------------------------------------------------------
// HTTP transport types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: HeaderMap,
    pub body: String,
}

pub trait HttpTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ModelConfigError>;
}

impl<F> HttpTransport for F
where
    F: Fn(&HttpRequest) -> Result<HttpResponse, ModelConfigError>,
{
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ModelConfigError> {
        self(request)
    }
}

enum ResponseBody {
    Full(Vec<u8>),
    Chunks(Vec<Vec<u8>>),
    Reader(Box<dyn Read + Send>),
}

/// Response returned by an [`HttpTransport`]. Construct one from a complete
/// body or from a sequence of chunks.
pub struct HttpResponse {
    pub status: u16,
    pub headers: HeaderMap,
    body: ResponseBody,
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .finish()
    }
}

impl HttpResponse {
    /// Build a response from a complete UTF-8 text body.
    pub fn new(status: u16, body: &str) -> Self {
        HttpResponse {
            status,
            headers: HeaderMap::new(),
            body: ResponseBody::Full(body.as_bytes().to_vec()),
        }
    }

    /// Build a response from complete raw bytes.
    pub fn from_bytes(status: u16, body: Vec<u8>) -> Self {
        HttpResponse {
            status,
            headers: HeaderMap::new(),
            body: ResponseBody::Full(body),
        }
    }

    /// Build a response from an explicit sequence of chunks.
    pub fn chunks(status: u16, chunks: Vec<Vec<u8>>) -> Self {
        HttpResponse {
            status,
            headers: HeaderMap::new(),
            body: ResponseBody::Chunks(chunks),
        }
    }

    /// Build a streaming response backed by any [`Read`] implementation.
    pub fn from_reader<R: Read + Send + 'static>(status: u16, reader: R) -> Self {
        HttpResponse {
            status,
            headers: HeaderMap::new(),
            body: ResponseBody::Reader(Box::new(reader)),
        }
    }

    pub fn with_headers(mut self, headers: HeaderMap) -> Self {
        self.headers = headers;
        self
    }

    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Consume the response and iterate over body chunks (8 KiB reads for
    /// streaming backends).
    pub fn into_chunk_iter(self) -> ResponseChunkIter {
        let inner = match self.body {
            ResponseBody::Full(bytes) => ResponseChunkInner::Full(Some(bytes)),
            ResponseBody::Chunks(chunks) => ResponseChunkInner::Chunks(chunks.into_iter()),
            ResponseBody::Reader(reader) => ResponseChunkInner::Reader(reader),
        };
        ResponseChunkIter { inner }
    }

    /// Consume the response and decode the whole body as lossy UTF-8 text.
    pub fn into_text(self) -> Result<String, ModelConfigError> {
        if let ResponseBody::Full(bytes) = self.body {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        let mut all = Vec::new();
        for chunk in self.into_chunk_iter() {
            all.extend_from_slice(&chunk?);
        }
        Ok(String::from_utf8_lossy(&all).into_owned())
    }
}

enum ResponseChunkInner {
    Full(Option<Vec<u8>>),
    Chunks(std::vec::IntoIter<Vec<u8>>),
    Reader(Box<dyn Read + Send>),
}

pub struct ResponseChunkIter {
    inner: ResponseChunkInner,
}

impl Iterator for ResponseChunkIter {
    type Item = Result<Vec<u8>, ModelConfigError>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.inner {
            ResponseChunkInner::Full(bytes) => bytes.take().map(Ok),
            ResponseChunkInner::Chunks(iter) => iter.next().map(Ok),
            ResponseChunkInner::Reader(reader) => {
                let mut buffer = vec![0u8; 8192];
                match reader.read(&mut buffer) {
                    Ok(0) => None,
                    Ok(count) => {
                        buffer.truncate(count);
                        Some(Ok(buffer))
                    }
                    Err(err) => Some(Err(ModelConfigError::http_error(format!(
                        "HTTP response read failed: {err}"
                    )))),
                }
            }
        }
    }
}

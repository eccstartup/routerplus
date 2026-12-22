//! Protocol adapters that translate between the canonical chat request/response
//! and each upstream API style.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::call_builder::{
    block_image_to_url, effort_to_budget, parse_tool_args, token_value, tool_result_text,
    tool_result_text_blocks, SseParser, StreamBuilder, UsageUpdate,
};
use crate::call_types::{
    validate_chat_request, ChatMessage, ChatRequest, ChatResponse, ChatStreamDecoder, ContentBlock,
    HttpRequest, MessageContent, PreparedChatRequest, StreamEvent, ToolChoice,
    ToolResultContent,
};
use crate::connection::Connection;
use crate::error::ModelConfigError;
use crate::model::{ApiStyle, AuthType, HeaderMap, SystemoneWire};
use crate::template::{fill_model, join_base_path, resolve_template};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub(crate) fn json_dumps(value: &Value) -> String {
    serde_json::to_string(value).expect("JSON value serializes")
}

pub(crate) fn http_error_from_response_text(status: u16, text: &str) -> ModelConfigError {
    let trimmed = text.trim();
    let mut detail = String::new();
    if !trimmed.is_empty() {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            if let Some(root) = parsed.as_object() {
                match root.get("error") {
                    Some(Value::Object(err)) => {
                        if let Some(Value::String(message)) = err.get("message") {
                            detail = message.clone();
                        }
                    }
                    Some(Value::String(err)) => detail = err.clone(),
                    _ => {
                        if let Some(Value::String(message)) = root.get("message") {
                            detail = message.clone();
                        } else if let Some(Value::Array(errors)) = root.get("errors") {
                            if let Some(Value::Object(first)) = errors.first() {
                                if let Some(Value::String(message)) = first.get("message") {
                                    detail = message.clone();
                                }
                            }
                        }
                    }
                }
            }
        }
        if detail.is_empty() {
            detail = if trimmed.chars().count() > 500 {
                let prefix: String = trimmed.chars().take(500).collect();
                format!("{prefix}...")
            } else {
                trimmed.to_string()
            };
        }
    }
    if detail.is_empty() {
        ModelConfigError::http_error(format!("HTTP {status}"))
    } else {
        ModelConfigError::http_error(format!("HTTP {status}: {detail}"))
    }
}

fn parse_json_text(text: &str, context: &str) -> Result<Value, ModelConfigError> {
    serde_json::from_str(text).map_err(|err| {
        ModelConfigError::invalid_response(format!(
            "{context}: response is not valid JSON ({err})"
        ))
    })
}

fn parse_response_object(text: &str, context: &str) -> Result<Map<String, Value>, ModelConfigError> {
    let parsed = parse_json_text(text, context)?;
    match parsed {
        Value::Object(map) => Ok(map),
        _ => Err(ModelConfigError::invalid_response(format!(
            "{context}: response must be a JSON object"
        ))),
    }
}

fn extract_error_message(obj: &Map<String, Value>, fallback: &str) -> String {
    if let Some(error) = obj.get("error") {
        if let Some(err) = error.as_object() {
            if let Some(Value::String(message)) = err.get("message") {
                return message.clone();
            }
        }
        if let Some(err) = error.as_str() {
            if !err.is_empty() {
                return err.to_string();
            }
        }
    }
    if let Some(response) = obj.get("response").and_then(Value::as_object) {
        if let Some(nested) = response.get("error") {
            if let Some(err) = nested.as_object() {
                if let Some(Value::String(message)) = err.get("message") {
                    return message.clone();
                }
            }
            if let Some(err) = nested.as_str() {
                if !err.is_empty() {
                    return err.to_string();
                }
            }
        }
    }
    if let Some(Value::String(message)) = obj.get("message") {
        if !message.is_empty() {
            return message.clone();
        }
    }
    fallback.to_string()
}

fn str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    str_field(obj, key).map(str::to_string)
}

fn nonempty_string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    str_field(obj, key)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn number_field(obj: &Map<String, Value>, key: &str, default: i64) -> i64 {
    match obj.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .map(|value| value as i64)
            })
            .unwrap_or(default),
        _ => default,
    }
}

fn is_record_value(value: Option<&Value>) -> bool {
    value.map(Value::is_object).unwrap_or(false)
}

fn is_non_null(obj: &Map<String, Value>, key: &str) -> bool {
    matches!(obj.get(key), Some(value) if !value.is_null())
}

fn copy_headers(connection: &Connection) -> HeaderMap {
    connection.headers.clone()
}

fn set_header(headers: &mut HeaderMap, name: &str, value: &str) {
    let lower = name.to_lowercase();
    if let Some(existing) = headers
        .keys()
        .find(|key| key.to_lowercase() == lower)
        .cloned()
    {
        headers.insert(existing, value.to_string());
        return;
    }
    headers.insert(name.to_string(), value.to_string());
}

fn resolve_model(connection: &Connection, request: &ChatRequest) -> Result<String, ModelConfigError> {
    if let Some(model) = &request.model {
        if !model.is_empty() {
            return Ok(model.clone());
        }
    }
    if let Some(model) = &connection.model {
        if !model.is_empty() {
            return Ok(model.clone());
        }
    }
    Err(ModelConfigError::missing_model(
        "No model specified in request or connection",
    ))
}

fn path_safe_model(model: &str) -> bool {
    let mut chars = model.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric()) {
        return false;
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '-'))
}

fn build_chat_url(connection: &Connection, model: &str) -> Result<String, ModelConfigError> {
    let base = resolve_template(&connection.base_url_template, &connection.params);
    let mut path = resolve_template(&connection.messages_path_template, &connection.params);
    if path.contains("{model}") {
        if !path_safe_model(model) {
            return Err(ModelConfigError::invalid_param(format!(
                "Model \"{model}\" cannot be placed in a URL path"
            )));
        }
        path = fill_model(&path, model);
    }
    Ok(join_base_path(&base, &path))
}

fn append_alt_sse(url: &str) -> String {
    if url.contains('?') {
        format!("{url}&alt=sse")
    } else {
        format!("{url}?alt=sse")
    }
}

fn build_prepared(
    connection: &Connection,
    url: String,
    headers: HeaderMap,
    body: Map<String, Value>,
    upstream_stream: bool,
    model: String,
) -> PreparedChatRequest {
    let body_json = Value::Object(body);
    PreparedChatRequest {
        method: "POST".to_string(),
        url,
        headers,
        body: json_dumps(&body_json),
        body_json,
        upstream_stream,
        api_style: connection.api_style.clone(),
        model,
    }
}

// ---------------------------------------------------------------------------
// Anthropic Messages
// ---------------------------------------------------------------------------

fn anthropic_block(block: &ContentBlock) -> Result<Value, ModelConfigError> {
    match block {
        ContentBlock::Text { text } => Ok(json!({"type": "text", "text": text})),
        ContentBlock::Image {
            url,
            media_type,
            data,
        } => {
            if let Some(data) = data {
                let media_type = media_type.as_deref().unwrap_or("image/png");
                Ok(json!({
                    "type": "image",
                    "source": {"type": "base64", "media_type": media_type, "data": data}
                }))
            } else if let Some(url) = url {
                Ok(json!({"type": "image", "source": {"type": "url", "url": url}}))
            } else {
                Err(ModelConfigError::invalid_param(
                    "Image block must include \"url\" or \"data\"",
                ))
            }
        }
        ContentBlock::ToolUse { id, name, input } => Ok(json!({
            "type": "tool_use",
            "id": id,
            "name": name,
            "input": Value::Object(input.clone())
        })),
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            let content_value = match content {
                ToolResultContent::Text(text) => Value::String(text.clone()),
                ToolResultContent::Blocks(items) => Value::Array(
                    items
                        .iter()
                        .map(|text| json!({"type": "text", "text": text}))
                        .collect(),
                ),
            };
            let mut out = Map::new();
            out.insert("type".into(), Value::String("tool_result".into()));
            out.insert("tool_use_id".into(), Value::String(tool_use_id.clone()));
            out.insert("content".into(), content_value);
            if *is_error == Some(true) {
                out.insert("is_error".into(), Value::Bool(true));
            }
            Ok(Value::Object(out))
        }
        ContentBlock::Thinking {
            thinking,
            signature,
        } => Ok(json!({
            "type": "thinking",
            "thinking": thinking,
            "signature": signature.as_deref().unwrap_or("")
        })),
    }
}

fn anthropic_tool_choice(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => json!({"type": "auto"}),
        ToolChoice::None => json!({"type": "none"}),
        ToolChoice::Required => json!({"type": "any"}),
        ToolChoice::Tool { name } => json!({"type": "tool", "name": name}),
    }
}

fn prepare_anthropic(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    let mut messages: Vec<Value> = Vec::new();
    for message in &request.messages {
        match &message.content {
            MessageContent::Text(text) => {
                messages.push(json!({"role": &message.role, "content": text}));
            }
            MessageContent::Blocks(content_blocks) => {
                let mut blocks: Vec<Value> = Vec::new();
                for block in content_blocks {
                    blocks.push(anthropic_block(block)?);
                }
                let has_thinking = blocks
                    .iter()
                    .any(|block| block.get("type").and_then(Value::as_str) == Some("thinking"));
                if message.role == "assistant"
                    && connection.inject_missing_thinking_placeholder
                    && !has_thinking
                {
                    blocks.insert(
                        0,
                        json!({"type": "thinking", "thinking": "", "signature": ""}),
                    );
                }
                messages.push(json!({"role": &message.role, "content": blocks}));
            }
        }
    }
    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert(
        "max_tokens".into(),
        match &request.max_tokens {
            Some(value) => Value::Number(value.clone()),
            None => json!(1024),
        },
    );
    if let Some(system) = &request.system {
        if !system.is_empty() {
            body.insert("system".into(), Value::String(system.clone()));
        }
    }
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), Value::Bool(stream));
    if let Some(value) = &request.temperature {
        body.insert("temperature".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.top_p {
        body.insert("top_p".into(), Value::Number(value.clone()));
    }
    if let Some(stop) = &request.stop {
        body.insert(
            "stop_sequences".into(),
            Value::Array(stop.iter().cloned().map(Value::String).collect()),
        );
    }
    if let Some(effort) = &request.reasoning_effort {
        body.insert("output_config".into(), json!({"effort": effort}));
    }
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let items: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let mut item = Map::new();
                    item.insert("name".into(), Value::String(tool.name.clone()));
                    if let Some(description) = &tool.description {
                        item.insert("description".into(), Value::String(description.clone()));
                    }
                    let schema = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({"type": "object", "properties": {}}),
                    };
                    item.insert("input_schema".into(), schema);
                    Value::Object(item)
                })
                .collect();
            body.insert("tools".into(), Value::Array(items));
        }
    }
    if let Some(choice) = &request.tool_choice {
        body.insert("tool_choice".into(), anthropic_tool_choice(choice));
    }
    let mut headers = copy_headers(connection);
    set_header(
        &mut headers,
        "accept",
        if stream {
            "text/event-stream"
        } else {
            "application/json"
        },
    );
    let url = build_chat_url(connection, model)?;
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        stream,
        model.to_string(),
    ))
}

fn anthropic_stop_reason(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str) {
        Some("end_turn") => "end_turn".to_string(),
        Some("tool_use") => "tool_use".to_string(),
        Some("max_tokens") => "max_tokens".to_string(),
        Some("stop_sequence") => "stop_sequence".to_string(),
        Some("refusal") => "refusal".to_string(),
        Some("pause_turn") | None => "end_turn".to_string(),
        Some(_) => "other".to_string(),
    }
}

fn absorb_anthropic_usage(builder: &mut StreamBuilder, usage: &Map<String, Value>) {
    let mut update = UsageUpdate::default();
    update.input_tokens = usage.get("input_tokens").and_then(token_value);
    update.output_tokens = usage.get("output_tokens").and_then(token_value);
    update.cache_read_input_tokens = usage.get("cache_read_input_tokens").and_then(token_value);
    builder.set_usage(update);
}

fn parse_anthropic_response(
    connection: &Connection,
    root: &Map<String, Value>,
    fallback_model: &str,
) -> Result<ChatResponse, ModelConfigError> {
    if root.get("type").and_then(Value::as_str) == Some("error") || is_record_value(root.get("error"))
    {
        return Err(ModelConfigError::http_error(extract_error_message(
            root,
            "Anthropic upstream error",
        )));
    }
    let content = match root.get("content") {
        Some(Value::Array(items)) => items,
        _ => {
            return Err(ModelConfigError::invalid_response(
                "Anthropic response is missing content",
            ))
        }
    };
    let mut builder = StreamBuilder::new(connection, fallback_model);
    builder.update_identity(
        string_field(root, "id").as_deref(),
        string_field(root, "model").as_deref(),
    );
    for raw_block in content {
        let Some(block) = raw_block.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Anthropic response content block must be an object",
            ));
        };
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    builder.push_text_block(text);
                }
            }
            Some("thinking") => {
                let thinking = block
                    .get("thinking")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let signature = nonempty_string_field(block, "signature");
                if !thinking.is_empty() || signature.is_some() {
                    builder.push_thinking_block(thinking, signature.as_deref());
                }
            }
            Some("tool_use") => {
                let id_value = block.get("id").and_then(Value::as_str).unwrap_or("");
                let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                let tool_input = block
                    .get("input")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                builder.push_tool_block(id_value, name, tool_input);
            }
            _ => {}
        }
    }
    builder.set_stop_reason(&anthropic_stop_reason(root.get("stop_reason")));
    if let Some(usage) = root.get("usage").and_then(Value::as_object) {
        absorb_anthropic_usage(&mut builder, usage);
    }
    builder.finish_response(Some(Value::Object(root.clone())))
}

#[derive(Clone, Copy)]
enum AnthropicBlockRef {
    Text(usize),
    Thinking(usize),
    Tool(usize),
}

struct AnthropicDecoder {
    parser: SseParser,
    builder: StreamBuilder,
    block_map: HashMap<i64, AnthropicBlockRef>,
    ended: bool,
}

impl AnthropicDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        AnthropicDecoder {
            parser: SseParser::new(),
            builder: StreamBuilder::new(connection, model),
            block_map: HashMap::new(),
            ended: false,
        }
    }

    fn handle_frame(
        &mut self,
        event_name: Option<&str>,
        data: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if data.is_empty() {
            return Ok(());
        }
        let parsed_value = parse_json_text(data, "Anthropic stream")?;
        let Some(parsed) = parsed_value.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Anthropic stream frame must be a JSON object",
            ));
        };
        let frame_type = match parsed.get("type").and_then(Value::as_str) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => event_name.unwrap_or("").to_string(),
        };
        match frame_type.as_str() {
            "message_start" => {
                let empty = Map::new();
                let message = parsed
                    .get("message")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                self.builder.update_identity(
                    string_field(message, "id").as_deref(),
                    string_field(message, "model").as_deref(),
                );
                if let Some(usage) = message.get("usage").and_then(Value::as_object) {
                    absorb_anthropic_usage(&mut self.builder, usage);
                }
                self.builder.ensure_started(events);
            }
            "content_block_start" => {
                let index = number_field(parsed, "index", 0);
                let empty = Map::new();
                let block = parsed
                    .get("content_block")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                match block.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text" => {
                        let block_index = self.builder.add_text_block();
                        self.block_map
                            .insert(index, AnthropicBlockRef::Text(block_index));
                        if let Some(text) = block.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder.append_text(block_index, text, events)?;
                            }
                        }
                    }
                    "thinking" => {
                        let block_index = self.builder.add_thinking_block();
                        self.block_map
                            .insert(index, AnthropicBlockRef::Thinking(block_index));
                        if let Some(thinking) = block.get("thinking").and_then(Value::as_str) {
                            if !thinking.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder
                                    .append_thinking(block_index, thinking, events)?;
                            }
                        }
                        if let Some(signature) = block.get("signature").and_then(Value::as_str) {
                            if !signature.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder
                                    .set_signature(block_index, signature, events)?;
                            }
                        }
                    }
                    "tool_use" => {
                        let id_value = match block.get("id").and_then(Value::as_str) {
                            Some(value) if !value.is_empty() => value.to_string(),
                            _ => format!("call_{}", self.builder.tool_block_count()),
                        };
                        let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                        self.builder.ensure_started(events);
                        let block_index = self.builder.start_tool(&id_value, name, events);
                        self.block_map
                            .insert(index, AnthropicBlockRef::Tool(block_index));
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = number_field(parsed, "index", 0);
                let empty = Map::new();
                let delta = parsed
                    .get("delta")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                let entry = self.block_map.get(&index).copied();
                match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => {
                        let text = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        if !text.is_empty() {
                            let block_index = match entry {
                                Some(AnthropicBlockRef::Text(block_index)) => block_index,
                                _ => {
                                    let block_index = self.builder.add_text_block();
                                    self.block_map
                                        .insert(index, AnthropicBlockRef::Text(block_index));
                                    block_index
                                }
                            };
                            self.builder.ensure_started(events);
                            self.builder.append_text(block_index, text, events)?;
                        }
                    }
                    "thinking_delta" => {
                        let thinking = delta
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !thinking.is_empty() {
                            let block_index = match entry {
                                Some(AnthropicBlockRef::Thinking(block_index)) => block_index,
                                _ => {
                                    let block_index = self.builder.add_thinking_block();
                                    self.block_map.insert(
                                        index,
                                        AnthropicBlockRef::Thinking(block_index),
                                    );
                                    block_index
                                }
                            };
                            self.builder.ensure_started(events);
                            self.builder
                                .append_thinking(block_index, thinking, events)?;
                        }
                    }
                    "signature_delta" => {
                        let signature = delta
                            .get("signature")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !signature.is_empty() {
                            let block_index = match entry {
                                Some(AnthropicBlockRef::Thinking(block_index)) => block_index,
                                _ => {
                                    let block_index = self.builder.add_thinking_block();
                                    self.block_map.insert(
                                        index,
                                        AnthropicBlockRef::Thinking(block_index),
                                    );
                                    block_index
                                }
                            };
                            self.builder.ensure_started(events);
                            self.builder
                                .set_signature(block_index, signature, events)?;
                        }
                    }
                    "input_json_delta" => {
                        let partial = delta
                            .get("partial_json")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !partial.is_empty() {
                            if let Some(AnthropicBlockRef::Tool(block_index)) = entry {
                                self.builder.append_tool_args(block_index, partial, events)?;
                            }
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                let empty = Map::new();
                let delta = parsed
                    .get("delta")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                if let Some(stop_reason) = delta.get("stop_reason") {
                    if !stop_reason.is_null() {
                        let mapped = anthropic_stop_reason(Some(stop_reason));
                        self.builder.set_stop_reason(&mapped);
                    }
                }
                if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
                    absorb_anthropic_usage(&mut self.builder, usage);
                }
            }
            "message_stop" => {
                self.builder.finish_events(events, None)?;
                self.ended = true;
            }
            "error" => {
                return Err(ModelConfigError::http_error(extract_error_message(
                    parsed,
                    "Anthropic stream error",
                )));
            }
            _ => {}
        }
        Ok(())
    }
}

impl ChatStreamDecoder for AnthropicDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        if !self.ended {
            self.builder.finish_events(&mut events, None)?;
            self.ended = true;
        }
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// OpenAI Responses
// ---------------------------------------------------------------------------

fn responses_tool_choice(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => json!("auto"),
        ToolChoice::None => json!("none"),
        ToolChoice::Required => json!("required"),
        ToolChoice::Tool { name } => json!({"type": "function", "name": name}),
    }
}

fn flush_message_item(items: &mut Vec<Value>, role: &str, parts: &mut Vec<Value>) {
    if !parts.is_empty() {
        items.push(json!({
            "type": "message",
            "role": role,
            "content": std::mem::take(parts)
        }));
    }
}

fn responses_input(
    request: &ChatRequest,
    expose_reasoning: bool,
) -> Result<Vec<Value>, ModelConfigError> {
    let mut items: Vec<Value> = Vec::new();
    for message in &request.messages {
        let role = message.role.as_str();
        match &message.content {
            MessageContent::Text(text) => {
                let part_type = if role == "assistant" {
                    "output_text"
                } else {
                    "input_text"
                };
                items.push(json!({
                    "type": "message",
                    "role": role,
                    "content": [{"type": part_type, "text": text}]
                }));
            }
            MessageContent::Blocks(blocks) => {
                let mut parts: Vec<Value> = Vec::new();
                for block in blocks {
                    match block {
                        ContentBlock::Text { text } => {
                            let part_type = if role == "assistant" {
                                "output_text"
                            } else {
                                "input_text"
                            };
                            parts.push(json!({"type": part_type, "text": text}));
                        }
                        ContentBlock::Image {
                            url,
                            media_type,
                            data,
                        } => {
                            if role == "assistant" {
                                continue;
                            }
                            let image_url = block_image_to_url(&ContentBlock::Image {
                                url: url.clone(),
                                media_type: media_type.clone(),
                                data: data.clone(),
                            })?;
                            parts.push(json!({"type": "input_image", "image_url": image_url}));
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            flush_message_item(&mut items, role, &mut parts);
                            items.push(json!({
                                "type": "function_call",
                                "call_id": id,
                                "name": name,
                                "arguments": json_dumps(&Value::Object(input.clone()))
                            }));
                        }
                        ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            is_error,
                        } => {
                            flush_message_item(&mut items, role, &mut parts);
                            let mut output = tool_result_text(content);
                            if *is_error == Some(true) {
                                output = format!("Error: {output}");
                            }
                            items.push(json!({
                                "type": "function_call_output",
                                "call_id": tool_use_id,
                                "output": output
                            }));
                        }
                        ContentBlock::Thinking {
                            thinking,
                            signature,
                        } => {
                            if expose_reasoning {
                                if let Some(signature) = signature {
                                    if !signature.is_empty() {
                                        flush_message_item(&mut items, role, &mut parts);
                                        let summary = if !thinking.is_empty() {
                                            vec![json!({"type": "summary_text", "text": thinking})]
                                        } else {
                                            Vec::new()
                                        };
                                        items.push(json!({
                                            "type": "reasoning",
                                            "encrypted_content": signature,
                                            "summary": summary
                                        }));
                                    }
                                }
                            }
                        }
                    }
                }
                flush_message_item(&mut items, role, &mut parts);
            }
        }
    }
    Ok(items)
}

fn prepare_responses(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    let is_codex = connection.auth_type == AuthType::ChatgptOauth;
    let upstream_stream = is_codex || stream;
    let effort = request
        .reasoning_effort
        .as_deref()
        .or(connection.default_reasoning_effort.as_deref());
    let instructions: Option<String> = if is_codex {
        Some(request.system.clone().unwrap_or_default())
    } else {
        request
            .system
            .clone()
            .filter(|system| !system.is_empty())
    };
    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert(
        "stream".into(),
        Value::Bool(if is_codex { true } else { stream }),
    );
    body.insert("store".into(), Value::Bool(false));
    if connection.expose_reasoning {
        body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    }
    if let Some(instructions) = instructions {
        body.insert("instructions".into(), Value::String(instructions));
    }
    body.insert(
        "input".into(),
        Value::Array(responses_input(request, connection.expose_reasoning)?),
    );
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let items: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let mut item = Map::new();
                    item.insert("type".into(), Value::String("function".into()));
                    item.insert("name".into(), Value::String(tool.name.clone()));
                    if let Some(description) = &tool.description {
                        item.insert("description".into(), Value::String(description.clone()));
                    }
                    let parameters = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({}),
                    };
                    item.insert("parameters".into(), parameters);
                    Value::Object(item)
                })
                .collect();
            body.insert("tools".into(), Value::Array(items));
        }
    }
    if let Some(choice) = &request.tool_choice {
        body.insert("tool_choice".into(), responses_tool_choice(choice));
    }
    if !is_codex {
        if let Some(value) = &request.temperature {
            body.insert("temperature".into(), Value::Number(value.clone()));
        }
    }
    if let Some(value) = &request.top_p {
        body.insert("top_p".into(), Value::Number(value.clone()));
    }
    if !is_codex {
        if let Some(value) = &request.max_tokens {
            body.insert("max_output_tokens".into(), Value::Number(value.clone()));
        }
    }
    if let Some(effort) = effort {
        body.insert("reasoning".into(), json!({"effort": effort}));
    }
    let mut headers = copy_headers(connection);
    set_header(
        &mut headers,
        "accept",
        if upstream_stream {
            "text/event-stream"
        } else {
            "application/json"
        },
    );
    let url = build_chat_url(connection, model)?;
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        upstream_stream,
        model.to_string(),
    ))
}

fn map_responses_status(status: Option<&str>, incomplete: Option<&Value>) -> String {
    match status {
        Some("completed") => "end_turn".to_string(),
        Some("incomplete") | Some("truncated") => {
            let reason = incomplete
                .and_then(Value::as_object)
                .and_then(|details| details.get("reason"));
            match reason {
                Some(Value::String(reason)) if reason == "content_filter" => {
                    "content_filter".to_string()
                }
                Some(Value::String(reason)) if reason == "refusal" => "refusal".to_string(),
                None | Some(Value::Null) => "max_tokens".to_string(),
                Some(Value::String(reason))
                    if matches!(reason.as_str(), "max_output_tokens" | "max_tokens" | "none") =>
                {
                    "max_tokens".to_string()
                }
                _ => "end_turn".to_string(),
            }
        }
        Some("cancelled") | Some("canceled") => "end_turn".to_string(),
        Some("failed") => "other".to_string(),
        _ => "end_turn".to_string(),
    }
}

fn absorb_responses_usage(builder: &mut StreamBuilder, usage: &Map<String, Value>) {
    let input_tokens = usage.get("input_tokens").and_then(token_value);
    let output_tokens = usage.get("output_tokens").and_then(token_value);
    let total = usage.get("total_tokens").and_then(token_value);
    let input_details = usage
        .get("input_tokens_details")
        .and_then(Value::as_object);
    let prompt_details = usage
        .get("prompt_tokens_details")
        .and_then(Value::as_object);
    let output_details = usage
        .get("output_tokens_details")
        .and_then(Value::as_object);
    let mut cache = usage.get("cache_read_input_tokens").and_then(token_value);
    if cache.is_none() {
        cache = input_details
            .and_then(|details| details.get("cached_tokens"))
            .and_then(token_value);
    }
    if cache.is_none() {
        cache = prompt_details
            .and_then(|details| details.get("cached_tokens"))
            .and_then(token_value);
    }
    let reasoning = output_details
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(token_value);
    let mut update = UsageUpdate::default();
    update.input_tokens = input_tokens;
    update.output_tokens = output_tokens;
    update.total_tokens = total;
    update.cache_read_input_tokens = cache;
    update.reasoning_tokens = reasoning;
    builder.set_usage(update);
}

fn responses_reasoning_text(item: &Map<String, Value>) -> String {
    let mut summary_parts: Vec<&str> = Vec::new();
    if let Some(Value::Array(summary)) = item.get("summary") {
        for entry in summary {
            if let Some(entry) = entry.as_object() {
                if let Some(text) = entry.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        summary_parts.push(text);
                    }
                }
            }
        }
    }
    let summary_text = summary_parts.join("\n");
    if !summary_text.is_empty() {
        return summary_text;
    }
    let mut content_parts: Vec<&str> = Vec::new();
    if let Some(Value::Array(content)) = item.get("content") {
        for entry in content {
            if let Some(entry) = entry.as_object() {
                if entry.get("type").and_then(Value::as_str) == Some("reasoning_text") {
                    if let Some(text) = entry.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            content_parts.push(text);
                        }
                    }
                }
            }
        }
    }
    content_parts.join("\n")
}

fn add_responses_item(
    builder: &mut StreamBuilder,
    item: &Map<String, Value>,
    expose_reasoning: bool,
) -> Result<(), ModelConfigError> {
    match item.get("type").and_then(Value::as_str) {
        Some("message") => {
            let Some(Value::Array(content)) = item.get("content") else {
                return Ok(());
            };
            let mut text_parts: Vec<&str> = Vec::new();
            for part in content {
                if let Some(part) = part.as_object() {
                    if part.get("type").and_then(Value::as_str) == Some("output_text") {
                        if let Some(text) = part.get("text").and_then(Value::as_str) {
                            text_parts.push(text);
                        }
                    }
                }
            }
            let text = text_parts.join("");
            if !text.is_empty() {
                builder.push_text_block(&text);
            }
        }
        Some("function_call") => {
            let call_id = nonempty_string_field(item, "call_id")
                .or_else(|| nonempty_string_field(item, "id"))
                .unwrap_or_else(|| "call_unknown".to_string());
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            let raw_args = match item.get("arguments") {
                Some(Value::String(arguments)) => arguments.clone(),
                Some(value) if !value.is_null() => json_dumps(value),
                _ => String::new(),
            };
            let tool_input = parse_tool_args(&raw_args, "Responses function_call")?;
            builder.push_tool_block(&call_id, name, tool_input);
        }
        Some("reasoning") => {
            if !expose_reasoning {
                return Ok(());
            }
            let thinking = responses_reasoning_text(item);
            let signature = nonempty_string_field(item, "encrypted_content");
            if !thinking.is_empty() || signature.is_some() {
                builder.push_thinking_block(&thinking, signature.as_deref());
            }
        }
        _ => {}
    }
    Ok(())
}

fn parse_responses_response(
    connection: &Connection,
    root: &Map<String, Value>,
    fallback_model: &str,
) -> Result<ChatResponse, ModelConfigError> {
    if root.get("status").and_then(Value::as_str) == Some("failed")
        || (is_record_value(root.get("error"))
            && !matches!(root.get("output"), Some(Value::Array(_))))
    {
        return Err(ModelConfigError::http_error(extract_error_message(
            root,
            "Responses upstream error",
        )));
    }
    let output = match root.get("output") {
        Some(Value::Array(items)) => items,
        _ => {
            return Err(ModelConfigError::invalid_response(
                "Responses response is missing output",
            ))
        }
    };
    let mut builder = StreamBuilder::new(connection, fallback_model);
    builder.update_identity(
        string_field(root, "id").as_deref(),
        string_field(root, "model").as_deref(),
    );
    for item in output {
        if let Some(item) = item.as_object() {
            add_responses_item(&mut builder, item, connection.expose_reasoning)?;
        }
    }
    builder.set_stop_reason(&map_responses_status(
        root.get("status").and_then(Value::as_str),
        root.get("incomplete_details"),
    ));
    if let Some(usage) = root.get("usage").and_then(Value::as_object) {
        absorb_responses_usage(&mut builder, usage);
    }
    builder.finish_response(Some(Value::Object(root.clone())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResponsesEntryKind {
    Text,
    Thinking,
    Tool,
}

#[derive(Clone, Copy)]
struct ResponsesEntry {
    kind: ResponsesEntryKind,
    block_index: usize,
    delta_seen: bool,
}

struct ResponsesDecoder {
    parser: SseParser,
    builder: StreamBuilder,
    expose: bool,
    entries: HashMap<i64, ResponsesEntry>,
    ended: bool,
}

impl ResponsesDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        ResponsesDecoder {
            parser: SseParser::new(),
            builder: StreamBuilder::new(connection, model),
            expose: connection.expose_reasoning,
            entries: HashMap::new(),
            ended: false,
        }
    }

    fn get_text_entry(&mut self, index: i64, events: &mut Vec<StreamEvent>) -> usize {
        if let Some(entry) = self.entries.get(&index) {
            if entry.kind == ResponsesEntryKind::Text {
                return entry.block_index;
            }
        }
        self.builder.ensure_started(events);
        let block_index = self.builder.add_text_block();
        self.entries.insert(
            index,
            ResponsesEntry {
                kind: ResponsesEntryKind::Text,
                block_index,
                delta_seen: false,
            },
        );
        block_index
    }

    fn get_thinking_entry(&mut self, index: i64, events: &mut Vec<StreamEvent>) -> usize {
        if let Some(entry) = self.entries.get(&index) {
            if entry.kind == ResponsesEntryKind::Thinking {
                return entry.block_index;
            }
        }
        self.builder.ensure_started(events);
        let block_index = self.builder.add_thinking_block();
        self.entries.insert(
            index,
            ResponsesEntry {
                kind: ResponsesEntryKind::Thinking,
                block_index,
                delta_seen: false,
            },
        );
        block_index
    }

    fn get_tool_entry(
        &mut self,
        index: i64,
        call_id: &str,
        name: &str,
        events: &mut Vec<StreamEvent>,
    ) -> usize {
        if let Some(entry) = self.entries.get(&index) {
            if entry.kind == ResponsesEntryKind::Tool {
                return entry.block_index;
            }
        }
        self.builder.ensure_started(events);
        let block_index = self.builder.start_tool(call_id, name, events);
        self.entries.insert(
            index,
            ResponsesEntry {
                kind: ResponsesEntryKind::Tool,
                block_index,
                delta_seen: false,
            },
        );
        block_index
    }

    fn handle_frame(
        &mut self,
        event_name: Option<&str>,
        data: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if data.is_empty() || data.trim() == "[DONE]" {
            return Ok(());
        }
        let parsed_value = parse_json_text(data, "Responses stream")?;
        let Some(parsed) = parsed_value.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Responses stream frame must be a JSON object",
            ));
        };
        let event_type = match event_name {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => parsed
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        };
        match event_type.as_str() {
            "response.created" => {
                let empty = Map::new();
                let response = parsed
                    .get("response")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                self.builder.update_identity(
                    string_field(response, "id").as_deref(),
                    string_field(response, "model").as_deref(),
                );
                self.builder.ensure_started(events);
            }
            "response.in_progress" => {
                let empty = Map::new();
                let response = parsed
                    .get("response")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                self.builder.update_identity(
                    string_field(response, "id").as_deref(),
                    string_field(response, "model").as_deref(),
                );
            }
            "response.output_item.added" => {
                let index = number_field(parsed, "output_index", 0);
                let empty = Map::new();
                let item = parsed
                    .get("item")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                match item.get("type").and_then(Value::as_str) {
                    Some("message") => {
                        self.builder.ensure_started(events);
                        let block_index = self.builder.add_text_block();
                        self.entries.insert(
                            index,
                            ResponsesEntry {
                                kind: ResponsesEntryKind::Text,
                                block_index,
                                delta_seen: false,
                            },
                        );
                    }
                    Some("function_call") => {
                        let call_id = nonempty_string_field(item, "call_id")
                            .or_else(|| nonempty_string_field(item, "id"))
                            .unwrap_or_else(|| "call_unknown".to_string());
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                        let block_index =
                            self.get_tool_entry(index, &call_id, name, events);
                        if let Some(arguments) = item.get("arguments").and_then(Value::as_str) {
                            if !arguments.is_empty() {
                                self.builder
                                    .append_tool_args(block_index, arguments, events)?;
                                if let Some(entry) = self.entries.get_mut(&index) {
                                    entry.delta_seen = true;
                                }
                            }
                        }
                    }
                    Some("reasoning") => {
                        if self.expose {
                            self.builder.ensure_started(events);
                            let block_index = self.builder.add_thinking_block();
                            self.entries.insert(
                                index,
                                ResponsesEntry {
                                    kind: ResponsesEntryKind::Thinking,
                                    block_index,
                                    delta_seen: false,
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                let index = number_field(parsed, "output_index", 0);
                let delta = parsed.get("delta").and_then(Value::as_str).unwrap_or("");
                if !delta.is_empty() {
                    let block_index = match self.entries.get(&index).copied() {
                        Some(entry) if entry.kind != ResponsesEntryKind::Text => None,
                        Some(entry) => Some(entry.block_index),
                        None => Some(self.get_text_entry(index, events)),
                    };
                    if let Some(block_index) = block_index {
                        self.builder.ensure_started(events);
                        self.builder.append_text(block_index, delta, events)?;
                        if let Some(entry) = self.entries.get_mut(&index) {
                            entry.delta_seen = true;
                        }
                    }
                }
            }
            "response.function_call_arguments.delta" => {
                let index = number_field(parsed, "output_index", 0);
                let delta = parsed.get("delta").and_then(Value::as_str).unwrap_or("");
                if !delta.is_empty() {
                    if let Some(entry) = self.entries.get(&index).copied() {
                        if entry.kind == ResponsesEntryKind::Tool {
                            self.builder.ensure_started(events);
                            self.builder
                                .append_tool_args(entry.block_index, delta, events)?;
                            if let Some(stored) = self.entries.get_mut(&index) {
                                stored.delta_seen = true;
                            }
                        }
                    }
                }
            }
            "response.function_call_arguments.done" => {
                let index = number_field(parsed, "output_index", 0);
                let args = parsed
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(entry) = self.entries.get(&index).copied() {
                    if entry.kind == ResponsesEntryKind::Tool
                        && !entry.delta_seen
                        && !args.is_empty()
                    {
                        self.builder.ensure_started(events);
                        self.builder
                            .append_tool_args(entry.block_index, args, events)?;
                        if let Some(stored) = self.entries.get_mut(&index) {
                            stored.delta_seen = true;
                        }
                    }
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if self.expose {
                    let index = number_field(parsed, "output_index", 0);
                    let delta = parsed.get("delta").and_then(Value::as_str).unwrap_or("");
                    if !delta.is_empty() {
                        let block_index = match self.entries.get(&index).copied() {
                            Some(entry) if entry.kind != ResponsesEntryKind::Thinking => None,
                            Some(entry) => Some(entry.block_index),
                            None => Some(self.get_thinking_entry(index, events)),
                        };
                        if let Some(block_index) = block_index {
                            self.builder.ensure_started(events);
                            self.builder
                                .append_thinking(block_index, delta, events)?;
                            if let Some(entry) = self.entries.get_mut(&index) {
                                entry.delta_seen = true;
                            }
                        }
                    }
                }
            }
            "response.output_item.done" => {
                let index = number_field(parsed, "output_index", 0);
                let empty = Map::new();
                let item = parsed
                    .get("item")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                match item.get("type").and_then(Value::as_str) {
                    Some("message") => {
                        let block_index = match self.entries.get(&index).copied() {
                            Some(entry) if entry.kind == ResponsesEntryKind::Text => {
                                entry.block_index
                            }
                            _ => self.get_text_entry(index, events),
                        };
                        if !self
                            .entries
                            .get(&index)
                            .map(|entry| entry.delta_seen)
                            .unwrap_or(false)
                        {
                            let mut text_parts: Vec<&str> = Vec::new();
                            if let Some(Value::Array(content)) = item.get("content") {
                                for part in content {
                                    if let Some(part) = part.as_object() {
                                        if part.get("type").and_then(Value::as_str)
                                            == Some("output_text")
                                        {
                                            if let Some(text) =
                                                part.get("text").and_then(Value::as_str)
                                            {
                                                text_parts.push(text);
                                            }
                                        }
                                    }
                                }
                            }
                            let text = text_parts.join("");
                            if !text.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder.append_text(block_index, &text, events)?;
                            }
                            if let Some(entry) = self.entries.get_mut(&index) {
                                entry.delta_seen = true;
                            }
                        }
                    }
                    Some("function_call") => {
                        let call_id = nonempty_string_field(item, "call_id")
                            .or_else(|| nonempty_string_field(item, "id"))
                            .unwrap_or_else(|| "call_unknown".to_string());
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                        let block_index = match self.entries.get(&index).copied() {
                            Some(entry) if entry.kind == ResponsesEntryKind::Tool => {
                                entry.block_index
                            }
                            _ => self.get_tool_entry(index, &call_id, name, events),
                        };
                        if !self
                            .entries
                            .get(&index)
                            .map(|entry| entry.delta_seen)
                            .unwrap_or(false)
                        {
                            let args = item
                                .get("arguments")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            if !args.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder.append_tool_args(block_index, args, events)?;
                            }
                            if let Some(entry) = self.entries.get_mut(&index) {
                                entry.delta_seen = true;
                            }
                        }
                    }
                    Some("reasoning") if self.expose => {
                        let block_index = match self.entries.get(&index).copied() {
                            Some(entry) if entry.kind == ResponsesEntryKind::Thinking => {
                                entry.block_index
                            }
                            _ => self.get_thinking_entry(index, events),
                        };
                        if !self
                            .entries
                            .get(&index)
                            .map(|entry| entry.delta_seen)
                            .unwrap_or(false)
                        {
                            let thinking = responses_reasoning_text(item);
                            if !thinking.is_empty() {
                                self.builder.ensure_started(events);
                                self.builder
                                    .append_thinking(block_index, &thinking, events)?;
                            }
                            if let Some(entry) = self.entries.get_mut(&index) {
                                entry.delta_seen = true;
                            }
                        }
                        if let Some(signature) = nonempty_string_field(item, "encrypted_content")
                        {
                            self.builder.ensure_started(events);
                            self.builder
                                .set_signature(block_index, &signature, events)?;
                        }
                    }
                    _ => {}
                }
            }
            "response.completed" | "response.incomplete" => {
                let empty = Map::new();
                let response = parsed
                    .get("response")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                self.builder.update_identity(
                    string_field(response, "id").as_deref(),
                    string_field(response, "model").as_deref(),
                );
                if let Some(usage) = response.get("usage").and_then(Value::as_object) {
                    absorb_responses_usage(&mut self.builder, usage);
                }
                if !self.builder.has_content() {
                    if let Some(Value::Array(output)) = response.get("output") {
                        for item in output {
                            if let Some(item) = item.as_object() {
                                add_responses_item(&mut self.builder, item, self.expose)?;
                            }
                        }
                    }
                }
                let status = match response.get("status").and_then(Value::as_str) {
                    Some(status) => status.to_string(),
                    None => {
                        if event_type == "response.incomplete" {
                            "incomplete".to_string()
                        } else {
                            "completed".to_string()
                        }
                    }
                };
                let stop = map_responses_status(
                    Some(&status),
                    response.get("incomplete_details"),
                );
                self.builder.finish_events(events, Some(&stop))?;
                self.ended = true;
            }
            "response.failed" | "error" => {
                let empty = Map::new();
                let source = parsed
                    .get("response")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                let source = if parsed.get("response").map(Value::is_object).unwrap_or(false) {
                    source
                } else {
                    parsed
                };
                return Err(ModelConfigError::http_error(extract_error_message(
                    source,
                    "Responses upstream error",
                )));
            }
            _ => {}
        }
        Ok(())
    }
}

impl ChatStreamDecoder for ResponsesDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        if !self.ended {
            self.builder.finish_events(&mut events, None)?;
            self.ended = true;
        }
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// OpenAI Chat Completions
// ---------------------------------------------------------------------------

fn is_cloudflare_host(url: &str) -> bool {
    let Some(scheme_end) = url.find("://") else {
        return false;
    };
    let scheme = &url[..scheme_end];
    let mut scheme_chars = scheme.chars();
    match scheme_chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    if !scheme_chars
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'))
    {
        return false;
    }
    let rest = &url[scheme_end + 3..];
    let authority_end = rest
        .find(|ch| ch == '/' || ch == '?' || ch == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority.to_lowercase();
    let host = if host.starts_with('[') {
        host
    } else if let Some(colon) = host.find(':') {
        host[..colon].to_string()
    } else {
        host
    };
    host == "api.cloudflare.com"
}

fn collapse_chat_parts(parts: Vec<Value>) -> Value {
    if parts.len() == 1 {
        if let Some(part) = parts[0].as_object() {
            if part.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(Value::String(text)) = part.get("text") {
                    return Value::String(text.clone());
                }
            }
        }
    }
    Value::Array(parts)
}

fn convert_chat_messages(
    request: &ChatRequest,
    url: &str,
) -> Result<Vec<Value>, ModelConfigError> {
    let mut messages: Vec<Value> = Vec::new();
    if let Some(system) = &request.system {
        if !system.is_empty() {
            messages.push(json!({"role": "system", "content": system}));
        }
    }
    let allow_null_content = !is_cloudflare_host(url);
    for message in &request.messages {
        match &message.content {
            MessageContent::Text(text) => {
                messages.push(json!({"role": &message.role, "content": text}));
            }
            MessageContent::Blocks(blocks) => {
                let mut parts: Vec<Value> = Vec::new();
                let mut tool_calls: Vec<Value> = Vec::new();
                let mut tool_results: Vec<Value> = Vec::new();
                for block in blocks {
                    match block {
                        ContentBlock::Text { text } => {
                            parts.push(json!({"type": "text", "text": text}));
                        }
                        ContentBlock::Image {
                            url,
                            media_type,
                            data,
                        } => {
                            let image_url = block_image_to_url(&ContentBlock::Image {
                                url: url.clone(),
                                media_type: media_type.clone(),
                                data: data.clone(),
                            })?;
                            parts.push(json!({"type": "image_url", "image_url": {"url": image_url}}));
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": json_dumps(&Value::Object(input.clone()))
                                }
                            }));
                        }
                        ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } => {
                            tool_results.push(json!({
                                "role": "tool",
                                "tool_call_id": tool_use_id,
                                "content": tool_result_text(content)
                            }));
                        }
                        ContentBlock::Thinking { .. } => {}
                    }
                }
                if message.role == "assistant" {
                    let mut msg = Map::new();
                    msg.insert("role".into(), Value::String("assistant".into()));
                    let content = if !parts.is_empty() {
                        collapse_chat_parts(parts)
                    } else if tool_calls.is_empty() {
                        Value::String(String::new())
                    } else if allow_null_content {
                        Value::Null
                    } else {
                        Value::String(String::new())
                    };
                    msg.insert("content".into(), content);
                    if !tool_calls.is_empty() {
                        msg.insert("tool_calls".into(), Value::Array(tool_calls));
                    }
                    messages.push(Value::Object(msg));
                    messages.extend(tool_results);
                } else {
                    if !parts.is_empty() {
                        messages.push(json!({
                            "role": "user",
                            "content": collapse_chat_parts(parts)
                        }));
                    }
                    messages.extend(tool_results);
                }
            }
        }
    }
    Ok(messages)
}

fn chat_tool_choice(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => json!("auto"),
        ToolChoice::None => json!("none"),
        ToolChoice::Required => json!("required"),
        ToolChoice::Tool { name } => json!({"type": "function", "function": {"name": name}}),
    }
}

fn prepare_chat_completions(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    let url = build_chat_url(connection, model)?;
    let effort = request
        .reasoning_effort
        .as_deref()
        .or(connection.default_reasoning_effort.as_deref());
    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert(
        "messages".into(),
        Value::Array(convert_chat_messages(request, &url)?),
    );
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let items: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let mut function = Map::new();
                    function.insert("name".into(), Value::String(tool.name.clone()));
                    if let Some(description) = &tool.description {
                        function.insert("description".into(), Value::String(description.clone()));
                    }
                    let parameters = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({"type": "object", "properties": {}}),
                    };
                    function.insert("parameters".into(), parameters);
                    json!({"type": "function", "function": Value::Object(function)})
                })
                .collect();
            body.insert("tools".into(), Value::Array(items));
        }
    }
    if let Some(choice) = &request.tool_choice {
        body.insert("tool_choice".into(), chat_tool_choice(choice));
    }
    if let Some(value) = &request.max_tokens {
        body.insert("max_tokens".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.temperature {
        body.insert("temperature".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.top_p {
        body.insert("top_p".into(), Value::Number(value.clone()));
    }
    if let Some(stop) = &request.stop {
        body.insert(
            "stop".into(),
            Value::Array(stop.iter().cloned().map(Value::String).collect()),
        );
    }
    if let Some(effort) = effort {
        body.insert("reasoning_effort".into(), Value::String(effort.to_string()));
    }
    body.insert("stream".into(), Value::Bool(stream));
    if stream {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    let mut headers = copy_headers(connection);
    set_header(
        &mut headers,
        "accept",
        if stream {
            "text/event-stream"
        } else {
            "application/json"
        },
    );
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        stream,
        model.to_string(),
    ))
}

fn chat_stop_reason(value: Option<&str>) -> String {
    match value {
        Some("length") => "max_tokens".to_string(),
        Some("tool_calls") | Some("function_call") => "tool_use".to_string(),
        Some("content_filter") => "refusal".to_string(),
        _ => "end_turn".to_string(),
    }
}

fn chat_usage_update(usage: &Map<String, Value>) -> UsageUpdate {
    let mut update = UsageUpdate::default();
    update.input_tokens = usage.get("prompt_tokens").and_then(token_value);
    update.output_tokens = usage.get("completion_tokens").and_then(token_value);
    update.total_tokens = usage.get("total_tokens").and_then(token_value);
    let prompt_details = usage
        .get("prompt_tokens_details")
        .and_then(Value::as_object);
    let completion_details = usage
        .get("completion_tokens_details")
        .and_then(Value::as_object);
    update.cache_read_input_tokens = prompt_details
        .and_then(|details| details.get("cached_tokens"))
        .and_then(token_value);
    update.reasoning_tokens = completion_details
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(token_value);
    update
}

fn absorb_chat_usage(builder: &mut StreamBuilder, usage: &Map<String, Value>, skip_zero: bool) {
    let update = chat_usage_update(usage);
    if skip_zero {
        let existing = builder.get_usage();
        let all_zero = update.input_tokens.unwrap_or(0) == 0
            && update.output_tokens.unwrap_or(0) == 0
            && update.total_tokens.unwrap_or(0) == 0
            && update.cache_read_input_tokens.unwrap_or(0) == 0
            && update.reasoning_tokens.unwrap_or(0) == 0;
        let has_existing = existing.input_tokens.unwrap_or(0) > 0
            || existing.output_tokens.unwrap_or(0) > 0
            || existing.total_tokens.unwrap_or(0) > 0;
        if all_zero && has_existing {
            return;
        }
    }
    builder.set_usage(update);
}

fn parse_chat_completions_response(
    connection: &Connection,
    root: &Map<String, Value>,
    fallback_model: &str,
) -> Result<ChatResponse, ModelConfigError> {
    if is_non_null(root, "error") {
        return Err(ModelConfigError::http_error(extract_error_message(
            root,
            "Chat upstream error",
        )));
    }
    let choices = match root.get("choices") {
        Some(Value::Array(items)) if !items.is_empty() => items,
        _ => {
            return Err(ModelConfigError::invalid_response(
                "Chat response is missing choices",
            ))
        }
    };
    let Some(choice) = choices[0].as_object() else {
        return Err(ModelConfigError::invalid_response(
            "Chat response is missing message",
        ));
    };
    let Some(message) = choice.get("message").and_then(Value::as_object) else {
        return Err(ModelConfigError::invalid_response(
            "Chat response is missing message",
        ));
    };
    let mut builder = StreamBuilder::new(connection, fallback_model);
    builder.update_identity(
        string_field(root, "id").as_deref(),
        string_field(root, "model").as_deref(),
    );
    if connection.expose_reasoning {
        if let Some(reasoning) = message.get("reasoning_content").and_then(Value::as_str) {
            if !reasoning.is_empty() {
                builder.push_thinking_block(reasoning, None);
            }
        }
    }
    match message.get("content") {
        Some(Value::String(text)) => {
            if !text.is_empty() {
                builder.push_text_block(text);
            }
        }
        Some(Value::Array(parts)) => {
            for part in parts {
                if let Some(part) = part.as_object() {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            builder.push_text_block(text);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    if let Some(Value::Array(tool_calls)) = message.get("tool_calls") {
        for (index, tool_call) in tool_calls.iter().enumerate() {
            let Some(tool_call) = tool_call.as_object() else {
                return Err(ModelConfigError::invalid_response(
                    "Chat response tool_call must be an object",
                ));
            };
            let id_value = match tool_call.get("id").and_then(Value::as_str) {
                Some(value) if !value.is_empty() => value.to_string(),
                _ => format!("call_{index}"),
            };
            let empty = Map::new();
            let function = tool_call
                .get("function")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let name = function.get("name").and_then(Value::as_str).unwrap_or("");
            let raw_args = match function.get("arguments") {
                Some(Value::String(arguments)) => arguments.clone(),
                Some(value) if !value.is_null() => json_dumps(value),
                _ => String::new(),
            };
            let tool_input = parse_tool_args(&raw_args, "Chat completions tool call")?;
            builder.push_tool_block(&id_value, name, tool_input);
        }
    }
    builder.set_stop_reason(&chat_stop_reason(
        choice.get("finish_reason").and_then(Value::as_str),
    ));
    if let Some(usage) = root.get("usage").and_then(Value::as_object) {
        absorb_chat_usage(&mut builder, usage, false);
    }
    builder.finish_response(Some(Value::Object(root.clone())))
}

struct ChatEntry {
    key: String,
    id: String,
    name: String,
    block_index: Option<usize>,
    pending_args: String,
}

struct ChatCompletionsDecoder {
    parser: SseParser,
    builder: StreamBuilder,
    expose: bool,
    entries: Vec<ChatEntry>,
    auto_seq: i64,
    finish_reason: Option<String>,
    stopped: bool,
}

impl ChatCompletionsDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        ChatCompletionsDecoder {
            parser: SseParser::new(),
            builder: StreamBuilder::new(connection, model),
            expose: connection.expose_reasoning,
            entries: Vec::new(),
            auto_seq: 0,
            finish_reason: None,
            stopped: false,
        }
    }

    fn finish_now(&mut self, events: &mut Vec<StreamEvent>) -> Result<(), ModelConfigError> {
        if self.stopped {
            return Ok(());
        }
        self.stopped = true;
        for entry in &mut self.entries {
            if entry.block_index.is_none()
                && (!entry.pending_args.is_empty() || !entry.name.is_empty())
            {
                let id_value = if !entry.id.is_empty() {
                    entry.id.clone()
                } else {
                    format!("call_{}", self.builder.tool_block_count())
                };
                entry.id = id_value.clone();
                let block_index = self.builder.start_tool(&id_value, &entry.name, events);
                entry.block_index = Some(block_index);
                if !entry.pending_args.is_empty() {
                    let pending = std::mem::take(&mut entry.pending_args);
                    self.builder.append_tool_args(block_index, &pending, events)?;
                }
            }
        }
        let stop = chat_stop_reason(self.finish_reason.as_deref());
        self.builder.finish_events(events, Some(&stop))?;
        Ok(())
    }

    fn handle_frame(
        &mut self,
        _event_name: Option<&str>,
        data: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if data.is_empty() {
            return Ok(());
        }
        if data.trim() == "[DONE]" {
            return self.finish_now(events);
        }
        let parsed_value = parse_json_text(data, "Chat stream")?;
        let Some(parsed) = parsed_value.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Chat stream frame must be a JSON object",
            ));
        };
        let empty_choices: Vec<Value> = Vec::new();
        let choices = match parsed.get("choices") {
            Some(Value::Array(items)) => items,
            _ => &empty_choices,
        };
        if is_non_null(parsed, "error") && choices.is_empty() {
            return Err(ModelConfigError::http_error(extract_error_message(
                parsed,
                "Chat upstream error",
            )));
        }
        self.builder.update_identity(
            string_field(parsed, "id").as_deref(),
            string_field(parsed, "model").as_deref(),
        );
        if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
            absorb_chat_usage(&mut self.builder, usage, true);
        }
        let Some(Value::Object(choice)) = choices.first() else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            if !reason.is_empty() {
                self.finish_reason = Some(reason.to_string());
            }
        }
        let Some(delta) = choice.get("delta").and_then(Value::as_object) else {
            return Ok(());
        };
        self.builder.ensure_started(events);
        if self.expose {
            if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str) {
                if !reasoning.is_empty() {
                    self.builder.append_thinking_tail(reasoning, events)?;
                }
            }
        }
        match delta.get("content") {
            Some(Value::String(text)) => {
                if !text.is_empty() {
                    self.builder.append_text_tail(text, events)?;
                }
            }
            Some(Value::Array(parts)) => {
                for part in parts {
                    if let Some(part) = part.as_object() {
                        if let Some(text) = part.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                self.builder.append_text_tail(text, events)?;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(Value::Array(tool_calls)) = delta.get("tool_calls") {
            for raw_tool_call in tool_calls {
                let Some(raw_tool_call) = raw_tool_call.as_object() else {
                    continue;
                };
                let index_value: Option<i64> = match raw_tool_call.get("index") {
                    Some(Value::Number(number)) => number
                        .as_i64()
                        .or_else(|| {
                            number
                                .as_f64()
                                .filter(|value| value.is_finite())
                                .map(|value| value as i64)
                        }),
                    _ => None,
                };
                let id_fragment = raw_tool_call
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let empty_function = Map::new();
                let function = raw_tool_call
                    .get("function")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty_function);
                let name_fragment = function.get("name").and_then(Value::as_str).unwrap_or("");
                let args_fragment = match function.get("arguments") {
                    Some(Value::String(arguments)) => arguments.clone(),
                    Some(value) if !value.is_null() => json_dumps(value),
                    _ => String::new(),
                };
                let key = if let Some(index_value) = index_value {
                    format!("i:{index_value}")
                } else if !id_fragment.is_empty() {
                    match self.entries.iter().find(|entry| entry.id == id_fragment) {
                        Some(entry) => entry.key.clone(),
                        None => format!("id:{id_fragment}"),
                    }
                } else if let Some(last) = self.entries.last() {
                    last.key.clone()
                } else {
                    let key = format!("auto:{}", self.auto_seq);
                    self.auto_seq += 1;
                    key
                };
                let position = match self.entries.iter().position(|entry| entry.key == key) {
                    Some(position) => position,
                    None => {
                        self.entries.push(ChatEntry {
                            key,
                            id: String::new(),
                            name: String::new(),
                            block_index: None,
                            pending_args: String::new(),
                        });
                        self.entries.len() - 1
                    }
                };
                if !id_fragment.is_empty() {
                    self.entries[position].id = id_fragment.to_string();
                }
                if !name_fragment.is_empty() {
                    self.entries[position].name = name_fragment.to_string();
                }
                if self.entries[position].block_index.is_none() {
                    if !args_fragment.is_empty() {
                        self.entries[position].pending_args.push_str(&args_fragment);
                    }
                    if !self.entries[position].id.is_empty() {
                        let id_value = self.entries[position].id.clone();
                        let name_value = self.entries[position].name.clone();
                        let block_index =
                            self.builder.start_tool(&id_value, &name_value, events);
                        self.entries[position].block_index = Some(block_index);
                        if !self.entries[position].pending_args.is_empty() {
                            let pending =
                                std::mem::take(&mut self.entries[position].pending_args);
                            self.builder
                                .append_tool_args(block_index, &pending, events)?;
                        }
                    }
                } else if !args_fragment.is_empty() {
                    let block_index = self.entries[position].block_index.unwrap();
                    self.builder
                        .append_tool_args(block_index, &args_fragment, events)?;
                }
            }
        }
        Ok(())
    }
}

impl ChatStreamDecoder for ChatCompletionsDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        self.finish_now(&mut events)?;
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// Gemini generateContent
// ---------------------------------------------------------------------------

const GEMINI_DROPPED_SCHEMA_KEYS: [&str; 21] = [
    "$schema",
    "$id",
    "$ref",
    "$defs",
    "definitions",
    "additionalProperties",
    "propertyNames",
    "unevaluatedProperties",
    "unevaluatedItems",
    "dependentSchemas",
    "dependentRequired",
    "if",
    "then",
    "else",
    "not",
    "allOf",
    "prefixItems",
    "contains",
    "patternProperties",
    "readOnly",
    "writeOnly",
];

fn is_finite_number(value: &Value) -> bool {
    match value {
        Value::Number(number) => number
            .as_f64()
            .map(|value| value.is_finite())
            .unwrap_or(false),
        _ => false,
    }
}

fn is_integer_number(value: &Value) -> bool {
    match value {
        Value::Number(number) => {
            number.is_i64()
                || number.is_u64()
                || number
                    .as_f64()
                    .map(|value| value.is_finite() && value.fract() == 0.0)
                    .unwrap_or(false)
        }
        _ => false,
    }
}

fn number_to_i64(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64))
            .unwrap_or(0),
        _ => 0,
    }
}

fn sanitize_gemini_schema(schema: &Value) -> Value {
    let Some(obj) = schema.as_object() else {
        return schema.clone();
    };
    let mut out = Map::new();
    let has_minimum = obj.contains_key("minimum");
    let has_maximum = obj.contains_key("maximum");
    for (key, value) in obj {
        if GEMINI_DROPPED_SCHEMA_KEYS.contains(&key.as_str()) {
            continue;
        }
        match key.as_str() {
            "exclusiveMinimum" => {
                if is_finite_number(value) && !has_minimum {
                    let converted = if is_integer_number(value) {
                        json!(number_to_i64(value) + 1)
                    } else {
                        value.clone()
                    };
                    out.insert("minimum".into(), converted);
                }
            }
            "exclusiveMaximum" => {
                if is_finite_number(value) && !has_maximum {
                    let converted = if is_integer_number(value) {
                        json!(number_to_i64(value) - 1)
                    } else {
                        value.clone()
                    };
                    out.insert("maximum".into(), converted);
                }
            }
            "const" => {
                out.insert("enum".into(), Value::Array(vec![value.clone()]));
            }
            "oneOf" => {
                if let Value::Array(items) = value {
                    out.insert(
                        "anyOf".into(),
                        Value::Array(items.iter().map(sanitize_gemini_schema).collect()),
                    );
                }
            }
            "properties" => {
                if let Some(properties) = value.as_object() {
                    let mut sanitized = Map::new();
                    for (name, property_schema) in properties {
                        sanitized.insert(name.clone(), sanitize_gemini_schema(property_schema));
                    }
                    out.insert("properties".into(), Value::Object(sanitized));
                }
            }
            "items" => {
                let converted = if let Value::Array(items) = value {
                    Value::Array(items.iter().map(sanitize_gemini_schema).collect())
                } else {
                    sanitize_gemini_schema(value)
                };
                out.insert("items".into(), converted);
            }
            "anyOf" => {
                if let Value::Array(items) = value {
                    out.insert(
                        "anyOf".into(),
                        Value::Array(items.iter().map(sanitize_gemini_schema).collect()),
                    );
                }
            }
            _ => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(out)
}

fn convert_gemini_contents(request: &ChatRequest, connection: &Connection) -> Vec<Value> {
    let mut contents: Vec<Value> = Vec::new();
    let mut tool_names: HashMap<String, String> = HashMap::new();
    for message in &request.messages {
        let role = if message.role == "assistant" {
            "model"
        } else {
            "user"
        };
        match &message.content {
            MessageContent::Text(text) => {
                if !text.is_empty() {
                    contents.push(json!({"role": role, "parts": [{"text": text}]}));
                }
            }
            MessageContent::Blocks(blocks) => {
                let mut parts: Vec<Value> = Vec::new();
                for block in blocks {
                    match block {
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                parts.push(json!({"text": text}));
                            }
                        }
                        ContentBlock::Image { media_type, data, .. } => {
                            if let Some(data) = data {
                                let mime_type =
                                    media_type.as_deref().unwrap_or("image/png");
                                parts.push(json!({
                                    "inlineData": {"mimeType": mime_type, "data": data}
                                }));
                            }
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            parts.push(json!({
                                "functionCall": {"name": name, "args": Value::Object(input.clone())}
                            }));
                            tool_names.insert(id.clone(), name.clone());
                        }
                        ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } => {
                            let name = tool_names
                                .get(tool_use_id)
                                .cloned()
                                .unwrap_or_else(|| tool_use_id.clone());
                            parts.push(json!({
                                "functionResponse": {
                                    "name": name,
                                    "response": {"result": tool_result_text(content)}
                                }
                            }));
                        }
                        ContentBlock::Thinking { signature, .. } => {
                            if connection.expose_reasoning {
                                if let Some(signature) = signature {
                                    if !signature.is_empty() {
                                        parts.push(json!({"thoughtSignature": signature}));
                                    }
                                }
                            }
                        }
                    }
                }
                if !parts.is_empty() {
                    contents.push(json!({"role": role, "parts": parts}));
                }
            }
        }
    }
    contents
}

fn gemini_function_calling_config(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => json!({"mode": "AUTO"}),
        ToolChoice::None => json!({"mode": "NONE"}),
        ToolChoice::Required => json!({"mode": "ANY"}),
        ToolChoice::Tool { name } => json!({"mode": "ANY", "allowedFunctionNames": [name]}),
    }
}

fn prepare_gemini(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    _stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    let contents = convert_gemini_contents(request, connection);
    let mut generation_config = Map::new();
    if let Some(value) = &request.temperature {
        generation_config.insert("temperature".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.top_p {
        generation_config.insert("topP".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.max_tokens {
        generation_config.insert("maxOutputTokens".into(), Value::Number(value.clone()));
    }
    if let Some(stop) = &request.stop {
        generation_config.insert(
            "stopSequences".into(),
            Value::Array(stop.iter().cloned().map(Value::String).collect()),
        );
    }
    let effort = request
        .reasoning_effort
        .as_deref()
        .or(connection.default_reasoning_effort.as_deref());
    let mut thinking_config = Map::new();
    if let Some(effort) = effort {
        thinking_config.insert("thinkingBudget".into(), json!(effort_to_budget(effort)));
    }
    if connection.expose_reasoning {
        thinking_config.insert("includeThoughts".into(), Value::Bool(true));
    }
    if !thinking_config.is_empty() {
        generation_config.insert("thinkingConfig".into(), Value::Object(thinking_config));
    }
    let mut body = Map::new();
    if let Some(system) = &request.system {
        if !system.is_empty() {
            body.insert(
                "systemInstruction".into(),
                json!({"parts": [{"text": system}]}),
            );
        }
    }
    body.insert("contents".into(), Value::Array(contents));
    if !generation_config.is_empty() {
        body.insert("generationConfig".into(), Value::Object(generation_config));
    }
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let declarations: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let schema = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({"type": "object"}),
                    };
                    json!({
                        "name": &tool.name,
                        "description": tool.description.as_deref().unwrap_or(""),
                        "parameters": sanitize_gemini_schema(&schema)
                    })
                })
                .collect();
            body.insert(
                "tools".into(),
                json!([{"functionDeclarations": declarations}]),
            );
        }
    }
    if let Some(choice) = &request.tool_choice {
        body.insert(
            "toolConfig".into(),
            json!({"functionCallingConfig": gemini_function_calling_config(choice)}),
        );
    }
    let mut headers = copy_headers(connection);
    set_header(&mut headers, "accept", "text/event-stream");
    let url = append_alt_sse(&build_chat_url(connection, model)?);
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        true,
        model.to_string(),
    ))
}

fn gemini_stop_reason(finish_reason: Option<&str>, block_reason: Option<&str>) -> String {
    if let Some(reason) = block_reason {
        if !reason.is_empty() {
            return "content_filter".to_string();
        }
    }
    match finish_reason {
        None | Some("") | Some("FINISH_REASON_UNSPECIFIED") => "end_turn".to_string(),
        Some("STOP") => "end_turn".to_string(),
        Some("MAX_TOKENS") => "max_tokens".to_string(),
        Some("SAFETY") | Some("RECITATION") | Some("BLOCKLIST") | Some("PROHIBITED_CONTENT")
        | Some("SPII") => "content_filter".to_string(),
        _ => "end_turn".to_string(),
    }
}

fn absorb_gemini_usage(builder: &mut StreamBuilder, usage: &Map<String, Value>) {
    let mut update = UsageUpdate::default();
    update.input_tokens = usage.get("promptTokenCount").and_then(token_value);
    update.output_tokens = usage.get("candidatesTokenCount").and_then(token_value);
    update.total_tokens = usage.get("totalTokenCount").and_then(token_value);
    update.cache_read_input_tokens = usage.get("cachedContentTokenCount").and_then(token_value);
    update.reasoning_tokens = usage.get("thoughtsTokenCount").and_then(token_value);
    builder.set_usage(update);
}

fn process_gemini_parts(
    builder: &mut StreamBuilder,
    parts: &[Value],
    expose: bool,
    mut events: Option<&mut Vec<StreamEvent>>,
) -> Result<(), ModelConfigError> {
    for raw_part in parts {
        let Some(part) = raw_part.as_object() else {
            continue;
        };
        let is_thought = part.get("thought") == Some(&Value::Bool(true));
        let text = part.get("text").and_then(Value::as_str).unwrap_or("");
        if is_thought && !text.is_empty() && expose {
            if let Some(ev) = events.as_deref_mut() {
                builder.ensure_started(ev);
                builder.append_thinking_tail(text, ev)?;
            } else {
                builder.push_thinking_block(text, None);
            }
        }
        if expose {
            if let Some(signature) = nonempty_string_field(part, "thoughtSignature") {
                if let Some(ev) = events.as_deref_mut() {
                    builder.ensure_started(ev);
                    builder.set_signature_tail(&signature, ev)?;
                } else {
                    builder.apply_signature_tail(&signature, None)?;
                }
            }
        }
        if !is_thought && !text.is_empty() {
            if let Some(ev) = events.as_deref_mut() {
                builder.ensure_started(ev);
                builder.append_text_tail(text, ev)?;
            } else {
                builder.push_text_block(text);
            }
        }
        if let Some(function_call) = part.get("functionCall").and_then(Value::as_object) {
            let name = function_call
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = function_call
                .get("args")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let ordinal = builder.tool_block_count();
            let id_value = match function_call.get("id").and_then(Value::as_str) {
                Some(value) if !value.is_empty() => value.to_string(),
                _ => format!("call_{ordinal}"),
            };
            if let Some(ev) = events.as_deref_mut() {
                builder.ensure_started(ev);
                let block_index = builder.start_tool(&id_value, name, ev);
                if !args.is_empty() {
                    builder.append_tool_args(
                        block_index,
                        &json_dumps(&Value::Object(args)),
                        ev,
                    )?;
                }
            } else {
                builder.push_tool_block(&id_value, name, args);
            }
        }
    }
    Ok(())
}

fn parse_gemini_response(
    connection: &Connection,
    root: &Map<String, Value>,
    fallback_model: &str,
) -> Result<ChatResponse, ModelConfigError> {
    if is_non_null(root, "error") {
        return Err(ModelConfigError::http_error(extract_error_message(
            root,
            "Gemini upstream error",
        )));
    }
    if let Some(candidates) = root.get("candidates") {
        if !candidates.is_array() {
            return Err(ModelConfigError::invalid_response(
                "Gemini response candidates must be an array",
            ));
        }
    }
    let mut builder = StreamBuilder::new(connection, fallback_model);
    builder.update_identity(
        string_field(root, "responseId").as_deref(),
        string_field(root, "modelVersion").as_deref(),
    );
    let mut finish_reason: Option<String> = None;
    if let Some(Value::Array(candidates)) = root.get("candidates") {
        if let Some(candidate) = candidates.first().and_then(Value::as_object) {
            if let Some(parts) = candidate
                .get("content")
                .and_then(Value::as_object)
                .and_then(|content| content.get("parts"))
                .and_then(Value::as_array)
            {
                process_gemini_parts(
                    &mut builder,
                    parts,
                    connection.expose_reasoning,
                    None,
                )?;
            }
            if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
                if !reason.is_empty() {
                    finish_reason = Some(reason.to_string());
                }
            }
        }
    }
    let mut block_reason: Option<String> = None;
    if let Some(feedback) = root.get("promptFeedback").and_then(Value::as_object) {
        block_reason = nonempty_string_field(feedback, "blockReason");
    }
    if let Some(usage) = root.get("usageMetadata").and_then(Value::as_object) {
        absorb_gemini_usage(&mut builder, usage);
    }
    builder.set_stop_reason(&gemini_stop_reason(
        finish_reason.as_deref(),
        block_reason.as_deref(),
    ));
    builder.finish_response(Some(Value::Object(root.clone())))
}

struct GeminiDecoder {
    parser: SseParser,
    builder: StreamBuilder,
    expose: bool,
    finish_reason: Option<String>,
    block_reason: Option<String>,
    ended: bool,
}

impl GeminiDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        GeminiDecoder {
            parser: SseParser::new(),
            builder: StreamBuilder::new(connection, model),
            expose: connection.expose_reasoning,
            finish_reason: None,
            block_reason: None,
            ended: false,
        }
    }

    fn handle_frame(
        &mut self,
        _event_name: Option<&str>,
        data: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if data.is_empty() || data.trim() == "[DONE]" {
            return Ok(());
        }
        let parsed_value = parse_json_text(data, "Gemini stream")?;
        let Some(parsed) = parsed_value.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Gemini stream frame must be a JSON object",
            ));
        };
        if is_non_null(parsed, "error") {
            return Err(ModelConfigError::http_error(extract_error_message(
                parsed,
                "Gemini upstream error",
            )));
        }
        self.builder.update_identity(
            string_field(parsed, "responseId").as_deref(),
            string_field(parsed, "modelVersion").as_deref(),
        );
        self.builder.ensure_started(events);
        if let Some(Value::Array(candidates)) = parsed.get("candidates") {
            if let Some(candidate) = candidates.first().and_then(Value::as_object) {
                if let Some(parts) = candidate
                    .get("content")
                    .and_then(Value::as_object)
                    .and_then(|content| content.get("parts"))
                    .and_then(Value::as_array)
                {
                    let expose = self.expose;
                    process_gemini_parts(&mut self.builder, parts, expose, Some(events))?;
                }
                if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
                    if !reason.is_empty() && reason != "FINISH_REASON_UNSPECIFIED" {
                        self.finish_reason = Some(reason.to_string());
                    }
                }
            }
        }
        if let Some(feedback) = parsed.get("promptFeedback").and_then(Value::as_object) {
            if let Some(reason) = nonempty_string_field(feedback, "blockReason") {
                self.block_reason = Some(reason);
            }
        }
        if let Some(usage) = parsed.get("usageMetadata").and_then(Value::as_object) {
            absorb_gemini_usage(&mut self.builder, usage);
        }
        Ok(())
    }
}

impl ChatStreamDecoder for GeminiDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        if !self.ended {
            let stop = gemini_stop_reason(
                self.finish_reason.as_deref(),
                self.block_reason.as_deref(),
            );
            self.builder.finish_events(&mut events, Some(&stop))?;
            self.ended = true;
        }
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// Gemini Interactions
// ---------------------------------------------------------------------------

fn interactions_thinking_level(effort: &str) -> &'static str {
    match effort {
        "minimal" | "low" => "low",
        "medium" => "medium",
        _ => "high",
    }
}

fn flush_interaction_parts(
    steps: &mut Vec<Value>,
    step_type: &str,
    parts: &mut Vec<Value>,
) {
    if !parts.is_empty() {
        steps.push(json!({"type": step_type, "content": std::mem::take(parts)}));
    }
}

fn convert_interactions_input(request: &ChatRequest) -> Vec<Value> {
    let mut steps: Vec<Value> = Vec::new();
    let mut tool_names: HashMap<String, String> = HashMap::new();
    for message in &request.messages {
        match &message.content {
            MessageContent::Text(text) => {
                if !text.is_empty() {
                    let step_type = if message.role == "assistant" {
                        "model_output"
                    } else {
                        "user_input"
                    };
                    steps.push(json!({
                        "type": step_type,
                        "content": [{"type": "text", "text": text}]
                    }));
                }
            }
            MessageContent::Blocks(blocks) => {
                if message.role == "assistant" {
                    let mut parts: Vec<Value> = Vec::new();
                    for block in blocks {
                        match block {
                            ContentBlock::Text { text } => {
                                if !text.is_empty() {
                                    parts.push(json!({"type": "text", "text": text}));
                                }
                            }
                            ContentBlock::Thinking { signature, .. } => {
                                if let Some(signature) = signature {
                                    if !signature.is_empty() {
                                        flush_interaction_parts(
                                            &mut steps,
                                            "model_output",
                                            &mut parts,
                                        );
                                        steps.push(
                                            json!({"type": "thought", "signature": signature}),
                                        );
                                    }
                                }
                            }
                            ContentBlock::ToolUse { id, name, input } => {
                                flush_interaction_parts(
                                    &mut steps,
                                    "model_output",
                                    &mut parts,
                                );
                                let mut step = Map::new();
                                step.insert(
                                    "type".into(),
                                    Value::String("function_call".into()),
                                );
                                step.insert("name".into(), Value::String(name.clone()));
                                step.insert("arguments".into(), Value::Object(input.clone()));
                                if !id.is_empty() {
                                    step.insert("id".into(), Value::String(id.clone()));
                                }
                                steps.push(Value::Object(step));
                                tool_names.insert(id.clone(), name.clone());
                            }
                            _ => {}
                        }
                    }
                    flush_interaction_parts(&mut steps, "model_output", &mut parts);
                } else {
                    let mut parts: Vec<Value> = Vec::new();
                    for block in blocks {
                        match block {
                            ContentBlock::Text { text } => {
                                if !text.is_empty() {
                                    parts.push(json!({"type": "text", "text": text}));
                                }
                            }
                            ContentBlock::ToolResult {
                                tool_use_id,
                                content,
                                ..
                            } => {
                                flush_interaction_parts(
                                    &mut steps,
                                    "user_input",
                                    &mut parts,
                                );
                                let call_id = tool_use_id.clone();
                                let name = tool_names
                                    .get(&call_id)
                                    .cloned()
                                    .unwrap_or_else(|| call_id.clone());
                                let mut step = Map::new();
                                step.insert(
                                    "type".into(),
                                    Value::String("function_result".into()),
                                );
                                step.insert("name".into(), Value::String(name));
                                step.insert(
                                    "result".into(),
                                    Value::Array(tool_result_text_blocks(content)),
                                );
                                if !call_id.is_empty() {
                                    step.insert("call_id".into(), Value::String(call_id));
                                }
                                steps.push(Value::Object(step));
                            }
                            _ => {}
                        }
                    }
                    flush_interaction_parts(&mut steps, "user_input", &mut parts);
                }
            }
        }
    }
    steps
}

fn prepare_interactions(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    _stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    let input_steps = convert_interactions_input(request);
    let mut generation_config = Map::new();
    if let Some(value) = &request.temperature {
        generation_config.insert("temperature".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.top_p {
        generation_config.insert("top_p".into(), Value::Number(value.clone()));
    }
    if let Some(value) = &request.max_tokens {
        generation_config.insert("max_output_tokens".into(), Value::Number(value.clone()));
    }
    let effort = request
        .reasoning_effort
        .as_deref()
        .or(connection.default_reasoning_effort.as_deref());
    if let Some(effort) = effort {
        generation_config.insert(
            "thinking_level".into(),
            Value::String(interactions_thinking_level(effort).to_string()),
        );
    }
    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("stream".into(), Value::Bool(true));
    body.insert("store".into(), Value::Bool(false));
    if let Some(system) = &request.system {
        if !system.is_empty() {
            body.insert("system_instruction".into(), Value::String(system.clone()));
        }
    }
    body.insert("input".into(), Value::Array(input_steps));
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let items: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let schema = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({"type": "object"}),
                    };
                    json!({
                        "type": "function",
                        "name": &tool.name,
                        "description": tool.description.as_deref().unwrap_or(""),
                        "parameters": sanitize_gemini_schema(&schema)
                    })
                })
                .collect();
            body.insert("tools".into(), Value::Array(items));
        }
    }
    if !generation_config.is_empty() {
        body.insert("generation_config".into(), Value::Object(generation_config));
    }
    let mut headers = copy_headers(connection);
    set_header(&mut headers, "accept", "text/event-stream");
    let url = append_alt_sse(&build_chat_url(connection, model)?);
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        true,
        model.to_string(),
    ))
}

fn extract_interactions_step_text(step: &Map<String, Value>) -> String {
    if let Some(Value::String(text)) = step.get("content") {
        return text.clone();
    }
    if let Some(Value::Array(content)) = step.get("content") {
        let mut texts = String::new();
        for part in content {
            if let Some(part) = part.as_object() {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    texts.push_str(text);
                }
            }
        }
        return texts;
    }
    if let Some(Value::String(text)) = step.get("text") {
        return text.clone();
    }
    String::new()
}

fn absorb_interactions_usage(builder: &mut StreamBuilder, usage: &Map<String, Value>) {
    let mut update = UsageUpdate::default();
    update.input_tokens = usage.get("total_input_tokens").and_then(token_value);
    update.output_tokens = usage.get("total_output_tokens").and_then(token_value);
    update.cache_read_input_tokens = usage.get("total_cached_tokens").and_then(token_value);
    update.reasoning_tokens = usage.get("total_thought_tokens").and_then(token_value);
    builder.set_usage(update);
}

fn interactions_base_stop(status: Option<&str>, saw_tool: bool) -> String {
    if saw_tool || status == Some("requires_action") {
        return "tool_use".to_string();
    }
    if matches!(status, Some("incomplete") | Some("budget_exceeded")) {
        return "max_tokens".to_string();
    }
    "end_turn".to_string()
}

fn parse_interactions_response(
    connection: &Connection,
    root: &Map<String, Value>,
    fallback_model: &str,
) -> Result<ChatResponse, ModelConfigError> {
    if is_non_null(root, "error") {
        return Err(ModelConfigError::http_error(extract_error_message(
            root,
            "Interactions upstream error",
        )));
    }
    let container = root
        .get("interaction")
        .and_then(Value::as_object)
        .unwrap_or(root);
    let mut builder = StreamBuilder::new(connection, fallback_model);
    builder.update_identity(
        string_field(container, "id").as_deref(),
        string_field(container, "model").as_deref(),
    );
    let steps = if let Some(Value::Array(steps)) = container.get("steps") {
        steps
    } else if let Some(Value::Array(steps)) = root.get("steps") {
        steps
    } else {
        return Err(ModelConfigError::invalid_response(
            "Interactions response is missing steps",
        ));
    };
    let mut saw_tool = false;
    for raw_step in steps {
        let Some(step) = raw_step.as_object() else {
            continue;
        };
        match step.get("type").and_then(Value::as_str) {
            Some("thought") => {
                if !connection.expose_reasoning {
                    continue;
                }
                let text = extract_interactions_step_text(step);
                let signature = nonempty_string_field(step, "signature");
                if !text.is_empty() || signature.is_some() {
                    builder.push_thinking_block(&text, signature.as_deref());
                }
            }
            Some("model_output") => {
                let text = extract_interactions_step_text(step);
                if !text.is_empty() {
                    builder.push_text_block(&text);
                }
            }
            Some("function_call") => {
                saw_tool = true;
                let name = step.get("name").and_then(Value::as_str).unwrap_or("");
                let args = match step.get("arguments") {
                    Some(Value::Object(map)) => map.clone(),
                    Some(Value::String(raw)) => {
                        parse_tool_args(raw, "Interactions function_call")?
                    }
                    _ => Map::new(),
                };
                let ordinal = builder.tool_block_count();
                let id_value = nonempty_string_field(step, "id")
                    .unwrap_or_else(|| format!("call_{ordinal}"));
                builder.push_tool_block(&id_value, name, args);
            }
            _ => {}
        }
    }
    let usage = container
        .get("usage")
        .and_then(Value::as_object)
        .or_else(|| root.get("usage").and_then(Value::as_object));
    if let Some(usage) = usage {
        absorb_interactions_usage(&mut builder, usage);
    }
    let status = container.get("status").and_then(Value::as_str);
    builder.set_stop_reason(&interactions_base_stop(status, saw_tool));
    builder.finish_response(Some(Value::Object(root.clone())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepEntryKind {
    Thinking,
    Hidden,
    Tool,
    Text,
}

#[derive(Clone, Copy)]
struct StepEntry {
    kind: StepEntryKind,
    block_index: i64,
    args_seen: bool,
}

impl StepEntry {
    fn new(kind: StepEntryKind, block_index: usize) -> Self {
        StepEntry {
            kind,
            block_index: block_index as i64,
            args_seen: false,
        }
    }

    fn block(&self) -> usize {
        self.block_index as usize
    }
}

struct InteractionsDecoder {
    parser: SseParser,
    builder: StreamBuilder,
    expose: bool,
    step_blocks: HashMap<i64, StepEntry>,
    saw_tool: bool,
    stopped: bool,
}

impl InteractionsDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        InteractionsDecoder {
            parser: SseParser::new(),
            builder: StreamBuilder::new(connection, model),
            expose: connection.expose_reasoning,
            step_blocks: HashMap::new(),
            saw_tool: false,
            stopped: false,
        }
    }

    fn handle_frame(
        &mut self,
        event_name: Option<&str>,
        data: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if data.is_empty() || data.trim() == "[DONE]" {
            return Ok(());
        }
        let parsed_value = parse_json_text(data, "Interactions stream")?;
        let Some(parsed) = parsed_value.as_object() else {
            return Err(ModelConfigError::invalid_response(
                "Interactions stream frame must be a JSON object",
            ));
        };
        let event_type = match parsed.get("event_type").and_then(Value::as_str) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => event_name.unwrap_or("").to_string(),
        };
        if event_type == "error"
            || event_type == "interaction.failed"
            || is_non_null(parsed, "error")
        {
            let source = parsed
                .get("interaction")
                .and_then(Value::as_object)
                .unwrap_or(parsed);
            return Err(ModelConfigError::http_error(extract_error_message(
                source,
                "Interactions upstream error",
            )));
        }
        match event_type.as_str() {
            "interaction.created" => {
                let interaction = parsed
                    .get("interaction")
                    .and_then(Value::as_object)
                    .unwrap_or(parsed);
                self.builder.update_identity(
                    string_field(interaction, "id").as_deref(),
                    string_field(interaction, "model").as_deref(),
                );
                self.builder.ensure_started(events);
            }
            "step.start" => {
                self.builder.ensure_started(events);
                let index = number_field(parsed, "index", 0);
                let empty = Map::new();
                let step = parsed
                    .get("step")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                match step.get("type").and_then(Value::as_str).unwrap_or("") {
                    "thought" => {
                        if self.expose {
                            let block_index = self.builder.add_thinking_block();
                            self.step_blocks.insert(
                                index,
                                StepEntry::new(StepEntryKind::Thinking, block_index),
                            );
                        } else {
                            self.step_blocks.insert(
                                index,
                                StepEntry {
                                    kind: StepEntryKind::Hidden,
                                    block_index: -1,
                                    args_seen: false,
                                },
                            );
                        }
                    }
                    "function_call" => {
                        self.saw_tool = true;
                        let name = step.get("name").and_then(Value::as_str).unwrap_or("");
                        let ordinal = self.builder.tool_block_count();
                        let id_value = nonempty_string_field(step, "id")
                            .unwrap_or_else(|| format!("call_{ordinal}"));
                        if self.expose {
                            if let Some(signature) =
                                nonempty_string_field(step, "signature")
                            {
                                let thinking_block = self.builder.add_thinking_block();
                                self.builder
                                    .set_signature(thinking_block, &signature, events)?;
                            }
                        }
                        let block_index = self.builder.start_tool(&id_value, name, events);
                        let mut entry = StepEntry::new(StepEntryKind::Tool, block_index);
                        if let Some(arguments) = step.get("arguments") {
                            if !arguments.is_null() {
                                let args_text = match arguments {
                                    Value::String(text) => text.clone(),
                                    other => json_dumps(other),
                                };
                                if !args_text.is_empty()
                                    && args_text != "{}"
                                    && args_text != "null"
                                {
                                    self.builder
                                        .append_tool_args(block_index, &args_text, events)?;
                                    entry.args_seen = true;
                                }
                            }
                        }
                        self.step_blocks.insert(index, entry);
                    }
                    _ => {
                        let block_index = self.builder.add_text_block();
                        self.step_blocks.insert(
                            index,
                            StepEntry::new(StepEntryKind::Text, block_index),
                        );
                    }
                }
            }
            "step.delta" => {
                let index = number_field(parsed, "index", 0);
                let empty = Map::new();
                let delta = parsed
                    .get("delta")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                let mut entry = self.step_blocks.get(&index).copied();
                match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text" => {
                        let text = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        if !text.is_empty() {
                            if entry.is_none() {
                                self.builder.ensure_started(events);
                                let block_index = self.builder.add_text_block();
                                entry = Some(StepEntry::new(StepEntryKind::Text, block_index));
                                self.step_blocks.insert(index, entry.unwrap());
                            }
                            let entry = entry.unwrap();
                            match entry.kind {
                                StepEntryKind::Hidden => {}
                                StepEntryKind::Thinking => {
                                    self.builder.ensure_started(events);
                                    self.builder.append_thinking(
                                        entry.block(),
                                        text,
                                        events,
                                    )?;
                                }
                                StepEntryKind::Text => {
                                    self.builder.ensure_started(events);
                                    self.builder.append_text(entry.block(), text, events)?;
                                }
                                StepEntryKind::Tool => {}
                            }
                        }
                    }
                    "thought_signature" => {
                        let signature = delta
                            .get("signature")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !signature.is_empty() && self.expose {
                            if entry.is_none() {
                                self.builder.ensure_started(events);
                                let block_index = self.builder.add_thinking_block();
                                entry = Some(StepEntry::new(
                                    StepEntryKind::Thinking,
                                    block_index,
                                ));
                                self.step_blocks.insert(index, entry.unwrap());
                            }
                            let entry = entry.unwrap();
                            if entry.kind == StepEntryKind::Thinking {
                                self.builder.ensure_started(events);
                                self.builder.set_signature(
                                    entry.block(),
                                    signature,
                                    events,
                                )?;
                            }
                        }
                    }
                    "arguments" | "arguments_delta" => {
                        if let Some(entry) = entry {
                            if entry.kind == StepEntryKind::Tool {
                                let chunk = if let Some(Value::String(arguments)) =
                                    delta.get("arguments")
                                {
                                    arguments.clone()
                                } else if let Some(Value::String(partial)) =
                                    delta.get("partial_json")
                                {
                                    partial.clone()
                                } else {
                                    String::new()
                                };
                                if !chunk.is_empty() {
                                    self.builder.ensure_started(events);
                                    self.builder.append_tool_args(
                                        entry.block(),
                                        &chunk,
                                        events,
                                    )?;
                                    if let Some(stored) = self.step_blocks.get_mut(&index) {
                                        stored.args_seen = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            "step.stop" => {
                if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
                    absorb_interactions_usage(&mut self.builder, usage);
                }
            }
            "interaction.completed" => {
                let interaction = parsed
                    .get("interaction")
                    .and_then(Value::as_object)
                    .unwrap_or(parsed);
                self.builder.update_identity(
                    string_field(interaction, "id").as_deref(),
                    string_field(interaction, "model").as_deref(),
                );
                if let Some(usage) = interaction.get("usage").and_then(Value::as_object) {
                    absorb_interactions_usage(&mut self.builder, usage);
                } else if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
                    absorb_interactions_usage(&mut self.builder, usage);
                }
                let status = interaction
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("completed")
                    .to_string();
                let stop = interactions_base_stop(Some(&status), self.saw_tool);
                self.builder.finish_events(events, Some(&stop))?;
                self.stopped = true;
            }
            _ => {}
        }
        Ok(())
    }
}

impl ChatStreamDecoder for InteractionsDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            self.handle_frame(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        if !self.stopped {
            let stop = interactions_base_stop(None, self.saw_tool);
            self.builder.finish_events(&mut events, Some(&stop))?;
            self.stopped = true;
        }
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// Kiro / AWS CodeWhisperer
// ---------------------------------------------------------------------------

fn normalize_kiro_model(model: &str) -> String {
    let lower = model.to_lowercase();
    if lower.contains("opus") {
        return "claude-opus-4.5".to_string();
    }
    if lower.contains("haiku") {
        return "claude-haiku-4.5".to_string();
    }
    if lower.contains("3-7-sonnet") || lower.contains("3.7-sonnet") {
        return "claude-3-7-sonnet".to_string();
    }
    if lower.contains("sonnet-4-5") || lower.contains("sonnet-4.5") {
        return "claude-sonnet-4.5".to_string();
    }
    if lower.contains("sonnet-4") {
        return "claude-sonnet-4".to_string();
    }
    model.to_string()
}

const FNV_PRIME: u64 = 0x100000001B3;
const FNV_OFFSET_A: u64 = 0xCBF29CE484222325;
const FNV_OFFSET_B: u64 = 0x84222325CBF29CE4;

fn fnv1a64(data: &[u8], offset: u64) -> u64 {
    let mut value = offset;
    for &byte in data {
        value ^= byte as u64;
        value = value.wrapping_mul(FNV_PRIME);
    }
    value
}

fn fnv_uuid(text: &str) -> String {
    let data = text.as_bytes();
    let a = format!("{:016x}", fnv1a64(data, FNV_OFFSET_A));
    let b = format!("{:016x}", fnv1a64(data, FNV_OFFSET_B));
    format!(
        "{}-{}-{}-{}-{}",
        &a[0..8],
        &a[8..12],
        &a[12..16],
        &b[0..4],
        &b[4..16]
    )
}

fn kiro_last_user_text(message: &ChatMessage) -> String {
    match &message.content {
        MessageContent::Text(text) => text.clone(),
        MessageContent::Blocks(blocks) => blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn kiro_split_content(content: &MessageContent) -> (String, Vec<Value>, Vec<Value>) {
    match content {
        MessageContent::Text(text) => (text.clone(), Vec::new(), Vec::new()),
        MessageContent::Blocks(blocks) => {
            let mut text_parts: Vec<String> = Vec::new();
            let mut tool_uses: Vec<Value> = Vec::new();
            let mut tool_results: Vec<Value> = Vec::new();
            for block in blocks {
                match block {
                    ContentBlock::Text { text } => text_parts.push(text.clone()),
                    ContentBlock::ToolUse { id, name, input } => {
                        tool_uses.push(json!({
                            "toolUseId": id,
                            "name": name,
                            "input": Value::Object(input.clone())
                        }));
                    }
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content,
                        is_error,
                    } => {
                        let result_content: Vec<Value> = match content {
                            ToolResultContent::Text(text) => vec![json!({"text": text})],
                            ToolResultContent::Blocks(items) => {
                                items.iter().map(|text| json!({"text": text})).collect()
                            }
                        };
                        tool_results.push(json!({
                            "toolUseId": tool_use_id,
                            "content": result_content,
                            "status": if *is_error == Some(true) { "error" } else { "success" }
                        }));
                    }
                    ContentBlock::Image {
                        url, media_type, ..
                    } => {
                        if let Some(media_type) = media_type {
                            text_parts.push(format!("[image: {media_type}]"));
                        } else if let Some(url) = url {
                            text_parts.push(format!("[image: {url}]"));
                        }
                    }
                    ContentBlock::Thinking { .. } => {}
                }
            }
            (text_parts.join("\n"), tool_uses, tool_results)
        }
    }
}

fn prepare_kiro(
    connection: &Connection,
    request: &ChatRequest,
    model: &str,
    _stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    if request.messages.is_empty() {
        return Err(ModelConfigError::invalid_param(
            "Kiro requests require at least one message",
        ));
    }
    let last = request.messages.last().unwrap();
    if last.role != "user" {
        return Err(ModelConfigError::invalid_param(
            "Kiro requests must end with a user message",
        ));
    }
    let system = request.system.as_deref().unwrap_or("");
    let last_text = kiro_last_user_text(last);
    let conversation_id = fnv_uuid(&format!("{model}\x1f{system}\x1f{last_text}"));
    let invocation_id = fnv_uuid(&format!("amz-sdk-invocation-id\x1f{conversation_id}"));
    let (last_split_text, _last_tool_uses, last_tool_results) =
        kiro_split_content(&last.content);
    let current_content = if !system.is_empty() {
        format!("{system}\n\n{last_split_text}")
    } else {
        last_split_text
    };
    let mut current = Map::new();
    current.insert("content".into(), Value::String(current_content));
    current.insert(
        "modelId".into(),
        Value::String(normalize_kiro_model(model)),
    );
    current.insert("origin".into(), Value::String("AI_EDITOR".into()));
    let mut context = Map::new();
    if let Some(tools) = &request.tools {
        if !tools.is_empty() {
            let items: Vec<Value> = tools
                .iter()
                .map(|tool| {
                    let schema = match &tool.input_schema {
                        Some(schema) => Value::Object(schema.clone()),
                        None => json!({}),
                    };
                    json!({
                        "toolSpecification": {
                            "name": &tool.name,
                            "description": tool.description.as_deref().unwrap_or(""),
                            "inputSchema": {"json": schema}
                        }
                    })
                })
                .collect();
            context.insert("tools".into(), Value::Array(items));
        }
    }
    if !last_tool_results.is_empty() {
        context.insert("toolResults".into(), Value::Array(last_tool_results));
    }
    if !context.is_empty() {
        current.insert("userInputMessageContext".into(), Value::Object(context));
    }
    let mut history: Vec<Value> = Vec::new();
    for message in &request.messages[..request.messages.len() - 1] {
        let (split_text, tool_uses, tool_results) = kiro_split_content(&message.content);
        if message.role == "user" {
            let mut user_input = Map::new();
            user_input.insert("content".into(), Value::String(split_text));
            if !tool_results.is_empty() {
                user_input.insert(
                    "userInputMessageContext".into(),
                    json!({"toolResults": tool_results}),
                );
            }
            history.push(json!({"userInputMessage": Value::Object(user_input)}));
        } else {
            let mut assistant = Map::new();
            assistant.insert("content".into(), Value::String(split_text));
            if !tool_uses.is_empty() {
                assistant.insert("toolUses".into(), Value::Array(tool_uses));
            }
            history.push(json!({"assistantResponseMessage": Value::Object(assistant)}));
        }
    }
    let body = json!({
        "conversationState": {
            "chatTriggerType": "MANUAL",
            "conversationId": conversation_id,
            "currentMessage": {"userInputMessage": Value::Object(current)},
            "history": history
        }
    });
    let body = body.as_object().cloned().unwrap_or_default();
    let mut headers = copy_headers(connection);
    set_header(&mut headers, "accept", "application/vnd.amazon.eventstream");
    set_header(&mut headers, "amz-sdk-invocation-id", &invocation_id);
    let url = build_chat_url(connection, model)?;
    Ok(build_prepared(
        connection,
        url,
        headers,
        body,
        true,
        model.to_string(),
    ))
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut index = 0usize;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            if value & 1 != 0 {
                value = 0xEDB88320 ^ (value >> 1);
            } else {
                value >>= 1;
            }
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc = CRC32_TABLE[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn read_u16_be(data: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

struct KiroDecoder {
    builder: StreamBuilder,
    tool_blocks: HashMap<String, usize>,
    buffer: Vec<u8>,
    finished: bool,
    saw_tool_stop: bool,
}

impl KiroDecoder {
    fn new(connection: &Connection, model: &str) -> Self {
        KiroDecoder {
            builder: StreamBuilder::new(connection, model),
            tool_blocks: HashMap::new(),
            buffer: Vec::new(),
            finished: false,
            saw_tool_stop: false,
        }
    }

    fn parse_headers(
        frame: &[u8],
        start: usize,
        end: usize,
    ) -> Result<HashMap<String, String>, ModelConfigError> {
        let mut headers = HashMap::new();
        let mut pos = start;
        let truncated = || ModelConfigError::invalid_response("Truncated AWS Event Stream header");
        while pos < end {
            if pos + 1 > end {
                return Err(truncated());
            }
            let name_length = frame[pos] as usize;
            pos += 1;
            if pos + name_length + 1 > end {
                return Err(ModelConfigError::invalid_response(
                    "Truncated AWS Event Stream header name",
                ));
            }
            let name = String::from_utf8_lossy(&frame[pos..pos + name_length]).into_owned();
            pos += name_length;
            let value_type = frame[pos];
            pos += 1;
            let mut value: Option<String> = None;
            match value_type {
                0 | 1 => {}
                2 => {
                    if pos + 1 > end {
                        return Err(truncated());
                    }
                    pos += 1;
                }
                3 => {
                    if pos + 2 > end {
                        return Err(truncated());
                    }
                    pos += 2;
                }
                4 => {
                    if pos + 4 > end {
                        return Err(truncated());
                    }
                    pos += 4;
                }
                5 => {
                    if pos + 8 > end {
                        return Err(truncated());
                    }
                    pos += 8;
                }
                6 => {
                    if pos + 2 > end {
                        return Err(truncated());
                    }
                    let length = read_u16_be(frame, pos).unwrap_or(0) as usize;
                    pos += 2;
                    if pos + length > end {
                        return Err(truncated());
                    }
                    pos += length;
                }
                7 => {
                    if pos + 2 > end {
                        return Err(truncated());
                    }
                    let length = read_u16_be(frame, pos).unwrap_or(0) as usize;
                    pos += 2;
                    if pos + length > end {
                        return Err(ModelConfigError::invalid_response(
                            "Truncated AWS Event Stream header value",
                        ));
                    }
                    value = Some(String::from_utf8_lossy(&frame[pos..pos + length]).into_owned());
                    pos += length;
                }
                8 => {
                    if pos + 8 > end {
                        return Err(truncated());
                    }
                    pos += 8;
                }
                9 => {
                    if pos + 16 > end {
                        return Err(truncated());
                    }
                    pos += 16;
                }
                other => {
                    return Err(ModelConfigError::invalid_response(format!(
                        "Unsupported AWS Event Stream header value type {other}"
                    )));
                }
            }
            if value_type == 7 {
                if let Some(value) = value {
                    headers.insert(name, value);
                }
            }
        }
        Ok(headers)
    }

    fn handle_payload(
        &mut self,
        headers: &HashMap<String, String>,
        payload_text: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        let message_type = headers
            .get(":message-type")
            .map(String::as_str)
            .unwrap_or("event");
        let event_type = headers
            .get(":event-type")
            .map(String::as_str)
            .unwrap_or("");
        if message_type == "exception" || message_type == "error" {
            let payload = serde_json::from_str::<Value>(payload_text)
                .ok()
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default();
            let message = match payload.get("message").and_then(Value::as_str) {
                Some(message) if !message.is_empty() => message.to_string(),
                _ if !payload_text.is_empty() => payload_text.to_string(),
                _ => "kiro upstream error".to_string(),
            };
            return Err(ModelConfigError::http_error(message));
        }
        let payload = serde_json::from_str::<Value>(payload_text)
            .ok()
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        self.builder.ensure_started(events);
        match event_type {
            "assistantResponseEvent" => {
                if let Some(content) = payload.get("content").and_then(Value::as_str) {
                    if !content.is_empty() {
                        self.builder.append_text_tail(content, events)?;
                    }
                }
            }
            "toolUseEvent" => {
                let tool_use_id = payload
                    .get("toolUseId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if tool_use_id.is_empty() {
                    return Ok(());
                }
                let name = payload.get("name").and_then(Value::as_str).unwrap_or("");
                let input_text = match payload.get("input") {
                    Some(Value::String(input)) => input.clone(),
                    Some(value) if !value.is_null() => json_dumps(value),
                    _ => String::new(),
                };
                let block_index = match self.tool_blocks.get(tool_use_id).copied() {
                    Some(block_index) => block_index,
                    None => {
                        let block_index =
                            self.builder.start_tool(tool_use_id, name, events);
                        self.tool_blocks.insert(tool_use_id.to_string(), block_index);
                        block_index
                    }
                };
                if !input_text.is_empty() {
                    self.builder
                        .append_tool_args(block_index, &input_text, events)?;
                }
                if payload.get("stop") == Some(&Value::Bool(true)) {
                    self.saw_tool_stop = true;
                }
            }
            "contextUsageEvent" => {
                let mut update = UsageUpdate::default();
                update.input_tokens =
                    payload.get("inputTokenCount").and_then(token_value);
                update.output_tokens =
                    payload.get("outputTokenCount").and_then(token_value);
                self.builder.set_usage(update);
            }
            _ => {}
        }
        Ok(())
    }
}

impl ChatStreamDecoder for KiroDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut events = Vec::new();
        self.buffer.extend_from_slice(chunk);
        loop {
            if self.buffer.len() < 12 {
                break;
            }
            let total_length = read_u32_be(&self.buffer, 0).unwrap_or(0) as usize;
            let headers_length = read_u32_be(&self.buffer, 4).unwrap_or(0) as usize;
            let prelude_crc = read_u32_be(&self.buffer, 8).unwrap_or(0);
            if total_length < 16 || headers_length > total_length - 16 {
                return Err(ModelConfigError::invalid_response(
                    "Invalid AWS Event Stream frame length",
                ));
            }
            if crc32(&self.buffer[..8]) != prelude_crc {
                return Err(ModelConfigError::invalid_response(
                    "AWS Event Stream prelude CRC mismatch",
                ));
            }
            if self.buffer.len() < total_length {
                break;
            }
            let frame = self.buffer[..total_length].to_vec();
            let message_crc = read_u32_be(&frame, total_length - 4).unwrap_or(0);
            if crc32(&frame[..total_length - 4]) != message_crc {
                return Err(ModelConfigError::invalid_response(
                    "AWS Event Stream message CRC mismatch",
                ));
            }
            let headers_end = 12 + headers_length;
            let headers = Self::parse_headers(&frame, 12, headers_end)?;
            let payload_text =
                String::from_utf8_lossy(&frame[headers_end..total_length - 4]).into_owned();
            self.buffer.drain(..total_length);
            self.handle_payload(&headers, &payload_text, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut events = Vec::new();
        if !self.buffer.is_empty() {
            return Err(ModelConfigError::invalid_response(
                "Truncated AWS Event Stream frame",
            ));
        }
        if !self.finished {
            self.finished = true;
            let stop = if self.saw_tool_stop {
                "tool_use"
            } else {
                "end_turn"
            };
            self.builder.finish_events(&mut events, Some(stop))?;
        }
        Ok(events)
    }
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub fn prepare_protocol_request(
    connection: &Connection,
    request: &ChatRequest,
    stream: bool,
) -> Result<PreparedChatRequest, ModelConfigError> {
    if connection.api_style == ApiStyle::Systemone {
        return Err(ModelConfigError::unsupported_api_style(
            "Connection uses the System One API style; use call_system_one instead of chat calls",
        ));
    }
    validate_chat_request(request)?;
    let model = resolve_model(connection, request)?;
    match &connection.api_style {
        ApiStyle::AnthropicMessages => prepare_anthropic(connection, request, &model, stream),
        ApiStyle::OpenaiResponses => prepare_responses(connection, request, &model, stream),
        ApiStyle::OpenaiChatCompletions => {
            prepare_chat_completions(connection, request, &model, stream)
        }
        ApiStyle::GeminiGenerateContent => prepare_gemini(connection, request, &model, stream),
        ApiStyle::GeminiInteractions => prepare_interactions(connection, request, &model, stream),
        ApiStyle::KiroCodewhisperer => prepare_kiro(connection, request, &model, stream),
        ApiStyle::Systemone => Err(ModelConfigError::unsupported_api_style(
            "Connection uses the System One API style; use call_system_one instead of chat calls",
        )),
        ApiStyle::Other(style) => Err(ModelConfigError::unsupported_api_style(format!(
            "Endpoint family is not a chat API style: {style}; callModel only handles chat requests. Use call_endpoint for non-chat HTTP endpoints"
        ))),
    }
}

fn parse_protocol_response_object(
    connection: &Connection,
    root: &Map<String, Value>,
) -> Result<ChatResponse, ModelConfigError> {
    let fallback_model = connection.model.clone().unwrap_or_default();
    match &connection.api_style {
        ApiStyle::AnthropicMessages => {
            parse_anthropic_response(connection, root, &fallback_model)
        }
        ApiStyle::OpenaiResponses => parse_responses_response(connection, root, &fallback_model),
        ApiStyle::OpenaiChatCompletions => {
            parse_chat_completions_response(connection, root, &fallback_model)
        }
        ApiStyle::GeminiGenerateContent => {
            parse_gemini_response(connection, root, &fallback_model)
        }
        ApiStyle::GeminiInteractions => {
            parse_interactions_response(connection, root, &fallback_model)
        }
        ApiStyle::KiroCodewhisperer => Err(ModelConfigError::invalid_response(
            "Kiro responses use AWS Event Stream; use create_chat_stream_decoder",
        )),
        ApiStyle::Systemone => Err(ModelConfigError::unsupported_api_style(
            "System One endpoints do not return chat responses; use call_system_one",
        )),
        ApiStyle::Other(style) => Err(ModelConfigError::unsupported_api_style(format!(
            "Endpoint family is not a chat API style: {style}; callModel only handles chat requests. Use call_endpoint for non-chat HTTP endpoints"
        ))),
    }
}

pub fn parse_protocol_response(
    connection: &Connection,
    body: &Value,
) -> Result<ChatResponse, ModelConfigError> {
    let Some(root) = body.as_object() else {
        return Err(ModelConfigError::invalid_response(
            "Chat response must be a JSON object",
        ));
    };
    parse_protocol_response_object(connection, root)
}

pub fn parse_protocol_response_text(
    connection: &Connection,
    body: &str,
) -> Result<ChatResponse, ModelConfigError> {
    let root = parse_response_object(body, "Chat")?;
    parse_protocol_response_object(connection, &root)
}

pub fn create_protocol_decoder(
    connection: &Connection,
    model: Option<&str>,
) -> Result<Box<dyn ChatStreamDecoder>, ModelConfigError> {
    let fallback_model = match model {
        Some(value) if !value.is_empty() => value.to_string(),
        _ => connection.model.clone().unwrap_or_default(),
    };
    match &connection.api_style {
        ApiStyle::AnthropicMessages => Ok(Box::new(AnthropicDecoder::new(
            connection,
            &fallback_model,
        ))),
        ApiStyle::OpenaiResponses => Ok(Box::new(ResponsesDecoder::new(
            connection,
            &fallback_model,
        ))),
        ApiStyle::OpenaiChatCompletions => Ok(Box::new(ChatCompletionsDecoder::new(
            connection,
            &fallback_model,
        ))),
        ApiStyle::GeminiGenerateContent => Ok(Box::new(GeminiDecoder::new(
            connection,
            &fallback_model,
        ))),
        ApiStyle::GeminiInteractions => Ok(Box::new(InteractionsDecoder::new(
            connection,
            &fallback_model,
        ))),
        ApiStyle::KiroCodewhisperer => Ok(Box::new(KiroDecoder::new(connection, &fallback_model))),
        ApiStyle::Systemone => Err(ModelConfigError::unsupported_api_style(
            "System One endpoints do not return chat streams; use call_system_one",
        )),
        ApiStyle::Other(style) => Err(ModelConfigError::unsupported_api_style(format!(
            "Endpoint family is not a chat API style: {style}; callModel only handles chat requests. Use call_endpoint for non-chat HTTP endpoints"
        ))),
    }
}

// ---------------------------------------------------------------------------
// System One
// ---------------------------------------------------------------------------

fn prepare_system_one_object(
    connection: &Connection,
    input_data: Value,
) -> Result<(HttpRequest, SystemoneWire), ModelConfigError> {
    if connection.api_style != ApiStyle::Systemone {
        return Err(ModelConfigError::unsupported_api_style(format!(
            "Connection uses API style \"{}\"; System One calls require a systemone endpoint",
            connection.api_style.as_str()
        )));
    }
    let Some(input) = input_data.as_object() else {
        return Err(ModelConfigError::invalid_param(
            "System One request body must be a JSON object",
        ));
    };
    let mut payload = input.clone();
    let connection_model = connection
        .model
        .as_deref()
        .filter(|model| !model.is_empty());
    let mut body_model: Option<String> = None;
    if let Some(value) = payload.get("model") {
        let Some(text) = value.as_str() else {
            return Err(ModelConfigError::invalid_param(
                "System One request \"model\" must be a string",
            ));
        };
        if !text.is_empty() {
            body_model = Some(text.to_string());
        }
    }
    let model = match connection_model {
        Some(model) => model.to_string(),
        None => match body_model {
            Some(model) => model,
            None => {
                return Err(ModelConfigError::missing_model(
                    "No model specified in connection config or System One request body",
                ))
            }
        },
    };
    payload.insert("model".into(), Value::String(model.clone()));
    let base = resolve_template(&connection.base_url_template, &connection.params);
    let mut path = resolve_template(&connection.messages_path_template, &connection.params);
    if path.contains("{model}") {
        if !path_safe_model(&model) {
            return Err(ModelConfigError::invalid_param(format!(
                "Model \"{model}\" cannot be placed in a URL path"
            )));
        }
        path = fill_model(&path, &model);
    }
    let url = join_base_path(&base, &path);
    let mut headers = copy_headers(connection);
    set_header(&mut headers, "accept", "application/json");
    let request = HttpRequest {
        method: "POST".to_string(),
        url,
        headers,
        body: json_dumps(&Value::Object(payload)),
    };
    Ok((request, connection.systemone_wire))
}

pub fn prepare_system_one_request(
    connection: &Connection,
    body: &Value,
) -> Result<(HttpRequest, SystemoneWire), ModelConfigError> {
    prepare_system_one_object(connection, body.clone())
}

pub fn prepare_system_one_request_text(
    connection: &Connection,
    body: &str,
) -> Result<(HttpRequest, SystemoneWire), ModelConfigError> {
    if connection.api_style != ApiStyle::Systemone {
        return Err(ModelConfigError::unsupported_api_style(format!(
            "Connection uses API style \"{}\"; System One calls require a systemone endpoint",
            connection.api_style.as_str()
        )));
    }
    let parsed: Value = serde_json::from_str(body).map_err(|err| {
        ModelConfigError::invalid_param(format!("Invalid System One request JSON: {err}"))
    })?;
    prepare_system_one_object(connection, parsed)
}

fn interpret_system_one_object(
    connection: &Connection,
    root: &Map<String, Value>,
) -> Result<Value, ModelConfigError> {
    if connection.systemone_wire == SystemoneWire::CloudflareRun {
        if root.get("success") == Some(&Value::Bool(false)) {
            let mut detail = "Cloudflare System One error".to_string();
            if let Some(Value::Array(errors)) = root.get("errors") {
                if let Some(first) = errors.first().and_then(Value::as_object) {
                    let code = first.get("code").filter(|value| !value.is_null());
                    let message = first.get("message").and_then(Value::as_str).unwrap_or("");
                    if let Some(code) = code {
                        let code_text = match code {
                            Value::String(text) => text.clone(),
                            other => json_dumps(other),
                        };
                        detail = if message.is_empty() {
                            format!("Cloudflare error {code_text}")
                        } else {
                            format!("Cloudflare error {code_text}: {message}")
                        };
                    } else if !message.is_empty() {
                        detail = message.to_string();
                    }
                }
            }
            return Err(ModelConfigError::http_error(detail));
        }
        let Some(Value::Object(result)) = root.get("result") else {
            return Err(ModelConfigError::invalid_response(
                "Cloudflare System One response is missing \"result\"",
            ));
        };
        return Ok(Value::Object(result.clone()));
    }
    Ok(Value::Object(root.clone()))
}

pub fn interpret_system_one_response(
    connection: &Connection,
    data: &Value,
) -> Result<Value, ModelConfigError> {
    let Some(root) = data.as_object() else {
        return Err(ModelConfigError::invalid_response(
            "System One response must be a JSON object",
        ));
    };
    interpret_system_one_object(connection, root)
}

pub fn interpret_system_one_response_text(
    connection: &Connection,
    data: &str,
) -> Result<Value, ModelConfigError> {
    let root = parse_response_object(data, "System One")?;
    interpret_system_one_object(connection, &root)
}

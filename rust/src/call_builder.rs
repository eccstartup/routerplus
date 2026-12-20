//! Internal helpers shared by every protocol adapter: SSE framing, the canonical
//! response/stream builder, and small parsing utilities.


use serde_json::{Map, Value};

use crate::call_types::{
    ChatResponse, ChatStreamDecoder, ContentBlock, ResponseContentBlock, StreamEvent,
    ToolResultContent, Usage,
};
use crate::connection::Connection;
use crate::error::ModelConfigError;
use crate::model::ApiStyle;

// ---------------------------------------------------------------------------
// SSE parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

/// Server-sent events parser supporting arbitrary chunk boundaries and CRLF.
pub struct SseParser {
    buffer: Vec<u8>,
    event_name: Option<String>,
    data_lines: Vec<String>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    pub fn new() -> Self {
        SseParser {
            buffer: Vec::new(),
            event_name: None,
            data_lines: Vec::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8], frames: &mut Vec<SseFrame>) {
        self.buffer.extend_from_slice(chunk);
        self.drain(false, frames);
    }

    pub fn push_str(&mut self, chunk: &str, frames: &mut Vec<SseFrame>) {
        self.push(chunk.as_bytes(), frames);
    }

    pub fn finish(&mut self, frames: &mut Vec<SseFrame>) {
        self.drain(true, frames);
        self.dispatch(frames);
    }

    fn drain(&mut self, final_chunk: bool, frames: &mut Vec<SseFrame>) {
        while let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line = self.buffer[..position].to_vec();
            self.buffer.drain(..=position);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(&line, frames);
        }
        if final_chunk && !self.buffer.is_empty() {
            let mut line = std::mem::take(&mut self.buffer);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(&line, frames);
        }
    }

    fn process_line(&mut self, line: &[u8], frames: &mut Vec<SseFrame>) {
        if line.is_empty() {
            self.dispatch(frames);
            return;
        }
        if line.first() == Some(&b':') {
            return;
        }
        let text = String::from_utf8_lossy(line);
        let (field, value) = match text.find(':') {
            Some(colon) => (&text[..colon], &text[colon + 1..]),
            None => (&text[..], ""),
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        if field == "event" {
            self.event_name = Some(value.to_string());
        } else if field == "data" {
            self.data_lines.push(value.to_string());
        }
    }

    fn dispatch(&mut self, frames: &mut Vec<SseFrame>) {
        if self.data_lines.is_empty() {
            self.event_name = None;
            return;
        }
        let data = self.data_lines.join("\n");
        let event = self.event_name.take();
        self.data_lines.clear();
        frames.push(SseFrame { event, data });
    }
}

/// SSE stream decoder driven by a frame callback and a finish callback.
pub struct SseStreamDecoder<F, G> {
    parser: SseParser,
    on_frame: F,
    on_finish: G,
}

impl<F, G> SseStreamDecoder<F, G>
where
    F: FnMut(Option<&str>, &str, &mut Vec<StreamEvent>) -> Result<(), ModelConfigError>,
    G: FnMut(&mut Vec<StreamEvent>) -> Result<(), ModelConfigError>,
{
    pub fn new(on_frame: F, on_finish: G) -> Self {
        SseStreamDecoder {
            parser: SseParser::new(),
            on_frame,
            on_finish,
        }
    }
}

impl<F, G> ChatStreamDecoder for SseStreamDecoder<F, G>
where
    F: FnMut(Option<&str>, &str, &mut Vec<StreamEvent>) -> Result<(), ModelConfigError>,
    G: FnMut(&mut Vec<StreamEvent>) -> Result<(), ModelConfigError>,
{
    fn push(&mut self, chunk: &[u8]) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.push(chunk, &mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            (self.on_frame)(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelConfigError> {
        let mut frames = Vec::new();
        self.parser.finish(&mut frames);
        let mut events = Vec::new();
        for frame in &frames {
            (self.on_frame)(frame.event.as_deref(), &frame.data, &mut events)?;
        }
        (self.on_finish)(&mut events)?;
        Ok(events)
    }
}

/// Build an SSE-backed stream decoder from frame and finish callbacks.
pub fn make_sse_decoder<F, G>(on_frame: F, on_finish: G) -> Box<dyn ChatStreamDecoder>
where
    F: FnMut(Option<&str>, &str, &mut Vec<StreamEvent>) -> Result<(), ModelConfigError> + 'static,
    G: FnMut(&mut Vec<StreamEvent>) -> Result<(), ModelConfigError> + 'static,
{
    Box::new(SseStreamDecoder::new(on_frame, on_finish))
}

// ---------------------------------------------------------------------------
// Small parsing utilities
// ---------------------------------------------------------------------------

/// Parse a token count from a JSON number or numeric string.
pub fn token_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                return Some(value);
            }
            let value = number.as_f64()?;
            if value.is_finite() {
                Some(value as i64)
            } else {
                None
            }
        }
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return None;
            }
            let parsed: f64 = trimmed.parse().ok()?;
            if parsed.is_finite() {
                Some(parsed as i64)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn token_or_zero(value: &Value) -> i64 {
    token_value(value).unwrap_or(0)
}

pub fn parse_tool_args(raw: &str, context: &str) -> Result<Map<String, Value>, ModelConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Map::new());
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|err| {
        ModelConfigError::invalid_response(format!(
            "{context}: tool arguments are not valid JSON ({err})"
        ))
    })?;
    match parsed {
        Value::Object(map) => Ok(map),
        _ => Err(ModelConfigError::invalid_response(format!(
            "{context}: tool arguments must be a JSON object"
        ))),
    }
}

pub fn tool_result_text(content: &ToolResultContent) -> String {
    match content {
        ToolResultContent::Text(text) => text.clone(),
        ToolResultContent::Blocks(blocks) => blocks.join("\n"),
    }
}

pub fn tool_result_text_blocks(content: &ToolResultContent) -> Vec<Value> {
    let mut blocks = Vec::new();
    match content {
        ToolResultContent::Text(text) => {
            blocks.push(text_block_value(text));
        }
        ToolResultContent::Blocks(items) => {
            for text in items {
                blocks.push(text_block_value(text));
            }
        }
    }
    if blocks.is_empty() {
        blocks.push(text_block_value(""));
    }
    blocks
}

fn text_block_value(text: &str) -> Value {
    let mut map = Map::new();
    map.insert("type".into(), Value::String("text".into()));
    map.insert("text".into(), Value::String(text.to_string()));
    Value::Object(map)
}

pub fn image_to_url(
    url: &Option<String>,
    media_type: &Option<String>,
    data: &Option<String>,
) -> Result<String, ModelConfigError> {
    if let Some(data) = data {
        let media_type = media_type.as_deref().unwrap_or("image/png");
        return Ok(format!("data:{media_type};base64,{data}"));
    }
    if let Some(url) = url {
        return Ok(url.clone());
    }
    Err(ModelConfigError::invalid_param(
        "Image block must include \"url\" or \"data\"",
    ))
}

pub fn block_image_to_url(block: &ContentBlock) -> Result<String, ModelConfigError> {
    match block {
        ContentBlock::Image {
            url,
            media_type,
            data,
        } => image_to_url(url, media_type, data),
        _ => Err(ModelConfigError::invalid_param(
            "Image block must include \"url\" or \"data\"",
        )),
    }
}

pub fn effort_to_budget(effort: &str) -> i64 {
    match effort {
        "minimal" => 512,
        "low" => 4096,
        "medium" => 16384,
        "high" => 65536,
        "xhigh" => 131072,
        _ => -1,
    }
}

// ---------------------------------------------------------------------------
// Stream builder
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct UsageUpdate {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub cache_read_input_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
}

enum BuilderBlock {
    Text {
        text: String,
    },
    Thinking {
        text: String,
        signature: Option<String>,
    },
    Tool {
        id: String,
        name: String,
        args_raw: String,
        tool_index: usize,
        input: Option<Map<String, Value>>,
    },
}

impl BuilderBlock {
    fn kind(&self) -> &'static str {
        match self {
            BuilderBlock::Text { .. } => "text",
            BuilderBlock::Thinking { .. } => "thinking",
            BuilderBlock::Tool { .. } => "tool",
        }
    }
}

/// Accumulates canonical response content and stream events while protocol
/// decoders translate upstream frames.
pub struct StreamBuilder {
    provider: String,
    endpoint: String,
    api_style: ApiStyle,
    id: String,
    model: String,
    started: bool,
    finished: bool,
    blocks: Vec<BuilderBlock>,
    tool_count: usize,
    stop_reason: Option<String>,
    input_tokens: i64,
    output_tokens: i64,
    total_tokens: Option<i64>,
    cache_read: i64,
    reasoning_tokens: i64,
}

impl StreamBuilder {
    pub fn new(connection: &Connection, model: &str) -> Self {
        let model = if !model.is_empty() {
            model.to_string()
        } else {
            connection.model.clone().unwrap_or_default()
        };
        StreamBuilder {
            provider: connection.provider_id.clone(),
            endpoint: connection.endpoint_id.clone(),
            api_style: connection.api_style.clone(),
            id: "msg_unknown".to_string(),
            model,
            started: false,
            finished: false,
            blocks: Vec::new(),
            tool_count: 0,
            stop_reason: None,
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: None,
            cache_read: 0,
            reasoning_tokens: 0,
        }
    }

    pub fn tool_block_count(&self) -> usize {
        self.tool_count
    }

    pub fn has_content(&self) -> bool {
        !self.blocks.is_empty()
    }

    pub fn update_identity(&mut self, id: Option<&str>, model: Option<&str>) {
        if let Some(id) = id {
            if !id.is_empty() {
                self.id = id.to_string();
            }
        }
        if let Some(model) = model {
            if !model.is_empty() {
                self.model = model.to_string();
            }
        }
    }

    pub fn set_stop_reason(&mut self, reason: &str) {
        self.stop_reason = Some(reason.to_string());
    }

    pub fn set_usage(&mut self, update: UsageUpdate) {
        if let Some(value) = update.input_tokens {
            self.input_tokens = value;
        }
        if let Some(value) = update.output_tokens {
            self.output_tokens = value;
        }
        if let Some(value) = update.total_tokens {
            self.total_tokens = Some(value);
        }
        if let Some(value) = update.cache_read_input_tokens {
            self.cache_read = value;
        }
        if let Some(value) = update.reasoning_tokens {
            self.reasoning_tokens = value;
        }
    }

    pub fn get_usage(&self) -> UsageUpdate {
        UsageUpdate {
            input_tokens: Some(self.input_tokens),
            output_tokens: Some(self.output_tokens),
            total_tokens: self.total_tokens,
            cache_read_input_tokens: Some(self.cache_read),
            reasoning_tokens: Some(self.reasoning_tokens),
        }
    }

    pub fn ensure_started(&mut self, events: &mut Vec<StreamEvent>) {
        if self.started {
            return;
        }
        self.started = true;
        events.push(StreamEvent::MessageStart {
            id: self.id.clone(),
            model: self.model.clone(),
        });
    }

    // -- streaming block operations ------------------------------------------

    pub fn add_text_block(&mut self) -> usize {
        self.blocks.push(BuilderBlock::Text {
            text: String::new(),
        });
        self.blocks.len() - 1
    }

    pub fn add_thinking_block(&mut self) -> usize {
        self.blocks.push(BuilderBlock::Thinking {
            text: String::new(),
            signature: None,
        });
        self.blocks.len() - 1
    }

    pub fn add_tool_block(&mut self, id: &str, name: &str) -> (usize, usize) {
        let tool_index = self.tool_count;
        self.tool_count += 1;
        self.blocks.push(BuilderBlock::Tool {
            id: id.to_string(),
            name: name.to_string(),
            args_raw: String::new(),
            tool_index,
            input: None,
        });
        (self.blocks.len() - 1, tool_index)
    }

    pub fn start_tool(&mut self, id: &str, name: &str, events: &mut Vec<StreamEvent>) -> usize {
        let (block_index, tool_index) = self.add_tool_block(id, name);
        events.push(StreamEvent::ToolCallStart {
            index: tool_index,
            id: id.to_string(),
            name: name.to_string(),
        });
        block_index
    }

    fn check_block(
        &mut self,
        block_index: usize,
        kind: &str,
        message: &str,
    ) -> Result<&mut BuilderBlock, ModelConfigError> {
        let block = self.blocks.get_mut(block_index).ok_or_else(|| {
            ModelConfigError::invalid_response(message.to_string())
        })?;
        if block.kind() != kind {
            return Err(ModelConfigError::invalid_response(message.to_string()));
        }
        Ok(block)
    }

    pub fn append_text(
        &mut self,
        block_index: usize,
        text: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if text.is_empty() {
            return Ok(());
        }
        let block = self.check_block(block_index, "text", "Internal text block mismatch")?;
        if let BuilderBlock::Text { text: stored } = block {
            stored.push_str(text);
        }
        events.push(StreamEvent::TextDelta {
            text: text.to_string(),
        });
        Ok(())
    }

    pub fn append_thinking(
        &mut self,
        block_index: usize,
        thinking: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if thinking.is_empty() {
            return Ok(());
        }
        let block = self.check_block(
            block_index,
            "thinking",
            "Internal thinking block mismatch",
        )?;
        if let BuilderBlock::Thinking { text, .. } = block {
            text.push_str(thinking);
        }
        events.push(StreamEvent::ThinkingDelta {
            thinking: thinking.to_string(),
        });
        Ok(())
    }

    pub fn set_signature(
        &mut self,
        block_index: usize,
        signature: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if signature.is_empty() {
            return Ok(());
        }
        let block = self.check_block(
            block_index,
            "thinking",
            "Internal thinking block mismatch",
        )?;
        if let BuilderBlock::Thinking { signature: stored, .. } = block {
            *stored = Some(signature.to_string());
        }
        events.push(StreamEvent::SignatureDelta {
            signature: signature.to_string(),
        });
        Ok(())
    }

    pub fn append_tool_args(
        &mut self,
        block_index: usize,
        chunk: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if chunk.is_empty() {
            return Ok(());
        }
        let block = self.check_block(block_index, "tool", "Internal tool block mismatch")?;
        let tool_index = if let BuilderBlock::Tool {
            args_raw,
            tool_index,
            ..
        } = block
        {
            args_raw.push_str(chunk);
            *tool_index
        } else {
            return Err(ModelConfigError::invalid_response(
                "Internal tool block mismatch",
            ));
        };
        events.push(StreamEvent::ToolCallDelta {
            index: tool_index,
            arguments_delta: chunk.to_string(),
        });
        Ok(())
    }

    fn last_kind(&self) -> Option<&'static str> {
        self.blocks.last().map(BuilderBlock::kind)
    }

    pub fn append_text_tail(
        &mut self,
        text: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if text.is_empty() {
            return Ok(());
        }
        let block_index = if self.last_kind() == Some("text") {
            self.blocks.len() - 1
        } else {
            self.add_text_block()
        };
        self.append_text(block_index, text, events)
    }

    pub fn append_thinking_tail(
        &mut self,
        thinking: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if thinking.is_empty() {
            return Ok(());
        }
        let block_index = if self.last_kind() == Some("thinking") {
            self.blocks.len() - 1
        } else {
            self.add_thinking_block()
        };
        self.append_thinking(block_index, thinking, events)
    }

    pub fn set_signature_tail(
        &mut self,
        signature: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelConfigError> {
        if signature.is_empty() {
            return Ok(());
        }
        let block_index = if self.last_kind() == Some("thinking") {
            self.blocks.len() - 1
        } else {
            self.add_thinking_block()
        };
        self.set_signature(block_index, signature, events)
    }

    // -- non-streaming block operations --------------------------------------

    pub fn push_text_block(&mut self, text: &str) {
        let index = self.add_text_block();
        if let BuilderBlock::Text { text: stored } = &mut self.blocks[index] {
            *stored = text.to_string();
        }
    }

    pub fn push_thinking_block(&mut self, thinking: &str, signature: Option<&str>) {
        let index = self.add_thinking_block();
        if let BuilderBlock::Thinking { text, signature: stored } = &mut self.blocks[index] {
            *text = thinking.to_string();
            if let Some(signature) = signature {
                if !signature.is_empty() {
                    *stored = Some(signature.to_string());
                }
            }
        }
    }

    pub fn push_tool_block(&mut self, id: &str, name: &str, input: Map<String, Value>) {
        let (index, _) = self.add_tool_block(id, name);
        if let BuilderBlock::Tool { input: stored, .. } = &mut self.blocks[index] {
            *stored = Some(input);
        }
    }

    pub fn apply_signature_tail(
        &mut self,
        signature: &str,
        events: Option<&mut Vec<StreamEvent>>,
    ) -> Result<(), ModelConfigError> {
        if signature.is_empty() {
            return Ok(());
        }
        let block_index = if self.last_kind() == Some("thinking") {
            self.blocks.len() - 1
        } else {
            self.add_thinking_block()
        };
        match events {
            Some(events) => self.set_signature(block_index, signature, events),
            None => {
                if let BuilderBlock::Thinking { signature: stored, .. } = &mut self.blocks[block_index]
                {
                    *stored = Some(signature.to_string());
                }
                Ok(())
            }
        }
    }

    // -- response assembly ---------------------------------------------------

    fn build_content(&self) -> Result<Vec<ResponseContentBlock>, ModelConfigError> {
        let mut out = Vec::new();
        for block in &self.blocks {
            match block {
                BuilderBlock::Text { text } => {
                    if !text.is_empty() {
                        out.push(ResponseContentBlock::Text { text: text.clone() });
                    }
                }
                BuilderBlock::Thinking { text, signature } => {
                    let has_signature = signature
                        .as_deref()
                        .map(|value| !value.is_empty())
                        .unwrap_or(false);
                    if !text.is_empty() || has_signature {
                        out.push(ResponseContentBlock::Thinking {
                            thinking: text.clone(),
                            signature: if has_signature {
                                signature.clone()
                            } else {
                                None
                            },
                        });
                    }
                }
                BuilderBlock::Tool {
                    id,
                    name,
                    args_raw,
                    input,
                    ..
                } => {
                    let tool_input = match input {
                        Some(input) => Value::Object(input.clone()),
                        None => Value::Object(parse_tool_args(args_raw, "Streamed tool call")?),
                    };
                    out.push(ResponseContentBlock::ToolUse {
                        id: id.clone(),
                        name: name.clone(),
                        input: tool_input,
                    });
                }
            }
        }
        Ok(out)
    }

    pub fn build_response(&self, raw: Option<Value>) -> Result<ChatResponse, ModelConfigError> {
        let content = self.build_content()?;
        let mut stop_reason = self
            .stop_reason
            .clone()
            .unwrap_or_else(|| "end_turn".to_string());
        if stop_reason == "end_turn"
            && content
                .iter()
                .any(|block| matches!(block, ResponseContentBlock::ToolUse { .. }))
        {
            stop_reason = "tool_use".to_string();
        }
        let total_tokens = self
            .total_tokens
            .unwrap_or(self.input_tokens + self.output_tokens);
        let usage = Usage {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            total_tokens,
            cache_read_input_tokens: self.cache_read,
            reasoning_tokens: self.reasoning_tokens,
        };
        Ok(ChatResponse {
            id: self.id.clone(),
            model: self.model.clone(),
            provider: self.provider.clone(),
            endpoint: self.endpoint.clone(),
            api_style: self.api_style.clone(),
            content,
            stop_reason,
            usage,
            raw,
        })
    }

    pub fn finish_response(&self, raw: Option<Value>) -> Result<ChatResponse, ModelConfigError> {
        self.build_response(raw)
    }

    pub fn finish_events(
        &mut self,
        events: &mut Vec<StreamEvent>,
        stop_reason_override: Option<&str>,
    ) -> Result<(), ModelConfigError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        self.ensure_started(events);
        if self.stop_reason.is_none() {
            if let Some(override_reason) = stop_reason_override {
                self.stop_reason = Some(override_reason.to_string());
            }
        }
        let response = self.build_response(None)?;
        events.push(StreamEvent::Done { response });
        Ok(())
    }
}

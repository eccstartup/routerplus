"""Canonical chat request / response / streaming types shared by every API style.

The Python API uses snake_case fields. :func:`parse_chat_request` accepts the
shared snake_case JSON document used by all three routerplus libraries (and by
``testdata/call-cases.json``) and returns native dataclasses.
"""

from __future__ import annotations

import json
import math
from dataclasses import dataclass
from types import MappingProxyType
from typing import (
    Any,
    Callable,
    Dict,
    Iterable,
    List,
    Mapping,
    Optional,
    Protocol,
    Tuple,
    Union,
)

from .errors import ModelConfigError

REASONING_EFFORTS: Tuple[str, ...] = ("minimal", "low", "medium", "high", "xhigh", "max")
_MISSING = object()


def error_message(error: Any) -> str:
    return str(error)


def is_record(value: Any) -> bool:
    return isinstance(value, Mapping)


def _invalid(message: str) -> None:
    raise ModelConfigError("INVALID_PARAM", message)


def _coerce_number(value: Any) -> Any:
    if isinstance(value, float) and math.isfinite(value) and value.is_integer():
        return int(value)
    return value


# ---------------------------------------------------------------------------
# Request
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class TextBlock:
    text: str

    @property
    def type(self) -> str:
        return "text"


@dataclass(frozen=True)
class ImageBlock:
    url: Optional[str] = None
    media_type: Optional[str] = None
    data: Optional[str] = None

    @property
    def type(self) -> str:
        return "image"


@dataclass(frozen=True)
class ToolUseBlock:
    id: str
    name: str
    input: Mapping[str, Any]

    @property
    def type(self) -> str:
        return "tool_use"


@dataclass(frozen=True)
class ToolResultBlock:
    tool_use_id: str
    content: Union[str, Tuple[TextBlock, ...]] = ""
    is_error: Optional[bool] = None

    @property
    def type(self) -> str:
        return "tool_result"


@dataclass(frozen=True)
class ThinkingBlock:
    thinking: str
    signature: Optional[str] = None

    @property
    def type(self) -> str:
        return "thinking"


ContentBlock = Union[TextBlock, ImageBlock, ToolUseBlock, ToolResultBlock, ThinkingBlock]
ToolResultContent = Union[str, Tuple[TextBlock, ...]]


@dataclass(frozen=True)
class ChatMessage:
    role: str
    content: Union[str, Tuple[ContentBlock, ...]]


@dataclass(frozen=True)
class ToolDefinition:
    name: str
    description: Optional[str] = None
    input_schema: Optional[Mapping[str, Any]] = None


@dataclass(frozen=True)
class ToolChoice:
    name: str
    type: str = "tool"


ToolChoiceValue = Union[str, ToolChoice, Mapping[str, Any]]


@dataclass(frozen=True)
class ChatRequest:
    messages: Tuple[ChatMessage, ...]
    model: Optional[str] = None
    system: Optional[str] = None
    max_tokens: Optional[Any] = None
    temperature: Optional[Any] = None
    top_p: Optional[Any] = None
    stop: Optional[Tuple[str, ...]] = None
    reasoning_effort: Optional[str] = None
    tools: Optional[Tuple[ToolDefinition, ...]] = None
    tool_choice: Optional[ToolChoiceValue] = None


@dataclass(frozen=True)
class PreparedChatRequest:
    method: str
    url: str
    headers: Mapping[str, str]
    body: str
    body_json: Mapping[str, Any]
    upstream_stream: bool
    api_style: str
    model: str


# ---------------------------------------------------------------------------
# Response
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Usage:
    input_tokens: int
    output_tokens: int
    total_tokens: int
    cache_read_input_tokens: int
    reasoning_tokens: int


@dataclass(frozen=True)
class TextResponseBlock:
    text: str

    @property
    def type(self) -> str:
        return "text"


@dataclass(frozen=True)
class ThinkingResponseBlock:
    thinking: str
    signature: Optional[str] = None

    @property
    def type(self) -> str:
        return "thinking"


@dataclass(frozen=True)
class ToolUseResponseBlock:
    id: str
    name: str
    input: Mapping[str, Any]

    @property
    def type(self) -> str:
        return "tool_use"


ResponseContentBlock = Union[TextResponseBlock, ThinkingResponseBlock, ToolUseResponseBlock]


@dataclass(frozen=True)
class ChatResponse:
    id: str
    model: str
    provider: str
    endpoint: str
    api_style: str
    content: Tuple[ResponseContentBlock, ...]
    stop_reason: str
    usage: Usage
    raw: Any = None


# ---------------------------------------------------------------------------
# Stream events
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class MessageStartEvent:
    id: str
    model: str

    @property
    def type(self) -> str:
        return "message_start"


@dataclass(frozen=True)
class TextDeltaEvent:
    text: str

    @property
    def type(self) -> str:
        return "text_delta"


@dataclass(frozen=True)
class ThinkingDeltaEvent:
    thinking: str

    @property
    def type(self) -> str:
        return "thinking_delta"


@dataclass(frozen=True)
class SignatureDeltaEvent:
    signature: str

    @property
    def type(self) -> str:
        return "signature_delta"


@dataclass(frozen=True)
class ToolCallStartEvent:
    index: int
    id: str
    name: str

    @property
    def type(self) -> str:
        return "tool_call_start"


@dataclass(frozen=True)
class ToolCallDeltaEvent:
    index: int
    arguments_delta: str

    @property
    def type(self) -> str:
        return "tool_call_delta"


@dataclass(frozen=True)
class DoneEvent:
    response: ChatResponse

    @property
    def type(self) -> str:
        return "done"


StreamEvent = Union[
    MessageStartEvent,
    TextDeltaEvent,
    ThinkingDeltaEvent,
    SignatureDeltaEvent,
    ToolCallStartEvent,
    ToolCallDeltaEvent,
    DoneEvent,
]


class ChatStreamDecoder(Protocol):
    def push(self, chunk: Union[str, bytes, bytearray]) -> List[StreamEvent]:
        ...

    def finish(self) -> List[StreamEvent]:
        ...


# ---------------------------------------------------------------------------
# HTTP transport
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class HttpRequest:
    method: str
    url: str
    headers: Mapping[str, str]
    body: str


class HttpResponse:
    """Response returned by a transport.

    Construct one from a complete body (``HttpResponse(200, text)``) or from an
    iterable of string/bytes chunks (``HttpResponse(200, chunks=[...])``).
    """

    def __init__(
        self,
        status: int,
        body: Union[str, bytes, None] = None,
        *,
        chunks: Optional[Iterable[Union[str, bytes]]] = None,
        headers: Optional[Mapping[str, str]] = None,
    ) -> None:
        self.status = status
        self.headers: Mapping[str, str] = MappingProxyType(dict(headers or {}))
        self._body = body
        self._chunks = chunks
        self._text_cache: Optional[str] = None

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 300

    def text(self) -> str:
        if self._text_cache is not None:
            return self._text_cache
        if self._chunks is not None:
            import codecs

            decoder = codecs.getincrementaldecoder("utf-8")("replace")
            parts: List[str] = []
            for chunk in self._chunks:
                if isinstance(chunk, str):
                    parts.append(chunk)
                else:
                    parts.append(decoder.decode(bytes(chunk), final=False))
            parts.append(decoder.decode(b"", final=True))
            self._text_cache = "".join(parts)
            return self._text_cache
        if self._body is None:
            self._text_cache = ""
        elif isinstance(self._body, bytes):
            self._text_cache = self._body.decode("utf-8", errors="replace")
        else:
            self._text_cache = self._body
        return self._text_cache

    def iter_chunks(self) -> Iterable[Union[str, bytes]]:
        if self._text_cache is not None:
            if self._text_cache:
                yield self._text_cache
            return
        if self._chunks is not None:
            for chunk in self._chunks:
                yield chunk
            return
        if self._body is not None:
            yield self._body


HttpTransport = Callable[[HttpRequest], HttpResponse]


# ---------------------------------------------------------------------------
# Parsing and validation
# ---------------------------------------------------------------------------


def _optional_str(obj: Mapping[str, Any], key: str, path: str) -> Optional[str]:
    if key not in obj:
        return None
    value = obj[key]
    if not isinstance(value, str):
        _invalid("%s.%s must be a string" % (path, key))
    return value


def _optional_number(obj: Mapping[str, Any], key: str, path: str) -> Optional[Any]:
    if key not in obj:
        return None
    value = obj[key]
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        _invalid("%s.%s must be a number" % (path, key))
    return _coerce_number(value)


def _is_number(value: Any) -> bool:
    return (
        not isinstance(value, bool)
        and isinstance(value, (int, float))
        and math.isfinite(value)
    )


def _parse_string_array(value: Any, path: str) -> Tuple[str, ...]:
    if not isinstance(value, (list, tuple)) or any(not isinstance(item, str) for item in value):
        _invalid("%s must be an array of strings" % path)
    return tuple(value)


def _parse_reasoning_effort(value: Any, path: str) -> str:
    if not isinstance(value, str) or value not in REASONING_EFFORTS:
        _invalid("%s must be one of %s" % (path, ", ".join(REASONING_EFFORTS)))
    return value


def _parse_block(value: Any, path: str) -> ContentBlock:
    if not isinstance(value, Mapping):
        _invalid("%s must be an object" % path)
    block_type = value.get("type")
    if not isinstance(block_type, str):
        _invalid("%s.type must be a string" % path)
    if block_type == "text":
        if not isinstance(value.get("text"), str):
            _invalid("%s.text must be a string" % path)
        return TextBlock(text=value["text"])
    if block_type == "image":
        url = _optional_str(value, "url", path)
        media_type = _optional_str(value, "media_type", path)
        data = _optional_str(value, "data", path)
        if url is None and data is None:
            _invalid('%s must include "url" or "data"' % path)
        return ImageBlock(url=url, media_type=media_type, data=data)
    if block_type == "tool_use":
        if not isinstance(value.get("id"), str):
            _invalid("%s.id must be a string" % path)
        name = value.get("name")
        if not isinstance(name, str) or name == "":
            _invalid("%s.name must be a non-empty string" % path)
        raw_input = value.get("input", _MISSING)
        if raw_input is _MISSING:
            tool_input: Dict[str, Any] = {}
        else:
            if not isinstance(raw_input, Mapping):
                _invalid("%s.input must be an object" % path)
            tool_input = dict(raw_input)
        return ToolUseBlock(id=value["id"], name=name, input=tool_input)
    if block_type == "tool_result":
        if not isinstance(value.get("tool_use_id"), str):
            _invalid("%s.tool_use_id must be a string" % path)
        raw_content = value.get("content", _MISSING)
        if raw_content is _MISSING:
            content: ToolResultContent = ""
        elif isinstance(raw_content, str):
            content = raw_content
        elif isinstance(raw_content, (list, tuple)):
            blocks: List[TextBlock] = []
            for index, item in enumerate(raw_content):
                if (
                    not isinstance(item, Mapping)
                    or item.get("type") != "text"
                    or not isinstance(item.get("text"), str)
                ):
                    _invalid("%s.content[%d] must be a text block" % (path, index))
                blocks.append(TextBlock(text=item["text"]))
            content = tuple(blocks)
        else:
            _invalid("%s.content must be a string or an array of text blocks" % path)
        is_error: Optional[bool] = None
        if "is_error" in value:
            if not isinstance(value["is_error"], bool):
                _invalid("%s.is_error must be a boolean" % path)
            is_error = value["is_error"]
        return ToolResultBlock(tool_use_id=value["tool_use_id"], content=content, is_error=is_error)
    if block_type == "thinking":
        if not isinstance(value.get("thinking"), str):
            _invalid("%s.thinking must be a string" % path)
        signature = _optional_str(value, "signature", path)
        return ThinkingBlock(thinking=value["thinking"], signature=signature)
    _invalid('%s.type: unknown content block type "%s"' % (path, block_type))
    raise AssertionError("unreachable")


def _parse_message(value: Any, path: str) -> ChatMessage:
    if not isinstance(value, Mapping):
        _invalid("%s must be an object" % path)
    role = value.get("role")
    if role not in ("user", "assistant"):
        _invalid('%s.role must be "user" or "assistant"' % path)
    content = value.get("content")
    if isinstance(content, str):
        return ChatMessage(role=role, content=content)
    if not isinstance(content, (list, tuple)):
        _invalid("%s.content must be a string or an array of content blocks" % path)
    blocks = tuple(
        _parse_block(block, "%s.content[%d]" % (path, index))
        for index, block in enumerate(content)
    )
    return ChatMessage(role=role, content=blocks)


def _parse_tools(value: Any, path: str) -> Tuple[ToolDefinition, ...]:
    if not isinstance(value, (list, tuple)):
        _invalid("%s must be an array" % path)
    tools: List[ToolDefinition] = []
    for index, item in enumerate(value):
        item_path = "%s[%d]" % (path, index)
        if not isinstance(item, Mapping):
            _invalid("%s must be an object" % item_path)
        name = item.get("name")
        if not isinstance(name, str) or name == "":
            _invalid("%s.name must be a non-empty string" % item_path)
        description = _optional_str(item, "description", item_path)
        input_schema: Optional[Dict[str, Any]] = None
        if "input_schema" in item:
            raw_schema = item["input_schema"]
            if not isinstance(raw_schema, Mapping):
                _invalid("%s.input_schema must be an object" % item_path)
            input_schema = dict(raw_schema)
        tools.append(
            ToolDefinition(name=name, description=description, input_schema=input_schema)
        )
    return tuple(tools)


def _parse_tool_choice(value: Any, path: str) -> ToolChoiceValue:
    if isinstance(value, str):
        if value in ("auto", "none", "required"):
            return value
        _invalid(
            '%s must be "auto", "none", "required", or {"type": "tool", "name": ...}' % path
        )
    if (
        isinstance(value, Mapping)
        and value.get("type") == "tool"
        and isinstance(value.get("name"), str)
        and value["name"] != ""
    ):
        return ToolChoice(name=value["name"])
    _invalid('%s must be "auto", "none", "required", or {"type": "tool", "name": ...}' % path)
    raise AssertionError("unreachable")


def parse_chat_request(input: Any) -> ChatRequest:
    """Parse the canonical snake_case JSON chat request into native dataclasses."""
    if isinstance(input, ChatRequest):
        validate_chat_request(input)
        return input
    raw: Any = input
    if isinstance(input, str):
        try:
            raw = json.loads(input)
        except ValueError as exc:
            _invalid("Invalid chat request JSON: %s" % exc)
    if not isinstance(raw, Mapping):
        _invalid("Chat request must be a JSON object")

    model = _optional_str(raw, "model", "request")
    system = _optional_str(raw, "system", "request")
    raw_messages = raw.get("messages")
    if not isinstance(raw_messages, (list, tuple)) or len(raw_messages) == 0:
        _invalid("request.messages must be a non-empty array")
    messages = tuple(
        _parse_message(message, "request.messages[%d]" % index)
        for index, message in enumerate(raw_messages)
    )
    max_tokens = _optional_number(raw, "max_tokens", "request")
    if max_tokens is not None and max_tokens <= 0:
        _invalid("request.max_tokens must be positive")
    temperature = _optional_number(raw, "temperature", "request")
    top_p = _optional_number(raw, "top_p", "request")
    stop = None
    if "stop" in raw:
        stop = _parse_string_array(raw["stop"], "request.stop")
    reasoning_effort = None
    if "reasoning_effort" in raw:
        reasoning_effort = _parse_reasoning_effort(raw["reasoning_effort"], "request.reasoning_effort")
    tools = None
    if "tools" in raw:
        tools = _parse_tools(raw["tools"], "request.tools")
    tool_choice = None
    if "tool_choice" in raw:
        tool_choice = _parse_tool_choice(raw["tool_choice"], "request.tool_choice")

    request = ChatRequest(
        messages=messages,
        model=model,
        system=system,
        max_tokens=max_tokens,
        temperature=temperature,
        top_p=top_p,
        stop=stop,
        reasoning_effort=reasoning_effort,
        tools=tools,
        tool_choice=tool_choice,
    )
    validate_chat_request(request)
    return request


def _validate_native_block(block: Any, path: str) -> None:
    if isinstance(block, TextBlock):
        if not isinstance(block.text, str):
            _invalid("%s.text must be a string" % path)
        return
    if isinstance(block, ImageBlock):
        if block.url is not None and not isinstance(block.url, str):
            _invalid("%s.url must be a string" % path)
        if block.data is not None and not isinstance(block.data, str):
            _invalid("%s.data must be a string" % path)
        if block.media_type is not None and not isinstance(block.media_type, str):
            _invalid("%s.media_type must be a string" % path)
        if block.url is None and block.data is None:
            _invalid('%s must include "url" or "data"' % path)
        return
    if isinstance(block, ToolUseBlock):
        if not isinstance(block.id, str):
            _invalid("%s.id must be a string" % path)
        if not isinstance(block.name, str) or block.name == "":
            _invalid("%s.name must be a non-empty string" % path)
        if not isinstance(block.input, Mapping):
            _invalid("%s.input must be an object" % path)
        return
    if isinstance(block, ToolResultBlock):
        if not isinstance(block.tool_use_id, str):
            _invalid("%s.tool_use_id must be a string" % path)
        content = block.content
        if not isinstance(content, str):
            if not isinstance(content, (list, tuple)):
                _invalid("%s.content must be a string or an array of text blocks" % path)
            for index, item in enumerate(content):
                if not isinstance(item, TextBlock):
                    _invalid("%s.content[%d] must be a text block" % (path, index))
        if block.is_error is not None and not isinstance(block.is_error, bool):
            _invalid("%s.is_error must be a boolean" % path)
        return
    if isinstance(block, ThinkingBlock):
        if not isinstance(block.thinking, str):
            _invalid("%s.thinking must be a string" % path)
        if block.signature is not None and not isinstance(block.signature, str):
            _invalid("%s.signature must be a string" % path)
        return
    _invalid("%s.type: unknown content block type" % path)


def validate_chat_request(request: ChatRequest) -> None:
    """Runtime validation for native :class:`ChatRequest` objects."""
    if not isinstance(request, ChatRequest):
        _invalid("Chat request must be an object")
    if request.model is not None and not isinstance(request.model, str):
        _invalid("request.model must be a string")
    if request.system is not None and not isinstance(request.system, str):
        _invalid("request.system must be a string")
    if not isinstance(request.messages, (list, tuple)) or len(request.messages) == 0:
        _invalid("request.messages must be a non-empty array")
    for index, message in enumerate(request.messages):
        path = "request.messages[%d]" % index
        if not isinstance(message, ChatMessage):
            _invalid("%s must be an object" % path)
        if message.role not in ("user", "assistant"):
            _invalid('%s.role must be "user" or "assistant"' % path)
        if isinstance(message.content, str):
            continue
        if not isinstance(message.content, (list, tuple)):
            _invalid("%s.content must be a string or an array of content blocks" % path)
        for block_index, block in enumerate(message.content):
            _validate_native_block(block, "%s.content[%d]" % (path, block_index))
    for key, value in (
        ("max_tokens", request.max_tokens),
        ("temperature", request.temperature),
        ("top_p", request.top_p),
    ):
        if value is not None and not _is_number(value):
            _invalid("request.%s must be a number" % key)
    if request.max_tokens is not None and request.max_tokens <= 0:
        _invalid("request.max_tokens must be positive")
    if request.stop is not None:
        if not isinstance(request.stop, (list, tuple)) or any(
            not isinstance(item, str) for item in request.stop
        ):
            _invalid("request.stop must be an array of strings")
    if request.reasoning_effort is not None and request.reasoning_effort not in REASONING_EFFORTS:
        _invalid("request.reasoning_effort is invalid")
    if request.tools is not None:
        if not isinstance(request.tools, (list, tuple)):
            _invalid("request.tools must be an array")
        for index, tool in enumerate(request.tools):
            path = "request.tools[%d]" % index
            if not isinstance(tool, ToolDefinition):
                _invalid("%s must be an object" % path)
            if not isinstance(tool.name, str) or tool.name == "":
                _invalid("%s.name must be a non-empty string" % path)
            if tool.description is not None and not isinstance(tool.description, str):
                _invalid("%s.description must be a string" % path)
            if tool.input_schema is not None and not isinstance(tool.input_schema, Mapping):
                _invalid("%s.input_schema must be an object" % path)
    if request.tool_choice is not None:
        choice = request.tool_choice
        if isinstance(choice, str):
            if choice not in ("auto", "none", "required"):
                _invalid("request.tool_choice is invalid")
        elif isinstance(choice, ToolChoice):
            if choice.type != "tool" or not isinstance(choice.name, str) or choice.name == "":
                _invalid("request.tool_choice is invalid")
        elif isinstance(choice, Mapping):
            if (
                choice.get("type") != "tool"
                or not isinstance(choice.get("name"), str)
                or choice["name"] == ""
            ):
                _invalid("request.tool_choice is invalid")
        else:
            _invalid("request.tool_choice is invalid")


# ---------------------------------------------------------------------------
# Canonical JSON output
# ---------------------------------------------------------------------------


def response_content_block_to_json(block: ResponseContentBlock) -> Dict[str, Any]:
    if isinstance(block, TextResponseBlock):
        return {"type": "text", "text": block.text}
    if isinstance(block, ThinkingResponseBlock):
        out: Dict[str, Any] = {"type": "thinking", "thinking": block.thinking}
        if block.signature is not None:
            out["signature"] = block.signature
        return out
    return {"type": "tool_use", "id": block.id, "name": block.name, "input": dict(block.input)}


def chat_response_to_json(response: ChatResponse) -> Dict[str, Any]:
    return {
        "id": response.id,
        "model": response.model,
        "provider": response.provider,
        "endpoint": response.endpoint,
        "api_style": response.api_style,
        "content": [response_content_block_to_json(block) for block in response.content],
        "stop_reason": response.stop_reason,
        "usage": {
            "input_tokens": response.usage.input_tokens,
            "output_tokens": response.usage.output_tokens,
            "total_tokens": response.usage.total_tokens,
            "cache_read_input_tokens": response.usage.cache_read_input_tokens,
            "reasoning_tokens": response.usage.reasoning_tokens,
        },
        "raw": response.raw,
    }


def stream_event_to_json(event: StreamEvent) -> Dict[str, Any]:
    if isinstance(event, MessageStartEvent):
        return {"type": "message_start", "id": event.id, "model": event.model}
    if isinstance(event, TextDeltaEvent):
        return {"type": "text_delta", "text": event.text}
    if isinstance(event, ThinkingDeltaEvent):
        return {"type": "thinking_delta", "thinking": event.thinking}
    if isinstance(event, SignatureDeltaEvent):
        return {"type": "signature_delta", "signature": event.signature}
    if isinstance(event, ToolCallStartEvent):
        return {
            "type": "tool_call_start",
            "index": event.index,
            "id": event.id,
            "name": event.name,
        }
    if isinstance(event, ToolCallDeltaEvent):
        return {
            "type": "tool_call_delta",
            "index": event.index,
            "arguments_delta": event.arguments_delta,
        }
    return {"type": "done", "response": chat_response_to_json(event.response)}


__all__ = [
    "REASONING_EFFORTS",
    "error_message",
    "is_record",
    "TextBlock",
    "ImageBlock",
    "ToolUseBlock",
    "ToolResultBlock",
    "ThinkingBlock",
    "ContentBlock",
    "ToolResultContent",
    "ChatMessage",
    "ToolDefinition",
    "ToolChoice",
    "ToolChoiceValue",
    "ChatRequest",
    "PreparedChatRequest",
    "Usage",
    "TextResponseBlock",
    "ThinkingResponseBlock",
    "ToolUseResponseBlock",
    "ResponseContentBlock",
    "ChatResponse",
    "MessageStartEvent",
    "TextDeltaEvent",
    "ThinkingDeltaEvent",
    "SignatureDeltaEvent",
    "ToolCallStartEvent",
    "ToolCallDeltaEvent",
    "DoneEvent",
    "StreamEvent",
    "ChatStreamDecoder",
    "HttpRequest",
    "HttpResponse",
    "HttpTransport",
    "parse_chat_request",
    "validate_chat_request",
    "response_content_block_to_json",
    "chat_response_to_json",
    "stream_event_to_json",
]

"""Internal helpers shared by every protocol adapter: SSE framing, the canonical
response/stream builder, and small parsing utilities."""

from __future__ import annotations

import codecs
import json
import math
from typing import Any, Callable, Dict, List, Mapping, Optional, Tuple, Union

from .call_types import (
    ChatResponse,
    ChatStreamDecoder,
    DoneEvent,
    ImageBlock,
    MessageStartEvent,
    ResponseContentBlock,
    SignatureDeltaEvent,
    StreamEvent,
    TextDeltaEvent,
    TextResponseBlock,
    ThinkingDeltaEvent,
    ThinkingResponseBlock,
    ToolCallDeltaEvent,
    ToolCallStartEvent,
    ToolUseResponseBlock,
    Usage,
    is_record,
)
from .errors import ModelConfigError


class _TextBlockState:
    kind = "text"

    def __init__(self) -> None:
        self.text = ""


class _ThinkingBlockState:
    kind = "thinking"

    def __init__(self) -> None:
        self.text = ""
        self.signature: Optional[str] = None


class _ToolBlockState:
    kind = "tool"

    def __init__(self, id: str, name: str, tool_index: int) -> None:
        self.id = id
        self.name = name
        self.args_raw = ""
        self.tool_index = tool_index
        self.input: Optional[Dict[str, Any]] = None


InternalBlock = Union[_TextBlockState, _ThinkingBlockState, _ToolBlockState]


class SseParser:
    """Server-sent events parser supporting arbitrary chunk boundaries and CRLF."""

    def __init__(self, on_frame: Callable[[Optional[str], str], None]) -> None:
        self._decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self._buffer = ""
        self._event_name: Optional[str] = None
        self._data_lines: List[str] = []
        self._on_frame = on_frame

    def push(self, chunk: Union[str, bytes, bytearray]) -> None:
        if isinstance(chunk, str):
            self._buffer += chunk
        else:
            self._buffer += self._decoder.decode(bytes(chunk), final=False)
        self._drain(False)

    def finish(self) -> None:
        self._buffer += self._decoder.decode(b"", final=True)
        self._drain(True)
        if self._data_lines:
            self._dispatch()

    def _drain(self, final: bool) -> None:
        while True:
            newline = self._buffer.find("\n")
            if newline == -1:
                break
            line = self._buffer[:newline]
            self._buffer = self._buffer[newline + 1 :]
            if line.endswith("\r"):
                line = line[:-1]
            self._process_line(line)
        if final and len(self._buffer) > 0:
            line = self._buffer
            self._buffer = ""
            if line.endswith("\r"):
                line = line[:-1]
            self._process_line(line)

    def _process_line(self, line: str) -> None:
        if len(line) == 0:
            self._dispatch()
            return
        if line.startswith(":"):
            return
        colon = line.find(":")
        field = line if colon == -1 else line[:colon]
        value = "" if colon == -1 else line[colon + 1 :]
        if value.startswith(" "):
            value = value[1:]
        if field == "event":
            self._event_name = value
        elif field == "data":
            self._data_lines.append(value)

    def _dispatch(self) -> None:
        data_lines = self._data_lines
        event_name = self._event_name
        self._event_name = None
        self._data_lines = []
        if len(data_lines) == 0:
            return
        self._on_frame(event_name, "\n".join(data_lines))


class _SseDecoder:
    def __init__(
        self,
        on_frame: Callable[[Optional[str], str, List[StreamEvent]], None],
        on_finish: Callable[[List[StreamEvent]], None],
    ) -> None:
        self._current: List[StreamEvent] = []
        self._on_frame = on_frame
        self._on_finish = on_finish
        self._parser = SseParser(self._handle_frame)

    def _handle_frame(self, event: Optional[str], data: str) -> None:
        self._on_frame(event, data, self._current)

    def push(self, chunk: Union[str, bytes, bytearray]) -> List[StreamEvent]:
        self._current = []
        self._parser.push(chunk)
        out = self._current
        self._current = []
        return out

    def finish(self) -> List[StreamEvent]:
        self._current = []
        self._parser.finish()
        self._on_finish(self._current)
        out = self._current
        self._current = []
        return out


def make_sse_decoder(
    on_frame: Callable[[Optional[str], str, List[StreamEvent]], None],
    on_finish: Callable[[List[StreamEvent]], None],
) -> ChatStreamDecoder:
    return _SseDecoder(on_frame, on_finish)


def token_value(value: Any) -> Optional[float]:
    if isinstance(value, bool):
        return None
    if isinstance(value, (int, float)):
        if not math.isfinite(value):
            return None
        if isinstance(value, float) and value.is_integer():
            return int(value)
        return value
    if isinstance(value, str) and value.strip() != "":
        try:
            parsed = float(value)
        except ValueError:
            return None
        if not math.isfinite(parsed):
            return None
        return int(parsed) if parsed.is_integer() else parsed
    return None


def token_or_zero(value: Any) -> float:
    parsed = token_value(value)
    return 0 if parsed is None else parsed


def parse_tool_args(raw: str, context: str) -> Dict[str, Any]:
    trimmed = raw.strip()
    if len(trimmed) == 0:
        return {}
    try:
        parsed = json.loads(trimmed)
    except ValueError as exc:
        raise ModelConfigError(
            "INVALID_RESPONSE",
            "%s: tool arguments are not valid JSON (%s)" % (context, exc),
        ) from exc
    if not is_record(parsed):
        raise ModelConfigError(
            "INVALID_RESPONSE", "%s: tool arguments must be a JSON object" % context
        )
    return dict(parsed)


def tool_result_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if not isinstance(content, (list, tuple)):
        return ""
    parts: List[str] = []
    for block in content:
        if isinstance(block, Mapping):
            text = block.get("text")
            parts.append(text if isinstance(text, str) else "")
        else:
            text = getattr(block, "text", None)
            parts.append(text if isinstance(text, str) else "")
    return "\n".join(parts)


def tool_result_text_blocks(content: Any) -> List[Dict[str, str]]:
    if isinstance(content, str):
        return [{"type": "text", "text": content}]
    if not isinstance(content, (list, tuple)):
        return [{"type": "text", "text": ""}]
    blocks: List[Dict[str, str]] = []
    for block in content:
        if isinstance(block, Mapping):
            text = block.get("text")
            is_text = block.get("type", "text") == "text"
        else:
            text = getattr(block, "text", None)
            is_text = getattr(block, "type", None) == "text"
        if is_text and isinstance(text, str):
            blocks.append({"type": "text", "text": text})
    return blocks if blocks else [{"type": "text", "text": ""}]


def image_to_url(block: ImageBlock) -> str:
    if block.data is not None:
        media_type = block.media_type if block.media_type is not None else "image/png"
        return "data:%s;base64,%s" % (media_type, block.data)
    if block.url is not None:
        return block.url
    raise ModelConfigError("INVALID_PARAM", 'Image block must include "url" or "data"')


def effort_to_budget(effort: str) -> int:
    return {
        "minimal": 512,
        "low": 4096,
        "medium": 16384,
        "high": 65536,
        "xhigh": 131072,
        "max": -1,
    }.get(effort, -1)


class StreamBuilder:
    """Accumulates canonical response content and stream events while protocol
    decoders translate upstream frames."""

    def __init__(self, connection: Any, model: str) -> None:
        self.connection = connection
        self.id = "msg_unknown"
        self.model = model if len(model) > 0 else (connection.model or "")
        self._started = False
        self._finished = False
        self._blocks: List[InternalBlock] = []
        self._tool_count = 0
        self._stop_reason: Optional[str] = None
        self._input_tokens = 0
        self._output_tokens = 0
        self._total_tokens: Optional[float] = None
        self._cache_read = 0
        self._reasoning_tokens = 0

    @property
    def tool_block_count(self) -> int:
        return self._tool_count

    def has_content(self) -> bool:
        return len(self._blocks) > 0

    def update_identity(self, id: Optional[str] = None, model: Optional[str] = None) -> None:
        if id is not None and len(id) > 0:
            self.id = id
        if model is not None and len(model) > 0:
            self.model = model

    def set_stop_reason(self, reason: str) -> None:
        self._stop_reason = reason

    def set_usage(self, update: Mapping[str, Any]) -> None:
        if update.get("input_tokens") is not None:
            self._input_tokens = update["input_tokens"]
        if update.get("output_tokens") is not None:
            self._output_tokens = update["output_tokens"]
        if update.get("total_tokens") is not None:
            self._total_tokens = update["total_tokens"]
        if update.get("cache_read_input_tokens") is not None:
            self._cache_read = update["cache_read_input_tokens"]
        if update.get("reasoning_tokens") is not None:
            self._reasoning_tokens = update["reasoning_tokens"]

    def get_usage(self) -> Dict[str, Any]:
        return {
            "input_tokens": self._input_tokens,
            "output_tokens": self._output_tokens,
            "total_tokens": self._total_tokens,
            "cache_read_input_tokens": self._cache_read,
            "reasoning_tokens": self._reasoning_tokens,
        }

    def ensure_started(self, events: List[StreamEvent]) -> None:
        if self._started:
            return
        self._started = True
        events.append(MessageStartEvent(id=self.id, model=self.model))

    # -- streaming block operations ------------------------------------------

    def add_text_block(self) -> int:
        self._blocks.append(_TextBlockState())
        return len(self._blocks) - 1

    def add_thinking_block(self) -> int:
        self._blocks.append(_ThinkingBlockState())
        return len(self._blocks) - 1

    def add_tool_block(self, id: str, name: str) -> Tuple[int, int]:
        tool_index = self._tool_count
        self._tool_count += 1
        self._blocks.append(_ToolBlockState(id, name, tool_index))
        return len(self._blocks) - 1, tool_index

    def start_tool(self, id: str, name: str, events: List[StreamEvent]) -> int:
        block_index, tool_index = self.add_tool_block(id, name)
        events.append(ToolCallStartEvent(index=tool_index, id=id, name=name))
        return block_index

    def _check_block(self, block_index: int, kind: str, message: str) -> Any:
        if block_index < 0 or block_index >= len(self._blocks):
            raise ModelConfigError("INVALID_RESPONSE", message)
        block = self._blocks[block_index]
        if block.kind != kind:
            raise ModelConfigError("INVALID_RESPONSE", message)
        return block

    def append_text(self, block_index: int, text: str, events: List[StreamEvent]) -> None:
        if len(text) == 0:
            return
        block = self._check_block(block_index, "text", "Internal text block mismatch")
        block.text += text
        events.append(TextDeltaEvent(text=text))

    def append_thinking(
        self, block_index: int, thinking: str, events: List[StreamEvent]
    ) -> None:
        if len(thinking) == 0:
            return
        block = self._check_block(block_index, "thinking", "Internal thinking block mismatch")
        block.text += thinking
        events.append(ThinkingDeltaEvent(thinking=thinking))

    def set_signature(
        self, block_index: int, signature: str, events: List[StreamEvent]
    ) -> None:
        if len(signature) == 0:
            return
        block = self._check_block(block_index, "thinking", "Internal thinking block mismatch")
        block.signature = signature
        events.append(SignatureDeltaEvent(signature=signature))

    def append_tool_args(
        self, block_index: int, chunk: str, events: List[StreamEvent]
    ) -> None:
        if len(chunk) == 0:
            return
        block = self._check_block(block_index, "tool", "Internal tool block mismatch")
        block.args_raw += chunk
        events.append(ToolCallDeltaEvent(index=block.tool_index, arguments_delta=chunk))

    def _last_block(self) -> Optional[InternalBlock]:
        return self._blocks[-1] if self._blocks else None

    def append_text_tail(self, text: str, events: List[StreamEvent]) -> None:
        if len(text) == 0:
            return
        last = self._last_block()
        block_index = (
            len(self._blocks) - 1 if last is not None and last.kind == "text" else self.add_text_block()
        )
        self.append_text(block_index, text, events)

    def append_thinking_tail(self, thinking: str, events: List[StreamEvent]) -> None:
        if len(thinking) == 0:
            return
        last = self._last_block()
        block_index = (
            len(self._blocks) - 1
            if last is not None and last.kind == "thinking"
            else self.add_thinking_block()
        )
        self.append_thinking(block_index, thinking, events)

    def set_signature_tail(self, signature: str, events: List[StreamEvent]) -> None:
        if len(signature) == 0:
            return
        last = self._last_block()
        block_index = (
            len(self._blocks) - 1
            if last is not None and last.kind == "thinking"
            else self.add_thinking_block()
        )
        self.set_signature(block_index, signature, events)

    # -- non-streaming block operations --------------------------------------

    def push_text_block(self, text: str) -> None:
        self.add_text_block()
        block = self._last_block()
        if isinstance(block, _TextBlockState):
            block.text = text

    def push_thinking_block(self, thinking: str, signature: Optional[str] = None) -> None:
        self.add_thinking_block()
        block = self._last_block()
        if isinstance(block, _ThinkingBlockState):
            block.text = thinking
            if signature is not None and len(signature) > 0:
                block.signature = signature

    def push_tool_block(self, id: str, name: str, input: Mapping[str, Any]) -> None:
        block_index, _ = self.add_tool_block(id, name)
        block = self._blocks[block_index]
        if isinstance(block, _ToolBlockState):
            block.input = dict(input)

    def apply_signature_tail(
        self, signature: str, events: Optional[List[StreamEvent]] = None
    ) -> None:
        if len(signature) == 0:
            return
        last = self._last_block()
        if isinstance(last, _ThinkingBlockState):
            if events is not None:
                self.set_signature(len(self._blocks) - 1, signature, events)
            else:
                last.signature = signature
            return
        block_index = self.add_thinking_block()
        if events is not None:
            self.set_signature(block_index, signature, events)
        else:
            block = self._blocks[block_index]
            if isinstance(block, _ThinkingBlockState):
                block.signature = signature

    # -- response assembly ---------------------------------------------------

    def _build_content(self) -> List[ResponseContentBlock]:
        out: List[ResponseContentBlock] = []
        for block in self._blocks:
            if isinstance(block, _TextBlockState):
                if len(block.text) > 0:
                    out.append(TextResponseBlock(text=block.text))
            elif isinstance(block, _ThinkingBlockState):
                has_signature = block.signature is not None and len(block.signature) > 0
                if len(block.text) > 0 or has_signature:
                    out.append(
                        ThinkingResponseBlock(
                            thinking=block.text,
                            signature=block.signature if has_signature else None,
                        )
                    )
            else:
                tool_input = (
                    block.input
                    if block.input is not None
                    else parse_tool_args(block.args_raw, "Streamed tool call")
                )
                out.append(
                    ToolUseResponseBlock(id=block.id, name=block.name, input=tool_input)
                )
        return out

    def build_response(self, raw: Any) -> ChatResponse:
        content = self._build_content()
        stop_reason = self._stop_reason if self._stop_reason is not None else "end_turn"
        if stop_reason == "end_turn" and any(
            isinstance(block, ToolUseResponseBlock) for block in content
        ):
            stop_reason = "tool_use"
        total_tokens = (
            self._total_tokens
            if self._total_tokens is not None
            else self._input_tokens + self._output_tokens
        )
        usage = Usage(
            input_tokens=self._input_tokens,
            output_tokens=self._output_tokens,
            total_tokens=total_tokens,
            cache_read_input_tokens=self._cache_read,
            reasoning_tokens=self._reasoning_tokens,
        )
        return ChatResponse(
            id=self.id,
            model=self.model,
            provider=self.connection.provider_id,
            endpoint=self.connection.endpoint_id,
            api_style=self.connection.api_style,
            content=tuple(content),
            stop_reason=stop_reason,
            usage=usage,
            raw=None if raw is None else raw,
        )

    def finish_response(self, raw: Any) -> ChatResponse:
        return self.build_response(raw)

    def finish_events(
        self, events: List[StreamEvent], stop_reason_override: Optional[str] = None
    ) -> None:
        if self._finished:
            return
        self._finished = True
        self.ensure_started(events)
        if self._stop_reason is None and stop_reason_override is not None:
            self._stop_reason = stop_reason_override
        response = self.build_response(None)
        events.append(DoneEvent(response=response))


__all__ = [
    "SseParser",
    "make_sse_decoder",
    "token_value",
    "token_or_zero",
    "parse_tool_args",
    "tool_result_text",
    "tool_result_text_blocks",
    "image_to_url",
    "effort_to_budget",
    "StreamBuilder",
]

"""Protocol adapters that translate between the canonical chat request/response
and each upstream API style."""

from __future__ import annotations

import json
import math
import re
from typing import Any, Dict, List, Mapping, Optional, Tuple, Union

from .call_builder import (
    StreamBuilder,
    effort_to_budget,
    image_to_url,
    make_sse_decoder,
    parse_tool_args,
    token_value,
    tool_result_text,
    tool_result_text_blocks,
)
from .call_types import (
    ChatRequest,
    ChatResponse,
    ChatStreamDecoder,
    ImageBlock,
    PreparedChatRequest,
    SignatureDeltaEvent,
    StreamEvent,
    TextBlock,
    ThinkingBlock,
    ThinkingResponseBlock,
    ToolChoice,
    ToolResultBlock,
    ToolUseBlock,
    is_record,
    validate_chat_request,
)
from .errors import ModelConfigError
from .template import fill_model, join_base_path, resolve_template

# ---------------------------------------------------------------------------
# Shared helpers
# ---------------------------------------------------------------------------


def _json_dumps(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def http_error_from_response_text(status: int, text: str) -> ModelConfigError:
    detail = ""
    trimmed = text.strip()
    if len(trimmed) > 0:
        try:
            parsed = json.loads(trimmed)
        except ValueError:
            parsed = None
        if is_record(parsed):
            err = parsed.get("error")
            if is_record(err) and isinstance(err.get("message"), str):
                detail = err["message"]
            elif isinstance(err, str):
                detail = err
            elif isinstance(parsed.get("message"), str):
                detail = parsed["message"]
            elif (
                isinstance(parsed.get("errors"), list)
                and len(parsed["errors"]) > 0
                and is_record(parsed["errors"][0])
                and isinstance(parsed["errors"][0].get("message"), str)
            ):
                detail = parsed["errors"][0]["message"]
        if len(detail) == 0:
            detail = trimmed[:500] + "..." if len(trimmed) > 500 else trimmed
    return ModelConfigError(
        "HTTP_ERROR", "HTTP %d%s" % (status, ": " + detail if detail else "")
    )


def _parse_json_text(text: str, context: str) -> Any:
    try:
        return json.loads(text)
    except ValueError as exc:
        raise ModelConfigError(
            "INVALID_RESPONSE", "%s: response is not valid JSON (%s)" % (context, exc)
        ) from exc


def _parse_response_object(text: str, context: str) -> Dict[str, Any]:
    parsed = _parse_json_text(text, context)
    if not is_record(parsed):
        raise ModelConfigError(
            "INVALID_RESPONSE", "%s: response must be a JSON object" % context
        )
    return parsed


def _extract_error_message(obj: Mapping[str, Any], fallback: str) -> str:
    err = obj.get("error")
    if is_record(err) and isinstance(err.get("message"), str):
        return err["message"]
    if isinstance(err, str) and len(err) > 0:
        return err
    response = obj.get("response")
    if is_record(response):
        nested = response.get("error")
        if is_record(nested) and isinstance(nested.get("message"), str):
            return nested["message"]
        if isinstance(nested, str) and len(nested) > 0:
            return nested
    if isinstance(obj.get("message"), str) and len(obj["message"]) > 0:
        return obj["message"]
    return fallback


def _string_field(obj: Mapping[str, Any], key: str) -> Optional[str]:
    value = obj.get(key)
    return value if isinstance(value, str) else None


def _non_empty_string_field(obj: Mapping[str, Any], key: str) -> Optional[str]:
    value = obj.get(key)
    return value if isinstance(value, str) and len(value) > 0 else None


def _number_field(obj: Mapping[str, Any], key: str, default: int = 0) -> Any:
    value = obj.get(key)
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return default
    if not math.isfinite(value):
        return default
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return value


def _copy_headers(connection: Any) -> Dict[str, str]:
    return dict(connection.headers)


def _set_header(headers: Dict[str, str], name: str, value: str) -> None:
    lower = name.lower()
    for key in list(headers.keys()):
        if key.lower() == lower:
            headers[key] = value
            return
    headers[name] = value


def _resolve_model(connection: Any, request: ChatRequest) -> str:
    if request.model is not None and len(request.model) > 0:
        return request.model
    if connection.model is not None and len(connection.model) > 0:
        return connection.model
    raise ModelConfigError("MISSING_MODEL", "No model specified in request or connection")


def _path_safe_model(model: str) -> bool:
    return re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._:-]*", model, flags=re.ASCII) is not None


def _build_chat_url(connection: Any, model: str) -> str:
    base = resolve_template(connection.endpoint.base_url, connection.params)
    path = resolve_template(connection.endpoint.messages_path, connection.params)
    if "{model}" in path:
        if not _path_safe_model(model):
            raise ModelConfigError(
                "INVALID_PARAM", 'Model "%s" cannot be placed in a URL path' % model
            )
        path = fill_model(path, model)
    return join_base_path(base, path)


def _append_alt_sse(url: str) -> str:
    return url + "&alt=sse" if "?" in url else url + "?alt=sse"


def _build_prepared(
    connection: Any,
    url: str,
    headers: Dict[str, str],
    body: Dict[str, Any],
    upstream_stream: bool,
    model: str,
) -> PreparedChatRequest:
    return PreparedChatRequest(
        method="POST",
        url=url,
        headers=headers,
        body=_json_dumps(body),
        body_json=body,
        upstream_stream=upstream_stream,
        api_style=connection.api_style,
        model=model,
    )


def _tool_choice_name(choice: Any) -> str:
    if isinstance(choice, ToolChoice):
        return choice.name
    if isinstance(choice, Mapping):
        name = choice.get("name")
        return name if isinstance(name, str) else ""
    return ""


# ---------------------------------------------------------------------------
# Anthropic Messages
# ---------------------------------------------------------------------------


def _anthropic_block(block: Any) -> Dict[str, Any]:
    block_type = block.type
    if block_type == "text":
        return {"type": "text", "text": block.text}
    if block_type == "image":
        if block.data is not None:
            return {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": block.media_type if block.media_type is not None else "image/png",
                    "data": block.data,
                },
            }
        if block.url is not None:
            return {"type": "image", "source": {"type": "url", "url": block.url}}
        raise ModelConfigError("INVALID_PARAM", 'Image block must include "url" or "data"')
    if block_type == "tool_use":
        return {
            "type": "tool_use",
            "id": block.id,
            "name": block.name,
            "input": dict(block.input),
        }
    if block_type == "tool_result":
        if isinstance(block.content, str):
            content: Any = block.content
        else:
            content = [{"type": "text", "text": text_block.text} for text_block in block.content]
        out: Dict[str, Any] = {
            "type": "tool_result",
            "tool_use_id": block.tool_use_id,
            "content": content,
        }
        if block.is_error is True:
            out["is_error"] = True
        return out
    if block_type == "thinking":
        return {
            "type": "thinking",
            "thinking": block.thinking,
            "signature": block.signature if block.signature is not None else "",
        }
    raise ModelConfigError("INVALID_PARAM", "Unsupported content block type: %s" % block_type)


def _anthropic_tool_choice(choice: Any) -> Dict[str, Any]:
    if isinstance(choice, str):
        if choice == "auto":
            return {"type": "auto"}
        if choice == "none":
            return {"type": "none"}
        if choice == "required":
            return {"type": "any"}
    return {"type": "tool", "name": _tool_choice_name(choice)}


def _prepare_anthropic(
    connection: Any,
    request: ChatRequest,
    model: str,
    stream: bool,
) -> PreparedChatRequest:
    messages: List[Dict[str, Any]] = []
    for message in request.messages:
        if isinstance(message.content, str):
            messages.append({"role": message.role, "content": message.content})
            continue
        blocks = [_anthropic_block(block) for block in message.content]
        if (
            message.role == "assistant"
            and connection.inject_missing_thinking_placeholder
            and not any(block.get("type") == "thinking" for block in blocks)
        ):
            blocks = [{"type": "thinking", "thinking": "", "signature": ""}] + blocks
        messages.append({"role": message.role, "content": blocks})
    body: Dict[str, Any] = {
        "model": model,
        "max_tokens": request.max_tokens if request.max_tokens is not None else 1024,
    }
    if request.system is not None and len(request.system) > 0:
        body["system"] = request.system
    body["messages"] = messages
    body["stream"] = stream
    if request.temperature is not None:
        body["temperature"] = request.temperature
    if request.top_p is not None:
        body["top_p"] = request.top_p
    if request.stop is not None:
        body["stop_sequences"] = list(request.stop)
    if request.reasoning_effort is not None:
        body["output_config"] = {"effort": request.reasoning_effort}
    if request.tools is not None and len(request.tools) > 0:
        tools: List[Dict[str, Any]] = []
        for tool in request.tools:
            item: Dict[str, Any] = {"name": tool.name}
            if tool.description is not None:
                item["description"] = tool.description
            item["input_schema"] = (
                dict(tool.input_schema)
                if tool.input_schema is not None
                else {"type": "object", "properties": {}}
            )
            tools.append(item)
        body["tools"] = tools
    if request.tool_choice is not None:
        body["tool_choice"] = _anthropic_tool_choice(request.tool_choice)
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "text/event-stream" if stream else "application/json")
    return _build_prepared(
        connection, _build_chat_url(connection, model), headers, body, stream, model
    )


def _anthropic_stop_reason(value: Any) -> str:
    if value == "end_turn":
        return "end_turn"
    if value == "tool_use":
        return "tool_use"
    if value == "max_tokens":
        return "max_tokens"
    if value == "stop_sequence":
        return "stop_sequence"
    if value == "refusal":
        return "refusal"
    if value == "pause_turn" or value is None:
        return "end_turn"
    return "other" if isinstance(value, str) else "end_turn"


def _absorb_anthropic_usage(builder: StreamBuilder, usage: Mapping[str, Any]) -> None:
    update: Dict[str, Any] = {}
    input_tokens = token_value(usage.get("input_tokens"))
    output_tokens = token_value(usage.get("output_tokens"))
    cache = token_value(usage.get("cache_read_input_tokens"))
    if input_tokens is not None:
        update["input_tokens"] = input_tokens
    if output_tokens is not None:
        update["output_tokens"] = output_tokens
    if cache is not None:
        update["cache_read_input_tokens"] = cache
    builder.set_usage(update)


def _parse_anthropic_response(
    connection: Any, root: Mapping[str, Any], fallback_model: str
) -> ChatResponse:
    if root.get("type") == "error" or is_record(root.get("error")):
        raise ModelConfigError(
            "HTTP_ERROR", _extract_error_message(root, "Anthropic upstream error")
        )
    if not isinstance(root.get("content"), list):
        raise ModelConfigError("INVALID_RESPONSE", "Anthropic response is missing content")
    builder = StreamBuilder(connection, fallback_model)
    builder.update_identity(_string_field(root, "id"), _string_field(root, "model"))
    for raw_block in root["content"]:
        if not is_record(raw_block):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Anthropic response content block must be an object"
            )
        block_type = raw_block.get("type")
        if block_type == "text":
            if isinstance(raw_block.get("text"), str):
                builder.push_text_block(raw_block["text"])
        elif block_type == "thinking":
            thinking = raw_block.get("thinking") if isinstance(raw_block.get("thinking"), str) else ""
            signature = _non_empty_string_field(raw_block, "signature")
            if len(thinking) > 0 or signature is not None:
                builder.push_thinking_block(thinking, signature)
        elif block_type == "tool_use":
            id_value = raw_block.get("id") if isinstance(raw_block.get("id"), str) else ""
            name = raw_block.get("name") if isinstance(raw_block.get("name"), str) else ""
            tool_input = raw_block.get("input") if is_record(raw_block.get("input")) else {}
            builder.push_tool_block(id_value, name, tool_input)
    builder.set_stop_reason(_anthropic_stop_reason(root.get("stop_reason")))
    if is_record(root.get("usage")):
        _absorb_anthropic_usage(builder, root["usage"])
    return builder.finish_response(root)


def _create_anthropic_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    builder = StreamBuilder(connection, model)
    block_map: Dict[Any, Dict[str, Any]] = {}
    ended = False

    def on_frame(
        event_name: Optional[str], data: str, events: List[StreamEvent]
    ) -> None:
        nonlocal ended
        if len(data) == 0:
            return
        parsed = _parse_json_text(data, "Anthropic stream")
        if not is_record(parsed):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Anthropic stream frame must be a JSON object"
            )
        frame_type = (
            parsed["type"]
            if isinstance(parsed.get("type"), str) and len(parsed["type"]) > 0
            else (event_name or "")
        )
        if frame_type == "message_start":
            message = parsed.get("message") if is_record(parsed.get("message")) else {}
            builder.update_identity(
                _string_field(message, "id"), _string_field(message, "model")
            )
            if is_record(message.get("usage")):
                _absorb_anthropic_usage(builder, message["usage"])
            builder.ensure_started(events)
        elif frame_type == "content_block_start":
            index = _number_field(parsed, "index", 0)
            block = parsed.get("content_block") if is_record(parsed.get("content_block")) else {}
            block_type = block.get("type") if isinstance(block.get("type"), str) else ""
            if block_type == "text":
                block_index = builder.add_text_block()
                block_map[index] = {"kind": "text", "block_index": block_index}
                if isinstance(block.get("text"), str) and len(block["text"]) > 0:
                    builder.ensure_started(events)
                    builder.append_text(block_index, block["text"], events)
            elif block_type == "thinking":
                block_index = builder.add_thinking_block()
                block_map[index] = {"kind": "thinking", "block_index": block_index}
                if isinstance(block.get("thinking"), str) and len(block["thinking"]) > 0:
                    builder.ensure_started(events)
                    builder.append_thinking(block_index, block["thinking"], events)
                if isinstance(block.get("signature"), str) and len(block["signature"]) > 0:
                    builder.ensure_started(events)
                    builder.set_signature(block_index, block["signature"], events)
            elif block_type == "tool_use":
                id_value = (
                    block["id"]
                    if isinstance(block.get("id"), str) and len(block["id"]) > 0
                    else "call_%d" % builder.tool_block_count
                )
                name = block.get("name") if isinstance(block.get("name"), str) else ""
                builder.ensure_started(events)
                block_index = builder.start_tool(id_value, name, events)
                block_map[index] = {"kind": "tool", "block_index": block_index}
        elif frame_type == "content_block_delta":
            index = _number_field(parsed, "index", 0)
            delta = parsed.get("delta") if is_record(parsed.get("delta")) else {}
            delta_type = delta.get("type") if isinstance(delta.get("type"), str) else ""
            entry = block_map.get(index)
            if delta_type == "text_delta":
                text = delta.get("text") if isinstance(delta.get("text"), str) else ""
                if len(text) > 0:
                    target = entry if entry is not None and entry["kind"] == "text" else None
                    if target is None:
                        block_index = builder.add_text_block()
                        target = {"kind": "text", "block_index": block_index}
                        block_map[index] = target
                    builder.ensure_started(events)
                    builder.append_text(target["block_index"], text, events)
            elif delta_type == "thinking_delta":
                thinking = (
                    delta.get("thinking") if isinstance(delta.get("thinking"), str) else ""
                )
                if len(thinking) > 0:
                    target = (
                        entry if entry is not None and entry["kind"] == "thinking" else None
                    )
                    if target is None:
                        block_index = builder.add_thinking_block()
                        target = {"kind": "thinking", "block_index": block_index}
                        block_map[index] = target
                    builder.ensure_started(events)
                    builder.append_thinking(target["block_index"], thinking, events)
            elif delta_type == "signature_delta":
                signature = (
                    delta.get("signature") if isinstance(delta.get("signature"), str) else ""
                )
                if len(signature) > 0:
                    target = (
                        entry if entry is not None and entry["kind"] == "thinking" else None
                    )
                    if target is None:
                        block_index = builder.add_thinking_block()
                        target = {"kind": "thinking", "block_index": block_index}
                        block_map[index] = target
                    builder.ensure_started(events)
                    builder.set_signature(target["block_index"], signature, events)
            elif delta_type == "input_json_delta":
                partial = (
                    delta.get("partial_json")
                    if isinstance(delta.get("partial_json"), str)
                    else ""
                )
                if len(partial) > 0 and entry is not None and entry["kind"] == "tool":
                    builder.append_tool_args(entry["block_index"], partial, events)
        elif frame_type == "message_delta":
            delta = parsed.get("delta") if is_record(parsed.get("delta")) else {}
            if "stop_reason" in delta and delta.get("stop_reason") is not None:
                builder.set_stop_reason(_anthropic_stop_reason(delta["stop_reason"]))
            if is_record(parsed.get("usage")):
                _absorb_anthropic_usage(builder, parsed["usage"])
        elif frame_type == "message_stop":
            builder.finish_events(events)
            ended = True
        elif frame_type == "error":
            raise ModelConfigError(
                "HTTP_ERROR", _extract_error_message(parsed, "Anthropic stream error")
            )

    def on_finish(events: List[StreamEvent]) -> None:
        nonlocal ended
        if not ended:
            builder.finish_events(events)
            ended = True

    return make_sse_decoder(on_frame, on_finish)


# ---------------------------------------------------------------------------
# OpenAI Responses
# ---------------------------------------------------------------------------


def _responses_tool_choice(choice: Any) -> Any:
    if isinstance(choice, str):
        return choice
    return {"type": "function", "name": _tool_choice_name(choice)}


def _responses_input(request: ChatRequest, expose_reasoning: bool) -> List[Any]:
    items: List[Any] = []
    for message in request.messages:
        if isinstance(message.content, str):
            items.append(
                {
                    "type": "message",
                    "role": message.role,
                    "content": [
                        {
                            "type": "output_text" if message.role == "assistant" else "input_text",
                            "text": message.content,
                        }
                    ],
                }
            )
            continue
        parts: List[Any] = []

        def flush() -> None:
            nonlocal parts
            if len(parts) > 0:
                items.append({"type": "message", "role": message.role, "content": parts})
                parts = []

        for block in message.content:
            if block.type == "text":
                parts.append(
                    {
                        "type": "output_text" if message.role == "assistant" else "input_text",
                        "text": block.text,
                    }
                )
            elif block.type == "image":
                if message.role == "assistant":
                    continue
                parts.append({"type": "input_image", "image_url": image_to_url(block)})
            elif block.type == "tool_use":
                flush()
                items.append(
                    {
                        "type": "function_call",
                        "call_id": block.id,
                        "name": block.name,
                        "arguments": _json_dumps(block.input),
                    }
                )
            elif block.type == "tool_result":
                flush()
                output = tool_result_text(block.content)
                if block.is_error is True:
                    output = "Error: " + output
                items.append(
                    {
                        "type": "function_call_output",
                        "call_id": block.tool_use_id,
                        "output": output,
                    }
                )
            elif block.type == "thinking":
                if (
                    expose_reasoning
                    and block.signature is not None
                    and len(block.signature) > 0
                ):
                    flush()
                    items.append(
                        {
                            "type": "reasoning",
                            "encrypted_content": block.signature,
                            "summary": (
                                [{"type": "summary_text", "text": block.thinking}]
                                if len(block.thinking) > 0
                                else []
                            ),
                        }
                    )
        flush()
    return items


def _prepare_responses(
    connection: Any,
    request: ChatRequest,
    model: str,
    stream: bool,
) -> PreparedChatRequest:
    is_codex = connection.auth_type == "chatgpt_oauth"
    upstream_stream = is_codex or stream
    effort = (
        request.reasoning_effort
        if request.reasoning_effort is not None
        else connection.default_reasoning_effort
    )
    instructions: Optional[str] = None
    if is_codex:
        instructions = request.system if request.system is not None else ""
    elif request.system is not None and len(request.system) > 0:
        instructions = request.system

    body: Dict[str, Any] = {
        "model": model,
        "stream": True if is_codex else stream,
        "store": False,
    }
    if connection.expose_reasoning:
        body["include"] = ["reasoning.encrypted_content"]
    if instructions is not None:
        body["instructions"] = instructions
    body["input"] = _responses_input(request, connection.expose_reasoning)
    if request.tools is not None and len(request.tools) > 0:
        tools: List[Dict[str, Any]] = []
        for tool in request.tools:
            item: Dict[str, Any] = {"type": "function", "name": tool.name}
            if tool.description is not None:
                item["description"] = tool.description
            item["parameters"] = (
                dict(tool.input_schema) if tool.input_schema is not None else {}
            )
            tools.append(item)
        body["tools"] = tools
    if request.tool_choice is not None:
        body["tool_choice"] = _responses_tool_choice(request.tool_choice)
    if not is_codex and request.temperature is not None:
        body["temperature"] = request.temperature
    if request.top_p is not None:
        body["top_p"] = request.top_p
    if not is_codex and request.max_tokens is not None:
        body["max_output_tokens"] = request.max_tokens
    if effort is not None:
        body["reasoning"] = {"effort": effort}
    headers = _copy_headers(connection)
    _set_header(
        headers, "accept", "text/event-stream" if upstream_stream else "application/json"
    )
    return _build_prepared(
        connection, _build_chat_url(connection, model), headers, body, upstream_stream, model
    )


def _map_responses_status(status: Any, incomplete: Any) -> str:
    if status == "completed":
        return "end_turn"
    if status in ("incomplete", "truncated"):
        reason = incomplete.get("reason") if is_record(incomplete) else None
        if reason == "content_filter":
            return "content_filter"
        if reason == "refusal":
            return "refusal"
        if reason is None or reason in (
            "max_output_tokens",
            "max_tokens",
            "none",
        ):
            return "max_tokens"
        return "end_turn"
    if status in ("cancelled", "canceled"):
        return "end_turn"
    if status == "failed":
        return "other"
    return "end_turn"


def _absorb_responses_usage(builder: StreamBuilder, usage: Mapping[str, Any]) -> None:
    input_tokens = token_value(usage.get("input_tokens"))
    output_tokens = token_value(usage.get("output_tokens"))
    total = token_value(usage.get("total_tokens"))
    input_details = (
        usage.get("input_tokens_details")
        if is_record(usage.get("input_tokens_details"))
        else None
    )
    prompt_details = (
        usage.get("prompt_tokens_details")
        if is_record(usage.get("prompt_tokens_details"))
        else None
    )
    output_details = (
        usage.get("output_tokens_details")
        if is_record(usage.get("output_tokens_details"))
        else None
    )
    cache = token_value(usage.get("cache_read_input_tokens"))
    if cache is None and input_details is not None:
        cache = token_value(input_details.get("cached_tokens"))
    if cache is None and prompt_details is not None:
        cache = token_value(prompt_details.get("cached_tokens"))
    reasoning = (
        token_value(output_details.get("reasoning_tokens"))
        if output_details is not None
        else None
    )
    update: Dict[str, Any] = {}
    if input_tokens is not None:
        update["input_tokens"] = input_tokens
    if output_tokens is not None:
        update["output_tokens"] = output_tokens
    if total is not None:
        update["total_tokens"] = total
    if cache is not None:
        update["cache_read_input_tokens"] = cache
    if reasoning is not None:
        update["reasoning_tokens"] = reasoning
    builder.set_usage(update)


def _responses_reasoning_text(item: Mapping[str, Any]) -> str:
    summary_parts: List[str] = []
    summary = item.get("summary")
    if isinstance(summary, list):
        for entry in summary:
            if (
                is_record(entry)
                and isinstance(entry.get("text"), str)
                and len(entry["text"]) > 0
            ):
                summary_parts.append(entry["text"])
    summary_text = "\n".join(summary_parts)
    if len(summary_text) > 0:
        return summary_text
    content_parts: List[str] = []
    content = item.get("content")
    if isinstance(content, list):
        for entry in content:
            if (
                is_record(entry)
                and entry.get("type") == "reasoning_text"
                and isinstance(entry.get("text"), str)
                and len(entry["text"]) > 0
            ):
                content_parts.append(entry["text"])
    return "\n".join(content_parts)


def _add_responses_item(
    builder: StreamBuilder, item: Mapping[str, Any], expose_reasoning: bool
) -> None:
    item_type = item.get("type")
    if item_type == "message":
        if not isinstance(item.get("content"), list):
            return
        text_parts: List[str] = []
        for part in item["content"]:
            if (
                is_record(part)
                and part.get("type") == "output_text"
                and isinstance(part.get("text"), str)
            ):
                text_parts.append(part["text"])
        text = "".join(text_parts)
        if len(text) > 0:
            builder.push_text_block(text)
    elif item_type == "function_call":
        call_id = (
            _non_empty_string_field(item, "call_id")
            or _non_empty_string_field(item, "id")
            or "call_unknown"
        )
        name = item.get("name") if isinstance(item.get("name"), str) else ""
        raw_args = ""
        if isinstance(item.get("arguments"), str):
            raw_args = item["arguments"]
        elif "arguments" in item and item.get("arguments") is not None:
            raw_args = _json_dumps(item["arguments"])
        tool_input = parse_tool_args(raw_args, "Responses function_call")
        builder.push_tool_block(call_id, name, tool_input)
    elif item_type == "reasoning":
        if not expose_reasoning:
            return
        thinking = _responses_reasoning_text(item)
        signature = _non_empty_string_field(item, "encrypted_content")
        if len(thinking) > 0 or signature is not None:
            builder.push_thinking_block(thinking, signature)


def _parse_responses_response(
    connection: Any, root: Mapping[str, Any], fallback_model: str
) -> ChatResponse:
    if root.get("status") == "failed" or (
        is_record(root.get("error")) and not isinstance(root.get("output"), list)
    ):
        raise ModelConfigError(
            "HTTP_ERROR", _extract_error_message(root, "Responses upstream error")
        )
    if not isinstance(root.get("output"), list):
        raise ModelConfigError("INVALID_RESPONSE", "Responses response is missing output")
    builder = StreamBuilder(connection, fallback_model)
    builder.update_identity(_string_field(root, "id"), _string_field(root, "model"))
    for item in root["output"]:
        if is_record(item):
            _add_responses_item(builder, item, connection.expose_reasoning)
    builder.set_stop_reason(
        _map_responses_status(root.get("status"), root.get("incomplete_details"))
    )
    if is_record(root.get("usage")):
        _absorb_responses_usage(builder, root["usage"])
    return builder.finish_response(root)


def _create_responses_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    builder = StreamBuilder(connection, model)
    expose = connection.expose_reasoning
    entries: Dict[Any, Dict[str, Any]] = {}
    ended = False

    def get_text_entry(index: Any, events: List[StreamEvent]) -> Dict[str, Any]:
        existing = entries.get(index)
        if existing is not None and existing["kind"] == "text":
            return existing
        builder.ensure_started(events)
        entry = {"kind": "text", "block_index": builder.add_text_block(), "delta_seen": False}
        entries[index] = entry
        return entry

    def get_thinking_entry(index: Any, events: List[StreamEvent]) -> Dict[str, Any]:
        existing = entries.get(index)
        if existing is not None and existing["kind"] == "thinking":
            return existing
        builder.ensure_started(events)
        entry = {
            "kind": "thinking",
            "block_index": builder.add_thinking_block(),
            "delta_seen": False,
        }
        entries[index] = entry
        return entry

    def get_tool_entry(
        index: Any, call_id: str, name: str, events: List[StreamEvent]
    ) -> Dict[str, Any]:
        existing = entries.get(index)
        if existing is not None and existing["kind"] == "tool":
            return existing
        builder.ensure_started(events)
        block_index = builder.start_tool(call_id, name, events)
        entry = {"kind": "tool", "block_index": block_index, "delta_seen": False}
        entries[index] = entry
        return entry

    def on_frame(
        event_name: Optional[str], data: str, events: List[StreamEvent]
    ) -> None:
        nonlocal ended
        if len(data) == 0:
            return
        if data.strip() == "[DONE]":
            return
        parsed = _parse_json_text(data, "Responses stream")
        if not is_record(parsed):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Responses stream frame must be a JSON object"
            )
        event_type = (
            event_name
            if event_name is not None and len(event_name) > 0
            else (parsed.get("type") if isinstance(parsed.get("type"), str) else "")
        )
        if event_type == "response.created":
            response = parsed["response"] if is_record(parsed.get("response")) else parsed
            builder.update_identity(
                _string_field(response, "id"), _string_field(response, "model")
            )
            builder.ensure_started(events)
        elif event_type == "response.in_progress":
            response = parsed["response"] if is_record(parsed.get("response")) else parsed
            builder.update_identity(
                _string_field(response, "id"), _string_field(response, "model")
            )
        elif event_type == "response.output_item.added":
            index = _number_field(parsed, "output_index", 0)
            item = parsed.get("item") if is_record(parsed.get("item")) else {}
            item_type = item.get("type")
            if item_type == "message":
                builder.ensure_started(events)
                entries[index] = {
                    "kind": "text",
                    "block_index": builder.add_text_block(),
                    "delta_seen": False,
                }
            elif item_type == "function_call":
                call_id = (
                    _non_empty_string_field(item, "call_id")
                    or _non_empty_string_field(item, "id")
                    or "call_unknown"
                )
                name = item.get("name") if isinstance(item.get("name"), str) else ""
                entry = get_tool_entry(index, call_id, name, events)
                if isinstance(item.get("arguments"), str) and len(item["arguments"]) > 0:
                    builder.append_tool_args(entry["block_index"], item["arguments"], events)
                    entry["delta_seen"] = True
            elif item_type == "reasoning":
                if expose:
                    builder.ensure_started(events)
                    entries[index] = {
                        "kind": "thinking",
                        "block_index": builder.add_thinking_block(),
                        "delta_seen": False,
                    }
        elif event_type in ("response.output_text.delta", "response.refusal.delta"):
            index = _number_field(parsed, "output_index", 0)
            delta = parsed.get("delta") if isinstance(parsed.get("delta"), str) else ""
            if len(delta) > 0:
                existing = entries.get(index)
                if not (existing is not None and existing["kind"] != "text"):
                    entry = existing if existing is not None else get_text_entry(index, events)
                    builder.ensure_started(events)
                    builder.append_text(entry["block_index"], delta, events)
                    entry["delta_seen"] = True
        elif event_type == "response.function_call_arguments.delta":
            index = _number_field(parsed, "output_index", 0)
            delta = parsed.get("delta") if isinstance(parsed.get("delta"), str) else ""
            if len(delta) > 0:
                entry = entries.get(index)
                if entry is not None and entry["kind"] == "tool":
                    builder.ensure_started(events)
                    builder.append_tool_args(entry["block_index"], delta, events)
                    entry["delta_seen"] = True
        elif event_type == "response.function_call_arguments.done":
            index = _number_field(parsed, "output_index", 0)
            args = parsed.get("arguments") if isinstance(parsed.get("arguments"), str) else ""
            entry = entries.get(index)
            if (
                entry is not None
                and entry["kind"] == "tool"
                and not entry["delta_seen"]
                and len(args) > 0
            ):
                builder.ensure_started(events)
                builder.append_tool_args(entry["block_index"], args, events)
                entry["delta_seen"] = True
        elif event_type in (
            "response.reasoning_summary_text.delta",
            "response.reasoning_text.delta",
        ):
            if expose:
                index = _number_field(parsed, "output_index", 0)
                delta = parsed.get("delta") if isinstance(parsed.get("delta"), str) else ""
                if len(delta) > 0:
                    existing = entries.get(index)
                    if not (existing is not None and existing["kind"] != "thinking"):
                        entry = (
                            existing
                            if existing is not None
                            else get_thinking_entry(index, events)
                        )
                        builder.ensure_started(events)
                        builder.append_thinking(entry["block_index"], delta, events)
                        entry["delta_seen"] = True
        elif event_type == "response.output_item.done":
            index = _number_field(parsed, "output_index", 0)
            item = parsed.get("item") if is_record(parsed.get("item")) else {}
            item_type = item.get("type")
            if item_type == "message":
                existing = entries.get(index)
                entry = (
                    existing
                    if existing is not None and existing["kind"] == "text"
                    else get_text_entry(index, events)
                )
                if not entry["delta_seen"]:
                    text_parts: List[str] = []
                    if isinstance(item.get("content"), list):
                        for part in item["content"]:
                            if (
                                is_record(part)
                                and part.get("type") == "output_text"
                                and isinstance(part.get("text"), str)
                            ):
                                text_parts.append(part["text"])
                    text = "".join(text_parts)
                    if len(text) > 0:
                        builder.ensure_started(events)
                        builder.append_text(entry["block_index"], text, events)
                    entry["delta_seen"] = True
            elif item_type == "function_call":
                call_id = (
                    _non_empty_string_field(item, "call_id")
                    or _non_empty_string_field(item, "id")
                    or "call_unknown"
                )
                name = item.get("name") if isinstance(item.get("name"), str) else ""
                existing = entries.get(index)
                entry = (
                    existing
                    if existing is not None and existing["kind"] == "tool"
                    else get_tool_entry(index, call_id, name, events)
                )
                if not entry["delta_seen"]:
                    args = (
                        item.get("arguments")
                        if isinstance(item.get("arguments"), str)
                        else ""
                    )
                    if len(args) > 0:
                        builder.ensure_started(events)
                        builder.append_tool_args(entry["block_index"], args, events)
                    entry["delta_seen"] = True
            elif item_type == "reasoning" and expose:
                existing = entries.get(index)
                entry = (
                    existing
                    if existing is not None and existing["kind"] == "thinking"
                    else get_thinking_entry(index, events)
                )
                if not entry["delta_seen"]:
                    thinking = _responses_reasoning_text(item)
                    if len(thinking) > 0:
                        builder.ensure_started(events)
                        builder.append_thinking(entry["block_index"], thinking, events)
                    entry["delta_seen"] = True
                signature = _non_empty_string_field(item, "encrypted_content")
                if signature is not None:
                    builder.ensure_started(events)
                    builder.set_signature(entry["block_index"], signature, events)
        elif event_type in ("response.completed", "response.incomplete"):
            response = parsed["response"] if is_record(parsed.get("response")) else parsed
            builder.update_identity(
                _string_field(response, "id"), _string_field(response, "model")
            )
            if is_record(response.get("usage")):
                _absorb_responses_usage(builder, response["usage"])
            if not builder.has_content() and isinstance(response.get("output"), list):
                for item in response["output"]:
                    if is_record(item):
                        _add_responses_item(builder, item, expose)
            status = (
                response["status"]
                if isinstance(response.get("status"), str)
                else ("incomplete" if event_type == "response.incomplete" else "completed")
            )
            builder.finish_events(
                events, _map_responses_status(status, response.get("incomplete_details"))
            )
            ended = True
        elif event_type in ("response.failed", "error"):
            source = parsed["response"] if is_record(parsed.get("response")) else parsed
            raise ModelConfigError(
                "HTTP_ERROR", _extract_error_message(source, "Responses upstream error")
            )

    def on_finish(events: List[StreamEvent]) -> None:
        nonlocal ended
        if not ended:
            builder.finish_events(events)
            ended = True

    return make_sse_decoder(on_frame, on_finish)


# ---------------------------------------------------------------------------
# OpenAI Chat Completions
# ---------------------------------------------------------------------------


def _is_cloudflare_host(url: str) -> bool:
    match = re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*://([^/?#]+)", url)
    if match is None:
        return False
    host = (match.group(1) or "").lower()
    if not host.startswith("["):
        host = host.split(":", 1)[0] if ":" in host else host
    return host == "api.cloudflare.com"


def _collapse_chat_parts(parts: List[Dict[str, Any]]) -> Any:
    if (
        len(parts) == 1
        and parts[0].get("type") == "text"
        and isinstance(parts[0].get("text"), str)
    ):
        return parts[0]["text"]
    return parts


def _convert_chat_messages(request: ChatRequest, url: str) -> List[Any]:
    messages: List[Any] = []
    if request.system is not None and len(request.system) > 0:
        messages.append({"role": "system", "content": request.system})
    allow_null_content = not _is_cloudflare_host(url)
    for message in request.messages:
        if isinstance(message.content, str):
            messages.append({"role": message.role, "content": message.content})
            continue
        parts: List[Dict[str, Any]] = []
        tool_calls: List[Dict[str, Any]] = []
        tool_results: List[Dict[str, Any]] = []
        for block in message.content:
            block_type = block.type
            if block_type == "text":
                parts.append({"type": "text", "text": block.text})
            elif block_type == "image":
                parts.append({"type": "image_url", "image_url": {"url": image_to_url(block)}})
            elif block_type == "tool_use":
                tool_calls.append(
                    {
                        "id": block.id,
                        "type": "function",
                        "function": {
                            "name": block.name,
                            "arguments": _json_dumps(block.input),
                        },
                    }
                )
            elif block_type == "tool_result":
                tool_results.append(
                    {
                        "role": "tool",
                        "tool_call_id": block.tool_use_id,
                        "content": tool_result_text(block.content),
                    }
                )
        if message.role == "assistant":
            msg: Dict[str, Any] = {"role": "assistant"}
            if len(parts) > 0:
                msg["content"] = _collapse_chat_parts(parts)
            elif len(tool_calls) == 0:
                msg["content"] = ""
            else:
                msg["content"] = None if allow_null_content else ""
            if len(tool_calls) > 0:
                msg["tool_calls"] = tool_calls
            messages.append(msg)
            messages.extend(tool_results)
        else:
            if len(parts) > 0:
                messages.append({"role": "user", "content": _collapse_chat_parts(parts)})
            messages.extend(tool_results)
    return messages


def _chat_tool_choice(choice: Any) -> Any:
    if isinstance(choice, str):
        return choice
    return {"type": "function", "function": {"name": _tool_choice_name(choice)}}


def _prepare_chat_completions(
    connection: Any,
    request: ChatRequest,
    model: str,
    stream: bool,
) -> PreparedChatRequest:
    url = _build_chat_url(connection, model)
    effort = (
        request.reasoning_effort
        if request.reasoning_effort is not None
        else connection.default_reasoning_effort
    )
    body: Dict[str, Any] = {
        "model": model,
        "messages": _convert_chat_messages(request, url),
    }
    if request.tools is not None and len(request.tools) > 0:
        tools: List[Dict[str, Any]] = []
        for tool in request.tools:
            function: Dict[str, Any] = {"name": tool.name}
            if tool.description is not None:
                function["description"] = tool.description
            function["parameters"] = (
                dict(tool.input_schema)
                if tool.input_schema is not None
                else {"type": "object", "properties": {}}
            )
            tools.append({"type": "function", "function": function})
        body["tools"] = tools
    if request.tool_choice is not None:
        body["tool_choice"] = _chat_tool_choice(request.tool_choice)
    if request.max_tokens is not None:
        body["max_tokens"] = request.max_tokens
    if request.temperature is not None:
        body["temperature"] = request.temperature
    if request.top_p is not None:
        body["top_p"] = request.top_p
    if request.stop is not None:
        body["stop"] = list(request.stop)
    if effort is not None:
        body["reasoning_effort"] = effort
    body["stream"] = stream
    if stream:
        body["stream_options"] = {"include_usage": True}
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "text/event-stream" if stream else "application/json")
    return _build_prepared(connection, url, headers, body, stream, model)


def _chat_stop_reason(value: Any) -> str:
    if value == "length":
        return "max_tokens"
    if value in ("tool_calls", "function_call"):
        return "tool_use"
    if value == "content_filter":
        return "refusal"
    return "end_turn"


def _chat_usage_update(usage: Mapping[str, Any]) -> Dict[str, Any]:
    update: Dict[str, Any] = {}
    input_tokens = token_value(usage.get("prompt_tokens"))
    output_tokens = token_value(usage.get("completion_tokens"))
    total = token_value(usage.get("total_tokens"))
    prompt_details = (
        usage.get("prompt_tokens_details")
        if is_record(usage.get("prompt_tokens_details"))
        else None
    )
    completion_details = (
        usage.get("completion_tokens_details")
        if is_record(usage.get("completion_tokens_details"))
        else None
    )
    cache = token_value(prompt_details.get("cached_tokens")) if prompt_details else None
    reasoning = (
        token_value(completion_details.get("reasoning_tokens"))
        if completion_details
        else None
    )
    if input_tokens is not None:
        update["input_tokens"] = input_tokens
    if output_tokens is not None:
        update["output_tokens"] = output_tokens
    if total is not None:
        update["total_tokens"] = total
    if cache is not None:
        update["cache_read_input_tokens"] = cache
    if reasoning is not None:
        update["reasoning_tokens"] = reasoning
    return update


def _absorb_chat_usage(
    builder: StreamBuilder, usage: Mapping[str, Any], skip_zero_over_nonzero: bool
) -> None:
    update = _chat_usage_update(usage)
    if skip_zero_over_nonzero:
        existing = builder.get_usage()
        all_zero = all(
            (update.get(key) or 0) == 0
            for key in (
                "input_tokens",
                "output_tokens",
                "total_tokens",
                "cache_read_input_tokens",
                "reasoning_tokens",
            )
        )
        has_existing = (
            (existing.get("input_tokens") or 0) > 0
            or (existing.get("output_tokens") or 0) > 0
            or (existing.get("total_tokens") or 0) > 0
        )
        if all_zero and has_existing:
            return
    builder.set_usage(update)


def _parse_chat_completions_response(
    connection: Any, root: Mapping[str, Any], fallback_model: str
) -> ChatResponse:
    if "error" in root and root.get("error") is not None:
        raise ModelConfigError(
            "HTTP_ERROR", _extract_error_message(root, "Chat upstream error")
        )
    if not isinstance(root.get("choices"), list) or len(root["choices"]) == 0:
        raise ModelConfigError("INVALID_RESPONSE", "Chat response is missing choices")
    choice = root["choices"][0]
    if not is_record(choice) or not is_record(choice.get("message")):
        raise ModelConfigError("INVALID_RESPONSE", "Chat response is missing message")
    message = choice["message"]
    builder = StreamBuilder(connection, fallback_model)
    builder.update_identity(_string_field(root, "id"), _string_field(root, "model"))
    if (
        connection.expose_reasoning
        and isinstance(message.get("reasoning_content"), str)
        and len(message["reasoning_content"]) > 0
    ):
        builder.push_thinking_block(message["reasoning_content"])
    if isinstance(message.get("content"), str):
        if len(message["content"]) > 0:
            builder.push_text_block(message["content"])
    elif isinstance(message.get("content"), list):
        for part in message["content"]:
            if (
                is_record(part)
                and isinstance(part.get("text"), str)
                and len(part["text"]) > 0
            ):
                builder.push_text_block(part["text"])
    if isinstance(message.get("tool_calls"), list):
        for index, tool_call in enumerate(message["tool_calls"]):
            if not is_record(tool_call):
                raise ModelConfigError(
                    "INVALID_RESPONSE", "Chat response tool_call must be an object"
                )
            id_value = (
                tool_call["id"]
                if isinstance(tool_call.get("id"), str) and len(tool_call["id"]) > 0
                else "call_%d" % index
            )
            fn = tool_call.get("function") if is_record(tool_call.get("function")) else {}
            name = fn.get("name") if isinstance(fn.get("name"), str) else ""
            if isinstance(fn.get("arguments"), str):
                raw_args = fn["arguments"]
            elif "arguments" in fn and fn.get("arguments") is not None:
                raw_args = _json_dumps(fn["arguments"])
            else:
                raw_args = ""
            tool_input = parse_tool_args(raw_args, "Chat completions tool call")
            builder.push_tool_block(id_value, name, tool_input)
    builder.set_stop_reason(_chat_stop_reason(choice.get("finish_reason")))
    if is_record(root.get("usage")):
        _absorb_chat_usage(builder, root["usage"], False)
    return builder.finish_response(root)


def _create_chat_completions_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    builder = StreamBuilder(connection, model)
    entries: Dict[str, Dict[str, Any]] = {}
    state = {"auto_seq": 0, "finish_reason": None, "stopped": False}

    def finish_now(events: List[StreamEvent]) -> None:
        if state["stopped"]:
            return
        state["stopped"] = True
        for entry in entries.values():
            if entry["block_index"] is None:
                if len(entry["pending_args"]) > 0 or len(entry["name"]) > 0:
                    id_value = (
                        entry["id"]
                        if len(entry["id"]) > 0
                        else "call_%d" % builder.tool_block_count
                    )
                    entry["id"] = id_value
                    block_index = builder.start_tool(id_value, entry["name"], events)
                    entry["block_index"] = block_index
                    if len(entry["pending_args"]) > 0:
                        builder.append_tool_args(block_index, entry["pending_args"], events)
                        entry["pending_args"] = ""
        builder.finish_events(events, _chat_stop_reason(state["finish_reason"]))

    def on_frame(
        _event_name: Optional[str], data: str, events: List[StreamEvent]
    ) -> None:
        if len(data) == 0:
            return
        if data.strip() == "[DONE]":
            finish_now(events)
            return
        parsed = _parse_json_text(data, "Chat stream")
        if not is_record(parsed):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Chat stream frame must be a JSON object"
            )
        choices = parsed["choices"] if isinstance(parsed.get("choices"), list) else []
        if "error" in parsed and parsed.get("error") is not None and len(choices) == 0:
            raise ModelConfigError(
                "HTTP_ERROR", _extract_error_message(parsed, "Chat upstream error")
            )
        builder.update_identity(_string_field(parsed, "id"), _string_field(parsed, "model"))
        if is_record(parsed.get("usage")):
            _absorb_chat_usage(builder, parsed["usage"], True)
        if len(choices) == 0:
            return
        choice = choices[0]
        if not is_record(choice):
            return
        if isinstance(choice.get("finish_reason"), str) and len(choice["finish_reason"]) > 0:
            state["finish_reason"] = choice["finish_reason"]
        delta = choice.get("delta") if is_record(choice.get("delta")) else None
        if delta is None:
            return
        builder.ensure_started(events)
        if (
            connection.expose_reasoning
            and isinstance(delta.get("reasoning_content"), str)
            and len(delta["reasoning_content"]) > 0
        ):
            builder.append_thinking_tail(delta["reasoning_content"], events)
        if isinstance(delta.get("content"), str) and len(delta["content"]) > 0:
            builder.append_text_tail(delta["content"], events)
        elif isinstance(delta.get("content"), list):
            for part in delta["content"]:
                if (
                    is_record(part)
                    and isinstance(part.get("text"), str)
                    and len(part["text"]) > 0
                ):
                    builder.append_text_tail(part["text"], events)
        if isinstance(delta.get("tool_calls"), list):
            for raw_tool_call in delta["tool_calls"]:
                if not is_record(raw_tool_call):
                    continue
                index_value = (
                    raw_tool_call.get("index")
                    if not isinstance(raw_tool_call.get("index"), bool)
                    and isinstance(raw_tool_call.get("index"), (int, float))
                    and math.isfinite(raw_tool_call.get("index"))
                    else None
                )
                if isinstance(index_value, float) and index_value.is_integer():
                    index_value = int(index_value)
                id_fragment = (
                    raw_tool_call.get("id")
                    if isinstance(raw_tool_call.get("id"), str)
                    else ""
                )
                fn = (
                    raw_tool_call.get("function")
                    if is_record(raw_tool_call.get("function"))
                    else {}
                )
                name_fragment = fn.get("name") if isinstance(fn.get("name"), str) else ""
                if isinstance(fn.get("arguments"), str):
                    args_fragment = fn["arguments"]
                elif "arguments" in fn and fn.get("arguments") is not None:
                    args_fragment = _json_dumps(fn["arguments"])
                else:
                    args_fragment = ""
                key: Optional[str] = None
                if index_value is not None:
                    key = "i:%s" % index_value
                elif len(id_fragment) > 0:
                    for existing_key, existing_entry in entries.items():
                        if existing_entry["id"] == id_fragment:
                            key = existing_key
                            break
                    if key is None:
                        key = "id:" + id_fragment
                elif len(entries) > 0:
                    key = list(entries.keys())[-1]
                else:
                    key = "auto:%d" % state["auto_seq"]
                    state["auto_seq"] += 1
                entry = entries.get(key)
                if entry is None:
                    entry = {"id": "", "name": "", "block_index": None, "pending_args": ""}
                    entries[key] = entry
                if len(id_fragment) > 0:
                    entry["id"] = id_fragment
                if len(name_fragment) > 0:
                    entry["name"] = name_fragment
                if entry["block_index"] is None:
                    if len(args_fragment) > 0:
                        entry["pending_args"] += args_fragment
                    if len(entry["id"]) > 0:
                        block_index = builder.start_tool(
                            entry["id"], entry["name"], events
                        )
                        entry["block_index"] = block_index
                        if len(entry["pending_args"]) > 0:
                            builder.append_tool_args(
                                block_index, entry["pending_args"], events
                            )
                            entry["pending_args"] = ""
                elif len(args_fragment) > 0:
                    builder.append_tool_args(
                        entry["block_index"], args_fragment, events
                    )

    def on_finish(events: List[StreamEvent]) -> None:
        finish_now(events)

    return make_sse_decoder(on_frame, on_finish)


# ---------------------------------------------------------------------------
# Gemini generateContent
# ---------------------------------------------------------------------------

_GEMINI_DROPPED_SCHEMA_KEYS = {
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
}


def _is_finite_number(value: Any) -> bool:
    return (
        not isinstance(value, bool)
        and isinstance(value, (int, float))
        and math.isfinite(value)
    )


def _is_integer_number(value: Any) -> bool:
    if isinstance(value, bool):
        return False
    if isinstance(value, int):
        return True
    return isinstance(value, float) and math.isfinite(value) and value.is_integer()


def _sanitize_gemini_schema(schema: Any) -> Any:
    if not is_record(schema):
        return schema
    out: Dict[str, Any] = {}
    has_minimum = "minimum" in schema
    has_maximum = "maximum" in schema
    for key, value in schema.items():
        if key in _GEMINI_DROPPED_SCHEMA_KEYS:
            continue
        if key == "exclusiveMinimum":
            if _is_finite_number(value) and not has_minimum:
                out["minimum"] = int(value) + 1 if _is_integer_number(value) else value
            continue
        if key == "exclusiveMaximum":
            if _is_finite_number(value) and not has_maximum:
                out["maximum"] = int(value) - 1 if _is_integer_number(value) else value
            continue
        if key == "const":
            out["enum"] = [value]
            continue
        if key == "oneOf":
            if isinstance(value, list):
                out["anyOf"] = [_sanitize_gemini_schema(item) for item in value]
            continue
        if key == "properties" and is_record(value):
            properties: Dict[str, Any] = {}
            for property_name, property_schema in value.items():
                properties[property_name] = _sanitize_gemini_schema(property_schema)
            out["properties"] = properties
            continue
        if key == "items":
            out["items"] = (
                [_sanitize_gemini_schema(item) for item in value]
                if isinstance(value, list)
                else _sanitize_gemini_schema(value)
            )
            continue
        if key == "anyOf" and isinstance(value, list):
            out["anyOf"] = [_sanitize_gemini_schema(item) for item in value]
            continue
        out[key] = value
    return out


def _convert_gemini_contents(request: ChatRequest, connection: Any) -> List[Any]:
    contents: List[Any] = []
    tool_names: Dict[str, str] = {}
    for message in request.messages:
        role = "model" if message.role == "assistant" else "user"
        if isinstance(message.content, str):
            if len(message.content) > 0:
                contents.append({"role": role, "parts": [{"text": message.content}]})
            continue
        parts: List[Dict[str, Any]] = []
        for block in message.content:
            block_type = block.type
            if block_type == "text":
                if len(block.text) > 0:
                    parts.append({"text": block.text})
            elif block_type == "image":
                if block.data is not None:
                    parts.append(
                        {
                            "inlineData": {
                                "mimeType": (
                                    block.media_type
                                    if block.media_type is not None
                                    else "image/png"
                                ),
                                "data": block.data,
                            }
                        }
                    )
            elif block_type == "tool_use":
                parts.append(
                    {"functionCall": {"name": block.name, "args": dict(block.input)}}
                )
                tool_names[block.id] = block.name
            elif block_type == "tool_result":
                name = tool_names.get(block.tool_use_id, block.tool_use_id)
                parts.append(
                    {
                        "functionResponse": {
                            "name": name,
                            "response": {"result": tool_result_text(block.content)},
                        }
                    }
                )
            elif block_type == "thinking":
                if (
                    connection.expose_reasoning
                    and block.signature is not None
                    and len(block.signature) > 0
                ):
                    parts.append({"thoughtSignature": block.signature})
        if len(parts) > 0:
            contents.append({"role": role, "parts": parts})
    return contents


def _gemini_function_calling_config(choice: Any) -> Dict[str, Any]:
    if isinstance(choice, str):
        if choice == "auto":
            return {"mode": "AUTO"}
        if choice == "none":
            return {"mode": "NONE"}
        if choice == "required":
            return {"mode": "ANY"}
    return {"mode": "ANY", "allowedFunctionNames": [_tool_choice_name(choice)]}


def _prepare_gemini(
    connection: Any,
    request: ChatRequest,
    model: str,
    _stream: bool,
) -> PreparedChatRequest:
    contents = _convert_gemini_contents(request, connection)
    generation_config: Dict[str, Any] = {}
    if request.temperature is not None:
        generation_config["temperature"] = request.temperature
    if request.top_p is not None:
        generation_config["topP"] = request.top_p
    if request.max_tokens is not None:
        generation_config["maxOutputTokens"] = request.max_tokens
    if request.stop is not None:
        generation_config["stopSequences"] = list(request.stop)
    effort = (
        request.reasoning_effort
        if request.reasoning_effort is not None
        else connection.default_reasoning_effort
    )
    thinking_config: Dict[str, Any] = {}
    if effort is not None:
        thinking_config["thinkingBudget"] = effort_to_budget(effort)
    if connection.expose_reasoning:
        thinking_config["includeThoughts"] = True
    if len(thinking_config) > 0:
        generation_config["thinkingConfig"] = thinking_config

    body: Dict[str, Any] = {}
    if request.system is not None and len(request.system) > 0:
        body["systemInstruction"] = {"parts": [{"text": request.system}]}
    body["contents"] = contents
    if len(generation_config) > 0:
        body["generationConfig"] = generation_config
    if request.tools is not None and len(request.tools) > 0:
        body["tools"] = [
            {
                "functionDeclarations": [
                    {
                        "name": tool.name,
                        "description": (
                            tool.description if tool.description is not None else ""
                        ),
                        "parameters": _sanitize_gemini_schema(
                            dict(tool.input_schema)
                            if tool.input_schema is not None
                            else {"type": "object"}
                        ),
                    }
                    for tool in request.tools
                ]
            }
        ]
    if request.tool_choice is not None:
        body["toolConfig"] = {
            "functionCallingConfig": _gemini_function_calling_config(request.tool_choice)
        }
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "text/event-stream")
    url = _append_alt_sse(_build_chat_url(connection, model))
    return _build_prepared(connection, url, headers, body, True, model)


def _gemini_stop_reason(finish_reason: Any, block_reason: Any) -> str:
    if block_reason is not None and isinstance(block_reason, str) and len(block_reason) > 0:
        return "content_filter"
    if finish_reason is None or finish_reason == "" or finish_reason == "FINISH_REASON_UNSPECIFIED":
        return "end_turn"
    if finish_reason == "STOP":
        return "end_turn"
    if finish_reason == "MAX_TOKENS":
        return "max_tokens"
    if finish_reason in (
        "SAFETY",
        "RECITATION",
        "BLOCKLIST",
        "PROHIBITED_CONTENT",
        "SPII",
    ):
        return "content_filter"
    return "end_turn"


def _absorb_gemini_usage(builder: StreamBuilder, usage: Mapping[str, Any]) -> None:
    update: Dict[str, Any] = {}
    input_tokens = token_value(usage.get("promptTokenCount"))
    output_tokens = token_value(usage.get("candidatesTokenCount"))
    total = token_value(usage.get("totalTokenCount"))
    cache = token_value(usage.get("cachedContentTokenCount"))
    reasoning = token_value(usage.get("thoughtsTokenCount"))
    if input_tokens is not None:
        update["input_tokens"] = input_tokens
    if output_tokens is not None:
        update["output_tokens"] = output_tokens
    if total is not None:
        update["total_tokens"] = total
    if cache is not None:
        update["cache_read_input_tokens"] = cache
    if reasoning is not None:
        update["reasoning_tokens"] = reasoning
    builder.set_usage(update)


def _process_gemini_parts(
    builder: StreamBuilder,
    parts: List[Any],
    expose: bool,
    events: Optional[List[StreamEvent]],
) -> None:
    for raw_part in parts:
        if not is_record(raw_part):
            continue
        is_thought = raw_part.get("thought") is True
        text = raw_part.get("text") if isinstance(raw_part.get("text"), str) else ""
        if is_thought and len(text) > 0:
            if expose:
                if events is not None:
                    builder.ensure_started(events)
                    builder.append_thinking_tail(text, events)
                else:
                    builder.push_thinking_block(text)
        signature = _non_empty_string_field(raw_part, "thoughtSignature")
        if signature is not None and expose:
            if events is not None:
                builder.ensure_started(events)
                builder.set_signature_tail(signature, events)
            else:
                builder.apply_signature_tail(signature)
        if not is_thought and len(text) > 0:
            if events is not None:
                builder.ensure_started(events)
                builder.append_text_tail(text, events)
            else:
                builder.push_text_block(text)
        fc = raw_part.get("functionCall")
        if is_record(fc):
            name = fc.get("name") if isinstance(fc.get("name"), str) else ""
            args = dict(fc["args"]) if is_record(fc.get("args")) else {}
            ordinal = builder.tool_block_count
            id_value = (
                fc["id"]
                if isinstance(fc.get("id"), str) and len(fc["id"]) > 0
                else "call_%d" % ordinal
            )
            if events is not None:
                builder.ensure_started(events)
                block_index = builder.start_tool(id_value, name, events)
                if len(args) > 0:
                    builder.append_tool_args(block_index, _json_dumps(args), events)
            else:
                builder.push_tool_block(id_value, name, args)


def _parse_gemini_response(
    connection: Any, root: Mapping[str, Any], fallback_model: str
) -> ChatResponse:
    if "error" in root and root.get("error") is not None:
        raise ModelConfigError(
            "HTTP_ERROR", _extract_error_message(root, "Gemini upstream error")
        )
    if "candidates" in root and not isinstance(root.get("candidates"), list):
        raise ModelConfigError(
            "INVALID_RESPONSE", "Gemini response candidates must be an array"
        )
    builder = StreamBuilder(connection, fallback_model)
    builder.update_identity(
        _string_field(root, "responseId"), _string_field(root, "modelVersion")
    )
    finish_reason: Optional[str] = None
    if isinstance(root.get("candidates"), list) and len(root["candidates"]) > 0:
        candidate = root["candidates"][0]
        if is_record(candidate):
            if is_record(candidate.get("content")) and isinstance(
                candidate["content"].get("parts"), list
            ):
                _process_gemini_parts(
                    builder,
                    candidate["content"]["parts"],
                    connection.expose_reasoning,
                    None,
                )
            if (
                isinstance(candidate.get("finishReason"), str)
                and len(candidate["finishReason"]) > 0
            ):
                finish_reason = candidate["finishReason"]
    block_reason: Optional[str] = None
    if is_record(root.get("promptFeedback")):
        block_reason = _non_empty_string_field(root["promptFeedback"], "blockReason")
    if is_record(root.get("usageMetadata")):
        _absorb_gemini_usage(builder, root["usageMetadata"])
    builder.set_stop_reason(_gemini_stop_reason(finish_reason, block_reason))
    return builder.finish_response(root)


def _create_gemini_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    builder = StreamBuilder(connection, model)
    state: Dict[str, Any] = {
        "finish_reason": None,
        "block_reason": None,
        "ended": False,
    }

    def on_frame(
        _event_name: Optional[str], data: str, events: List[StreamEvent]
    ) -> None:
        if len(data) == 0 or data.strip() == "[DONE]":
            return
        parsed = _parse_json_text(data, "Gemini stream")
        if not is_record(parsed):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Gemini stream frame must be a JSON object"
            )
        if "error" in parsed and parsed.get("error") is not None:
            raise ModelConfigError(
                "HTTP_ERROR", _extract_error_message(parsed, "Gemini upstream error")
            )
        builder.update_identity(
            _string_field(parsed, "responseId"), _string_field(parsed, "modelVersion")
        )
        builder.ensure_started(events)
        if isinstance(parsed.get("candidates"), list) and len(parsed["candidates"]) > 0:
            candidate = parsed["candidates"][0]
            if is_record(candidate):
                if is_record(candidate.get("content")) and isinstance(
                    candidate["content"].get("parts"), list
                ):
                    _process_gemini_parts(
                        builder,
                        candidate["content"]["parts"],
                        connection.expose_reasoning,
                        events,
                    )
                if (
                    isinstance(candidate.get("finishReason"), str)
                    and len(candidate["finishReason"]) > 0
                    and candidate["finishReason"] != "FINISH_REASON_UNSPECIFIED"
                ):
                    state["finish_reason"] = candidate["finishReason"]
        if is_record(parsed.get("promptFeedback")):
            reason = _non_empty_string_field(parsed["promptFeedback"], "blockReason")
            if reason is not None:
                state["block_reason"] = reason
        if is_record(parsed.get("usageMetadata")):
            _absorb_gemini_usage(builder, parsed["usageMetadata"])

    def on_finish(events: List[StreamEvent]) -> None:
        if not state["ended"]:
            builder.finish_events(
                events,
                _gemini_stop_reason(state["finish_reason"], state["block_reason"]),
            )
            state["ended"] = True

    return make_sse_decoder(on_frame, on_finish)


# ---------------------------------------------------------------------------
# Gemini Interactions
# ---------------------------------------------------------------------------


def _interactions_thinking_level(effort: str) -> str:
    if effort in ("minimal", "low"):
        return "low"
    if effort == "medium":
        return "medium"
    return "high"


def _convert_interactions_input(request: ChatRequest) -> List[Any]:
    steps: List[Any] = []
    tool_names: Dict[str, str] = {}
    for message in request.messages:
        if isinstance(message.content, str):
            if len(message.content) > 0:
                steps.append(
                    {
                        "type": (
                            "model_output"
                            if message.role == "assistant"
                            else "user_input"
                        ),
                        "content": [{"type": "text", "text": message.content}],
                    }
                )
            continue
        if message.role == "assistant":
            parts: List[Dict[str, str]] = []

            def flush_assistant() -> None:
                nonlocal parts
                if len(parts) > 0:
                    steps.append({"type": "model_output", "content": parts})
                    parts = []

            for block in message.content:
                block_type = block.type
                if block_type == "text":
                    if len(block.text) > 0:
                        parts.append({"type": "text", "text": block.text})
                elif block_type == "thinking":
                    if block.signature is not None and len(block.signature) > 0:
                        flush_assistant()
                        steps.append({"type": "thought", "signature": block.signature})
                elif block_type == "tool_use":
                    flush_assistant()
                    step: Dict[str, Any] = {
                        "type": "function_call",
                        "name": block.name,
                        "arguments": dict(block.input),
                    }
                    if len(block.id) > 0:
                        step["id"] = block.id
                    steps.append(step)
                    tool_names[block.id] = block.name
            flush_assistant()
        else:
            parts = []

            def flush_user() -> None:
                nonlocal parts
                if len(parts) > 0:
                    steps.append({"type": "user_input", "content": parts})
                    parts = []

            for block in message.content:
                block_type = block.type
                if block_type == "text":
                    if len(block.text) > 0:
                        parts.append({"type": "text", "text": block.text})
                elif block_type == "tool_result":
                    flush_user()
                    call_id = block.tool_use_id
                    name = tool_names.get(call_id, call_id)
                    step = {
                        "type": "function_result",
                        "name": name,
                        "result": tool_result_text_blocks(block.content),
                    }
                    if len(call_id) > 0:
                        step["call_id"] = call_id
                    steps.append(step)
            flush_user()
    return steps


def _prepare_interactions(
    connection: Any,
    request: ChatRequest,
    model: str,
    _stream: bool,
) -> PreparedChatRequest:
    input_steps = _convert_interactions_input(request)
    generation_config: Dict[str, Any] = {}
    if request.temperature is not None:
        generation_config["temperature"] = request.temperature
    if request.top_p is not None:
        generation_config["top_p"] = request.top_p
    if request.max_tokens is not None:
        generation_config["max_output_tokens"] = request.max_tokens
    effort = (
        request.reasoning_effort
        if request.reasoning_effort is not None
        else connection.default_reasoning_effort
    )
    if effort is not None:
        generation_config["thinking_level"] = _interactions_thinking_level(effort)

    body: Dict[str, Any] = {"model": model, "stream": True, "store": False}
    if request.system is not None and len(request.system) > 0:
        body["system_instruction"] = request.system
    body["input"] = input_steps
    if request.tools is not None and len(request.tools) > 0:
        body["tools"] = [
            {
                "type": "function",
                "name": tool.name,
                "description": (
                    tool.description if tool.description is not None else ""
                ),
                "parameters": _sanitize_gemini_schema(
                    dict(tool.input_schema)
                    if tool.input_schema is not None
                    else {"type": "object"}
                ),
            }
            for tool in request.tools
        ]
    if len(generation_config) > 0:
        body["generation_config"] = generation_config
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "text/event-stream")
    url = _append_alt_sse(_build_chat_url(connection, model))
    return _build_prepared(connection, url, headers, body, True, model)


def _extract_interactions_step_text(step: Mapping[str, Any]) -> str:
    if isinstance(step.get("content"), str):
        return step["content"]
    if isinstance(step.get("content"), list):
        texts: List[str] = []
        for part in step["content"]:
            if is_record(part) and isinstance(part.get("text"), str):
                texts.append(part["text"])
        return "".join(texts)
    if isinstance(step.get("text"), str):
        return step["text"]
    return ""


def _absorb_interactions_usage(builder: StreamBuilder, usage: Mapping[str, Any]) -> None:
    update: Dict[str, Any] = {}
    input_tokens = token_value(usage.get("total_input_tokens"))
    output_tokens = token_value(usage.get("total_output_tokens"))
    cache = token_value(usage.get("total_cached_tokens"))
    reasoning = token_value(usage.get("total_thought_tokens"))
    if input_tokens is not None:
        update["input_tokens"] = input_tokens
    if output_tokens is not None:
        update["output_tokens"] = output_tokens
    if cache is not None:
        update["cache_read_input_tokens"] = cache
    if reasoning is not None:
        update["reasoning_tokens"] = reasoning
    builder.set_usage(update)


def _interactions_base_stop(status: Optional[str], saw_tool: bool) -> str:
    if saw_tool or status == "requires_action":
        return "tool_use"
    if status in ("incomplete", "budget_exceeded"):
        return "max_tokens"
    return "end_turn"


def _parse_interactions_response(
    connection: Any, root: Mapping[str, Any], fallback_model: str
) -> ChatResponse:
    if "error" in root and root.get("error") is not None:
        raise ModelConfigError(
            "HTTP_ERROR", _extract_error_message(root, "Interactions upstream error")
        )
    container = root["interaction"] if is_record(root.get("interaction")) else root
    builder = StreamBuilder(connection, fallback_model)
    builder.update_identity(
        _string_field(container, "id"), _string_field(container, "model")
    )
    if isinstance(container.get("steps"), list):
        steps = container["steps"]
    elif isinstance(root.get("steps"), list):
        steps = root["steps"]
    else:
        raise ModelConfigError(
            "INVALID_RESPONSE", "Interactions response is missing steps"
        )
    saw_tool = False
    for raw_step in steps:
        if not is_record(raw_step):
            continue
        step_type = raw_step.get("type")
        if step_type == "thought":
            if not connection.expose_reasoning:
                continue
            text = _extract_interactions_step_text(raw_step)
            signature = _non_empty_string_field(raw_step, "signature")
            if len(text) > 0 or signature is not None:
                builder.push_thinking_block(text, signature)
        elif step_type == "model_output":
            text = _extract_interactions_step_text(raw_step)
            if len(text) > 0:
                builder.push_text_block(text)
        elif step_type == "function_call":
            saw_tool = True
            name = raw_step.get("name") if isinstance(raw_step.get("name"), str) else ""
            args: Dict[str, Any] = {}
            if is_record(raw_step.get("arguments")):
                args = dict(raw_step["arguments"])
            elif isinstance(raw_step.get("arguments"), str):
                args = parse_tool_args(raw_step["arguments"], "Interactions function_call")
            ordinal = builder.tool_block_count
            id_value = _non_empty_string_field(raw_step, "id") or "call_%d" % ordinal
            builder.push_tool_block(id_value, name, args)
    usage: Optional[Mapping[str, Any]] = None
    if is_record(container.get("usage")):
        usage = container["usage"]
    elif is_record(root.get("usage")):
        usage = root["usage"]
    if usage is not None:
        _absorb_interactions_usage(builder, usage)
    status = container.get("status") if isinstance(container.get("status"), str) else None
    builder.set_stop_reason(_interactions_base_stop(status, saw_tool))
    return builder.finish_response(root)


def _create_interactions_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    builder = StreamBuilder(connection, model)
    expose = connection.expose_reasoning
    step_blocks: Dict[Any, Dict[str, Any]] = {}
    state = {"saw_tool": False, "stopped": False}

    def on_frame(
        event_name: Optional[str], data: str, events: List[StreamEvent]
    ) -> None:
        if len(data) == 0 or data.strip() == "[DONE]":
            return
        parsed = _parse_json_text(data, "Interactions stream")
        if not is_record(parsed):
            raise ModelConfigError(
                "INVALID_RESPONSE", "Interactions stream frame must be a JSON object"
            )
        event_type = (
            parsed["event_type"]
            if isinstance(parsed.get("event_type"), str)
            and len(parsed["event_type"]) > 0
            else (event_name or "")
        )
        if (
            event_type in ("error", "interaction.failed")
            or ("error" in parsed and parsed.get("error") is not None)
        ):
            source = (
                parsed["interaction"] if is_record(parsed.get("interaction")) else parsed
            )
            raise ModelConfigError(
                "HTTP_ERROR", _extract_error_message(source, "Interactions upstream error")
            )
        if event_type == "interaction.created":
            interaction = (
                parsed["interaction"] if is_record(parsed.get("interaction")) else parsed
            )
            builder.update_identity(
                _string_field(interaction, "id"), _string_field(interaction, "model")
            )
            builder.ensure_started(events)
        elif event_type == "step.start":
            builder.ensure_started(events)
            index = _number_field(parsed, "index", 0)
            step = parsed.get("step") if is_record(parsed.get("step")) else {}
            step_type = step.get("type") if isinstance(step.get("type"), str) else ""
            if step_type == "thought":
                if expose:
                    block_index = builder.add_thinking_block()
                    step_blocks[index] = {
                        "kind": "thinking",
                        "block_index": block_index,
                        "args_seen": False,
                    }
                else:
                    step_blocks[index] = {
                        "kind": "hidden",
                        "block_index": -1,
                        "args_seen": False,
                    }
            elif step_type == "function_call":
                state["saw_tool"] = True
                name = step.get("name") if isinstance(step.get("name"), str) else ""
                ordinal = builder.tool_block_count
                id_value = _non_empty_string_field(step, "id") or "call_%d" % ordinal
                if expose:
                    signature = _non_empty_string_field(step, "signature")
                    if signature is not None:
                        thinking_block = builder.add_thinking_block()
                        builder.set_signature(thinking_block, signature, events)
                block_index = builder.start_tool(id_value, name, events)
                entry = {
                    "kind": "tool",
                    "block_index": block_index,
                    "args_seen": False,
                }
                step_blocks[index] = entry
                if "arguments" in step and step.get("arguments") is not None:
                    args_text = (
                        step["arguments"]
                        if isinstance(step["arguments"], str)
                        else _json_dumps(step["arguments"])
                    )
                    if (
                        len(args_text) > 0
                        and args_text != "{}"
                        and args_text != "null"
                    ):
                        builder.append_tool_args(block_index, args_text, events)
                        entry["args_seen"] = True
            else:
                block_index = builder.add_text_block()
                step_blocks[index] = {
                    "kind": "text",
                    "block_index": block_index,
                    "args_seen": False,
                }
        elif event_type == "step.delta":
            index = _number_field(parsed, "index", 0)
            delta = parsed.get("delta") if is_record(parsed.get("delta")) else {}
            delta_type = delta.get("type") if isinstance(delta.get("type"), str) else ""
            entry = step_blocks.get(index)
            if delta_type == "text":
                text = delta.get("text") if isinstance(delta.get("text"), str) else ""
                if len(text) > 0:
                    if entry is None:
                        builder.ensure_started(events)
                        block_index = builder.add_text_block()
                        entry = {
                            "kind": "text",
                            "block_index": block_index,
                            "args_seen": False,
                        }
                        step_blocks[index] = entry
                    if entry["kind"] != "hidden":
                        if entry["kind"] == "thinking":
                            builder.ensure_started(events)
                            builder.append_thinking(entry["block_index"], text, events)
                        elif entry["kind"] == "text":
                            builder.ensure_started(events)
                            builder.append_text(entry["block_index"], text, events)
            elif delta_type == "thought_signature":
                signature = (
                    delta.get("signature")
                    if isinstance(delta.get("signature"), str)
                    else ""
                )
                if len(signature) > 0 and expose:
                    if entry is None:
                        builder.ensure_started(events)
                        block_index = builder.add_thinking_block()
                        entry = {
                            "kind": "thinking",
                            "block_index": block_index,
                            "args_seen": False,
                        }
                        step_blocks[index] = entry
                    if entry["kind"] == "thinking":
                        builder.ensure_started(events)
                        builder.set_signature(entry["block_index"], signature, events)
            elif delta_type in ("arguments", "arguments_delta"):
                if entry is not None and entry["kind"] == "tool":
                    if isinstance(delta.get("arguments"), str):
                        chunk = delta["arguments"]
                    elif isinstance(delta.get("partial_json"), str):
                        chunk = delta["partial_json"]
                    else:
                        chunk = ""
                    if len(chunk) > 0:
                        builder.ensure_started(events)
                        builder.append_tool_args(entry["block_index"], chunk, events)
                        entry["args_seen"] = True
        elif event_type == "step.stop":
            if is_record(parsed.get("usage")):
                _absorb_interactions_usage(builder, parsed["usage"])
        elif event_type == "interaction.completed":
            interaction = (
                parsed["interaction"] if is_record(parsed.get("interaction")) else parsed
            )
            builder.update_identity(
                _string_field(interaction, "id"), _string_field(interaction, "model")
            )
            if is_record(interaction.get("usage")):
                _absorb_interactions_usage(builder, interaction["usage"])
            elif is_record(parsed.get("usage")):
                _absorb_interactions_usage(builder, parsed["usage"])
            status = (
                interaction["status"]
                if isinstance(interaction.get("status"), str)
                else "completed"
            )
            builder.finish_events(
                events, _interactions_base_stop(status, state["saw_tool"])
            )
            state["stopped"] = True

    def on_finish(events: List[StreamEvent]) -> None:
        if not state["stopped"]:
            builder.finish_events(
                events, _interactions_base_stop(None, state["saw_tool"])
            )
            state["stopped"] = True

    return make_sse_decoder(on_frame, on_finish)


# ---------------------------------------------------------------------------
# Kiro / AWS CodeWhisperer
# ---------------------------------------------------------------------------


def _normalize_kiro_model(model: str) -> str:
    lower = model.lower()
    if "opus" in lower:
        return "claude-opus-4.5"
    if "haiku" in lower:
        return "claude-haiku-4.5"
    if "3-7-sonnet" in lower or "3.7-sonnet" in lower:
        return "claude-3-7-sonnet"
    if "sonnet-4-5" in lower or "sonnet-4.5" in lower:
        return "claude-sonnet-4.5"
    if "sonnet-4" in lower:
        return "claude-sonnet-4"
    return model


_FNV_MASK = (1 << 64) - 1
_FNV_PRIME = 0x100000001B3
_FNV_OFFSET_A = 0xCBF29CE484222325
_FNV_OFFSET_B = 0x84222325CBF29CE4


def _fnv1a64(data: bytes, offset: int) -> int:
    value = offset & _FNV_MASK
    for byte in data:
        value ^= byte
        value = (value * _FNV_PRIME) & _FNV_MASK
    return value


def _fnv_uuid(text: str) -> str:
    data = text.encode("utf-8")
    a = "%016x" % _fnv1a64(data, _FNV_OFFSET_A)
    b = "%016x" % _fnv1a64(data, _FNV_OFFSET_B)
    return "%s-%s-%s-%s-%s" % (a[:8], a[8:12], a[12:16], b[:4], b[4:16])


def _kiro_last_user_text(message: Any) -> str:
    if isinstance(message.content, str):
        return message.content
    texts: List[str] = []
    for block in message.content:
        if block.type == "text":
            texts.append(block.text)
    return "\n".join(texts)


def _kiro_split_content(content: Any) -> Dict[str, Any]:
    if isinstance(content, str):
        return {"text": content, "toolUses": [], "toolResults": []}
    text_parts: List[str] = []
    tool_uses: List[Any] = []
    tool_results: List[Any] = []
    for block in content:
        block_type = block.type
        if block_type == "text":
            text_parts.append(block.text)
        elif block_type == "tool_use":
            tool_uses.append(
                {
                    "toolUseId": block.id,
                    "name": block.name,
                    "input": dict(block.input),
                }
            )
        elif block_type == "tool_result":
            if isinstance(block.content, str):
                result_content = [{"text": block.content}]
            else:
                result_content = [{"text": item.text} for item in block.content]
            tool_results.append(
                {
                    "toolUseId": block.tool_use_id,
                    "content": result_content,
                    "status": "error" if block.is_error is True else "success",
                }
            )
        elif block_type == "image":
            if block.media_type is not None:
                text_parts.append("[image: %s]" % block.media_type)
            elif block.url is not None:
                text_parts.append("[image: %s]" % block.url)
    return {
        "text": "\n".join(text_parts),
        "toolUses": tool_uses,
        "toolResults": tool_results,
    }


def _prepare_kiro(
    connection: Any,
    request: ChatRequest,
    model: str,
    _stream: bool,
) -> PreparedChatRequest:
    if len(request.messages) == 0:
        raise ModelConfigError(
            "INVALID_PARAM", "Kiro requests require at least one message"
        )
    last = request.messages[-1]
    if last.role != "user":
        raise ModelConfigError(
            "INVALID_PARAM", "Kiro requests must end with a user message"
        )
    system = request.system if request.system is not None else ""
    last_text = _kiro_last_user_text(last)
    conversation_id = _fnv_uuid("%s\x1f%s\x1f%s" % (model, system, last_text))
    invocation_id = _fnv_uuid("amz-sdk-invocation-id\x1f%s" % conversation_id)

    last_split = _kiro_split_content(last.content)
    current_content = (
        "%s\n\n%s" % (system, last_split["text"])
        if len(system) > 0
        else last_split["text"]
    )
    current: Dict[str, Any] = {
        "content": current_content,
        "modelId": _normalize_kiro_model(model),
        "origin": "AI_EDITOR",
    }
    context: Dict[str, Any] = {}
    if request.tools is not None and len(request.tools) > 0:
        context["tools"] = [
            {
                "toolSpecification": {
                    "name": tool.name,
                    "description": (
                        tool.description if tool.description is not None else ""
                    ),
                    "inputSchema": {
                        "json": (
                            dict(tool.input_schema)
                            if tool.input_schema is not None
                            else {}
                        )
                    },
                }
            }
            for tool in request.tools
        ]
    if len(last_split["toolResults"]) > 0:
        context["toolResults"] = last_split["toolResults"]
    if len(context) > 0:
        current["userInputMessageContext"] = context

    history: List[Any] = []
    for message in request.messages[:-1]:
        split = _kiro_split_content(message.content)
        if message.role == "user":
            user_input: Dict[str, Any] = {"content": split["text"]}
            if len(split["toolResults"]) > 0:
                user_input["userInputMessageContext"] = {
                    "toolResults": split["toolResults"]
                }
            history.append({"userInputMessage": user_input})
        else:
            assistant: Dict[str, Any] = {"content": split["text"]}
            if len(split["toolUses"]) > 0:
                assistant["toolUses"] = split["toolUses"]
            history.append({"assistantResponseMessage": assistant})
    body = {
        "conversationState": {
            "chatTriggerType": "MANUAL",
            "conversationId": conversation_id,
            "currentMessage": {"userInputMessage": current},
            "history": history,
        }
    }
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "application/vnd.amazon.eventstream")
    _set_header(headers, "amz-sdk-invocation-id", invocation_id)
    return _build_prepared(
        connection, _build_chat_url(connection, model), headers, body, True, model
    )


def _build_crc32_table() -> List[int]:
    table: List[int] = []
    for index in range(256):
        value = index
        for _ in range(8):
            value = 0xEDB88320 ^ (value >> 1) if (value & 1) != 0 else value >> 1
        table.append(value & 0xFFFFFFFF)
    return table


_CRC32_TABLE = _build_crc32_table()


def _crc32(data: bytes, start: int, length: int) -> int:
    crc = 0xFFFFFFFF
    end = start + length
    for index in range(start, end):
        byte = data[index]
        crc = (_CRC32_TABLE[(crc ^ byte) & 0xFF] ^ (crc >> 8)) & 0xFFFFFFFF
    return (crc ^ 0xFFFFFFFF) & 0xFFFFFFFF


def _read_u32_be(data: bytes, offset: int) -> int:
    return int.from_bytes(data[offset : offset + 4], "big")


def _read_u16_be(data: bytes, offset: int) -> int:
    return int.from_bytes(data[offset : offset + 2], "big")


class _KiroDecoder:
    def __init__(self, connection: Any, model: str) -> None:
        self._builder = StreamBuilder(connection, model)
        self._tool_blocks: Dict[str, int] = {}
        self._buffer = b""
        self._finished = False
        self._saw_tool_stop = False

    def _parse_headers(self, frame: bytes, start: int, end: int) -> Dict[str, str]:
        headers: Dict[str, str] = {}
        pos = start
        while pos < end:
            if pos + 1 > end:
                raise ModelConfigError(
                    "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                )
            name_length = frame[pos]
            pos += 1
            if pos + name_length + 1 > end:
                raise ModelConfigError(
                    "INVALID_RESPONSE", "Truncated AWS Event Stream header name"
                )
            name = frame[pos : pos + name_length].decode("utf-8", errors="replace")
            pos += name_length
            value_type = frame[pos]
            pos += 1
            value: Any = None
            if value_type == 0:
                value = True
            elif value_type == 1:
                value = False
            elif value_type == 2:
                if pos + 1 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                value = frame[pos]
                pos += 1
            elif value_type == 3:
                if pos + 2 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                value = _read_u16_be(frame, pos)
                pos += 2
            elif value_type == 4:
                if pos + 4 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                value = _read_u32_be(frame, pos)
                pos += 4
            elif value_type == 5:
                if pos + 8 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                pos += 8
            elif value_type == 6:
                if pos + 2 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                length = _read_u16_be(frame, pos)
                pos += 2
                if pos + length > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                pos += length
            elif value_type == 7:
                if pos + 2 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                length = _read_u16_be(frame, pos)
                pos += 2
                if pos + length > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header value"
                    )
                value = frame[pos : pos + length].decode("utf-8", errors="replace")
                pos += length
            elif value_type == 8:
                if pos + 8 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                pos += 8
            elif value_type == 9:
                if pos + 16 > end:
                    raise ModelConfigError(
                        "INVALID_RESPONSE", "Truncated AWS Event Stream header"
                    )
                pos += 16
            else:
                raise ModelConfigError(
                    "INVALID_RESPONSE",
                    "Unsupported AWS Event Stream header value type %d" % value_type,
                )
            if value_type == 7 and isinstance(value, str):
                headers[name] = value
        return headers

    def _handle_payload(
        self, headers: Dict[str, str], payload_text: str, events: List[StreamEvent]
    ) -> None:
        message_type = headers.get(":message-type", "event")
        event_type = headers.get(":event-type", "")
        if message_type in ("exception", "error"):
            payload: Dict[str, Any] = {}
            try:
                parsed = json.loads(payload_text)
                if is_record(parsed):
                    payload = dict(parsed)
            except ValueError:
                pass
            if isinstance(payload.get("message"), str) and len(payload["message"]) > 0:
                message = payload["message"]
            elif len(payload_text) > 0:
                message = payload_text
            else:
                message = "kiro upstream error"
            raise ModelConfigError("HTTP_ERROR", message)
        payload = {}
        try:
            parsed = json.loads(payload_text)
            if is_record(parsed):
                payload = dict(parsed)
        except ValueError:
            payload = {}
        self._builder.ensure_started(events)
        if event_type == "assistantResponseEvent":
            if isinstance(payload.get("content"), str) and len(payload["content"]) > 0:
                self._builder.append_text_tail(payload["content"], events)
        elif event_type == "toolUseEvent":
            tool_use_id = (
                payload.get("toolUseId")
                if isinstance(payload.get("toolUseId"), str)
                else ""
            )
            if len(tool_use_id) == 0:
                return
            name = payload.get("name") if isinstance(payload.get("name"), str) else ""
            if isinstance(payload.get("input"), str):
                input_text = payload["input"]
            elif "input" in payload and payload.get("input") is not None:
                input_text = _json_dumps(payload["input"])
            else:
                input_text = ""
            block_index = self._tool_blocks.get(tool_use_id)
            if block_index is None:
                block_index = self._builder.start_tool(tool_use_id, name, events)
                self._tool_blocks[tool_use_id] = block_index
            if len(input_text) > 0:
                self._builder.append_tool_args(block_index, input_text, events)
            if payload.get("stop") is True:
                self._saw_tool_stop = True
        elif event_type == "contextUsageEvent":
            update: Dict[str, Any] = {}
            input_tokens = token_value(payload.get("inputTokenCount"))
            output_tokens = token_value(payload.get("outputTokenCount"))
            if input_tokens is not None:
                update["input_tokens"] = input_tokens
            if output_tokens is not None:
                update["output_tokens"] = output_tokens
            self._builder.set_usage(update)

    def push(self, chunk: Union[str, bytes, bytearray]) -> List[StreamEvent]:
        events: List[StreamEvent] = []
        data = chunk.encode("utf-8") if isinstance(chunk, str) else bytes(chunk)
        self._buffer = self._buffer + data
        while True:
            if len(self._buffer) < 12:
                break
            total_length = _read_u32_be(self._buffer, 0)
            headers_length = _read_u32_be(self._buffer, 4)
            prelude_crc = _read_u32_be(self._buffer, 8)
            if total_length < 16 or headers_length > total_length - 16:
                raise ModelConfigError(
                    "INVALID_RESPONSE", "Invalid AWS Event Stream frame length"
                )
            if _crc32(self._buffer, 0, 8) != prelude_crc:
                raise ModelConfigError(
                    "INVALID_RESPONSE", "AWS Event Stream prelude CRC mismatch"
                )
            if len(self._buffer) < total_length:
                break
            frame = self._buffer[:total_length]
            message_crc = _read_u32_be(frame, total_length - 4)
            if _crc32(frame, 0, total_length - 4) != message_crc:
                raise ModelConfigError(
                    "INVALID_RESPONSE", "AWS Event Stream message CRC mismatch"
                )
            headers_start = 12
            headers_end = 12 + headers_length
            headers = self._parse_headers(frame, headers_start, headers_end)
            payload_text = frame[headers_end : total_length - 4].decode(
                "utf-8", errors="replace"
            )
            self._buffer = self._buffer[total_length:]
            self._handle_payload(headers, payload_text, events)
        return events

    def finish(self) -> List[StreamEvent]:
        events: List[StreamEvent] = []
        if len(self._buffer) > 0:
            raise ModelConfigError(
                "INVALID_RESPONSE", "Truncated AWS Event Stream frame"
            )
        if not self._finished:
            self._finished = True
            self._builder.finish_events(
                events, "tool_use" if self._saw_tool_stop else "end_turn"
            )
        return events


def _create_kiro_decoder(connection: Any, model: str) -> ChatStreamDecoder:
    return _KiroDecoder(connection, model)


# ---------------------------------------------------------------------------
# Dispatch
# ---------------------------------------------------------------------------



def _unsupported_api_style_message(connection: Any) -> str:
    if connection.family != "chat":
        return (
            'Endpoint family "%s" has API style "%s"; call_model only handles chat requests. '
            "Use call_endpoint for non-chat HTTP endpoints" % (connection.family, connection.api_style)
        )
    return "Unsupported API style: %s" % connection.api_style

def prepare_protocol_request(
    connection: Any, request: ChatRequest, stream: bool
) -> PreparedChatRequest:
    if connection.api_style == "systemone":
        raise ModelConfigError(
            "UNSUPPORTED_API_STYLE",
            "Connection uses the System One API style; use call_system_one instead of chat calls",
        )
    validate_chat_request(request)
    model = _resolve_model(connection, request)
    if connection.api_style == "anthropic_messages":
        return _prepare_anthropic(connection, request, model, stream)
    if connection.api_style == "openai_responses":
        return _prepare_responses(connection, request, model, stream)
    if connection.api_style == "openai_chat_completions":
        return _prepare_chat_completions(connection, request, model, stream)
    if connection.api_style == "gemini_generate_content":
        return _prepare_gemini(connection, request, model, stream)
    if connection.api_style == "gemini_interactions":
        return _prepare_interactions(connection, request, model, stream)
    if connection.api_style == "kiro_codewhisperer":
        return _prepare_kiro(connection, request, model, stream)
    raise ModelConfigError(
        "UNSUPPORTED_API_STYLE",
        _unsupported_api_style_message(connection),
    )


def parse_protocol_response(connection: Any, body: Any) -> ChatResponse:
    fallback_model = connection.model if connection.model is not None else ""
    root = _parse_response_object(body, "Chat") if isinstance(body, str) else body
    if not is_record(root):
        raise ModelConfigError(
            "INVALID_RESPONSE", "Chat response must be a JSON object"
        )
    if connection.api_style == "anthropic_messages":
        return _parse_anthropic_response(connection, root, fallback_model)
    if connection.api_style == "openai_responses":
        return _parse_responses_response(connection, root, fallback_model)
    if connection.api_style == "openai_chat_completions":
        return _parse_chat_completions_response(connection, root, fallback_model)
    if connection.api_style == "gemini_generate_content":
        return _parse_gemini_response(connection, root, fallback_model)
    if connection.api_style == "gemini_interactions":
        return _parse_interactions_response(connection, root, fallback_model)
    if connection.api_style == "kiro_codewhisperer":
        raise ModelConfigError(
            "INVALID_RESPONSE",
            "Kiro responses use AWS Event Stream; use create_chat_stream_decoder",
        )
    if connection.api_style == "systemone":
        raise ModelConfigError(
            "UNSUPPORTED_API_STYLE",
            "System One endpoints do not return chat responses; use call_system_one",
        )
    raise ModelConfigError(
        "UNSUPPORTED_API_STYLE",
        _unsupported_api_style_message(connection),
    )


def create_protocol_decoder(
    connection: Any, model: Optional[str] = None
) -> ChatStreamDecoder:
    fallback_model = (
        model if model is not None and len(model) > 0 else (connection.model or "")
    )
    if connection.api_style == "anthropic_messages":
        return _create_anthropic_decoder(connection, fallback_model)
    if connection.api_style == "openai_responses":
        return _create_responses_decoder(connection, fallback_model)
    if connection.api_style == "openai_chat_completions":
        return _create_chat_completions_decoder(connection, fallback_model)
    if connection.api_style == "gemini_generate_content":
        return _create_gemini_decoder(connection, fallback_model)
    if connection.api_style == "gemini_interactions":
        return _create_interactions_decoder(connection, fallback_model)
    if connection.api_style == "kiro_codewhisperer":
        return _create_kiro_decoder(connection, fallback_model)
    if connection.api_style == "systemone":
        raise ModelConfigError(
            "UNSUPPORTED_API_STYLE",
            "System One endpoints do not return chat streams; use call_system_one",
        )
    raise ModelConfigError(
        "UNSUPPORTED_API_STYLE",
        _unsupported_api_style_message(connection),
    )


# ---------------------------------------------------------------------------
# System One
# ---------------------------------------------------------------------------


def prepare_system_one_request(
    connection: Any, body: Any
) -> Tuple[Any, str]:
    from .call_types import HttpRequest

    if connection.api_style != "systemone":
        raise ModelConfigError(
            "UNSUPPORTED_API_STYLE",
            'Connection uses API style "%s"; System One calls require a systemone endpoint'
            % connection.api_style,
        )
    input_data: Any = body
    if isinstance(body, str):
        try:
            input_data = json.loads(body)
        except ValueError as exc:
            raise ModelConfigError(
                "INVALID_PARAM", "Invalid System One request JSON: %s" % exc
            ) from exc
    if not is_record(input_data):
        raise ModelConfigError(
            "INVALID_PARAM", "System One request body must be a JSON object"
        )
    payload: Dict[str, Any] = dict(input_data)
    connection_model = (
        connection.model
        if connection.model is not None and len(connection.model) > 0
        else None
    )
    body_model: Optional[str] = None
    if "model" in payload:
        if not isinstance(payload["model"], str):
            raise ModelConfigError(
                "INVALID_PARAM", 'System One request "model" must be a string'
            )
        if len(payload["model"]) > 0:
            body_model = payload["model"]
    model = connection_model if connection_model is not None else body_model
    if model is None:
        raise ModelConfigError(
            "MISSING_MODEL",
            "No model specified in connection config or System One request body",
        )
    payload["model"] = model
    base = resolve_template(connection.endpoint.base_url, connection.params)
    path = resolve_template(connection.endpoint.messages_path, connection.params)
    if "{model}" in path:
        if not _path_safe_model(model):
            raise ModelConfigError(
                "INVALID_PARAM", 'Model "%s" cannot be placed in a URL path' % model
            )
        path = fill_model(path, model)
    url = join_base_path(base, path)
    headers = _copy_headers(connection)
    _set_header(headers, "accept", "application/json")
    request = HttpRequest(
        method="POST",
        url=url,
        headers=headers,
        body=_json_dumps(payload),
    )
    return request, connection.systemone_wire


def interpret_system_one_response(connection: Any, data: Any) -> Any:
    root = _parse_response_object(data, "System One") if isinstance(data, str) else data
    if not is_record(root):
        raise ModelConfigError(
            "INVALID_RESPONSE", "System One response must be a JSON object"
        )
    if connection.systemone_wire == "cloudflare_run":
        if root.get("success") is False:
            detail = "Cloudflare System One error"
            errors = root.get("errors")
            if isinstance(errors, list) and len(errors) > 0:
                first = errors[0]
                if is_record(first):
                    code = first.get("code")
                    message = (
                        first.get("message")
                        if isinstance(first.get("message"), str)
                        else ""
                    )
                    if code is not None:
                        detail = "Cloudflare error %s%s" % (
                            code,
                            ": " + message if len(message) > 0 else "",
                        )
                    elif len(message) > 0:
                        detail = message
            raise ModelConfigError("HTTP_ERROR", detail)
        if not is_record(root.get("result")):
            raise ModelConfigError(
                "INVALID_RESPONSE",
                'Cloudflare System One response is missing "result"',
            )
        return root["result"]
    return root


__all__ = [
    "http_error_from_response_text",
    "prepare_protocol_request",
    "parse_protocol_response",
    "create_protocol_decoder",
    "prepare_system_one_request",
    "interpret_system_one_response",
]

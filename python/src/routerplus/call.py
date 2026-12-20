"""High-level model invocation API: prepare requests, send them through a
transport, and translate upstream responses and streams into the canonical
routerplus shapes."""

from __future__ import annotations

import json
import urllib.error
import urllib.request
from typing import Any, Iterator, List, Optional, Union

from .call_protocols import (
    create_protocol_decoder,
    http_error_from_response_text,
    interpret_system_one_response,
    parse_protocol_response,
    prepare_protocol_request,
    prepare_system_one_request,
)
from .call_types import (
    ChatRequest,
    ChatResponse,
    ChatStreamDecoder,
    DoneEvent,
    HttpRequest,
    HttpResponse,
    HttpTransport,
    PreparedChatRequest,
    StreamEvent,
    parse_chat_request,
)
from .config import resolve_connection_from_config
from .errors import ModelConfigError

# ---------------------------------------------------------------------------
# Default urllib transport
# ---------------------------------------------------------------------------


def default_transport(request: HttpRequest) -> HttpResponse:
    """Default transport backed by the standard library's ``urllib``."""
    data = request.body.encode("utf-8")
    urllib_request = urllib.request.Request(
        request.url,
        data=data,
        headers=dict(request.headers),
        method=request.method,
    )
    try:
        raw = urllib.request.urlopen(urllib_request)
    except urllib.error.HTTPError as exc:
        try:
            error_body = exc.read().decode("utf-8", errors="replace")
        except Exception:
            error_body = ""
        headers = dict(exc.headers.items()) if exc.headers is not None else {}
        return HttpResponse(int(exc.code), error_body, headers=headers)
    except Exception as exc:
        raise ModelConfigError(
            "HTTP_ERROR", "HTTP request failed: %s" % exc
        ) from exc
    status = getattr(raw, "status", None)
    if status is None:
        status = raw.getcode()
    status_code = int(status) if status is not None else 200
    headers = dict(raw.headers.items()) if getattr(raw, "headers", None) is not None else {}

    def chunks() -> Iterator[bytes]:
        try:
            while True:
                chunk = raw.read(8192)
                if not chunk:
                    break
                yield chunk
        finally:
            try:
                raw.close()
            except Exception:
                pass

    return HttpResponse(status_code, chunks=chunks(), headers=headers)


# ---------------------------------------------------------------------------
# Transport helpers
# ---------------------------------------------------------------------------


def _send(transport: HttpTransport, request: HttpRequest) -> HttpResponse:
    try:
        return transport(request)
    except ModelConfigError:
        raise
    except Exception as exc:
        raise ModelConfigError(
            "HTTP_ERROR", "HTTP request failed: %s" % exc
        ) from exc


def _response_chunks(response: HttpResponse) -> Iterator[Union[str, bytes]]:
    if hasattr(response, "iter_chunks"):
        yield from response.iter_chunks()
        return
    text = response.text()  # type: ignore[attr-defined]
    if text:
        yield text


def _read_response_text(response: HttpResponse) -> str:
    if hasattr(response, "text"):
        return response.text()
    parts: List[str] = []
    for chunk in _response_chunks(response):
        if isinstance(chunk, str):
            parts.append(chunk)
        else:
            parts.append(bytes(chunk).decode("utf-8", errors="replace"))
    return "".join(parts)


def _parse_json_response(text: str, context: str) -> Any:
    try:
        return json.loads(text)
    except ValueError as exc:
        raise ModelConfigError(
            "INVALID_RESPONSE",
            "%s: response is not valid JSON (%s)" % (context, exc),
        ) from exc


def _check_status(response: HttpResponse, text: str) -> None:
    if response.status < 200 or response.status >= 300:
        raise http_error_from_response_text(response.status, text)


# ---------------------------------------------------------------------------
# Protocol-level public helpers
# ---------------------------------------------------------------------------


def prepare_chat_request(
    connection: Any, request: ChatRequest, *, stream: bool = False
) -> PreparedChatRequest:
    """Build the upstream URL, headers, and wire body for a canonical request."""
    return prepare_protocol_request(connection, request, stream)


def parse_chat_response(connection: Any, body: Any) -> ChatResponse:
    """Parse an upstream non-streaming chat response into the canonical shape."""
    return parse_protocol_response(connection, body)


def create_chat_stream_decoder(
    connection: Any, model: Optional[str] = None
) -> ChatStreamDecoder:
    """Create an incremental decoder for an upstream streaming chat response."""
    return create_protocol_decoder(connection, model)


# ---------------------------------------------------------------------------
# Model calls
# ---------------------------------------------------------------------------


def call_model(
    connection: Any,
    request: ChatRequest,
    transport: Optional[HttpTransport] = None,
) -> ChatResponse:
    """Call a model once and return the complete canonical response.

    For protocols that always answer with a stream (Gemini, Interactions, Kiro,
    and ChatGPT OAuth Responses), the stream is consumed internally and the
    returned response has ``raw=None``.
    """
    prepared = prepare_chat_request(connection, request, stream=False)
    sender = transport if transport is not None else default_transport
    response = _send(
        sender,
        HttpRequest(
            method=prepared.method,
            url=prepared.url,
            headers=prepared.headers,
            body=prepared.body,
        ),
    )
    if prepared.upstream_stream:
        if response.status < 200 or response.status >= 300:
            _check_status(response, _read_response_text(response))
        decoder = create_chat_stream_decoder(connection, prepared.model)
        final_response: Optional[ChatResponse] = None
        for chunk in _response_chunks(response):
            for event in decoder.push(chunk):
                if isinstance(event, DoneEvent):
                    final_response = event.response
        for event in decoder.finish():
            if isinstance(event, DoneEvent):
                final_response = event.response
        if final_response is None:
            raise ModelConfigError(
                "INVALID_RESPONSE", "Upstream stream ended without a final response"
            )
        return final_response
    text = _read_response_text(response)
    _check_status(response, text)
    parsed = _parse_json_response(text, "Chat")
    return parse_chat_response(connection, parsed)


def stream_model(
    connection: Any,
    request: ChatRequest,
    transport: Optional[HttpTransport] = None,
) -> Iterator[StreamEvent]:
    """Call a model and yield canonical stream events as they arrive."""
    prepared = prepare_chat_request(connection, request, stream=True)
    sender = transport if transport is not None else default_transport
    response = _send(
        sender,
        HttpRequest(
            method=prepared.method,
            url=prepared.url,
            headers=prepared.headers,
            body=prepared.body,
        ),
    )
    if response.status < 200 or response.status >= 300:
        _check_status(response, _read_response_text(response))
    decoder = create_chat_stream_decoder(connection, prepared.model)
    for chunk in _response_chunks(response):
        for event in decoder.push(chunk):
            yield event
    for event in decoder.finish():
        yield event


def call_system_one(
    connection: Any,
    body: Any,
    transport: Optional[HttpTransport] = None,
) -> Any:
    """Send a raw System One decision-protocol request and return the parsed
    JSON result. For ``cloudflare_run`` endpoints the ``result`` field is
    returned; for standard endpoints the response object itself is returned."""
    request, _wire = prepare_system_one_request(connection, body)
    sender = transport if transport is not None else default_transport
    response = _send(sender, request)
    text = _read_response_text(response)
    _check_status(response, text)
    parsed = _parse_json_response(text, "System One")
    return interpret_system_one_response(connection, parsed)


# ---------------------------------------------------------------------------
# Configuration-driven helpers
# ---------------------------------------------------------------------------


def call_model_from_config(
    config: Any,
    request: Any,
    transport: Optional[HttpTransport] = None,
) -> ChatResponse:
    """Resolve a connection config then perform a non-streaming call."""
    connection = resolve_connection_from_config(config)
    parsed = parse_chat_request(request)
    return call_model(connection, parsed, transport)


def stream_model_from_config(
    config: Any,
    request: Any,
    transport: Optional[HttpTransport] = None,
) -> Iterator[StreamEvent]:
    """Resolve a connection config then stream a model call."""
    connection = resolve_connection_from_config(config)
    parsed = parse_chat_request(request)
    yield from stream_model(connection, parsed, transport)


def call_system_one_from_config(
    config: Any,
    body: Any,
    transport: Optional[HttpTransport] = None,
) -> Any:
    """Resolve a connection config then send a raw System One request."""
    connection = resolve_connection_from_config(config)
    return call_system_one(connection, body, transport)


__all__ = [
    "default_transport",
    "prepare_chat_request",
    "parse_chat_response",
    "create_chat_stream_decoder",
    "call_model",
    "stream_model",
    "call_system_one",
    "call_model_from_config",
    "stream_model_from_config",
    "call_system_one_from_config",
]

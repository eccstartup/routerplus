"""Fixture-driven and edge-case tests for the unified model-call layer."""

from __future__ import annotations

import dataclasses
import json
import re
import unittest
from pathlib import Path
from typing import Any, Callable, Dict, List

from routerplus import (
    ChatMessage,
    ChatRequest,
    DoneEvent,
    HttpRequest,
    HttpResponse,
    ModelConfigError,
    TextBlock,
    call_model,
    call_model_from_config,
    call_system_one,
    call_system_one_from_config,
    chat_response_to_json,
    create_chat_stream_decoder,
    parse_chat_request,
    parse_chat_response,
    prepare_chat_request,
    resolve_connection_from_config,
    stream_event_to_json,
    stream_model,
    stream_model_from_config,
)

ROOT = Path(__file__).resolve().parents[2]
FIXTURE: Dict[str, Any] = json.loads(
    (ROOT / "testdata" / "call-cases.json").read_text(encoding="utf-8")
)


def lower_keys(headers: Any) -> Dict[str, str]:
    return {str(key).lower(): value for key, value in dict(headers).items()}


def body_text(body: Any) -> str:
    return body if isinstance(body, str) else json.dumps(body, ensure_ascii=False)


def json_response(status: int, body: Any) -> HttpResponse:
    return HttpResponse(
        status,
        body_text(body),
        headers={"content-type": "application/json"},
    )


def chunked_response(chunks: List[Any]) -> HttpResponse:
    return HttpResponse(
        200,
        chunks=list(chunks),
        headers={"content-type": "text/event-stream"},
    )


def capturing_transport(
    response: Any, requests: List[HttpRequest]
) -> Callable[[HttpRequest], HttpResponse]:
    def transport(request: HttpRequest) -> HttpResponse:
        requests.append(request)
        return response() if callable(response) else response

    return transport


def fixture_chunks(test_case: Dict[str, Any]) -> List[Any]:
    hex_chunks = test_case.get("chunks_hex")
    if hex_chunks:
        return [bytes.fromhex(chunk) for chunk in hex_chunks]
    return list(test_case.get("chunks") or [])


def collect_decoder_events(
    config: Any, chunks: List[Any]
) -> List[Dict[str, Any]]:
    connection = resolve_connection_from_config(config)
    decoder = create_chat_stream_decoder(connection)
    events = []
    for chunk in chunks:
        events.extend(decoder.push(chunk))
    events.extend(decoder.finish())
    return [stream_event_to_json(event) for event in events]


class CallFixtureTests(unittest.TestCase):
    # ------------------------------------------------------------------
    # Fixture: request preparation
    # ------------------------------------------------------------------

    def test_prepare_fixtures(self) -> None:
        for test_case in FIXTURE["prepare"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                request = parse_chat_request(test_case["request"])
                prepared = prepare_chat_request(
                    connection, request, stream=test_case["stream"]
                )
                expected = test_case["expected"]
                self.assertEqual(prepared.method, "POST")
                self.assertEqual(prepared.url, expected["url"])
                self.assertEqual(
                    lower_keys(prepared.headers), lower_keys(expected["headers"])
                )
                self.assertEqual(json.loads(prepared.body), expected["body"])
                self.assertEqual(prepared.body_json, expected["body"])
                self.assertEqual(prepared.upstream_stream, expected["upstream_stream"])
                self.assertEqual(prepared.api_style, expected["api_style"])
                self.assertEqual(prepared.model, expected["model"])

    # ------------------------------------------------------------------
    # Fixture: non-streaming responses
    # ------------------------------------------------------------------

    def test_response_fixtures(self) -> None:
        for test_case in FIXTURE["responses"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                response = parse_chat_response(connection, test_case["body"])
                actual = chat_response_to_json(response)
                self.assertEqual(actual["raw"], test_case["body"])
                actual.pop("raw")
                self.assertEqual(actual, test_case["expected"])

    def test_response_fixture_from_json_string(self) -> None:
        for test_case in FIXTURE["responses"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                from_object = chat_response_to_json(
                    parse_chat_response(connection, test_case["body"])
                )
                from_string = chat_response_to_json(
                    parse_chat_response(
                        connection, json.dumps(test_case["body"], ensure_ascii=False)
                    )
                )
                self.assertEqual(from_string, from_object)

    # ------------------------------------------------------------------
    # Fixture: streaming
    # ------------------------------------------------------------------

    def test_stream_fixtures(self) -> None:
        for test_case in FIXTURE["streams"]:
            with self.subTest(case=test_case["name"]):
                events = collect_decoder_events(
                    test_case["config"], fixture_chunks(test_case)
                )
                self.assertEqual(events, test_case["expected_events"])

    def test_stream_fixture_byte_by_byte(self) -> None:
        for test_case in FIXTURE["streams"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                decoder = create_chat_stream_decoder(connection)
                events = []
                all_chunks = fixture_chunks(test_case)
                if all_chunks and isinstance(all_chunks[0], str):
                    data = "".join(all_chunks).encode("utf-8")
                else:
                    data = b"".join(all_chunks)
                for index in range(len(data)):
                    events.extend(decoder.push(data[index : index + 1]))
                events.extend(decoder.finish())
                self.assertEqual(
                    [stream_event_to_json(event) for event in events],
                    test_case["expected_events"],
                )

    # ------------------------------------------------------------------
    # Fixture: System One
    # ------------------------------------------------------------------

    def test_systemone_fixtures(self) -> None:
        for test_case in FIXTURE["systemone"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                requests: List[HttpRequest] = []
                transport = capturing_transport(
                    lambda: json_response(
                        test_case["status"], test_case["response_body"]
                    ),
                    requests,
                )
                result = call_system_one(connection, test_case["body"], transport=transport)
                self.assertEqual(len(requests), 1)
                sent = requests[0]
                expected = test_case["expected"]
                self.assertEqual(sent.method, "POST")
                self.assertEqual(sent.url, expected["url"])
                self.assertEqual(
                    lower_keys(sent.headers), lower_keys(expected["headers"])
                )
                self.assertEqual(json.loads(sent.body), expected["body"])
                self.assertEqual(result, expected["result"])

    def test_systemone_error_fixtures(self) -> None:
        for test_case in FIXTURE["systemone_errors"]:
            with self.subTest(case=test_case["name"]):
                connection = resolve_connection_from_config(test_case["config"])
                requests: List[HttpRequest] = []
                transport = capturing_transport(
                    lambda: json_response(
                        test_case["status"], test_case["response_body"]
                    ),
                    requests,
                )
                with self.assertRaises(ModelConfigError) as ctx:
                    call_system_one(connection, test_case["body"], transport=transport)
                self.assertEqual(ctx.exception.code, test_case["expected_code"])

    # ------------------------------------------------------------------
    # High-level calls with injected transports
    # ------------------------------------------------------------------

    def test_call_model_returns_canonical_response_and_sends_prepared_request(self) -> None:
        response_case = FIXTURE["responses"][0]
        connection = resolve_connection_from_config(response_case["config"])
        request = parse_chat_request(FIXTURE["requests"]["basic"])
        expected = prepare_chat_request(connection, request, stream=False)
        requests: List[HttpRequest] = []
        transport = capturing_transport(
            lambda: json_response(200, response_case["body"]), requests
        )
        response = call_model(connection, request, transport=transport)
        self.assertEqual(len(requests), 1)
        self.assertEqual(requests[0].url, expected.url)
        self.assertEqual(dict(requests[0].headers), dict(expected.headers))
        self.assertEqual(requests[0].body, expected.body)
        actual = chat_response_to_json(response)
        self.assertEqual(actual["raw"], response_case["body"])
        actual.pop("raw")
        self.assertEqual(actual, response_case["expected"])

    def test_call_model_consumes_forced_upstream_streams(self) -> None:
        stream_by_name = {
            case["name"]: case for case in FIXTURE["streams"]
        }
        pairs = [
            ("openai_codex_basic", "openai_responses_sse", "openai_responses"),
            ("google_ai_studio_basic", "gemini_sse", "gemini_generate_content"),
            (
                "google_gemini_interactions_basic",
                "gemini_interactions_sse",
                "gemini_interactions",
            ),
            ("kiro_basic", "kiro_eventstream", "kiro_codewhisperer"),
        ]
        for prepare_name, stream_name, api_style in pairs:
            with self.subTest(case=prepare_name):
                prepare_case = next(
                    case for case in FIXTURE["prepare"] if case["name"] == prepare_name
                )
                stream_case = stream_by_name[stream_name]
                connection = resolve_connection_from_config(prepare_case["config"])
                request = parse_chat_request(prepare_case["request"])
                prepared = prepare_chat_request(connection, request, stream=False)
                self.assertTrue(prepared.upstream_stream)
                self.assertEqual(prepared.api_style, api_style)
                requests: List[HttpRequest] = []
                chunks = fixture_chunks(stream_case)
                transport = capturing_transport(
                    lambda: chunked_response(chunks), requests
                )
                response = call_model(connection, request, transport=transport)
                self.assertIsNone(response.raw)
                decoder = create_chat_stream_decoder(connection, prepared.model)
                expected_events = []
                for chunk in chunks:
                    expected_events.extend(decoder.push(chunk))
                expected_events.extend(decoder.finish())
                done_event = expected_events[-1]
                self.assertIsInstance(done_event, DoneEvent)
                self.assertEqual(
                    chat_response_to_json(response),
                    stream_event_to_json(done_event)["response"],
                )

    def test_stream_model_yields_same_events_as_decoder(self) -> None:
        for stream_case in FIXTURE["streams"]:
            with self.subTest(case=stream_case["name"]):
                connection = resolve_connection_from_config(stream_case["config"])
                request = parse_chat_request(FIXTURE["requests"]["basic"])
                requests: List[HttpRequest] = []
                chunks = fixture_chunks(stream_case)
                transport = capturing_transport(
                    lambda: chunked_response(chunks), requests
                )
                events = list(stream_model(connection, request, transport=transport))
                self.assertEqual(len(requests), 1)
                self.assertEqual(
                    [stream_event_to_json(event) for event in events],
                    stream_case["expected_events"],
                )

    def test_stream_model_sends_stream_true_and_emits_events(self) -> None:
        stream_case = FIXTURE["streams"][0]
        connection = resolve_connection_from_config(stream_case["config"])
        request = parse_chat_request(FIXTURE["requests"]["basic"])
        prepared = prepare_chat_request(connection, request, stream=True)
        requests: List[HttpRequest] = []
        chunks = fixture_chunks(stream_case)
        transport = capturing_transport(lambda: chunked_response(chunks), requests)
        events = list(stream_model(connection, request, transport=transport))
        self.assertEqual(requests[0].body, prepared.body)
        self.assertEqual(lower_keys(requests[0].headers)["accept"], "text/event-stream")
        self.assertEqual(
            [stream_event_to_json(event) for event in events],
            stream_case["expected_events"],
        )

    def test_non_2xx_responses_raise_http_error_with_upstream_detail(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "anthropic",
                "api_key": "sk-ant-test",
                "model": "claude-sonnet-4-5",
            }
        )
        request = parse_chat_request(FIXTURE["requests"]["basic"])
        error_body = {
            "type": "error",
            "error": {"type": "invalid_request_error", "message": "Bad things"},
        }
        transport = capturing_transport(
            lambda: json_response(400, error_body), []
        )
        with self.assertRaises(ModelConfigError) as ctx:
            call_model(connection, request, transport=transport)
        self.assertEqual(ctx.exception.code, "HTTP_ERROR")
        self.assertIn("HTTP 400", ctx.exception.message)
        self.assertIn("Bad things", ctx.exception.message)

        with self.assertRaises(ModelConfigError) as stream_ctx:
            list(stream_model(connection, request, transport=transport))
        self.assertEqual(stream_ctx.exception.code, "HTTP_ERROR")

    def test_transport_failures_and_invalid_json_map_to_stable_codes(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "anthropic",
                "api_key": "sk-ant-test",
                "model": "claude-sonnet-4-5",
            }
        )
        request = parse_chat_request(FIXTURE["requests"]["basic"])

        def failing_transport(_request: HttpRequest) -> HttpResponse:
            raise RuntimeError("connection reset")

        with self.assertRaises(ModelConfigError) as ctx:
            call_model(connection, request, transport=failing_transport)
        self.assertEqual(ctx.exception.code, "HTTP_ERROR")
        self.assertIn("connection reset", ctx.exception.message)

        bad_json = capturing_transport(lambda: json_response(200, "{not json"), [])
        with self.assertRaises(ModelConfigError) as json_ctx:
            call_model(connection, request, transport=bad_json)
        self.assertEqual(json_ctx.exception.code, "INVALID_RESPONSE")

        with self.assertRaises(ModelConfigError) as parse_ctx:
            parse_chat_response(connection, "not json")
        self.assertEqual(parse_ctx.exception.code, "INVALID_RESPONSE")

    # ------------------------------------------------------------------
    # Validation and error handling
    # ------------------------------------------------------------------

    def test_missing_model_invalid_requests_and_style_mismatches(self) -> None:
        connection = resolve_connection_from_config(
            {"provider": "anthropic", "api_key": "sk-ant-test"}
        )
        self.assertIsNone(connection.model)
        request = parse_chat_request(FIXTURE["requests"]["basic"])
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(connection, request)
        self.assertEqual(ctx.exception.code, "MISSING_MODEL")

        with self.assertRaises(ModelConfigError) as ctx:
            parse_chat_request('{"messages": []}')
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        with self.assertRaises(ModelConfigError) as ctx:
            parse_chat_request(
                {"messages": [{"role": "user", "content": [{"type": "nope"}]}]}
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        with self.assertRaises(ModelConfigError) as ctx:
            parse_chat_request(
                {
                    "messages": [{"role": "user", "content": "hi"}],
                    "tool_choice": "sometimes",
                }
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        with_model = resolve_connection_from_config(
            {
                "provider": "anthropic",
                "api_key": "sk-ant-test",
                "model": "claude-sonnet-4-5",
            }
        )
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(
                with_model,
                ChatRequest(
                    messages=(ChatMessage(role="user", content=(TextBlock(text=3),)),)
                ),
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        system_one = resolve_connection_from_config(
            {"provider": "typesafe", "api_key": "ts-key", "model": "jev-latest"}
        )
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(system_one, request)
        self.assertEqual(ctx.exception.code, "UNSUPPORTED_API_STYLE")

        with self.assertRaises(ModelConfigError) as ctx:
            create_chat_stream_decoder(system_one)
        self.assertEqual(ctx.exception.code, "UNSUPPORTED_API_STYLE")

        with self.assertRaises(ModelConfigError) as ctx:
            call_system_one(with_model, {"model": "claude-sonnet-4-5", "query": "x"})
        self.assertEqual(ctx.exception.code, "UNSUPPORTED_API_STYLE")

    def test_native_request_validation_rejects_malformed_values(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "anthropic",
                "api_key": "sk-ant-test",
                "model": "claude-sonnet-4-5",
            }
        )
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(connection, {"messages": []})
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(
                connection,
                ChatRequest(
                    messages=(ChatMessage(role="user", content="hi"),),
                    max_tokens=0,
                ),
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

    def test_systemone_request_validation_covers_bad_bodies_and_model_selection(self) -> None:
        connection = resolve_connection_from_config(
            {"provider": "typesafe", "api_key": "ts-key", "model": "jev-latest"}
        )
        for body in ("not-json", [], {"model": 5}):
            with self.subTest(body=body):
                with self.assertRaises(ModelConfigError) as ctx:
                    call_system_one(connection, body)
                self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        requests: List[HttpRequest] = []
        transport = capturing_transport(
            lambda: json_response(200, {"ok": True}), requests
        )
        result = call_system_one(
            connection, json.dumps({"query": "hello"}), transport=transport
        )
        self.assertEqual(result, {"ok": True})
        self.assertEqual(
            json.loads(requests[0].body), {"query": "hello", "model": "jev-latest"}
        )

        no_model = resolve_connection_from_config(
            {"provider": "typesafe", "api_key": "ts-key"}
        )
        with self.assertRaises(ModelConfigError) as ctx:
            call_system_one(no_model, {"query": "hello"})
        self.assertEqual(ctx.exception.code, "MISSING_MODEL")

        from_body = call_system_one(
            no_model, {"model": "jev-latest", "query": "hello"}, transport=transport
        )
        self.assertEqual(from_body, {"ok": True})

    # ------------------------------------------------------------------
    # Protocol edge cases
    # ------------------------------------------------------------------

    def test_chat_completions_cloudflare_host_uses_empty_string_content(self) -> None:
        cloudflare = resolve_connection_from_config(
            {
                "provider": "cloudflare",
                "api_key": "cf-key",
                "model": "@cf/meta/llama-3.1-8b-instruct",
                "params": {"account_id": "0123456789abcdef0123456789abcdef"},
            }
        )
        request = parse_chat_request(
            {
                "messages": [
                    {"role": "user", "content": "Weather?"},
                    {
                        "role": "assistant",
                        "content": [
                            {
                                "type": "tool_use",
                                "id": "toolu_1",
                                "name": "get_weather",
                                "input": {"city": "Paris"},
                            }
                        ],
                    },
                ]
            }
        )
        cloudflare_prepared = prepare_chat_request(cloudflare, request)
        cloudflare_messages = cloudflare_prepared.body_json["messages"]
        self.assertEqual(cloudflare_messages[1]["role"], "assistant")
        self.assertEqual(cloudflare_messages[1]["content"], "")

        non_cloudflare = dataclasses.replace(
            cloudflare,
            endpoint=dataclasses.replace(
                cloudflare.endpoint, base_url="https://example.com"
            ),
        )
        other_prepared = prepare_chat_request(non_cloudflare, request)
        other_messages = other_prepared.body_json["messages"]
        self.assertEqual(other_messages[1]["role"], "assistant")
        self.assertIsNone(other_messages[1]["content"])

    def test_chat_completions_reasoning_content_obeys_expose_reasoning(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "cloudflare",
                "api_key": "cf-key",
                "model": "@cf/meta/llama-3.1-8b-instruct",
                "params": {"account_id": "0123456789abcdef0123456789abcdef"},
            }
        )
        body = {
            "id": "chatcmpl-x",
            "model": "@cf/meta/llama-3.1-8b-instruct",
            "choices": [
                {
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": "Answer",
                        "reasoning_content": "Hidden thoughts",
                        "tool_calls": [
                            {
                                "id": "call_1",
                                "type": "function",
                                "function": {
                                    "name": "get_weather",
                                    "arguments": '{"city":"Paris"}',
                                },
                            }
                        ],
                    },
                    "finish_reason": "tool_calls",
                }
            ],
            "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7},
        }
        hidden = chat_response_to_json(parse_chat_response(connection, body))
        self.assertEqual(
            hidden["content"],
            [
                {"type": "text", "text": "Answer"},
                {
                    "type": "tool_use",
                    "id": "call_1",
                    "name": "get_weather",
                    "input": {"city": "Paris"},
                },
            ],
        )
        self.assertEqual(hidden["stop_reason"], "tool_use")
        exposed_connection = dataclasses.replace(connection, expose_reasoning=True)
        exposed = chat_response_to_json(
            parse_chat_response(exposed_connection, body)
        )
        self.assertEqual(
            exposed["content"],
            [
                {"type": "thinking", "thinking": "Hidden thoughts"},
                {"type": "text", "text": "Answer"},
                {
                    "type": "tool_use",
                    "id": "call_1",
                    "name": "get_weather",
                    "input": {"city": "Paris"},
                },
            ],
        )

    def test_chat_completions_tool_choice_and_reasoning_effort_defaults(self) -> None:
        connection = resolve_connection_from_config(
            {"provider": "openai", "api_key": "sk-openai-test", "model": "gpt-5.1"}
        )
        chat_connection = dataclasses.replace(
            resolve_connection_from_config(
                {
                    "provider": "cloudflare",
                    "api_key": "cf-key",
                    "model": "@cf/meta/llama-3.1-8b-instruct",
                    "params": {"account_id": "0123456789abcdef0123456789abcdef"},
                }
            ),
            default_reasoning_effort="low",
        )
        request = parse_chat_request(
            {
                "messages": [{"role": "user", "content": "Hi"}],
                "tools": [{"name": "ping"}],
                "tool_choice": {"type": "tool", "name": "ping"},
            }
        )
        prepared = prepare_chat_request(chat_connection, request)
        body = prepared.body_json
        self.assertEqual(
            body["tool_choice"], {"type": "function", "function": {"name": "ping"}}
        )
        self.assertEqual(body["reasoning_effort"], "low")
        self.assertEqual(
            body["tools"],
            [
                {
                    "type": "function",
                    "function": {
                        "name": "ping",
                        "parameters": {"type": "object", "properties": {}},
                    },
                }
            ],
        )
        self.assertEqual(
            prepare_chat_request(
                connection, parse_chat_request(FIXTURE["requests"]["basic"])
            ).api_style,
            "openai_responses",
        )
        auto_prepared = prepare_chat_request(
            chat_connection,
            parse_chat_request(
                {
                    "messages": [{"role": "user", "content": "Hi"}],
                    "tool_choice": "required",
                }
            ),
        )
        self.assertEqual(auto_prepared.body_json["tool_choice"], "required")

    def test_gemini_model_override_recomputes_url_and_rejects_unsafe_models(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "google_ai_studio",
                "api_key": "gemini-key",
                "model": "gemini-2.5-flash",
            }
        )
        request = parse_chat_request(FIXTURE["requests"]["basic"])
        prepared = prepare_chat_request(
            connection,
            dataclasses.replace(request, model="gemini-2.0-flash"),
            stream=False,
        )
        self.assertEqual(
            prepared.url,
            "https://generativelanguage.googleapis.com/v1beta/models/"
            "gemini-2.0-flash:streamGenerateContent?alt=sse",
        )
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(
                connection, dataclasses.replace(request, model="bad/model")
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

    def test_gemini_skips_url_only_images_and_sanitizes_schema(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "google_ai_studio",
                "api_key": "gemini-key",
                "model": "gemini-2.5-flash",
            }
        )
        request = parse_chat_request(
            {
                "messages": [
                    {
                        "role": "user",
                        "content": [
                            {"type": "text", "text": "Describe"},
                            {
                                "type": "image",
                                "url": "https://example.com/cat.png",
                            },
                        ],
                    }
                ],
                "tools": [
                    {
                        "name": "pick",
                        "input_schema": {
                            "type": "object",
                            "properties": {
                                "choice": {
                                    "type": "string",
                                    "enum": ["a", "b"],
                                    "default": "a",
                                },
                                "count": {
                                    "type": "integer",
                                    "exclusiveMinimum": 0,
                                    "exclusiveMaximum": 10,
                                },
                                "kind": {"const": "fixed"},
                                "nested": {
                                    "type": "object",
                                    "properties": {"flag": {"type": "boolean"}},
                                    "additionalProperties": False,
                                },
                            },
                            "required": ["choice"],
                            "additionalProperties": False,
                            "$schema": "https://json-schema.org/draft/2020-12/schema",
                        },
                    }
                ],
                "tool_choice": {"type": "tool", "name": "pick"},
            }
        )
        prepared = prepare_chat_request(connection, request)
        body = prepared.body_json
        self.assertEqual(
            body["contents"],
            [{"role": "user", "parts": [{"text": "Describe"}]}],
        )
        parameters = body["tools"][0]["functionDeclarations"][0]["parameters"]
        self.assertEqual(
            parameters,
            {
                "type": "object",
                "properties": {
                    "choice": {
                        "type": "string",
                        "enum": ["a", "b"],
                        "default": "a",
                    },
                    "count": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 9,
                    },
                    "kind": {"enum": ["fixed"]},
                    "nested": {
                        "type": "object",
                        "properties": {"flag": {"type": "boolean"}},
                    },
                },
                "required": ["choice"],
            },
        )
        self.assertEqual(
            body["toolConfig"],
            {
                "functionCallingConfig": {
                    "mode": "ANY",
                    "allowedFunctionNames": ["pick"],
                }
            },
        )

    def test_gemini_blocked_prompt_feedback_maps_to_content_filter(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "google_ai_studio",
                "api_key": "gemini-key",
                "model": "gemini-2.5-flash",
            }
        )
        response = parse_chat_response(
            connection,
            {
                "responseId": "resp_block",
                "modelVersion": "gemini-2.5-flash",
                "candidates": [],
                "promptFeedback": {"blockReason": "SAFETY"},
            },
        )
        self.assertEqual(response.stop_reason, "content_filter")
        self.assertEqual(response.content, ())

    def test_interactions_skips_images_and_ignores_tool_choice_and_stop(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "google_gemini_interactions",
                "api_key": "gemini-interactions-key",
                "model": "gemini-2.5-flash",
            }
        )
        request = parse_chat_request(
            {
                "messages": [
                    {
                        "role": "user",
                        "content": [
                            {"type": "text", "text": "Look"},
                            {"type": "image", "url": "https://example.com/cat.png"},
                        ],
                    }
                ],
                "stop": ["STOP"],
                "tool_choice": "none",
                "tools": [{"name": "ping", "description": "Ping"}],
            }
        )
        prepared = prepare_chat_request(connection, request)
        body = prepared.body_json
        self.assertEqual(
            body["input"],
            [{"type": "user_input", "content": [{"type": "text", "text": "Look"}]}],
        )
        self.assertNotIn("stop", body)
        self.assertNotIn("tool_choice", body)
        self.assertEqual(
            body["tools"],
            [
                {
                    "type": "function",
                    "name": "ping",
                    "description": "Ping",
                    "parameters": {"type": "object"},
                }
            ],
        )

    def test_responses_reasoning_visibility_incomplete_status_and_tool_args(self) -> None:
        connection = resolve_connection_from_config(
            {"provider": "openai", "api_key": "sk-openai-test", "model": "gpt-5.1"}
        )
        body = {
            "id": "resp_x",
            "model": "gpt-5.1",
            "status": "incomplete",
            "incomplete_details": {"reason": "content_filter"},
            "output": [
                {
                    "type": "reasoning",
                    "summary": [{"type": "summary_text", "text": "Plan"}],
                    "encrypted_content": "enc_x",
                },
                {
                    "type": "message",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": "Partial"}],
                },
                {
                    "type": "function_call",
                    "call_id": "call_x",
                    "name": "get_weather",
                    "arguments": '{"city":"Paris"}',
                },
            ],
            "usage": {
                "input_tokens": 10,
                "output_tokens": 5,
                "total_tokens": 15,
                "input_tokens_details": {"cached_tokens": 2},
                "output_tokens_details": {"reasoning_tokens": 3},
            },
        }
        hidden_connection = dataclasses.replace(connection, expose_reasoning=False)
        hidden = chat_response_to_json(parse_chat_response(hidden_connection, body))
        self.assertEqual(hidden["stop_reason"], "content_filter")
        self.assertEqual(
            hidden["content"],
            [
                {"type": "text", "text": "Partial"},
                {
                    "type": "tool_use",
                    "id": "call_x",
                    "name": "get_weather",
                    "input": {"city": "Paris"},
                },
            ],
        )
        self.assertEqual(
            hidden["usage"],
            {
                "input_tokens": 10,
                "output_tokens": 5,
                "total_tokens": 15,
                "cache_read_input_tokens": 2,
                "reasoning_tokens": 3,
            },
        )
        exposed_connection = dataclasses.replace(connection, expose_reasoning=True)
        exposed = chat_response_to_json(parse_chat_response(exposed_connection, body))
        self.assertEqual(
            exposed["content"][0],
            {"type": "thinking", "thinking": "Plan", "signature": "enc_x"},
        )
        bad_args = {
            "id": "resp_bad",
            "model": "gpt-5.1",
            "status": "completed",
            "output": [
                {
                    "type": "function_call",
                    "call_id": "c",
                    "name": "f",
                    "arguments": "not-json",
                }
            ],
        }
        with self.assertRaises(ModelConfigError) as ctx:
            parse_chat_response(connection, bad_args)
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")

    def test_anthropic_errors_and_default_max_tokens(self) -> None:
        connection = resolve_connection_from_config(
            {
                "provider": "anthropic",
                "api_key": "sk-ant-test",
                "model": "claude-sonnet-4-5",
            }
        )
        prepared = prepare_chat_request(
            connection,
            parse_chat_request({"messages": [{"role": "user", "content": "Hi"}]}),
        )
        self.assertEqual(prepared.body_json["max_tokens"], 1024)
        with self.assertRaises(ModelConfigError) as ctx:
            parse_chat_response(
                connection,
                {
                    "type": "error",
                    "error": {"type": "overloaded_error", "message": "Overloaded"},
                },
            )
        self.assertEqual(ctx.exception.code, "HTTP_ERROR")
        self.assertIn("Overloaded", ctx.exception.message)

    def test_kiro_validation_image_placeholders_and_stream_corruption(self) -> None:
        connection = resolve_connection_from_config(
            {"provider": "kiro", "api_key": "kiro-token", "model": "claude-sonnet-4-5"}
        )
        with self.assertRaises(ModelConfigError) as ctx:
            prepare_chat_request(
                connection,
                parse_chat_request(
                    {"messages": [{"role": "assistant", "content": "Hello"}]}
                ),
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

        prepared = prepare_chat_request(
            connection,
            parse_chat_request(
                {
                    "messages": [
                        {
                            "role": "user",
                            "content": [
                                {"type": "text", "text": "See this"},
                                {
                                    "type": "image",
                                    "url": "https://example.com/cat.png",
                                },
                            ],
                        }
                    ]
                }
            ),
        )
        state = prepared.body_json["conversationState"]
        content = state["currentMessage"]["userInputMessage"]["content"]
        self.assertRegex(
            content, r"\[image: https://example\.com/cat\.png\]"
        )

        stream_case = next(
            case
            for case in FIXTURE["streams"]
            if case["name"] == "kiro_eventstream"
        )
        chunks = fixture_chunks(stream_case)
        first_frame = chunks[0]
        corrupted = bytearray(first_frame)
        corrupted[-1] ^= 0xFF
        with self.assertRaises(ModelConfigError) as ctx:
            collect_decoder_events(stream_case["config"], [bytes(corrupted)])
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")

        with self.assertRaises(ModelConfigError) as ctx:
            collect_decoder_events(
                stream_case["config"], [first_frame[: len(first_frame) - 3]]
            )
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")

    def test_from_config_helpers(self) -> None:
        response_case = FIXTURE["responses"][0]
        requests: List[HttpRequest] = []
        transport = capturing_transport(
            lambda: json_response(200, response_case["body"]), requests
        )
        response = call_model_from_config(
            response_case["config"], FIXTURE["requests"]["basic"], transport=transport
        )
        actual = chat_response_to_json(response)
        actual.pop("raw")
        self.assertEqual(actual, response_case["expected"])
        self.assertEqual(len(requests), 1)

        stream_case = FIXTURE["streams"][0]
        stream_requests: List[HttpRequest] = []
        chunks = fixture_chunks(stream_case)
        stream_transport = capturing_transport(
            lambda: chunked_response(chunks), stream_requests
        )
        events = list(
            stream_model_from_config(
                stream_case["config"],
                FIXTURE["requests"]["basic"],
                transport=stream_transport,
            )
        )
        self.assertEqual(
            [stream_event_to_json(event) for event in events],
            stream_case["expected_events"],
        )

        system_case = FIXTURE["systemone"][0]
        system_requests: List[HttpRequest] = []
        system_transport = capturing_transport(
            lambda: json_response(system_case["status"], system_case["response_body"]),
            system_requests,
        )
        result = call_system_one_from_config(
            system_case["config"], system_case["body"], transport=system_transport
        )
        self.assertEqual(result, system_case["expected"]["result"])

    def test_http_response_text_decodes_split_utf8_chunks(self) -> None:
        payload = "你好，世界 🌍".encode("utf-8")
        response = HttpResponse(200, chunks=[payload[0:1], payload[1:4], payload[4:]])
        self.assertEqual(response.text(), "你好，世界 🌍")


if __name__ == "__main__":
    unittest.main()

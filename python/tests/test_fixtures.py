"""Cross-language parity tests driven by testdata/cases.json."""

from __future__ import annotations

import json
import unittest
from pathlib import Path
from typing import Any, Dict

from routerplus import (
    ModelConfigError,
    ResolveOptions,
    list_models,
    parse_models_response,
    resolve_connection,
)

CASES_PATH = Path(__file__).resolve().parents[2] / "testdata" / "cases.json"
CASES: Dict[str, Any] = json.loads(CASES_PATH.read_text(encoding="utf-8"))


def options_from_raw(raw: Dict[str, Any]) -> ResolveOptions:
    return ResolveOptions(
        provider=raw["provider"],
        api_key=raw["apiKey"],
        endpoint=raw.get("endpoint"),
        model=raw.get("model"),
        params=raw.get("params"),
        extra_headers=raw.get("extraHeaders"),
    )


class ConnectionFixtures(unittest.TestCase):
    def test_connections(self) -> None:
        for case in CASES["connections"]:
            with self.subTest(case=case["name"]):
                conn = resolve_connection(options_from_raw(case["options"]))
                e = case["expect"]
                self.assertEqual(conn.provider_id, e["providerId"])
                self.assertEqual(conn.endpoint_id, e["endpointId"])
                self.assertEqual(conn.auth_type, e["authType"])
                self.assertEqual(conn.api_style, e["apiStyle"])
                self.assertEqual(conn.protocol, e["protocol"])
                self.assertEqual(conn.systemone_wire, e["systemoneWire"])
                self.assertEqual(conn.base_url, e["baseUrl"])
                self.assertEqual(conn.messages_path, e["messagesPath"])
                self.assertEqual(conn.url, e["url"])
                self.assertEqual(dict(conn.headers), e["headers"])
                self.assertEqual(list(conn.example_models), e["exampleModels"])
                self.assertEqual(conn.expose_reasoning, e["exposeReasoning"])
                self.assertEqual(conn.default_reasoning_effort, e["defaultReasoningEffort"])
                self.assertEqual(
                    conn.inject_missing_thinking_placeholder,
                    e["injectMissingThinkingPlaceholder"],
                )
                self.assertEqual(list(conn.server_tools), e["serverTools"])

                expected_md = e["modelDiscovery"]
                if expected_md is None:
                    self.assertIsNone(conn.model_discovery)
                else:
                    md = conn.model_discovery
                    self.assertIsNotNone(md)
                    assert md is not None
                    self.assertEqual(md.url, expected_md["url"])
                    self.assertEqual(dict(md.headers), expected_md["headers"])
                    self.assertEqual(md.envelope, expected_md["envelope"])
                    self.assertEqual(md.cache_ttl_hours, expected_md["cacheTtlHours"])
                    self.assertEqual(list(md.example_models), expected_md["exampleModels"])

    def test_errors(self) -> None:
        for case in CASES["errors"]:
            with self.subTest(case=case["name"]):
                with self.assertRaises(ModelConfigError) as ctx:
                    resolve_connection(options_from_raw(case["options"]))
                self.assertEqual(ctx.exception.code, case["code"])

    def test_model_responses(self) -> None:
        for case in CASES["modelResponses"]:
            with self.subTest(case=case["name"]):
                if case.get("errorCode"):
                    with self.assertRaises(ModelConfigError) as ctx:
                        parse_models_response(case["body"], case["envelope"])
                    self.assertEqual(ctx.exception.code, case["errorCode"])
                else:
                    models = parse_models_response(case["body"], case["envelope"])
                    self.assertEqual(
                        [(m.id, m.display_name) for m in models],
                        [(x["id"], x["displayName"]) for x in case["expect"]],
                    )

    def test_model_discovery_unavailable(self) -> None:
        for case in CASES["modelDiscoveryUnavailable"]:
            with self.subTest(provider=case["provider"]):
                calls = []

                def never_fetch(url: str, init: Any = None) -> Any:
                    calls.append(url)
                    raise AssertionError("fetch must not be called")

                options = ResolveOptions(
                    provider=case["provider"],
                    api_key=case["apiKey"],
                    endpoint=case["endpoint"],
                )
                with self.assertRaises(ModelConfigError) as ctx:
                    list_models(options, fetch_impl=never_fetch)
                self.assertEqual(ctx.exception.code, "MODEL_DISCOVERY_UNAVAILABLE")
                self.assertEqual(calls, [])


if __name__ == "__main__":
    unittest.main()

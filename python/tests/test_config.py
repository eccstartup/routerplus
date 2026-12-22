"""Cross-language parity tests for the shared configuration format."""

from __future__ import annotations

import json
import unittest
from pathlib import Path
from typing import Any, Dict, List

from routerplus import (
    ConnectionConfig,
    FetchResponse,
    ModelConfigError,
    Provider,
    list_models_from_config,
    parse_connection_config,
    parse_provider_catalog,
    parse_provider_config,
    providers,
    resolve_connection_from_config,
)

ROOT = Path(__file__).resolve().parents[2]
FIXTURE: Dict[str, Any] = json.loads(
    (ROOT / "testdata" / "config-cases.json").read_text(encoding="utf-8")
)


def localized_to_dict(text: Any) -> Any:
    return None if text is None else text.to_json()


class ConfigFixtureTests(unittest.TestCase):
    def assert_error(self, code: str, fn: Any, label: str) -> None:
        with self.assertRaises(ModelConfigError, msg=label) as ctx:
            fn()
        self.assertEqual(ctx.exception.code, code, label)

    def assert_connection(self, conn: Any, expected: Dict[str, Any], label: str) -> None:
        self.assertEqual(conn.provider_id, expected["providerId"], label)
        self.assertEqual(conn.endpoint_id, expected["endpointId"], label)
        if "family" in expected:
            self.assertEqual(conn.family, expected["family"], label)
        if "transport" in expected:
            self.assertEqual(conn.transport, expected["transport"], label)
        if "path" in expected:
            self.assertEqual(conn.path, expected["path"], label)
        self.assertEqual(conn.auth_type, expected["authType"], label)
        self.assertEqual(conn.api_style, expected["apiStyle"], label)
        self.assertEqual(conn.protocol, expected["protocol"], label)
        self.assertEqual(conn.systemone_wire, expected["systemoneWire"], label)
        self.assertEqual(conn.url, expected["url"], label)
        self.assertEqual(dict(conn.headers), expected["headers"], label)
        self.assertEqual(list(conn.example_models), expected["exampleModels"], label)
        md_expected = expected["modelDiscovery"]
        if md_expected is None:
            self.assertIsNone(conn.model_discovery, label)
        else:
            md = conn.model_discovery
            self.assertIsNotNone(md, label)
            self.assertEqual(md.url, md_expected["url"], label)
            self.assertEqual(dict(md.headers), md_expected["headers"], label)
            self.assertEqual(md.envelope, md_expected["envelope"], label)
            self.assertEqual(md.cache_ttl_hours, md_expected["cacheTtlHours"], label)
            self.assertEqual(list(md.example_models), md_expected["exampleModels"], label)

    def test_shared_catalog_file_parses(self) -> None:
        raw = (ROOT / "catalog" / "providers.json").read_text(encoding="utf-8")
        catalog = parse_provider_catalog(raw)
        self.assertEqual(len(catalog), 48)
        self.assertEqual(sum(len(p.endpoints) for p in catalog), 331)
        self.assertEqual(catalog[0].id, "aiberm")
        self.assertEqual([p.id for p in catalog], [p.id for p in providers()])

    def test_provider_configs_decode_defaults_and_localized_fallbacks(self) -> None:
        for name, raw in FIXTURE["providerConfigs"].items():
            expected = FIXTURE["providerExpectations"][name]
            parsed = parse_provider_config(raw)
            from_string = parse_provider_config(json.dumps(raw))
            self.assertEqual(parsed, from_string, "provider %s: dict vs json" % name)
            self.assertEqual(parsed.display_name.to_json(), expected["displayName"], name)
            self.assertEqual(
                localized_to_dict(parsed.description), expected["description"], name
            )
            self.assertEqual(parsed.compatibility, expected["compatibility"], name)
            self.assertEqual(parsed.category, expected["category"], name)
            self.assertEqual(
                {
                    "type": parsed.auth.type,
                    "headerName": parsed.auth.header_name,
                    "headerFormat": parsed.auth.header_format,
                },
                expected["auth"],
                name,
            )
            md = parsed.model_discovery
            self.assertEqual(
                {
                    "enabled": md.enabled,
                    "path": md.path,
                    "url": md.url,
                    "cacheTtlHours": md.cache_ttl_hours,
                    "exampleModels": list(md.example_models),
                    "envelope": md.envelope,
                },
                expected["modelDiscovery"],
                name,
            )
            balance_expected = expected["balanceDiscovery"]
            if balance_expected is None:
                self.assertIsNone(parsed.balance_discovery, name)
            else:
                balance = parsed.balance_discovery
                self.assertIsNotNone(balance, name)
                assert balance is not None
                self.assertEqual(
                    {
                        "enabled": balance.enabled,
                        "url": balance.url,
                        "method": balance.method,
                        "parser": balance.parser,
                        "cacheTtlMinutes": balance.cache_ttl_minutes,
                        "json": None
                        if balance.json is None
                        else {
                            "remaining": balance.json.remaining,
                            "used": balance.json.used,
                            "available": balance.json.available,
                            "divisor": balance.json.divisor,
                            "unit": balance.json.unit,
                            "lowBelow": balance.json.low_below,
                        },
                    },
                    balance_expected,
                    name,
                )
            if "apiKeyUrl" in expected:
                self.assertEqual(parsed.api_key_url, expected["apiKeyUrl"], name)
            if "compatibilityNotes" in expected:
                self.assertEqual(
                    localized_to_dict(parsed.compatibility_notes),
                    expected["compatibilityNotes"],
                    name,
                )
            if "exposeReasoning" in expected:
                self.assertEqual(parsed.expose_reasoning, expected["exposeReasoning"], name)
                self.assertEqual(
                    parsed.default_reasoning_effort,
                    expected["defaultReasoningEffort"],
                    name,
                )
                self.assertEqual(
                    parsed.inject_missing_thinking_placeholder,
                    expected["injectMissingThinkingPlaceholder"],
                    name,
                )
                self.assertEqual(list(parsed.server_tools), expected["serverTools"], name)
                self.assertEqual(
                    list(parsed.forward_headers), expected["forwardHeaders"], name
                )
            if "endpointDefaults" in expected:
                self.assertEqual(len(parsed.endpoints), 1, name)
                endpoint = parsed.endpoints[0]
                defaults = expected["endpointDefaults"]
                self.assertEqual(endpoint.label.to_json(), defaults["label"], name)
                self.assertEqual(endpoint.protocol, defaults["protocol"], name)
                self.assertEqual(endpoint.systemone_wire, defaults["systemoneWire"], name)
                self.assertEqual(
                    localized_to_dict(endpoint.description),
                    defaults["description"],
                    name,
                )
                self.assertEqual(
                    list(endpoint.example_models), defaults["exampleModels"], name
                )
                self.assertEqual(dict(endpoint.headers), defaults["headers"], name)
            if "endpoints" in expected:
                self.assertEqual(len(parsed.endpoints), len(expected["endpoints"]), name)
                for actual, wanted in zip(parsed.endpoints, expected["endpoints"]):
                    self.assertEqual(actual.family, wanted["family"], name)
                    self.assertEqual(actual.transport, wanted["transport"], name)
                    self.assertEqual(actual.path, wanted["path"], name)
                    self.assertEqual(actual.messages_path, wanted["path"], name)
                    self.assertEqual(actual.protocol, wanted["protocol"], name)
                    self.assertEqual(actual.api_style, wanted["apiStyle"], name)
                    self.assertEqual(
                        None
                        if actual.auth is None
                        else {
                            "type": actual.auth.type,
                            "headerName": actual.auth.header_name,
                            "headerFormat": actual.auth.header_format,
                        },
                        wanted["auth"],
                        name,
                    )
                    self.assertEqual(actual.source_url, wanted["sourceUrl"], name)
                    self.assertEqual(actual.verified_at, wanted["verifiedAt"], name)
                    self.assertEqual(
                        list(actual.example_models), wanted["exampleModels"], name
                    )
                    self.assertEqual(dict(actual.headers), wanted["headers"], name)
            if "urlParams" in expected:
                self.assertEqual(
                    len(parsed.url_params), len(expected["urlParams"]), name
                )
                for actual, param in zip(parsed.url_params, expected["urlParams"]):
                    self.assertEqual(actual.id, param["id"], name)
                    self.assertEqual(actual.label.to_json(), param["label"], name)
                    self.assertEqual(
                        localized_to_dict(actual.placeholder),
                        param["placeholder"],
                        name,
                    )
                    self.assertEqual(actual.pattern, param["pattern"], name)

    def test_provider_catalog_fixture(self) -> None:
        doc = parse_provider_catalog(json.dumps(FIXTURE["providerCatalog"]))
        self.assertEqual([p.id for p in doc], ["minimal", "partial"])
        self.assertEqual(
            doc[1].display_name.to_json(),
            FIXTURE["providerExpectations"]["partial"]["displayName"],
        )
        array_form = parse_provider_catalog(list(FIXTURE["providerConfigs"].values()))
        self.assertEqual([p.id for p in array_form], ["minimal", "partial", "acme", "multifamily"])
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: parse_provider_catalog({"schema_version": True, "providers": []}),
            "boolean schema_version",
        )

    def test_invalid_provider_configs(self) -> None:
        for case in FIXTURE["invalidProviderConfigs"]:
            self.assert_error(
                case["code"],
                lambda case=case: parse_provider_config(case["config"]),
                case["name"],
            )
            self.assert_error(
                case["code"],
                lambda case=case: parse_provider_config(json.dumps(case["config"])),
                case["name"] + " (json)",
            )
        for raw in FIXTURE["invalidProviderJson"]:
            self.assert_error(
                "INVALID_PROVIDER",
                lambda raw=raw: parse_provider_config(raw),
                "invalid JSON %s" % raw,
            )

    def test_invalid_catalog_configs(self) -> None:
        for case in FIXTURE["invalidCatalogConfigs"]:
            self.assert_error(
                case["code"],
                lambda case=case: parse_provider_catalog(case["config"]),
                case["name"],
            )
            self.assert_error(
                case["code"],
                lambda case=case: parse_provider_catalog(json.dumps(case["config"])),
                case["name"] + " (json)",
            )
        for raw in FIXTURE["invalidCatalogJson"]:
            self.assert_error(
                "INVALID_PROVIDER",
                lambda raw=raw: parse_provider_catalog(raw),
                "invalid JSON %s" % raw,
            )

    def test_connection_configs(self) -> None:
        for case in FIXTURE["connectionConfigs"]:
            config = case["config"]
            expected = case["expect"]
            self.assert_connection(
                resolve_connection_from_config(config), expected, case["name"]
            )
            self.assert_connection(
                resolve_connection_from_config(json.dumps(config)),
                expected,
                case["name"] + " (json)",
            )
            parsed = parse_connection_config(config)
            self.assertIsInstance(parsed, ConnectionConfig)
            self.assertEqual(parsed.api_key, config["api_key"], case["name"])
            if isinstance(config["provider"], str):
                self.assertEqual(parsed.provider, config["provider"], case["name"])
            else:
                self.assertIsInstance(parsed.provider, Provider)
                assert isinstance(parsed.provider, Provider)
                self.assertEqual(
                    parsed.provider.id, config["provider"]["id"], case["name"]
                )
            self.assert_connection(
                resolve_connection_from_config(parsed),
                expected,
                case["name"] + " (parsed)",
            )

    def test_connection_errors(self) -> None:
        for case in FIXTURE["connectionErrors"]:
            config = case["config"]
            parsed = parse_connection_config(config)
            self.assert_error(
                case["code"],
                lambda parsed=parsed: resolve_connection_from_config(parsed),
                case["name"] + " (parsed)",
            )
            self.assert_error(
                case["code"],
                lambda config=config: resolve_connection_from_config(
                    json.dumps(config)
                ),
                case["name"] + " (json)",
            )
            self.assert_error(
                case["code"],
                lambda config=config: resolve_connection_from_config(config),
                case["name"] + " (dict)",
            )

    def test_invalid_connection_configs(self) -> None:
        for case in FIXTURE["invalidConnectionConfigs"]:
            self.assert_error(
                case["code"],
                lambda case=case: parse_connection_config(case["config"]),
                case["name"],
            )
            self.assert_error(
                case["code"],
                lambda case=case: resolve_connection_from_config(case["config"]),
                case["name"] + " (resolve)",
            )
        for raw in FIXTURE["invalidConnectionJson"]:
            self.assert_error(
                "INVALID_PROVIDER",
                lambda raw=raw: parse_connection_config(raw),
                "invalid JSON %s" % raw,
            )

    def test_list_models_from_config(self) -> None:
        ml = FIXTURE["modelList"]
        for label, config in (
            ("with model", ml["config"]),
            ("without model", ml["configWithoutModel"]),
        ):
            seen: List[Dict[str, Any]] = []

            def fake_fetch(url: str, init: Any = None) -> FetchResponse:
                seen.append({"url": url, "init": init})
                return FetchResponse(200, json.dumps(ml["response"]))

            models = list_models_from_config(config, fake_fetch)
            self.assertEqual(len(seen), 1, label)
            self.assertEqual(seen[0]["url"], ml["expectedUrl"], label)
            self.assertEqual(
                dict(seen[0]["init"]["headers"]), ml["expectedHeaders"], label
            )
            self.assertEqual([m.id for m in models], ml["expectedIds"], label)


if __name__ == "__main__":
    unittest.main()

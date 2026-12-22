from __future__ import annotations

import dataclasses
import unittest

from routerplus import (
    AUTH_TYPES,
    Auth,
    ModelConfigError,
    api_style_for,
    auth_header_value,
    default_models_path,
    fill_api_key,
    fill_model,
    find_models,
    get_provider,
    join_base_path,
    localized_text,
    normalize_provider_id,
    params_used,
    placeholders,
    provider_ids,
    providers,
    require_provider,
    resolve_models_envelope,
    resolve_template,
    validate_json_path,
    validate_provider,
)


class CatalogTests(unittest.TestCase):
    def test_catalog_contains_48_providers_and_331_endpoints(self) -> None:
        self.assertEqual(len(providers()), 48)
        self.assertEqual(sum(len(p.endpoints) for p in providers()), 331)
        self.assertEqual(len(set(provider_ids())), 48)
        self.assertEqual(provider_ids(), sorted(provider_ids()))
        self.assertEqual(providers()[0].id, "aiberm")

    def test_catalog_dataclasses_are_frozen(self) -> None:
        anthropic = require_provider("anthropic")
        with self.assertRaises(dataclasses.FrozenInstanceError):
            anthropic.id = "changed"  # type: ignore[misc]
        with self.assertRaises(TypeError):
            anthropic.required_headers["x"] = "y"  # type: ignore[index]
        with self.assertRaises(dataclasses.FrozenInstanceError):
            anthropic.endpoints[0].base_url = "x"  # type: ignore[misc]

    def test_provider_lookup_normalizes_case_and_hyphens(self) -> None:
        self.assertEqual(get_provider("deepseek").id, "deepseek")
        self.assertEqual(get_provider("GOOGLE-AI-STUDIO").id, "google_ai_studio")
        self.assertEqual(get_provider(" Openai_Codex ").id, "openai_codex")
        self.assertIsNone(get_provider("does-not-exist"))
        self.assertEqual(normalize_provider_id(" Fei-Shu "), "fei_shu")
        with self.assertRaises(ModelConfigError) as ctx:
            require_provider("does-not-exist")
        self.assertEqual(ctx.exception.code, "PROVIDER_NOT_FOUND")

    def test_localized_text_picks_language_with_english_default(self) -> None:
        openai = require_provider("openai")
        self.assertEqual(localized_text(openai.display_name), "OpenAI API")
        self.assertEqual(localized_text(openai.display_name, "zh"), "OpenAI 官方 API")
        self.assertEqual(localized_text(openai.display_name, "ja"), "OpenAI 公式 API")
        self.assertEqual(localized_text(openai.display_name, "zh-Hant"), "OpenAI 官方 API")

    def test_every_builtin_provider_passes_validation(self) -> None:
        for provider in providers():
            self.assertEqual(validate_provider(provider), [], "provider %s" % provider.id)

    def test_validate_provider_reports_broken_custom_providers(self) -> None:
        anthropic = require_provider("anthropic")
        broken = dataclasses.replace(anthropic, default_endpoint="missing_endpoint")
        self.assertTrue(any("default_endpoint" in p for p in validate_provider(broken)))

        openai = require_provider("openai")
        bad = dataclasses.replace(
            openai,
            auth=dataclasses.replace(openai.auth, type="gemini_api_key"),
            server_tools=("web_search", "web_search"),
        )
        problems = validate_provider(bad)
        self.assertTrue(any("server_tools" in p for p in problems))

    def test_find_models_searches_example_models(self) -> None:
        hits = find_models("gemini-2.5-flash")
        self.assertTrue(
            any(h.provider_id == "google_ai_studio" and h.model == "gemini-2.5-flash" for h in hits)
        )
        self.assertTrue(all("gemini-2.5-flash" in h.model.lower() for h in hits))

        jev = find_models("TYPESAFE/JEV-1.13")
        self.assertTrue(any(h.provider_id == "openrouter" and h.model == "typesafe/jev-1.13" for h in jev))
        self.assertGreater(len(find_models("")), 100)
        self.assertEqual(find_models("no-such-model-xyz"), [])

    def test_template_helpers(self) -> None:
        self.assertEqual(
            placeholders("https://x/accounts/{account_id}/ai/run/{model}"), ["account_id", "model"]
        )
        self.assertEqual(placeholders('{"a":1} {Account} {a-b} {'), [])
        self.assertEqual(placeholders("no braces"), [])
        self.assertEqual(placeholders("{a}{b}"), ["a", "b"])

        self.assertEqual(
            resolve_template("/accounts/{account_id}/run/{model}", {"account_id": "abc"}),
            "/accounts/abc/run/{model}",
        )
        self.assertEqual(resolve_template("{a}-{a}", {"a": "x"}), "x-x")
        self.assertEqual(
            fill_model("/run/@cf/cloudflare/{model}", "clef-flash"), "/run/@cf/cloudflare/clef-flash"
        )
        self.assertEqual(fill_api_key("Bearer {api_key}", "k1"), "Bearer k1")
        self.assertEqual(fill_api_key("no template", "k1"), "no template")

        self.assertEqual(
            join_base_path("https://api.example.com/", "/v1/messages"),
            "https://api.example.com/v1/messages",
        )
        self.assertEqual(
            join_base_path("https://api.example.com", "v1/messages"),
            "https://api.example.com/v1/messages",
        )
        self.assertEqual(join_base_path("https://api.example.com/", ""), "https://api.example.com/")

    def test_auth_header_formatting_and_api_style_mapping(self) -> None:
        self.assertEqual(auth_header_value(require_provider("anthropic").auth, "k"), "k")
        self.assertEqual(auth_header_value(require_provider("openai").auth, "k"), "Bearer k")
        self.assertEqual(len(AUTH_TYPES), 10)
        self.assertEqual(auth_header_value(Auth(type="header", header_name="x", header_format="token"), "k"), "Token k")
        self.assertEqual(auth_header_value(Auth(type="header", header_name="x", header_format="key"), "k"), "Key k")
        self.assertEqual(api_style_for("api_key"), "anthropic_messages")
        self.assertEqual(api_style_for("api_key", "systemone"), "systemone")
        self.assertEqual(api_style_for("openai_responses_api_key"), "openai_responses")
        self.assertEqual(api_style_for("openai_chat_completions_api_key"), "openai_chat_completions")
        self.assertEqual(api_style_for("gemini_api_key"), "gemini_generate_content")
        self.assertEqual(api_style_for("gemini_interactions_api_key"), "gemini_interactions")
        self.assertEqual(api_style_for("chatgpt_oauth"), "openai_responses")
        self.assertEqual(api_style_for("kiro_oauth"), "kiro_codewhisperer")
        self.assertEqual(api_style_for("bearer"), "other")
        self.assertEqual(api_style_for("api_key", "other", "openai_embeddings"), "openai_embeddings")
        self.assertEqual(default_models_path("gemini_api_key"), "/v1beta/models")
        self.assertEqual(default_models_path("gemini_interactions_api_key"), "/v1beta/models")
        self.assertEqual(default_models_path("api_key"), "/v1/models")
        self.assertEqual(resolve_models_envelope("gemini_api_key", None), "gemini")
        self.assertEqual(resolve_models_envelope("api_key", None), "openai")
        self.assertEqual(resolve_models_envelope("gemini_api_key", "openai"), "openai")

    def test_params_used_follows_declaration_order(self) -> None:
        cloudflare = require_provider("cloudflare")
        direct = next(e for e in cloudflare.endpoints if e.id == "direct")
        gateway = next(e for e in cloudflare.endpoints if e.id == "gateway")
        self.assertEqual(params_used(cloudflare, direct), ["account_id"])
        self.assertEqual(params_used(cloudflare, gateway), ["account_id", "gateway_id"])
        anthropic = require_provider("anthropic")
        self.assertEqual(params_used(anthropic, anthropic.endpoints[0]), [])

    def test_validate_json_path(self) -> None:
        self.assertIsNone(validate_json_path("$"))
        self.assertIsNone(validate_json_path("$.data.quota"))
        self.assertIsNone(validate_json_path("$.data.list[0].n"))
        for bad in ["data.quota", "$.", "$.a[", "$.a[x]", "$.a b", "$..a"]:
            self.assertIsNotNone(validate_json_path(bad), bad)

    def test_balance_discovery_metadata(self) -> None:
        deepseek = require_provider("deepseek")
        balance = deepseek.balance_discovery
        self.assertIsNotNone(balance)
        assert balance is not None
        self.assertTrue(balance.enabled)
        self.assertEqual(balance.url, "https://api.deepseek.com/user/balance")
        self.assertEqual(balance.method, "GET")
        self.assertEqual(balance.parser, "deepseek")
        self.assertEqual(balance.cache_ttl_minutes, 10)
        self.assertIsNone(balance.json)
        self.assertIsNone(require_provider("anthropic").balance_discovery)


if __name__ == "__main__":
    unittest.main()

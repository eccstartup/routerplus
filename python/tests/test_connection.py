from __future__ import annotations

import dataclasses
import unittest
from types import MappingProxyType

from routerplus import (
    Auth,
    ModelConfigError,
    ProviderEndpoint,
    ResolveOptions,
    params_used,
    require_provider,
    resolve_connection,
)


def clone_provider(provider_id: str):
    # Deep-copy through JSON-compatible dataclass replacement is unnecessary here:
    # catalog objects are immutable, so shallow copies are safe.
    return dataclasses.replace(require_provider(provider_id))


def custom_provider(**overrides):
    base = clone_provider("anthropic")
    fields = {**{f.name: getattr(base, f.name) for f in dataclasses.fields(base)}, "id": "custom"}
    fields.update(overrides)
    return type(base)(**fields)


class ConnectionTests(unittest.TestCase):
    def test_every_endpoint_of_sample_providers_resolves(self) -> None:
        for provider_id in [
            "aiberm",
            "anthropic",
            "cloudflare",
            "deepseek",
            "google_ai_studio",
            "openrouter",
            "zhipu",
        ]:
            provider = require_provider(provider_id)
            for endpoint in provider.endpoints:
                params = {}
                for param in provider.url_params:
                    params[param.id] = (
                        "0123456789abcdef0123456789abcdef" if param.id == "account_id" else "abc123"
                    )
                conn = resolve_connection(
                    ResolveOptions(
                        provider=provider_id,
                        api_key="sk-test",
                        endpoint=endpoint.id,
                        model="test-model",
                        params=params,
                    )
                )
                self.assertEqual(conn.endpoint_id, endpoint.id)
                self.assertNotIn("{", conn.url, "%s/%s" % (provider_id, endpoint.id))
                self.assertFalse(
                    any("{api_key}" in v or "{model}" in v for v in conn.headers.values())
                )
                if conn.model_discovery is not None:
                    self.assertNotIn("{", conn.model_discovery.url)

    def test_default_endpoint_and_first_endpoint_fallback(self) -> None:
        conn = resolve_connection(ResolveOptions(provider="anthropic", api_key="k"))
        self.assertEqual(conn.endpoint_id, "api_paygo")
        provider = custom_provider(default_endpoint=None)
        conn2 = resolve_connection(ResolveOptions(provider=provider, api_key="k"))
        self.assertEqual(conn2.endpoint_id, provider.endpoints[0].id)

    def test_missing_default_endpoint_is_endpoint_not_found(self) -> None:
        provider = custom_provider(default_endpoint="nope")
        with self.assertRaises(ModelConfigError) as ctx:
            resolve_connection(ResolveOptions(provider=provider, api_key="k"))
        self.assertEqual(ctx.exception.code, "ENDPOINT_NOT_FOUND")

    def test_provider_without_endpoints_is_invalid_provider(self) -> None:
        provider = custom_provider(endpoints=(), default_endpoint=None)
        with self.assertRaises(ModelConfigError) as ctx:
            resolve_connection(ResolveOptions(provider=provider, api_key="k"))
        self.assertEqual(ctx.exception.code, "INVALID_PROVIDER")

    def test_url_params_are_trimmed_validated_and_filtered(self) -> None:
        account_id = "0123456789abcdef0123456789abcdef"
        conn = resolve_connection(
            ResolveOptions(
                provider="cloudflare",
                api_key="k",
                endpoint="direct",
                params={"account_id": "  %s  " % account_id, "gateway_id": "unused"},
            )
        )
        self.assertEqual(
            conn.url,
            "https://api.cloudflare.com/client/v4/accounts/%s/ai/v1/chat/completions" % account_id,
        )
        self.assertEqual(dict(conn.params), {"account_id": account_id})
        with self.assertRaises(ModelConfigError) as ctx:
            resolve_connection(
                ResolveOptions(
                    provider="cloudflare",
                    api_key="k",
                    endpoint="direct",
                    params={"account_id": "bad"},
                )
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")
        with self.assertRaises(ModelConfigError) as ctx2:
            resolve_connection(
                ResolveOptions(
                    provider="cloudflare",
                    api_key="k",
                    endpoint="direct",
                    params={"account_id": "   "},
                )
            )
        self.assertEqual(ctx2.exception.code, "MISSING_PARAM")

    def test_model_placeholder_is_filled_and_required(self) -> None:
        params = {"account_id": "0123456789abcdef0123456789abcdef"}
        conn = resolve_connection(
            ResolveOptions(provider="cloudflare_clef", api_key="k", model="clef-flash", params=params)
        )
        self.assertTrue(conn.messages_path.endswith("/clef-flash"))
        self.assertNotIn("{model}", conn.url)
        with self.assertRaises(ModelConfigError) as ctx:
            resolve_connection(ResolveOptions(provider="cloudflare_clef", api_key="k", params=params))
        self.assertEqual(ctx.exception.code, "MISSING_MODEL")
        with self.assertRaises(ModelConfigError) as ctx2:
            resolve_connection(
                ResolveOptions(provider="cloudflare_clef", api_key="k", model="", params=params)
            )
        self.assertEqual(ctx2.exception.code, "MISSING_MODEL")

    def test_auth_header_wins_over_extra_headers(self) -> None:
        conn = resolve_connection(
            ResolveOptions(
                provider="anthropic",
                api_key="secret",
                extra_headers={
                    "X-CUSTOM": "1",
                    "x-api-key": "spoofed",
                    "Content-Type": "text/plain",
                },
            )
        )
        self.assertEqual(conn.headers["x-api-key"], "secret")
        self.assertEqual(conn.headers["X-CUSTOM"], "1")
        content_type_keys = [k for k in conn.headers if k.lower() == "content-type"]
        self.assertEqual(content_type_keys, ["content-type"])
        self.assertEqual(conn.headers["content-type"], "application/json")
        md = conn.model_discovery
        self.assertIsNotNone(md)
        assert md is not None
        self.assertNotIn("content-type", md.headers)
        self.assertEqual(md.headers["X-CUSTOM"], "1")
        self.assertEqual(md.headers["x-api-key"], "secret")

    def test_endpoint_headers_override_provider_headers_case_insensitively(self) -> None:
        base = clone_provider("anthropic")
        endpoint = dataclasses.replace(
            base.endpoints[0], headers=MappingProxyType({"x-title": "Endpoint"})
        )
        provider = custom_provider(
            required_headers=MappingProxyType(
                {"X-Title": "Base", "HTTP-Referer": "https://base.example"}
            ),
            auth=Auth(type="api_key", header_name="x-api-key", header_format="raw"),
            endpoints=(endpoint,),
            default_endpoint=endpoint.id,
            url_params=(),
        )
        conn = resolve_connection(ResolveOptions(provider=provider, api_key="k"))
        title_keys = [k for k in conn.headers if k.lower() == "x-title"]
        self.assertEqual(title_keys, ["x-title"])
        self.assertEqual(conn.headers["x-title"], "Endpoint")
        self.assertEqual(conn.headers["HTTP-Referer"], "https://base.example")

    def test_headers_and_params_are_filled(self) -> None:
        conn = resolve_connection(
            ResolveOptions(
                provider="cloudflare",
                api_key="k-123",
                endpoint="gateway",
                params={
                    "account_id": "0123456789abcdef0123456789abcdef",
                    "gateway_id": "abc123",
                },
                extra_headers={"x-trace": "key={api_key}"},
            )
        )
        self.assertEqual(conn.headers["x-trace"], "key=k-123")
        self.assertEqual(conn.headers["cf-aig-authorization"], "Bearer k-123")
        self.assertEqual(conn.headers["cf-aig-gateway-id"], "abc123")
        self.assertEqual(conn.headers["Authorization"], "Bearer k-123")
        md = conn.model_discovery
        self.assertIsNotNone(md)
        assert md is not None
        self.assertEqual(
            md.url,
            "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef"
            "/ai/models/search?task=Text%20Generation&per_page=100",
        )

    def test_oauth_providers_never_expose_generic_model_discovery(self) -> None:
        for provider_id in ["openai_codex", "kiro"]:
            conn = resolve_connection(ResolveOptions(provider=provider_id, api_key="token"))
            self.assertIsNone(conn.model_discovery, provider_id)
            self.assertGreater(len(conn.example_models), 0, provider_id)

    def test_disabled_model_discovery_yields_none_but_examples_remain(self) -> None:
        provider = require_provider("baidu")
        conn = resolve_connection(ResolveOptions(provider=provider, api_key="k"))
        self.assertFalse(provider.model_discovery.enabled)
        self.assertIsNone(conn.model_discovery)
        self.assertGreater(len(conn.example_models), 0)

    def test_connection_is_immutable(self) -> None:
        conn = resolve_connection(ResolveOptions(provider="openai", api_key="k"))
        with self.assertRaises(dataclasses.FrozenInstanceError):
            conn.url = "x"  # type: ignore[misc]
        with self.assertRaises(TypeError):
            conn.headers["x"] = "y"  # type: ignore[index]
        with self.assertRaises(TypeError):
            conn.params["x"] = "y"  # type: ignore[index]
        self.assertIsNotNone(conn.model_discovery)
        assert conn.model_discovery is not None
        with self.assertRaises(TypeError):
            conn.model_discovery.headers["x"] = "y"  # type: ignore[index]

    def test_endpoint_example_models_override_provider_level(self) -> None:
        provider = require_provider("openrouter")
        for endpoint in provider.endpoints:
            conn = resolve_connection(
                ResolveOptions(provider="openrouter", api_key="k", endpoint=endpoint.id)
            )
            expected = (
                endpoint.example_models
                if len(endpoint.example_models) > 0
                else provider.model_discovery.example_models
            )
            self.assertEqual(conn.example_models, tuple(expected))

    def test_params_used_ignores_params_of_other_endpoints(self) -> None:
        provider = require_provider("cloudflare")
        direct = next(e for e in provider.endpoints if e.id == "direct")
        gateway = next(e for e in provider.endpoints if e.id == "gateway")
        self.assertEqual(params_used(provider, direct), ["account_id"])
        self.assertEqual(params_used(provider, gateway), ["account_id", "gateway_id"])


if __name__ == "__main__":
    unittest.main()

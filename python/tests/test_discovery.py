from __future__ import annotations

import io
import json
import unittest
from typing import Any, Dict, List, Optional
from unittest import mock
from urllib import error as urlerror

from routerplus import (
    ModelConfigError,
    ResolveOptions,
    list_models,
    list_models_from_connection,
    parse_models_response,
    resolve_connection,
)


class FakeResponse:
    def __init__(self, ok: bool, status: int, body: str) -> None:
        self.ok = ok
        self.status = status
        self._body = body

    def text(self) -> str:
        return self._body


class DiscoveryTests(unittest.TestCase):
    def test_parse_models_response_accepts_objects_and_text(self) -> None:
        models = parse_models_response(
            {"data": [{"id": "m1", "display_name": "Model One"}, {"model": "m2"}]}, "openai"
        )
        self.assertEqual(
            [(m.id, m.display_name) for m in models],
            [("m1", "Model One"), ("m2", None)],
        )
        with self.assertRaises(ModelConfigError) as ctx:
            parse_models_response("[]", "openai")
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")
        with self.assertRaises(ModelConfigError) as ctx2:
            parse_models_response('{"data": [{}]}', "openai")
        self.assertEqual(ctx2.exception.code, "INVALID_RESPONSE")

    def test_list_models_fetches_url_with_resolved_headers(self) -> None:
        calls: List[Dict[str, Any]] = []

        def mock_fetch(url: str, init: Optional[Dict[str, Any]] = None) -> FakeResponse:
            calls.append({"url": url, "init": init})
            return FakeResponse(
                True,
                200,
                json.dumps({"data": [{"id": "deepseek-chat"}, {"id": "deepseek-reasoner"}]}),
            )

        options = ResolveOptions(provider="deepseek", api_key="sk-ds")
        models = list_models(options, fetch_impl=mock_fetch)
        self.assertEqual(
            [(m.id, m.display_name) for m in models],
            [("deepseek-chat", None), ("deepseek-reasoner", None)],
        )
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0]["url"], "https://api.deepseek.com/models")
        self.assertEqual(calls[0]["init"]["method"], "GET")
        expected = resolve_connection(options).model_discovery
        self.assertIsNotNone(expected)
        assert expected is not None
        self.assertEqual(calls[0]["init"]["headers"], dict(expected.headers))
        self.assertNotIn("content-type", calls[0]["init"]["headers"])
        self.assertEqual(calls[0]["init"]["headers"]["Authorization"], "Bearer sk-ds")

    def test_list_models_surfaces_http_error(self) -> None:
        def mock_fetch(url: str, init: Optional[Dict[str, Any]] = None) -> FakeResponse:
            return FakeResponse(False, 401, "unauthorized")

        with self.assertRaises(ModelConfigError) as ctx:
            list_models(ResolveOptions(provider="openai", api_key="bad"), fetch_impl=mock_fetch)
        self.assertEqual(ctx.exception.code, "HTTP_ERROR")
        self.assertIn("401", str(ctx.exception))

    def test_list_models_surfaces_invalid_response(self) -> None:
        def mock_fetch(url: str, init: Optional[Dict[str, Any]] = None) -> FakeResponse:
            return FakeResponse(True, 200, "<html>oops</html>")

        with self.assertRaises(ModelConfigError) as ctx:
            list_models(ResolveOptions(provider="openai", api_key="k"), fetch_impl=mock_fetch)
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")

    def test_list_models_from_connection_without_discovery_does_not_fetch(self) -> None:
        conn = resolve_connection(ResolveOptions(provider="baidu", api_key="k"))

        def mock_fetch(url: str, init: Optional[Dict[str, Any]] = None) -> FakeResponse:
            raise AssertionError("should not fetch")

        with self.assertRaises(ModelConfigError) as ctx:
            list_models_from_connection(conn, fetch_impl=mock_fetch)
        self.assertEqual(ctx.exception.code, "MODEL_DISCOVERY_UNAVAILABLE")

    def test_model_discovery_target_for_builtin_providers(self) -> None:
        gemini = resolve_connection(
            ResolveOptions(provider="google_ai_studio", api_key="k", model="gemini-2.5-flash")
        )
        self.assertIsNotNone(gemini.model_discovery)
        assert gemini.model_discovery is not None
        self.assertEqual(gemini.model_discovery.envelope, "gemini")
        self.assertTrue(gemini.model_discovery.url.endswith("/v1beta/models"))

        openai = resolve_connection(ResolveOptions(provider="openai", api_key="k"))
        self.assertIsNotNone(openai.model_discovery)
        assert openai.model_discovery is not None
        self.assertEqual(openai.model_discovery.envelope, "openai")
        self.assertTrue(openai.model_discovery.url.endswith("/v1/models"))

        cloudflare = resolve_connection(
            ResolveOptions(
                provider="cloudflare",
                api_key="k",
                endpoint="gateway",
                params={
                    "account_id": "0123456789abcdef0123456789abcdef",
                    "gateway_id": "my-gw",
                },
            )
        )
        self.assertIsNotNone(cloudflare.model_discovery)
        assert cloudflare.model_discovery is not None
        self.assertEqual(cloudflare.model_discovery.envelope, "cloudflare")
        self.assertIn(
            "/accounts/0123456789abcdef0123456789abcdef/ai/models/search",
            cloudflare.model_discovery.url,
        )
        self.assertEqual(cloudflare.model_discovery.headers["cf-aig-gateway-id"], "my-gw")

    def test_list_models_works_without_model_placeholder(self) -> None:
        def mock_fetch(url: str, init: Optional[Dict[str, Any]] = None) -> FakeResponse:
            return FakeResponse(
                True,
                200,
                json.dumps(
                    {
                        "models": [
                            {
                                "name": "models/gemini-2.5-pro",
                                "supportedGenerationMethods": ["generateContent"],
                            }
                        ]
                    }
                ),
            )

        models = list_models(
            ResolveOptions(provider="google_ai_studio", api_key="k"), fetch_impl=mock_fetch
        )
        self.assertEqual([(m.id, m.display_name) for m in models], [("gemini-2.5-pro", None)])

    def test_default_urllib_fetch_parses_success_response(self) -> None:
        seen: List[Any] = []

        class UrllibResponse:
            status = 200

            def __enter__(self) -> "UrllibResponse":
                return self

            def __exit__(self, *exc: Any) -> None:
                return None

            def read(self) -> bytes:
                return json.dumps(
                    {"models": [{"name": "models/gem", "supportedGenerationMethods": ["generateContent"]}]}
                ).encode("utf-8")

        def fake_urlopen(request: Any, *args: Any, **kwargs: Any) -> UrllibResponse:
            seen.append(request)
            return UrllibResponse()

        with mock.patch("routerplus.discovery.urlrequest.urlopen", side_effect=fake_urlopen):
            models = list_models(
                ResolveOptions(provider="google_ai_studio", api_key="k", model="gemini-2.5-flash")
            )
        self.assertEqual([(m.id, m.display_name) for m in models], [("gem", None)])
        self.assertEqual(
            seen[0].full_url, "https://generativelanguage.googleapis.com/v1beta/models"
        )
        self.assertEqual(seen[0].get_method(), "GET")

    def test_default_urllib_fetch_maps_http_error(self) -> None:
        def fake_urlopen(request: Any, *args: Any, **kwargs: Any) -> Any:
            raise urlerror.HTTPError(
                request.full_url, 403, "Forbidden", hdrs=None, fp=io.BytesIO(b"denied")
            )

        with mock.patch("routerplus.discovery.urlrequest.urlopen", side_effect=fake_urlopen):
            with self.assertRaises(ModelConfigError) as ctx:
                list_models(ResolveOptions(provider="openai", api_key="k"))
        self.assertEqual(ctx.exception.code, "HTTP_ERROR")
        self.assertIn("403", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()

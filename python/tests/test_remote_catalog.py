from __future__ import annotations

import hashlib
import json
import tempfile
import unittest
from pathlib import Path

from routerplus import (
    DEFAULT_CATALOG_URL,
    ModelConfigError,
    catalog_snapshot,
    get_provider,
    install_provider_catalog,
    providers,
    refresh_provider_catalog,
    reset_provider_catalog,
)

ROOT = Path(__file__).resolve().parents[2]
BUNDLED = json.loads((ROOT / "catalog" / "providers.json").read_text(encoding="utf-8"))
URL = "https://catalog.example.test/catalog.json"


class FakeResponse:
    def __init__(self, status, body="", headers=None):
        self.status = status
        self.ok = 200 <= status < 300
        self.headers = headers or {}
        self._body = body

    def text(self):
        return self._body


def remote_document():
    doc = json.loads(json.dumps(BUNDLED))
    doc["providers"][0]["display_name"]["en"] = "Remote Edited Name"
    text = json.dumps(doc)
    return doc, text, doc["providers"][0]["id"]


class RemoteCatalogTest(unittest.TestCase):
    def tearDown(self):
        reset_provider_catalog()

    def test_refresh_installs_fetched_catalog_and_reports_revision(self):
        doc, text, first_id = remote_document()
        seen = {}

        def fetch(url, init):
            seen["url"] = url
            seen["headers"] = init["headers"]
            return FakeResponse(200, text, {"ETag": '"rev-1"'})

        snapshot = refresh_provider_catalog(url=URL, fetch=fetch)
        self.assertEqual(seen["url"], URL)
        self.assertEqual(seen["headers"]["accept"], "application/json")
        self.assertEqual(snapshot.source, "network")
        self.assertFalse(snapshot.stale)
        self.assertIsNone(snapshot.error)
        self.assertEqual(snapshot.provider_count, len(doc["providers"]))
        self.assertEqual(snapshot.endpoint_count, sum(len(p["endpoints"]) for p in doc["providers"]))
        self.assertEqual(snapshot.etag, '"rev-1"')
        self.assertEqual(snapshot.revision, hashlib.sha256(text.encode()).hexdigest())
        # The normal lookup helpers now see the new catalog.
        self.assertEqual(get_provider(first_id).display_name.en, "Remote Edited Name")
        self.assertEqual(len(providers()), len(doc["providers"]))
        self.assertEqual(catalog_snapshot().source, "network")

    def test_fresh_cache_then_etag_revalidation_and_304(self):
        doc, text, first_id = remote_document()
        with tempfile.TemporaryDirectory() as directory:
            cache_path = Path(directory) / "nested" / "catalog.json"
            refresh_provider_catalog(url=URL, fetch=lambda u, i: FakeResponse(200, text, {"etag": '"rev-1"'}), cache_path=cache_path)
            reset_provider_catalog()
            self.assertNotEqual(get_provider(first_id).display_name.en, "Remote Edited Name")

            calls = []

            def unexpected(u, i):
                calls.append(u)
                raise AssertionError("fresh cache must not hit the network")

            cached = refresh_provider_catalog(url=URL, fetch=unexpected, cache_path=cache_path)
            self.assertEqual(calls, [])
            self.assertEqual(cached.source, "cache")
            self.assertFalse(cached.stale)
            self.assertEqual(get_provider(first_id).display_name.en, "Remote Edited Name")

            seen = {}

            def not_modified(url, init):
                seen["if_none_match"] = init["headers"].get("if-none-match")
                return FakeResponse(304, "")

            revalidated = refresh_provider_catalog(url=URL, fetch=not_modified, cache_path=cache_path, force=True)
            self.assertEqual(seen["if_none_match"], '"rev-1"')
            self.assertEqual(revalidated.source, "cache")
            self.assertFalse(revalidated.stale)
            self.assertEqual(get_provider(first_id).display_name.en, "Remote Edited Name")

    def test_falls_back_to_stale_cache_then_to_active_catalog(self):
        doc, text, first_id = remote_document()
        with tempfile.TemporaryDirectory() as directory:
            cache_path = Path(directory) / "catalog.json"
            refresh_provider_catalog(url=URL, fetch=lambda u, i: FakeResponse(200, text), cache_path=cache_path)

            def down(url, init):
                raise OSError("network down")

            stale = refresh_provider_catalog(
                url=URL, fetch=down, cache_path=cache_path, ttl_seconds=0
            )
            self.assertEqual(stale.source, "cache")
            self.assertTrue(stale.stale)
            self.assertIn("network down", stale.error or "")
            self.assertEqual(get_provider(first_id).display_name.en, "Remote Edited Name")

            reset_provider_catalog()
            offline = refresh_provider_catalog(url=URL, fetch=down)
            self.assertEqual(offline.source, "bundled")
            self.assertTrue(offline.stale)
            self.assertIn("network down", offline.error or "")
            self.assertEqual(len(providers()), len(BUNDLED["providers"]))

    def test_invalid_catalog_data_does_not_replace_active_catalog(self):
        before = catalog_snapshot()
        result = refresh_provider_catalog(
            url=URL, fetch=lambda u, i: FakeResponse(200, '{"schema_version": 99, "providers": []}')
        )
        self.assertTrue(result.stale)
        self.assertEqual(result.provider_count, before.provider_count)
        self.assertIn("unsupported version", result.error or "")
        self.assertEqual(get_provider("deepseek").id, "deepseek")

        with self.assertRaises(ModelConfigError) as ctx:
            refresh_provider_catalog(url=URL, fetch=lambda u, i: FakeResponse(200, "not json"), fallback=False)
        self.assertEqual(ctx.exception.code, "INVALID_RESPONSE")

    def test_rejects_plain_http_catalog_urls_outside_localhost(self):
        with self.assertRaises(ModelConfigError) as ctx:
            refresh_provider_catalog(
                url="http://catalog.example.test/catalog.json",
                fetch=lambda u, i: FakeResponse(200, "{}"),
                fallback=False,
            )
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

    def test_install_custom_document_and_reset(self):
        doc, text, first_id = remote_document()
        snapshot = install_provider_catalog(text)
        self.assertEqual(snapshot.source, "custom")
        self.assertEqual(get_provider(first_id).display_name.en, "Remote Edited Name")
        self.assertEqual(len(providers()), len(doc["providers"]))
        reset_provider_catalog()
        self.assertEqual(catalog_snapshot().source, "bundled")
        self.assertEqual(get_provider("deepseek").display_name.en, "DeepSeek")

    def test_default_url_is_the_pages_catalog(self):
        self.assertEqual(DEFAULT_CATALOG_URL, "https://eccstartup.github.io/routerplus/catalog.json")


if __name__ == "__main__":
    unittest.main()

"""Connection Catalog parity, resolution and file/template tests."""

from __future__ import annotations

import copy
import dataclasses
import json
import os
import tempfile
import unittest
from pathlib import Path
from typing import Any, Dict, List

from routerplus import (
    ConnectionCatalogEntry,
    FetchResponse,
    ModelConfigError,
    connection_catalog_to_json,
    create_connection_catalog_file,
    ensure_connection_catalog_file,
    list_connection_catalog_template,
    list_models_from_catalog,
    parse_connection_catalog,
    providers,
    read_connection_catalog_file,
    remove_connection_from_catalog_file,
    resolve_connection_from_catalog,
    set_connection_in_catalog_file,
    sync_connection_catalog_file_with_template,
    update_connection_in_catalog_file,
    write_connection_catalog_file,
    write_connection_config_file,
)

ROOT = Path(__file__).resolve().parents[2]
FIXTURE: Dict[str, Any] = json.loads(
    (ROOT / "testdata" / "connection-catalog-cases.json").read_text(encoding="utf-8")
)
FILE_FIXTURE: Dict[str, Any] = json.loads(
    (ROOT / "testdata" / "config-file-cases.json").read_text(encoding="utf-8")
)


def pretty_json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, indent=2) + "\n"


def compact_json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


class ConnectionCatalogTests(unittest.TestCase):
    def assert_error(self, code: str, fn: Any, label: str) -> ModelConfigError:
        with self.assertRaises(ModelConfigError, msg=label) as ctx:
            fn()
        self.assertEqual(ctx.exception.code, code, label)
        return ctx.exception

    def assert_connection(self, conn: Any, expected: Dict[str, Any], label: str) -> None:
        self.assertEqual(conn.provider_id, expected["providerId"], label)
        self.assertEqual(conn.endpoint_id, expected["endpointId"], label)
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
            assert md is not None
            self.assertEqual(md.url, md_expected["url"], label)
            self.assertEqual(dict(md.headers), md_expected["headers"], label)
            self.assertEqual(md.envelope, md_expected["envelope"], label)
            self.assertEqual(md.cache_ttl_hours, md_expected["cacheTtlHours"], label)
            self.assertEqual(
                list(md.example_models), md_expected["exampleModels"], label
            )

    def test_serialization_roundtrip_and_bare_array(self) -> None:
        for item in FIXTURE["serialization"]:
            name = item["name"]
            parsed = parse_connection_catalog(item["input"])
            self.assertIsInstance(parsed, tuple, name)
            self.assertIsInstance(parsed[0], ConnectionCatalogEntry, name)
            self.assertEqual(connection_catalog_to_json(parsed), item["expected"], name)
            self.assertEqual(
                connection_catalog_to_json(item["input"]), item["expected"], name
            )
            self.assertEqual(
                connection_catalog_to_json(json.dumps(item["input"])),
                item["expected"],
                name + " json string",
            )
            self.assertEqual(
                parse_connection_catalog(json.dumps(item["input"])),
                parsed,
                name + " parse string",
            )
            with self.assertRaises(dataclasses.FrozenInstanceError):
                parsed[0].api_key = "changed"  # type: ignore[misc]

        main = parse_connection_catalog(FIXTURE["catalog"])
        self.assertEqual(len(main), 4)
        self.assertEqual(
            [entry.id for entry in main],
            ["deepseek-personal", "deepseek-work", "acme-inline", "anthropic-placeholder"],
        )
        self.assertEqual(main[0].api_key, "sk-personal")
        self.assertEqual(main[0].label, "DeepSeek · 个人")
        self.assertEqual(dict(main[0].extra_headers), {"X-Trace": "personal"})
        self.assertIsNone(main[0].model)
        self.assertEqual(main[3].api_key, "")
        self.assertEqual(dict(main[3].params), {})
        self.assertEqual(connection_catalog_to_json(main), FIXTURE["canonical"])

    def test_invalid_catalog_documents(self) -> None:
        for item in FIXTURE["invalid"]:
            name = item["name"]
            error = self.assert_error(
                item["code"],
                lambda item=item: parse_connection_catalog(item["input"]),
                name,
            )
            self.assertTrue(error.message, name)
            self.assert_error(
                item["code"],
                lambda item=item: parse_connection_catalog(json.dumps(item["input"])),
                name + " string",
            )
        for raw in FIXTURE["invalidJson"]:
            self.assert_error(
                "INVALID_PROVIDER",
                lambda raw=raw: parse_connection_catalog(raw),
                "invalid JSON " + raw,
            )
        duplicate = next(
            item for item in FIXTURE["invalid"] if item["name"] == "duplicate id"
        )
        error = self.assert_error(
            "INVALID_PROVIDER",
            lambda: parse_connection_catalog(duplicate["input"]),
            "duplicate path",
        )
        self.assertIn("connections[1].id", error.message)
        bad_provider = next(
            item
            for item in FIXTURE["invalid"]
            if item["name"] == "provider must be a string or preset"
        )
        error = self.assert_error(
            "INVALID_PROVIDER",
            lambda: parse_connection_catalog(bad_provider["input"]),
            "provider path",
        )
        self.assertIn("connections[0].provider", error.message)

    def test_resolve_connection_from_catalog(self) -> None:
        for item in FIXTURE["resolve"]:
            catalog = item.get("catalog", FIXTURE["catalog"])
            conn = resolve_connection_from_catalog(
                catalog, item["id"], item.get("model")
            )
            self.assert_connection(conn, item["expect"], item["name"])
            parsed = parse_connection_catalog(catalog)
            self.assert_connection(
                resolve_connection_from_catalog(parsed, item["id"], item.get("model")),
                item["expect"],
                item["name"] + " parsed",
            )
        conn = resolve_connection_from_catalog(
            FIXTURE["catalog"], "deepseek-personal"
        )
        self.assertTrue(conn.url.endswith("/messages"))

    def test_resolve_connection_from_catalog_errors(self) -> None:
        for item in FIXTURE["resolveErrors"]:
            catalog = item.get("catalog", FIXTURE["catalog"])
            self.assert_error(
                item["code"],
                lambda item=item, catalog=catalog: resolve_connection_from_catalog(
                    catalog, item["id"], item.get("model")
                ),
                item["name"],
            )

    def test_list_models_from_catalog(self) -> None:
        ml = FIXTURE["modelList"]
        seen: List[Dict[str, Any]] = []

        def fake_fetch(url: str, init: Any = None) -> FetchResponse:
            seen.append({"url": url, "init": init})
            return FetchResponse(200, json.dumps(ml["response"]))

        models = list_models_from_catalog(FIXTURE["catalog"], ml["id"], fake_fetch)
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0]["url"], ml["expectedUrl"])
        self.assertEqual(
            dict(seen[0]["init"]["headers"]), ml["expectedHeaders"]
        )
        self.assertEqual([m.id for m in models], ml["expectedIds"])

        def never_fetch(url: str, init: Any = None) -> Any:
            raise AssertionError("fetch must not be called")

        for item in FIXTURE["modelListErrors"]:
            self.assert_error(
                item["code"],
                lambda item=item: list_models_from_catalog(
                    FIXTURE["catalog"], item["id"], never_fetch
                ),
                item["name"],
            )
        self.assert_error(
            "PROVIDER_NOT_FOUND",
            lambda: list_models_from_catalog(
                FIXTURE["catalog"], "missing-connection", never_fetch
            ),
            "missing connection id",
        )

    def test_builtin_template_mirrors_provider_catalog(self) -> None:
        template = list_connection_catalog_template()
        expected_ids = [
            "%s-%s" % (provider.id, endpoint.id)
            for provider in providers()
            for endpoint in provider.endpoints
        ]
        self.assertEqual(len(template), FIXTURE["template"]["count"])
        self.assertEqual(len(template), len(expected_ids))
        self.assertEqual([entry.id for entry in template], expected_ids)
        self.assertEqual(
            connection_catalog_to_json([template[0]]),
            {
                "schema_version": 1,
                "connections": [FIXTURE["template"]["first"]],
            },
        )
        self.assertEqual(
            connection_catalog_to_json([template[-1]]),
            {
                "schema_version": 1,
                "connections": [FIXTURE["template"]["last"]],
            },
        )
        for entry in template:
            self.assertEqual(entry.api_key, "", entry.id)
            self.assertIsNone(entry.model, entry.id)
            self.assertEqual(dict(entry.params), {}, entry.id)
        cloudflare_ids = {entry.id for entry in template}
        for template_id in FIXTURE["template"]["cloudflareIds"]:
            self.assertIn(template_id, cloudflare_ids)
        for template_id in FIXTURE["template"]["urlParamProviderTemplates"]:
            self.assertIn(template_id, cloudflare_ids)

    def _with_tempdir(self) -> tempfile.TemporaryDirectory:
        return tempfile.TemporaryDirectory()

    def test_file_lifecycle(self) -> None:
        with self._with_tempdir() as tmp:
            directory = Path(tmp)
            path = directory / "nested" / "connections.json"
            item = FILE_FIXTURE["connectionCatalogSerialization"][0]
            created = create_connection_catalog_file(path, item["input"])
            self.assertEqual(connection_catalog_to_json(created), item["expected"])
            self.assertEqual(path.read_text(encoding="utf-8"), pretty_json(item["expected"]))
            self.assertEqual(
                connection_catalog_to_json(read_connection_catalog_file(path)),
                item["expected"],
            )
            if os.name != "nt":
                self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)
                os.chmod(path, 0o644)

            self.assert_error(
                "FILE_EXISTS",
                lambda: create_connection_catalog_file(path, item["input"]),
                "create existing catalog",
            )
            compact = create_connection_catalog_file(
                path,
                [{"id": "compact", "provider": "deepseek", "api_key": "sk"}],
                overwrite=True,
                pretty=False,
            )
            self.assertEqual(len(compact), 1)
            self.assertEqual(
                path.read_text(encoding="utf-8"),
                compact_json(
                    {
                        "schema_version": 1,
                        "connections": [
                            {"id": "compact", "provider": "deepseek", "api_key": "sk"}
                        ],
                    }
                ),
            )
            if os.name != "nt":
                self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)

            written = write_connection_catalog_file(path, item["input"], pretty=False)
            self.assertEqual(connection_catalog_to_json(written), item["expected"])
            self.assertNotIn("\n", path.read_text(encoding="utf-8"))

            added = set_connection_in_catalog_file(
                path,
                {
                    "id": "added",
                    "provider": "deepseek",
                    "api_key": "sk-added",
                    "model": "ignored",
                },
            )
            self.assertEqual(
                [entry.id for entry in added],
                ["deepseek-personal", "anthropic", "added"],
            )
            replaced = set_connection_in_catalog_file(
                path,
                {
                    "id": "added",
                    "label": "Replaced",
                    "provider": "deepseek",
                    "api_key": "sk-replaced",
                },
            )
            self.assertEqual(replaced[2].label, "Replaced")
            self.assertEqual(replaced[2].api_key, "sk-replaced")
            self.assertIsNone(replaced[2].endpoint)

    def test_update_connection_in_catalog_file(self) -> None:
        with self._with_tempdir() as tmp:
            path = Path(tmp) / "connections.json"
            bases = [
                item["base"] for item in FILE_FIXTURE["connectionCatalogPatches"]
            ]
            create_connection_catalog_file(path, bases)
            for item in FILE_FIXTURE["connectionCatalogPatches"]:
                updated = update_connection_in_catalog_file(
                    path, item["base"]["id"], item["patch"]
                )
                actual = next(
                    entry for entry in updated if entry.id == item["base"]["id"]
                )
                self.assertEqual(
                    connection_catalog_to_json([actual])["connections"][0],
                    item["expected"],
                    item["name"],
                )
                self.assertIsNone(actual.model, item["name"])
            for item in FILE_FIXTURE["connectionCatalogPatchErrors"]:
                create_connection_catalog_file(path, [item["base"]], overwrite=True)
                before = path.read_text(encoding="utf-8")
                self.assert_error(
                    item["code"],
                    lambda item=item: update_connection_in_catalog_file(
                        path, item["base"]["id"], item["patch"]
                    ),
                    item["name"],
                )
                self.assertEqual(path.read_text(encoding="utf-8"), before)
            self.assert_error(
                "PROVIDER_NOT_FOUND",
                lambda: update_connection_in_catalog_file(path, "missing", {}),
                "update missing connection",
            )
            self.assert_error(
                "PROVIDER_NOT_FOUND",
                lambda: remove_connection_from_catalog_file(path, "missing"),
                "remove missing connection",
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: update_connection_in_catalog_file(path, 7, {}),  # type: ignore[arg-type]
                "non-string connection id",
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: remove_connection_from_catalog_file(path, 7),  # type: ignore[arg-type]
                "non-string connection id on remove",
            )
            create_connection_catalog_file(path, bases, overwrite=True)
            remaining = remove_connection_from_catalog_file(
                path, "deepseek-personal"
            )
            self.assertNotIn("deepseek-personal", [entry.id for entry in remaining])
            self.assertEqual(
                connection_catalog_to_json(read_connection_catalog_file(path)),
                {
                    "schema_version": 1,
                    "connections": [
                        connection_catalog_to_json([entry])["connections"][0]
                        for entry in remaining
                    ],
                },
            )

    def test_file_errors_and_bare_array(self) -> None:
        with self._with_tempdir() as tmp:
            directory = Path(tmp)
            bare = directory / "bare.json"
            bare.write_text(
                json.dumps(
                    [{"id": "bare", "provider": "deepseek", "api_key": "sk"}]
                ),
                encoding="utf-8",
            )
            self.assertEqual(
                [entry.id for entry in read_connection_catalog_file(bare)], ["bare"]
            )
            self.assert_error(
                "IO_ERROR",
                lambda: read_connection_catalog_file(directory / "missing.json"),
                "missing catalog file",
            )
            bad = directory / "bad.json"
            bad.write_text("{nope", encoding="utf-8")
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: read_connection_catalog_file(bad),
                "invalid catalog json",
            )
            self.assert_error(
                "IO_ERROR",
                lambda: create_connection_catalog_file(
                    directory / "no-parent" / "catalog.json",
                    [{"id": "x", "provider": "deepseek"}],
                    create_directories=False,
                ),
                "missing parent without createDirectories",
            )

    def test_ensure_and_sync_with_template(self) -> None:
        with self._with_tempdir() as tmp:
            directory = Path(tmp)
            path = directory / "config" / "connections.json"
            ensured = ensure_connection_catalog_file(path)
            self.assertEqual(len(ensured), FIXTURE["template"]["count"])
            self.assertEqual(
                connection_catalog_to_json(ensured),
                connection_catalog_to_json(list_connection_catalog_template()),
            )
            if os.name != "nt":
                self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)

            raw = connection_catalog_to_json([ensured[1]])["connections"][0]
            raw.update({"api_key": "sk-filled", "label": "My edited label"})
            set_connection_in_catalog_file(path, raw)
            removed_id = "deepseek-anthropic_endpoint"
            remove_connection_from_catalog_file(path, removed_id)
            set_connection_in_catalog_file(
                path,
                {
                    "id": "my-custom",
                    "label": "Custom",
                    "provider": "deepseek",
                    "api_key": "sk-custom",
                },
            )

            before_sync = read_connection_catalog_file(path)
            self.assertNotIn(removed_id, [entry.id for entry in before_sync])
            self.assertEqual(len(ensure_connection_catalog_file(path)), len(before_sync))
            self.assertNotIn(
                removed_id,
                [entry.id for entry in read_connection_catalog_file(path)],
            )

            synced = sync_connection_catalog_file_with_template(path)
            self.assertEqual(len(synced), len(before_sync) + 1)
            self.assertEqual(
                [entry.id for entry in synced].count(removed_id), 1
            )
            filled = next(entry for entry in synced if entry.id == ensured[1].id)
            self.assertEqual(filled.api_key, "sk-filled")
            self.assertEqual(filled.label, "My edited label")
            self.assertIn("my-custom", [entry.id for entry in synced])
            appended = next(entry for entry in synced if entry.id == removed_id)
            self.assertEqual(appended.api_key, "")

            text_after_sync = path.read_text(encoding="utf-8")
            synced_again = sync_connection_catalog_file_with_template(path)
            self.assertEqual(len(synced_again), len(synced))
            self.assertEqual(path.read_text(encoding="utf-8"), text_after_sync)

            partial_path = directory / "partial.json"
            partial = sync_connection_catalog_file_with_template(
                partial_path, ids=["cloudflare-direct", removed_id]
            )
            self.assertEqual(
                [entry.id for entry in partial],
                ["cloudflare-direct", removed_id],
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: sync_connection_catalog_file_with_template(
                    partial_path, ids=["not-a-template"]
                ),
                "unknown template id",
            )

    def test_legacy_connection_config_file_is_0600_on_posix(self) -> None:
        if os.name == "nt":
            return
        with self._with_tempdir() as tmp:
            path = Path(tmp) / "connection.json"
            write_connection_config_file(
                path, {"provider": "deepseek", "api_key": "sk-test"}
            )
            self.assertEqual(os.stat(path).st_mode & 0o777, 0o600)


if __name__ == "__main__":
    unittest.main()

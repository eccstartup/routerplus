"""Cross-language parity and file lifecycle tests for config creation/updates."""

from __future__ import annotations

import copy
import dataclasses
import json
import tempfile
import unittest
from pathlib import Path
from typing import Any, Dict

from routerplus import (
    ConnectionConfig,
    ModelConfigError,
    Provider,
    connection_config_to_json,
    create_connection_config,
    create_connection_config_file,
    create_provider_catalog_file,
    create_provider_config_file,
    parse_connection_config,
    parse_provider_config,
    provider_catalog_to_json,
    provider_to_json,
    read_connection_config_file,
    read_provider_catalog_file,
    read_provider_config_file,
    remove_provider_from_catalog_file,
    set_provider_in_catalog_file,
    update_connection_config,
    update_connection_config_file,
    update_provider_config,
    update_provider_config_file,
    update_provider_in_catalog_file,
    write_connection_config_file,
    write_provider_catalog_file,
    write_provider_config_file,
)

ROOT = Path(__file__).resolve().parents[2]
FIXTURE: Dict[str, Any] = json.loads(
    (ROOT / "testdata" / "config-file-cases.json").read_text(encoding="utf-8")
)


def pretty_json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, indent=2) + "\n"


def compact_json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


class ConfigParityTests(unittest.TestCase):
    def assert_error(self, code: str, fn: Any, label: str) -> None:
        with self.assertRaises(ModelConfigError, msg=label) as ctx:
            fn()
        self.assertEqual(ctx.exception.code, code, label)

    def test_provider_to_json_raw_decoded_and_string(self) -> None:
        for item in FIXTURE["providerSerialization"]:
            name = item["name"]
            self.assertEqual(provider_to_json(item["input"]), item["expected"], name)
            decoded = parse_provider_config(item["input"])
            self.assertEqual(provider_to_json(decoded), item["expected"], name)
            self.assertEqual(
                provider_to_json(json.dumps(item["input"], ensure_ascii=False)),
                item["expected"],
                name,
            )

    def test_provider_to_json_rejects_invalid_input(self) -> None:
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: provider_to_json(42),
            "invalid provider type",
        )
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: provider_to_json("{not json"),
            "invalid provider json",
        )

    def test_provider_catalog_to_json(self) -> None:
        for item in FIXTURE["providerCatalogSerialization"]:
            name = item["name"]
            source = item["source"]
            if source is None:
                self.assertEqual(
                    provider_catalog_to_json(item["providers"]),
                    item["expected"],
                    name,
                )
            else:
                self.assertEqual(
                    provider_catalog_to_json(item["providers"], source=source),
                    item["expected"],
                    name,
                )
            decoded = [parse_provider_config(p) for p in item["providers"]]
            self.assertEqual(
                provider_catalog_to_json(decoded, source=source),
                item["expected"],
                name + " decoded",
            )
            self.assertEqual(
                list(item["expected"].keys())[0], "schema_version", name
            )
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: provider_catalog_to_json([], source=123),  # type: ignore[arg-type]
            "invalid source",
        )
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: provider_catalog_to_json("not a list"),  # type: ignore[arg-type]
            "providers not a list",
        )

    def test_connection_config_to_json(self) -> None:
        for item in FIXTURE["connectionSerialization"]:
            name = item["name"]
            self.assertEqual(
                connection_config_to_json(item["input"]), item["expected"], name
            )
            decoded = parse_connection_config(item["input"])
            self.assertEqual(
                connection_config_to_json(decoded), item["expected"], name + " decoded"
            )
            self.assertEqual(
                connection_config_to_json(json.dumps(item["input"], ensure_ascii=False)),
                item["expected"],
                name + " string",
            )

    def test_create_connection_config(self) -> None:
        for item in FIXTURE["connectionCreate"]:
            name = item["name"]
            raw = item["input"]
            provider = raw["provider"]
            if isinstance(provider, dict):
                provider = parse_provider_config(provider)
            kwargs: Dict[str, Any] = {}
            for key in ("endpoint", "model", "params"):
                if key in raw:
                    kwargs[key] = raw[key]
            if "extraHeaders" in raw:
                kwargs["extra_headers"] = raw["extraHeaders"]
            created = create_connection_config(
                provider, raw["apiKey"], **kwargs
            )
            self.assertIsInstance(created, ConnectionConfig)
            self.assertEqual(
                connection_config_to_json(created), item["expected"], name
            )
            with self.assertRaises(dataclasses.FrozenInstanceError, msg=name):
                created.api_key = "changed"  # type: ignore[misc]

        created_nulls = create_connection_config(
            "deepseek", "sk-test", endpoint=None, model=None
        )
        self.assertEqual(
            connection_config_to_json(created_nulls),
            {"provider": "deepseek", "api_key": "sk-test"},
        )
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: create_connection_config(123, "sk"),  # type: ignore[arg-type]
            "invalid provider",
        )
        self.assert_error(
            "INVALID_PROVIDER",
            lambda: create_connection_config("deepseek", 7),  # type: ignore[arg-type]
            "invalid api key",
        )

    def test_update_provider_config(self) -> None:
        for item in FIXTURE["providerPatches"]:
            name = item["name"]
            base_snapshot = copy.deepcopy(item["base"])
            updated = update_provider_config(item["base"], item["patch"])
            self.assertIsInstance(updated, Provider)
            self.assertEqual(provider_to_json(updated), item["expected"], name)
            self.assertEqual(item["base"], base_snapshot, name + " no mutation")
            decoded = parse_provider_config(item["base"])
            self.assertEqual(
                provider_to_json(update_provider_config(decoded, item["patch"])),
                item["expected"],
                name + " decoded",
            )
        for item in FIXTURE["providerPatchErrors"]:
            self.assert_error(
                item["code"],
                lambda item=item: update_provider_config(item["base"], item["patch"]),
                "provider patch error: " + item["name"],
            )

    def test_update_connection_config(self) -> None:
        for item in FIXTURE["connectionPatches"]:
            name = item["name"]
            base_snapshot = copy.deepcopy(item["base"])
            updated = update_connection_config(item["base"], item["patch"])
            self.assertEqual(
                connection_config_to_json(updated), item["expected"], name
            )
            self.assertEqual(item["base"], base_snapshot, name + " no mutation")
            decoded = parse_connection_config(item["base"])
            self.assertEqual(
                connection_config_to_json(
                    update_connection_config(decoded, item["patch"])
                ),
                item["expected"],
                name + " decoded",
            )
        for item in FIXTURE["connectionPatchErrors"]:
            self.assert_error(
                item["code"],
                lambda item=item: update_connection_config(item["base"], item["patch"]),
                "connection patch error: " + item["name"],
            )


class ConfigFileTests(unittest.TestCase):
    def assert_error(self, code: str, fn: Any, label: str) -> None:
        with self.assertRaises(ModelConfigError, msg=label) as ctx:
            fn()
        self.assertEqual(ctx.exception.code, code, label)

    def minimal_raw(self) -> Dict[str, Any]:
        return copy.deepcopy(FIXTURE["providerSerialization"][0]["input"])

    def minimal_expected(self) -> Dict[str, Any]:
        return copy.deepcopy(FIXTURE["providerSerialization"][0]["expected"])

    def full_raw(self) -> Dict[str, Any]:
        return copy.deepcopy(FIXTURE["providerSerialization"][1]["input"])

    def test_connection_file_lifecycle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            path = directory / "nested" / "connection.json"
            item = FIXTURE["connectionSerialization"][1]
            created = create_connection_config_file(path, item["input"])
            self.assertEqual(connection_config_to_json(created), item["expected"])
            text = path.read_text(encoding="utf-8")
            self.assertEqual(text, pretty_json(item["expected"]))
            self.assertIn('\n  "provider"', text)
            self.assertEqual(
                connection_config_to_json(read_connection_config_file(path)),
                item["expected"],
            )
            self.assertEqual(
                connection_config_to_json(read_connection_config_file(str(path))),
                item["expected"],
            )

            self.assert_error(
                "FILE_EXISTS",
                lambda: create_connection_config_file(path, item["input"]),
                "create existing",
            )
            overwritten = create_connection_config_file(
                path,
                {"provider": "deepseek", "api_key": "sk-overwritten"},
                overwrite=True,
                pretty=False,
            )
            expected_overwritten = {
                "provider": "deepseek",
                "api_key": "sk-overwritten",
            }
            self.assertEqual(
                connection_config_to_json(overwritten), expected_overwritten
            )
            compact = path.read_text(encoding="utf-8")
            self.assertEqual(compact, compact_json(expected_overwritten))
            self.assertNotIn("\n", compact)

            written = write_connection_config_file(
                path,
                {
                    "provider": "deepseek",
                    "api_key": "sk-written",
                    "params": {"account_id": "acc"},
                    "extra_headers": {"X-Test": "1"},
                },
            )
            expected_written = {
                "provider": "deepseek",
                "api_key": "sk-written",
                "params": {"account_id": "acc"},
                "extra_headers": {"X-Test": "1"},
            }
            self.assertEqual(connection_config_to_json(written), expected_written)

            updated = update_connection_config_file(
                path,
                {
                    "endpoint": "cn",
                    "model": "deepseek-chat",
                    "params": {"account_id": None, "region": "us"},
                    "extra_headers": {"X-New": "2"},
                },
            )
            expected_updated = {
                "provider": "deepseek",
                "api_key": "sk-written",
                "endpoint": "cn",
                "model": "deepseek-chat",
                "params": {"region": "us"},
                "extra_headers": {"X-Test": "1", "X-New": "2"},
            }
            self.assertEqual(
                connection_config_to_json(updated), expected_updated
            )
            self.assertEqual(
                connection_config_to_json(read_connection_config_file(path)),
                expected_updated,
            )

            cleared = update_connection_config_file(
                path,
                {
                    "endpoint": None,
                    "model": None,
                    "params": None,
                    "extra_headers": None,
                },
                pretty=False,
            )
            expected_cleared = {"provider": "deepseek", "api_key": "sk-written"}
            self.assertEqual(
                connection_config_to_json(cleared), expected_cleared
            )
            compact_cleared = path.read_text(encoding="utf-8")
            self.assertEqual(compact_cleared, compact_json(expected_cleared))
            self.assertNotIn("\n", compact_cleared)

            before_invalid = path.read_text(encoding="utf-8")
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: update_connection_config_file(path, {"endpoint": 5}),
                "invalid patch",
            )
            self.assertEqual(path.read_text(encoding="utf-8"), before_invalid)

    def test_connection_file_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            self.assert_error(
                "IO_ERROR",
                lambda: read_connection_config_file(directory / "missing.json"),
                "missing file",
            )
            self.assert_error(
                "IO_ERROR",
                lambda: create_connection_config_file(
                    directory / "no-parent" / "connection.json",
                    {"provider": "deepseek", "api_key": "sk"},
                    create_directories=False,
                ),
                "missing parent",
            )
            invalid = directory / "invalid.json"
            invalid.write_text("{not json", encoding="utf-8")
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: read_connection_config_file(invalid),
                "invalid json",
            )

    def test_provider_file_lifecycle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            path = directory / "providers" / "minimal.json"
            created = create_provider_config_file(path, self.minimal_raw())
            self.assertEqual(provider_to_json(created), self.minimal_expected())
            self.assertEqual(path.read_text(encoding="utf-8"), pretty_json(self.minimal_expected()))
            self.assertEqual(
                provider_to_json(read_provider_config_file(path)),
                self.minimal_expected(),
            )
            self.assert_error(
                "FILE_EXISTS",
                lambda: create_provider_config_file(path, self.minimal_raw()),
                "provider exists",
            )

            patch_item = FIXTURE["providerPatches"][0]
            updated = update_provider_config_file(path, patch_item["patch"])
            self.assertEqual(provider_to_json(updated), patch_item["expected"])
            self.assertEqual(
                provider_to_json(read_provider_config_file(path)),
                patch_item["expected"],
            )

            unicode_path = directory / "providers" / "full.json"
            create_provider_config_file(
                unicode_path, self.full_raw(), pretty=False
            )
            unicode_text = unicode_path.read_text(encoding="utf-8")
            self.assertIn("完整", unicode_text)
            self.assertNotIn("\\u5b8c", unicode_text)
            self.assertNotIn("\n", unicode_text)
            self.assertEqual(
                unicode_text, compact_json(provider_to_json(self.full_raw()))
            )
            write_provider_config_file(unicode_path, self.minimal_raw())
            self.assertEqual(
                provider_to_json(read_provider_config_file(unicode_path)),
                self.minimal_expected(),
            )

            invalid_path = directory / "invalid.json"
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: create_provider_config_file(invalid_path, {"id": "broken"}),
                "invalid provider",
            )
            self.assertFalse(invalid_path.exists())

    def test_catalog_file_lifecycle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            path = directory / "catalog" / "providers.json"
            minimal = self.minimal_raw()
            second = copy.deepcopy(minimal)
            second["id"] = "minimal_two"
            second["display_name"] = "Minimal Two"
            created = create_provider_catalog_file(
                path, [minimal, second], source="test/catalog"
            )
            self.assertEqual(len(created), 2)
            expected_doc = provider_catalog_to_json(
                [minimal, second], source="test/catalog"
            )
            self.assertEqual(path.read_text(encoding="utf-8"), pretty_json(expected_doc))
            self.assertEqual(
                [p.id for p in read_provider_catalog_file(path)],
                ["minimal", "minimal_two"],
            )
            self.assert_error(
                "FILE_EXISTS",
                lambda: create_provider_catalog_file(path, [minimal]),
                "catalog exists",
            )

            write_provider_catalog_file(path, [minimal])
            without_source = json.loads(path.read_text(encoding="utf-8"))
            self.assertNotIn("source", without_source)
            self.assertEqual(without_source["schema_version"], 1)

            create_provider_catalog_file(
                path, [minimal], source="preserved/source", overwrite=True
            )
            added = set_provider_in_catalog_file(path, second)
            self.assertEqual([p.id for p in added], ["minimal", "minimal_two"])
            doc = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(doc["source"], "preserved/source")
            self.assertEqual(doc["schema_version"], 1)

            replaced = copy.deepcopy(second)
            replaced["homepage"] = "https://replaced.example"
            after_replace = set_provider_in_catalog_file(
                path, replaced, pretty=False
            )
            self.assertEqual(len(after_replace), 2)
            compact_text = path.read_text(encoding="utf-8")
            self.assertNotIn("\n", compact_text)
            doc = json.loads(compact_text)
            self.assertEqual(doc["source"], "preserved/source")
            self.assertEqual(doc["providers"][1]["homepage"], "https://replaced.example")

            after_update = update_provider_in_catalog_file(
                path,
                "minimal",
                {"homepage": "https://updated.example", "description": "Updated catalog provider"},
            )
            self.assertEqual(after_update[0].homepage, "https://updated.example")
            doc = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(doc["source"], "preserved/source")
            self.assertEqual(doc["providers"][0]["description"]["en"], "Updated catalog provider")

            self.assert_error(
                "PROVIDER_NOT_FOUND",
                lambda: update_provider_in_catalog_file(path, "missing", {"homepage": None}),
                "update missing provider",
            )
            self.assert_error(
                "PROVIDER_NOT_FOUND",
                lambda: remove_provider_from_catalog_file(path, "missing"),
                "remove missing provider",
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: update_provider_in_catalog_file(path, 7, {}),  # type: ignore[arg-type]
                "non-string provider id update",
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: remove_provider_from_catalog_file(path, 7),  # type: ignore[arg-type]
                "non-string provider id remove",
            )

            after_remove = remove_provider_from_catalog_file(path, "minimal_two")
            self.assertEqual([p.id for p in after_remove], ["minimal"])
            doc = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(doc["source"], "preserved/source")
            self.assertEqual([p["id"] for p in doc["providers"]], ["minimal"])

    def test_catalog_bare_array_and_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            path = directory / "bare.json"
            path.write_text(
                json.dumps([self.minimal_raw()], ensure_ascii=False), encoding="utf-8"
            )
            self.assertEqual(
                [p.id for p in read_provider_catalog_file(path)], ["minimal"]
            )
            second = self.minimal_raw()
            second["id"] = "minimal_two"
            second["display_name"] = "Minimal Two"
            added = set_provider_in_catalog_file(path, second)
            self.assertEqual([p.id for p in added], ["minimal", "minimal_two"])
            doc = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(doc["schema_version"], 1)
            self.assertNotIn("source", doc)
            self.assertEqual(len(doc["providers"]), 2)

            invalid = directory / "bad.json"
            invalid.write_text("{nope", encoding="utf-8")
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: read_provider_catalog_file(invalid),
                "invalid catalog json",
            )
            self.assert_error(
                "INVALID_PROVIDER",
                lambda: set_provider_in_catalog_file(invalid, self.minimal_raw()),
                "invalid catalog json on set",
            )
            self.assert_error(
                "IO_ERROR",
                lambda: read_provider_catalog_file(directory / "absent.json"),
                "missing catalog",
            )


if __name__ == "__main__":
    unittest.main()

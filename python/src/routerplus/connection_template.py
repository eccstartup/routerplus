"""Built-in Connection Catalog template.

The template is generated from ``catalog/providers.json``: one connection per
built-in provider endpoint, with provider / endpoint / URL selection metadata
only. Every template has an empty ``api_key`` and no ``model``.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Tuple

from .config import ConnectionCatalogEntry, parse_connection_catalog

_TEMPLATE_PATH = Path(__file__).with_name("connection_template.json")


def _load() -> Tuple[ConnectionCatalogEntry, ...]:
    with _TEMPLATE_PATH.open("r", encoding="utf-8") as handle:
        raw = json.load(handle)
    return parse_connection_catalog(raw)


_TEMPLATE: Tuple[ConnectionCatalogEntry, ...] = _load()


def list_connection_catalog_template() -> Tuple[ConnectionCatalogEntry, ...]:
    """All built-in Connection Catalog template entries, in provider catalog order."""
    return _TEMPLATE


__all__ = ["list_connection_catalog_template"]

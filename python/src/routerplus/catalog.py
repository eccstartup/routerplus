"""Provider catalog registry.

The bundled catalog is generated from provider preset YAML files. At runtime a
different catalog (for example one fetched from the static catalog service) can
be installed without replacing the package; every lookup helper reads the
currently active catalog.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Dict, Iterable, List, Optional, Tuple

from .errors import ModelConfigError
from .models import Language, LocalizedText, ModelMatch, Provider, provider_from_json

_CATALOG_PATH = Path(__file__).with_name("catalog.json")


@dataclass(frozen=True)
class CatalogSnapshot:
    """Metadata about the currently active provider catalog."""

    source: str
    url: Optional[str] = None
    fetched_at: Optional[int] = None
    etag: Optional[str] = None
    revision: Optional[str] = None
    stale: bool = False
    error: Optional[str] = None
    provider_count: int = 0
    endpoint_count: int = 0


def _load() -> Tuple[Provider, ...]:
    with _CATALOG_PATH.open("r", encoding="utf-8") as fh:
        raw = json.load(fh)
    return tuple(provider_from_json(item) for item in raw["providers"])


def normalize_provider_id(provider_id: str) -> str:
    """Normalize a provider id: trim, lowercase, turn hyphens into underscores."""
    return provider_id.strip().lower().replace("-", "_")


def _index_providers(providers: Iterable[Provider]) -> Dict[str, Provider]:
    by_id: Dict[str, Provider] = {}
    for provider in providers:
        by_id[provider.id] = provider
        by_id[normalize_provider_id(provider.id)] = provider
    return by_id


def _make_snapshot(
    providers: Tuple[Provider, ...],
    *,
    source: str,
    url: Optional[str] = None,
    fetched_at: Optional[int] = None,
    etag: Optional[str] = None,
    revision: Optional[str] = None,
    stale: bool = False,
    error: Optional[str] = None,
) -> CatalogSnapshot:
    return CatalogSnapshot(
        source=source,
        url=url,
        fetched_at=fetched_at,
        etag=etag,
        revision=revision,
        stale=stale,
        error=error,
        provider_count=len(providers),
        endpoint_count=sum(len(provider.endpoints) for provider in providers),
    )


_BUNDLED_PROVIDERS: Tuple[Provider, ...] = _load()
_PROVIDERS: Tuple[Provider, ...] = _BUNDLED_PROVIDERS
_BY_ID: Dict[str, Provider] = _index_providers(_PROVIDERS)
_SNAPSHOT: CatalogSnapshot = _make_snapshot(_PROVIDERS, source="bundled")


def providers() -> Tuple[Provider, ...]:
    """All providers of the currently active catalog, in catalog order."""
    return _PROVIDERS


def provider_ids() -> List[str]:
    """Provider ids in catalog order."""
    return [p.id for p in _PROVIDERS]


def get_provider(provider_id: str) -> Optional[Provider]:
    """Look up a provider by id (case-insensitive, hyphens accepted as underscores)."""
    if not isinstance(provider_id, str):
        return None
    found = _BY_ID.get(provider_id)
    if found is not None:
        return found
    return _BY_ID.get(normalize_provider_id(provider_id))


def require_provider(provider_id: str) -> Provider:
    """Like :func:`get_provider`, but raises ``PROVIDER_NOT_FOUND`` when unknown."""
    provider = get_provider(provider_id)
    if provider is None:
        raise ModelConfigError(
            "PROVIDER_NOT_FOUND",
            'Unknown provider "%s". Known providers: %s' % (provider_id, ", ".join(provider_ids())),
        )
    return provider


def localized_text(text: LocalizedText, language: Language = "en") -> str:
    """Pick one language from a :class:`LocalizedText` (defaults to English)."""
    return text.get(language)


def find_models(query: str) -> List[ModelMatch]:
    """Search the example models in the currently active catalog.

    Case-insensitive substring match; an empty query returns every known example.
    """
    needle = query.strip().lower()
    matches: List[ModelMatch] = []
    for provider in _PROVIDERS:
        seen = set()
        all_models: List[str] = list(provider.model_discovery.example_models)
        for endpoint in provider.endpoints:
            all_models.extend(endpoint.example_models)
        for model in all_models:
            if model in seen:
                continue
            seen.add(model)
            if needle == "" or needle in model.lower():
                matches.append(
                    ModelMatch(
                        provider_id=provider.id,
                        provider_name=provider.display_name.en,
                        model=model,
                    )
                )
    return matches


def _install_providers(
    parsed: Iterable[Provider],
    *,
    source: str,
    url: Optional[str] = None,
    fetched_at: Optional[int] = None,
    etag: Optional[str] = None,
    revision: Optional[str] = None,
    stale: bool = False,
    error: Optional[str] = None,
) -> CatalogSnapshot:
    """Install an already-decoded provider list (internal; used by the loader)."""
    global _PROVIDERS, _BY_ID, _SNAPSHOT
    new_providers = tuple(parsed)
    new_snapshot = _make_snapshot(
        new_providers,
        source=source,
        url=url,
        fetched_at=fetched_at,
        etag=etag,
        revision=revision,
        stale=stale,
        error=error,
    )
    _PROVIDERS = new_providers
    _BY_ID = _index_providers(new_providers)
    _SNAPSHOT = new_snapshot
    return new_snapshot


def install_provider_catalog(
    document: Any,
    *,
    source: str = "custom",
    url: Optional[str] = None,
    fetched_at: Optional[int] = None,
    etag: Optional[str] = None,
    revision: Optional[str] = None,
    stale: bool = False,
    error: Optional[str] = None,
) -> CatalogSnapshot:
    """Make a catalog document (shared snake_case format) the active catalog.

    Parse/validation failures raise ``INVALID_PROVIDER`` and leave the active
    catalog untouched. After success, ``providers``, ``get_provider``,
    ``resolve_connection`` and the other helpers use the new data.
    """
    from .config import parse_provider_catalog

    return _install_providers(
        parse_provider_catalog(document),
        source=source,
        url=url,
        fetched_at=fetched_at,
        etag=etag,
        revision=revision,
        stale=stale,
        error=error,
    )


def catalog_snapshot() -> CatalogSnapshot:
    """Metadata for the catalog currently used by the lookup/resolve helpers."""
    return _SNAPSHOT


def reset_provider_catalog() -> CatalogSnapshot:
    """Restore the provider catalog bundled with this package."""
    return _install_providers(_BUNDLED_PROVIDERS, source="bundled")


__all__ = [
    "CatalogSnapshot",
    "providers",
    "provider_ids",
    "get_provider",
    "require_provider",
    "normalize_provider_id",
    "localized_text",
    "find_models",
    "install_provider_catalog",
    "catalog_snapshot",
    "reset_provider_catalog",
]

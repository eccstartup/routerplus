"""Built-in provider catalog, generated from provider preset YAML files."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from .errors import ModelConfigError
from .models import Language, LocalizedText, ModelMatch, Provider, provider_from_json

_CATALOG_PATH = Path(__file__).with_name("catalog.json")


def _load() -> Tuple[Provider, ...]:
    with _CATALOG_PATH.open("r", encoding="utf-8") as fh:
        raw = json.load(fh)
    return tuple(provider_from_json(item) for item in raw["providers"])


_PROVIDERS: Tuple[Provider, ...] = _load()


def normalize_provider_id(provider_id: str) -> str:
    """Normalize a provider id: trim, lowercase, turn hyphens into underscores."""
    return provider_id.strip().lower().replace("-", "_")


_BY_ID: Dict[str, Provider] = {}
for _provider in _PROVIDERS:
    _BY_ID[_provider.id] = _provider
    _BY_ID[normalize_provider_id(_provider.id)] = _provider


def providers() -> Tuple[Provider, ...]:
    """All built-in providers in alphabetical order."""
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
    """Search the example models shipped with the catalog.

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


__all__ = [
    "providers",
    "provider_ids",
    "get_provider",
    "require_provider",
    "normalize_provider_id",
    "localized_text",
    "find_models",
]

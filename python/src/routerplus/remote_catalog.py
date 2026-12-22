"""Config-driven provider catalog loading.

The provider catalog is data, not code: it is published as a static JSON file
(GitHub Pages). Applications call :func:`refresh_provider_catalog` at startup
and keep using the normal lookup / resolve / list_models functions -- no new
routerplus release is needed when the catalog changes.

Resolution order on refresh:

1. fresh local cache (unless ``force``)
2. network (conditional GET with ETag; 304 reuses the cache)
3. stale local cache (network / validation failure)
4. the catalog already active in this process (bundled or earlier)
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Dict, Mapping, Optional, Union
from urllib import error as urlerror
from urllib import request as urlrequest

from .catalog import (
    CatalogSnapshot,
    _install_providers,
    catalog_snapshot,
    providers as active_providers,
)
from .errors import ModelConfigError

#: The published catalog used when no explicit ``url`` is given.
DEFAULT_CATALOG_URL = "https://eccstartup.github.io/routerplus/catalog.json"

_CACHE_VERSION = 1
_DEFAULT_TTL_SECONDS = 6 * 60 * 60
_DEFAULT_TIMEOUT_SECONDS = 10.0
_MAX_CATALOG_BYTES = 10 * 1024 * 1024


@dataclass
class _HttpResult:
    """Response returned by the built-in urllib fetcher."""

    status: int
    headers: Mapping[str, str]
    _body: str

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 300

    def text(self) -> str:
        return self._body


def _header_value(headers: Any, name: str) -> Optional[str]:
    if headers is None:
        return None
    lower = name.lower()
    if isinstance(headers, Mapping):
        for key, value in headers.items():
            if str(key).lower() == lower:
                return str(value)
    getter = getattr(headers, "get", None)
    if callable(getter):
        try:
            value = getter(name)
        except Exception:  # pragma: no cover - defensive against exotic header bags
            value = None
        if value is not None:
            return str(value)
    return None


def _validate_catalog_url(url: str) -> None:
    if url.lower().startswith("https://"):
        return
    if re.match(r"^http://(localhost|127\.0\.0\.1|\[::1\])(?::\d+)?(?:/|$)", url, re.IGNORECASE):
        return
    raise ModelConfigError(
        "INVALID_PARAM",
        'Catalog URL must use https (got "%s"); plain http is only allowed for localhost development' % url,
    )


def _make_default_fetch(timeout_seconds: float) -> Callable[[str, Mapping[str, Any]], _HttpResult]:
    def fetch(url: str, init: Mapping[str, Any]) -> _HttpResult:
        headers = dict((init or {}).get("headers") or {})
        request = urlrequest.Request(url, headers=headers, method="GET")
        try:
            response = urlrequest.urlopen(request, timeout=timeout_seconds)  # nosec - URL is the configured catalog
            with response:
                status = int(getattr(response, "status", None) or response.getcode() or 200)
                response_headers = dict(response.headers.items())
                body = response.read(_MAX_CATALOG_BYTES + 1)
        except urlerror.HTTPError as exc:
            status = int(exc.code)
            response_headers = dict(exc.headers.items()) if exc.headers is not None else {}
            body = b"" if status == 304 else exc.read(_MAX_CATALOG_BYTES + 1)
            exc.close()
        except Exception as exc:
            raise ModelConfigError("HTTP_ERROR", "Provider catalog request failed: %s" % exc) from exc
        if len(body) > _MAX_CATALOG_BYTES:
            raise ModelConfigError(
                "INVALID_RESPONSE",
                "Catalog response is too large (limit %d bytes)" % _MAX_CATALOG_BYTES,
            )
        return _HttpResult(status=status, headers=response_headers, _body=body.decode("utf-8", errors="replace"))

    return fetch


def _read_cache(path: Path, url: str) -> Optional[Dict[str, Any]]:
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(raw, dict):
        return None
    if raw.get("cache_version") != _CACHE_VERSION or raw.get("url") != url:
        return None
    fetched_at = raw.get("fetched_at")
    if isinstance(fetched_at, bool) or not isinstance(fetched_at, (int, float)):
        return None
    etag = raw.get("etag")
    if etag is not None and not isinstance(etag, str):
        return None
    revision = raw.get("revision")
    if revision is not None and not isinstance(revision, str):
        return None
    if "catalog" not in raw:
        return None
    return {
        "url": url,
        "etag": etag,
        "fetched_at": int(fetched_at),
        "revision": revision,
        "catalog": raw["catalog"],
    }


def _write_cache(path: Path, entry: Mapping[str, Any]) -> None:
    payload = {
        "cache_version": _CACHE_VERSION,
        "url": entry["url"],
        "etag": entry.get("etag"),
        "fetched_at": entry["fetched_at"],
        "revision": entry.get("revision"),
        "catalog": entry["catalog"],
    }
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_name("%s.%d.tmp" % (path.name, os.getpid()))
        tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        os.replace(tmp, path)
    except OSError:
        # Caching is best-effort; a read-only filesystem must not break the call.
        pass


def _install_cache_entry(entry: Mapping[str, Any], url: str, stale: bool, error: Optional[str]) -> CatalogSnapshot:
    from .config import parse_provider_catalog

    parsed = parse_provider_catalog(entry["catalog"])
    return _install_providers(
        parsed,
        source="cache",
        url=url,
        fetched_at=entry.get("fetched_at"),
        etag=entry.get("etag"),
        revision=entry.get("revision"),
        stale=stale,
        error=error,
    )


def _error_message(error: BaseException) -> str:
    return str(error)


def refresh_provider_catalog(
    *,
    url: str = DEFAULT_CATALOG_URL,
    fetch: Optional[Callable[[str, Mapping[str, Any]], Any]] = None,
    cache_path: Union[str, "os.PathLike[str]", None] = None,
    ttl_seconds: float = _DEFAULT_TTL_SECONDS,
    timeout_seconds: float = _DEFAULT_TIMEOUT_SECONDS,
    force: bool = False,
    fallback: bool = True,
) -> CatalogSnapshot:
    """Fetch the latest provider catalog and make it active.

    Returns metadata for the catalog now in use. The function does not raise
    when a usable fallback exists (the default). After it returns, ``providers``,
    ``get_provider``, ``resolve_connection``, ``find_models``, ``list_models``
    and the other helpers all use the installed catalog.

    ``fetch`` follows the same convention as the rest of the package:
    ``fetch(url, {"method": "GET", "headers": {...}})`` returns an object with
    ``status``, ``headers`` and ``text()``.
    """
    cache_file = Path(cache_path) if cache_path is not None else None
    now = lambda: int(time.time())

    cache: Optional[Dict[str, Any]] = None
    last_error: Optional[BaseException] = None

    try:
        _validate_catalog_url(url)
        if cache_file is not None:
            cache = _read_cache(cache_file, url)

        if cache is not None and not force and ttl_seconds > 0 and now() - cache["fetched_at"] < ttl_seconds:
            try:
                return _install_cache_entry(cache, url, False, None)
            except Exception as exc:
                last_error = exc
                cache = None

        fetch_impl = fetch if fetch is not None else _make_default_fetch(timeout_seconds)
        headers: Dict[str, str] = {"accept": "application/json", "cache-control": "no-cache"}
        if cache is not None and cache.get("etag"):
            headers["if-none-match"] = str(cache["etag"])
        response = fetch_impl(url, {"method": "GET", "headers": headers})
        status = int(getattr(response, "status", 0) or 0)

        if status == 304:
            if cache is None:
                raise ModelConfigError(
                    "HTTP_ERROR", "Catalog server returned HTTP 304 without a cached copy"
                )
            updated = dict(cache)
            updated["fetched_at"] = now()
            snapshot = _install_cache_entry(updated, url, False, None)
            if cache_file is not None:
                _write_cache(cache_file, updated)
            return snapshot
        if not (200 <= status < 300):
            raise ModelConfigError("HTTP_ERROR", "Catalog request failed with HTTP %d" % status)

        text = response.text()
        if isinstance(text, bytes):
            text = text.decode("utf-8", errors="replace")
        if not isinstance(text, str) or len(text.encode("utf-8")) > _MAX_CATALOG_BYTES:
            raise ModelConfigError(
                "INVALID_RESPONSE",
                "Catalog response is too large (limit %d bytes)" % _MAX_CATALOG_BYTES,
            )
        try:
            document = json.loads(text)
        except ValueError as exc:
            raise ModelConfigError("INVALID_RESPONSE", "Catalog response is not valid JSON: %s" % exc) from exc

        from .config import parse_provider_catalog

        parsed = parse_provider_catalog(document)
        revision = hashlib.sha256(text.encode("utf-8")).hexdigest()
        etag = _header_value(getattr(response, "headers", None), "etag")
        fetched_at = now()
        snapshot = _install_providers(
            parsed,
            source="network",
            url=url,
            fetched_at=fetched_at,
            etag=etag,
            revision=revision,
            stale=False,
            error=None,
        )
        if cache_file is not None:
            _write_cache(
                cache_file,
                {
                    "url": url,
                    "etag": etag,
                    "fetched_at": fetched_at,
                    "revision": revision,
                    "catalog": document,
                },
            )
        return snapshot
    except Exception as exc:  # noqa: BLE001 - every failure is eligible for fallback
        last_error = exc

    message = _error_message(last_error) if last_error is not None else "unknown error"

    if cache is not None:
        try:
            return _install_cache_entry(cache, url, True, message)
        except Exception as exc:  # noqa: BLE001
            last_error = exc

    if fallback:
        current = catalog_snapshot()
        return _install_providers(
            active_providers(),
            source=current.source,
            url=current.url,
            fetched_at=current.fetched_at,
            etag=current.etag,
            revision=current.revision,
            stale=True,
            error=message,
        )

    if isinstance(last_error, ModelConfigError):
        raise last_error
    raise ModelConfigError("HTTP_ERROR", "Provider catalog refresh failed: %s" % message)


__all__ = ["DEFAULT_CATALOG_URL", "refresh_provider_catalog"]

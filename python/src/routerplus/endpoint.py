"""Generic, config-driven endpoint calls for non-chat families.

routerplus's typed chat layer (``call_model`` / ``stream_model``) only
understands chat requests. Every other family (embeddings, rerank, image,
speech, video, OCR, ...) has its own request and response shape, so the library
does not try to invent a unified type for it. Instead :func:`call_endpoint`
sends a request to the URL and auth headers already resolved from the catalog
and returns the raw response bytes. The caller supplies the family-specific
payload; the catalog (and therefore new providers/models) still updates without
a new routerplus release.
"""

from __future__ import annotations

import json as _json
from dataclasses import dataclass
from types import MappingProxyType
from typing import Any, Callable, Mapping, Optional, Union
from urllib import error as urlerror
from urllib import parse as urlparse
from urllib import request as urlrequest

from .errors import ModelConfigError
from .models import Connection

_UNSET = object()

Headers = Mapping[str, str]


@dataclass
class EndpointFetchResponse:
    """Response returned by the built-in urllib endpoint fetcher."""

    status: int
    body: bytes
    headers: Mapping[str, str]

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 300

    def text(self) -> str:
        return self.body.decode("utf-8", errors="replace")


EndpointFetch = Callable[[str, Mapping[str, Any]], Any]


@dataclass(frozen=True)
class EndpointResponse:
    """A raw endpoint response. Non-2xx responses are returned, not raised."""

    status: int
    body: bytes
    headers: Headers

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 300

    def text(self, encoding: str = "utf-8", errors: str = "replace") -> str:
        """Decode the body as text."""
        return self.body.decode(encoding, errors=errors)

    def json(self) -> Any:
        """Parse the body as JSON (raises ``ValueError`` on invalid JSON)."""
        return _json.loads(self.body.decode("utf-8"))


def _delete_header(headers: dict, name: str) -> None:
    lower = name.lower()
    for key in list(headers):
        if key.lower() == lower:
            del headers[key]


def _set_header(headers: dict, name: str, value: str) -> None:
    _delete_header(headers, name)
    headers[name] = value


def _has_header(headers: Mapping[str, str], name: str) -> bool:
    lower = name.lower()
    return any(str(key).lower() == lower for key in headers)


def _headers_dict(headers: Any) -> dict:
    if headers is None:
        return {}
    if isinstance(headers, Mapping):
        return {str(key): str(value) for key, value in headers.items()}
    items = getattr(headers, "items", None)
    if callable(items):
        try:
            return {str(key): str(value) for key, value in items()}
        except Exception:  # pragma: no cover - exotic header bags
            return {}
    return {}


def _append_query(url: str, query: Optional[Mapping[str, str]]) -> str:
    if not query:
        return url
    encoded = urlparse.urlencode([(str(key), str(value)) for key, value in query.items()])
    if not encoded:
        return url
    hash_index = url.find("#")
    suffix = "" if hash_index == -1 else url[hash_index:]
    base = url if hash_index == -1 else url[:hash_index]
    return "%s%s%s%s" % (base, "&" if "?" in base else "?", encoded, suffix)


def _default_fetch(url: str, init: Mapping[str, Any]) -> EndpointFetchResponse:
    body = init.get("body")
    headers = dict(init.get("headers") or {})
    method = str(init.get("method") or "POST")
    request = urlrequest.Request(url, data=body, headers=headers, method=method)
    try:
        with urlrequest.urlopen(request) as response:  # nosec - URL comes from the resolved catalog
            status = int(getattr(response, "status", None) or response.getcode() or 200)
            return EndpointFetchResponse(
                status=status,
                body=response.read(),
                headers=_headers_dict(response.headers),
            )
    except urlerror.HTTPError as exc:
        return EndpointFetchResponse(
            status=int(exc.code),
            body=exc.read(),
            headers=_headers_dict(exc.headers),
        )
    except Exception as exc:
        raise ModelConfigError("HTTP_ERROR", "Endpoint request failed: %s" % exc) from exc


def call_endpoint(
    connection: Connection,
    *,
    method: str = "POST",
    headers: Optional[Mapping[str, str]] = None,
    json: Any = _UNSET,
    body: Union[str, bytes, bytearray, None] = None,
    query: Optional[Mapping[str, str]] = None,
    fetch: Optional[EndpointFetch] = None,
) -> EndpointResponse:
    """Send one HTTP request to the endpoint described by a resolved connection.

    The connection supplies the URL, endpoint-specific headers and auth; the
    caller supplies the family-specific payload (``json=`` or raw ``body=``).
    This is the generic path for non-chat families — it does not interpret the
    response. Non-2xx responses are returned (check ``response.ok``), not raised.

    ``fetch`` follows the package's fetch convention:
    ``fetch(url, {"method": ..., "headers": {...}, "body": b"..."})`` returns an
    object with ``status``, ``headers`` and ``body`` bytes (or ``read()``/``text()``).
    """
    if json is not _UNSET and body is not None:
        raise ModelConfigError("INVALID_PARAM", "Pass either json or body, not both")

    out_headers = {str(key): str(value) for key, value in connection.headers.items()}
    # Connection.headers is prepared for the chat JSON pipeline; a generic
    # endpoint call decides its own content type.
    _delete_header(out_headers, "content-type")
    for name, value in (headers or {}).items():
        _set_header(out_headers, str(name), str(value))

    body_bytes: Optional[bytes] = None
    if json is not _UNSET:
        body_bytes = _json.dumps(json, ensure_ascii=False).encode("utf-8")
        if not _has_header(out_headers, "content-type"):
            _set_header(out_headers, "content-type", "application/json")
    elif body is not None:
        body_bytes = body.encode("utf-8") if isinstance(body, str) else bytes(body)

    url = _append_query(connection.url, query)
    fetch_impl = fetch if fetch is not None else _default_fetch
    init: dict = {"method": method.upper(), "headers": out_headers}
    if body_bytes is not None:
        init["body"] = body_bytes
    try:
        response = fetch_impl(url, init)
    except ModelConfigError:
        raise
    except Exception as exc:
        raise ModelConfigError("HTTP_ERROR", "Endpoint request failed: %s" % exc) from exc

    status = int(getattr(response, "status", 0) or 0)
    raw = getattr(response, "body", None)
    if raw is None and hasattr(response, "read"):
        raw = response.read()
    if raw is None and hasattr(response, "text"):
        raw = response.text()
    if raw is None:
        raw = b""
    if isinstance(raw, str):
        raw = raw.encode("utf-8")
    response_headers = _headers_dict(getattr(response, "headers", None))
    return EndpointResponse(status=status, body=bytes(raw), headers=MappingProxyType(response_headers))


__all__ = ["EndpointFetchResponse", "EndpointFetch", "EndpointResponse", "call_endpoint"]

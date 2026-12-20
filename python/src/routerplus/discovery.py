"""Model discovery: parse model-list responses and fetch them."""

from __future__ import annotations

import json
from typing import Any, Callable, Dict, List, Mapping, Optional, Union
from urllib import error as urlerror
from urllib import request as urlrequest

from .connection import resolve_connection_for_discovery
from .errors import ModelConfigError
from .models import Connection, ModelInfo, ResolveOptions


class FetchResponse:
    """Minimal response wrapper used by the default urllib-based fetcher."""

    def __init__(self, status: int, body: str) -> None:
        self.status = status
        self._body = body

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 300

    def text(self) -> str:
        return self._body


FetchLike = Callable[[str, Optional[Mapping[str, Any]]], Any]


def _invalid(message: str) -> ModelConfigError:
    return ModelConfigError("INVALID_RESPONSE", message)


def _parse_openai_envelope(root: Mapping[str, Any]) -> List[ModelInfo]:
    data = root.get("data")
    if not isinstance(data, list) or len(data) == 0:
        raise _invalid('OpenAI envelope: expected a non-empty "data" array')
    models: List[ModelInfo] = []
    for item in data:
        if not isinstance(item, dict):
            continue
        if isinstance(item.get("id"), str):
            model_id: Optional[str] = item["id"]
        elif isinstance(item.get("model"), str):
            model_id = item["model"]
        else:
            model_id = None
        if model_id is None:
            continue
        display_name = item.get("display_name")
        models.append(
            ModelInfo(id=model_id, display_name=display_name if isinstance(display_name, str) else None)
        )
    if len(models) == 0:
        raise _invalid("OpenAI envelope: no model ids could be parsed")
    return models


def _parse_gemini_envelope(root: Mapping[str, Any]) -> List[ModelInfo]:
    arr = root.get("models")
    if not isinstance(arr, list):
        raise _invalid('Gemini envelope: missing "models" array')
    models: List[ModelInfo] = []
    for item in arr:
        if not isinstance(item, dict):
            continue
        name = item.get("name") if isinstance(item.get("name"), str) else ""
        if name == "":
            continue
        methods = item.get("supportedGenerationMethods")
        supports_generate = isinstance(methods, list) and any(m == "generateContent" for m in methods)
        if not supports_generate:
            continue
        model_id = name[len("models/") :] if name.startswith("models/") else name
        display_name = item.get("displayName")
        models.append(
            ModelInfo(id=model_id, display_name=display_name if isinstance(display_name, str) else None)
        )
    if len(models) == 0:
        raise _invalid("Gemini envelope: no models supporting generateContent")
    return models


def _parse_cloudflare_envelope(root: Mapping[str, Any]) -> List[ModelInfo]:
    arr = root.get("result")
    if not isinstance(arr, list):
        raise _invalid('Cloudflare envelope: missing "result" array')
    models: List[ModelInfo] = []
    for item in arr:
        if not isinstance(item, dict):
            continue
        task = item.get("task")
        if not isinstance(task, dict) or task.get("name") != "Text Generation":
            continue
        name = item.get("name")
        if not isinstance(name, str):
            continue
        # Clef is a System One decision model, LoRA bases need an adapter — neither works on chat.
        if name.startswith("@cf/cloudflare/clef") or name.endswith("-lora"):
            continue
        models.append(ModelInfo(id=name, display_name=None))
    if len(models) == 0:
        raise _invalid("Cloudflare envelope: no text-generation chat models found")
    return models


def parse_models_response(body: Union[str, Any], envelope: str) -> List[ModelInfo]:
    """Parse a provider's model-list response (raw JSON text or a parsed object)."""
    parsed: Any = body
    if isinstance(body, str):
        try:
            parsed = json.loads(body)
        except ValueError as exc:
            raise ModelConfigError("INVALID_RESPONSE", "Response is not valid JSON: %s" % exc) from exc
    if not isinstance(parsed, dict):
        raise _invalid("Response must be a JSON object")
    if envelope == "openai":
        return _parse_openai_envelope(parsed)
    if envelope == "gemini":
        return _parse_gemini_envelope(parsed)
    if envelope == "cloudflare":
        return _parse_cloudflare_envelope(parsed)
    raise _invalid('Unknown models envelope "%s"' % envelope)


def _default_fetch(url: str, init: Optional[Mapping[str, Any]] = None) -> FetchResponse:
    init = init or {}
    headers: Dict[str, str] = dict(init.get("headers") or {})
    method = str(init.get("method") or "GET")
    request = urlrequest.Request(url, headers=headers, method=method)
    try:
        with urlrequest.urlopen(request) as response:  # nosec - URL comes from the catalog
            status = getattr(response, "status", None) or response.getcode() or 200
            body = response.read().decode("utf-8", errors="replace")
            return FetchResponse(int(status), body)
    except urlerror.HTTPError as exc:
        try:
            body = exc.read().decode("utf-8", errors="replace")
        except Exception:  # pragma: no cover - body unavailable
            body = ""
        return FetchResponse(int(exc.code), body)
    except Exception as exc:
        raise ModelConfigError("HTTP_ERROR", "Model discovery request failed: %s" % exc) from exc


def list_models_from_connection(
    connection: Connection, fetch_impl: Optional[FetchLike] = None
) -> List[ModelInfo]:
    """Fetch the model list for an already-resolved connection using its discovery config."""
    target = connection.model_discovery
    if target is None:
        raise ModelConfigError(
            "MODEL_DISCOVERY_UNAVAILABLE",
            'Provider "%s" (endpoint "%s") has no automatic model discovery; '
            "use exampleModels or pass a model explicitly"
            % (connection.provider_id, connection.endpoint_id),
        )
    fetcher = fetch_impl if fetch_impl is not None else _default_fetch
    response = fetcher(target.url, {"method": "GET", "headers": dict(target.headers)})
    if not response.ok:
        raise ModelConfigError(
            "HTTP_ERROR", "Model discovery request failed with HTTP %s" % response.status
        )
    text = response.text()
    if isinstance(text, bytes):
        text = text.decode("utf-8", errors="replace")
    return parse_models_response(text, target.envelope)


def list_models(options: ResolveOptions, fetch_impl: Optional[FetchLike] = None) -> List[ModelInfo]:
    """Resolve options and fetch the provider's model list in one call."""
    return list_models_from_connection(resolve_connection_for_discovery(options), fetch_impl)


__all__ = [
    "FetchResponse",
    "FetchLike",
    "parse_models_response",
    "list_models_from_connection",
    "list_models",
]

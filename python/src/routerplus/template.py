"""URL templates and placeholders for provider presets.

- User-supplied ``urlParams`` (``{account_id}``) are resolved once per connection.
- Reserved ``{model}`` (in ``messagesPath``) and ``{api_key}`` (in header values)
  are filled from the explicit ``model`` / ``apiKey`` options.
"""

from __future__ import annotations

import re
from typing import List, Mapping

RESERVED_MODEL = "model"
RESERVED_API_KEY = "api_key"

_IDENT_RE = re.compile(r"[a-z_]+")


def _is_ident(name: str) -> bool:
    return bool(name) and _IDENT_RE.fullmatch(name) is not None


def placeholders(template: str) -> List[str]:
    """All ``{lowercase_ident}`` placeholders in a template, in order of appearance."""
    out: List[str] = []
    rest = template
    while True:
        start = rest.find("{")
        if start == -1:
            break
        after = rest[start + 1 :]
        end = after.find("}")
        if end == -1:
            break
        name = after[:end]
        if _is_ident(name):
            out.append(name)
            rest = after[end + 1 :]
        else:
            rest = after
    return out


def resolve_template(template: str, params: Mapping[str, str]) -> str:
    """Replace every ``{key}`` for keys present in ``params``; unknown placeholders stay intact."""
    out = template
    for key in sorted(params.keys()):
        out = out.replace("{%s}" % key, params[key])
    return out


def fill_model(template: str, model: str) -> str:
    return template.replace("{%s}" % RESERVED_MODEL, model)


def fill_api_key(template: str, api_key: str) -> str:
    return template.replace("{%s}" % RESERVED_API_KEY, api_key)


def join_base_path(base: str, path: str) -> str:
    """Join a base URL and a path, normalizing slashes."""
    trimmed_base = base.rstrip("/")
    if path.startswith("/"):
        return trimmed_base + path
    return trimmed_base + "/" + path


__all__ = [
    "RESERVED_MODEL",
    "RESERVED_API_KEY",
    "placeholders",
    "resolve_template",
    "fill_model",
    "fill_api_key",
    "join_base_path",
]


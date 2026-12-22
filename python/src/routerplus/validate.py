"""Semantic validation for provider presets."""

from __future__ import annotations

import re
from typing import List, Optional, Set, Tuple

from .connection import AUTH_TYPES, params_used
from .models import Provider
from .template import RESERVED_API_KEY, RESERVED_MODEL, placeholders

_AUTH_TYPE_SET = set(AUTH_TYPES)
_ENDPOINT_PROTOCOLS = {"messages", "systemone", "other"}
_ENDPOINT_FAMILIES = {
    "chat",
    "realtime",
    "speech_to_text",
    "speech_translation",
    "text_to_speech",
    "embeddings",
    "rerank",
    "image_generation",
    "image_edit",
    "video_generation",
    "music_generation",
    "moderation",
    "ocr",
    "3d_generation",
    "other",
}
_ENDPOINT_TRANSPORTS = {"http", "websocket"}
_SYSTEMONE_WIRES = {"standard", "cloudflare_run"}
_ENVELOPES = {"openai", "gemini", "cloudflare"}
_BALANCE_PARSERS = {"deepseek", "openrouter", "json"}
_BALANCE_UNITS = {"USD", "CNY", "tokens", "credits"}
_SERVER_TOOLS = {"web_search"}
_FIELD_CHARS = set("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-")
_IDENT_RE = re.compile(r"[a-z_]+")
_DIGITS_RE = re.compile(r"[0-9]+")


def validate_json_path(path: str) -> Optional[str]:
    """Validate the ``$``-rooted JSON path subset (e.g. ``$.data.list[0].n``).

    Returns ``None`` when valid, otherwise a human-readable problem.
    """
    if not path.startswith("$"):
        return "path must start with $: %s" % path
    rest = path[1:]
    i = 0
    segments = 0
    while i < len(rest):
        ch = rest[i]
        if ch == ".":
            start = i + 1
            j = start
            while j < len(rest) and rest[j] in _FIELD_CHARS:
                j += 1
            if j == start:
                return "empty field name in %s" % path
            segments += 1
            i = j
        elif ch == "[":
            close = rest.find("]", i)
            if close == -1:
                return "unclosed [ in %s" % path
            inner = rest[i + 1 : close]
            if _DIGITS_RE.fullmatch(inner) is None:
                return "bad index in %s" % path
            segments += 1
            i = close + 1
        else:
            return "unexpected character in %s" % path
    if segments > 16:
        return "path too deep: %s" % path
    return None


def validate_provider(provider: Provider) -> List[str]:
    """Validate cross-field constraints the YAML schema cannot express.

    Returns a list of human-readable problems; an empty list means valid.
    """
    problems: List[str] = []

    def fail(message: str) -> None:
        problems.append(message)

    if not provider.id or provider.id.strip() == "":
        fail("id must be non-empty")
    if len(provider.endpoints) == 0:
        fail("endpoints must contain at least one endpoint")
    if provider.auth.type not in _AUTH_TYPE_SET:
        fail('invalid auth.type "%s"' % provider.auth.type)
    if not provider.auth.header_name:
        fail("auth.header_name must be non-empty")
    if provider.auth.header_format not in ("raw", "bearer", "token", "key"):
        fail('invalid auth.header_format "%s"' % provider.auth.header_format)

    # Endpoint ids unique + default endpoint exists.
    endpoint_ids: Set[str] = set()
    for e in provider.endpoints:
        if not e.id:
            fail("endpoint id must be non-empty")
        if e.id in endpoint_ids:
            fail('endpoint id "%s" is duplicated' % e.id)
        endpoint_ids.add(e.id)
        if e.protocol not in _ENDPOINT_PROTOCOLS:
            fail('endpoint "%s": invalid protocol "%s"' % (e.id, e.protocol))
        if e.systemone_wire not in _SYSTEMONE_WIRES:
            fail('endpoint "%s": invalid systemone_wire "%s"' % (e.id, e.systemone_wire))
        if e.family not in _ENDPOINT_FAMILIES:
            fail('endpoint "%s": invalid family "%s"' % (e.id, e.family))
        if e.transport not in _ENDPOINT_TRANSPORTS:
            fail('endpoint "%s": invalid transport "%s"' % (e.id, e.transport))
        if e.family != "chat" and (not e.api_style or e.api_style.strip() == ""):
            fail('endpoint "%s": non-chat family "%s" requires api_style' % (e.id, e.family))
        if e.protocol == "other" and (not e.api_style or e.api_style.strip() == ""):
            fail('endpoint "%s": protocol other requires api_style' % e.id)
        if e.auth is not None:
            if e.auth.type not in _AUTH_TYPE_SET:
                fail('endpoint "%s": invalid auth.type "%s"' % (e.id, e.auth.type))
            if not e.auth.header_name:
                fail('endpoint "%s": auth.header_name must be non-empty' % e.id)
    if provider.default_endpoint is not None and provider.default_endpoint not in endpoint_ids:
        fail('default_endpoint "%s" is not one of endpoints[].id' % provider.default_endpoint)
    md = provider.model_discovery
    if md.envelope is not None and md.envelope not in _ENVELOPES:
        fail('invalid model_discovery.envelope "%s"' % md.envelope)
    if not isinstance(md.cache_ttl_hours, int) or isinstance(md.cache_ttl_hours, bool) or md.cache_ttl_hours < 0:
        fail("model_discovery.cache_ttl_hours must be a non-negative integer")

    # 1. url_params declarations.
    declared: Set[str] = set()
    for param in provider.url_params:
        ok_ident = _IDENT_RE.fullmatch(param.id) is not None
        if not ok_ident or param.id in (RESERVED_MODEL, RESERVED_API_KEY):
            fail(
                'url_params "%s": id must use lowercase letters and underscores only, '
                "and cannot be the reserved name model / api_key" % param.id
            )
        if param.id in declared:
            fail('url_params "%s" is declared more than once' % param.id)
        try:
            re.compile(param.pattern)
        except re.error:
            fail('url_params "%s": pattern is not a valid regular expression' % param.id)
        declared.add(param.id)

    # 2. Every placeholder is declared, or a reserved name in its allowed place.
    def check(where: str, template: str, allow: Optional[str] = None) -> None:
        for name in placeholders(template):
            if name in declared or (allow is not None and allow == name):
                continue
            fail("%s: placeholder {%s} is not declared in url_params or is not allowed here" % (where, name))

    for e in provider.endpoints:
        endpoint_auth = e.auth if e.auth is not None else provider.auth
        if e.protocol == "systemone" and endpoint_auth.type != "api_key":
            fail('endpoint "%s": protocol systemone is only allowed when auth.type = api_key' % e.id)
        if e.systemone_wire != "standard" and e.protocol != "systemone":
            fail('endpoint "%s": systemone_wire is only allowed on protocol: systemone endpoints' % e.id)
        for name in placeholders(e.base_url):
            if name not in declared and name != RESERVED_API_KEY:
                fail(
                    'endpoint "%s" base_url: placeholder {%s} is not declared in url_params or is not allowed here'
                    % (e.id, name)
                )
        for name in placeholders(e.path):
            if name not in declared and name not in (RESERVED_MODEL, RESERVED_API_KEY):
                fail(
                    'endpoint "%s" path: placeholder {%s} is not declared in url_params or is not allowed here'
                    % (e.id, name)
                )
        for k, v in e.headers.items():
            check('endpoint "%s" header %s' % (e.id, k), v, RESERVED_API_KEY)
    for k, v in provider.required_headers.items():
        check("required_headers %s" % k, v, RESERVED_API_KEY)
    if md.url is not None:
        check("model_discovery.url", md.url)

    # 3. balance_discovery.
    b = provider.balance_discovery
    if b is not None:
        if b.parser not in _BALANCE_PARSERS:
            fail('balance_discovery: unknown parser "%s"' % b.parser)
        if b.parser == "json":
            if b.json is None:
                fail("balance_discovery: parser json requires json extraction rules")
            else:
                j = b.json
                paths: Tuple[Tuple[str, Optional[str]], ...] = (
                    ("remaining", j.remaining),
                    ("used", j.used),
                    ("available", j.available),
                )
                for name, path in paths:
                    if path is None:
                        continue
                    err = validate_json_path(path)
                    if err is not None:
                        fail("balance_discovery.json.%s: %s" % (name, err))
                if j.divisor is not None and not (j.divisor > 0 and j.divisor != float("inf")):
                    fail("balance_discovery.json.divisor must be a positive number")
                if j.unit not in _BALANCE_UNITS:
                    fail("balance_discovery.json.unit must be one of %s" % " / ".join(sorted(_BALANCE_UNITS)))
        elif b.json is not None:
            fail("balance_discovery.json is only allowed together with parser: json")

    # 4. server_tools.
    if len(provider.server_tools) > 0 and provider.auth.type != "api_key":
        fail("server_tools is only allowed when auth.type = api_key (translated upstreams drop server tools)")
    seen_tools: Set[str] = set()
    for tool in provider.server_tools:
        if tool not in _SERVER_TOOLS:
            fail('server_tools: unknown tool "%s"' % tool)
        if tool in seen_tools:
            fail('server_tools: "%s" is declared more than once' % tool)
        seen_tools.add(tool)

    # 5. Every declared url_param is actually used by at least one endpoint.
    for param in provider.url_params:
        if not any(param.id in params_used(provider, e) for e in provider.endpoints):
            fail('url_params "%s" is declared but no endpoint uses it' % param.id)

    return problems


__all__ = ["validate_json_path", "validate_provider"]

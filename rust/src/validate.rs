//! Semantic validation for provider presets.

use std::collections::HashSet;

use regex::Regex;

use crate::connection::params_used;
use crate::model::{AuthType, EndpointFamily, EndpointProtocol, Provider, SystemoneWire};
use crate::template::{placeholders, RESERVED_API_KEY, RESERVED_MODEL};

fn is_ident_lower(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Validate the `$`-rooted JSON path subset (e.g. `$.data.list[0].n`).
///
/// Returns `None` when valid, otherwise a human-readable problem.
pub fn validate_json_path(path: &str) -> Option<String> {
    let mut chars = path.chars();
    if chars.next() != Some('$') {
        return Some(format!("path must start with $: {path}"));
    }
    let rest: Vec<char> = chars.collect();
    let mut i = 0usize;
    let mut segments = 0usize;
    while i < rest.len() {
        let ch = rest[i];
        if ch == '.' {
            let start = i + 1;
            let mut j = start;
            while j < rest.len()
                && (rest[j].is_ascii_alphanumeric() || rest[j] == '_' || rest[j] == '-')
            {
                j += 1;
            }
            if j == start {
                return Some(format!("empty field name in {path}"));
            }
            segments += 1;
            i = j;
        } else if ch == '[' {
            let Some(rel_close) = rest[i + 1..].iter().position(|&c| c == ']') else {
                return Some(format!("unclosed [ in {path}"));
            };
            let close = i + 1 + rel_close;
            let inner: String = rest[i + 1..close].iter().collect();
            if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
                return Some(format!("bad index in {path}"));
            }
            segments += 1;
            i = close + 1;
        } else {
            return Some(format!("unexpected character in {path}"));
        }
    }
    if segments > 16 {
        return Some(format!("path too deep: {path}"));
    }
    None
}

/// Validate the cross-field constraints that the schema types cannot express.
///
/// Returns a list of human-readable problems; an empty list means valid.
pub fn validate_provider(provider: &Provider) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    let mut fail = |message: String| problems.push(message);

    if provider.id.trim().is_empty() {
        fail("id must be non-empty".to_string());
    }
    if provider.endpoints.is_empty() {
        fail("endpoints must contain at least one endpoint".to_string());
    }
    if provider.auth.header_name.is_empty() {
        fail("auth.header_name must be non-empty".to_string());
    }

    // Endpoint ids unique + default endpoint exists.
    let mut endpoint_ids: HashSet<&str> = HashSet::new();
    for e in &provider.endpoints {
        if e.id.is_empty() {
            fail("endpoint id must be non-empty".to_string());
        }
        if !endpoint_ids.insert(e.id.as_str()) {
            fail(format!("endpoint id \"{}\" is duplicated", e.id));
        }
    }
    if let Some(default_id) = &provider.default_endpoint {
        if !endpoint_ids.contains(default_id.as_str()) {
            fail(format!(
                "default_endpoint \"{}\" is not one of endpoints[].id",
                default_id
            ));
        }
    }

    // 1. url_params declarations.
    let mut declared: HashSet<&str> = HashSet::new();
    for param in &provider.url_params {
        let ok_ident = is_ident_lower(&param.id);
        if !ok_ident || param.id == RESERVED_MODEL || param.id == RESERVED_API_KEY {
            fail(format!(
                "url_params \"{}\": id must use lowercase letters and underscores only, and cannot be the reserved name model / api_key",
                param.id
            ));
        }
        if !declared.insert(param.id.as_str()) {
            fail(format!("url_params \"{}\" is declared more than once", param.id));
        }
        if Regex::new(&param.pattern).is_err() {
            fail(format!(
                "url_params \"{}\": pattern is not a valid regular expression",
                param.id
            ));
        }
    }

    // 2. Every placeholder is declared, or a reserved name in its allowed place.
    let check = |fail: &mut dyn FnMut(String), where_: &str, template: &str, allow: Option<&str>| {
        for name in placeholders(template) {
            if declared.contains(name.as_str()) || allow == Some(name.as_str()) {
                continue;
            }
            fail(format!(
                "{where_}: placeholder {{{name}}} is not declared in url_params or is not allowed here"
            ));
        }
    };

    for e in &provider.endpoints {
        let endpoint_auth = e.auth.as_ref().unwrap_or(&provider.auth);
        if e.protocol == EndpointProtocol::Systemone && endpoint_auth.auth_type != AuthType::ApiKey {
            fail(format!(
                "endpoint \"{}\": protocol systemone is only allowed when auth.type = api_key",
                e.id
            ));
        }
        if e.family != EndpointFamily::Chat
            && e.api_style.as_deref().map(str::trim).unwrap_or("").is_empty()
        {
            fail(format!(
                "endpoint \"{}\": non-chat family \"{}\" requires api_style",
                e.id,
                e.family.as_str()
            ));
        }
        if e.protocol == EndpointProtocol::Other
            && e.api_style.as_deref().map(str::trim).unwrap_or("").is_empty()
        {
            fail(format!(
                "endpoint \"{}\": protocol other requires api_style",
                e.id
            ));
        }
        if let Some(auth) = &e.auth {
            if auth.header_name.is_empty() {
                fail(format!(
                    "endpoint \"{}\": auth.header_name must be non-empty",
                    e.id
                ));
            }
        }
        if e.systemone_wire != SystemoneWire::Standard
            && e.protocol != EndpointProtocol::Systemone
        {
            fail(format!(
                "endpoint \"{}\": systemone_wire is only allowed on protocol: systemone endpoints",
                e.id
            ));
        }
        for name in placeholders(&e.base_url) {
            if !declared.contains(name.as_str()) && name != RESERVED_API_KEY {
                fail(format!(
                    "endpoint \"{}\" base_url: placeholder {{{name}}} is not declared in url_params or is not allowed here",
                    e.id
                ));
            }
        }
        for name in placeholders(&e.messages_path) {
            if !declared.contains(name.as_str())
                && name != RESERVED_MODEL
                && name != RESERVED_API_KEY
            {
                fail(format!(
                    "endpoint \"{}\" path: placeholder {{{name}}} is not declared in url_params or is not allowed here",
                    e.id
                ));
            }
        }
        for (k, v) in &e.headers {
            check(
                &mut fail,
                &format!("endpoint \"{}\" header {}", e.id, k),
                v,
                Some(RESERVED_API_KEY),
            );
        }
    }
    for (k, v) in &provider.required_headers {
        check(&mut fail, &format!("required_headers {k}"), v, Some(RESERVED_API_KEY));
    }
    if let Some(url) = &provider.model_discovery.url {
        check(&mut fail, "model_discovery.url", url, None);
    }

    // 3. balance_discovery.
    if let Some(b) = &provider.balance_discovery {
        if !matches!(b.parser.as_str(), "deepseek" | "openrouter" | "json") {
            fail(format!("balance_discovery: unknown parser \"{}\"", b.parser));
        }
        if b.parser == "json" {
            match &b.json {
                None => fail("balance_discovery: parser json requires json extraction rules".to_string()),
                Some(j) => {
                    let paths: [(&str, Option<&String>); 3] = [
                        ("remaining", Some(&j.remaining)),
                        ("used", j.used.as_ref()),
                        ("available", j.available.as_ref()),
                    ];
                    for (name, path) in paths {
                        if let Some(path) = path {
                            if let Some(err) = validate_json_path(path) {
                                fail(format!("balance_discovery.json.{name}: {err}"));
                            }
                        }
                    }
                    if let Some(divisor) = j.divisor {
                        if !(divisor.is_finite() && divisor > 0.0) {
                            fail("balance_discovery.json.divisor must be a positive number".to_string());
                        }
                    }
                    if !matches!(j.unit.as_str(), "USD" | "CNY" | "tokens" | "credits") {
                        fail(
                            "balance_discovery.json.unit must be one of USD / CNY / tokens / credits"
                                .to_string(),
                        );
                    }
                }
            }
        } else if b.json.is_some() {
            fail("balance_discovery.json is only allowed together with parser: json".to_string());
        }
    }

    // 4. server_tools.
    if !provider.server_tools.is_empty() && provider.auth.auth_type != AuthType::ApiKey {
        fail("server_tools is only allowed when auth.type = api_key (translated upstreams drop server tools)".to_string());
    }
    let mut seen_tools: HashSet<&str> = HashSet::new();
    for tool in &provider.server_tools {
        if tool != "web_search" {
            fail(format!("server_tools: unknown tool \"{tool}\""));
        }
        if !seen_tools.insert(tool.as_str()) {
            fail(format!("server_tools: \"{tool}\" is declared more than once"));
        }
    }

    // 5. Every declared url_param is actually used by at least one endpoint.
    for param in &provider.url_params {
        if !provider
            .endpoints
            .iter()
            .any(|e| params_used(provider, e).iter().any(|id| id == &param.id))
        {
            fail(format!(
                "url_params \"{}\" is declared but no endpoint uses it",
                param.id
            ));
        }
    }

    problems
}

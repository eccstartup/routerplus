//! URL templates and placeholders for provider presets.
//!
//! - User-supplied `url_params` (`{account_id}`) are resolved once per connection.
//! - Reserved `{model}` (in `messages_path`) and `{api_key}` (in header values) are
//!   filled from the explicit `model` / `api_key` options.

use crate::model::Params;

pub const RESERVED_MODEL: &str = "model";
pub const RESERVED_API_KEY: &str = "api_key";

fn is_ident(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// All `{lowercase_ident}` placeholders in a template, in order of appearance.
pub fn placeholders(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = template;
    loop {
        let Some(start) = rest.find('{') else { break };
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        let name = &after[..end];
        if is_ident(name) {
            out.push(name.to_string());
            rest = &after[end + 1..];
        } else {
            rest = after;
        }
    }
    out
}

/// Replace every `{key}` for keys present in `params`; unknown placeholders stay intact.
pub fn resolve_template(template: &str, params: &Params) -> String {
    let mut out = template.to_string();
    for (key, value) in params {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

pub fn fill_model(template: &str, model: &str) -> String {
    template.replace(&format!("{{{RESERVED_MODEL}}}"), model)
}

pub fn fill_api_key(template: &str, api_key: &str) -> String {
    template.replace(&format!("{{{RESERVED_API_KEY}}}"), api_key)
}

/// Join a base URL and a path, normalizing slashes.
pub fn join_base_path(base: &str, path: &str) -> String {
    let trimmed_base = base.trim_end_matches('/');
    if path.starts_with('/') {
        format!("{trimmed_base}{path}")
    } else {
        format!("{trimmed_base}/{path}")
    }
}

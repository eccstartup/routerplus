//! Built-in Connection Catalog template.
//!
//! Generated from `catalog/providers.json`: one connection per built-in
//! provider endpoint with provider / endpoint / URL selection metadata only.
//! Every template has an empty `api_key` and no model.

use std::sync::OnceLock;

use crate::config::{parse_connection_catalog, ConnectionCatalogEntry};

static TEMPLATE: OnceLock<Vec<ConnectionCatalogEntry>> = OnceLock::new();

/// All built-in Connection Catalog template entries, in provider catalog order.
pub fn list_connection_catalog_template() -> &'static [ConnectionCatalogEntry] {
    let template = TEMPLATE.get_or_init(|| {
        let raw = include_str!("../data/connection-template.json");
        parse_connection_catalog(raw).expect("embedded connection-template.json must be valid")
    });
    template.as_slice()
}

#[cfg(test)]
mod tests {
    use super::list_connection_catalog_template;

    #[test]
    fn template_entries_have_no_model_or_key() {
        let template = list_connection_catalog_template();
        assert_eq!(template.len(), 331);
        for entry in template {
            assert_eq!(entry.api_key, "");
            assert!(entry.params.is_empty());
        }
    }
}

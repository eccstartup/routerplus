use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use routerplus::{
    catalog_snapshot, get_provider, install_provider_catalog, providers, refresh_provider_catalog_with,
    reset_provider_catalog, CatalogHttpResponse, CatalogSource, ModelConfigError, RefreshCatalogOptions,
};

const URL: &str = "https://catalog.example.test/catalog.json";

fn bundled_text() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../catalog/providers.json");
    fs::read_to_string(path).expect("catalog/providers.json must exist")
}

fn temp_dir() -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("routerplus-remote-{}-{unique}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn remote_catalog_refresh_cache_fallback_and_install() {
    let bundled = bundled_text();
    let mut document: Value = serde_json::from_str(&bundled).unwrap();
    let first_id = document["providers"][0]["id"].as_str().unwrap().to_string();
    document["providers"][0]["display_name"]["en"] = Value::String("Remote Edited Name".to_string());
    let text = serde_json::to_string(&document).unwrap();
    let provider_count = document["providers"].as_array().unwrap().len();
    let directory = temp_dir();
    let cache_path = directory.join("nested").join("catalog.json");
    let mut options = RefreshCatalogOptions::new()
        .with_url(URL)
        .with_cache_path(cache_path.clone());

    // --- network fetch installs the catalog and reports its metadata ---
    let mut seen_url = String::new();
    let mut seen_accept = String::new();
    let snapshot = refresh_provider_catalog_with(&options, |url: &str, headers| {
        seen_url = url.to_string();
        seen_accept = headers.get("accept").cloned().unwrap_or_default();
        Ok(CatalogHttpResponse::new(200, text.clone()).with_etag("\"rev-1\""))
    })
    .unwrap();
    assert_eq!(seen_url, URL);
    assert_eq!(seen_accept, "application/json");
    assert_eq!(snapshot.source, CatalogSource::Network);
    assert!(!snapshot.stale);
    assert_eq!(snapshot.error, None);
    assert_eq!(snapshot.provider_count, provider_count);
    assert_eq!(snapshot.etag.as_deref(), Some("\"rev-1\""));
    assert_eq!(snapshot.revision.as_ref().unwrap().len(), 64);
    assert_eq!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");
    assert_eq!(providers().len(), provider_count);

    // --- a fresh cache is used without hitting the network ---
    reset_provider_catalog();
    assert_ne!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");
    let calls = RefCell::new(0);
    let cached = refresh_provider_catalog_with(&options, |_url, _headers| -> Result<CatalogHttpResponse, ModelConfigError> {
        *calls.borrow_mut() += 1;
        Err(ModelConfigError::http_error("must not fetch a fresh cache"))
    })
    .unwrap();
    assert_eq!(*calls.borrow(), 0);
    assert_eq!(cached.source, CatalogSource::Cache);
    assert!(!cached.stale);
    assert_eq!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");

    // --- force revalidation sends If-None-Match and 304 reuses the cache ---
    options.force = true;
    let seen_if_none_match = RefCell::new(String::new());
    let revalidated = refresh_provider_catalog_with(&options, |_url, headers| {
        *seen_if_none_match.borrow_mut() = headers.get("if-none-match").cloned().unwrap_or_default();
        Ok(CatalogHttpResponse::new(304, ""))
    })
    .unwrap();
    assert_eq!(seen_if_none_match.borrow().as_str(), "\"rev-1\"");
    assert_eq!(revalidated.source, CatalogSource::Cache);
    assert!(!revalidated.stale);
    assert_eq!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");
    options.force = false;

    // --- stale cache is used when the network fails ---
    let stale_options = RefreshCatalogOptions::new()
        .with_url(URL)
        .with_cache_path(cache_path.clone())
        .with_ttl_seconds(0);
    let stale = refresh_provider_catalog_with(&stale_options, |_url, _headers| {
        Err(ModelConfigError::http_error("network down"))
    })
    .unwrap();
    assert_eq!(stale.source, CatalogSource::Cache);
    assert!(stale.stale);
    assert!(stale.error.as_deref().unwrap_or("").contains("network down"));
    assert_eq!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");

    // --- with no cache at all the already-active (bundled) catalog is kept ---
    reset_provider_catalog();
    let offline = refresh_provider_catalog_with(&RefreshCatalogOptions::new().with_url(URL), |_url, _headers| {
        Err(ModelConfigError::http_error("network still down"))
    })
    .unwrap();
    assert_eq!(offline.source, CatalogSource::Bundled);
    assert!(offline.stale);
    assert!(offline.error.as_deref().unwrap_or("").contains("network still down"));
    assert_eq!(providers().len(), provider_count);

    // --- invalid documents never replace the active catalog ---
    let invalid = refresh_provider_catalog_with(&RefreshCatalogOptions::new().with_url(URL), |_url, _headers| {
        Ok(CatalogHttpResponse::new(200, "{\"schema_version\":99,\"providers\":[]}"))
    })
    .unwrap();
    assert!(invalid.stale);
    assert_eq!(invalid.provider_count, provider_count);
    assert!(invalid.error.as_deref().unwrap_or("").contains("unsupported version"));
    assert_eq!(get_provider("deepseek").unwrap().id, "deepseek");

    let strict = RefreshCatalogOptions::new().with_url(URL).with_fallback(false);
    let error = refresh_provider_catalog_with(&strict, |_url, _headers| {
        Ok(CatalogHttpResponse::new(200, "not json"))
    })
    .unwrap_err();
    assert_eq!(error.code, routerplus::ErrorCode::InvalidResponse);

    // --- plain http outside localhost is rejected ---
    let insecure = RefreshCatalogOptions::new()
        .with_url("http://catalog.example.test/catalog.json")
        .with_fallback(false);
    let error = refresh_provider_catalog_with(&insecure, |_url, _headers| {
        Ok(CatalogHttpResponse::new(200, "{}"))
    })
    .unwrap_err();
    assert_eq!(error.code, routerplus::ErrorCode::InvalidParam);

    // --- installing a document directly and resetting to bundled ---
    let custom = install_provider_catalog(&text).unwrap();
    assert_eq!(custom.source, CatalogSource::Custom);
    assert_eq!(get_provider(&first_id).unwrap().display_name.en, "Remote Edited Name");
    reset_provider_catalog();
    assert_eq!(catalog_snapshot().source, CatalogSource::Bundled);
    assert_eq!(get_provider("deepseek").unwrap().display_name.en, "DeepSeek");

    let _ = fs::remove_dir_all(&directory);
}

//! Connection Catalog parity, resolution, template and file tests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use routerplus::{
    connection_catalog_to_value, create_connection_catalog_file,
    create_connection_catalog_file_with, ensure_connection_catalog_file,
    list_connection_catalog_template, parse_connection_catalog, providers,
    read_connection_catalog_file, remove_connection_from_catalog_file,
    resolve_connection_from_catalog, set_connection_in_catalog_file,
    sync_connection_catalog_file_with_template,
    sync_connection_catalog_file_with_template_with, update_connection_in_catalog_file,
    write_connection_catalog_file, write_connection_catalog_file_with,
    write_connection_config_file, Connection, ConnectionCatalogEntry,
    ConnectionCatalogTemplateSyncOptions, ConnectionProvider, CreateOptions, ErrorCode,
    ModelConfigError, WriteOptions,
};
use serde_json::{json, Value};

#[cfg(feature = "http")]
use routerplus::{list_models_from_catalog, list_models_from_catalog_with};

const CATALOG_CASES: &str = include_str!("../../testdata/connection-catalog-cases.json");
const CONFIG_FILE_CASES: &str = include_str!("../../testdata/config-file-cases.json");

fn catalog_fixture() -> Value {
    serde_json::from_str(CATALOG_CASES).expect("testdata/connection-catalog-cases.json must parse")
}

fn config_file_fixture() -> Value {
    serde_json::from_str(CONFIG_FILE_CASES).expect("testdata/config-file-cases.json must parse")
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("value must serialize")
}

fn expect_code<T: std::fmt::Debug>(
    result: Result<T, ModelConfigError>,
    code: ErrorCode,
    label: &str,
) -> ModelConfigError {
    let err = result.expect_err(&format!("{label}: expected an error"));
    assert_eq!(err.code, code, "{label}: {err}");
    assert!(!err.message.is_empty(), "{label}: empty message");
    err
}

fn entries_for(fixture: &Value, case: &Value) -> Vec<ConnectionCatalogEntry> {
    let raw = case.get("catalog").unwrap_or(&fixture["catalog"]);
    parse_connection_catalog(&raw.to_string()).expect("catalog fixture must parse")
}

fn assert_connection(conn: &Connection, expected: &Value, label: &str) {
    assert_eq!(conn.provider_id, expected["providerId"], "providerId ({label})");
    assert_eq!(conn.endpoint_id, expected["endpointId"], "endpointId ({label})");
    assert_eq!(conn.auth_type.as_str(), expected["authType"], "authType ({label})");
    assert_eq!(conn.api_style.as_str(), expected["apiStyle"], "apiStyle ({label})");
    assert_eq!(conn.protocol.as_str(), expected["protocol"], "protocol ({label})");
    assert_eq!(
        conn.systemone_wire.as_str(),
        expected["systemoneWire"],
        "systemoneWire ({label})"
    );
    assert_eq!(conn.url, expected["url"], "url ({label})");
    assert_eq!(to_json(&conn.headers), expected["headers"], "headers ({label})");
    assert_eq!(
        to_json(&conn.example_models),
        expected["exampleModels"],
        "exampleModels ({label})"
    );
    match (&conn.model_discovery, &expected["modelDiscovery"]) {
        (None, Value::Null) => {}
        (Some(md), Value::Object(_)) => {
            assert_eq!(md.url, expected["modelDiscovery"]["url"], "discovery.url ({label})");
            assert_eq!(
                to_json(&md.headers),
                expected["modelDiscovery"]["headers"],
                "discovery.headers ({label})"
            );
            assert_eq!(
                md.envelope.as_str(),
                expected["modelDiscovery"]["envelope"],
                "discovery.envelope ({label})"
            );
            assert_eq!(
                md.cache_ttl_hours,
                expected["modelDiscovery"]["cacheTtlHours"],
                "discovery.cacheTtlHours ({label})"
            );
            assert_eq!(
                to_json(&md.example_models),
                expected["modelDiscovery"]["exampleModels"],
                "discovery.exampleModels ({label})"
            );
        }
        (actual, wanted) => panic!(
            "{label}: modelDiscovery mismatch (actual present={}, expected={wanted})",
            actual.is_some()
        ),
    }
}

#[test]
fn connection_catalog_fixture_serializes_and_accepts_bare_arrays() {
    let fx = catalog_fixture();
    for item in fx["serialization"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let parsed =
            parse_connection_catalog(&item["input"].to_string()).expect(name);
        assert_eq!(
            connection_catalog_to_value(&parsed),
            item["expected"],
            "{name}: canonical"
        );
        assert_eq!(
            to_json(&parsed),
            item["expected"]["connections"],
            "{name}: direct entries serialization"
        );
        assert_eq!(
            connection_catalog_to_value(&parsed),
            to_json(&serde_json::from_str::<Value>(&item["expected"].to_string()).unwrap()),
            "{name}: parse expected document"
        );
    }
    let main = parse_connection_catalog(&fx["catalog"].to_string()).unwrap();
    let ids: Vec<&str> = main.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "deepseek-personal",
            "deepseek-work",
            "acme-inline",
            "anthropic-placeholder"
        ]
    );
    assert_eq!(main[0].api_key, "sk-personal");
    assert_eq!(main[0].label.as_deref(), Some("DeepSeek · 个人"));
    assert_eq!(main[0].extra_headers["X-Trace"], "personal");
    assert_eq!(main[3].api_key, "");
    assert!(main[3].params.is_empty());
    assert_eq!(
        connection_catalog_to_value(&main),
        fx["canonical"],
        "fixture catalog canonical"
    );
    let serialized = to_json(&main[0]);
    assert!(serialized.get("model").is_none());
}

#[test]
fn connection_catalog_invalid_documents_use_invalid_provider() {
    let fx = catalog_fixture();
    for case in fx["invalid"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["code"], "INVALID_PROVIDER");
        expect_code(
            parse_connection_catalog(&case["input"].to_string()),
            ErrorCode::InvalidProvider,
            name,
        );
        let as_json_string = serde_json::to_string(&case["input"].to_string()).unwrap();
        expect_code(
            parse_connection_catalog(&as_json_string),
            ErrorCode::InvalidProvider,
            name,
        );
    }
    for raw in fx["invalidJson"].as_array().unwrap() {
        expect_code(
            parse_connection_catalog(raw.as_str().unwrap()),
            ErrorCode::InvalidProvider,
            raw.as_str().unwrap(),
        );
    }
    let duplicate = fx["invalid"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "duplicate id")
        .unwrap();
    let err = expect_code(
        parse_connection_catalog(&duplicate["input"].to_string()),
        ErrorCode::InvalidProvider,
        "duplicate id",
    );
    assert!(err.message.contains("connections[1].id"), "{}", err.message);
    let bad_provider = fx["invalid"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "provider must be a string or preset")
        .unwrap();
    let err = expect_code(
        parse_connection_catalog(&bad_provider["input"].to_string()),
        ErrorCode::InvalidProvider,
        "bad provider",
    );
    assert!(
        err.message.contains("connections[0].provider"),
        "{}",
        err.message
    );
}

#[test]
fn resolve_connection_from_catalog_uses_explicit_id_and_model() {
    let fx = catalog_fixture();
    for case in fx["resolve"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let entries = entries_for(&fx, case);
        let model = case.get("model").and_then(Value::as_str);
        let conn = resolve_connection_from_catalog(&entries, case["id"].as_str().unwrap(), model)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_connection(&conn, &case["expect"], name);
    }
    let entries = parse_connection_catalog(&fx["catalog"].to_string()).unwrap();
    let conn = resolve_connection_from_catalog(&entries, "deepseek-personal", None).unwrap();
    assert!(conn.url.ends_with("/messages"));
}

#[test]
fn resolve_connection_from_catalog_errors_match_fixture() {
    let fx = catalog_fixture();
    for case in fx["resolveErrors"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let entries = entries_for(&fx, case);
        let model = case.get("model").and_then(Value::as_str);
        let code = match case["code"].as_str().unwrap() {
            "PROVIDER_NOT_FOUND" => ErrorCode::ProviderNotFound,
            "MISSING_API_KEY" => ErrorCode::MissingApiKey,
            "MISSING_MODEL" => ErrorCode::MissingModel,
            "MISSING_PARAM" => ErrorCode::MissingParam,
            other => panic!("{name}: unexpected code {other}"),
        };
        expect_code(
            resolve_connection_from_catalog(&entries, case["id"].as_str().unwrap(), model),
            code,
            name,
        );
    }
}

#[cfg(feature = "http")]
#[test]
fn list_models_from_catalog_fetches_entry_discovery_target() {
    let fx = catalog_fixture();
    let entries = parse_connection_catalog(&fx["catalog"].to_string()).unwrap();
    let ml = &fx["modelList"];
    let mut fetched = 0usize;
    let models = list_models_from_catalog_with(&entries, ml["id"].as_str().unwrap(), |url, headers| {
        fetched += 1;
        assert_eq!(url, ml["expectedUrl"].as_str().unwrap());
        assert_eq!(to_json(headers), ml["expectedHeaders"]);
        Ok(ml["response"].to_string())
    })
    .unwrap();
    assert_eq!(fetched, 1);
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    let expected: Vec<&str> = ml["expectedIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(ids, expected);

    for case in fx["modelListErrors"].as_array().unwrap() {
        let err = expect_code(
            list_models_from_catalog_with(
                &entries,
                case["id"].as_str().unwrap(),
                |_url, _headers| panic!("fetch must not be called"),
            ),
            ErrorCode::MissingApiKey,
            case["name"].as_str().unwrap(),
        );
        assert!(!err.message.is_empty());
    }
    expect_code(
        list_models_from_catalog_with(&entries, "missing-connection", |_url, _headers| {
            panic!("fetch must not be called")
        }),
        ErrorCode::ProviderNotFound,
        "missing connection id",
    );
    // Default-fetcher entry point exists under the http feature.
    let _ = list_models_from_catalog(&entries, "deepseek-personal");
}

#[test]
fn builtin_template_mirrors_provider_catalog_endpoints() {
    let fx = catalog_fixture();
    let template = list_connection_catalog_template();
    let expected_ids: Vec<String> = providers()
        .iter()
        .flat_map(|provider| {
            provider
                .endpoints
                .iter()
                .map(move |endpoint| format!("{}-{}", provider.id, endpoint.id))
        })
        .collect();
    assert_eq!(template.len(), fx["template"]["count"].as_u64().unwrap() as usize);
    assert_eq!(
        template
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        expected_ids.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(
        connection_catalog_to_value(&template[..1]),
        json!({"schema_version": 1, "connections": [fx["template"]["first"].clone()]})
    );
    assert_eq!(
        connection_catalog_to_value(&template[template.len() - 1..]),
        json!({"schema_version": 1, "connections": [fx["template"]["last"].clone()]})
    );
    for entry in template {
        assert_eq!(entry.api_key, "", "{}: empty api_key", entry.id);
        assert!(entry.params.is_empty(), "{}: empty params", entry.id);
    }
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "routerplus-connection-catalog-test-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir must be created");
        TempDir { path }
    }

    fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.path.join(rel)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn pretty_json(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap())
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap()
}

#[cfg(unix)]
fn file_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
fn set_file_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn connection_catalog_file_lifecycle_create_read_write_set_remove() {
    let fx = config_file_fixture();
    let dir = TempDir::new();
    let path = dir.join("nested/connections.json");
    let item = &fx["connectionCatalogSerialization"][0];
    let input = parse_connection_catalog(&item["input"].to_string()).unwrap();
    let created = create_connection_catalog_file(&path, &input).unwrap();
    assert_eq!(connection_catalog_to_value(&created), item["expected"]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        pretty_json(&item["expected"])
    );
    assert_eq!(
        connection_catalog_to_value(&read_connection_catalog_file(&path).unwrap()),
        item["expected"]
    );
    #[cfg(unix)]
    {
        assert_eq!(file_mode(&path), 0o600, "new catalog is 0600");
        set_file_mode(&path, 0o644);
    }
    expect_code(
        create_connection_catalog_file(&path, &input),
        ErrorCode::FileExists,
        "create existing catalog",
    );
    let compact = vec![ConnectionCatalogEntry {
        id: "compact".to_string(),
        label: None,
        provider: ConnectionProvider::Id("deepseek".to_string()),
        api_key: "sk".to_string(),
        endpoint: None,
        params: Default::default(),
        extra_headers: Default::default(),
    }];
    let created_compact = create_connection_catalog_file_with(
        &path,
        &compact,
        &CreateOptions {
            overwrite: true,
            pretty: false,
            create_directories: true,
        },
    )
    .unwrap();
    assert_eq!(created_compact.len(), 1);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        compact_json(&json!({
            "schema_version": 1,
            "connections": [{"id": "compact", "provider": "deepseek", "api_key": "sk"}]
        }))
    );
    #[cfg(unix)]
    assert_eq!(file_mode(&path), 0o600, "overwrite restores 0600");

    let written = write_connection_catalog_file(&path, &input).unwrap();
    assert_eq!(connection_catalog_to_value(&written), item["expected"]);
    assert!(std::fs::read_to_string(&path).unwrap().ends_with('\n'));

    let added = set_connection_in_catalog_file(
        &path,
        &ConnectionCatalogEntry {
            id: "added".to_string(),
            label: None,
            provider: ConnectionProvider::Id("deepseek".to_string()),
            api_key: "sk-added".to_string(),
            endpoint: None,
            params: Default::default(),
            extra_headers: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(
        added.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["deepseek-personal", "anthropic", "added"]
    );
    let replaced = set_connection_in_catalog_file(
        &path,
        &ConnectionCatalogEntry {
            id: "added".to_string(),
            label: Some("Replaced".to_string()),
            provider: ConnectionProvider::Id("deepseek".to_string()),
            api_key: "sk-replaced".to_string(),
            endpoint: None,
            params: Default::default(),
            extra_headers: Default::default(),
        },
    )
    .unwrap();
    assert_eq!(replaced[2].label.as_deref(), Some("Replaced"));
    assert_eq!(replaced[2].api_key, "sk-replaced");

    let remaining = remove_connection_from_catalog_file(&path, "added").unwrap();
    assert_eq!(
        remaining.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["deepseek-personal", "anthropic"]
    );
}

#[test]
fn update_connection_in_catalog_file_applies_merge_patch_and_protects_id() {
    let fx = config_file_fixture();
    let dir = TempDir::new();
    let path = dir.join("connections.json");
    let patches = fx["connectionCatalogPatches"].as_array().unwrap();
    let bases: Vec<Value> = patches.iter().map(|item| item["base"].clone()).collect();
    let base_entries =
        parse_connection_catalog(&Value::Array(bases.clone()).to_string()).unwrap();
    create_connection_catalog_file(&path, &base_entries).unwrap();
    for item in patches {
        let name = item["name"].as_str().unwrap();
        let id = item["base"]["id"].as_str().unwrap();
        let updated = update_connection_in_catalog_file(&path, id, &item["patch"]).unwrap();
        let entry = updated.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(
            connection_catalog_to_value(std::slice::from_ref(entry))["connections"][0],
            item["expected"],
            "{name}"
        );
        assert!(to_json(entry).get("model").is_none());
    }
    for item in fx["connectionCatalogPatchErrors"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let single =
            parse_connection_catalog(&Value::Array(vec![item["base"].clone()]).to_string())
                .unwrap();
        create_connection_catalog_file_with(
            &path,
            &single,
            &CreateOptions {
                overwrite: true,
                pretty: true,
                create_directories: true,
            },
        )
        .unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        expect_code(
            update_connection_in_catalog_file(
                &path,
                item["base"]["id"].as_str().unwrap(),
                &item["patch"],
            ),
            ErrorCode::InvalidProvider,
            name,
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "{name}: file untouched");
    }
    expect_code(
        update_connection_in_catalog_file(&path, "missing", &json!({})),
        ErrorCode::ProviderNotFound,
        "update missing connection",
    );
    expect_code(
        remove_connection_from_catalog_file(&path, "missing"),
        ErrorCode::ProviderNotFound,
        "remove missing connection",
    );
}

#[test]
fn connection_catalog_file_errors_and_bare_array() {
    let dir = TempDir::new();
    let bare = dir.join("bare.json");
    std::fs::write(
        &bare,
        r#"[{"id":"bare","provider":"deepseek","api_key":"sk"}]"#,
    )
    .unwrap();
    assert_eq!(
        read_connection_catalog_file(&bare)
            .unwrap()
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["bare"]
    );
    expect_code(
        read_connection_catalog_file(&dir.join("missing.json")),
        ErrorCode::IoError,
        "missing catalog file",
    );
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "{nope").unwrap();
    expect_code(
        read_connection_catalog_file(&bad),
        ErrorCode::InvalidProvider,
        "invalid catalog json",
    );
    expect_code(
        create_connection_catalog_file_with(
            &dir.join("no-parent/catalog.json"),
            &[],
            &CreateOptions {
                overwrite: false,
                pretty: true,
                create_directories: false,
            },
        ),
        ErrorCode::IoError,
        "missing parent without createDirectories",
    );
}

#[test]
fn ensure_and_sync_template_preserve_keys_edits_and_custom_entries() {
    let fx = catalog_fixture();
    let dir = TempDir::new();
    let path = dir.join("config/connections.json");
    let ensured = ensure_connection_catalog_file(&path).unwrap();
    assert_eq!(
        ensured.len(),
        fx["template"]["count"].as_u64().unwrap() as usize
    );
    assert_eq!(
        connection_catalog_to_value(&ensured),
        connection_catalog_to_value(list_connection_catalog_template())
    );
    #[cfg(unix)]
    assert_eq!(file_mode(&path), 0o600, "ensured catalog is 0600");

    let mut edited = ensured[1].clone();
    edited.api_key = "sk-filled".to_string();
    edited.label = Some("My edited label".to_string());
    set_connection_in_catalog_file(&path, &edited).unwrap();
    let removed_id = "deepseek-anthropic_endpoint";
    remove_connection_from_catalog_file(&path, removed_id).unwrap();
    let custom = ConnectionCatalogEntry {
        id: "my-custom".to_string(),
        label: Some("Custom".to_string()),
        provider: ConnectionProvider::Id("deepseek".to_string()),
        api_key: "sk-custom".to_string(),
        endpoint: None,
        params: Default::default(),
        extra_headers: Default::default(),
    };
    set_connection_in_catalog_file(&path, &custom).unwrap();

    let before_sync = read_connection_catalog_file(&path).unwrap();
    assert!(!before_sync.iter().any(|e| e.id == removed_id));
    assert_eq!(ensure_connection_catalog_file(&path).unwrap().len(), before_sync.len());
    assert!(!read_connection_catalog_file(&path)
        .unwrap()
        .iter()
        .any(|e| e.id == removed_id));

    let synced = sync_connection_catalog_file_with_template(&path).unwrap();
    assert_eq!(synced.len(), before_sync.len() + 1);
    assert_eq!(synced.iter().filter(|e| e.id == removed_id).count(), 1);
    let filled = synced
        .iter()
        .find(|entry| entry.id == ensured[1].id)
        .unwrap();
    assert_eq!(filled.api_key, "sk-filled");
    assert_eq!(filled.label.as_deref(), Some("My edited label"));
    assert!(synced.iter().any(|e| e.id == "my-custom"));
    let appended = synced.iter().find(|entry| entry.id == removed_id).unwrap();
    assert_eq!(appended.api_key, "");

    let text_after_sync = std::fs::read_to_string(&path).unwrap();
    let synced_again = sync_connection_catalog_file_with_template(&path).unwrap();
    assert_eq!(synced_again.len(), synced.len());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text_after_sync);

    let partial_path = dir.join("partial.json");
    let partial = sync_connection_catalog_file_with_template_with(
        &partial_path,
        &ConnectionCatalogTemplateSyncOptions {
            ids: Some(vec![
                "cloudflare-direct".to_string(),
                removed_id.to_string(),
            ]),
            ..ConnectionCatalogTemplateSyncOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        partial.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        ["cloudflare-direct", removed_id]
    );
    expect_code(
        sync_connection_catalog_file_with_template_with(
            &partial_path,
            &ConnectionCatalogTemplateSyncOptions {
                ids: Some(vec!["not-a-template".to_string()]),
                ..ConnectionCatalogTemplateSyncOptions::default()
            },
        ),
        ErrorCode::InvalidProvider,
        "unknown template id",
    );
    // Explicit write options are honored (compact output).
    let compact_path = dir.join("compact.json");
    write_connection_catalog_file_with(
        &compact_path,
        &ensured[..1],
        &WriteOptions {
            pretty: false,
            create_directories: true,
        },
    )
    .unwrap();
    assert!(!std::fs::read_to_string(&compact_path).unwrap().contains('\n'));
}

#[test]
fn legacy_connection_config_file_is_0600_on_posix() {
    #[cfg(unix)]
    {
        let dir = TempDir::new();
        let path = dir.join("connection.json");
        write_connection_config_file(
            &path,
            &routerplus::ConnectionConfig::from_provider_id("deepseek", "sk-test"),
        )
        .unwrap();
        assert_eq!(file_mode(&path), 0o600);
    }
}

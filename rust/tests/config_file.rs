//! Cross-language parity and file lifecycle tests for config creation/updates.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use routerplus::{
    connection_config_to_value, create_connection_config_file,
    create_connection_config_file_with, create_provider_catalog_file,
    create_provider_catalog_file_with, create_provider_config_file,
    create_provider_config_file_with, parse_connection_config, parse_connection_config_patch,
    parse_provider_config, provider_catalog_to_value, provider_to_value,
    read_connection_config_file, read_provider_catalog_file, read_provider_config_file,
    remove_provider_from_catalog_file, set_provider_in_catalog_file,
    set_provider_in_catalog_file_with, update_connection_config, update_connection_config_file,
    update_connection_config_file_with, update_provider_config, update_provider_config_file,
    update_provider_in_catalog_file, write_connection_config_file, write_provider_catalog_file,
    write_provider_config_file, ConnectionConfig, ConnectionConfigPatch, CreateOptions, ErrorCode,
    ModelConfigError, Provider, WriteOptions,
};
use serde_json::{json, Value};

const CONFIG_FILE_CASES: &str = include_str!("../../testdata/config-file-cases.json");

fn fixture() -> Value {
    serde_json::from_str(CONFIG_FILE_CASES)
        .expect("testdata/config-file-cases.json must parse")
}

fn parse_provider_value(value: &Value) -> Provider {
    parse_provider_config(&value.to_string()).expect("fixture provider must parse")
}

fn expect_code<T: std::fmt::Debug>(
    result: Result<T, ModelConfigError>,
    code: ErrorCode,
    label: &str,
) {
    let err = result.expect_err(&format!("{label}: expected an error"));
    assert_eq!(err.code, code, "{label}: {err}");
    assert!(!err.message.is_empty(), "{label}: empty message");
}

fn expect_invalid<T: std::fmt::Debug>(result: Result<T, ModelConfigError>, label: &str) {
    expect_code(result, ErrorCode::InvalidProvider, label);
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "routerplus-config-file-test-{}-{id}",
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

#[test]
fn provider_to_value_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["providerSerialization"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let provider = parse_provider_value(&item["input"]);
        assert_eq!(provider_to_value(&provider), item["expected"], "{name}");
        // Direct serialization preserves the canonical field order.
        let direct: Value =
            serde_json::from_str(&serde_json::to_string(&provider).unwrap()).unwrap();
        assert_eq!(direct, item["expected"], "{name} direct");
    }
    expect_invalid(
        parse_provider_config(r#"{"id":"broken"}"#),
        "provider missing auth",
    );
}

#[test]
fn provider_catalog_to_value_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["providerCatalogSerialization"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let providers: Vec<Provider> = item["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(parse_provider_value)
            .collect();
        let source = item["source"].as_str();
        assert_eq!(
            provider_catalog_to_value(&providers, source),
            item["expected"],
            "{name}"
        );
    }
}

#[test]
fn connection_config_to_value_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["connectionSerialization"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let config =
            parse_connection_config(&item["input"].to_string()).expect("fixture config parses");
        assert_eq!(
            connection_config_to_value(&config),
            item["expected"],
            "{name}"
        );
        let direct: Value =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(direct, item["expected"], "{name} direct");
    }
}

#[test]
fn create_connection_config_builder_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["connectionCreate"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let input = &item["input"];
        let api_key = input["apiKey"].as_str().unwrap();
        let mut config = match &input["provider"] {
            Value::String(id) => ConnectionConfig::from_provider_id(id.clone(), api_key),
            Value::Object(_) => {
                ConnectionConfig::from_provider(parse_provider_value(&input["provider"]), api_key)
            }
            other => panic!("{name}: unexpected provider {other}"),
        };
        if let Some(endpoint) = input.get("endpoint").and_then(Value::as_str) {
            config = config.endpoint(endpoint);
        }
        if let Some(model) = input.get("model").and_then(Value::as_str) {
            config = config.model(model);
        }
        if let Some(params) = input.get("params").and_then(Value::as_object) {
            for (key, value) in params {
                config = config.param(key.clone(), value.as_str().unwrap());
            }
        }
        if let Some(headers) = input.get("extraHeaders").and_then(Value::as_object) {
            for (name, value) in headers {
                config = config.extra_header(name.clone(), value.as_str().unwrap());
            }
        }
        assert_eq!(
            connection_config_to_value(&config),
            item["expected"],
            "{name}"
        );
    }
}

#[test]
fn update_provider_config_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["providerPatches"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let base = parse_provider_value(&item["base"]);
        let updated = update_provider_config(&base, &item["patch"]).expect(name);
        assert_eq!(provider_to_value(&updated), item["expected"], "{name}");
        assert_eq!(provider_to_value(&base), provider_to_value(&parse_provider_value(&item["base"])));
    }
    for item in fixture["providerPatchErrors"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let base = parse_provider_value(&item["base"]);
        let result = update_provider_config(&base, &item["patch"]);
        let code = item["code"].as_str().unwrap();
        assert_eq!(code, "INVALID_PROVIDER", "{name}: fixture code");
        expect_invalid(result, name);
    }
}

#[test]
fn update_connection_config_patch_matches_shared_fixture() {
    let fixture = fixture();
    for item in fixture["connectionPatches"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        let base = parse_connection_config(&item["base"].to_string()).unwrap();
        let patch = parse_connection_config_patch(&item["patch"].to_string()).expect(name);
        let updated = update_connection_config(&base, &patch);
        assert_eq!(
            connection_config_to_value(&updated),
            item["expected"],
            "{name}"
        );
        assert_eq!(
            connection_config_to_value(&base),
            connection_config_to_value(
                &parse_connection_config(&item["base"].to_string()).unwrap()
            ),
            "{name} base unchanged"
        );
    }
    for item in fixture["connectionPatchErrors"].as_array().unwrap() {
        let name = item["name"].as_str().unwrap();
        assert_eq!(item["code"].as_str().unwrap(), "INVALID_PROVIDER");
        expect_invalid(
            parse_connection_config_patch(&item["patch"].to_string()),
            name,
        );
    }
}

#[test]
fn connection_config_patch_builder_matches_json_patch() {
    let fixture = fixture();
    let patches = fixture["connectionPatches"].as_array().unwrap();

    // merge_maps_and_set_fields
    let first = &patches[0];
    let base = parse_connection_config(&first["base"].to_string()).unwrap();
    let built = ConnectionConfigPatch::new()
        .endpoint("cn")
        .model("deepseek-reasoner")
        .remove_param("account_id")
        .param("team", "core")
        .extra_header("X-B", "updated")
        .extra_header("X-C", "3");
    let from_json = parse_connection_config_patch(&first["patch"].to_string()).unwrap();
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &built)),
        first["expected"]
    );
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &built)),
        connection_config_to_value(&update_connection_config(&base, &from_json))
    );

    // clear_optional_fields
    let second = &patches[1];
    let base = parse_connection_config(&second["base"].to_string()).unwrap();
    let cleared = ConnectionConfigPatch::new()
        .api_key("sk-2")
        .clear_endpoint()
        .clear_model()
        .clear_params()
        .clear_extra_headers();
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &cleared)),
        second["expected"]
    );

    // replace_with_inline_provider (provider + provider_id builder variants)
    let third = &patches[2];
    let base = parse_connection_config(&third["base"].to_string()).unwrap();
    let inline = parse_provider_value(&third["patch"]["provider"]);
    let inline_patch = ConnectionConfigPatch::new().provider(inline.clone());
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &inline_patch)),
        third["expected"]
    );
    let inline_patch = ConnectionConfigPatch::new().inline_provider(inline);
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &inline_patch)),
        third["expected"]
    );
    let id_patch = ConnectionConfigPatch::new().provider_id("deepseek");
    assert_eq!(
        connection_config_to_value(&update_connection_config(&base, &id_patch)),
        connection_config_to_value(&base)
    );
}

#[test]
fn connection_file_lifecycle() {
    let fixture = fixture();
    let temp = TempDir::new();
    let path = temp.join("nested/connection.json");
    let item = &fixture["connectionSerialization"][1];
    let config = parse_connection_config(&item["input"].to_string()).unwrap();

    let created = create_connection_config_file(&path, &config).unwrap();
    assert_eq!(connection_config_to_value(&created), item["expected"]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        item["expected"]
    );
    assert!(text.ends_with('\n'));
    assert!(text.contains("\n  \"provider\": \"deepseek\",\n  \"api_key\": \"sk-test\""));
    assert_eq!(
        connection_config_to_value(&read_connection_config_file(&path).unwrap()),
        item["expected"]
    );

    expect_code(
        create_connection_config_file(&path, &config),
        ErrorCode::FileExists,
        "create existing file",
    );
    let overwritten = create_connection_config_file_with(
        &path,
        &ConnectionConfig::from_provider_id("deepseek", "sk-overwritten"),
        &CreateOptions {
            overwrite: true,
            pretty: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        connection_config_to_value(&overwritten),
        json!({"provider": "deepseek", "api_key": "sk-overwritten"})
    );
    let compact = std::fs::read_to_string(&path).unwrap();
    assert_eq!(compact, r#"{"provider":"deepseek","api_key":"sk-overwritten"}"#);

    let written = write_connection_config_file(
        &path,
        &ConnectionConfig::from_provider_id("deepseek", "sk-written")
            .param("account_id", "acc")
            .extra_header("X-Test", "1"),
    )
    .unwrap();
    assert_eq!(
        connection_config_to_value(&written),
        json!({
            "provider": "deepseek",
            "api_key": "sk-written",
            "params": {"account_id": "acc"},
            "extra_headers": {"X-Test": "1"}
        })
    );

    let patch = parse_connection_config_patch(
        r#"{"endpoint":"cn","model":"deepseek-chat","params":{"account_id":null,"region":"us"},"extra_headers":{"X-New":"2"}}"#,
    )
    .unwrap();
    let updated = update_connection_config_file(&path, &patch).unwrap();
    let expected_updated = json!({
        "provider": "deepseek",
        "api_key": "sk-written",
        "endpoint": "cn",
        "model": "deepseek-chat",
        "params": {"region": "us"},
        "extra_headers": {"X-Test": "1", "X-New": "2"}
    });
    assert_eq!(connection_config_to_value(&updated), expected_updated);
    assert_eq!(
        connection_config_to_value(&read_connection_config_file(&path).unwrap()),
        expected_updated
    );

    let clear_patch = parse_connection_config_patch(
        r#"{"endpoint":null,"model":null,"params":null,"extra_headers":null}"#,
    )
    .unwrap();
    let cleared = update_connection_config_file_with(
        &path,
        &clear_patch,
        &WriteOptions {
            pretty: false,
            ..Default::default()
        },
    )
    .unwrap();
    let expected_cleared = json!({"provider": "deepseek", "api_key": "sk-written"});
    assert_eq!(connection_config_to_value(&cleared), expected_cleared);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        r#"{"provider":"deepseek","api_key":"sk-written"}"#
    );

    let before_invalid = std::fs::read_to_string(&path).unwrap();
    expect_invalid(
        parse_connection_config_patch(r#"{"endpoint":5}"#),
        "invalid patch json",
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before_invalid);
}

#[test]
fn connection_file_errors() {
    let temp = TempDir::new();
    expect_code(
        read_connection_config_file(&temp.join("missing.json")),
        ErrorCode::IoError,
        "missing file",
    );
    expect_code(
        create_connection_config_file_with(
            &temp.join("no-parent/connection.json"),
            &ConnectionConfig::from_provider_id("deepseek", "sk"),
            &CreateOptions {
                create_directories: false,
                ..Default::default()
            },
        ),
        ErrorCode::IoError,
        "missing parent",
    );
    let invalid = temp.join("invalid.json");
    std::fs::write(&invalid, "{not json").unwrap();
    expect_invalid(read_connection_config_file(&invalid), "invalid json");
}

#[test]
fn provider_file_lifecycle() {
    let fixture = fixture();
    let temp = TempDir::new();
    let path = temp.join("providers/minimal.json");
    let minimal = parse_provider_value(&fixture["providerSerialization"][0]["input"]);
    let minimal_expected = &fixture["providerSerialization"][0]["expected"];

    let created = create_provider_config_file(&path, &minimal).unwrap();
    assert_eq!(provider_to_value(&created), *minimal_expected);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), *minimal_expected);
    assert!(text.ends_with('\n'));
    assert!(text.starts_with("{\n  \"id\": \"minimal\",\n  \"display_name\": {"));
    assert_eq!(
        provider_to_value(&read_provider_config_file(&path).unwrap()),
        *minimal_expected
    );

    expect_code(
        create_provider_config_file(&path, &minimal),
        ErrorCode::FileExists,
        "provider file exists",
    );
    let patch = &fixture["providerPatches"][0];
    let updated = update_provider_config_file(&path, &patch["patch"]).unwrap();
    assert_eq!(provider_to_value(&updated), patch["expected"]);
    assert_eq!(
        provider_to_value(&read_provider_config_file(&path).unwrap()),
        patch["expected"]
    );

    let full = parse_provider_value(&fixture["providerSerialization"][1]["input"]);
    let unicode_path = temp.join("providers/full.json");
    create_provider_config_file_with(
        &unicode_path,
        &full,
        &CreateOptions {
            pretty: false,
            ..Default::default()
        },
    )
    .unwrap();
    let unicode_text = std::fs::read_to_string(&unicode_path).unwrap();
    assert!(unicode_text.contains("完整"));
    assert!(!unicode_text.contains("\\u5b8c"));
    assert!(!unicode_text.contains('\n'));
    assert_eq!(
        serde_json::from_str::<Value>(&unicode_text).unwrap(),
        provider_to_value(&full)
    );
    write_provider_config_file(&unicode_path, &minimal).unwrap();
    assert_eq!(
        provider_to_value(&read_provider_config_file(&unicode_path).unwrap()),
        *minimal_expected
    );
}

#[test]
fn catalog_file_lifecycle() {
    let fixture = fixture();
    let temp = TempDir::new();
    let path = temp.join("catalog/providers.json");
    let minimal = parse_provider_value(&fixture["providerSerialization"][0]["input"]);
    let mut second = minimal.clone();
    second.id = "minimal_two".to_string();
    second.display_name = routerplus::LocalizedText::uniform("Minimal Two");
    let providers = vec![minimal.clone(), second.clone()];

    let created =
        create_provider_catalog_file(&path, &providers, Some("test/catalog")).unwrap();
    assert_eq!(created.len(), 2);
    let expected_doc = provider_catalog_to_value(&providers, Some("test/catalog"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected_doc);
    assert!(text.starts_with("{\n  \"schema_version\": 1,\n  \"source\": \"test/catalog\",\n  \"providers\": ["));
    assert_eq!(
        read_provider_catalog_file(&path)
            .unwrap()
            .iter()
            .map(|provider| provider.id.as_str())
            .collect::<Vec<_>>(),
        vec!["minimal", "minimal_two"]
    );

    expect_code(
        create_provider_catalog_file(&path, &[minimal.clone()], None),
        ErrorCode::FileExists,
        "catalog exists",
    );
    write_provider_catalog_file(&path, &[minimal.clone()], None).unwrap();
    let without_source: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(without_source["schema_version"], 1);
    assert!(without_source.get("source").is_none());

    create_provider_catalog_file_with(
        &path,
        &[minimal.clone()],
        Some("preserved/source"),
        &CreateOptions {
            overwrite: true,
            ..Default::default()
        },
    )
    .unwrap();
    let added = set_provider_in_catalog_file(&path, &second).unwrap();
    assert_eq!(
        added.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["minimal", "minimal_two"]
    );
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["source"], "preserved/source");
    assert_eq!(doc["schema_version"], 1);

    let mut replaced = second.clone();
    replaced.homepage = Some("https://replaced.example".to_string());
    let after_replace = set_provider_in_catalog_file_with(
        &path,
        &replaced,
        &WriteOptions {
            pretty: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(after_replace.len(), 2);
    let compact_text = std::fs::read_to_string(&path).unwrap();
    assert!(!compact_text.contains('\n'));
    let doc: Value = serde_json::from_str(&compact_text).unwrap();
    assert_eq!(doc["source"], "preserved/source");
    assert_eq!(doc["providers"][1]["homepage"], "https://replaced.example");

    let after_update = update_provider_in_catalog_file(
        &path,
        "minimal",
        &json!({
            "homepage": "https://updated.example",
            "description": "Updated catalog provider"
        }),
    )
    .unwrap();
    assert_eq!(
        after_update[0].homepage.as_deref(),
        Some("https://updated.example")
    );
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["source"], "preserved/source");
    assert_eq!(
        doc["providers"][0]["description"]["en"],
        "Updated catalog provider"
    );

    expect_code(
        update_provider_in_catalog_file(&path, "missing", &json!({"homepage": null})),
        ErrorCode::ProviderNotFound,
        "update missing provider",
    );
    expect_code(
        remove_provider_from_catalog_file(&path, "missing"),
        ErrorCode::ProviderNotFound,
        "remove missing provider",
    );
    expect_code(
        update_provider_in_catalog_file(&path, "", &json!({})),
        ErrorCode::ProviderNotFound,
        "update empty id provider",
    );

    let after_remove = remove_provider_from_catalog_file(&path, "minimal_two").unwrap();
    assert_eq!(
        after_remove.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["minimal"]
    );
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["source"], "preserved/source");
    assert_eq!(doc["providers"][0]["id"], "minimal");
}

#[test]
fn catalog_bare_array_and_errors() {
    let fixture = fixture();
    let temp = TempDir::new();
    let minimal = parse_provider_value(&fixture["providerSerialization"][0]["input"]);
    let path = temp.join("bare.json");
    std::fs::write(
        &path,
        serde_json::to_string(&vec![provider_to_value(&minimal)]).unwrap(),
    )
    .unwrap();
    assert_eq!(read_provider_catalog_file(&path).unwrap()[0].id, "minimal");
    let mut second = minimal.clone();
    second.id = "minimal_two".to_string();
    second.display_name = routerplus::LocalizedText::uniform("Minimal Two");
    let added = set_provider_in_catalog_file(&path, &second).unwrap();
    assert_eq!(
        added.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["minimal", "minimal_two"]
    );
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["schema_version"], 1);
    assert!(doc.get("source").is_none());
    assert_eq!(doc["providers"].as_array().unwrap().len(), 2);

    let invalid = temp.join("bad.json");
    std::fs::write(&invalid, "{nope").unwrap();
    expect_invalid(read_provider_catalog_file(&invalid), "invalid catalog json");
    expect_invalid(
        set_provider_in_catalog_file(&invalid, &minimal),
        "invalid catalog json on set",
    );
    expect_code(
        read_provider_catalog_file(&temp.join("absent.json")),
        ErrorCode::IoError,
        "missing catalog",
    );
}

# routerplus (Rust)

LLM 供应商接入配置库（Rust 版）。内置 48 个供应商、331 个端点的连接配置，与 TypeScript / Python 版共享同一份 snake_case 配置格式、JSON Schema 与测试夹具。

- 核心依赖：`serde`、`serde_json`、`regex`
- 默认启用 `http` feature（依赖 `ureq`），提供 `list_models` / `fetch_models`；设置 `default-features = false` 可得到纯解析核心

## 安装

```toml
[dependencies]
routerplus = { path = "../routerplus/rust" }

# 仅核心解析，不带 HTTP 依赖：
# routerplus = { path = "../routerplus/rust", default-features = false }
```

## 快速开始

```rust
use routerplus::{connect, ResolveOptions};

fn main() -> Result<(), routerplus::ModelConfigError> {
    let conn = connect("deepseek", &ResolveOptions::new("sk-..."))?;
    println!("{}", conn.url);          // https://api.deepseek.com/anthropic/v1/messages
    println!("{:?}", conn.headers);    // { "Authorization": "Bearer sk-...", "anthropic-version": "2023-06-01", "content-type": "application/json" }
    println!("{:?}", conn.api_style);  // AnthropicMessages
    println!("{:?}", conn.example_models);
    Ok(())
}
```

## 远程目录（静态 GitHub Pages）

目录发布在 <https://eccstartup.github.io/routerplus/catalog.json>，应用启动时刷新一次即可，不需要在目录变化后重新编译本 crate：

```rust
use routerplus::{refresh_provider_catalog, RefreshCatalogOptions};

let info = refresh_provider_catalog(
    &RefreshCatalogOptions::new().with_cache_path(".routerplus/catalog.json"),
)?;
println!("{} {} {:?}", info.source.as_str(), info.stale, info.revision);
```

默认顺序：6 小时 TTL 的本地缓存 → 带 ETag 的条件请求（304 复用缓存）→ 旧缓存 → 当前内置 / 已安装目录。
默认刷新失败不返回错误，用 `info.source` / `info.stale` / `info.error` 判断；`with_force(true)` 跳过 TTL，
`with_fallback(false)` 让失败返回错误，`with_url` / `with_ttl_seconds` 可覆盖行为。
`install_provider_catalog(json)` 可手动安装自己的目录，`catalog_snapshot()` 查看当前状态，
`reset_provider_catalog()` 回到内置快照。`refresh_provider_catalog` 需要默认的 `http` feature；
关闭后可用 `refresh_provider_catalog_with(options, fetch)` 注入传输层。完整说明见
[docs/static-catalog.md](../docs/static-catalog.md)。

非 chat HTTP 端点用 `call_endpoint` 发送 family 自己的 JSON / multipart / 二进制 body 并返回原始
`bytes` / `text()` / `json()`；`call_model` 仅用于 chat 7 种协议。WebSocket 端点由应用使用
`Connection.url` / `Connection.headers` 自行连接。详见 [docs/calling-models.md](../docs/calling-models.md#10-非-chat-endpoint通用-callendpoint)。

## 共享配置格式

Rust 版接受的 JSON 文档与 TypeScript / Python 完全一致（`schema_version: 1`），详见仓库根目录 [docs/config-format.md](../docs/config-format.md) 与 [schema/](../schema/)。

```rust
use routerplus::{
    parse_provider_config, parse_provider_catalog, parse_connection_config,
    resolve_connection_from_config,
    parse_connection_catalog, connection_catalog_to_value,
    list_connection_catalog_template, resolve_connection_from_catalog,
};

// 1. 单个 provider preset（snake_case JSON）
let provider = parse_provider_config(r#"{
    "id": "acme",
    "display_name": "Acme Cloud",
    "endpoints": [
        { "id": "main", "base_url": "https://api.acme.example", "messages_path": "/v1/messages" }
    ],
    "auth": { "type": "api_key", "header_name": "Authorization", "header_format": "bearer" }
}"#)?;

// 2. 目录文档 { "schema_version": 1, "providers": [...] } 或裸数组
let catalog = parse_provider_catalog(catalog_json)?;

// 3. 共享连接配置：provider 可以是内置 id，也可以是内联预设对象
let config = parse_connection_config(r#"{
    "provider": "cloudflare",
    "api_key": "cf-key",
    "endpoint": "gateway",
    "params": { "account_id": "abc123", "gateway_id": "my-gw" }
}"#)?;
let conn = resolve_connection_from_config(&config)?;

// 4. 拉取模型列表（http feature）
let models = routerplus::list_models_from_config(&config)?;

// 5. Connection Catalog：多条带 id 的基础连接（没有 model；模型动态发现）
let connections = parse_connection_catalog(r#"{
    "schema_version": 1,
    "connections": [
        { "id": "deepseek-personal", "label": "DeepSeek · 个人", "provider": "deepseek",
          "endpoint": "anthropic_endpoint", "api_key": "sk-..." },
        { "id": "anthropic", "provider": "anthropic", "api_key": "" }
    ]
}"#)?;
let catalog_conn = resolve_connection_from_catalog(&connections, "deepseek-personal", Some("deepseek-v4-pro"))?;
let catalog_models = routerplus::list_models_from_catalog(&connections, "deepseek-personal")?;
connection_catalog_to_value(&connections);
let template = list_connection_catalog_template(); // 内置 331 条 provider × endpoint 空 Key 模板
```

也可以不用 JSON，直接用 builder 构造同一份 `ConnectionConfig`：

```rust
use routerplus::{resolve_connection_from_config, ConnectionConfig};

let config = ConnectionConfig::from_provider_id("deepseek", "sk-...")
    .model("deepseek-v4-pro");
let conn = resolve_connection_from_config(&config)?;

let inline = ConnectionConfig::from_provider(my_provider, "sk-...")
    .param("region", "us")
    .extra_header("X-Trace", "{api_key}");
```

- `parse_provider_config` / `parse_provider_catalog` / `parse_connection_config` / `parse_connection_catalog` 遇到非法 JSON、缺字段、类型或枚举错误、不支持的 `schema_version` 都返回 `ModelConfigError`（`ErrorCode::InvalidProvider`）。
- `ConnectionConfig` 实现了 `Deserialize`，字段为 `provider`、`api_key`、`endpoint`、`model`、`params`、`extra_headers`。
- `ConnectionCatalogEntry` 在 Connection Config 基础上增加 `id` 与可选 `label`；配置里没有 `model`，解析时会被忽略。
- `list_models_from_config_with(&config, fetch)` 支持自定义传输层（仅 `http` feature）。

### 创建与修改配置文件

以下 API 在 `--no-default-features` 下同样可用：

```rust
use std::path::Path;
use serde_json::json;
use routerplus::{
    // 内存 API：规范序列化与 Patch
    provider_to_value, provider_catalog_to_value, connection_config_to_value,
    update_connection_config, update_provider_config, parse_connection_config_patch,
    // 文件 API
    ConnectionConfig, ConnectionConfigPatch,
    read_connection_config_file, create_connection_config_file,
    write_connection_config_file, write_connection_config_file_with,
    update_connection_config_file,
    read_provider_config_file, create_provider_config_file,
    write_provider_config_file, update_provider_config_file,
    read_provider_catalog_file, create_provider_catalog_file,
    write_provider_catalog_file, set_provider_in_catalog_file,
    update_provider_in_catalog_file, remove_provider_from_catalog_file,
    read_connection_catalog_file, create_connection_catalog_file,
    write_connection_catalog_file, set_connection_in_catalog_file,
    update_connection_in_catalog_file, remove_connection_from_catalog_file,
    ensure_connection_catalog_file, sync_connection_catalog_file_with_template,
    ConnectionCatalogEntry, ConnectionCatalogTemplateSyncOptions,
    ConnectionProvider,
    CreateOptions, WriteOptions,
};

let connection_path = Path::new("config/connection.json");
let config = ConnectionConfig::from_provider_id("deepseek", "sk-...")
    .model("deepseek-v4-pro");

// 创建配置文件（默认自动创建父目录；目标已存在返回 FILE_EXISTS，可用 CreateOptions.overwrite = true 覆盖）
create_connection_config_file(connection_path, &config)?;

// 局部修改：Patch 可由 JSON 解析或 builder 构造
// 省略字段不变；endpoint/model 为 null 清除；params/extra_headers 为 null 清空，传对象按键合并且 null 值删除键
let patch = parse_connection_config_patch(
    r#"{"model":"deepseek-v4-flash","extra_headers":{"X-Trace":"v2","X-Old":null}}"#,
)?;
let updated = update_connection_config_file(connection_path, &patch)?;

// 供应商预设使用 JSON Merge Patch（RFC 7396）：对象递归合并，null 删除字段，数组/标量替换
update_provider_config_file(
    Path::new("config/provider.json"),
    &json!({"homepage": "https://acme.example", "description": null}),
)?;

// 供应商目录：自动保留 source，按 id 插入/替换、修改、删除
let catalog_path = Path::new("config/providers.json");
create_provider_catalog_file(catalog_path, &[provider.clone()], Some("acme/local"))?;
set_provider_in_catalog_file(catalog_path, &revised_provider)?;
update_provider_in_catalog_file(catalog_path, "acme", &json!({"homepage": "https://acme.example"}))?;
remove_provider_from_catalog_file(catalog_path, "acme")?;

// Connection Catalog：首次按内置模板（全部空 Key）建文件，只追加缺失模板且不覆盖已填 Key
let connections_path = Path::new("config/routerplus.json");
let connections = ensure_connection_catalog_file(connections_path)?;
let entry = ConnectionCatalogEntry {
    id: "deepseek-personal".to_string(),
    label: Some("DeepSeek · 个人".to_string()),
    provider: ConnectionProvider::Id("deepseek".to_string()),
    api_key: "sk-...".to_string(),
    endpoint: Some("anthropic_endpoint".to_string()),
    params: Default::default(),
    extra_headers: Default::default(),
};
set_connection_in_catalog_file(connections_path, &entry)?;
sync_connection_catalog_file_with_template(connections_path)?;

// 紧凑输出、不自动创建目录、覆盖已有文件（带 _with 的版本接收选项）
let options = WriteOptions { pretty: false, create_directories: false };
write_connection_config_file_with(Path::new("out/compact.json"), &updated, &options)?;
```

- 写入 UTF-8 JSON：默认两空格缩进 + 末尾换行，`pretty: false` 为紧凑单行；`create_directories` 默认 `true`
- 不带 `_with` 的 `create_*` / `write_*` / `update_*` / 目录操作函数使用默认选项；`_with` 版本接收 `&CreateOptions` 或 `&WriteOptions`
- 读写失败返回 `IO_ERROR`；`create_*` 目标已存在返回 `FILE_EXISTS`；目录修改/删除找不到 id 返回 `PROVIDER_NOT_FOUND`
- Connection Catalog 文件按 `id` upsert / JSON Merge Patch（`id` 不允许改）/ 删除；`ensure_connection_catalog_file` 仅在文件缺失时按模板创建，`sync_connection_catalog_file_with_template` 只追加缺失项
- POSIX 上新建/覆盖写出的配置文件权限为 `0600`
- `*_to_value` 返回 `serde_json::Value`（Rust 侧对象键顺序不保证与文件一致，语义等价）；文件 API 按规范字段顺序输出
- 完整 API 表、选项与共享夹具说明见 [docs/config-files.md](../docs/config-files.md)

## 端点与 URL 参数

```rust
use routerplus::{connect, ResolveOptions};

let cf = connect(
    "cloudflare",
    &ResolveOptions::new("cf-key")
        .endpoint("gateway") // 默认 "direct"
        .param("account_id", "...")
        .param("gateway_id", "my-gw"),
)?;
assert_eq!(cf.headers["cf-aig-gateway-id"], "my-gw");

let clef = connect(
    "cloudflare_clef",
    &ResolveOptions::new("cf-key")
        .model("clef-flash") // 路径含 {model}，必须提供
        .param("account_id", "..."),
)?;
assert_eq!(clef.api_style, routerplus::ApiStyle::Systemone);
```

- `provider` id 查找大小写不敏感，`-` 会规范成 `_`（`connect("google-ai-studio", ...)` 等价于 `google_ai_studio`）。
- 也可以直接对自定义 `Provider` 调用 `resolve_connection(&provider, &options)`。
- 也可以直接传入 `BTreeMap`：`ResolveOptions { api_key, endpoint, model, params, extra_headers }`，或用 `ResolveOptions::new(key)` 的链式 builder。

## 额外请求头

```rust
let conn = connect(
    "anthropic",
    &ResolveOptions::new("sk-ant-...")
        .extra_header("X-Custom", "{api_key}-suffix")
        .extra_header("x-api-key", "ignored"),
)?;
assert_eq!(conn.headers["X-Custom"], "sk-ant-...-suffix");
assert_eq!(conn.headers["x-api-key"], "sk-ant-..."); // 认证头永远最高优先级
```

合并优先级：`provider.required_headers` < `endpoint.headers` < `extra_headers` < 认证头；大小写不敏感覆盖。`model_discovery.headers` 不含 `content-type`。

## 拉取与解析模型列表（`http` feature，默认开启）

```rust
use routerplus::{connect, list_models, list_models_with, parse_models_response, ResolveOptions};

// 使用 ureq 发起请求
let models = list_models("openai", &ResolveOptions::new("sk-..."))?;
println!("{models:?}");

// 自定义传输层（便于测试或复用现有 HTTP 客户端）：
//   FnOnce(&str, &HeaderMap) -> Result<String, ModelConfigError>
let models = list_models_with("deepseek", &ResolveOptions::new("sk-..."), |url, headers| {
    // 返回响应体字符串；失败返回 ModelConfigError
    my_http_get(url, headers)
})?;

// 已有连接（不经过网络，只做解析）
let conn = connect("openai", &ResolveOptions::new("sk-..."))?;
let body = r#"{"data":[{"id":"m1","display_name":"Model One"}]}"#;
let models = parse_models_response(body, routerplus::ModelsEnvelopeKind::Openai)?;
```

- OAuth 供应商（`openai_codex`、`kiro`）以及禁用模型发现的供应商（`baidu`、`cloudflare_clef`、`minimax`、`ollama`、`tencent`、`typesafe`、`volcengine`）返回的 `model_discovery` 为 `None`，此时 `list_models` 返回 `ModelDiscoveryUnavailable`，不会发起网络请求。
- `list_models` 不要求设置 `model`，即使端点 `messages_path` 含 `{model}`（例如 `google_ai_studio`）。
- 响应解析失败返回 `InvalidResponse`；HTTP 非 2xx 或传输错误返回 `HttpError`。

## 搜索示例模型

```rust
use routerplus::find_models;

let hits = find_models("gemini-2.5-flash");
assert!(hits.iter().any(|h| h.provider_id == "google_ai_studio"));
```

## 目录与校验

```rust
use routerplus::{
    providers, provider_ids, get_provider, require_provider, normalize_provider_id,
    localized_text, validate_provider, validate_json_path,
};

assert_eq!(providers().len(), 28);
assert_eq!(provider_ids()[0], "aiberm");
assert!(get_provider("GOOGLE-AI-STUDIO").is_some());
assert!(require_provider("nope").is_err());
assert_eq!(normalize_provider_id(" Foo-Bar "), "foo_bar");
let openai = require_provider("openai").unwrap();
assert_eq!(localized_text(&openai.display_name, "zh"), "OpenAI 官方 API");

let problems: Vec<String> = validate_provider(&custom_provider); // 空 Vec 表示合法
assert!(validate_json_path("$.data.list[0].n").is_none());
```

## 模板工具

```rust
use routerplus::{placeholders, resolve_template, fill_model, fill_api_key, join_base_path, Params};

assert_eq!(placeholders("/accounts/{account_id}/ai/run/{model}"), vec!["account_id", "model"]);
let mut params = Params::new();
params.insert("account_id".into(), "abc".into());
assert_eq!(resolve_template("/accounts/{account_id}/run/{model}", &params), "/accounts/abc/run/{model}");
assert_eq!(join_base_path("https://api.example.com/", "v1/messages"), "https://api.example.com/v1/messages");
```

## 其他辅助函数

- `auth_header_value(auth, api_key)`：按 `auth.header_format` 格式化认证头
- `api_style_for(auth_type, protocol)`：推导 `ApiStyle`
- `default_models_path(auth_type)`：`/v1beta/models`（Gemini）或 `/v1/models`
- `resolve_models_envelope(auth_type, explicit)`：显式优先，否则 Gemini → `Gemini`，其余 → `Openai`
- `params_used(provider, endpoint)`：端点实际引用的 URL 参数（按声明顺序）
- `AuthType::ALL`：7 种认证类型；枚举（`AuthType`、`ApiStyle`、`ModelsEnvelopeKind`、`EndpointProtocol`、`SystemoneWire`、`AuthHeaderFormat`、`ErrorCode`）均实现 `as_str()` 并支持 serde 序列化/反序列化

## 错误处理

```rust
use routerplus::{connect, ErrorCode, ResolveOptions};

match connect("cloudflare", &ResolveOptions::new("k")) {
    Ok(conn) => { /* ... */ }
    Err(err) => {
        assert_eq!(err.code, ErrorCode::MissingParam);
        eprintln!("{}", err); // "MISSING_PARAM: Missing required URL parameter ..."
    }
}
```

错误码：`ProviderNotFound`（`PROVIDER_NOT_FOUND`）、`EndpointNotFound`、`MissingApiKey`、`MissingModel`、`MissingParam`、`InvalidParam`、`InvalidProvider`、`ModelDiscoveryUnavailable`、`HttpError`、`InvalidResponse`、`UnsupportedApiStyle`、`IoError`（`IO_ERROR`）、`FileExists`（`FILE_EXISTS`）。`ModelConfigError` 实现 `Display` 与 `std::error::Error`，并兼容 `?` 与 `Box<dyn Error>`。

## 自定义 Provider

所有数据结构（`Provider`、`ProviderEndpoint`、`Auth`、`ModelDiscovery` 等）都实现 `Serialize` / `Deserialize`，`LocalizedText` 支持字符串（自动展开到四种语言）或四语言对象。因此可以直接用共享格式的 JSON 反序列化自定义供应商（推荐 `parse_provider_config` 以获得统一的 `INVALID_PROVIDER` 错误），也可以直接构造结构体后交给 `validate_provider` 与 `resolve_connection` 使用。

## 调用模型

统一调用层把一份与供应商无关的聊天请求（文本、图片、工具、思考块往返、推理强度）按连接的 `api_style` 翻译成上游请求，并把响应或流翻译回统一格式。支持非流式、流式、工具调用以及 System One 原始调用。

```rust
use routerplus::{
    call_model, call_system_one, chat_response_to_value, parse_chat_request,
    parse_connection_config, resolve_connection_from_config, stream_model,
    StreamEvent,
};

fn main() -> Result<(), routerplus::ModelConfigError> {
    let conn = resolve_connection_from_config(&parse_connection_config(r#"{
        "provider": "deepseek",
        "api_key": "sk-...",
        "model": "deepseek-v4-pro"
    }"#)?)?;

    let request = parse_chat_request(r#"{
        "system": "You are a concise assistant.",
        "messages": [{"role": "user", "content": "What is the weather in Paris?"}],
        "tools": [{"name": "get_weather", "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}}}],
        "tool_choice": "auto"
    }"#)?;

    // 非流式（默认 ureq 传输，需要默认开启的 http feature）
    let response = call_model(&conn, &request)?;
    println!("{}", chat_response_to_value(&response));

    // 流式
    stream_model(&conn, &request, |event| {
        if let StreamEvent::TextDelta { text } = &event {
            print!("{text}");
        }
    })?;

    // 只准备请求（URL、请求头、请求体）
    let prepared = routerplus::prepare_chat_request(&conn, &request, true)?;
    println!("{} {}", prepared.url, prepared.body);

    // System One 原始决策协议
    let system_one = resolve_connection_from_config(&parse_connection_config(r#"{
        "provider": "typesafe", "api_key": "ts-key", "model": "jev-latest"
    }"#)?)?;
    let decision = call_system_one(&system_one, &serde_json::json!({"query": "hello"}))?;
    println!("{decision:?}");
    Ok(())
}
```

- 关闭默认特性（`--no-default-features`）时，不带 `ureq` 依赖；请使用 `call_model_with` / `stream_model_with` / `stream_model_events_with` / `call_system_one_with` 等接收自定义 `HttpTransport` 的函数，它们始终可用。
- 原生类型字段使用 snake_case，与共享 JSON 一致；`chat_response_to_value` / `stream_event_to_value` 直接输出共享 JSON。
- 覆盖全部 7 种 `ApiStyle`：Anthropic Messages、OpenAI Responses（含 Codex 强制流式）、OpenAI Chat Completions（含 Cloudflare 兼容）、Gemini generateContent、Gemini Interactions、Kiro（AWS Event Stream）与 System One；各协议的字段降级与限制见 [docs/calling-models.md](../docs/calling-models.md)。
- 三语言共享调用夹具：[testdata/call-cases.json](../testdata/call-cases.json)。

## 开发

```bash
cd rust
cargo test                         # 默认启用 http feature
cargo test --no-default-features   # 仅核心解析
cargo doc --open                   # 生成文档
```

测试读取 `../testdata/cases.json`、`../testdata/config-cases.json`、`../testdata/config-file-cases.json` 与 `../testdata/call-cases.json` 跨语言夹具，与 TypeScript / Python 版共享同一组期望结果。

## 许可证

MIT，详见仓库根目录 `LICENSE`。

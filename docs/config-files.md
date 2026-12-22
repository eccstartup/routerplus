# routerplus 配置文件创建与修改 API

routerplus 的 TypeScript、Python、Rust 三个库提供一致的 API，用于：

- 把内存中的配置规范化为共享 snake_case JSON（`schema_version: 1`）
- 创建、读取、写入、局部修改四种配置文件：Provider Preset、Provider Catalog、Connection Config、Connection Catalog
- 从内置 Provider Catalog 生成的 Connection Catalog 模板创建文件、只追加缺失模板项
- 在不手写整份 JSON 的前提下，对连接配置做字段级修改，对供应商预设做 JSON Merge Patch

三语言行为由同一份测试夹具 [`testdata/config-file-cases.json`](../testdata/config-file-cases.json) 校验。共享格式的字段定义见 [docs/config-format.md](config-format.md)。

---

## 1. 规范序列化（内存 API）

解析函数返回的是解码后的对象；下面的函数把它们重新变成规范 snake_case JSON：

- 所有默认值都会被补全，`LocalizedText` 统一展开为 `{ "zh", "zh-Hant", "en", "ja" }`
- 供应商目录输出固定结构：`schema_version`、可选 `source`（为 `null` 时省略）、`providers`
- 连接配置只输出实际设置的字段：`provider`、`api_key`，以及非空的 `endpoint`、`model`、`params`、`extra_headers`；`params` / `extra_headers` 为空对象时省略
- 连接目录输出固定结构：`schema_version: 1`、`connections`；每条输出 `id`、可选 `label`、`provider`、`api_key`，以及实际设置的 `endpoint` / 非空 `params` / 非空 `extra_headers`。**没有 `model` 字段**（输入里的 `model` 被忽略）
- 输入会先经过校验；非法输入报 `INVALID_PROVIDER`

| 能力 | TypeScript | Python | Rust |
| --- | --- | --- | --- |
| 规范化供应商预设 | `providerToJson(input)` | `provider_to_json(input)` | `provider_to_value(&provider)` |
| 规范化供应商目录 | `providerCatalogToJson(providers, options?)` | `provider_catalog_to_json(providers, *, source=None)` | `provider_catalog_to_value(&providers, source)` |
| 规范化连接配置 | `connectionConfigToJson(input)` | `connection_config_to_json(input)` | `connection_config_to_value(&config)` |
| 规范化连接目录 | `connectionCatalogToJson(entries)` | `connection_catalog_to_json(entries)` | `connection_catalog_to_value(&entries)` |

说明：

- TypeScript / Python 的上述函数接受已解析对象、原始 snake_case 对象（dict）或 JSON 字符串；Rust 直接接收强类型引用并返回 `serde_json::Value`（未启用 `preserve_order` 时 `Value` 对象键按字典序排列，语义与字段顺序无关；文件 API 写出的文件仍保持规范字段顺序）。
- TypeScript 的目录函数选项为 `{ source?: string | null }`；Python 使用关键字参数 `source=`；Rust 传 `Option<&str>`。
- `options.source` / `source` 必须是字符串或 `null`（`None`），否则报 `INVALID_PROVIDER`。

---

## 2. 连接配置：创建与字段级修改

### 2.1 创建

| TypeScript | Python | Rust |
| --- | --- | --- |
| `createConnectionConfig(input)` | `create_connection_config(provider, api_key, *, endpoint=None, model=None, params=None, extra_headers=None)` | `ConnectionConfig::from_provider_id(id, api_key)` / `ConnectionConfig::from_provider(provider, api_key)` + builder 方法 |

- TypeScript 的 `ConnectionConfigInput` 使用解码后的 camelCase 字段：`provider`、`apiKey`、`endpoint`、`model`、`params`、`extraHeaders`。`provider` 可以是供应商 id 字符串或完整 `Provider` 对象；`endpoint` / `model` 可传 `null`（视为未设置）。
- Python 返回冻结的 `ConnectionConfig` dataclass，字段为 snake_case。
- Rust 沿用已有的 `ConnectionConfig` builder：`provider_id` / `inline_provider` / `endpoint` / `model` / `param` / `extra_header` 等。
- 结果都会经过完整校验并按规范字段冻结/规范化。

```ts
import { createConnectionConfig } from 'routerplus';

const config = createConnectionConfig({
  provider: 'cloudflare',
  apiKey: 'cf-key',
  endpoint: 'gateway',
  model: 'some-model',
  params: { account_id: 'abc123', gateway_id: 'my-gw' },
  extraHeaders: { 'X-Trace': 'demo' },
});
```

```python
from routerplus import create_connection_config

config = create_connection_config(
    "cloudflare",
    "cf-key",
    endpoint="gateway",
    model="some-model",
    params={"account_id": "abc123", "gateway_id": "my-gw"},
    extra_headers={"X-Trace": "demo"},
)
```

```rust
use routerplus::ConnectionConfig;

let config = ConnectionConfig::from_provider_id("cloudflare", "cf-key")
    .endpoint("gateway")
    .model("some-model")
    .param("account_id", "abc123")
    .param("gateway_id", "my-gw")
    .extra_header("X-Trace", "demo");
```

### 2.2 局部修改（连接配置 Patch）

| TypeScript | Python | Rust |
| --- | --- | --- |
| `updateConnectionConfig(input, patch)` | `update_connection_config(config, patch)` | `update_connection_config(&config, &patch)` |
| `patch: ConnectionConfigPatch`（camelCase 字段） | `patch` 为 snake_case `Mapping` | `patch: ConnectionConfigPatch`，可用 `parse_connection_config_patch(json)` 解析或 builder 构造 |

Patch 语义（三语言一致）：

| Patch 中的值 | 效果 |
| --- | --- |
| 字段省略 | 保持原值不变 |
| `endpoint: null` / `model: null` | 清除该可选字段（存储时省略） |
| `params: null` / `extra_headers: null` | 清空整个映射 |
| `params: { ... }` / `extra_headers: { ... }` | 按键合并；值为 `null` 的键被删除 |
| `provider` | 替换为新的 id 字符串或内联 `Provider` 对象 |
| `api_key` | 替换 API Key（必须是非空字符串） |
| 未知键 | 忽略 |
| 非对象 Patch、字段类型错误 | `INVALID_PROVIDER` |

- 修改不会改变传入对象；结果是校验通过并冻结/规范化的新配置。
- TypeScript / Python 的 `input` 接受解码后的配置、原始 snake_case 对象/dict 或 JSON 字符串。
- Rust 的 `parse_connection_config_patch` 接受 snake_case Patch JSON，区分「缺省 / `null` / 值」三种状态；也可以用 builder 构造：`ConnectionConfigPatch::new().model("...").clear_params().param("k", "v").remove_param("old").extra_header("X-A", "1")...`（完整方法：`provider`、`provider_id`、`inline_provider`、`api_key`、`endpoint`、`clear_endpoint`、`model`、`clear_model`、`param`、`remove_param`、`clear_params`、`extra_header`、`remove_extra_header`、`clear_extra_headers`）。

```ts
import { updateConnectionConfig } from 'routerplus';

const updated = updateConnectionConfig(config, {
  model: 'another-model',
  endpoint: null,
  params: { account_id: 'new-account', gateway_id: null },
  extraHeaders: { 'X-Trace': 'v2', 'X-Old': null },
});
```

```python
from routerplus import update_connection_config

updated = update_connection_config(
    config,
    {
        "model": "another-model",
        "endpoint": None,
        "params": {"account_id": "new-account", "gateway_id": None},
        "extra_headers": {"X-Trace": "v2", "X-Old": None},
    },
)
```

```rust
use routerplus::{parse_connection_config_patch, update_connection_config};

let patch = parse_connection_config_patch(r#"{
    "model": "another-model",
    "endpoint": null,
    "params": { "account_id": "new-account", "gateway_id": null },
    "extra_headers": { "X-Trace": "v2", "X-Old": null }
}"#)?;
let updated = update_connection_config(&config, &patch);
```

---

## 3. 供应商预设：JSON Merge Patch

| TypeScript | Python | Rust |
| --- | --- | --- |
| `updateProviderConfig(input, patch)` | `update_provider_config(input, patch)` | `update_provider_config(&provider, &patch)` |

供应商预设的修改采用 JSON Merge Patch（RFC 7396）语义：

- Patch 必须是对象，否则报 `INVALID_PROVIDER`
- 对象递归合并；`null` 删除对应字段；数组和标量整体替换
- 修改后重新校验并规范化（补全默认值、展开 `LocalizedText`）；校验失败报 `INVALID_PROVIDER`
- 不修改传入对象，返回新的 `Provider`
- TypeScript / Python 的 `input` 与 `patch` 使用 snake_case 键（`.json` 规范格式）；Rust 的 `patch` 是 `serde_json::Value`，通常用 `serde_json::json!` 构造

```ts
import { updateProviderConfig } from 'routerplus';

const provider = updateProviderConfig(providerConfig, {
  display_name: 'Acme Cloud',
  endpoints: [
    { id: 'main', base_url: 'https://api.acme.example', messages_path: '/v1/messages' },
  ],
  description: null, // 删除字段
});
```

```python
from routerplus import update_provider_config

provider = update_provider_config(
    provider_config,
    {
        "display_name": "Acme Cloud",
        "endpoints": [
            {"id": "main", "base_url": "https://api.acme.example", "messages_path": "/v1/messages"}
        ],
        "description": None,  # 删除字段
    },
)
```

```rust
use serde_json::json;
use routerplus::update_provider_config;

let provider = update_provider_config(
    &provider,
    &json!({
        "display_name": "Acme Cloud",
        "description": null
    }),
)?;
```

---

## 4. 配置文件 API

文件 API 读取、校验并写入 UTF-8 JSON 文件，格式与内存 API 完全一致。

### 4.1 函数一览

| 能力 | TypeScript（`routerplus/config-file`） | Python（`routerplus`） | Rust（`routerplus`） |
| --- | --- | --- | --- |
| 读取连接配置 | `readConnectionConfigFile(path)` | `read_connection_config_file(path)` | `read_connection_config_file(&path)` |
| 创建连接配置 | `createConnectionConfigFile(path, config, options?)` | `create_connection_config_file(path, config, *, overwrite=False, pretty=True, create_directories=True)` | `create_connection_config_file(&path, &config)` / `_with(..., &CreateOptions)` |
| 覆盖写入连接配置 | `writeConnectionConfigFile(path, config, options?)` | `write_connection_config_file(path, config, *, pretty=True, create_directories=True)` | `write_connection_config_file(&path, &config)` / `_with` |
| 修改连接配置文件 | `updateConnectionConfigFile(path, patch, options?)` | `update_connection_config_file(path, patch, *, pretty=True, create_directories=True)` | `update_connection_config_file(&path, &patch)` / `_with` |
| 读取供应商预设 | `readProviderConfigFile(path)` | `read_provider_config_file(path)` | `read_provider_config_file(&path)` |
| 创建供应商预设 | `createProviderConfigFile(path, provider, options?)` | `create_provider_config_file(path, provider, *, overwrite=False, pretty=True, create_directories=True)` | `create_provider_config_file(&path, &provider)` / `_with` |
| 覆盖写入供应商预设 | `writeProviderConfigFile(path, provider, options?)` | `write_provider_config_file(path, provider, *, pretty=True, create_directories=True)` | `write_provider_config_file(&path, &provider)` / `_with` |
| 修改供应商预设文件 | `updateProviderConfigFile(path, patch, options?)` | `update_provider_config_file(path, patch, *, pretty=True, create_directories=True)` | `update_provider_config_file(&path, &patch)` / `_with` |
| 读取供应商目录 | `readProviderCatalogFile(path)` | `read_provider_catalog_file(path)` | `read_provider_catalog_file(&path)` |
| 创建供应商目录 | `createProviderCatalogFile(path, providers, options?)` | `create_provider_catalog_file(path, providers, *, source=None, overwrite=False, pretty=True, create_directories=True)` | `create_provider_catalog_file(&path, &providers, source)` / `_with` |
| 覆盖写入供应商目录 | `writeProviderCatalogFile(path, providers, options?)` | `write_provider_catalog_file(path, providers, *, source=None, pretty=True, create_directories=True)` | `write_provider_catalog_file(&path, &providers, source)` / `_with` |
| 目录中插入/替换供应商 | `setProviderInCatalogFile(path, provider, options?)` | `set_provider_in_catalog_file(path, provider, *, pretty=True, create_directories=True)` | `set_provider_in_catalog_file(&path, &provider)` / `_with` |
| 目录中修改供应商 | `updateProviderInCatalogFile(path, providerId, patch, options?)` | `update_provider_in_catalog_file(path, provider_id, patch, *, pretty=True, create_directories=True)` | `update_provider_in_catalog_file(&path, provider_id, &patch)` / `_with` |
| 目录中删除供应商 | `removeProviderFromCatalogFile(path, providerId, options?)` | `remove_provider_from_catalog_file(path, provider_id, *, pretty=True, create_directories=True)` | `remove_provider_from_catalog_file(&path, provider_id)` / `_with` |
| 读取连接目录 | `readConnectionCatalogFile(path)` | `read_connection_catalog_file(path)` | `read_connection_catalog_file(&path)` |
| 创建连接目录 | `createConnectionCatalogFile(path, entries, options?)` | `create_connection_catalog_file(path, entries, *, overwrite=False, pretty=True, create_directories=True)` | `create_connection_catalog_file(&path, &entries)` / `_with` |
| 覆盖写入连接目录 | `writeConnectionCatalogFile(path, entries, options?)` | `write_connection_catalog_file(path, entries, *, pretty=True, create_directories=True)` | `write_connection_catalog_file(&path, &entries)` / `_with` |
| 连接目录中插入/替换连接 | `setConnectionInCatalogFile(path, entry, options?)` | `set_connection_in_catalog_file(path, entry, *, pretty=True, create_directories=True)` | `set_connection_in_catalog_file(&path, &entry)` / `_with` |
| 连接目录中修改连接 | `updateConnectionInCatalogFile(path, id, patch, options?)` | `update_connection_in_catalog_file(path, id, patch, *, pretty=True, create_directories=True)` | `update_connection_in_catalog_file(&path, id, &patch)` / `_with` |
| 连接目录中删除连接 | `removeConnectionFromCatalogFile(path, id, options?)` | `remove_connection_from_catalog_file(path, id, *, pretty=True, create_directories=True)` | `remove_connection_from_catalog_file(&path, id)` / `_with` |
| 模板建文件（缺失才建） | `ensureConnectionCatalogFile(path, options?)` | `ensure_connection_catalog_file(path, *, pretty=True, create_directories=True)` | `ensure_connection_catalog_file(&path)` / `_with` |
| 只追加缺失模板项 | `syncConnectionCatalogFileWithTemplate(path, options?)` | `sync_connection_catalog_file_with_template(path, *, ids=None, pretty=True, create_directories=True)` | `sync_connection_catalog_file_with_template(&path)` / `_with` |

返回值：

- 连接配置 API 返回校验后的 `ConnectionConfig`
- 供应商预设 API 返回校验后的 `Provider`
- 供应商目录 API 返回更新后的供应商列表（TypeScript `readonly Provider[]`、Python `Tuple[Provider, ...]`、Rust `Vec<Provider>`）
- 连接目录 API 返回更新后的连接列表（TypeScript `readonly ConnectionCatalogEntry[]`、Python `Tuple[ConnectionCatalogEntry, ...]`、Rust `Vec<ConnectionCatalogEntry>`）

TypeScript 的文件 API 放在子路径 `routerplus/config-file`，主入口 `routerplus` 不引用 `node:fs` / `node:path`，因此主入口仍可在浏览器等环境打包使用：

```ts
import { updateConnectionConfig } from 'routerplus';
import {
  createConnectionConfigFile,
  createProviderConfigFile,
  readConnectionConfigFile,
  updateConnectionConfigFile,
  updateProviderConfigFile,
  setProviderInCatalogFile,
  updateProviderInCatalogFile,
  removeProviderFromCatalogFile,
  readConnectionCatalogFile,
  createConnectionCatalogFile,
  ensureConnectionCatalogFile,
  syncConnectionCatalogFileWithTemplate,
} from 'routerplus/config-file';
```

### 4.2 写入格式与选项

| 选项 | TypeScript | Python | Rust | 默认值 |
| --- | --- | --- | --- | --- |
| 美化输出 | `pretty` | `pretty`（关键字参数） | `WriteOptions.pretty` / `CreateOptions.pretty` | `true` |
| 自动创建父目录 | `createDirectories` | `create_directories`（关键字参数） | `create_directories` | `true` |
| 允许覆盖已存在文件 | `overwrite`（仅 `create*`） | `overwrite`（仅 `create_*`） | `CreateOptions.overwrite`（仅 `create_*`） | `false` |

- `pretty: true`：两空格缩进、文件末尾带一个 `\n`
- `pretty: false`：紧凑单行 JSON，无末尾换行
- Unicode 字符按 UTF-8 原样写出（Python 使用 `ensure_ascii=False` 和 `newline="\n"`；Rust 文件 API 始终以 UTF-8 写出）
- `create*`：先校验输入，再检查目标文件；目标已存在且未开启 `overwrite` 时抛/返回 `FILE_EXISTS`；不会因为文件已存在而先写入内容
- `write*`：不存在则创建，存在则整体覆盖
- `update*`：读取 → 应用 Patch → 校验 → 写回；校验或 Patch 失败时不会改动磁盘上的原文件
- 文件读取失败、写入失败或创建父目录失败统一报 `IO_ERROR`
- 读取任意配置文件时，非法 JSON / 缺字段 / 类型错误报 `INVALID_PROVIDER`；只有目录文件的「`providerId` 找不到」使用 `PROVIDER_NOT_FOUND`
- macOS / Linux 上新创建和覆盖写出的配置文件权限为 `0600`（`writeText` 以 `0o600` 创建并在覆盖后 `chmod` / `set_permissions`，Windows 忽略）——配置文件可能含明文 `api_key`
- Rust 的 `_with` 版本接收 `&WriteOptions` 或 `&CreateOptions`（用 `CreateOptions { overwrite: true, ..Default::default() }` 或 `WriteOptions::new()` 设置）；不带 `_with` 的便捷函数使用默认选项

### 4.3 供应商目录文件的特殊规则

- 创建/写入的目录文件总是规范对象格式：`{ "schema_version": 1, "source": "...", "providers": [...] }`（`source` 为空时省略）
- 读取与修改 API 兼容裸数组 `[ ... ]`；修改后重写为规范对象格式
- `set*` / `update*` / `remove*` 会保留原目录文件中的 `source`
- `setProviderInCatalogFile` / `set_provider_in_catalog_file`：按 `id` 匹配，存在则替换，不存在则追加
- `updateProviderInCatalogFile` / `update_provider_in_catalog_file`：对指定 `id` 的预设应用 JSON Merge Patch（语义同第 3 节）
- `removeProviderFromCatalogFile` / `remove_provider_from_catalog_file`：按 `id` 删除
- 按 `id` 修改/删除时若找不到该供应商，报 `PROVIDER_NOT_FOUND`
- TypeScript / Python 传入非字符串 `providerId` / `provider_id` 时报 `INVALID_PROVIDER`

### 4.4 连接目录（Connection Catalog）文件的特殊规则

- 连接目录文件没有 `model` / `models`；只有 `connections`（每条带 `id` / 可选 `label` 的 Connection Config）。完整格式、字段与模板见 [docs/config-format.md](config-format.md#14-连接目录connection-catalog)。
- 创建/写入总是规范对象 `{ "schema_version": 1, "connections": [...] }`；读取与修改 API 兼容裸数组，修改后重写为对象。
- `setConnectionInCatalogFile` / `set_connection_in_catalog_file`：按 `id` upsert（存在则替换，不存在则追加）
- `updateConnectionInCatalogFile` / `update_connection_in_catalog_file`：对指定 `id` 的 connection 应用现有 Provider Catalog 同款 JSON Merge Patch（`null` 删除字段、对象递归合并、数组/标量替换）。**`id` 不允许改**，Patch 带不同 `id` 报 `INVALID_PROVIDER`
- `removeConnectionFromCatalogFile` / `remove_connection_from_catalog_file`：按 `id` 删除；修改/删除找不到 id 报 `PROVIDER_NOT_FOUND`；TypeScript / Python 传入非字符串 id 报 `INVALID_PROVIDER`
- 文件含明文 Key：POSIX 上新建或覆盖写出后权限必须为 `0600`（三语言文件 API 都已统一）
- 并发暂不做文件锁；建议应用只通过 `set* / update* / remove*` 做读改写，而不是整份重写

模板 API：

- `listConnectionCatalogTemplate()` / `list_connection_catalog_template()` 返回内置模板（冻结数组 / `tuple` / `&'static [ConnectionCatalogEntry]`）：337 条，`id` 为 `<provider>-<endpoint>`，`api_key` 全空、`params` 全空、没有 model。
- `ensureConnectionCatalogFile(path)`：文件不存在时按模板全量创建；文件已存在时直接读取返回，**不会**自动追加缺失模板。
- `syncConnectionCatalogFileWithTemplate(path, options?)`：只追加文件里没有的模板项，按 `id` 匹配；**永不覆盖**已填 Key 和用户改过的字段；不删用户自己的 connection。`options.ids` / Python `ids=` / Rust `ConnectionCatalogTemplateSyncOptions.ids` 可只同步选中的模板 id；未知模板 id 报 `INVALID_PROVIDER`。没有新增项且文件已存在时不会重写文件（幂等）。
- 这些 API 只在显式调用时合并；普通 `read*` / `set*` 不会把模板加回来。
- 模板 ids 与内置 Provider Catalog 一一对应（49 providers × 337 endpoints）；数据源仍是 `catalog/providers.json`，构建脚本同时生成 `catalog/connection-template.json` 与三语言包内数据。

### 4.5 示例

#### TypeScript

```ts
import {
  createProviderConfigFile,
  createConnectionConfigFile,
  createProviderCatalogFile,
  updateConnectionConfigFile,
  updateProviderConfigFile,
  setProviderInCatalogFile,
  updateProviderInCatalogFile,
  removeProviderFromCatalogFile,
} from 'routerplus/config-file';

// 1. 创建连接配置文件（自动创建 config/ 目录）
createConnectionConfigFile('config/connection.json', {
  provider: 'deepseek',
  apiKey: 'sk-...',
  model: 'deepseek-v4-pro',
});

// 2. 局部修改：改模型、清空额外请求头、删除某个参数
updateConnectionConfigFile('config/connection.json', {
  model: 'deepseek-v4-flash',
  params: { region: null },
  extraHeaders: null,
});

// 3. 创建 / 修改供应商预设文件
createProviderConfigFile('config/provider.json', acmeProvider);
updateProviderConfigFile('config/provider.json', {
  homepage: 'https://acme.example',
  description: null,
});

// 4. 目录文件：创建、插入或替换、局部修改、删除
createProviderCatalogFile('config/providers.json', [acmeProvider], { source: 'acme/local' });
setProviderInCatalogFile('config/providers.json', revisedAcmeProvider);
updateProviderInCatalogFile('config/providers.json', 'acme', { homepage: 'https://acme.example' });
removeProviderFromCatalogFile('config/providers.json', 'acme');

// 紧凑输出、不自动创建目录、允许覆盖
createConnectionConfigFile(
  'config/compact.json',
  { provider: 'deepseek', apiKey: 'sk-...' },
  { overwrite: true, pretty: false, createDirectories: false },
);
```

#### Python

```python
from routerplus import (
    create_connection_config_file,
    create_provider_catalog_file,
    create_provider_config_file,
    remove_provider_from_catalog_file,
    set_provider_in_catalog_file,
    update_connection_config_file,
    update_provider_config_file,
    update_provider_in_catalog_file,
)

create_connection_config_file(
    "config/connection.json",
    {"provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"},
)
update_connection_config_file(
    "config/connection.json",
    {"model": "deepseek-v4-flash", "params": {"region": None}, "extra_headers": None},
)

create_provider_config_file("config/provider.json", acme_provider)
update_provider_config_file(
    "config/provider.json",
    {"homepage": "https://acme.example", "description": None},
)

create_provider_catalog_file("config/providers.json", [acme_provider], source="acme/local")
set_provider_in_catalog_file("config/providers.json", revised_acme_provider)
update_provider_in_catalog_file("config/providers.json", "acme", {"homepage": "https://acme.example"})
remove_provider_from_catalog_file("config/providers.json", "acme")

create_connection_config_file(
    "config/compact.json",
    {"provider": "deepseek", "api_key": "sk-..."},
    overwrite=True,
    pretty=False,
    create_directories=False,
)
```

#### Rust

```rust
use std::path::Path;

use serde_json::json;
use routerplus::{
    create_connection_config_file, create_provider_catalog_file,
    create_provider_config_file, parse_connection_config_patch,
    remove_provider_from_catalog_file, set_provider_in_catalog_file,
    update_connection_config_file, update_provider_config_file,
    update_provider_in_catalog_file, ConnectionConfig, CreateOptions, WriteOptions,
};

fn main() -> Result<(), routerplus::ModelConfigError> {
    let connection_path = Path::new("config/connection.json");
    let config = ConnectionConfig::from_provider_id("deepseek", "sk-...")
        .model("deepseek-v4-pro");
    create_connection_config_file(connection_path, &config)?;

    let patch = parse_connection_config_patch(
        r#"{"model":"deepseek-v4-flash","params":{"region":null},"extra_headers":null}"#,
    )?;
    update_connection_config_file(connection_path, &patch)?;

    let provider_path = Path::new("config/provider.json");
    create_provider_config_file(provider_path, &acme_provider)?;
    update_provider_config_file(
        provider_path,
        &json!({"homepage": "https://acme.example", "description": null}),
    )?;

    let catalog_path = Path::new("config/providers.json");
    create_provider_catalog_file(catalog_path, &[acme_provider.clone()], Some("acme/local"))?;
    set_provider_in_catalog_file(catalog_path, &revised_acme_provider)?;
    update_provider_in_catalog_file(
        catalog_path,
        "acme",
        &json!({"homepage": "https://acme.example"}),
    )?;
    remove_provider_from_catalog_file(catalog_path, "acme")?;

    // 覆盖已有文件 + 紧凑输出 + 不自动创建目录
    let options = CreateOptions {
        overwrite: true,
        pretty: false,
        create_directories: false,
        ..CreateOptions::default()
    };
    create_connection_config_file_with(
        Path::new("config/compact.json"),
        &config,
        &options,
    )?;

    // 其他写操作使用 WriteOptions
    let write_options = WriteOptions { pretty: false, create_directories: true };
    set_provider_in_catalog_file_with(catalog_path, &revised_acme_provider, &write_options)?;
    Ok(())
}
```

---

## 5. 新增错误码

配置文件 API 复用共享错误码，并新增两个：

| 错误码 | 含义 |
| --- | --- |
| `IO_ERROR` | 读取配置文件、写入配置文件或创建父目录失败（文件不存在、权限不足等） |
| `FILE_EXISTS` | `create*File` / `create_*_file` 的目标文件已存在，且未开启 `overwrite` |

与配置文件相关的其他错误码：

| 错误码 | 典型场景 |
| --- | --- |
| `INVALID_PROVIDER` | 配置 JSON 非法、字段/类型校验失败、Patch 不是对象或字段非法、目录文件 JSON 非法、非字符串 `providerId` |
| `PROVIDER_NOT_FOUND` | 修改/删除/解析目录文件时指定的 `id` 不存在（包括连接目录的 connection id） |

完整错误码列表（13 个）见 [docs/calling-models.md](calling-models.md#8-传输层与错误处理) 与 [docs/config-format.md](config-format.md#校验与错误码)。

---

## 6. 共享测试夹具

[`testdata/config-file-cases.json`](../testdata/config-file-cases.json) 覆盖三语言内存 API 的一致性：

- `providerSerialization`：最小预设的默认值补全、完整预设（含 Unicode 本地化文案、多个端点、模型发现、余额发现）的规范输出
- `providerPatches` / `providerPatchErrors`：JSON Merge Patch 的递归合并、数组替换、`null` 删除字段与错误用例
- `providerCatalogSerialization`：带 `source` 与省略 `source` 的目录输出
- `connectionSerialization`：仅 id、完整连接、空可选字段省略、内联预设
- `connectionCreate`：TypeScript camelCase 输入与 Python/Rust snake_case 输入的创建用例
- `connectionPatches` / `connectionPatchErrors`：同时提供 snake_case `patch` 与 TypeScript 用的 `patch_ts`，覆盖映射合并、`null` 清空、内联预设替换与错误用例
- `connectionCatalogSerialization`：连接目录规范序列化（对象/裸数组、`model` 与未知字段丢弃、空 Key 补成 `""`）
- `connectionCatalogPatches` / `connectionCatalogPatchErrors`：连接目录条目的 JSON Merge Patch（`label` / `api_key` / `endpoint` 清空、`params` / `extra_headers` 合并、`id` 不允许改）

[`testdata/connection-catalog-cases.json`](../testdata/connection-catalog-cases.json) 覆盖连接目录的规范往返、裸数组、重复/缺 id、非法 id、空/缺省 `api_key`、内联 Preset 自定义 `base_url`、`params` / `extra_headers`、未知字段忽略、`schema_version: 2` 报错、`model` 字段忽略、按 id 解析连接、空 Key 的 `MISSING_API_KEY`、模型发现与内置模板。

文件读写、父目录创建、`0600` 权限、`overwrite` / `FILE_EXISTS`、`IO_ERROR`、`source` 保留、目录增删改、连接目录文件增删改和模板 `ensure` / `sync` 由三语言各自的文件生命周期测试覆盖。

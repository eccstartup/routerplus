# routerplus 共享配置格式与自定义配置页面指南

routerplus 的 TypeScript、Python、Rust 三个库使用**同一份 snake_case JSON 配置格式**（`schema_version: 1`）。无论配置页面用什么技术栈实现，只要最终输出这份 JSON，就可以直接交给任意一个语言的库解析、校验和解析连接信息。

本文档包括：

1. 四类配置文档：供应商预设、供应商目录、连接配置、连接目录（Connection Catalog）
2. JSON Schema 与解析 API
3. 如何利用配置中的元数据快速实现自己的配置页面
4. 配置文件创建、读取、写入与修改 API（另有专篇 [docs/config-files.md](config-files.md)）

仓库内的 JSON Schema 是机器可读的规范：

- [`schema/provider-preset.schema.json`](../schema/provider-preset.schema.json)
- [`schema/provider-catalog.schema.json`](../schema/provider-catalog.schema.json)
- [`schema/connection-config.schema.json`](../schema/connection-config.schema.json)
- [`schema/connection-catalog.schema.json`](../schema/connection-catalog.schema.json)

内置目录见 [`catalog/providers.json`](../catalog/providers.json)，三语言实现共用同一批测试夹具 [`testdata/config-cases.json`](../testdata/config-cases.json) 与 [`testdata/connection-catalog-cases.json`](../testdata/connection-catalog-cases.json)。创建、写入与修改配置文件（连接配置、供应商预设、供应商目录、连接目录）的 API 见 [docs/config-files.md](config-files.md)。

---

## 1. 四类配置文档

### 1.1 供应商预设（Provider Preset）

一个供应商预设就是一个完整的供应商接入定义，字段与 [`catalog/providers.json`](../catalog/providers.json) 中的每个元素完全一致。所有字段都是 snake_case。

```json
{
  "id": "acme",
  "display_name": {
    "zh": "Acme 云",
    "zh-Hant": "Acme 雲",
    "en": "Acme Cloud",
    "ja": "Acme クラウド"
  },
  "description": {
    "zh": "示例供应商",
    "zh-Hant": "範例供應商",
    "en": "Example provider",
    "ja": "サンプルプロバイダー"
  },
  "homepage": "https://acme.example",
  "docs_url": "https://acme.example/docs",
  "api_key_url": "https://acme.example/keys",
  "compatibility": "verified",
  "compatibility_notes": null,
  "category": "second_party",
  "url_params": [
    {
      "id": "tenant",
      "label": { "en": "Tenant ID", "zh": "租户 ID" },
      "placeholder": { "en": "acme-tenant", "zh": "例如 acme-tenant" },
      "pattern": "^[a-z0-9-]+$"
    }
  ],
  "endpoints": [
    {
      "id": "paygo",
      "label": { "en": "Pay as you go", "zh": "按量付费" },
      "description": { "en": "Global endpoint", "zh": "全球端点" },
      "family": "chat",
      "transport": "http",
      "base_url": "https://{tenant}.acme.example",
      "path": "/v1/messages",
      "region": "global",
      "billing": "pay_as_you_go",
      "protocol": "messages",
      "api_style": null,
      "auth": null,
      "example_models": ["acme-large", "acme-small"],
      "headers": {},
      "systemone_wire": "standard",
      "source_url": "https://acme.example/docs/messages",
      "verified_at": "2026-12-22"
    }
  ],
  "default_endpoint": "paygo",
  "auth": {
    "type": "api_key",
    "header_name": "Authorization",
    "header_format": "bearer"
  },
  "required_headers": { "anthropic-version": "2023-06-01" },
  "forward_headers": [],
  "model_discovery": {
    "enabled": true,
    "path": "/v1/models",
    "url": null,
    "cache_ttl_hours": 24,
    "example_models": ["acme-large", "acme-small"],
    "envelope": null
  },
  "balance_discovery": null,
  "expose_reasoning": false,
  "default_reasoning_effort": null,
  "inject_missing_thinking_placeholder": false,
  "server_tools": []
}
```

#### 顶层字段

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `id` | 是 | – | 供应商唯一标识，建议小写字母、数字、下划线 |
| `display_name` | 是 | – | 本地化名称（见 1.5） |
| `description` | 否 | `null` | 本地化简介 |
| `homepage` | 否 | `null` | 官网地址 |
| `docs_url` | 否 | `null` | 文档地址 |
| `api_key_url` | 否 | `null` | 获取 API Key 的页面，配置页面可直接作为"获取密钥"链接 |
| `compatibility` | 否 | `"untested"` | `verified` / `partial` / `untested` |
| `compatibility_notes` | 否 | `null` | 兼容性说明（本地化文本） |
| `category` | 否 | `"first_party"` | `first_party` / `second_party` / `aggregator` |
| `url_params` | 否 | `[]` | URL 参数声明，见下表 |
| `endpoints` | 是（解析后至少一个端点才能建立连接） | `[]` | 端点列表 |
| `default_endpoint` | 否 | `null` | 未指定端点时使用；为空则用第一个端点 |
| `auth` | 是 | – | 认证定义，见下表 |
| `required_headers` | 否 | `{}` | 所有请求都带的头，支持 `{api_key}` 与 `{url_param}` 占位符 |
| `forward_headers` | 否 | `[]` | 需要透传给上游的请求头名称列表 |
| `model_discovery` | 否 | 见下表 | 模型列表发现配置 |
| `balance_discovery` | 否 | `null` | 余额查询元数据 |
| `expose_reasoning` | 否 | `false` | 是否暴露推理内容 |
| `default_reasoning_effort` | 否 | `null` | `minimal` / `low` / `medium` / `high` / `xhigh` / `max` |
| `inject_missing_thinking_placeholder` | 否 | `false` | 是否注入缺失的 thinking 占位 |
| `server_tools` | 否 | `[]` | 目前只支持 `"web_search"` |

#### `url_params[]`

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `id` | 是 | 参数名，用于 `{id}` 占位符与 `params` 键名 |
| `label` | 否 | 本地化标签，配置页面应展示它（缺省为空本地化文本） |
| `placeholder` | 否 | 本地化输入提示，可为 `null` |
| `pattern` | 是 | 用户输入 `trim()` 后必须匹配的正则表达式 |

#### `endpoints[]`

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `id` | 是 | – | 端点标识 |
| `label` | 否 | 空本地化文本 | 本地化显示名，配置页面用于端点选择 |
| `description` | 否 | `null` | 本地化端点说明 |
| `family` | 否 | `"chat"` | 模型 API family：`chat` / `realtime` / `speech_to_text` / `speech_translation` / `text_to_speech` / `embeddings` / `rerank` / `image_generation` / `image_edit` / `video_generation` / `music_generation` / `moderation` / `ocr` / `3d_generation` / `other` |
| `transport` | 否 | `"http"` | `http` / `websocket`（WebSocket 端点的 `base_url` 使用 `wss://`） |
| `base_url` | 是 | – | 基础地址，可包含 `{url_param}` 占位符 |
| `path` | 是（兼容别名 `messages_path`） | – | 通用请求路径，可包含 `{url_param}` / `{model}` 占位符和查询串模板（如 `/v1/realtime?model={model}`）。序列化规范输出 `path`，输入仍接受旧的 `messages_path`；两者同时出现时值必须一致 |
| `region` | 否 | `null` | 区域标识 |
| `billing` | 否 | `null` | 计费方式标识 |
| `protocol` | 否 | `"messages"` | 对话协议：`messages` / `systemone`；非对话 family 填 `other` |
| `api_style` | 否 | `null` | 非对话 family 的具体调用形状（如 `openai_realtime`、`openai_embeddings`），会作为 `Connection.apiStyle` 暴露；非 `chat` family 必填 |
| `auth` | 否 | `null` | 端点级认证覆盖，结构同顶层 `auth`；`null` 时沿用供应商级认证（例如 Azure Speech 与 Azure OpenAI 用不同认证头） |
| `example_models` | 否 | `[]` | 推荐模型名，配置页面可用于模型下拉提示 |
| `headers` | 否 | `{}` | 端点级请求头 |
| `systemone_wire` | 否 | `"standard"` | `standard` / `cloudflare_run` |
| `source_url` | 否 | `null` | 该端点配置核对时依据的官方文档链接 |
| `verified_at` | 否 | `null` | 核对日期（`YYYY-MM-DD`） |

#### `auth`

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `type` | 是 | – | 对话协议绑定类型 `api_key` / `chatgpt_oauth` / `kiro_oauth` / `gemini_api_key` / `openai_responses_api_key` / `openai_chat_completions_api_key` / `gemini_interactions_api_key`；通用认证 `bearer`（`Authorization: Bearer <key>`）/ `header`（自定义头原样发送）/ `query`（把 `header_name` 作为查询参数名附加到 URL） |
| `header_name` | 是 | – | 认证头名称；`type: "query"` 时是查询参数名 |
| `header_format` | 否 | `"raw"` | `raw`（直接填密钥）/ `bearer`（`Bearer <key>`）/ `token`（`Token <key>`）/ `key`（`Key <key>`） |

#### `model_discovery`

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `enabled` | 否 | `true` | 是否启用通用模型发现 |
| `path` | 否 | `"/v1/models"` | 相对 `base_url` 的模型列表路径 |
| `url` | 否 | `null` | 绝对模型列表地址，优先于 `path` |
| `cache_ttl_hours` | 否 | `24` | 缓存时长（无符号 32 位整数） |
| `example_models` | 否 | `[]` | 推荐模型名 |
| `envelope` | 否 | `null` | `openai` / `gemini` / `cloudflare`，`null` 时自动推导 |

#### `balance_discovery`

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `url` | 是 | – | 余额查询地址 |
| `enabled` | 否 | `true` | 是否启用 |
| `method` | 否 | `"GET"` | `GET` / `POST` |
| `parser` | 否 | `"deepseek"` | `deepseek` / `openrouter` / `json` |
| `cache_ttl_minutes` | 否 | `10` | 缓存时长（无符号 32 位整数） |
| `json` | 否 | `null` | 当 `parser` 为 `json` 时的字段映射，要求 `remaining`、`unit`，可选 `used`、`available`、`divisor`、`low_below` |

> 解析器会忽略未知字段；但已知字段类型或枚举值错误会抛出 `INVALID_PROVIDER`。缺省或空的 `endpoints` 可以被解析，但建立连接时会以 `INVALID_PROVIDER` 拒绝，因此配置页面应至少选择一个端点（JSON Schema 也要求 `minItems: 1`）。

### 1.2 供应商目录（Provider Catalog）

目录文档是一个对象（解析器也接受裸数组）：

```json
{
  "schema_version": 1,
  "source": "routerplus/provider-presets",
  "providers": [ /* Provider Preset 数组 */ ]
}
```

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `schema_version` | 否 | 出现时必须为 `1`（布尔值 `true` 会被拒绝） |
| `source` | 否 | 来源说明，内置目录为 `routerplus/provider-presets` |
| `providers` | 是 | 供应商预设数组 |

自己的配置页面可以直接加载内置 `catalog/providers.json`，或者加载一个用相同格式编写的自有目录（例如来自后端接口），两者使用同一个解析函数。

### 1.3 连接配置（Connection Config）

连接配置是配置页面最终要保存/提交的文档，三个库都接受同一份 JSON：

```json
{
  "provider": "cloudflare",
  "api_key": "cf-key",
  "endpoint": "gateway",
  "model": "some-model",
  "params": {
    "account_id": "abc123",
    "gateway_id": "my-gw"
  },
  "extra_headers": {
    "X-Custom": "value"
  }
}
```

| 字段 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `provider` | 是 | – | 内置供应商 id 字符串，或一个完整的 Provider Preset 对象 |
| `api_key` | 是 | – | API Key（OAuth 供应商为访问令牌）。允许为空字符串通过解析，但解析连接时返回 `MISSING_API_KEY` |
| `endpoint` | 否 | `null` | 端点 id；缺省时使用 `default_endpoint`，再回退到第一个端点 |
| `model` | 否 | `null` | 模型 id；所选端点的 `path`（或别名 `messages_path`）包含 `{model}` 时必填 |
| `params` | 否 | `{}` | `url_params` 的值，键值均为字符串 |
| `extra_headers` | 否 | `{}` | 额外请求头，支持 `{api_key}` 与 `{url_param}` 占位符，键值均为字符串 |

`provider` 也可以内联完整的自定义预设，这样一个配置文件就能自带供应商定义，无需先注册到目录：

```json
{
  "provider": {
    "id": "partial",
    "display_name": { "en": "Partial", "zh-Hant": "部分" },
    "url_params": [
      { "id": "region", "label": { "en": "Region" }, "placeholder": "region code", "pattern": "^[a-z]+$" }
    ],
    "endpoints": [
      {
        "id": "main",
        "base_url": "https://{region}.partial.example",
        "messages_path": "/v1/messages",
        "headers": { "X-Partial": "1" }
      }
    ],
    "auth": { "type": "api_key", "header_name": "Authorization", "header_format": "bearer" }
  },
  "api_key": "sk-test",
  "params": { "region": "us" }
}
```

#### 解析连接时的规则

- 只会校验**所选端点实际引用**的 `url_params`：扫描 `endpoint.base_url`、`path`（`messages_path` 别名）、端点 `headers`、`required_headers` 与 `model_discovery.url`。未被引用的声明参数会被忽略。
- URL 参数会先 `trim()`，再按 `pattern` 校验；缺少参数报 `MISSING_PARAM`，不匹配报 `INVALID_PARAM`。
- 请求头合并优先级（从低到高，大小写不敏感）：`required_headers` → `endpoint.headers` → `extra_headers` → 生效的认证头（端点 `auth` 优先于供应商 `auth`）。认证头永远最高优先级；消息请求最后附加 `content-type: application/json`。`type: "query"` 的认证不会写请求头，而是把 `header_name` 作为查询参数附加到解析后的 URL（连接结果和模型发现 URL 都会带）。
- 非 `chat` family 的端点同样能解析出 `base_url` / `path` / `headers` / 认证与 `Connection.apiStyle`（来自端点 `api_style`）、`Connection.family`、`Connection.transport`；`callModel` / `streamModel` 只处理 chat 的 7 种对话协议，对非 chat 端点会抛 `UNSUPPORTED_API_STYLE`。非 chat HTTP 端点用通用的 `callEndpoint` 发送（自带 family 载荷，库返回原始 JSON/二进制响应），WebSocket 端点用 `Connection.url` / `Connection.headers` 自行连接；详见 [calling-models.md](calling-models.md#10-非-chat-endpoint通用-callendpoint)。

### 1.4 连接目录（Connection Catalog）

连接目录是用户本地统一托管各家 API Key 的「模型 API 基础配置」清单：一个文件里放多条带 `id` 的连接，供应用按 `id` 引用。它是新的推荐配置格式，和上面的单条 `Connection Config` 一样只描述连接，**不保存模型选择，也不保存模型参数**。

典型位置是 `~/.config/routerplus/config.json`：

```json
{
  "schema_version": 1,
  "connections": [
    {
      "id": "deepseek-personal",
      "label": "DeepSeek · 个人",
      "provider": "deepseek",
      "endpoint": "anthropic_endpoint",
      "api_key": "sk-…",
      "params": {},
      "extra_headers": {}
    },
    {
      "id": "deepseek-work",
      "label": "DeepSeek · 工作",
      "provider": "deepseek",
      "endpoint": "anthropic_endpoint",
      "api_key": "sk-…"
    },
    {
      "id": "anthropic",
      "label": "Anthropic",
      "provider": "anthropic",
      "api_key": ""
    }
  ]
}
```

连接目录文档也可以写成裸数组 `[ ... ]`；解析器接受对象文档、裸数组或它们的 JSON 字符串。写出总是规范对象 `{ schema_version: 1, connections: [...] }`。

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `schema_version` | 否 | 出现时必须为 `1` |
| `connections` | 是 | 连接数组（必须是数组，不能是对象） |
| `connections[].id` | 是 | 唯一、稳定，匹配 `^[A-Za-z0-9][A-Za-z0-9_-]*$`；应用 config 用它引用 |
| `connections[].label` | 否 | 展示名（字符串） |
| `connections[].provider` | 是 | 内置供应商 id，或完整的 Provider Preset（自定义 URL 走内联预设） |
| `connections[].endpoint` | 否 | 端点 id，规则同 Connection Config |
| `connections[].api_key` | 否 | 字符串；可以省略或空字符串（尚未填 Key 的占位）。空 Key 可以解析出连接配置信息，但真正解析连接会报 `MISSING_API_KEY` |
| `connections[].params` | 否 | `url_params` 的字符串键值对（同 Connection Config） |
| `connections[].extra_headers` | 否 | 额外请求头（同 Connection Config） |

关键约定：

- **配置项里没有 `model` 字段，也没有 `models` 数组**。输入里即使出现 `model` 也会被忽略；模型由应用在调用时从 endpoint 动态发现。
- 没有模型能力、上下文窗口、价格、temperature、thinking 等字段；这些属于各应用自己的 config。
- 未知字段被忽略，写出时丢弃；`params` / `extra_headers` 为空时省略（解析后默认为空映射）。
- 同一个模型的多把 Key = 同一个 `provider`（+ `endpoint`）写多条不同 `id` / `label` / `api_key` 的 connection；应用按 `id` 选。多个应用也可以引用同一个 `id` 共用一把 Key。
- 这只是**本地**统一托管：Key 是文件里的明文 JSON，不是加密存储或云端密钥保险箱。macOS / Linux 上 routerplus 文件 API 写出的权限是 `0600`；不要把配置文件提交进版本库。
- routerplus 不新增模型选择 / 思考程度的类型、常量、命名或值域约定；`callModel` / `streamModel` 的 `model`、`reasoningEffort` 等参数保持原样，存到哪个字段由应用自己决定。

#### 内置常用模板

routerplus 内置一份 Connection Catalog 模板（`catalog/connection-template.json` 及各语言包内的同一份数据），由内置 `catalog/providers.json` 生成：49 家 provider、337 个 endpoint，每个 endpoint 一条模板：

```json
{
  "id": "deepseek-anthropic_endpoint",
  "label": "DeepSeek · China · Pay-as-you-go API",
  "provider": "deepseek",
  "endpoint": "anthropic_endpoint",
  "api_key": "",
  "params": {}
}
```

- `id` 固定为 `<provider id>-<endpoint id>`，升级不会改变已有项的 id。
- 所有模板 `api_key` 都是空字符串、`params` 为空对象，**没有 `model`**。
- 带必填 `url_params` 的 provider（如 Cloudflare 的 `account_id` / `gateway_id`）模板里 `params` 为空，应用应从 `getProvider(...).urlParams` 读取提示让用户补全。
- 三语言 API：`listConnectionCatalogTemplate()` / `list_connection_catalog_template()`、`ensureConnectionCatalogFile(path)` / `ensure_connection_catalog_file(path)`、`syncConnectionCatalogFileWithTemplate(path, options?)` / `sync_connection_catalog_file_with_template(path, ids=...)`。
  - `ensure...`：文件不存在时按模板全量创建（空 Key）；文件已存在时原样读取，不自动追加模板。
  - `sync...`：只按 `id` 追加文件里没有的模板项；**永不覆盖**已填的 `api_key` 和用户改过的字段，不删用户自己的 connection；默认只在显式调用时运行。可以用 `ids` / `options.ids` 限定要补充的模板项。
  - 应用首次启动可调用 `ensure...`，已有文件时用 `listConnectionCatalogTemplate()` 做「加载常用 API」勾选，或 `sync...` 只追加缺失项。

#### 内存 API 与模型发现

| 能力 | TypeScript | Python | Rust |
| --- | --- | --- | --- |
| 解析连接目录 | `parseConnectionCatalog(input)` | `parse_connection_catalog(input)` | `parse_connection_catalog(&str)` |
| 规范化连接目录 JSON | `connectionCatalogToJson(entries)` | `connection_catalog_to_json(entries)` | `connection_catalog_to_value(&entries)` |
| 按 `id` 解析连接（可带模型） | `resolveConnectionFromCatalog(entries, id, model?)` | `resolve_connection_from_catalog(entries, id, model=None)` | `resolve_connection_from_catalog(&entries, id, model)` |
| 按 `id` 拉取模型列表 | `listModelsFromCatalog(entries, id, fetch?)` | `list_models_from_catalog(entries, id, fetch_impl=None)` | `list_models_from_catalog(&entries, id)`（`http` feature） |

`ConnectionCatalogEntry` 继承/扩展 Connection Config，并带 `id` 与可选 `label`；TypeScript 返回冻结的只读数组，Python 返回冻结 dataclass 的 `tuple`，Rust 返回 `Vec<ConnectionCatalogEntry>`。`listModelsFromCatalog` 内部就是对该条 connection 调现有 `listModelsFromConfig`（使用其 provider / endpoint / params / api_key）；空 Key 仍按现有行为报 `MISSING_API_KEY`。应用拿到模型列表后在界面上让用户选，并把 `(connection id, model)` 以及 temperature、thinking 等模型参数存进自己的 config，然后再调用 `resolveConnectionFromCatalog` 解析连接或把模型传给 `callModel` / `streamModel`。

校验错误统一为 `INVALID_PROVIDER` 并带路径（例如 `connections[2].provider`、`connections[1].id`）；按 `id` 找不到 connection 报 `PROVIDER_NOT_FOUND`。共享夹具见 [`testdata/connection-catalog-cases.json`](../testdata/connection-catalog-cases.json)。

### 1.5 本地化文本（LocalizedText）

`display_name`、`description`、`label`、`placeholder` 等字段既可以是一个字符串，也可以是对象：

- 字符串：同时用于 `zh`、`zh-Hant`、`en`、`ja` 四种语言。
- 对象：接受 `zh`、`zh-Hant`（或别名 `zh_hant`）、`en`、`ja`，其余键忽略。
- 缺失 `zh` 或 `zh-Hant` 时回退到 `en`；缺失 `en` 时视为空字符串；缺失 `ja` 时视为空字符串。
- 已提供字段的值必须是字符串，否则报 `INVALID_PROVIDER`。

---

## 2. 解析 API（三语言一致）

| 能力 | TypeScript | Python | Rust |
| --- | --- | --- | --- |
| 解析单个预设 | `parseProviderConfig(input)` | `parse_provider_config(input)` | `parse_provider_config(&str)` |
| 解析目录（对象或数组） | `parseProviderCatalog(input)` | `parse_provider_catalog(input)` | `parse_provider_catalog(&str)` |
| 解析连接配置 | `parseConnectionConfig(input)` | `parse_connection_config(input)` | `parse_connection_config(&str)` |
| 解析连接目录 | `parseConnectionCatalog(input)` | `parse_connection_catalog(input)` | `parse_connection_catalog(&str)` |
| 列出内置连接模板 | `listConnectionCatalogTemplate()` | `list_connection_catalog_template()` | `list_connection_catalog_template()` |
| 规范化供应商预设 JSON | `providerToJson(input)` | `provider_to_json(input)` | `provider_to_value(&provider)` |
| 规范化供应商目录 JSON | `providerCatalogToJson(providers, options?)` | `provider_catalog_to_json(providers, *, source=None)` | `provider_catalog_to_value(&providers, source)` |
| 规范化连接配置 JSON | `connectionConfigToJson(input)` | `connection_config_to_json(input)` | `connection_config_to_value(&config)` |
| 规范化连接目录 JSON | `connectionCatalogToJson(entries)` | `connection_catalog_to_json(entries)` | `connection_catalog_to_value(&entries)` |
| 创建连接配置（内存） | `createConnectionConfig(input)` | `create_connection_config(provider, api_key, ...)` | `ConnectionConfig` builder（`from_provider_id` / `from_provider`） |
| 修改连接配置 / 供应商预设（内存） | `updateConnectionConfig(input, patch)` / `updateProviderConfig(input, patch)` | `update_connection_config(config, patch)` / `update_provider_config(input, patch)` | `update_connection_config(&config, &patch)` / `update_provider_config(&provider, &patch)` |
| 创建 / 读取 / 修改配置文件 | `routerplus/config-file` 子路径（`createConnectionConfigFile` 等） | `create_connection_config_file` 等 | `create_connection_config_file` 等 |
| 解析连接 | `resolveConnectionFromConfig(input)` | `resolve_connection_from_config(input)` | `resolve_connection_from_config(&config)` |
| 拉取模型列表 | `listModelsFromConfig(input, fetch?)` | `list_models_from_config(input, fetch_impl=None)` | `list_models_from_config(&config)`（`http` feature） |
| 从连接目录解析连接 | `resolveConnectionFromCatalog(entries, id, model?)` | `resolve_connection_from_catalog(entries, id, model=None)` | `resolve_connection_from_catalog(&entries, id, model)` |
| 从连接目录拉取模型列表 | `listModelsFromCatalog(entries, id, fetch?)` | `list_models_from_catalog(entries, id, fetch_impl=None)` | `list_models_from_catalog(&entries, id)`（`http` feature） |

说明：

- **TypeScript**：`parseProviderConfig` / `parseProviderCatalog` / `parseConnectionConfig` 接受已解析对象或 JSON 字符串。`ConnectionConfig` 是解码后的 camelCase 接口（`apiKey`、`extraHeaders`），而序列化到磁盘或接口的规范格式始终是 snake_case。`resolveConnectionFromConfig` 与 `listModelsFromConfig` 接受原始 snake_case 对象、`ConnectionConfig` 或 JSON 字符串。
- **Python**：前三个解析函数接受 dict/list 或 JSON 字符串；`ConnectionConfig` 是 snake_case 的冻结 dataclass，`resolve_connection_from_config` / `list_models_from_config` 接受 `ConnectionConfig`、dict 或 JSON 字符串。
- **Rust**：`parse_*` 接受 `&str`；`ConnectionConfig` 实现了 `Deserialize`，也可以直接用 builder（`ConnectionConfig::from_provider_id(...)`）构造。
- 所有格式错误（非法 JSON、缺少必填字段、类型错误、未知枚举值、不支持的 `schema_version`）统一报 `INVALID_PROVIDER`。
- 连接配置 Patch、供应商 JSON Merge Patch、配置文件读写与目录增删改的完整说明和示例见 [docs/config-files.md](config-files.md)。

### 示例

#### TypeScript

```ts
import {
  parseProviderCatalog,
  parseConnectionConfig,
  resolveConnectionFromConfig,
  listModelsFromConfig,
} from 'routerplus';

const providers = parseProviderCatalog(catalogJson); // 目录对象、裸数组或 JSON 字符串均可
const config = parseConnectionConfig(connectionJsonString);

const conn = resolveConnectionFromConfig(config);
console.log(conn.url, conn.headers);

const models = await listModelsFromConfig(config);
```

#### Python

```python
from routerplus import (
    parse_provider_catalog,
    parse_connection_config,
    resolve_connection_from_config,
    list_models_from_config,
)

providers = parse_provider_catalog(catalog_json)
config = parse_connection_config(connection_json_string)

conn = resolve_connection_from_config(config)
print(conn.url, dict(conn.headers))

models = list_models_from_config(config)
```

#### Rust

```rust
use routerplus::{
    list_models_from_config, parse_connection_config, parse_provider_catalog,
    resolve_connection_from_config,
};

let providers = parse_provider_catalog(catalog_json)?;
let config = parse_connection_config(connection_json)?;

let conn = resolve_connection_from_config(&config)?;
println!("{}", conn.url);

let models = list_models_from_config(&config)?;
```

---

## 3. 快速实现自己的配置页面

库本身不附带 UI，但共享格式里的每个字段都带有配置页面需要的展示信息。一个最小可用的配置页面只需要下面几步：

### 步骤 1：展示供应商列表

加载 `catalog/providers.json`（或你自己的目录），用 `parseProviderCatalog` 校验后渲染下拉框/卡片：

- 名称：`display_name`（按当前界面语言选择 `zh` / `zh-Hant` / `en` / `ja`）
- 简介：`description`
- 兼容性标签：`compatibility`（以及 `compatibility_notes`）
- 分类：`category`
- 官网/文档/密钥链接：`homepage`、`docs_url`、`api_key_url`（放在"获取 API Key"按钮上）
- 搜索：内置库的 `findModels` 可以按示例模型反查供应商

### 步骤 2：根据所选供应商渲染表单

表单字段完全由预设元数据驱动，不需要为每个供应商写特例：

1. **API Key**：始终必填（`type="password"`），旁边展示 `auth.type` 与 `auth.header_name`/`header_format` 提示，以及 `api_key_url` 链接。
2. **端点**：如果 `endpoints.length > 1`，渲染单选/下拉框：
   - 选项值：`endpoint.id`
   - 选项标题：`endpoint.label`（为空时回退到 `endpoint.id`）
   - 选项说明：`endpoint.description`、`region`、`billing`
   - 默认选中：`default_endpoint`，为空时第一个端点
   - 模型提示：合并 `endpoint.example_models` 与 `model_discovery.example_models`，作为 `model` 输入框的 `datalist`/建议项
3. **模型**：如果所选端点的 `path`（或 `messages_path` 别名）包含 `{model}`，则模型必填；否则可选。
4. **URL 参数**：遍历供应商的 `url_params`，只渲染**所选端点实际引用**的参数（可以用库的 `paramsUsed(provider, endpoint)` / `params_used` 辅助函数判断）：
   - 输入框标签：`label`，占位符：`placeholder`
   - 前端可用 `pattern` 做即时校验，再在提交前调用库的解析函数做最终校验
   - 输出到 `params[param.id]`，值先 `trim()`
5. **高级选项**：可选的额外请求头（键值对，输出到 `extra_headers`）。

所有文本都可以按当前语言从 `LocalizedText` 取值，并能安全地处理缺失翻译。

### 步骤 3：输出并校验共享连接配置

把表单状态组装成 1.3 节的 snake_case 对象：

```js
// 浏览器/任意 JS 环境中的纯数据组装，不依赖任何 UI 框架
function buildConnectionConfig(state, provider, endpoint) {
  const params = {};
  for (const param of provider.url_params) {
    const value = (state.params?.[param.id] ?? '').trim();
    if (value) params[param.id] = value;
  }
  const config = {
    provider: provider.id,          // 或直接放入自定义预设对象 provider
    api_key: state.apiKey ?? '',
    endpoint: endpoint.id,
    model: state.model?.trim() || null,
    params,
    extra_headers: state.extraHeaders ?? {},
  };
  // 去掉空值，保持文件干净（可选）
  if (!config.model) delete config.model;
  return config;
}
```

然后在保存前用库校验：

```ts
import { resolveConnectionFromConfig } from 'routerplus';

try {
  const connection = resolveConnectionFromConfig(buildConnectionConfig(state, provider, endpoint));
  // 校验通过，可以把 config 保存为 JSON 或发送给后端
  await saveConfig(JSON.stringify(config, null, 2));
} catch (err) {
  // err.code 为 MISSING_API_KEY / MISSING_PARAM / INVALID_PARAM / MISSING_MODEL 等
  showError(err.code, err.message);
}
```

如果配置页面是 Python 后端渲染，同样可以：

```python
from routerplus import ModelConfigError, resolve_connection_from_config

try:
    connection = resolve_connection_from_config(config_dict)
except ModelConfigError as exc:
    # exc.code / exc.message 可直接映射到表单错误提示
    ...
```

这样得到的配置 JSON 可以在 TypeScript、Python、Rust 三个库中直接使用，无需任何字段名转换。

需要直接生成/修改配置文件时，也可以使用库提供的文件 API（如 `createConnectionConfigFile` / `updateConnectionConfigFile` / `create_connection_config_file` / `update_connection_config_file`），它们会自动完成校验、规范化、父目录创建与 UTF-8 JSON 写入，详见 [docs/config-files.md](config-files.md)。

### 最小字段映射表（配置页面 → 共享 JSON）

| 页面控件 | 共享 JSON 字段 |
| --- | --- |
| 供应商选择 | `provider`（内置 id 或完整预设对象） |
| 密钥输入 | `api_key` |
| 端点选择（默认 `default_endpoint`） | `endpoint` |
| 模型输入/建议 | `model` |
| 动态 URL 参数输入 | `params[id]`（来自 `url_params[].id`） |
| 额外请求头条目 | `extra_headers[name]` |
| 所有标签/占位符/说明 | 来自 `display_name`、`description`、`url_params[].label/placeholder`、`endpoints[].label/description` |

### 校验与错误码

| 错误码 | 典型触发场景 |
| --- | --- |
| `INVALID_PROVIDER` | 配置文档 JSON 非法、缺字段、类型/枚举错误、`schema_version` 非 1、没有端点、Patch/Patch 字段非法、连接目录 `id` 重复或格式不合法 |
| `PROVIDER_NOT_FOUND` | `provider` 字符串不是内置供应商 id，目录文件中找不到要修改/删除的供应商 id，或连接目录中找不到指定 connection `id` |
| `ENDPOINT_NOT_FOUND` | `endpoint` 不存在 |
| `MISSING_API_KEY` | `api_key` 为空或仅空白 |
| `MISSING_MODEL` | 端点路径需要 `{model}` 但未提供 |
| `MISSING_PARAM` | 缺少必需的 URL 参数或为空白 |
| `INVALID_PARAM` | URL 参数不匹配 `pattern` |
| `MODEL_DISCOVERY_UNAVAILABLE` | 该供应商标记禁用模型发现 |
| `HTTP_ERROR` | 拉取模型列表时网络失败或非 2xx |
| `INVALID_RESPONSE` | 模型列表响应无法解析 |
| `UNSUPPORTED_API_STYLE` | 使用了与端点 API 风格不匹配的调用接口（如对 System One 端点发起聊天调用） |
| `IO_ERROR` | 读写配置文件或创建父目录失败 |
| `FILE_EXISTS` | 创建配置文件时目标已存在且未开启 `overwrite` |

---

## 4. 与内置目录的关系

- 三语言包内置的目录由同一份 [`catalog/providers.json`](../catalog/providers.json) 生成，运行时都通过同一套共享格式解析器加载（TypeScript 的 `catalog.ts` 调用 `parseProviderCatalog`，Python 与 Rust 反序列化同一份 JSON）。
- 内置 Connection Catalog 模板由同一份目录生成：`catalog/connection-template.json` 及各语言包内嵌的 `connection-template.json` / `connection-template.ts`；模板里的 provider、endpoint、展示名都来自 `catalog/providers.json`，不再维护另一份列表。
- 重新生成目录后，`parseProviderCatalog` 的解析结果就是库中 `providers()` / `providers` / `get_provider` 使用的数据，不存在第二套字段命名。
- 测试夹具 [`testdata/config-cases.json`](../testdata/config-cases.json) 同时被三语言测试读取，覆盖默认值、本地化回退、错误码、内联预设和模型列表拉取；[`testdata/connection-catalog-cases.json`](../testdata/connection-catalog-cases.json) 覆盖连接目录的规范往返、裸数组、校验错误、空 Key、`model` 忽略、内联预设、解析与模型发现、内置模板；[`testdata/config-file-cases.json`](../testdata/config-file-cases.json) 覆盖规范序列化、连接创建/Patch、连接目录 Patch、供应商 JSON Merge Patch，保证跨语言行为一致。

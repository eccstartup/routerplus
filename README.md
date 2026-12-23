# routerplus

**模型接入配置库**，提供 **TypeScript / Python / Rust** 三个语言版本。三语言语义一致、共享同一份 snake_case 配置格式、JSON Schema 与测试夹具。

开发者只需要传 `provider` + `apiKey`（个别供应商再加 `account_id` 等参数），就能直接拿到：

- 对话/消息请求的完整 URL（已填好 `base_url`、`path` / 兼容别名 `messages_path`、`url_params` 和 `{model}`）
- 需要发送的全部请求头（按固定优先级合并，`{api_key}` 等占位符已填好）
- 模型列表接口的 URL、请求头、响应格式（`openai` / `gemini` / `cloudflare`）
- 推荐模型名（`example_models`）、模型列表缓存 TTL
- 协议提示：`apiStyle`、`protocol`、`systemoneWire`、`exposeReasoning`、`defaultReasoningEffort`、`injectMissingThinkingPlaceholder`、`serverTools`、`forwardHeaders`
- 余额查询接口的元数据（`balance_discovery`，如 DeepSeek / OpenRouter）
- 甚至可以直接调用 `listModels` 拉取并解析模型列表
- 统一的模型调用层：同一份与供应商无关的聊天请求（文本、图片、工具、思考往返、流式）可直接发给任意连接，库自动按 `apiStyle` 准备请求、发送并把响应/流翻译成统一格式
- 自己的配置页面所需的全部展示元数据：本地化名称/说明、`api_key_url`、`url_params` 的标签/占位符/校验正则、端点列表与示例模型
- Connection Catalog：把各家 API Key / 连接统一托管在一个本地文件（典型位置 `~/.config/routerplus/config.json`）里，一个文件管理多条带 `id` 的模型 API 基础配置（provider / endpoint / params / `api_key`），**不写 model**；内置 49 家 provider × 337 个 endpoint 的常用 API 模板（空 Key），首次启动即可一键建文件
- 配置文件读写 API：创建、读取、写入、局部修改连接配置 / 连接目录 / 供应商预设 / 供应商目录 JSON 文件，以及内存中的规范化序列化与 Patch 修改（POSIX 写出文件权限 `0600`）
- 静态目录服务：目录发布为 GitHub Pages 上的纯静态 JSON；应用启动时 `refreshProviderCatalog()` 拉取最新目录，加模型 / 改端点 / 加供应商不再需要发布新的 routerplus 包
- 非 chat 端点通用调用：`callEndpoint` 复用解析好的 URL / 认证头发送 embeddings、TTS、STT、图片、视频等 family 自己的 JSON / multipart / 二进制请求，返回原始响应

不用再逐个供应商查文档、拼 URL、记认证头格式。

## 共享配置格式

三个库接受**完全相同**的 snake_case JSON 配置（`schema_version: 1`）：

- **Provider Preset**：单个供应商预设，字段与 [`catalog/providers.json`](catalog/providers.json) 中元素一致
- **Provider Catalog**：`{ "schema_version": 1, "source": "...", "providers": [...] }`（也接受裸数组）
- **Connection Config**：`{ "provider": "<id>" | <provider preset>, "api_key": "...", "endpoint"?: "...", "model"?: "...", "params"?: {...}, "extra_headers"?: {...} }`
- **Connection Catalog**：`{ "schema_version": 1, "connections": [ /* 带 id / 可选 label 的 Connection Config */ ] }`（典型位置 `~/.config/routerplus/config.json`；也接受裸数组）。**配置项里没有 `model` / `models`**：模型通过 endpoint 动态发现，应用自己保存 `(connection id, model, reasoningEffort, temperature, ...)`。同一个 provider 的多把 Key 写成多条不同 `id` 的 connection

同一份连接配置 JSON 可以直接交给 TypeScript、Python、Rust 任意一个库解析并建立连接：

```json
{
  "provider": "cloudflare",
  "api_key": "cf-key",
  "endpoint": "gateway",
  "model": "some-model",
  "params": { "account_id": "abc123", "gateway_id": "my-gw" },
  "extra_headers": { "X-Custom": "value" }
}
```

三语言 API 对照：

| 能力 | TypeScript | Python | Rust |
| --- | --- | --- | --- |
| 解析供应商预设 | `parseProviderConfig` | `parse_provider_config` | `parse_provider_config` |
| 解析供应商目录 | `parseProviderCatalog` | `parse_provider_catalog` | `parse_provider_catalog` |
| 解析连接配置 | `parseConnectionConfig` | `parse_connection_config` | `parse_connection_config` |
| 解析连接目录 | `parseConnectionCatalog` / `connectionCatalogToJson` | `parse_connection_catalog` / `connection_catalog_to_json` | `parse_connection_catalog` / `connection_catalog_to_value` |
| 内置连接目录模板 | `listConnectionCatalogTemplate` / `ensureConnectionCatalogFile` / `syncConnectionCatalogFileWithTemplate` | `list_connection_catalog_template` / `ensure_connection_catalog_file` / `sync_connection_catalog_file_with_template` | `list_connection_catalog_template` / `ensure_connection_catalog_file` / `sync_connection_catalog_file_with_template` |
| 规范化配置 JSON | `providerToJson` / `providerCatalogToJson` / `connectionConfigToJson` | `provider_to_json` / `provider_catalog_to_json` / `connection_config_to_json` | `provider_to_value` / `provider_catalog_to_value` / `connection_config_to_value` |
| 创建/修改配置（内存） | `createConnectionConfig` / `updateConnectionConfig` / `updateProviderConfig` | `create_connection_config` / `update_connection_config` / `update_provider_config` | `ConnectionConfig` builder / `update_connection_config` / `update_provider_config` |
| 创建/修改配置文件 | `createConnectionConfigFile` 等（`routerplus/config-file`） | `create_connection_config_file` 等 | `create_connection_config_file` 等 |
| 解析连接 | `resolveConnectionFromConfig` | `resolve_connection_from_config` | `resolve_connection_from_config` |
| 拉取模型列表 | `listModelsFromConfig` | `list_models_from_config` | `list_models_from_config` |
| 从连接目录解析连接 / 拉取模型 | `resolveConnectionFromCatalog` / `listModelsFromCatalog` | `resolve_connection_from_catalog` / `list_models_from_catalog` | `resolve_connection_from_catalog` / `list_models_from_catalog` |
| 解析统一聊天请求 | `parseChatRequest` | `parse_chat_request` | `parse_chat_request` |
| 准备上游请求 | `prepareChatRequest` | `prepare_chat_request` | `prepare_chat_request` |
| 调用模型（非流式） | `callModel` | `call_model` | `call_model` / `call_model_with` |
| 流式调用模型 | `streamModel` | `stream_model` | `stream_model` |
| 原始 System One 调用 | `callSystemOne` | `call_system_one` | `call_system_one` |

机器可读 JSON Schema：

- [`schema/provider-preset.schema.json`](schema/provider-preset.schema.json)
- [`schema/provider-catalog.schema.json`](schema/provider-catalog.schema.json)
- [`schema/connection-config.schema.json`](schema/connection-config.schema.json)
- [`schema/connection-catalog.schema.json`](schema/connection-catalog.schema.json)

完整的字段表、默认值、本地化回退规则、校验规则、Connection Catalog 与内置模板说明，以及**如何快速搭建自己的配置页面**，见 [docs/config-format.md](docs/config-format.md)。配置文件创建、写入、局部修改、目录增删改、连接目录文件 API 与 `0600` 权限见 [docs/config-files.md](docs/config-files.md)。统一模型调用层（请求/响应/流式事件格式、7 种 API 协议的调用方式与限制、System One 原始调用、传输层与错误处理）见 [docs/calling-models.md](docs/calling-models.md)。

### 自带元数据，轻松做自己的配置页面

库本身不附带 UI；配置页面可以直接由共享格式驱动：

1. 加载 `catalog/providers.json`（或自有目录）展示供应商：`display_name`、`description`、`compatibility`、`api_key_url`
2. 按所选预设渲染表单：
   - `api_key` 输入框 + 获取密钥链接
   - 端点选择：`endpoints[].label` / `description` / `example_models`，默认 `default_endpoint`
   - 动态 URL 参数：只渲染所选端点实际引用的 `url_params`，使用 `label`、`placeholder`、`pattern`
   - `model` 输入框（路径含 `{model}` 时必填）
   - 可选 `extra_headers`
3. 输出上面的 snake_case 连接配置，调用 `resolveConnectionFromConfig` / `resolve_connection_from_config` 校验并保存

示例代码与字段映射表见 [docs/config-format.md](docs/config-format.md#3-快速实现自己的配置页面)。

## 静态目录服务（GitHub Pages）

目录同时发布为纯静态服务：<https://luyi.science/routerplus/catalog.json>（本仓库 GitHub Pages 的当前实际地址；`eccstartup.github.io/routerplus` 这个 github.io 别名会 301 到这里，因为账号级 Pages 配置了自定义域名 `luyi.science`）。应用启动时调用一次
`refreshProviderCatalog()`（Python：`refresh_provider_catalog`，Rust：`refresh_provider_catalog`）
即可用上最新目录；之后 `providers` / `getProvider` / `resolveConnection` / `findModels` / `listModels`
自动读取新数据，**不用重装 routerplus**。加模型、改 `example_models`、改端点或加供应商，只更新目录
JSON 并推送即可。

- **站点就在本仓库**：`site/` 是发布产物，`.github/workflows/pages.yml` 在**同一个仓库的 Actions** 里构建并部署到
  `github-pages` environment；没有第二个站点仓库、也没有 `gh-pages` 分支。
- 站点文件：`catalog.json`、`manifest.json`（统计 + `catalog_sha256`）、`schemas/`、只读浏览页 `index.html`，以及给 LLM agent 的机器可读说明 `llms.txt`。
- 一次性设置（已完成）：仓库 **Settings → Pages → Build and deployment → Source: GitHub Actions**。
- 维护者流程（最简）：改 `catalog/providers.json` → commit / push 到 `main`。workflow 会运行
  `ruby scripts/emit-catalog.rb`，自动同步三语言内置副本、连接模板和 `site/`，把有变化的生成物提交回
  `main`，然后部署。也可以在本地先运行 `ruby scripts/emit-catalog.rb` 再 push。
- **更新自动化与设计理念的完整说明见 [docs/catalog-automation.md](docs/catalog-automation.md)**（仓库/URL 对照、
  触发条件、自动提交生成物、应用何时看到更新，以及为什么这样设计）。
- 刷新顺序：本地缓存 TTL（默认 6 小时）→ 带 ETag 的条件请求（304 复用缓存）→ 旧缓存 →
  当前已安装 / 内置目录。默认永不因刷新失败抛错，返回的 `source` / `stale` / `error` 说明结果；
  `force: true` 跳过 TTL，`fallback: false` 把失败变成异常；
- 只允许 HTTPS（localhost 调试除外）；安装前按共享格式完整校验，校验失败不会替换现有目录；响应上限 10 MB；
- 缓存只存目录内容和 ETag，不含 API Key。目录决定 API Key 发往哪个域名，请保护好目录发布的写权限，详见
  [docs/static-catalog.md](docs/static-catalog.md)。

```ts
// TypeScript
import { refreshProviderCatalog } from 'routerplus';
const info = await refreshProviderCatalog({ cacheFile: './.routerplus/catalog.json' });
console.log(info.source, info.stale, info.revision);
```

```python
# Python
from routerplus import refresh_provider_catalog
info = refresh_provider_catalog(cache_path=".routerplus/catalog.json")
print(info.source, info.stale, info.revision)
```

```rust
// Rust
use routerplus::{refresh_provider_catalog, RefreshCatalogOptions};
let info = refresh_provider_catalog(
    &RefreshCatalogOptions::new().with_cache_path(".routerplus/catalog.json"),
)?;
```

三语言 API、缓存字段、兼容性与信任边界见 [docs/static-catalog.md](docs/static-catalog.md)；
**更新自动化与设计理念见 [docs/catalog-automation.md](docs/catalog-automation.md)**。

[`llms.txt`](https://luyi.science/routerplus/llms.txt) 面向 LLM agent：它明确要求先下载**支持代码仓库**
<https://github.com/eccstartup/routerplus>（TypeScript / Python / Rust）里的库，再用库接入本目录配置，
而不是自己重新实现 URL 模板、认证头、参数校验和模型发现。它还要求 agent 从用户的统一密钥配置
`~/.config/routerplus/config.json`（Connection Catalog）按 connection id 读取凭据，不要向用户索要
明文 Key，也不要把 Key 写进提示词或发到目录服务。

## 创建与修改配置文件

三个库都提供文件 API，直接创建、读取、覆盖写入和局部修改共享格式的配置文件：

- 连接配置：`readConnectionConfigFile` / `createConnectionConfigFile` / `writeConnectionConfigFile` / `updateConnectionConfigFile`
- 连接目录（推荐）：`readConnectionCatalogFile` / `createConnectionCatalogFile` / `writeConnectionCatalogFile` / `setConnectionInCatalogFile` / `updateConnectionInCatalogFile` / `removeConnectionFromCatalogFile`，以及模板 `ensureConnectionCatalogFile` / `syncConnectionCatalogFileWithTemplate`
- 供应商预设：`readProviderConfigFile` / `createProviderConfigFile` / `writeProviderConfigFile` / `updateProviderConfigFile`
- 供应商目录：`readProviderCatalogFile` / `createProviderCatalogFile` / `writeProviderCatalogFile` / `setProviderInCatalogFile` / `updateProviderInCatalogFile` / `removeProviderFromCatalogFile`

```ts
// TypeScript：文件 API 位于 routerplus/config-file 子路径（主入口保持浏览器可用）
import { createConnectionConfigFile, updateConnectionConfigFile } from 'routerplus/config-file';

createConnectionConfigFile('config/connection.json', {
  provider: 'deepseek',
  apiKey: 'sk-...',
  model: 'deepseek-v4-pro',
});
updateConnectionConfigFile('config/connection.json', {
  model: 'deepseek-v4-flash',
  extraHeaders: { 'X-Trace': 'v2', 'X-Old': null },
});
```

```python
# Python
from routerplus import create_connection_config_file, update_connection_config_file

create_connection_config_file(
    "config/connection.json",
    {"provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"},
)
update_connection_config_file(
    "config/connection.json",
    {"model": "deepseek-v4-flash", "extra_headers": {"X-Trace": "v2", "X-Old": None}},
)
```

```rust
// Rust
use std::path::Path;
use routerplus::{create_connection_config_file, parse_connection_config_patch, update_connection_config_file, ConnectionConfig};

let path = Path::new("config/connection.json");
let config = ConnectionConfig::from_provider_id("deepseek", "sk-...").model("deepseek-v4-pro");
create_connection_config_file(path, &config)?;

let patch = parse_connection_config_patch(r#"{"model":"deepseek-v4-flash","extra_headers":{"X-Trace":"v2","X-Old":null}}"#)?;
update_connection_config_file(path, &patch)?;
```

- 连接配置 Patch：省略字段不变；`endpoint` / `model` 设为 `null` 清除；`params` / `extra_headers` 设为 `null` 清空，传对象按键合并且值为 `null` 的键被删除
- 供应商预设 Patch：JSON Merge Patch（RFC 7396），对象递归合并、`null` 删除字段、数组/标量替换
- 供应商目录操作会自动保留原有 `source`，按 `id` 插入/替换/修改/删除，找不到时报 `PROVIDER_NOT_FOUND`
- 连接目录按 `id` upsert / JSON Merge Patch（`id` 不允许改）/ 删除；`ensure*` 文件不存在时按内置模板全量创建，`sync*` 只追加缺失模板项、永不覆盖已填 Key 与用户改动、不删自定义 connection
- 配置文件可能含明文 `api_key`：POSIX 上新建/覆盖写出的文件权限统一为 `0600`
- 默认输出两空格缩进 + 末尾换行（`pretty: false` 为紧凑单行），默认自动创建父目录；`create*` 目标已存在时报 `FILE_EXISTS`，除非开启 `overwrite`
- 完整 API 表、选项、示例与错误说明见 [docs/config-files.md](docs/config-files.md)

## 内置目录

内置 **49 个供应商、337 个端点**（`source: routerplus/provider-presets`）：

| 供应商 id | 名称 | 认证类型 | 端点数 | 默认端点 | URL 参数 | 兼容性 |
| --- | --- | --- | --- | --- | --- | --- |
| `aiberm` | Aiberm | `api_key` | 7 | `paygo_china` | – | untested |
| `alibaba` | 阿里云百炼 | `api_key` | 22 | `token_plan_team_beijing` | `workspace_id` | verified |
| `anthropic` | Anthropic | `api_key` | 1 | `api_paygo` | – | untested |
| `assemblyai` | AssemblyAI | `header` | 5 | `transcript_async` | – | untested |
| `azure_openai` | Azure OpenAI | `header` | 9 | `chat` | `resource` | untested |
| `azure_speech` | Azure 语音服务 | `header` | 6 | `tts` | `region`、`resource` | untested |
| `baidu` | 百度千帆 | `api_key` | 10 | `coding_plan` | – | untested |
| `black_forest_labs` | Black Forest Labs | `header` | 4 | `flux2_image_generation` | – | untested |
| `cheaperinference` | Cheaper Inference | `api_key` | 12 | `paygo` | – | untested |
| `cloudflare` | Cloudflare Workers AI | `openai_chat_completions_api_key` | 12 | `direct` | `account_id`、`gateway_id` | partial |
| `cloudflare_clef` | Cloudflare Clef | `api_key` | 2 | `direct` | `account_id`、`gateway_id` | verified |
| `cohere` | Cohere | `bearer` | 5 | `chat` | – | untested |
| `deepgram` | Deepgram | `header` | 4 | `stt_prerecorded` | – | untested |
| `deepseek` | DeepSeek | `api_key` | 5 | `anthropic_endpoint` | – | verified |
| `elevenlabs` | ElevenLabs | `header` | 3 | `text_to_dialogue` | – | untested |
| `fal` | fal | `header` | 7 | `flux2_image_generation` | – | untested |
| `fireworks` | Fireworks AI | `api_key` | 4 | `paygo` | – | verified |
| `fish_audio` | Fish Audio | `bearer` | 5 | `tts` | – | untested |
| `google_ai_studio` | Google AI Studio (Gemini) | `gemini_api_key` | 11 | `ai_studio` | – | verified |
| `google_gemini_interactions` | Google Gemini (Interactions API) | `gemini_interactions_api_key` | 12 | `ai_studio` | – | partial |
| `groq` | Groq | `bearer` | 7 | `chat` | – | untested |
| `jina` | Jina AI | `bearer` | 3 | `embeddings` | – | untested |
| `kiro` | Kiro (Amazon AWS) | `kiro_oauth` | 3 | `runtime_us_east_1` | – | verified |
| `lmstudio` | LM Studio（本地） | `header` | 4 | `chat` | – | untested |
| `meshy` | Meshy | `bearer` | 4 | `text_to_3d` | – | untested |
| `minimax` | MiniMax | `api_key` | 11 | `china_coding_plan` | – | untested |
| `mistral` | Mistral AI | `bearer` | 9 | `chat` | – | untested |
| `modelscope` | 魔搭 ModelScope | `api_key` | 2 | `api_endpoint` | – | partial |
| `moonshot` | Moonshot Kimi | `api_key` | 3 | `cn_endpoint` | – | untested |
| `ollama` | Ollama | `api_key` | 7 | `localhost` | – | untested |
| `openai` | OpenAI 官方 API | `openai_responses_api_key` | 12 | `paid` | – | untested |
| `openai_codex` | OpenAI Codex (ChatGPT 订阅) | `chatgpt_oauth` | 1 | `chatgpt_subscription` | – | verified |
| `openrouter` | OpenRouter | `api_key` | 9 | `paygo` | – | verified |
| `qianwen` | 千问AI平台 | `api_key` | 6 | `chat_beijing` | – | verified |
| `replicate` | Replicate | `bearer` | 3 | `predictions_image_generation` | – | untested |
| `requesty` | Requesty | `api_key` | 8 | `paygo` | – | verified |
| `siliconflow` | 硅基流动 SiliconFlow | `bearer` | 10 | `chat` | – | untested |
| `stability` | Stability AI | `bearer` | 2 | `stable_audio_3_text_to_audio` | – | untested |
| `stepfun` | 阶跃星辰 Stepfun | `api_key` | 10 | `step_plan` | – | untested |
| `tencent` | 腾讯云大模型 | `api_key` | 11 | `token_plan` | – | untested |
| `together` | Together AI | `bearer` | 9 | `chat` | – | untested |
| `tripo` | Tripo | `bearer` | 3 | `text_to_model` | – | untested |
| `typesafe` | TypeSafe | `api_key` | 1 | `default` | – | verified |
| `ucloud` | 优云智算 UCloud | `api_key` | 6 | `coding_plan` | – | untested |
| `volcengine` | 火山方舟 | `api_key` | 15 | `coding_plan` | – | untested |
| `voyage` | Voyage AI | `bearer` | 2 | `embeddings` | – | untested |
| `xai` | xAI Grok | `api_key` | 11 | `anthropic_endpoint` | – | untested |
| `xiaomi` | 小米 MiMo | `api_key` | 4 | `token_plan_cn` | – | verified |
| `zhipu` | 智谱 GLM | `api_key` | 15 | `cn_endpoint_coding_plan` | – | untested |

供应商 id 查找大小写不敏感，`-` 会自动规范成 `_`（例如 `google-ai-studio` → `google_ai_studio`）。每个端点的完整信息（`base_url`、`path`（兼容别名 `messages_path`）、`family`、`transport`、`region`、`billing`、端点级请求头/示例模型、`protocol`、`api_style`、`source_url`、`verified_at`）都在 `catalog/providers.json` 与各语言包内。

### 模型 API family 覆盖

同一个供应商可以同时提供多个 family（例如 OpenAI 有 chat / realtime / ASR / TTS / embeddings / image / moderation）。**带 ChatRequest / ChatResponse 类型的 `callModel` / `streamModel` 只用于 chat 的 7 种对话协议**，对非 chat 端点仍抛 `UNSUPPORTED_API_STYLE`；非 chat HTTP 端点改用通用的 **`callEndpoint`**：它复用 `resolveConnection` 算好的 URL、认证头与端点请求头，由应用提供该 family 自己的 JSON / multipart / 二进制请求体，库返回原始 JSON / 二进制响应，不做 family 适配器。WebSocket 端点（`Connection.transport == "websocket"`）由应用拿 `Connection.url` 与 `Connection.headers` 自行连接。这样新增一个非 chat 的 HTTP 端点或模型只需要改目录，不需要等 routerplus 发版。详见 [docs/calling-models.md](docs/calling-models.md#10-非-chat-endpoint通用-callendpoint)。

| family | 用途 | provider 数 | endpoint 数 |
| --- | --- | --- | --- |
| `chat` | 文本 / 多模态对话 | 35 | 75 |
| `realtime` | 实时语音（WebSocket） | 16 | 21 |
| `speech_to_text` | 语音转文字 ASR | 29 | 38 |
| `speech_translation` | 语音翻译 | 13 | 15 |
| `text_to_speech` | 文字转语音 TTS | 28 | 37 |
| `embeddings` | 文本 / 多模态向量 | 23 | 29 |
| `rerank` | 重排序 | 11 | 12 |
| `image_generation` | 文生图 | 22 | 27 |
| `image_edit` | 图生图 / 图像编辑 | 19 | 21 |
| `video_generation` | 文生 / 图生视频 | 16 | 19 |
| `music_generation` | 音乐生成 | 11 | 12 |
| `moderation` | 内容审核 | 5 | 5 |
| `ocr` | OCR / 文档解析 | 9 | 10 |
| `3d_generation` | 3D 模型生成 | 5 | 10 |

每个非 `chat` endpoint 都带 `source_url` 与 `verified_at`（2026-12-22 核对），可在 `catalog/providers.json` 中逐条复查。

## 目录结构

```text
routerplus/
├── catalog/providers.json              # 规范目录数据（snake_case，唯一事实来源产物）
├── catalog/connection-template.json    # 内置常用连接模板（providers × endpoints，空 Key，无 model）
├── schema/                             # 四份 JSON Schema（预设 / 目录 / 连接配置 / 连接目录）
├── docs/config-format.md               # 共享配置格式与配置页面实现指南
├── docs/config-files.md                # 配置文件创建/读取/写入/修改 API 指南
├── docs/calling-models.md              # 统一模型调用层（请求/响应/流式事件/协议支持矩阵）
├── scripts/generate.rb                 # 从 provider YAML 生成所有语言目录数据的 Ruby 脚本
├── scripts/generate-connection-template.rb # 从 catalog/providers.json 生成内置连接模板
├── scripts/emit-catalog.rb             # 把 catalog/providers.json 同步到三语言包并重建连接模板
├── scripts/build-site.rb               # 生成 GitHub Pages 站点（catalog.json / manifest.json / schemas）
├── site/                               # GitHub Pages 静态目录站点（catalog.json / manifest.json / schemas / index.html）
├── .github/workflows/pages.yml         # 目录变化时自动部署 site/ 到 GitHub Pages
├── docs/static-catalog.md              # 静态目录服务：使用 / 发布 / 缓存 / 信任边界
├── docs/catalog-automation.md          # 目录更新自动化、仓库/URL 对照、设计理念
├── testdata/cases.json                 # 三语言共享的连接/发现/解析一致性测试夹具
├── testdata/config-cases.json          # 三语言共享的配置格式测试夹具
├── testdata/connection-catalog-cases.json # 三语言共享的 Connection Catalog 测试夹具
├── testdata/config-file-cases.json     # 三语言共享的配置序列化/创建/Patch 测试夹具
├── testdata/call-cases.json            # 三语言共享的模型调用（请求/响应/流/System One）测试夹具
├── typescript/                         # npm 包 routerplus（零运行时依赖，ESM + CJS）
├── python/                             # Python 包 routerplus（仅标准库，Python ≥ 3.9）
└── rust/                               # crate routerplus（serde + regex，可选 ureq HTTP）
```

各语言包内的目录数据与内置连接模板数据内容一致：

- `typescript/src/generated/catalog.ts`（`CATALOG_CONFIG`，共享 snake_case 格式，运行时由 `parseProviderCatalog` 解析）
- `python/src/routerplus/catalog.json`
- `rust/data/catalog.json`（`include_str!` 编译进二进制）
- `catalog/connection-template.json`（及 `typescript/src/generated/connection-template.ts`、`python/src/routerplus/connection_template.json`、`rust/data/connection-template.json`）：由 `catalog/providers.json` 生成的 Connection Catalog 模板

## 快速开始

### TypeScript

```ts
import {
  resolveConnection, listModels, findModels,
  resolveConnectionFromConfig,
} from 'routerplus';

const conn = resolveConnection({ provider: 'deepseek', apiKey: process.env.DEEPSEEK_API_KEY! });

console.log(conn.url);            // https://api.deepseek.com/anthropic/v1/messages
console.log(conn.headers);        // { 'anthropic-version': '2023-06-01', Authorization: 'Bearer ...', 'content-type': 'application/json' }
console.log(conn.apiStyle);       // 'anthropic_messages'
console.log(conn.exampleModels);  // ['deepseek-v4-pro', 'deepseek-v4-flash']

// 直接使用共享 snake_case 连接配置
const shared = resolveConnectionFromConfig(JSON.stringify({
  provider: 'cloudflare',
  api_key: process.env.CLOUDFLARE_API_KEY!,
  endpoint: 'gateway',
  params: { account_id: '...', gateway_id: 'my-gw' },
}));

// 拉取模型列表（默认用全局 fetch，也可以传入自定义实现）
const models = await listModels({ provider: 'openai', apiKey: 'sk-...' });
console.log(models); // 取决于上游返回，例如 [{ id: 'gpt-5.6-sol', displayName: null }, ...]

// 搜索内置示例模型
console.log(findModels('deepseek'));
```

在本仓库内本地使用：

```bash
cd typescript
npm install
npm run build
npm test
```

详见 [typescript/README.md](typescript/README.md)。

### Python

```python
from routerplus import (
    ResolveOptions, resolve_connection, resolve_connection_from_config,
    list_models, find_models,
)

conn = resolve_connection(ResolveOptions(provider="deepseek", api_key="sk-..."))
print(conn.url)             # https://api.deepseek.com/anthropic/v1/messages
print(dict(conn.headers))   # {'Authorization': 'Bearer sk-...', 'anthropic-version': '2023-06-01', 'content-type': 'application/json'}
print(conn.api_style)       # anthropic_messages
print(conn.example_models)  # ('deepseek-v4-pro', 'deepseek-v4-flash')

shared = resolve_connection_from_config({
    "provider": "cloudflare",
    "api_key": "cf-key",
    "endpoint": "gateway",
    "params": {"account_id": "...", "gateway_id": "my-gw"},
})

models = list_models(ResolveOptions(provider="openai", api_key="sk-..."))
print(models)               # 取决于上游返回，例如 [ModelInfo(id='gpt-5.6-sol', display_name=None), ...]

print(find_models("deepseek"))
```

本地安装与测试：

```bash
cd python
pip install -e .
PYTHONPATH=src python3 -m unittest discover -s tests
```

详见 [python/README.md](python/README.md)。

### Rust

```rust
use routerplus::{
    connect, list_models, parse_connection_config, resolve_connection_from_config, ResolveOptions,
};

fn main() -> Result<(), routerplus::ModelConfigError> {
    let conn = connect("deepseek", &ResolveOptions::new("sk-..."))?;
    assert_eq!(conn.url, "https://api.deepseek.com/anthropic/v1/messages");
    assert_eq!(conn.headers["Authorization"], "Bearer sk-...");

    let cf = connect(
        "cloudflare",
        &ResolveOptions::new("cf-key")
            .endpoint("gateway")
            .param("account_id", "...")
            .param("gateway_id", "my-gw"),
    )?;
    println!("{}", cf.url);

    // 解析共享 snake_case 连接配置 JSON
    let shared = parse_connection_config(r#"{
        "provider": "deepseek",
        "api_key": "sk-...",
        "model": "deepseek-v4-pro"
    }"#)?;
    let resolved = resolve_connection_from_config(&shared)?;
    println!("{}", resolved.url);

    let models = list_models("openai", &ResolveOptions::new("sk-..."))?;
    println!("{models:?}");
    Ok(())
}
```

在 `Cargo.toml` 中引用本仓库：

```toml
[dependencies]
routerplus = { path = "../routerplus/rust" }
# 或只要核心解析、不要 HTTP 依赖：
# routerplus = { path = "../routerplus/rust", default-features = false }
```

测试：

```bash
cd rust
cargo test
cargo test --no-default-features
```

详见 [rust/README.md](rust/README.md)。

## 调用模型

三个语言包都提供统一的模型调用层：传入连接与一份与供应商无关的聊天请求，库会按连接的 `apiStyle` 自动准备上游 URL、请求头与请求体，发送后把响应或流式事件翻译成统一的 `ChatResponse` / `StreamEvent`。支持非流式、流式、工具调用、图片、思考块往返（`thinking` + `signature`）、推理强度，以及 System One 原始决策协议调用；也支持注入自定义传输层方便测试或接入自有 HTTP 客户端。

```ts
// TypeScript
const conn = resolveConnectionFromConfig({ provider: 'deepseek', api_key: 'sk-...', model: 'deepseek-v4-pro' });
const response = await callModel(conn, parseChatRequest({
  messages: [{ role: 'user', content: '你好' }],
}));
console.log(chatResponseToJson(response));
```

```python
# Python
conn = resolve_connection_from_config({"provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"})
response = call_model(conn, parse_chat_request({
    "messages": [{"role": "user", "content": "你好"}],
}))
print(chat_response_to_json(response))
```

```rust
// Rust
let conn = resolve_connection_from_config(&parse_connection_config(r#"{
    "provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"
}"#)?)?;
let request = parse_chat_request(r#"{"messages": [{"role": "user", "content": "你好"}]}"#)?;
let response = call_model(&conn, &request)?; // 需要默认的 http feature；关闭后可改用 call_model_with
```

完整的请求/响应/流式事件格式、各协议支持矩阵与降级规则、System One 调用和共享夹具说明见 [docs/calling-models.md](docs/calling-models.md)。

## 核心概念

### 1. Provider / Endpoint

一个 `Provider` 代表一个供应商，包含若干 `Endpoint`（不同区域、计费方式或协议，例如阿里云百炼有 4 个端点，OpenRouter 有 `paygo` 和 `systemone` 两个端点）。`default_endpoint` 指定默认端点；未指定 `endpoint` 时使用它，若 `default_endpoint` 为空则用第一个端点。

### 2. URL 参数（`url_params`）与占位符

模板占位符格式为 `{name}`（`name` 仅含小写字母和下划线）：

- 供应商 `url_params` 声明的参数（如 Cloudflare 的 `account_id`、`gateway_id`）：创建连接时由调用方通过 `params` 传入，会先 `trim`，再按声明的 `pattern` 正则校验。
- 保留占位符 `{model}` / `{api_key}`：允许出现在 `path` 与 `base_url` 中；当路径包含 `{model}` 且未提供 `model` 时抛 `MISSING_MODEL`。`{api_key}` 会在路径/查询串里按 Key 填充。
- 保留占位符 `{api_key}`：只允许出现在请求头值中，创建连接时用 `apiKey` 填充。

只会校验**所选端点实际引用**的参数（扫描 `endpoint.base_url`、`path` / `messages_path`、端点 headers、provider `required_headers`、`model_discovery.url`），其余声明的参数会被忽略，也不会出现在 `Connection.params` 里。

### 3. 请求头合并优先级

从低到高（大小写不敏感覆盖）：

1. `provider.required_headers`（支持 `{api_key}` 和 `url_params`）
2. `endpoint.headers`
3. 调用方 `extra_headers`（支持 `{api_key}`，不支持 `url_params`）
4. 认证头 `provider.auth.header_name`（**永远最高优先级**）
5. 仅消息请求头额外追加 `content-type: application/json`

`Connection.modelDiscovery.headers` 是前 4 步的结果（**不含** `content-type`）。

### 4. apiStyle（协议族）

根据端点 `protocol` 与 `auth.type` 推导：

| 条件 | `apiStyle` |
| --- | --- |
| `protocol == "systemone"` | `systemone` |
| `auth.type == "api_key"`（messages） | `anthropic_messages` |
| `openai_responses_api_key` / `chatgpt_oauth` | `openai_responses` |
| `openai_chat_completions_api_key` | `openai_chat_completions` |
| `gemini_api_key` | `gemini_generate_content` |
| `gemini_interactions_api_key` | `gemini_interactions` |
| `kiro_oauth` | `kiro_codewhisperer` |

### 5. 模型发现（`model_discovery`）

- OAuth 认证类型（`chatgpt_oauth` 对应 `openai_codex`，`kiro_oauth` 对应 `kiro`）走各自的 OAuth 模型接口，**通用模型发现返回 `null`**（`example_models` 仍然可用）。
- `model_discovery.enabled == false`（`baidu`、`cloudflare_clef`、`kiro`、`minimax`、`ollama`、`tencent`、`typesafe`、`volcengine`）时返回 `null`。
- 配置了 `model_discovery.url`（如 `deepseek`、`cloudflare`、`moonshot`、`stepfun`、`xiaomi`）时优先使用它，并填充 `url_params`。
- 否则用 `joinBasePath(base_url, path)`；`path` 为空时回退：Gemini 认证类型用 `/v1beta/models`，其余用 `/v1/models`。
- 响应格式 `envelope`：显式配置优先；否则 Gemini 认证类型为 `gemini`，其余为 `openai`。Cloudflare 显式配置为 `cloudflare`。

`parseModelsResponse` 实现三种响应解析：

- `openai`：`{ data: [{ id | model, display_name? }] }`，空数组或无有效 id 报 `INVALID_RESPONSE`
- `gemini`：`{ models: [{ name, displayName?, supportedGenerationMethods }] }`，仅保留支持 `generateContent` 的模型，去掉 `models/` 前缀
- `cloudflare`：`{ result: [{ name, task: { name } }] }`，仅保留 `task.name == "Text Generation"`，排除 `@cf/cloudflare/clef*` 与 `*-lora`

### 6. 校验

`validateProvider(provider)` 执行语义校验（JSON Schema 无法表达的跨字段约束），返回问题列表，空列表代表合法：

- `url_params` id 仅小写字母/下划线，不能是 `model` / `api_key`，不可重复，`pattern` 必须是合法正则
- 占位符必须已声明，或为允许位置上的保留名
- `systemone` 协议仅允许 `auth.type == "api_key"`；`systemone_wire != standard` 仅允许用于 `systemone` 端点
- `balance_discovery` 的 parser / unit / JSON 路径子集 / divisor 规则
- `server_tools` 仅允许 `auth.type == "api_key"`，仅支持 `web_search` 且不可重复
- 每个声明的 `url_params` 至少被一个端点使用
- `default_endpoint` 必须存在于 `endpoints`

内置 49 个供应商全部通过校验（三语言测试均有断言）。

### 7. 错误码（三语言一致）

| 错误码 | 含义 |
| --- | --- |
| `PROVIDER_NOT_FOUND` | 未知供应商 id |
| `ENDPOINT_NOT_FOUND` | 未知端点 id，或 `default_endpoint` 不在端点列表中 |
| `MISSING_API_KEY` | `apiKey` 为空或仅空白 |
| `MISSING_MODEL` | 端点路径含 `{model}` 但未提供 `model` |
| `MISSING_PARAM` | 缺少必需的 URL 参数（或为空白） |
| `INVALID_PARAM` | URL 参数不匹配 `pattern` |
| `INVALID_PROVIDER` | 配置文档格式不合法、供应商无端点、pattern 非法等 |
| `MODEL_DISCOVERY_UNAVAILABLE` | 该供应商/端点无通用模型发现 |
| `HTTP_ERROR` | HTTP 请求失败（非 2xx 或网络错误），也用于上游流内错误事件与失败的 System One 响应 |
| `INVALID_RESPONSE` | 上游响应无法解析（模型列表、聊天响应/流、System One 响应） |
| `UNSUPPORTED_API_STYLE` | 用聊天调用访问 System One 端点，或用 System One 调用访问非 System One 端点 |
| `IO_ERROR` | 读写配置文件或创建父目录失败 |
| `FILE_EXISTS` | 创建配置文件时目标已存在且未开启 `overwrite` |

TypeScript / Python 抛 `ModelConfigError`（带 `code`、`message`），Rust 返回 `Result<_, ModelConfigError>`。

## 协议与安全注意事项

- `Connection.url` 只做 `base_url + path`（`messages_path` 别名）拼接与占位符替换，**不会**自动追加 Gemini 的 `?alt=sse`；需要流式调用时请使用 `prepareChatRequest` / `prepare_chat_request` 或直接调用 `callModel` / `streamModel`，它们会按 `apiStyle` 生成正确的上游 URL、请求头与请求体。
- `api_key` 认证的普通端点通常就是 Anthropic Messages 透传；非 `api_key` 认证类型由统一调用层按 `apiStyle` 做协议转换（各协议的字段降级与限制见 [docs/calling-models.md](docs/calling-models.md)）。
- `Connection` 中包含 `apiKey`（用于认证头与占位符）。打印/日志时请注意脱敏。
- 自定义供应商预设可以直接内联在连接配置的 `provider` 字段中，配合 JSON Schema 在配置页面或后端做校验。

## 重新生成目录

准备好 provider 预设 YAML（每个供应商一个文件，格式与共享 provider preset 一致）后，在仓库根目录执行（需要 Ruby，无需额外 gem）：

```bash
ruby scripts/generate.rb /path/to/providers_dir
# 也可以使用环境变量：
ROUTERPLUS_PROVIDERS_DIR=/path/to/providers_dir ruby scripts/generate.rb
```

脚本会读取该目录下的 `*.yaml`，归一化默认值、校验本地化文案（zh / zh-Hant / en / ja 齐全）、统一品牌为 `routerplus` 并移除图标数据，排序后写出：

1. `catalog/providers.json`
   `catalog/connection-template.json`（内置 Connection Catalog 模板）
2. `typescript/src/generated/catalog.ts`（共享 snake_case 格式的 `CATALOG_CONFIG`）
   `typescript/src/generated/connection-template.ts`（内置连接模板数据）
3. `python/src/routerplus/catalog.json`
   `python/src/routerplus/connection_template.json`
4. `rust/data/catalog.json`
   `rust/data/connection-template.json`

`ruby scripts/emit-catalog.rb`（以及 `scripts/generate.rb`）最后会调用 `scripts/build-site.rb`，同步刷新
`site/catalog.json`、`site/manifest.json` 与 `site/schemas/`；提交后 `.github/workflows/pages.yml`
会自动把 `site/` 部署到 GitHub Pages。

## 运行全部测试

```bash
# TypeScript（构建 ESM + CJS 并运行 node --test）
cd typescript && npm install && npm test

# Python（仅标准库，unittest）
cd python && PYTHONPATH=src python3 -m unittest discover -s tests

# Rust（默认启用 http feature）
cd rust && cargo test
cd rust && cargo test --no-default-features
```

三套测试都会读取并验证 `testdata/cases.json`（连接解析、错误码、模型响应解析、模型发现不可用）、`testdata/config-cases.json`（共享配置格式、默认值、本地化回退、内联预设、模型列表）、`testdata/connection-catalog-cases.json`（Connection Catalog 规范往返、校验、按 id 解析、模型发现、内置模板）、`testdata/config-file-cases.json`（规范序列化、连接创建/Patch、连接目录 Patch、供应商 JSON Merge Patch）与 `testdata/call-cases.json`（请求准备、响应解析、流式解码、System One 调用），保证跨语言行为一致。

此外，三个语言各有远程目录与通用端点调用的测试（如 `typescript/test/remote-catalog.test.ts`、
`typescript/test/endpoint-call.test.ts`、`python/tests/test_remote_catalog.py`、
`python/tests/test_endpoint.py`、`rust/tests/remote_catalog.rs`、`rust/tests/endpoint.rs`），
覆盖目录拉取 / 缓存 / ETag 304 / 回退 / 校验失败不替换，以及 `callEndpoint` 的 JSON、二进制
body、content-type 覆盖和原始响应解析。

## 许可证

MIT，详见 [LICENSE](LICENSE)。

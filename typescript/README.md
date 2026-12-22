# routerplus (TypeScript)

LLM 供应商接入配置库（TypeScript 版）。内置 48 个供应商、331 个端点的连接配置。零运行时依赖，同时提供 ESM 与 CommonJS 构建。

## 安装

```bash
# 在本仓库内
cd typescript
npm install
npm run build

# 其他项目通过本地路径引用
npm install ../path/to/routerplus/typescript
```

## 快速开始

```ts
import { resolveConnection, listModels, findModels } from 'routerplus';

const conn = resolveConnection({
  provider: 'deepseek',
  apiKey: 'sk-...',
});

conn.url;             // 'https://api.deepseek.com/anthropic/v1/messages'
conn.headers;         // { 'anthropic-version': '2023-06-01', Authorization: 'Bearer sk-...', 'content-type': 'application/json' }
conn.apiStyle;        // 'anthropic_messages'
conn.modelDiscovery;  // { url: 'https://api.deepseek.com/models', headers: {...}, envelope: 'openai', cacheTtlHours: 24, exampleModels: [...] }
conn.exampleModels;   // ['deepseek-v4-pro', 'deepseek-v4-flash']
```

## 远程目录（静态 GitHub Pages）

目录发布在 <https://eccstartup.github.io/routerplus/catalog.json>，应用启动时刷新一次即可，不需要在目录变化后重新安装本包：

```ts
import { refreshProviderCatalog, resolveConnectionFromConfig } from 'routerplus';

const info = await refreshProviderCatalog({ cacheFile: './.routerplus/catalog.json' });
console.log(info.source, info.stale, info.revision);

// 之后 getProvider / resolveConnection / findModels / listModels 自动使用新目录
const conn = resolveConnectionFromConfig({ provider: 'deepseek', api_key: 'sk-...' });
```

默认顺序：6 小时 TTL 的本地缓存 → 带 ETag 的条件请求（304 复用缓存）→ 旧缓存 → 当前内置 / 已安装目录。
默认刷新失败不抛错，用 `info.source` / `info.stale` / `info.error` 判断；`force: true` 跳过 TTL，
`fallback: false` 让失败抛错，`url` / `fetch` / `ttlSeconds` / `timeoutSeconds` 可覆盖行为。
`installProviderCatalog(doc)` 可手动安装自己的目录，`catalogSnapshot()` 查看当前状态，
`resetProviderCatalog()` 回到内置快照。完整说明见 [docs/static-catalog.md](../docs/static-catalog.md)。

非 chat HTTP 端点用 `callEndpoint` 发送 family 自己的 JSON / multipart / 二进制 body 并返回原始
`bytes` / `text()` / `json()`；`callModel` 仅用于 chat 7 种协议。WebSocket 端点由应用使用
`Connection.url` / `Connection.headers` 自行连接。详见 [docs/calling-models.md](../docs/calling-models.md#10-非-chat-endpoint通用-callendpoint)。

## 共享配置格式

TypeScript / Python / Rust 三个库共享同一份 snake_case JSON 配置格式（`schema_version: 1`）：provider preset、provider catalog、connection config 与 connection catalog。JSON Schema 位于仓库 [`schema/`](../schema/)，字段说明与配置页面实现指南见 [`docs/config-format.md`](../docs/config-format.md)。

```ts
import {
  parseProviderConfig, parseProviderCatalog, parseConnectionConfig,
  resolveConnectionFromConfig, listModelsFromConfig,
  parseConnectionCatalog, connectionCatalogToJson,
  listConnectionCatalogTemplate, resolveConnectionFromCatalog, listModelsFromCatalog,
} from 'routerplus';

// 解析共享格式的单个 provider preset 或目录（对象、裸数组或 JSON 字符串）
const rawPreset = {
  id: 'acme',
  display_name: 'Acme Cloud',
  endpoints: [{ id: 'main', base_url: 'https://api.acme.example', messages_path: '/v1/messages' }],
  auth: { type: 'api_key', header_name: 'Authorization', header_format: 'bearer' },
};
const custom = parseProviderConfig(rawPreset);
const catalog = parseProviderCatalog({ schema_version: 1, providers: [rawPreset] });

// 解析并校验自己的配置页面输出的 connection config（snake_case）
const config = parseConnectionConfig({
  provider: 'cloudflare',
  api_key: 'cf-key',
  endpoint: 'gateway',
  params: { account_id: 'abc123', gateway_id: 'my-gw' },
});
const conn = resolveConnectionFromConfig(config);
const models = await listModelsFromConfig(config);

// 也可以直接把原始 snake_case 对象或 JSON 字符串传给 resolveConnectionFromConfig
resolveConnectionFromConfig(JSON.stringify({ provider: 'deepseek', api_key: 'sk-...' }));

// Connection Catalog：多条带 id 的基础连接（没有 model；模型动态发现）
const connections = parseConnectionCatalog({
  schema_version: 1,
  connections: [
    { id: 'deepseek-personal', label: 'DeepSeek · 个人', provider: 'deepseek', endpoint: 'anthropic_endpoint', api_key: 'sk-...' },
    { id: 'anthropic', provider: 'anthropic', api_key: '' },
  ],
});
const catalogModels = await listModelsFromCatalog(connections, 'deepseek-personal');
const catalogConn = resolveConnectionFromCatalog(connections, 'deepseek-personal', 'deepseek-v4-pro');
connectionCatalogToJson(connections);
listConnectionCatalogTemplate(); // 内置 331 条 provider × endpoint 空 Key 模板
```

`ConnectionConfig` 是解码后的 camelCase 接口（`provider`、`apiKey`、`endpoint`、`model`、`params`、`extraHeaders`），可直接传给 `resolveConnectionFromConfig` / `listModelsFromConfig`。`ConnectionCatalogEntry` 在其上增加 `id` 与可选 `label`；配置文件里的每条 connection 没有 `model` 字段（输入里出现会被忽略）。非法 JSON、缺字段、类型或枚举错误统一抛 `ModelConfigError`（`INVALID_PROVIDER`）。

### 创建与修改配置文件

主入口 `routerplus` 提供内存中的规范化序列化与 Patch API；文件读写 API 位于 `routerplus/config-file` 子路径（主入口不依赖 `node:fs`，保持浏览器可用）：

```ts
import {
  createConnectionConfig,
  providerToJson,
  providerCatalogToJson,
  connectionConfigToJson,
  updateConnectionConfig,
  updateProviderConfig,
} from 'routerplus';
import {
  createConnectionConfigFile,
  readConnectionConfigFile,
  writeConnectionConfigFile,
  updateConnectionConfigFile,
  createProviderConfigFile,
  updateProviderConfigFile,
  createProviderCatalogFile,
  setProviderInCatalogFile,
  updateProviderInCatalogFile,
  removeProviderFromCatalogFile,
  readConnectionCatalogFile,
  createConnectionCatalogFile,
  writeConnectionCatalogFile,
  setConnectionInCatalogFile,
  updateConnectionInCatalogFile,
  removeConnectionFromCatalogFile,
  ensureConnectionCatalogFile,
  syncConnectionCatalogFileWithTemplate,
} from 'routerplus/config-file';

// 创建配置文件（默认自动创建父目录；目标已存在抛 FILE_EXISTS，可用 overwrite: true 覆盖）
createConnectionConfigFile('config/connection.json', {
  provider: 'deepseek',
  apiKey: 'sk-...',
  model: 'deepseek-v4-pro',
});

// 局部修改：省略字段不变；endpoint/model 为 null 清除；params/extraHeaders 为 null 清空，传对象按键合并且 null 值删除键
const updated = updateConnectionConfigFile('config/connection.json', {
  model: 'deepseek-v4-flash',
  extraHeaders: { 'X-Trace': 'v2', 'X-Old': null },
});

// 供应商预设使用 JSON Merge Patch（RFC 7396）：对象递归合并，null 删除字段，数组/标量替换
updateProviderConfigFile('config/provider.json', {
  homepage: 'https://acme.example',
  description: null,
});

// 供应商目录：自动保留 source，按 id 插入/替换、修改、删除
createProviderCatalogFile('config/providers.json', [provider], { source: 'acme/local' });
setProviderInCatalogFile('config/providers.json', revisedProvider);
updateProviderInCatalogFile('config/providers.json', 'acme', { homepage: 'https://acme.example' });
removeProviderFromCatalogFile('config/providers.json', 'acme');

// Connection Catalog：首次按内置模板（全部空 Key）建文件，只追加缺失模板且不覆盖已填 Key
const catalogPath = 'config/routerplus.json';
const catalog = ensureConnectionCatalogFile(catalogPath);
setConnectionInCatalogFile(catalogPath, {
  id: 'deepseek-personal', provider: 'deepseek', endpoint: 'anthropic_endpoint', api_key: 'sk-...',
});
syncConnectionCatalogFileWithTemplate(catalogPath, { ids: ['cloudflare-direct'] });

// 紧凑输出、不自动创建目录
writeConnectionConfigFile('out/compact.json', updated, { pretty: false, createDirectories: false });
```

- 写入 UTF-8 JSON：默认两空格缩进 + 末尾换行，`pretty: false` 为紧凑单行；`createDirectories` 默认 `true`
- 文件 API 另有 `readProviderConfigFile` / `createProviderConfigFile` / `writeProviderConfigFile` / `readProviderCatalogFile` / `writeProviderCatalogFile`
- Connection Catalog 文件按 `id` upsert / JSON Merge Patch（`id` 不允许改）/ 删除；`ensureConnectionCatalogFile` 仅在文件缺失时按模板创建，`syncConnectionCatalogFileWithTemplate` 只追加缺失项
- POSIX 上新建/覆盖写出的配置文件权限为 `0600`
- 读写失败抛 `IO_ERROR`；`create*` 目标已存在抛 `FILE_EXISTS`；目录修改/删除找不到 id 抛 `PROVIDER_NOT_FOUND`
- 完整 API 表、选项与共享夹具说明见 [docs/config-files.md](../docs/config-files.md)

### 端点与 URL 参数

```ts
const cf = resolveConnection({
  provider: 'cloudflare',
  apiKey: 'cf-key',
  endpoint: 'gateway', // 默认 'direct'
  params: { account_id: '...', gateway_id: 'my-gw' },
});
cf.url; // https://api.cloudflare.com/client/v4/accounts/.../ai/v1/chat/completions
cf.headers['cf-aig-gateway-id']; // 'my-gw'
cf.headers['cf-aig-authorization']; // 'Bearer cf-key'

const clef = resolveConnection({
  provider: 'cloudflare_clef',
  apiKey: 'cf-key',
  model: 'clef-flash', // 路径含 {model}，必须提供
  params: { account_id: '...' },
});
clef.apiStyle; // 'systemone'
```

`provider` 既可以是 id 字符串（大小写不敏感，`google-ai-studio`、`Google_AI_Studio` 均可），也可以直接传一个自定义的 `Provider` 对象：

```ts
import type { Provider } from 'routerplus';

const myProvider: Provider = { /* ... */ };
const conn = resolveConnection({ provider: myProvider, apiKey: 'sk-...' });
```

### 额外请求头

```ts
const conn = resolveConnection({
  provider: 'anthropic',
  apiKey: 'sk-ant-...',
  extraHeaders: { 'X-Custom': '{api_key}-suffix', 'x-api-key': 'ignored' },
});
conn.headers['X-Custom']; // 'sk-ant-...-suffix'
conn.headers['x-api-key']; // 'sk-ant-...'（认证头永远最高优先级）
```

合并优先级：`provider.requiredHeaders` < `endpoint.headers` < `extraHeaders` < 认证头；大小写不敏感覆盖。`modelDiscovery.headers` 不含 `content-type`。

### 拉取与解析模型列表

```ts
import { listModels, listModelsFromConnection, parseModelsResponse } from 'routerplus';

// 默认使用全局 fetch；可传入自定义实现（任何接收 (url, { method, headers }) 并返回 { ok, status, text() } 的函数）
const models = await listModels({ provider: 'openai', apiKey: 'sk-...' });
// 取决于上游返回，例如 [{ id: 'gpt-5.6-sol', displayName: null }, ...]

const conn = resolveConnection({ provider: 'google_ai_studio', apiKey: 'k', model: 'gemini-2.5-pro' });
const geminiModels = await listModelsFromConnection(conn, myFetch);

// 自己拿到响应体时也可以单独解析
const parsed = parseModelsResponse('{"data":[{"id":"m1","display_name":"Model One"}]}', 'openai');
```

- OAuth 供应商（`openai_codex`、`kiro`）以及禁用模型发现的供应商（`baidu`、`cloudflare_clef`、`minimax`、`ollama`、`tencent`、`typesafe`、`volcengine`）的 `modelDiscovery` 为 `null`，此时 `listModels` 抛 `MODEL_DISCOVERY_UNAVAILABLE`（不会发起网络请求）。
- `listModels` 不要求提供 `model`，即使端点的 `messagesPath` 含 `{model}`（例如 `google_ai_studio`）。
- 解析失败抛 `INVALID_RESPONSE`，HTTP 非 2xx 抛 `HTTP_ERROR`。

### 搜索示例模型

```ts
import { findModels } from 'routerplus';

findModels('gemini-2.5-flash');
// [{ providerId: 'google_ai_studio', providerName: 'Google AI Studio (Gemini)', model: 'gemini-2.5-flash' }, ...]
```

### 目录与校验

```ts
import {
  providers, providerIds, getProvider, requireProvider, normalizeProviderId,
  localizedText, validateProvider, validateJsonPath,
} from 'routerplus';

providers.length;                    // 28
providerIds();                       // ['aiberm', 'alibaba', ...]
getProvider('GOOGLE-AI-STUDIO');     // Provider | undefined
requireProvider('nope');             // throws ModelConfigError('PROVIDER_NOT_FOUND')
normalizeProviderId(' Foo-Bar ');    // 'foo_bar'
localizedText(requireProvider('openai').displayName, 'zh'); // 'OpenAI 官方 API'

// 校验自定义 Provider（语义校验），空数组表示合法
const problems: string[] = validateProvider(customProvider);
validateJsonPath('$.data.list[0].n'); // null 表示合法
```

### 模板工具

```ts
import {
  placeholders, resolveTemplate, fillModel, fillApiKey, joinBasePath,
  RESERVED_MODEL, RESERVED_API_KEY,
} from 'routerplus';

placeholders('/accounts/{account_id}/ai/run/{model}'); // ['account_id', 'model']
resolveTemplate('/accounts/{account_id}/run/{model}', { account_id: 'abc' }); // '/accounts/abc/run/{model}'
joinBasePath('https://api.example.com/', 'v1/messages'); // 'https://api.example.com/v1/messages'
```

### 其他辅助函数

- `authHeaderValue(auth, apiKey)`：按 `auth.headerFormat`（`raw` / `bearer`）格式化认证头
- `apiStyleFor(authType, protocol?)`：推导协议族
- `defaultModelsPath(authType)`：`/v1beta/models`（Gemini）或 `/v1/models`
- `resolveModelsEnvelope(authType, explicit)`：显式优先，否则 Gemini → `gemini`，其余 → `openai`
- `paramsUsed(provider, endpoint)`：端点实际引用的 URL 参数（按声明顺序）
- `AUTH_TYPES`：7 种认证类型

### 错误处理

```ts
import { ModelConfigError } from 'routerplus';

try {
  resolveConnection({ provider: 'cloudflare', apiKey: 'k' });
} catch (err) {
  if (err instanceof ModelConfigError) {
    err.code; // 'MISSING_PARAM'
  }
}
```

错误码：`PROVIDER_NOT_FOUND`、`ENDPOINT_NOT_FOUND`、`MISSING_API_KEY`、`MISSING_MODEL`、`MISSING_PARAM`、`INVALID_PARAM`、`INVALID_PROVIDER`、`MODEL_DISCOVERY_UNAVAILABLE`、`HTTP_ERROR`、`INVALID_RESPONSE`、`UNSUPPORTED_API_STYLE`、`IO_ERROR`、`FILE_EXISTS`。

## 调用模型

统一调用层把一份与供应商无关的聊天请求（文本、图片、工具、思考块往返、推理强度）按连接的 `apiStyle` 翻译成上游请求，并把响应或 SSE 流翻译回统一格式。支持非流式、流式、工具调用以及 System One 原始调用。

```ts
import {
  callModel,
  streamModel,
  callSystemOne,
  parseChatRequest,
  prepareChatRequest,
  chatResponseToJson,
  streamEventToJson,
  resolveConnectionFromConfig,
} from 'routerplus';

const conn = resolveConnectionFromConfig({
  provider: 'deepseek',
  api_key: 'sk-...',
  model: 'deepseek-v4-pro',
});

const request = parseChatRequest({
  system: 'You are a concise assistant.',
  messages: [{ role: 'user', content: 'What is the weather in Paris?' }],
  tools: [{ name: 'get_weather', input_schema: { type: 'object', properties: { city: { type: 'string' } } } }],
  tool_choice: 'auto',
});

const response = await callModel(conn, request);
console.log(chatResponseToJson(response));

for await (const event of streamModel(conn, request)) {
  if (event.type === 'text_delta') process.stdout.write(event.text);
  if (event.type === 'done') console.log(streamEventToJson(event).response);
}

// 只准备请求（URL、请求头、请求体），自行发送
const prepared = prepareChatRequest(conn, request, { stream: true });
console.log(prepared.url, prepared.bodyJson, prepared.upstreamStream);

// 注入自定义传输（测试、代理或自有 HTTP 客户端）
await callModel(conn, request, {
  transport: async (req) => ({
    status: 200,
    headers: { 'content-type': 'application/json' },
    text: async () => JSON.stringify(upstreamBody),
  }),
});

// System One 原始决策协议
const systemOne = resolveConnectionFromConfig({ provider: 'typesafe', api_key: 'ts-key', model: 'jev-latest' });
const decision = await callSystemOne(systemOne, { query: 'hello' });
```

- 共享请求/响应 JSON 为 snake_case；`parseChatRequest` 接受 snake_case JSON，`chatResponseToJson` / `streamEventToJson` 输出共享 snake_case JSON，原生对象使用 camelCase 字段。
- 默认传输 `defaultTransport` 使用全局 `fetch`（Node 18+）。
- 覆盖 Anthropic Messages、OpenAI Responses（含 Codex 强制流式）、OpenAI Chat Completions（含 Cloudflare 兼容）、Gemini generateContent、Gemini Interactions、Kiro（AWS Event Stream）与 System One；各协议的字段降级与限制见 [docs/calling-models.md](../docs/calling-models.md)。
- 三语言共享调用夹具：[testdata/call-cases.json](../testdata/call-cases.json)。

## 开发

```bash
npm run build      # 生成 dist/esm 与 dist/cjs
npm run typecheck  # 仅类型检查
npm test           # 构建 + 类型检查测试 + node --test（含 shared testdata 跨语言夹具）
```

要求 Node.js 18+（使用 `node:test` 与 `node:assert/strict`），TypeScript 5.7+。

## 许可证

MIT，详见仓库根目录 `LICENSE`。

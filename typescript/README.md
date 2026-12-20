# routerplus (TypeScript)

LLM 供应商接入配置库（TypeScript 版）。内置 28 个供应商、60 个端点的连接配置。零运行时依赖，同时提供 ESM 与 CommonJS 构建。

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

## 共享配置格式

TypeScript / Python / Rust 三个库共享同一份 snake_case JSON 配置格式（`schema_version: 1`）：provider preset、provider catalog 与 connection config。JSON Schema 位于仓库 [`schema/`](../schema/)，字段说明与配置页面实现指南见 [`docs/config-format.md`](../docs/config-format.md)。

```ts
import {
  parseProviderConfig, parseProviderCatalog, parseConnectionConfig,
  resolveConnectionFromConfig, listModelsFromConfig,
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
```

`ConnectionConfig` 是解码后的 camelCase 接口（`provider`、`apiKey`、`endpoint`、`model`、`params`、`extraHeaders`），可直接传给 `resolveConnectionFromConfig` / `listModelsFromConfig`。非法 JSON、缺字段、类型或枚举错误统一抛 `ModelConfigError`（`INVALID_PROVIDER`）。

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

错误码：`PROVIDER_NOT_FOUND`、`ENDPOINT_NOT_FOUND`、`MISSING_API_KEY`、`MISSING_MODEL`、`MISSING_PARAM`、`INVALID_PARAM`、`INVALID_PROVIDER`、`MODEL_DISCOVERY_UNAVAILABLE`、`HTTP_ERROR`、`INVALID_RESPONSE`。

## 开发

```bash
npm run build      # 生成 dist/esm 与 dist/cjs
npm run typecheck  # 仅类型检查
npm test           # 构建 + 类型检查测试 + node --test（含 testdata/cases.json 跨语言夹具）
```

要求 Node.js 18+（使用 `node:test` 与 `node:assert/strict`），TypeScript 5.7+。

## 许可证

MIT，详见仓库根目录 `LICENSE`。

# 静态目录服务（GitHub Pages）

routerplus 的供应商目录是**数据**，不是代码。这个仓库把它发布成一个纯静态的 GitHub Pages 站点，
应用在启动时拉取最新目录，之后照常调用 `getProvider` / `resolveConnection` /
`resolveConnectionFromConfig` / `findModels` / `listModels`。加模型、改 `example_models`、
改端点路径或请求头、加一家供应商，都只需要改目录并推送，不需要发布新的 routerplus。


> 仓库位置、地址映射、自动部署时序与设计理念：**[docs/catalog-automation.md](catalog-automation.md)**。
> 站点就在同一个仓库 `eccstartup/routerplus` 的 GitHub Pages 里，不是另一个仓库。
>
> 当前实际地址：`https://luyi.science/routerplus/`（GitHub Pages API 返回的地址）。
> `https://eccstartup.github.io/routerplus/` 会 301 到它，这是账号级自定义域名导致的。
> 想要 `https://routerplus.github.io/` 需要 `RouterPlus` 组织的管理员权限，详见自动化文档。

## 1. 发布出来的东西

| 文件 | 内容 |
| --- | --- |
| [`catalog.json`](https://luyi.science/routerplus/catalog.json) | 共享 snake_case 格式的 Provider Catalog（`schema_version: 1`，48 家供应商 / 331 个端点） |
| [`manifest.json`](https://luyi.science/routerplus/manifest.json) | 供应商 / 端点 / family 统计、`catalog_sha256`、数据核对日期 |
| `schemas/*.json` | 四份 JSON Schema（provider preset/catalog、connection config/catalog） |
| [`index.html`](https://luyi.science/routerplus/) | 一个只读的静态目录浏览器（用浏览器直接看也可以） |
| [`llms.txt`](https://luyi.science/routerplus/llms.txt) | 给 LLM agent 的机器可读服务说明：文件、字段、用法和边界（遵循 [llms.txt 约定](https://llmstxt.org/)） |

默认目录地址（与 `DEFAULT_CATALOG_URL` 一致）：

```text
https://luyi.science/routerplus/catalog.json   ← DEFAULT_CATALOG_URL / 当前实际地址
https://eccstartup.github.io/routerplus/catalog.json
  → 301 → https://luyi.science/routerplus/catalog.json
```

站点没有后端，也没有任何密钥；它由**同一个仓库**的 `.github/workflows/pages.yml` 在每次 `main` 分支的
`catalog/`、`schema/`、`scripts/`、`site/` 变化时，重新从 `catalog/providers.json` 生成并部署。
没有 `gh-pages` 分支，也没有第二个仓库。

## 2. 维护流程

**最简（只用 GitHub 网页也行）：**

1. 改 `catalog/providers.json`（或改 provider YAML 后运行 `ruby scripts/generate.rb <dir>`）。
2. 提交并推送到 `main`。
3. Actions 运行 `ruby scripts/emit-catalog.rb`，同步三语言内置副本、连接模板和 `site/`，把生成物
   自动提交回 `main`（有变化时），再把 `site/` 部署到 Pages。

本地等价流程是：`ruby scripts/emit-catalog.rb` → `git add -A` → commit → push。`emit-catalog.rb`
是幂等的。

只需在仓库设置里做一次（**已完成**）：**Settings → Pages → Build and deployment → Source: GitHub Actions**。

`ruby scripts/build-site.rb` 只依赖标准库，也可以单独手动运行；`site/index.html` 是手写页面，
不由脚本覆盖。完整的自动部署含义、触发条件和仓库/地址对照见
[catalog-automation.md](catalog-automation.md)。

## 3. 应用端：拉取最新目录

应用不需要在每次配置变化时重新安装包，只需保证启动时调用一次刷新。**三个语言语义一致**：
先看本地缓存是否还在 TTL 内（默认 6 小时）；过期后用 `ETag` 发条件请求（304 复用缓存）；
网络 / 校验失败时退回旧缓存，再不行就继续使用当前进程里已经安装的目录；`stale: true` 和
`error` 会说明发生了回退。

### TypeScript

```ts
import { refreshProviderCatalog, resolveConnectionFromConfig, findModels } from 'routerplus';

const info = await refreshProviderCatalog({ cacheFile: './.routerplus/catalog.json' });
console.log(info.source);   // 'network' | 'cache' | 'bundled' | 'custom'
console.log(info.revision); // catalog.json 的 SHA-256

// 此后所有解析函数都使用刚安装的目录，不需要重新 import。
const conn = resolveConnectionFromConfig({
  provider: 'deepseek', api_key: process.env.DEEPSEEK_API_KEY!, model: 'deepseek-v4-pro',
});
console.log(findModels('deepseek'));
```

常用选项（`RefreshProviderCatalogOptions`）：

- `url`：默认 `DEFAULT_CATALOG_URL`；只允许 `https://`（`http://localhost` / `127.0.0.1` 供本地调试）。
- `cacheFile`：Node 下建议传入的 JSON 缓存路径；浏览器可以不传，只在内存中生效。
- `ttlSeconds`：默认 21600（6 小时）；`force: true` 跳过 TTL 直接条件请求。
- `timeoutSeconds`：默认 10 秒。
- `fetch`：自定义 fetch（测试、代理）；`fallback: false` 时刷新失败直接抛错。
- 不传 `cacheFile` 也能工作；没有可用缓存且网络失败时 `source: 'bundled'` 的内置快照兜底。

也可以手动安装一份自己的目录，或回到内置目录：

```ts
import { installProviderCatalog, catalogSnapshot, resetProviderCatalog } from 'routerplus';
installProviderCatalog(myCatalogDocument); // 校验失败会抛错且不替换现有目录
console.log(catalogSnapshot().providerCount);
resetProviderCatalog();
```

### Python

```python
from routerplus import refresh_provider_catalog, resolve_connection_from_config, find_models

info = refresh_provider_catalog(cache_path=".routerplus/catalog.json")
print(info.source, info.revision)

conn = resolve_connection_from_config(
    {"provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"}
)
print(find_models("deepseek"))
```

选项：`url=`、`cache_path=`、`ttl_seconds=`（默认 21600）、`timeout_seconds=`（默认 10）、
`force=True`、`fallback=False`、`fetch=`。`fetch(url, {"method": "GET", "headers": {...}})` 返回
带 `status` / `headers` / `text()` 的对象。手动安装用 `install_provider_catalog(document)`，
状态用 `catalog_snapshot()`，恢复内置用 `reset_provider_catalog()`。

### Rust

```rust
use routerplus::{
    refresh_provider_catalog, resolve_connection_from_config, parse_connection_config,
    RefreshCatalogOptions,
};

let info = refresh_provider_catalog(
    &RefreshCatalogOptions::new().with_cache_path(".routerplus/catalog.json"),
)?;
println!("{} {:?}", info.source.as_str(), info.revision);

let config = parse_connection_config(r#"{"provider":"deepseek","api_key":"sk-..."}"#)?;
let conn = resolve_connection_from_config(&config)?;
```

`refresh_provider_catalog` 需要默认开启的 `http` feature（内部使用 `ureq`）；
`refresh_provider_catalog_with(options, fetch)` 可以注入传输层，`http` 关闭时也编译。
`RefreshCatalogOptions` 支持 `with_url`、`with_cache_path`、`with_ttl_seconds`、`with_force`、
`with_fallback`；`timeout_seconds` 字段控制 ureq 超时。手动安装用
`install_provider_catalog(&catalog_json)`，状态用 `catalog_snapshot()`，恢复内置用
`reset_provider_catalog()`。

## 4. 缓存与状态字段

`refresh*` 返回的元数据（TS camelCase / Python、Rust snake_case）：

| 字段 | 说明 |
| --- | --- |
| `source` | `network` / `cache` / `bundled` / `custom`：这一次使用的目录来源 |
| `url` | 配置的目录地址 |
| `fetchedAt` / `fetched_at` | 该快照的 Unix 秒级获取时间 |
| `etag` | 服务端 ETag，用于下次条件请求 |
| `revision` | 响应正文的 SHA-256（可用于判断目录是否变了） |
| `stale` | 上一次刷新失败，正在使用旧快照 |
| `error` | 上一次刷新失败原因；成功时为 `null` |
| `providerCount` / `provider_count`、`endpointCount` / `endpoint_count` | 目录统计 |

缓存文件只包含目录 JSON、ETag、时间和哈希，不包含 API Key。缓存按配置的 URL 区分：换了
`url` 不会误用旧目录的缓存。

浏览器里的 TypeScript 默认 fetch 用 `cache: "no-cache"` 让浏览器自己重新验证（避免
`If-None-Match` 触发 GitHub Pages 不处理的 CORS 预检）；Node 的 fetch 和自定义 fetch 仍然
显式发送 `ETag` / `If-None-Match` 并在收到 304 时复用缓存。

## 5. 兼容性 & 信任边界

- **信任根是这个 GitHub 仓库 / 账号。** 目录决定请求发往哪个域名、带哪些头，因此谁有权改
  `catalog/providers.json`，谁就能影响 API Key 的去向。请保护仓库写权限，启用 2FA，只通过
  HTTPS 发布；不要把目录指到来路不明的镜像。加载器会强制 HTTPS（localhost 除外）、限制大小
  （10 MB）、在安装前按共享格式完整校验。校验失败不会替换正在使用的目录。
- **数据更新 vs 代码更新。** 在现有 `schema` 词汇内（新增/修改 provider、endpoint、模型示例、
  URL/头模板、`api_style` 字符串）只改 JSON 即可。新增一种 `auth.type`、`family` 枚举值或
  一种完全新的流式协议，旧版解析器可能拒绝（于是安全地回退到旧目录），这属于代码语义变更，
  需要更新库。`api_style` 本身是开放字符串，配合通用 `callEndpoint` 可以覆盖不少新 HTTP 端点，
  见 [calling-models.md](calling-models.md)。
- **没有签名**：HTTPS 保护传输，GitHub 权限保护发布；如果你需要脱离 GitHub 的信任，可以在
  应用层对 `manifest.json` 的 `catalog_sha256` 做固定/校验，或自行镜像到自己的可信 HTTPS 源。
- 目录是公开的，永远不要往里面放密钥；`api_key` 只存在于应用自己的 Connection 配置里。

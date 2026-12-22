# 目录更新自动化与设计理念

这份文档回答两个问题：**一次目录更新怎么从一份 JSON 走到线上、又怎么进入应用**，以及**为什么 routerplus 这样设计**。

## 1. 仓库和地址：只有一个仓库

目录站点的所有内容都在 **<https://github.com/eccstartup/routerplus>** 这个仓库里，没有第二个站点仓库，也没有
`gh-pages` 分支。

| 东西 | 在哪里 |
| --- | --- |
| 目录唯一事实源 | [`catalog/providers.json`](../catalog/providers.json) |
| 发布构建 | [`scripts/build-site.rb`](../scripts/build-site.rb) → `site/` |
| 部署工作流 | [`.github/workflows/pages.yml`](../.github/workflows/pages.yml)（Actions 名：Deploy catalog to GitHub Pages） |
| 部署环境 | GitHub Actions 的 `github-pages` environment（仓库 **Settings → Environments** 可见） |
| Pages 设置 | 仓库 **Settings → Pages → Source: GitHub Actions** |
| 发布产物 | `site/catalog.json`、`site/manifest.json`、`site/schemas/`、`site/index.html` |

工作流在 **同一个仓库的 Actions** 里运行，用的也是这个仓库的 `site/` 产物。它不是另一个仓库的 Pages 站点。

### 当前实际地址

GitHub Pages API 返回的页面地址是：

```text
https://luyi.science/routerplus/
https://luyi.science/routerplus/catalog.json
```

这是**账号级 GitHub Pages 自定义域名**造成的：`eccstartup.github.io` 配置了自定义域名 `luyi.science`，所以项目
路径也会 301 过去。两个入口等价：

```text
https://eccstartup.github.io/routerplus/catalog.json
  → 301 → https://luyi.science/routerplus/catalog.json   （200）
```

当前 routerplus 三语言默认 `DEFAULT_CATALOG_URL` 直接使用实际地址
`https://luyi.science/routerplus/catalog.json`，不再依赖 github.io 的 301。

### 为什么还不能用 `routerplus.github.io`

GitHub Pages 的 `*.github.io` 子域名绑定的是 **GitHub 账号/组织名**，不是随便一个仓库都能自定义的域名。
`routerplus.github.io` 需要名为 `RouterPlus` 的 GitHub 组织拥有一个 `routerplus.github.io` 仓库（组织站点）。

我在 2026-12-22 核查过：

- GitHub 上确实存在组织 **<https://github.com/RouterPlus>**，但它不是当前授权账号 `eccstartup` 的组织；
  `gh api user/orgs` 里没有它。
- 尝试在 `RouterPlus` 组织下创建 `routerplus.github.io` 仓库，GitHub 返回
  `403 You need admin access to the organization before adding a repository to it.`
- 也尝试把这个仓库的 Pages 自定义域名设为 `routerplus.github.io`，GitHub API 返回
  `400 Invalid cname — You cannot use custom domains ending with github.io ... Instead, create a repository named eccstartup.github.io`。
  也就是说，`github.io` 域名只能通过同名 GitHub 身份的用户/组织站点仓库发布。
- 当前 `gh` 授权只有 `eccstartup` 账号，scope 也不含 `admin:org`。

所以**不是代码里把 URL 写错了，而是这个命名空间不归当前账号控制**。要用它，需要：

1. 用 `RouterPlus` 组织里的一名 owner 登录 GitHub，给 `eccstartup` 一个能创建仓库/管理 Pages 的角色（或
   用该组织 owner 的 token 完成下面步骤）；
2. 在 `RouterPlus` 组织里创建名为 `routerplus.github.io` 的仓库，把 `site/`（`catalog.json`、`manifest.json`、
   `schemas/`、`index.html`、`.nojekyll`）放到它的 `main` 分支并启用 GitHub Pages；
3. 把三语言 `DEFAULT_CATALOG_URL` 和文档里的地址改成 `https://routerplus.github.io/catalog.json`；
   此后 `https://routerplus.github.io/` 就是目录首页。

在此之前，线上可用地址是上节的 `luyi.science/routerplus/`（`eccstartup.github.io/routerplus` 301 到它）。
如果希望不依赖账号级自定义域名，也可以直接在这个仓库 Pages 设置里绑定一个自己控制的域名。

## 2. 一次目录更新是怎么自动发生的

### 最简单：只改 `catalog/providers.json`

在 GitHub 网页或本地编辑器里修改 `catalog/providers.json`（例如加一个模型到某端点的
`example_models`、加一个 provider、改某个端点的 `path`），提交到 `main` 即可。随后：

1. `.github/workflows/pages.yml` 被 `catalog/**` 的 push 触发；也有**每周一定时（Asia/Shanghai 03:00，GitHub cron 用 UTC 写作 `0 19 * * 0`）**和手动 **Run workflow**。
2. workflow 运行 `ruby scripts/emit-catalog.rb`：
   - 规范化 `catalog/providers.json`；
   - 同步 `typescript/src/generated/catalog.ts`、`python/src/routerplus/catalog.json`、
     `rust/data/catalog.json`（以及 connection-template 三份内置副本）；
   - 运行 `scripts/build-site.rb`，刷新 `site/catalog.json`、`site/manifest.json`、`site/schemas/`；
3. 如果这些生成物有变化，workflow 用 `github-actions[bot]` 身份自动把它们 commit 回 `main`
   （`github.token` 的 push 不会再触发新 workflow，所以不会循环）；
4. workflow 上传 `site/` 为 Pages artifact，并部署到 `github-pages` environment；
5. 应用下次调用 `refreshProviderCatalog()`（或启动时调用）即可看到新目录。

> 定时触发与 push 触发执行的是同一条流水线：它重建当前仓库里的目录/生成物并部署，**本身不会抓取外部模型列表**。
> 若需要定时真的改变模型列表，workflow 中必须有一个能更新 `catalog/providers.json` 的确定性脚本或数据源（不要指望 Actions 自动上网“研究”模型名）。

站点同时发布 [`site/llms.txt`](../site/llms.txt)（线上 <https://luyi.science/routerplus/llms.txt>）：它按 llms.txt
约定写给 LLM agent，说明目录文件、字段、调用边界和推荐用法；`site/index.html` 则在浏览器里展示服务、
`llms.txt` 链接、目录搜索和每个 provider / endpoint / 示例模型。

**手不要动这些生成物**：`site/catalog.json`、`site/manifest.json`、`site/schemas/`、
`typescript/src/generated/catalog.ts`、`python/src/routerplus/catalog.json`、`rust/data/catalog.json`、
`catalog/connection-template.json` 等。它们是 `catalog/providers.json` 的派生产物，`emit-catalog.rb`
会重建；测试里也断言 `site/catalog.json` 与 canonical 相同。

本地等价流程（可选，不 push 前想先看效果）：

```bash
ruby scripts/emit-catalog.rb
git add -A
git commit -m "Update provider catalog"
git push origin main
```

`emit-catalog.rb` 是幂等的：没有内容变化时二次运行不会产生 diff。

### 部署状态怎么查

```bash
gh run list --repo eccstartup/routerplus --workflow pages.yml --limit 5
gh run watch <run-id> --repo eccstartup/routerplus --exit-status
```

页面入口：<https://luyi.science/routerplus/>；目录 JSON：
<https://luyi.science/routerplus/catalog.json>；manifest：
<https://luyi.science/routerplus/manifest.json>。`manifest.json` 带 `catalog_sha256`，可以直接和下载的
`catalog.json` 对照。首次使用 Pages 需要一次性的 **Settings → Pages → Source: GitHub Actions**（已完成）。

## 3. 应用怎么拿到更新

三个语言使用同一套语义，应用只需要在启动时刷新一次：

```ts
// TypeScript
import { refreshProviderCatalog } from 'routerplus';
const info = await refreshProviderCatalog({ cacheFile: './.routerplus/catalog.json' });
```

```python
# Python
from routerplus import refresh_provider_catalog
info = refresh_provider_catalog(cache_path=".routerplus/catalog.json")
```

```rust
// Rust（默认 http feature）
use routerplus::{refresh_provider_catalog, RefreshCatalogOptions};
let info = refresh_provider_catalog(&RefreshCatalogOptions::new().with_cache_path(".routerplus/catalog.json"))?;
```


刷新顺序：**TTL 内的本地缓存 → 带 ETag 的条件请求（304 复用缓存）→ 旧缓存 → 当前已安装 / 内置目录**。
默认 6 小时 TTL；`force` 跳过 TTL。刷新失败默认不抛错，`source` / `stale` / `error` 说明回退结果。完成后
`getProvider`、`resolveConnection`、`resolveConnectionFromConfig`、`findModels`、`listModels` 都会读取新的
活动目录。手动安装自己的目录用 `installProviderCatalog` / `install_provider_catalog`，查看状态用
`catalogSnapshot` / `catalog_snapshot`，恢复内置用 `resetProviderCatalog` / `reset_provider_catalog`。

这里更新的是**目录**（供应商、端点、`example_models`、`model_discovery` 元数据等）。供应商自己实时返回的
模型列表仍然由 `listModels` / `list_models` 去调该供应商的接口；改动 `model_discovery` 同样只需要改目录。

## 4. 设计理念

### 4.1 目录是事实，routerplus 是解释器

供应商的 URL 模板、认证方式、端点路径、`api_style`、示例模型、模型发现规则是**关于世界的事实**，变化频繁；
解析、占位符替换、HTTP 发送、响应翻译是**解释规则**，变化很慢。routerplus 把两者分开：

- 事实放 `catalog/providers.json`（数据）；
- 解释规则放 TypeScript / Python / Rust 库（代码）；
- 线上目录站只发布数据，不需要任何服务端逻辑。

所以“加模型 / 改 URL / 加使用现有协议的供应商”不发版；只有新增一种解析/调用规则（新的 `auth.type`、
新的 `family` 枚举、新的流式协议等）才需要改库。

### 4.2 单一事实源，其余全部生成

`catalog/providers.json` 是唯一可手改的来源。三语言的内置快照、连接模板和 `site/` 都是生成物。
这样不会出现“线上目录改了、某个语言内置快照没改、回退到旧数据后行为不一致”的问题；
`emit-catalog.rb` 和 site 集成都保持同一份内容。

### 4.3 本地优先、优雅降级

目录服务是启动路径上的网络依赖，**不能因为它挂了就让应用起不来**：

- 先读本地缓存，TTL 内不发请求；
- 过期后用 ETag 做条件请求，304 不重新下载；
- 网络/校验失败用旧缓存，再不行用当前已安装 / 内置目录；
- 返回的 `source`、`stale`、`error` 把退化状态显式告诉调用方，而不是悄悄忽略；
- 安装前按 schema 完整校验，坏数据永远不替换正在用的好目录；
- 只有 HTTPS（localhost 例外）和 10 MB 大小上限。

### 4.4 信任边界明确：信任 GitHub 仓库的写权限

目录决定 API Key 发往哪个域名、带什么请求头，因此**能改目录的人就能影响 Key 的去向**。
当前没有签名机制，信任根就是这个 GitHub 仓库 / 账号的写权限；请开启 2FA、只通过 HTTPS 访问、不要
镜像到不可信来源。目录中永远不放 Key（`api_key` 只在应用自己的 Connection 配置里）。
如果以后需要脱离 GitHub 信任，可以对 `manifest.json` 的 `catalog_sha256` 做固定校验或自行镜像到可信源。

### 4.5 不为每个 family 写“永远补不完”的适配器

带 `ChatRequest` / `ChatResponse` 类型的 `callModel` / `streamModel` **永久只服务于 chat 的 7 种对话协议**。
非 chat 的 API 形状差异太大（向量、音频字节、multipart、异步任务……），不可能用一套统一消息类型表达，
按 family 写适配器只会让 routerplus 永远需要发版。因此最终版提供：

- **`callEndpoint` / `call_endpoint`**：复用 `resolveConnection` 已解析的 URL、认证头与端点请求头，
  应用传该 family 自己的 JSON / multipart / 二进制 body，库返回原始 JSON / 二进制响应（`bytes` / `text()` / `json()`）；
- `api_style` 是**开放字符串**，新 HTTP style 不需要 enum 更新；
- WebSocket 端点由应用拿 `Connection.url` / `Connection.headers` 自行连接（库不内置 WS 客户端）。

这样“新增一个非 chat HTTP 端点或模型”停留在数据层。`callModel` 误用于非 chat 时仍抛
`UNSUPPORTED_API_STYLE`，错误信息会指向 `callEndpoint`。

### 4.6 兼容性：未知字段忽略，坏版本拒绝而不是猜

共享格式使用 `schema_version: 1`，解析器忽略未知字段；新字段保持可选、追加式。旧客户端遇到它读不懂的
新枚举值/协议会在校验阶段拒绝并回退到旧目录，而不是按错误的理解发请求。目录可以频繁更新，库可以稳定
不动——这是“最终版”的前提。

### 4.7 不替代供应商的实时模型列表

目录里是静态知识（示例模型、发现接口配置、端点信息），不是“此刻可用的模型”。供应商实时的模型列表
仍由 `listModels` 用目录里的 `model_discovery` 去调上游；更新 `model_discovery` 或 `example_models` 同样
只需改 `catalog/providers.json`。

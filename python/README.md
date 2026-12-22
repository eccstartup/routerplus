# routerplus (Python)

LLM 供应商接入配置库（Python 版）。内置 48 个供应商、331 个端点的连接配置。**仅依赖 Python 标准库**，兼容 Python 3.9+。

## 安装

```bash
cd python
pip install -e .

# 或者不安装，直接设置 PYTHONPATH
PYTHONPATH=src python3 your_script.py
```

包名与导入名均为 `routerplus`。

## 快速开始

```python
from routerplus import ResolveOptions, resolve_connection, list_models, find_models

conn = resolve_connection(ResolveOptions(provider="deepseek", api_key="sk-..."))

conn.url              # 'https://api.deepseek.com/anthropic/v1/messages'
dict(conn.headers)    # {'Authorization': 'Bearer sk-...', 'anthropic-version': '2023-06-01', 'content-type': 'application/json'}
conn.headers["Authorization"]  # 'Bearer sk-...'
conn.api_style        # 'anthropic_messages'
conn.example_models   # ('deepseek-v4-pro', 'deepseek-v4-flash')
conn.model_discovery  # ModelDiscoveryTarget(url='https://api.deepseek.com/models', ...)
```

## 远程目录（静态 GitHub Pages）

目录发布在 <https://eccstartup.github.io/routerplus/catalog.json>，应用启动时刷新一次即可，不需要在目录变化后重新安装本包：

```python
from routerplus import refresh_provider_catalog, resolve_connection_from_config

info = refresh_provider_catalog(cache_path=".routerplus/catalog.json")
print(info.source, info.stale, info.revision)

# 之后 get_provider / resolve_connection / find_models / list_models 自动使用新目录
conn = resolve_connection_from_config({"provider": "deepseek", "api_key": "sk-..."})
```

默认顺序：6 小时 TTL 的本地缓存 → 带 ETag 的条件请求（304 复用缓存）→ 旧缓存 → 当前内置 / 已安装目录。
默认刷新失败不抛错，用 `info.source` / `info.stale` / `info.error` 判断；`force=True` 跳过 TTL，
`fallback=False` 让失败抛错，`url` / `fetch` / `ttl_seconds` / `timeout_seconds` 可覆盖行为。
`install_provider_catalog(doc)` 可手动安装自己的目录，`catalog_snapshot()` 查看当前状态，
`reset_provider_catalog()` 回到内置快照。完整说明见 [docs/static-catalog.md](../docs/static-catalog.md)。

非 chat HTTP 端点用 `call_endpoint` 发送 family 自己的 JSON / multipart / 二进制 body 并返回原始
`bytes` / `text()` / `json()`；`call_model` 仅用于 chat 7 种协议。WebSocket 端点由应用使用
`Connection.url` / `Connection.headers` 自行连接。详见 [docs/calling-models.md](../docs/calling-models.md#10-非-chat-endpoint通用-callendpoint)。

## 共享配置格式

TypeScript / Python / Rust 三个库共享同一份 snake_case JSON 配置格式（`schema_version: 1`）：provider preset、provider catalog、connection config 与 connection catalog。JSON Schema 位于仓库 [`schema/`](../schema/)，字段说明与配置页面实现指南见 [`docs/config-format.md`](../docs/config-format.md)。

```python
from routerplus import (
    parse_provider_config, parse_provider_catalog, parse_connection_config,
    resolve_connection_from_config, list_models_from_config,
    parse_connection_catalog, connection_catalog_to_json,
    list_connection_catalog_template, resolve_connection_from_catalog,
    list_models_from_catalog,
)

raw_preset = {
    "id": "acme",
    "display_name": "Acme Cloud",
    "endpoints": [
        {"id": "main", "base_url": "https://api.acme.example", "messages_path": "/v1/messages"}
    ],
    "auth": {"type": "api_key", "header_name": "Authorization", "header_format": "bearer"},
}
custom = parse_provider_config(raw_preset)
catalog = parse_provider_catalog({"schema_version": 1, "providers": [raw_preset]})

# 解析并校验自己的配置页面输出的 connection config（dict 或 JSON 字符串均可）
config = parse_connection_config({
    "provider": "cloudflare",
    "api_key": "cf-key",
    "endpoint": "gateway",
    "params": {"account_id": "abc123", "gateway_id": "my-gw"},
})
conn = resolve_connection_from_config(config)
models = list_models_from_config(config)

# 也可以直接把 dict 或 JSON 字符串传给 resolve_connection_from_config
resolve_connection_from_config('{"provider": "deepseek", "api_key": "sk-..."}')

# Connection Catalog：多条带 id 的基础连接（没有 model；模型动态发现）
connections = parse_connection_catalog({
    "schema_version": 1,
    "connections": [
        {"id": "deepseek-personal", "label": "DeepSeek · 个人", "provider": "deepseek",
         "endpoint": "anthropic_endpoint", "api_key": "sk-..."},
        {"id": "anthropic", "provider": "anthropic", "api_key": ""},
    ],
})
catalog_models = list_models_from_catalog(connections, "deepseek-personal")
catalog_conn = resolve_connection_from_catalog(connections, "deepseek-personal", "deepseek-v4-pro")
connection_catalog_to_json(connections)
list_connection_catalog_template()  # 内置 331 条 provider × endpoint 空 Key 模板
```

`ConnectionConfig` 是 snake_case 冻结 dataclass（字段 `provider`、`api_key`、`endpoint`、`model`、`params`、`extra_headers`）。`ConnectionCatalogEntry` 在其上增加 `id` 与可选 `label`；配置文件里的每条 connection 没有 `model` 字段（输入里出现会被忽略）。非法 JSON、缺字段、类型或枚举错误统一抛 `ModelConfigError`（`INVALID_PROVIDER`）。

### 创建与修改配置文件

```python
from routerplus import (
    # 内存 API：规范序列化与 Patch
    provider_to_json, provider_catalog_to_json, connection_config_to_json,
    create_connection_config, update_connection_config, update_provider_config,
    # 文件 API
    read_connection_config_file, create_connection_config_file,
    write_connection_config_file, update_connection_config_file,
    read_provider_config_file, create_provider_config_file,
    write_provider_config_file, update_provider_config_file,
    read_provider_catalog_file, create_provider_catalog_file,
    write_provider_catalog_file, set_provider_in_catalog_file,
    update_provider_in_catalog_file, remove_provider_from_catalog_file,
    read_connection_catalog_file, create_connection_catalog_file,
    write_connection_catalog_file, set_connection_in_catalog_file,
    update_connection_in_catalog_file, remove_connection_from_catalog_file,
    ensure_connection_catalog_file, sync_connection_catalog_file_with_template,
)

# 创建配置文件（默认自动创建父目录；目标已存在抛 FILE_EXISTS，可用 overwrite=True 覆盖）
create_connection_config_file(
    "config/connection.json",
    {"provider": "deepseek", "api_key": "sk-...", "model": "deepseek-v4-pro"},
)

# 局部修改：省略字段不变；endpoint/model 为 None 清除；params/extra_headers 为 None 清空，传 dict 按键合并且 None 值删除键
updated = update_connection_config_file(
    "config/connection.json",
    {"model": "deepseek-v4-flash", "extra_headers": {"X-Trace": "v2", "X-Old": None}},
)

# 供应商预设使用 JSON Merge Patch（RFC 7396）：对象递归合并，None 删除字段，数组/标量替换
update_provider_config_file(
    "config/provider.json",
    {"homepage": "https://acme.example", "description": None},
)

# 供应商目录：自动保留 source，按 id 插入/替换、修改、删除
create_provider_catalog_file("config/providers.json", [provider], source="acme/local")
set_provider_in_catalog_file("config/providers.json", revised_provider)
update_provider_in_catalog_file("config/providers.json", "acme", {"homepage": "https://acme.example"})
remove_provider_from_catalog_file("config/providers.json", "acme")

# Connection Catalog：首次按内置模板（全部空 Key）建文件，只追加缺失模板且不覆盖已填 Key
catalog_path = "config/routerplus.json"
catalog = ensure_connection_catalog_file(catalog_path)
set_connection_in_catalog_file(
    catalog_path,
    {"id": "deepseek-personal", "provider": "deepseek",
     "endpoint": "anthropic_endpoint", "api_key": "sk-..."},
)
sync_connection_catalog_file_with_template(catalog_path, ids=["cloudflare-direct"])

# 紧凑输出、不自动创建目录
write_connection_config_file("out/compact.json", updated, pretty=False, create_directories=False)
```

- 写入 UTF-8 JSON（`ensure_ascii=False`、`newline="\n"`）：默认两空格缩进 + 末尾换行，`pretty=False` 为紧凑单行；`create_directories` 默认 `True`
- 路径参数接受 `str` 或 `os.PathLike`
- Connection Catalog 文件按 `id` upsert / JSON Merge Patch（`id` 不允许改）/ 删除；`ensure_connection_catalog_file` 仅在文件缺失时按模板创建，`sync_connection_catalog_file_with_template` 只追加缺失项
- POSIX 上新建/覆盖写出的配置文件权限为 `0600`
- 读写失败抛 `IO_ERROR`；`create_*` 目标已存在抛 `FILE_EXISTS`；目录修改/删除找不到 id 抛 `PROVIDER_NOT_FOUND`
- 完整 API 表、选项与共享夹具说明见 [docs/config-files.md](../docs/config-files.md)

### 端点与 URL 参数

```python
conn = resolve_connection(
    ResolveOptions(
        provider="cloudflare",
        api_key="cf-key",
        endpoint="gateway",          # 默认 'direct'
        params={"account_id": "...", "gateway_id": "my-gw"},
    )
)
conn.url                             # https://api.cloudflare.com/client/v4/accounts/.../ai/v1/chat/completions
conn.headers["cf-aig-gateway-id"]    # 'my-gw'
conn.headers["cf-aig-authorization"] # 'Bearer cf-key'

conn = resolve_connection(
    ResolveOptions(
        provider="cloudflare_clef",
        api_key="cf-key",
        model="clef-flash",          # 路径含 {model}，必须提供
        params={"account_id": "..."},
    )
)
conn.api_style                       # 'systemone'
```

`provider` 可以是 id 字符串（大小写不敏感，`google-ai-studio`、`Google_AI_Studio` 均可），也可以直接传 `Provider` 实例：

```python
from routerplus import resolve_connection, ResolveOptions

conn = resolve_connection(ResolveOptions(provider=my_provider, api_key="sk-..."))
```

### 额外请求头

```python
conn = resolve_connection(
    ResolveOptions(
        provider="anthropic",
        api_key="sk-ant-...",
        extra_headers={"X-Custom": "{api_key}-suffix", "x-api-key": "ignored"},
    )
)
conn.headers["X-Custom"]     # 'sk-ant-...-suffix'
conn.headers["x-api-key"]    # 'sk-ant-...'（认证头永远最高优先级）
```

合并优先级：`provider.required_headers` < `endpoint.headers` < `extra_headers` < 认证头；大小写不敏感覆盖。`model_discovery.headers` 不含 `content-type`。

### 拉取与解析模型列表

```python
from routerplus import (
    FetchResponse, ResolveOptions, list_models, list_models_from_connection, parse_models_response,
)

# 默认使用 urllib.request；也可以传入自定义 fetch 函数：
#   fetch(url, {"method": "GET", "headers": {...}}) -> 具有 ok / status / text() 的对象
def fake_fetch(url, init):
    return FetchResponse(status=200, body='{"data":[{"id":"m1"}]}')

models = list_models(ResolveOptions(provider="openai", api_key="sk-..."), fetch_impl=fake_fetch)
# [ModelInfo(id='m1', display_name=None)]

conn = resolve_connection(ResolveOptions(provider="deepseek", api_key="sk-..."))
models = list_models_from_connection(conn, fetch_impl=fake_fetch)

# 也可以只解析响应体（str 或已解析的 dict）
parse_models_response('{"data":[{"id":"m1","display_name":"Model One"}]}', "openai")
```

- OAuth 供应商（`openai_codex`、`kiro`）以及禁用模型发现的供应商（`baidu`、`cloudflare_clef`、`minimax`、`ollama`、`tencent`、`typesafe`、`volcengine`）`model_discovery` 为 `None`，此时 `list_models` 抛 `ModelConfigError`（code 为 `MODEL_DISCOVERY_UNAVAILABLE`），不会发起网络请求。
- `list_models` 不要求提供 `model`，即使端点 `messages_path` 含 `{model}`（例如 `google_ai_studio`）。
- 解析失败抛 `INVALID_RESPONSE`；HTTP 非 2xx 或网络错误抛 `HTTP_ERROR`。

### 搜索示例模型

```python
from routerplus import find_models

find_models("gemini-2.5-flash")
# [ModelMatch(provider_id='google_ai_studio', provider_name='Google AI Studio (Gemini)', model='gemini-2.5-flash'), ...]
```

### 目录与校验

```python
from routerplus import (
    providers, provider_ids, get_provider, require_provider, normalize_provider_id,
    localized_text, validate_provider, validate_json_path,
)

len(providers())                         # 28
provider_ids()                           # ['aiberm', 'alibaba', ...]
get_provider("GOOGLE-AI-STUDIO")         # Provider | None
require_provider("nope")                 # 抛 ModelConfigError('PROVIDER_NOT_FOUND')
normalize_provider_id(" Foo-Bar ")       # 'foo_bar'
localized_text(require_provider("openai").display_name, "zh")  # 'OpenAI 官方 API'

problems = validate_provider(custom_provider)   # list[str]，空列表表示合法
validate_json_path("$.data.list[0].n")          # None 表示合法
```

### 模板工具

```python
from routerplus import (
    placeholders, resolve_template, fill_model, fill_api_key, join_base_path,
    RESERVED_MODEL, RESERVED_API_KEY,
)

placeholders("/accounts/{account_id}/ai/run/{model}")   # ['account_id', 'model']
resolve_template("/accounts/{account_id}/run/{model}", {"account_id": "abc"})
# '/accounts/abc/run/{model}'
join_base_path("https://api.example.com/", "v1/messages")
# 'https://api.example.com/v1/messages'
```

### 其他辅助函数

- `auth_header_value(auth, api_key)`：按 `auth.header_format`（`raw` / `bearer`）格式化认证头
- `api_style_for(auth_type, protocol="messages")`：推导协议族
- `default_models_path(auth_type)`：`/v1beta/models`（Gemini）或 `/v1/models`
- `resolve_models_envelope(auth_type, explicit)`：显式优先，否则 Gemini → `gemini`，其余 → `openai`
- `params_used(provider, endpoint)`：端点实际引用的 URL 参数（按声明顺序）
- `AUTH_TYPES`：7 种认证类型

### 错误处理

```python
from routerplus import ModelConfigError, ResolveOptions, resolve_connection

try:
    resolve_connection(ResolveOptions(provider="cloudflare", api_key="k"))
except ModelConfigError as exc:
    print(exc.code, exc.message)   # MISSING_PARAM ...
```

错误码：`PROVIDER_NOT_FOUND`、`ENDPOINT_NOT_FOUND`、`MISSING_API_KEY`、`MISSING_MODEL`、`MISSING_PARAM`、`INVALID_PARAM`、`INVALID_PROVIDER`、`MODEL_DISCOVERY_UNAVAILABLE`、`HTTP_ERROR`、`INVALID_RESPONSE`、`UNSUPPORTED_API_STYLE`、`IO_ERROR`、`FILE_EXISTS`。

### 命名约定

Python API 与共享配置格式使用 snake_case：`api_key`、`base_url`、`messages_path`、`extra_headers`、`model_discovery`、`display_name` 等；共享 JSON 在三语言中字段名完全相同，TypeScript 解码后的 `ConnectionConfig` 接口使用 camelCase 字段名，但三个库读写的配置 JSON 均为 snake_case。

## 调用模型

统一调用层把一份与供应商无关的聊天请求（文本、图片、工具、思考块往返、推理强度）按连接的 `api_style` 翻译成上游请求，并把响应或 SSE 流翻译回统一格式。支持非流式、流式、工具调用以及 System One 原始调用。

```python
import json

from routerplus import (
    call_model, stream_model, call_system_one,
    parse_chat_request, prepare_chat_request,
    parse_chat_response, create_chat_stream_decoder,
    chat_response_to_json, stream_event_to_json,
    resolve_connection_from_config,
    TextDeltaEvent, DoneEvent, HttpRequest, HttpResponse,
)

conn = resolve_connection_from_config({
    "provider": "deepseek",
    "api_key": "sk-...",
    "model": "deepseek-v4-pro",
})

request = parse_chat_request({
    "system": "You are a concise assistant.",
    "messages": [{"role": "user", "content": "What is the weather in Paris?"}],
    "tools": [{"name": "get_weather", "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}}}],
    "tool_choice": "auto",
})

response = call_model(conn, request)
print(chat_response_to_json(response))

for event in stream_model(conn, request):
    if isinstance(event, TextDeltaEvent):
        print(event.text, end="", flush=True)
    elif isinstance(event, DoneEvent):
        print(stream_event_to_json(event)["response"])

# 只准备请求（URL、请求头、请求体），自行发送
prepared = prepare_chat_request(conn, request, stream=True)
print(prepared.url, prepared.body_json, prepared.upstream_stream)

# 注入自定义传输（测试、代理或自有 HTTP 客户端）
def transport(req: HttpRequest) -> HttpResponse:
    return HttpResponse(200, json.dumps(upstream_body), headers={"content-type": "application/json"})

response = call_model(conn, request, transport=transport)

# 也可以直接解析上游响应 / 手动驱动流式解码器
response = parse_chat_response(conn, upstream_body)
decoder = create_chat_stream_decoder(conn, "deepseek-v4-pro")
events = decoder.push(chunk) + decoder.finish()

# System One 原始决策协议
system_one = resolve_connection_from_config({"provider": "typesafe", "api_key": "ts-key", "model": "jev-latest"})
decision = call_system_one(system_one, {"query": "hello"})
```

- `parse_chat_request` 接受共享 snake_case dict 或 JSON 字符串；`chat_response_to_json` / `stream_event_to_json` 输出共享 snake_case JSON。
- 默认传输 `default_transport` 使用标准库 `urllib.request`。
- 覆盖 Anthropic Messages、OpenAI Responses（含 Codex 强制流式）、OpenAI Chat Completions（含 Cloudflare 兼容）、Gemini generateContent、Gemini Interactions、Kiro（AWS Event Stream）与 System One；各协议的字段降级与限制见 [docs/calling-models.md](../docs/calling-models.md)。
- 三语言共享调用夹具：[testdata/call-cases.json](../testdata/call-cases.json)。

## 开发

```bash
cd python
PYTHONPATH=src python3 -m unittest discover -s tests
```

测试仅依赖标准库 `unittest`，并读取 `../testdata/cases.json`、`../testdata/config-cases.json`、`../testdata/config-file-cases.json` 与 `../testdata/call-cases.json` 验证与其他语言实现的一致性。

## 许可证

MIT，详见仓库根目录 `LICENSE`。

# routerplus 统一模型调用层

三个语言包（TypeScript / Python / Rust）在“解析连接配置”之外，还共用一套**统一的模型调用层**：

- 输入一份与供应商无关的 **ChatRequest**（统一消息、工具、图片、思考块、推理强度等）
- 库根据连接的 `api_style`（由认证类型与端点协议推导）**准备上游请求**：URL、请求头、请求体
- 通过可替换的 **传输层**（默认实现或自定义函数）发送请求
- 把上游响应和流式事件**翻译回统一的 ChatResponse / StreamEvent**

同一份请求在 TypeScript、Python、Rust 中产生完全一致的上游请求体和统一的规范响应；三语言测试共用 [`testdata/call-cases.json`](../testdata/call-cases.json) 夹具（22 个请求准备用例、4 个非流式响应用例、6 个流式用例、3 个 System One 成功用例、4 个 System One 错误用例）。

> 本层只做“请求准备 + 单次 HTTP 发送 + 协议翻译”，**不包含**重试、限流、工具执行循环或对话状态管理；这些可以由调用方在统一格式之上自行实现。

> **family 范围说明**：Provider Catalog 覆盖 chat / realtime / speech_to_text / speech_translation / text_to_speech / embeddings / rerank / image_generation / image_edit / video_generation / music_generation / moderation / ocr / 3d_generation 共 14 个 family（48 家 provider、331 个 endpoint）。**带 ChatRequest/ChatResponse 类型的 `callModel` / `streamModel` 只用于 chat 的 7 种对话协议**；非 chat endpoint 的 `api_style` 各不相同，不存在一个有意义的统一消息格式，因此不按 family 写适配器（那会永远需要发版）。非 chat 的 HTTP 端点用通用的 **`callEndpoint`** 发送：连接已经解析出 URL / 认证 / 请求头，应用只提供该 family 自己的 JSON / multipart / 二进制请求体，库返回原始 JSON 或二进制响应；WebSocket 端点（`Connection.transport == "websocket"`）由应用拿 `Connection.url` 与 `Connection.headers` 自行连接。对非 chat 连接调用 `callModel` 仍抛 `UNSUPPORTED_API_STYLE`（错误信息会提示改用 `callEndpoint`）。

---

## 1. 三语言 API 对照

| 能力 | TypeScript | Python | Rust |
| --- | --- | --- | --- |
| 解析统一请求 JSON | `parseChatRequest` | `parse_chat_request` | `parse_chat_request` / `parse_chat_request_value` |
| 校验请求 | `validateChatRequest` | `validate_chat_request` | `validate_chat_request` |
| 请求转回 snake_case JSON | — | — | `chat_request_to_value` |
| 准备上游请求 | `prepareChatRequest(conn, req, { stream? })` | `prepare_chat_request(conn, req, stream=False)` | `prepare_chat_request(conn, req, stream)` |
| 解析非流式响应 | `parseChatResponse(conn, body)` | `parse_chat_response(conn, body)` | `parse_chat_response(conn, &value)` / `parse_protocol_response_text(conn, text)` |
| 响应序列化为共享 JSON | `chatResponseToJson` | `chat_response_to_json` | `chat_response_to_value` |
| 创建流式解码器 | `createChatStreamDecoder(conn, model?)` | `create_chat_stream_decoder(conn, model=None)` | `create_chat_stream_decoder(conn, model)` |
| 流事件序列化为共享 JSON | `streamEventToJson` | `stream_event_to_json` | `stream_event_to_value` |
| 非流式调用（默认传输） | `callModel(conn, req, { transport? })` | `call_model(conn, req, transport=None)` | `call_model(conn, req)`（需 `http` feature） |
| 非流式调用（自定义传输） | 同上传 `options.transport` | 同上传 `transport=` | `call_model_with(conn, req, &transport)` |
| 流式调用 | `streamModel(conn, req, { transport? })` | `stream_model(conn, req, transport=None)` | `stream_model(conn, req, on_event)` / `stream_model_with(conn, req, &transport, on_event)` / `stream_model_events_with` |
| 原始 System One 调用 | `callSystemOne(conn, body, { transport? })` | `call_system_one(conn, body, transport=None)` | `call_system_one(conn, &body)` / `call_system_one_with` / `call_system_one_text_with` |
| 非 chat HTTP 端点通用发送 | `callEndpoint(conn, { json?, body?, headers?, query?, method? }, { fetch? })` | `call_endpoint(conn, json=..., body=..., headers=..., query=..., fetch=...)` | `call_endpoint(&conn, &EndpointRequest::post().with_json(&value))` / `call_endpoint_with` |
| 配置驱动（直接传连接配置） | `callModelFromConfig` / `streamModelFromConfig` / `callSystemOneFromConfig` | `call_model_from_config` / `stream_model_from_config` / `call_system_one_from_config` | `call_model_from_config*` / `stream_model_*_from_config*` / `call_system_one_from_config*`（各有 `_with` 变体） |
| 默认传输 | `defaultTransport`（全局 `fetch`） | `default_transport`（`urllib.request`） | `UreqTransport`（`ureq`，需 `http` feature） |

说明：

- 共享 JSON 字段统一使用 **snake_case**。TypeScript 的原生 `ChatRequest` / `ChatResponse` 使用 camelCase 字段（如 `maxTokens`、`stopReason`），通过 `parseChatRequest` 接受 snake_case JSON，通过 `chatResponseToJson` / `streamEventToJson` 输出 snake_case JSON；Python 与 Rust 原生字段即 snake_case，`parse_chat_request` 直接接受 JSON 字符串、对象（Rust 为 `&Value`）或原生结构。
- Rust 关闭默认特性（`--no-default-features`）时，所有请求准备、响应/流解析、解码器和 `*_with` 自定义传输函数仍可使用，只是不包含基于 `ureq` 的默认传输和便捷函数。
- 错误统一为 `ModelConfigError`（带稳定 `code` 与可读 `message`）。

### 1.1 快速开始

**TypeScript**

```ts
import {
  callModel, streamModel, parseChatRequest, resolveConnectionFromConfig,
  chatResponseToJson, streamEventToJson,
} from 'routerplus';

const conn = resolveConnectionFromConfig({
  provider: 'deepseek',
  api_key: process.env.DEEPSEEK_API_KEY!,
  model: 'deepseek-v4-pro',
});

const request = parseChatRequest({
  system: 'You are a concise assistant.',
  messages: [{ role: 'user', content: 'What is the weather in Paris?' }],
  max_tokens: 512,
  tools: [{ name: 'get_weather', description: 'Get weather', input_schema: { type: 'object', properties: { city: { type: 'string' } }, required: ['city'] } }],
  tool_choice: { type: 'tool', name: 'get_weather' },
});

const response = await callModel(conn, request);
console.log(chatResponseToJson(response));

for await (const event of streamModel(conn, request)) {
  if (event.type === 'text_delta') process.stdout.write(event.text);
  if (event.type === 'done') console.log('\n', streamEventToJson(event).response);
}
```

**Python**

```python
import os
from routerplus import (
    call_model, stream_model, parse_chat_request, resolve_connection_from_config,
    chat_response_to_json, stream_event_to_json, TextDeltaEvent, DoneEvent,
)

conn = resolve_connection_from_config({
    "provider": "deepseek",
    "api_key": os.environ["DEEPSEEK_API_KEY"],
    "model": "deepseek-v4-pro",
})

request = parse_chat_request({
    "system": "You are a concise assistant.",
    "messages": [{"role": "user", "content": "What is the weather in Paris?"}],
    "max_tokens": 512,
})

response = call_model(conn, request)
print(chat_response_to_json(response))

for event in stream_model(conn, request):
    if isinstance(event, TextDeltaEvent):
        print(event.text, end="", flush=True)
    elif isinstance(event, DoneEvent):
        print("\n", stream_event_to_json(event)["response"])
```

**Rust**

```rust
use routerplus::{
    call_model, parse_chat_request, resolve_connection_from_config, stream_model,
    chat_response_to_value, stream_event_to_value, StreamEvent,
};

fn main() -> Result<(), routerplus::ModelConfigError> {
    let conn = resolve_connection_from_config(&routerplus::parse_connection_config(r#"{
        "provider": "deepseek",
        "api_key": "sk-...",
        "model": "deepseek-v4-pro"
    }"#)?)?;

    let request = parse_chat_request(r#"{
        "messages": [{"role": "user", "content": "What is the weather in Paris?"}],
        "max_tokens": 512
    }"#)?;

    let response = call_model(&conn, &request)?;
    println!("{}", chat_response_to_value(&response));

    stream_model(&conn, &request, |event| {
        if let StreamEvent::TextDelta { text } = &event {
            print!("{text}");
        }
        if matches!(event, StreamEvent::Done { .. }) {
            println!();
        }
    })?;
    Ok(())
}
```

自定义传输（测试、代理、自建 HTTP 客户端）见 [第 8 节](#8-传输层与错误处理)。

---

## 2. 统一请求格式（ChatRequest）

共享 JSON 字段：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `model` | string? | 覆盖连接配置中的 `model`。Gemini 等路径含 `{model}` 的端点会重新计算 URL；模型名必须匹配 `[A-Za-z0-9][A-Za-z0-9._:-]*`，否则 `INVALID_PARAM` |
| `system` | string? | 系统提示。空字符串视为未提供（各协议均不发送空系统提示） |
| `messages` | array（非空） | 消息列表，`role` 为 `user` 或 `assistant` |
| `messages[].content` | string \| block[] | 纯文本或内容块数组 |
| `max_tokens` | number > 0? | Anthropic 未提供时默认 `1024`；其他协议按能力透传 |
| `temperature` | number? | 采样温度 |
| `top_p` | number? | nucleus 采样 |
| `stop` | string[]? | 停止序列（Interactions 忽略） |
| `reasoning_effort` | `minimal` \| `low` \| `medium` \| `high` \| `xhigh` \| `max`? | 推理强度；未提供时回退到连接配置的 `default_reasoning_effort` |
| `tools` | tool[]? | `{ name, description?, input_schema? }`，`name` 非空 |
| `tool_choice` | `auto` \| `none` \| `required` \| `{ type: "tool", name }`? | `required` 在 Anthropic 映射为 `any`；Chat Completions 透传 `required`；Gemini 映射为 `ANY`；Interactions 忽略 |

内容块（`content` 为数组时）：

| `type` | 字段 | 说明 |
| --- | --- | --- |
| `text` | `text` | 文本 |
| `image` | `url`?、`data`?、`media_type`?（默认 `image/png`） | 至少提供 `url` 或 `data` 之一；`data` 为 base64，转换为 data URL / inline data / base64 块 |
| `tool_use` | `id`、`name`（非空）、`input`（对象，默认 `{}`） | 助手发起的工具调用 |
| `tool_result` | `tool_use_id`、`content`（string 或 `{type:"text",text}[]`，默认空串）、`is_error`? | 工具结果；多个 text 块以 `\n` 拼接，Chat Completions 保留块数组 |
| `thinking` | `thinking`、`signature`? | 思考块；仅在连接开启 `expose_reasoning` 的协议中往返发送（见支持矩阵） |

包含思考、图片、工具调用与工具结果的完整往返请求示例：

```json
{
  "system": "System prompt",
  "messages": [
    { "role": "user", "content": "Weather in Paris?" },
    {
      "role": "assistant",
      "content": [
        { "type": "thinking", "thinking": "Let me check the weather.", "signature": "sig_think_1" },
        { "type": "text", "text": "Let me check." },
        { "type": "tool_use", "id": "call_abc", "name": "get_weather", "input": { "city": "Paris" } }
      ]
    },
    {
      "role": "user",
      "content": [
        { "type": "tool_result", "tool_use_id": "call_abc", "content": "Sunny, 22C" },
        { "type": "text", "text": "And in Tokyo?" }
      ]
    }
  ],
  "max_tokens": 256,
  "reasoning_effort": "medium",
  "tools": [
    {
      "name": "get_weather",
      "description": "Get the current weather for a city",
      "input_schema": { "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] }
    }
  ],
  "tool_choice": { "type": "tool", "name": "get_weather" }
}
```

校验规则（`parse_chat_request` / `validate_chat_request` / 准备请求时都会执行，失败抛 `INVALID_PARAM`）：

- `messages` 必须是非空数组；`role` 只能是 `user` / `assistant`
- `image` 块必须包含 `url` 或 `data`；`tool_use.name` 非空
- `max_tokens` 必须为正数；`reasoning_effort` 只能取上述 6 个值
- `tools[].name` 非空；`tool_choice` 为 `{type:"tool"}` 时 `name` 非空
- 端点路径需要 `{model}` 但连接与请求都未提供模型时报 `MISSING_MODEL`
- 连接的 `api_style` 为 `systemone` 时不能用于聊天调用，报 `UNSUPPORTED_API_STYLE`（请改用 System One 原始调用）

---

## 3. 统一响应格式（ChatResponse）

```json
{
  "id": "msg_anthropic_1",
  "model": "claude-sonnet-4-5",
  "provider": "anthropic",
  "endpoint": "api_paygo",
  "api_style": "anthropic_messages",
  "content": [
    { "type": "thinking", "thinking": "Let me think.", "signature": "sig_ant_1" },
    { "type": "text", "text": "Hello there." },
    { "type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": { "city": "Paris" } }
  ],
  "stop_reason": "tool_use",
  "usage": {
    "input_tokens": 10,
    "output_tokens": 5,
    "total_tokens": 15,
    "cache_read_input_tokens": 3,
    "reasoning_tokens": 0
  },
  "raw": { "...": "上游原始 JSON，或流式/强制流式协议下为 null" }
}
```

- `content[]`：`text`（`text`）、`thinking`（`thinking`，有签名时带 `signature`）、`tool_use`（`id`、`name`、`input` 对象；流式拼接的参数若非合法 JSON 对象或 JSON 解析失败报 `INVALID_RESPONSE`）。空的思考块/文本块会被省略。
- `stop_reason`：`end_turn`、`max_tokens`、`stop_sequence`、`tool_use`、`refusal`、`content_filter`、`other`；流式响应若出现工具调用块，默认由 `end_turn` 调整为 `tool_use`。
- `usage`：五个字段始终存在；协议未返回的数值为 `0`；`total_tokens` 缺失时用 `input_tokens + output_tokens` 补全。
- `raw`：非流式且非强制流式协议保留上游 JSON 对象；通过流式解码器或 `call_model` 消费强制流式协议（Gemini GenerateContent、Gemini Interactions、Kiro、ChatGPT OAuth 的 Responses）得到的结果中 `raw` 为 `null`。
- 响应中的 `id` 缺失时使用 `msg_unknown`；`model` 缺失时回退到连接 `model` 或空串。

---

## 4. 流式事件（StreamEvent）

所有流式协议（Anthropic SSE、Responses SSE、Chat Completions SSE、Gemini SSE、Interactions SSE、Kiro AWS Event Stream）都解码为同一组事件：

| 事件 `type` | 字段 | 说明 |
| --- | --- | --- |
| `message_start` | `id`、`model` | 首个事件（解码器遇到首帧内容时补发） |
| `thinking_delta` | `thinking` | 思考文本增量 |
| `signature_delta` | `signature` | 思考签名增量/整体 |
| `text_delta` | `text` | 正文文本增量 |
| `tool_call_start` | `index`、`id`、`name` | 工具调用开始，`index` 从 0 递增 |
| `tool_call_delta` | `index`、`arguments_delta` | 工具参数 JSON 文本片段 |
| `done` | `response`（完整 ChatResponse，`raw` 为 `null`） | 最后一个事件，且只发一次 |

```json
[
  { "type": "message_start", "id": "msg_stream_1", "model": "claude-sonnet-4-5" },
  { "type": "thinking_delta", "thinking": "Let me " },
  { "type": "signature_delta", "signature": "sig_stream_1" },
  { "type": "text_delta", "text": "Hello" },
  { "type": "tool_call_start", "index": 0, "id": "toolu_s1", "name": "get_weather" },
  { "type": "tool_call_delta", "index": 0, "arguments_delta": "{\"city\":\"Paris\"}" },
  { "type": "done", "response": { "...": "完整 ChatResponse", "raw": null } }
]
```

解码器是增量的：可以按任意字节切分喂入（包括多字节 UTF-8 被拆开、SSE 单行被拆开、AWS Event Stream 帧被拆开），`finish()` 会冲刷残留缓冲并补发 `done`（幂等，已结束时不再重复发）。SSE 解析支持 `event:` / `data:` 字段、多行 `data:` 拼接、注释行、CRLF 与流结束时无空行的最后一帧。Kiro 的 AWS Event Stream 解析会校验 prelude CRC 与 message CRC，损坏或截断的帧报 `INVALID_RESPONSE`。

---

## 5. 支持的调用方式与协议支持矩阵

7 种 `api_style` 全部支持请求准备、非流式响应解析、流式解码和 `call_model` / `stream_model`：

| `api_style` | 上游协议 | 上游请求体 | 响应形态 | 说明 |
| --- | --- | --- | --- | --- |
| `anthropic_messages` | Anthropic Messages | `/v1/messages` JSON | JSON 或 SSE | 完整支持 system、messages、图片、工具、思考块（含 signature）与 `tool_result`；未给 `max_tokens` 时默认 `1024`；`tool_choice` 映射 `auto`/`none`/`required→any`/`tool→{type:tool,name}`；连接开启 `inject_missing_thinking_placeholder` 时，为缺少 `thinking` 块的助手消息前置占位思考块 |
| `openai_responses` | OpenAI Responses | `/responses` JSON（含 codex OAuth） | JSON 或 SSE | 消息转换为 `input` 项：`input_text` / `output_text`、`function_call`、`function_call_output`（`is_error` 时前缀 `Error: `）；仅当 `expose_reasoning` 开启时发送/解析 `reasoning`（加密内容与 summary）；开启时自动带 `include: ["reasoning.encrypted_content"]`；`chatgpt_oauth`（Codex）强制流式（`stream: true`、`upstream_stream: true`、始终带 `instructions`，忽略 `temperature` 与 `max_output_tokens`）；`incomplete` + `content_filter` 映射为 `content_filter`，`max_output_tokens` 映射为 `max_tokens` |
| `openai_chat_completions` | OpenAI Chat Completions | `/chat/completions` JSON | JSON 或 SSE | 支持 system、text/image_url/tool_calls/tool_result、工具定义与 `tool_choice`、`reasoning_effort`（请求优先，否则连接默认）；流式请求自动加 `stream_options: {"include_usage": true}`；`finish_reason` 映射 `length→max_tokens`、`tool_calls/function_call→tool_use`、`content_filter→refusal`；思考块不会发往上游；`reasoning_content` 仅在 `expose_reasoning` 开启时解析为思考块；**Cloudflare 主机**（`api.cloudflare.com`）上，只含工具调用的助手消息 `content` 使用空字符串 `""`，其他主机使用 `null`（兼容差异） |
| `gemini_generate_content` | Gemini generateContent | `:streamGenerateContent?alt=sse` JSON | 仅流式（SSE） | 请求始终带 `alt=sse`，`upstream_stream: true`；非流式 `call_model` 内部消费流并返回 `raw=null` 的响应；system → `systemInstruction`；`tools[].functionDeclarations` 的 JSON Schema 会清洗（丢弃 `$schema`、`additionalProperties`、`$defs`、`allOf`、`not` 等 Gemini 不支持的关键字，`exclusiveMinimum/Maximum` 转为整数 `minimum/maximum±1`，`const→enum`，`oneOf→anyOf`，递归 `properties`/`items`/`anyOf`）；`thinkingConfig` 由 `reasoning_effort` 映射 `thinkingBudget`（minimal=512、low=4096、medium=16384、high=65536、xhigh=131072、max=-1 表示由上游动态决定），`expose_reasoning` 时附加 `includeThoughts: true`；**仅支持 base64 内联图片，只有 URL 的图片块会被跳过**；`promptFeedback.blockReason` 与 SAFETY 等安全原因映射为 `content_filter` |
| `gemini_interactions` | Gemini Interactions | `?alt=sse` JSON | 仅流式（SSE） | 请求始终流式（`stream: true`、`store: false`、`upstream_stream: true`）；system → `system_instruction`；`generation_config` 为 snake_case；`thinking_level` 由 `reasoning_effort` 映射（minimal/low→low、medium→medium、其余→high）；思考步骤仅在 `expose_reasoning` 时解析/往返（含 signature）；工具为 `{type:"function", name, description, parameters}`（同样清洗 Schema）；`function_call` 的字符串参数按 JSON 对象解析；**忽略 `stop` 与 `tool_choice`；图片块会被跳过** |
| `kiro_codewhisperer` | Kiro / AWS CodeWhisperer | `conversationState` JSON | 仅流式（AWS Event Stream） | 请求始终流式（`upstream_stream: true`，`Accept: application/vnd.amazon.eventstream`，附带 `amz-sdk-invocation-id` 头）；模型名归一化（如含 opus→`claude-opus-4.5`，含 haiku→`claude-haiku-4.5`，3-7-sonnet→`claude-3-7-sonnet`，sonnet-4-5→`claude-sonnet-4.5`，sonnet-4→`claude-sonnet-4`）；`conversationId` 与 `invocation_id` 由 FNV-1a 64 确定性生成；**最后一条消息必须为 `user`**，否则 `INVALID_PARAM`；图片块转换为文本占位符 `[image: {media_type}]` 或 `[image: {url}]`；思考块不会发往上游；工具调用/结果映射为 `toolUses` / `toolResults`（`status` 为 `success`/`error`）；解码 `assistantResponseEvent`、`toolUseEvent`、`contextUsageEvent`，`message-type` 为 `exception`/`error` 时映射为 `HTTP_ERROR` |
| `systemone` | System One 决策协议 | 原始 JSON 透传 | JSON | 不参与聊天调用；仅支持 `prepare_system_one_request` / `call_system_one` 等原始调用（见第 7 节） |

补充说明：

- “上游流式”标记 `prepared.upstream_stream`：`anthropic_messages` / `openai_responses` / `openai_chat_completions` 仅在 `stream=true` 时按需请求流（Codex 例外，强制流式）；`gemini_generate_content`、`gemini_interactions`、`kiro_codewhisperer` 无论 `stream` 参数如何都以流式发起请求。
- `accept` 头：返回 SSE 的协议为 `text/event-stream`，Kiro 为 `application/vnd.amazon.eventstream`，非流式 JSON 为 `application/json`；其他连接头按大小写不敏感方式保留/覆盖。
- Gemini / Interactions / Kiro 的流式解码器在所有增量返回时不会凭空猜测内容；`call_model` 遇到这些协议返回 `raw=null`，其 `id` / `model` / `usage` / `stop_reason` 均来自流内事件。
- 协议之间字段能力并不完全对等（例如 Chat Completions 不发思考块、Gemini 跳过 URL 图片、Interactions 忽略 `stop`/`tool_choice`、Kiro 用图片占位符且要求最后一条为 user 消息）。统一请求格式保证“同一份请求可以发给任意连接”，不可表达的字段按上表明确降级，而不是报错。

---

## 6. 准备请求与直接解析

如果调用方想自己发送 HTTP 请求，可以只使用准备与解析函数：

```ts
const prepared = prepareChatRequest(conn, request, { stream: false });
// prepared.method === 'POST'
// prepared.url      已按端点模板、{model} 与 Gemini alt=sse 计算
// prepared.headers  合并后的请求头（含认证头与 accept/content-type）
// prepared.body     紧凑 JSON 字符串
// prepared.bodyJson 同一请求体的对象形式
// prepared.upstreamStream / prepared.apiStyle / prepared.model
```

```python
prepared = prepare_chat_request(conn, request, stream=False)
# prepared.method == "POST"
# prepared.url / prepared.headers / prepared.body / prepared.body_json
# prepared.upstream_stream / prepared.api_style / prepared.model
```

```rust
let prepared = prepare_chat_request(&conn, &request, false)?;
assert_eq!(prepared.method, "POST");
// prepared.url / prepared.headers / prepared.body / prepared.body_json
// prepared.upstream_stream / prepared.api_style / prepared.model
```

对应的响应解析：

- 非流式：`parseChatResponse(conn, body)` / `parse_chat_response(conn, body)` / `parse_chat_response(&conn, &value)`；`body` 可以是已解析对象或 JSON 字符串（Rust 字符串用 `parse_protocol_response_text`）。
- 流式：`createChatStreamDecoder(conn, model?)` / `create_chat_stream_decoder(conn, model)`，循环 `push(chunk)` 并在结束时调用 `finish()`。TypeScript/Python 的 `push` 接受字符串或字节；Rust 接受 `&[u8]`。
- 注意 `Connection.url` 仍是单纯的 `base_url + messages_path` 拼接结果；Gemini / Interactions 的 `?alt=sse`、模型覆盖和模板参数由 `prepare_chat_request` 负责。

---

## 7. System One 原始调用

System One（如 TypeSafe、Cloudflare Clef）不是聊天协议，请求与响应的业务字段由调用方决定，库只负责：

1. 校验连接必须是 `api_style == "systemone"`，否则 `UNSUPPORTED_API_STYLE`
2. 请求体必须是 JSON 对象（字符串输入需为合法 JSON），否则 `INVALID_PARAM`；若请求体含 `model` 必须是字符串（空串忽略）
3. 模型选择：连接配置的 `model` 优先；否则使用请求体中的 `model`；两者都缺失报 `MISSING_MODEL`。最终模型写回请求体的 `model` 字段
4. 按端点模板计算 URL（含 `{model}` 时同样要求模型名路径安全）
5. 发送请求，解析响应 JSON：
   - `systemone_wire == "cloudflare_run"`（Cloudflare Clef）：`success == false` 时提取 `errors[0].code` / `message` 并报 `HTTP_ERROR`；缺少对象类型的 `result` 报 `INVALID_RESPONSE`；成功时返回 `result` 对象
   - `systemone_wire == "standard"`（TypeSafe 等）：直接返回响应对象

```ts
const conn = resolveConnectionFromConfig({ provider: 'typesafe', api_key: 'ts-key', model: 'jev-latest' });
const decision = await callSystemOne(conn, { query: 'hello' });
```

```python
conn = resolve_connection_from_config({"provider": "typesafe", "api_key": "ts-key", "model": "jev-latest"})
decision = call_system_one(conn, {"query": "hello"})
```

```rust
let conn = resolve_connection_from_config(&parse_connection_config(r#"{
    "provider": "typesafe",
    "api_key": "ts-key",
    "model": "jev-latest"
}"#)?)?;
let decision = call_system_one(&conn, &serde_json::json!({"query": "hello"}))?;
// 自定义传输：call_system_one_with(&conn, &body, &transport)
// 文本请求体：call_system_one_text_with(&conn, "{\"query\":\"hello\"}", &transport)
```

非 2xx 状态统一报 `HTTP_ERROR`（消息包含状态码与提取出的上游错误信息），响应不是合法 JSON 报 `INVALID_RESPONSE`。

---

## 8. 传输层与错误处理

### 8.1 传输接口

| 语言 | 接口 | 默认实现 |
| --- | --- | --- |
| TypeScript | `HttpTransport = (request: HttpRequest) => Promise<HttpResponse>`；`HttpRequest = { method, url, headers, body }`；`HttpResponse = { status, headers?, text(): Promise<string>, body?: AsyncIterable<Uint8Array \| string> }` | `defaultTransport`：全局 `fetch`（Node 18+ / 浏览器 / Deno / Bun），支持流式 `ReadableStream` |
| Python | `HttpTransport = Callable[[HttpRequest], HttpResponse]`；`HttpRequest(method, url, headers, body)`；`HttpResponse(status, text=None, *, chunks=None, headers=None)`，提供 `text()` / `iter_chunks()` | `default_transport`：标准库 `urllib.request`，流式响应按块读取 |
| Rust | `trait HttpTransport { fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ModelConfigError>; }`，并为 `Fn(&HttpRequest) -> Result<HttpResponse, ModelConfigError>` 提供 blanket impl；`HttpResponse::new(status, text)` / `from_bytes` / `chunks(status, Vec<Vec<u8>>)` / `from_reader(status, reader)` / `with_headers` | `UreqTransport`：`ureq`（`http` feature，默认开启） |

自定义传输示例（Rust）：

```rust
use std::cell::RefCell;
use routerplus::{call_model_with, HttpRequest, HttpResponse, ModelConfigError};

let requests = RefCell::new(Vec::new());
let transport = |request: &HttpRequest| -> Result<HttpResponse, ModelConfigError> {
    requests.borrow_mut().push(request.clone());
    let body = r#"{"id":"msg_1","model":"claude-sonnet-4-5","content":[{"type":"text","text":"Hi"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#;
    Ok(HttpResponse::new(200, body))
};
let response = call_model_with(&conn, &request, &transport)?;
```

TypeScript：

```ts
const response = await callModel(conn, request, {
  transport: async (req) => ({
    status: 200,
    headers: { 'content-type': 'application/json' },
    text: async () => JSON.stringify(upstreamBody),
    body: chunksAsyncIterable, // 流式协议需要提供
  }),
});
```

Python：

```python
def transport(request: HttpRequest) -> HttpResponse:
    return HttpResponse(200, json.dumps(upstream_body), headers={"content-type": "application/json"})

response = call_model(conn, request, transport=transport)
```

### 8.2 错误映射

| 场景 | 错误码 |
| --- | --- |
| 网络/传输实现自身抛错（TypeScript/Python 非 `ModelConfigError` 异常） | `HTTP_ERROR`（消息以 `HTTP request failed:` 开头） |
| 上游返回非 2xx | `HTTP_ERROR`，消息以 `HTTP {status}` 开头并尽量提取上游错误信息（`error.message`、字符串 `error`、`message`、`errors[0].message` 或截断的响应文本） |
| 上游响应不是合法 JSON | `INVALID_RESPONSE`，消息形如 `Chat: response is not valid JSON (...)` / `System One: ...` |
| 响应结构不符合协议（缺字段、类型错误、流帧损坏、工具参数不是 JSON 对象、强制流式结束却没有 `done` 等） | `INVALID_RESPONSE` |
| 上游流内的错误事件（Anthropic `error`、Responses `error`/`failed`、Chat `error`、Gemini `error`、Interactions `error`/`interaction.failed`、Kiro exception/error 帧） | `HTTP_ERROR` |
| 请求校验失败、模型名不能放入 URL 路径、Kiro 消息约束不满足、System One 请求体非法 | `INVALID_PARAM` |
| 连接与请求都未提供模型 | `MISSING_MODEL` |
| 用聊天函数调用 System One 连接，或用 System One 函数调用非 System One 连接 | `UNSUPPORTED_API_STYLE` |

完整错误码列表（13 个）：`PROVIDER_NOT_FOUND`、`ENDPOINT_NOT_FOUND`、`MISSING_API_KEY`、`MISSING_MODEL`、`MISSING_PARAM`、`INVALID_PARAM`、`INVALID_PROVIDER`、`MODEL_DISCOVERY_UNAVAILABLE`、`HTTP_ERROR`、`INVALID_RESPONSE`、`UNSUPPORTED_API_STYLE`、`IO_ERROR`、`FILE_EXISTS`（后两个用于配置文件读写 API，见 [docs/config-files.md](config-files.md)）。

三语言错误均为 `ModelConfigError`（TypeScript/Python 抛异常，Rust 返回 `Result<_, ModelConfigError>`）；TypeScript 的 `callModel` / `streamModel` / `callSystemOne` 及其 `*FromConfig` 版本都是异步函数（流式返回 `AsyncGenerator`）。

---

## 9. 共享测试夹具

[`testdata/call-cases.json`](../testdata/call-cases.json) 是三语言调用层的共同事实来源：

- `requests`：`basic`、`roundtrip`、`image`、`placeholder` 四个统一请求样例
- `prepare[]`：22 个请求准备用例，覆盖全部 6 个聊天协议族（含流式/非流式、图片、思考往返、占位思考、Codex 强制流式、Cloudflare Chat Completions、Gemini Schema 清洗、Kiro 等），断言 URL、请求头、请求体 JSON、`upstream_stream`、`api_style`、`model`
- `responses[]`：4 个非流式响应解析用例（Anthropic、Responses、Chat Completions、Gemini），断言 `raw` 等于原始响应、其余字段等于期望值
- `streams[]`：6 个流式用例（Anthropic SSE、Responses SSE、Chat SSE、Gemini SSE、Interactions SSE 为文本块；Kiro 为十六进制 AWS Event Stream 块），断言逐块解码与逐字节喂入得到完全相同的事件序列
- `systemone[]`：3 个 System One 成功用例，断言发出的请求与返回结果
- `systemone_errors[]`：4 个错误用例，断言错误码

新增协议行为时，请先补充该夹具，再同步更新三语言实现与测试。


---

## 10. 非 chat endpoint：通用 `callEndpoint`

非 chat family 没有统一的请求/响应类型（embeddings 返回向量、TTS 返回音频字节、STT 是
multipart 上传、图片/视频生成各有自己的 JSON），所以 routerplus **不再等待/不提供 family
适配器**。它提供一层很薄的通用发送接口：复用 `resolveConnection` 已经算好的 URL、认证头、
端点请求头与 `api_key`，由调用方给该 family 自己的载荷，库返回原始响应。

- 成功和非 2xx 都会返回 `EndpointResponse`（检查 `ok` / `status`）；网络错误抛/返回 `HTTP_ERROR`。
- `Connection.headers` 带的是 chat 用的 `content-type: application/json`，通用调用会先去掉它；
  `json` 会自动设置 JSON content-type，`body` / `headers` 可传任意 multipart 或二进制数据。
- 只发送一次请求，不做重试、轮询、任务状态管理（异步视频/3D 任务等由应用自己轮询）。
- 返回 `bytes` 可处理音频/图片等二进制响应；`text()` 解码 UTF-8；`json()` 解析 JSON。
- WebSocket 端点没有通用实现：用 `resolveConnection` 得到 `Connection.url`（`wss://`）和
  `Connection.headers` 后交给应用自己的 WebSocket 客户端。

**TypeScript**

```ts
import { callEndpoint, resolveConnectionFromConfig } from 'routerplus';

const conn = resolveConnectionFromConfig({
  provider: 'openai', api_key: 'sk-...', endpoint: 'embeddings',
});
const res = await callEndpoint(conn, { json: { model: 'text-embedding-3-small', input: 'hello' } });
if (!res.ok) throw new Error(`HTTP ${res.status}`);
const data = res.json() as { data: Array<{ embedding: number[] }> };

// 音频：原始二进制请求体 + 自定义 content-type，返回 bytes
const tts = resolveConnectionFromConfig({
  provider: 'openai', api_key: 'sk-...', endpoint: 'text_to_speech',
  model: 'gpt-4o-mini-tts',
});
const audio = await callEndpoint(tts, {
  json: { model: tts.model, input: '你好', voice: 'alloy' },
});
// audio.bytes 是 MP3 字节（可交给 Buffer.from / Blob / 写文件）
```

**Python**

```python
from routerplus import call_endpoint, resolve_connection_from_config

conn = resolve_connection_from_config(
    {"provider": "openai", "api_key": "sk-...", "endpoint": "embeddings"}
)
res = call_endpoint(conn, json={"model": "text-embedding-3-small", "input": "hello"})
if not res.ok:
    raise RuntimeError(f"HTTP {res.status}")
data = res.json()

# multipart / 二进制：自己组装 body 字节并设 Content-Type（例如 STT 的 multipart）
# res = call_endpoint(conn, body=multipart_bytes, headers={"Content-Type": "multipart/form-data; boundary=..."})
```

**Rust**

```rust
use serde_json::json;
use routerplus::{call_endpoint, parse_connection_config, resolve_connection_from_config, EndpointRequest};

let config = parse_connection_config(r#"{"provider":"openai","api_key":"sk-...","endpoint":"embeddings"}"#)?;
let conn = resolve_connection_from_config(&config)?;
let res = call_endpoint(&conn, &EndpointRequest::post().with_json(&json!({
    "model": "text-embedding-3-small", "input": "hello"
})))?;
if !res.ok() { return Err(routerplus::ModelConfigError::http_error(format!("HTTP {}", res.status))); }
let data = res.json()?;
```

`call_endpoint` 需要默认的 `http` feature；关闭后仍可用 `prepare_endpoint_request`（只组装
`EndpointHttpRequest`）与 `call_endpoint_with`（注入传输层）。`EndpointRequest` 提供
`with_json` / `with_body` / `with_text` / `with_header` / `with_query` 等构造器。

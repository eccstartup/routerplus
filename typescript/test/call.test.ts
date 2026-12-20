import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  ModelConfigError,
  callModel,
  callModelFromConfig,
  callSystemOne,
  callSystemOneFromConfig,
  chatResponseToJson,
  createChatStreamDecoder,
  parseChatRequest,
  parseChatResponse,
  prepareChatRequest,
  resolveConnectionFromConfig,
  streamEventToJson,
  streamModel,
  streamModelFromConfig,
} from '../src/index.js';
import type {
  ChatRequest,
  ChatResponse,
  HttpRequest,
  HttpResponse,
  HttpTransport,
  StreamEvent,
} from '../src/index.js';

// The fixture is a loose JSON document shared with the Python and Rust suites.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

interface PrepareCase {
  name: string;
  config: Json;
  request: Json;
  stream: boolean;
  expected: {
    url: string;
    headers: Record<string, string>;
    body: Json;
    upstream_stream: boolean;
    api_style: string;
    model: string;
  };
}

interface ResponseCase {
  name: string;
  config: Json;
  body: Json;
  expected: Json;
}

interface StreamCase {
  name: string;
  config: Json;
  chunks?: string[];
  chunks_hex?: string[];
  expected_events: Json[];
}

interface SystemOneCase {
  name: string;
  config: Json;
  body: Json;
  status: number;
  response_body: Json;
  expected?: {
    url: string;
    headers: Record<string, string>;
    body: Json;
    result: Json;
  };
}

interface SystemOneErrorCase {
  name: string;
  config: Json;
  body: Json;
  status: number;
  response_body: Json;
  expected_code: string;
}

interface CallFixture {
  schema_version: number;
  requests: Record<string, Json>;
  prepare: PrepareCase[];
  responses: ResponseCase[];
  streams: StreamCase[];
  systemone: SystemOneCase[];
  systemone_errors: SystemOneErrorCase[];
}

const fixturePath = fileURLToPath(new URL('../../../testdata/call-cases.json', import.meta.url));
const fixture = JSON.parse(readFileSync(fixturePath, 'utf8')) as CallFixture;

function lowerKeys(headers: Record<string, string>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [key, value] of Object.entries(headers)) out[key.toLowerCase()] = value;
  return out;
}

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i += 1) {
    out[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function bodyText(body: Json): string {
  return typeof body === 'string' ? body : JSON.stringify(body);
}

function jsonResponse(status: number, body: Json): HttpResponse {
  const text = bodyText(body);
  return {
    status,
    headers: { 'content-type': 'application/json' },
    text: async () => text,
  };
}

async function* iterateChunks(chunks: Array<string | Uint8Array>): AsyncGenerator<string | Uint8Array, void, void> {
  for (const chunk of chunks) yield chunk;
}

function chunkedResponse(status: number, chunks: Array<string | Uint8Array>): HttpResponse {
  return {
    status,
    headers: { 'content-type': 'text/event-stream' },
    text: async () => {
      const decoder = new TextDecoder('utf-8');
      let text = '';
      for (const chunk of chunks) text += typeof chunk === 'string' ? chunk : decoder.decode(chunk);
      return text;
    },
    body: iterateChunks(chunks),
  };
}

function capturingTransport(
  response: HttpResponse | (() => HttpResponse),
  requests: HttpRequest[],
): HttpTransport {
  return async (request) => {
    requests.push(request);
    return typeof response === 'function' ? response() : response;
  };
}

function collectDecoderEvents(
  config: Json,
  chunks: Array<string | Uint8Array>,
): Record<string, unknown>[] {
  const connection = resolveConnectionFromConfig(config);
  const decoder = createChatStreamDecoder(connection);
  const events: StreamEvent[] = [];
  for (const chunk of chunks) events.push(...decoder.push(chunk));
  events.push(...decoder.finish());
  return events.map(streamEventToJson);
}

// ---------------------------------------------------------------------------
// Fixture: request preparation
// ---------------------------------------------------------------------------

for (const testCase of fixture.prepare) {
  test(`prepare fixture: ${testCase.name}`, () => {
    const connection = resolveConnectionFromConfig(testCase.config);
    const request = parseChatRequest(testCase.request);
    const prepared = prepareChatRequest(connection, request, { stream: testCase.stream });
    assert.equal(prepared.method, 'POST');
    assert.equal(prepared.url, testCase.expected.url);
    assert.deepEqual(lowerKeys(prepared.headers), lowerKeys(testCase.expected.headers));
    assert.deepEqual(JSON.parse(prepared.body), testCase.expected.body);
    assert.deepEqual(prepared.bodyJson, testCase.expected.body);
    assert.equal(prepared.upstreamStream, testCase.expected.upstream_stream);
    assert.equal(prepared.apiStyle, testCase.expected.api_style);
    assert.equal(prepared.model, testCase.expected.model);
  });
}

// ---------------------------------------------------------------------------
// Fixture: non-streaming responses
// ---------------------------------------------------------------------------

for (const testCase of fixture.responses) {
  test(`response fixture: ${testCase.name}`, () => {
    const connection = resolveConnectionFromConfig(testCase.config);
    const response = parseChatResponse(connection, testCase.body);
    const json = chatResponseToJson(response);
    assert.deepEqual(json.raw, testCase.body);
    const { raw: _raw, ...rest } = json;
    assert.deepEqual(rest, testCase.expected);
  });
}

test('response fixture: parsing from a JSON string yields the same result', () => {
  for (const testCase of fixture.responses) {
    const connection = resolveConnectionFromConfig(testCase.config);
    const fromObject = chatResponseToJson(parseChatResponse(connection, testCase.body));
    const fromString = chatResponseToJson(
      parseChatResponse(connection, JSON.stringify(testCase.body)),
    );
    assert.deepEqual(fromString, fromObject, testCase.name);
  }
});

// ---------------------------------------------------------------------------
// Fixture: streaming
// ---------------------------------------------------------------------------

function fixtureChunks(testCase: StreamCase): Array<string | Uint8Array> {
  if (testCase.chunks_hex) return testCase.chunks_hex.map(hexToBytes);
  return testCase.chunks ?? [];
}

for (const testCase of fixture.streams) {
  test(`stream fixture: ${testCase.name}`, () => {
    const events = collectDecoderEvents(testCase.config, fixtureChunks(testCase));
    assert.deepEqual(events, testCase.expected_events);
  });

  test(`stream fixture byte-by-byte: ${testCase.name}`, () => {
    const connection = resolveConnectionFromConfig(testCase.config);
    const decoder = createChatStreamDecoder(connection);
    const events: StreamEvent[] = [];
    const all = fixtureChunks(testCase);
    if (all.length > 0 && typeof all[0] === 'string') {
      const bytes = new TextEncoder().encode(all.join(''));
      for (let i = 0; i < bytes.length; i += 1) {
        events.push(...decoder.push(bytes.slice(i, i + 1)));
      }
    } else {
      for (const chunk of all) {
        const bytes = chunk as Uint8Array;
        for (let i = 0; i < bytes.length; i += 1) {
          events.push(...decoder.push(bytes.slice(i, i + 1)));
        }
      }
    }
    events.push(...decoder.finish());
    assert.deepEqual(events.map(streamEventToJson), testCase.expected_events);
  });
}

// ---------------------------------------------------------------------------
// Fixture: System One
// ---------------------------------------------------------------------------

for (const testCase of fixture.systemone) {
  test(`systemone fixture: ${testCase.name}`, async () => {
    const connection = resolveConnectionFromConfig(testCase.config);
    const requests: HttpRequest[] = [];
    const transport = capturingTransport(jsonResponse(testCase.status, testCase.response_body), requests);
    const result = await callSystemOne(connection, testCase.body, { transport });
    assert.equal(requests.length, 1);
    const sent = requests[0] as HttpRequest;
    assert.equal(sent.method, 'POST');
    assert.equal(sent.url, testCase.expected?.url);
    assert.deepEqual(lowerKeys(sent.headers), lowerKeys(testCase.expected?.headers ?? {}));
    assert.deepEqual(JSON.parse(sent.body), testCase.expected?.body);
    assert.deepEqual(result, testCase.expected?.result);
  });
}

for (const testCase of fixture.systemone_errors) {
  test(`systemone error fixture: ${testCase.name}`, async () => {
    const connection = resolveConnectionFromConfig(testCase.config);
    const requests: HttpRequest[] = [];
    const transport = capturingTransport(jsonResponse(testCase.status, testCase.response_body), requests);
    await assert.rejects(
      () => callSystemOne(connection, testCase.body, { transport }),
      (error: unknown) => {
        assert.ok(error instanceof ModelConfigError);
        assert.equal(error.code, testCase.expected_code);
        return true;
      },
    );
  });
}

// ---------------------------------------------------------------------------
// High-level calls with injected transports
// ---------------------------------------------------------------------------

test('callModel returns canonical JSON response and sends the prepared request', async () => {
  const responseCase = fixture.responses[0] as ResponseCase;
  const connection = resolveConnectionFromConfig(responseCase.config);
  const request: ChatRequest = parseChatRequest(fixture.requests.basic);
  const expected = prepareChatRequest(connection, request, { stream: false });
  const requests: HttpRequest[] = [];
  const transport = capturingTransport(jsonResponse(200, responseCase.body), requests);
  const response = await callModel(connection, request, { transport });
  assert.equal(requests.length, 1);
  assert.equal(requests[0]?.url, expected.url);
  assert.deepEqual(requests[0]?.headers, expected.headers);
  assert.equal(requests[0]?.body, expected.body);
  const json = chatResponseToJson(response);
  assert.deepEqual(json.raw, responseCase.body);
  const { raw: _raw, ...rest } = json;
  assert.deepEqual(rest, responseCase.expected);
});

test('callModel consumes forced upstream streams (codex, gemini, interactions, kiro)', async () => {
  const streamByName = new Map(fixture.streams.map((item) => [item.name, item]));
  const pairs: Array<[string, string, string]> = [
    ['openai_codex_basic', 'openai_responses_sse', 'openai_responses'],
    ['google_ai_studio_basic', 'gemini_sse', 'gemini_generate_content'],
    ['google_gemini_interactions_basic', 'gemini_interactions_sse', 'gemini_interactions'],
    ['kiro_basic', 'kiro_eventstream', 'kiro_codewhisperer'],
  ];
  for (const [prepareName, streamName, apiStyle] of pairs) {
    const prepareCase = fixture.prepare.find((item) => item.name === prepareName) as PrepareCase;
    const streamCase = streamByName.get(streamName) as StreamCase;
    const connection = resolveConnectionFromConfig(prepareCase.config);
    const request = parseChatRequest(prepareCase.request);
    const prepared = prepareChatRequest(connection, request, { stream: false });
    assert.equal(prepared.upstreamStream, true, prepareName);
    assert.equal(prepared.apiStyle, apiStyle);
    const requests: HttpRequest[] = [];
    const transport = capturingTransport(chunkedResponse(200, fixtureChunks(streamCase)), requests);
    const response = await callModel(connection, request, { transport });
    assert.equal(response.raw, null, prepareName);
    const decoder = createChatStreamDecoder(connection, prepared.model);
    const expectedEvents: StreamEvent[] = [];
    for (const chunk of fixtureChunks(streamCase)) expectedEvents.push(...decoder.push(chunk));
    expectedEvents.push(...decoder.finish());
    const doneEvent = expectedEvents[expectedEvents.length - 1];
    assert.equal(doneEvent?.type, 'done');
    if (doneEvent?.type === 'done') {
      assert.deepEqual(chatResponseToJson(response), streamEventToJson(doneEvent).response);
    }
  }
});

test('streamModel yields the same events as the streaming decoder', async () => {
  for (const streamCase of fixture.streams) {
    const connection = resolveConnectionFromConfig(streamCase.config);
    const request: ChatRequest = parseChatRequest(fixture.requests.basic);
    const requests: HttpRequest[] = [];
    const transport = capturingTransport(
      chunkedResponse(200, fixtureChunks(streamCase)),
      requests,
    );
    const events: StreamEvent[] = [];
    for await (const event of streamModel(connection, request, { transport })) {
      events.push(event);
    }
    assert.equal(requests.length, 1, streamCase.name);
    assert.deepEqual(
      events.map(streamEventToJson),
      streamCase.expected_events,
      streamCase.name,
    );
  }
});

test('streamModel sends stream=true and emits events from upstream chunks', async () => {
  const streamCase = fixture.streams[0] as StreamCase;
  const connection = resolveConnectionFromConfig(streamCase.config);
  const request = parseChatRequest(fixture.requests.basic);
  const prepared = prepareChatRequest(connection, request, { stream: true });
  const requests: HttpRequest[] = [];
  const transport = capturingTransport(chunkedResponse(200, fixtureChunks(streamCase)), requests);
  const events: StreamEvent[] = [];
  for await (const event of streamModel(connection, request, { transport })) {
    events.push(event);
  }
  assert.equal(requests[0]?.body, prepared.body);
  assert.equal(lowerKeys(requests[0]?.headers ?? {}).accept, 'text/event-stream');
  assert.deepEqual(events.map(streamEventToJson), streamCase.expected_events);
});

test('non-2xx responses raise HTTP_ERROR with upstream detail', async () => {
  const connection = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
    model: 'claude-sonnet-4-5',
  });
  const request = parseChatRequest(fixture.requests.basic);
  const errorBody = { type: 'error', error: { type: 'invalid_request_error', message: 'Bad things' } };
  const transport = capturingTransport(jsonResponse(400, errorBody), []);
  await assert.rejects(
    () => callModel(connection, request, { transport }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'HTTP_ERROR');
      assert.match(error.message, /HTTP 400/);
      assert.match(error.message, /Bad things/);
      return true;
    },
  );
  await assert.rejects(
    async () => {
      for await (const _event of streamModel(connection, request, { transport })) {
        // nothing
      }
    },
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'HTTP_ERROR');
      return true;
    },
  );
});

test('transport failures and invalid JSON responses map to stable error codes', async () => {
  const connection = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
    model: 'claude-sonnet-4-5',
  });
  const request = parseChatRequest(fixture.requests.basic);
  const failingTransport: HttpTransport = async () => {
    throw new Error('connection reset');
  };
  await assert.rejects(
    () => callModel(connection, request, { transport: failingTransport }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'HTTP_ERROR');
      assert.match(error.message, /connection reset/);
      return true;
    },
  );
  const badJson = capturingTransport(jsonResponse(200, '{not json'), []);
  await assert.rejects(
    () => callModel(connection, request, { transport: badJson }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_RESPONSE');
      return true;
    },
  );
  assert.throws(
    () => parseChatResponse(connection, 'not json'),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_RESPONSE');
      return true;
    },
  );
});

// ---------------------------------------------------------------------------
// Validation and error handling
// ---------------------------------------------------------------------------

test('missing model, invalid requests, and style mismatches raise stable codes', async () => {
  const connection = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
  });
  assert.equal(connection.model, null);
  const request = parseChatRequest(fixture.requests.basic);
  assert.throws(
    () => prepareChatRequest(connection, request),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'MISSING_MODEL');
      return true;
    },
  );
  assert.throws(
    () => parseChatRequest('{"messages": []}'),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  assert.throws(
    () => parseChatRequest({ messages: [{ role: 'user', content: [{ type: 'nope' }] }] }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  assert.throws(
    () => parseChatRequest({ messages: [{ role: 'user', content: 'hi' }], tool_choice: 'sometimes' }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  const withModel = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
    model: 'claude-sonnet-4-5',
  });
  assert.throws(
    () =>
      prepareChatRequest(withModel, {
        messages: [{ role: 'user', content: [{ type: 'text', text: 3 }] }],
      } as unknown as ChatRequest),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  const systemOne = resolveConnectionFromConfig({
    provider: 'typesafe',
    api_key: 'ts-key',
    model: 'jev-latest',
  });
  assert.throws(
    () => prepareChatRequest(systemOne, fixture.requests.basic as ChatRequest),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'UNSUPPORTED_API_STYLE');
      return true;
    },
  );
  assert.throws(
    () => createChatStreamDecoder(systemOne),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'UNSUPPORTED_API_STYLE');
      return true;
    },
  );
  await assert.rejects(
    () => callSystemOne(withModel, { model: 'claude-sonnet-4-5', query: 'x' }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'UNSUPPORTED_API_STYLE');
      return true;
    },
  );
});

test('native request validation rejects malformed values', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
    model: 'claude-sonnet-4-5',
  });
  assert.throws(
    () => prepareChatRequest(connection, { messages: [] }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  assert.throws(
    () =>
      prepareChatRequest(connection, {
        messages: [{ role: 'user', content: 'hi' }],
        maxTokens: 0,
      }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
});

test('systemone request validation covers bad bodies and model selection', async () => {
  const connection = resolveConnectionFromConfig({
    provider: 'typesafe',
    api_key: 'ts-key',
    model: 'jev-latest',
  });
  await assert.rejects(
    () => callSystemOne(connection, 'not-json'),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  await assert.rejects(
    () => callSystemOne(connection, []),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  await assert.rejects(
    () => callSystemOne(connection, { model: 5 }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  const requests: HttpRequest[] = [];
  const transport = capturingTransport(jsonResponse(200, { ok: true }), requests);
  const result = await callSystemOne(connection, JSON.stringify({ query: 'hello' }), { transport });
  assert.deepEqual(result, { ok: true });
  assert.deepEqual(JSON.parse(requests[0]?.body ?? '{}'), {
    query: 'hello',
    model: 'jev-latest',
  });
  // A systemone connection without a model cannot infer one from the config.
  const noModel = resolveConnectionFromConfig({
    provider: 'typesafe',
    api_key: 'ts-key',
  });
  await assert.rejects(
    () => callSystemOne(noModel, { query: 'hello' }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'MISSING_MODEL');
      return true;
    },
  );
  const fromBody = await callSystemOne(
    noModel,
    { model: 'jev-latest', query: 'hello' },
    { transport },
  );
  assert.deepEqual(fromBody, { ok: true });
});

// ---------------------------------------------------------------------------
// Protocol edge cases
// ---------------------------------------------------------------------------

test('chat completions: Cloudflare host uses empty string content instead of null', () => {
  const cloudflare = resolveConnectionFromConfig({
    provider: 'cloudflare',
    api_key: 'cf-key',
    model: '@cf/meta/llama-3.1-8b-instruct',
    params: { account_id: '0123456789abcdef0123456789abcdef' },
  });
  const request: ChatRequest = {
    messages: [
      { role: 'user', content: 'Weather?' },
      {
        role: 'assistant',
        content: [{ type: 'tool_use', id: 'toolu_1', name: 'get_weather', input: { city: 'Paris' } }],
      },
    ],
  };
  const cloudflarePrepared = prepareChatRequest(cloudflare, request);
  const cloudflareMessages = cloudflarePrepared.bodyJson.messages as Json[];
  assert.equal(cloudflareMessages[1].role, 'assistant');
  assert.equal(cloudflareMessages[1].content, '');
  const nonCloudflare = {
    ...cloudflare,
    endpoint: {
      ...cloudflare.endpoint,
      baseUrl: 'https://example.com',
    },
  };
  const otherPrepared = prepareChatRequest(nonCloudflare, request);
  const otherMessages = otherPrepared.bodyJson.messages as Json[];
  assert.equal(otherMessages[1].role, 'assistant');
  assert.equal(otherMessages[1].content, null);
});

test('chat completions: reasoning_content obeys exposeReasoning', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'cloudflare',
    api_key: 'cf-key',
    model: '@cf/meta/llama-3.1-8b-instruct',
    params: { account_id: '0123456789abcdef0123456789abcdef' },
  });
  const body = {
    id: 'chatcmpl-x',
    model: '@cf/meta/llama-3.1-8b-instruct',
    choices: [
      {
        index: 0,
        message: {
          role: 'assistant',
          content: 'Answer',
          reasoning_content: 'Hidden thoughts',
          tool_calls: [
            {
              id: 'call_1',
              type: 'function',
              function: { name: 'get_weather', arguments: '{"city":"Paris"}' },
            },
          ],
        },
        finish_reason: 'tool_calls',
      },
    ],
    usage: { prompt_tokens: 3, completion_tokens: 4, total_tokens: 7 },
  };
  const hidden = chatResponseToJson(parseChatResponse(connection, body));
  assert.deepEqual(hidden.content, [
    { type: 'text', text: 'Answer' },
    { type: 'tool_use', id: 'call_1', name: 'get_weather', input: { city: 'Paris' } },
  ]);
  assert.equal(hidden.stop_reason, 'tool_use');
  const exposedConnection = { ...connection, exposeReasoning: true };
  const exposed = chatResponseToJson(parseChatResponse(exposedConnection, body));
  assert.deepEqual(exposed.content, [
    { type: 'thinking', thinking: 'Hidden thoughts' },
    { type: 'text', text: 'Answer' },
    { type: 'tool_use', id: 'call_1', name: 'get_weather', input: { city: 'Paris' } },
  ]);
});

test('chat completions: tool_choice variants and reasoning_effort defaults', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'openai',
    api_key: 'sk-openai-test',
    model: 'gpt-5.1',
  });
  // OpenAI's default endpoint uses Responses; build a chat-style connection by
  // resolving Cloudflare and overriding the default reasoning effort.
  const chatConnection = {
    ...resolveConnectionFromConfig({
      provider: 'cloudflare',
      api_key: 'cf-key',
      model: '@cf/meta/llama-3.1-8b-instruct',
      params: { account_id: '0123456789abcdef0123456789abcdef' },
    }),
    defaultReasoningEffort: 'low' as const,
  };
  const request: ChatRequest = {
    messages: [{ role: 'user', content: 'Hi' }],
    tools: [{ name: 'ping' }],
    toolChoice: { type: 'tool', name: 'ping' },
  };
  const prepared = prepareChatRequest(chatConnection, request);
  const body = prepared.bodyJson as Json;
  assert.deepEqual(body.tool_choice, { type: 'function', function: { name: 'ping' } });
  assert.equal(body.reasoning_effort, 'low');
  assert.deepEqual(body.tools, [
    { type: 'function', function: { name: 'ping', parameters: { type: 'object', properties: {} } } },
  ]);
  assert.equal(prepareChatRequest(connection, parseChatRequest(fixture.requests.basic)).apiStyle, 'openai_responses');
  const autoPrepared = prepareChatRequest(chatConnection, {
    messages: [{ role: 'user', content: 'Hi' }],
    toolChoice: 'required',
  });
  assert.equal(autoPrepared.bodyJson.tool_choice, 'required');
});

test('gemini: model override recomputes URL and rejects path-unsafe models', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'google_ai_studio',
    api_key: 'gemini-key',
    model: 'gemini-2.5-flash',
  });
  const request = parseChatRequest(fixture.requests.basic);
  const prepared = prepareChatRequest(connection, { ...request, model: 'gemini-2.0-flash' }, { stream: false });
  assert.equal(
    prepared.url,
    'https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse',
  );
  assert.throws(
    () => prepareChatRequest(connection, { ...request, model: 'bad/model' }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
});

test('gemini: URL-only images are skipped and schema sanitization handles keywords', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'google_ai_studio',
    api_key: 'gemini-key',
    model: 'gemini-2.5-flash',
  });
  const request: ChatRequest = {
    messages: [
      {
        role: 'user',
        content: [
          { type: 'text', text: 'Describe' },
          { type: 'image', url: 'https://example.com/cat.png' },
        ],
      },
    ],
    tools: [
      {
        name: 'pick',
        inputSchema: {
          type: 'object',
          properties: {
            choice: { type: 'string', enum: ['a', 'b'], default: 'a' },
            count: { type: 'integer', exclusiveMinimum: 0, exclusiveMaximum: 10 },
            kind: { const: 'fixed' },
            nested: {
              type: 'object',
              properties: { flag: { type: 'boolean' } },
              additionalProperties: false,
            },
          },
          required: ['choice'],
          additionalProperties: false,
          $schema: 'https://json-schema.org/draft/2020-12/schema',
        },
      },
    ],
    toolChoice: { type: 'tool', name: 'pick' },
  };
  const prepared = prepareChatRequest(connection, request);
  const body = prepared.bodyJson as Json;
  assert.deepEqual(body.contents, [{ role: 'user', parts: [{ text: 'Describe' }] }]);
  const parameters = body.tools[0].functionDeclarations[0].parameters;
  assert.deepEqual(parameters, {
    type: 'object',
    properties: {
      choice: { type: 'string', enum: ['a', 'b'], default: 'a' },
      count: { type: 'integer', minimum: 1, maximum: 9 },
      kind: { enum: ['fixed'] },
      nested: { type: 'object', properties: { flag: { type: 'boolean' } } },
    },
    required: ['choice'],
  });
  assert.deepEqual(body.toolConfig, {
    functionCallingConfig: { mode: 'ANY', allowedFunctionNames: ['pick'] },
  });
});

test('gemini: blocked promptFeedback maps to content_filter', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'google_ai_studio',
    api_key: 'gemini-key',
    model: 'gemini-2.5-flash',
  });
  const response = parseChatResponse(connection, {
    responseId: 'resp_block',
    modelVersion: 'gemini-2.5-flash',
    candidates: [],
    promptFeedback: { blockReason: 'SAFETY' },
  });
  assert.equal(response.stopReason, 'content_filter');
  assert.deepEqual(response.content, []);
});

test('interactions: URL-only images are skipped and tool_choice/stop are ignored', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'google_gemini_interactions',
    api_key: 'gemini-interactions-key',
    model: 'gemini-2.5-flash',
  });
  const request: ChatRequest = {
    messages: [
      {
        role: 'user',
        content: [
          { type: 'text', text: 'Look' },
          { type: 'image', url: 'https://example.com/cat.png' },
        ],
      },
    ],
    stop: ['STOP'],
    toolChoice: 'none',
    tools: [{ name: 'ping', description: 'Ping' }],
  };
  const prepared = prepareChatRequest(connection, request);
  const body = prepared.bodyJson as Json;
  assert.deepEqual(body.input, [
    { type: 'user_input', content: [{ type: 'text', text: 'Look' }] },
  ]);
  assert.equal('stop' in body, false);
  assert.equal('tool_choice' in body, false);
  assert.deepEqual(body.tools, [
    {
      type: 'function',
      name: 'ping',
      description: 'Ping',
      parameters: { type: 'object' },
    },
  ]);
});

test('responses: reasoning visibility, incomplete status, and tool argument parsing', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'openai',
    api_key: 'sk-openai-test',
    model: 'gpt-5.1',
  });
  const body = {
    id: 'resp_x',
    model: 'gpt-5.1',
    status: 'incomplete',
    incomplete_details: { reason: 'content_filter' },
    output: [
      {
        type: 'reasoning',
        summary: [{ type: 'summary_text', text: 'Plan' }],
        encrypted_content: 'enc_x',
      },
      {
        type: 'message',
        role: 'assistant',
        content: [{ type: 'output_text', text: 'Partial' }],
      },
      {
        type: 'function_call',
        call_id: 'call_x',
        name: 'get_weather',
        arguments: '{"city":"Paris"}',
      },
    ],
    usage: {
      input_tokens: 10,
      output_tokens: 5,
      total_tokens: 15,
      input_tokens_details: { cached_tokens: 2 },
      output_tokens_details: { reasoning_tokens: 3 },
    },
  };
  const hiddenConnection = { ...connection, exposeReasoning: false };
  const hidden = chatResponseToJson(parseChatResponse(hiddenConnection, body));
  assert.equal(hidden.stop_reason, 'content_filter');
  assert.deepEqual(hidden.content, [
    { type: 'text', text: 'Partial' },
    { type: 'tool_use', id: 'call_x', name: 'get_weather', input: { city: 'Paris' } },
  ]);
  assert.deepEqual(hidden.usage, {
    input_tokens: 10,
    output_tokens: 5,
    total_tokens: 15,
    cache_read_input_tokens: 2,
    reasoning_tokens: 3,
  });
  const exposedConnection = { ...connection, exposeReasoning: true };
  const exposed = chatResponseToJson(parseChatResponse(exposedConnection, body)) as Json;
  assert.deepEqual(exposed.content[0], {
    type: 'thinking',
    thinking: 'Plan',
    signature: 'enc_x',
  });
  const badArgs = {
    id: 'resp_bad',
    model: 'gpt-5.1',
    status: 'completed',
    output: [{ type: 'function_call', call_id: 'c', name: 'f', arguments: 'not-json' }],
  };
  assert.throws(
    () => parseChatResponse(connection, badArgs),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_RESPONSE');
      return true;
    },
  );
});

test('anthropic: errors and default max_tokens', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'anthropic',
    api_key: 'sk-ant-test',
    model: 'claude-sonnet-4-5',
  });
  const prepared = prepareChatRequest(connection, {
    messages: [{ role: 'user', content: 'Hi' }],
  } as ChatRequest);
  assert.equal(prepared.bodyJson.max_tokens, 1024);
  assert.throws(
    () =>
      parseChatResponse(connection, {
        type: 'error',
        error: { type: 'overloaded_error', message: 'Overloaded' },
      }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'HTTP_ERROR');
      assert.match(error.message, /Overloaded/);
      return true;
    },
  );
});

test('kiro: request validation, image placeholders and stream corruption errors', () => {
  const connection = resolveConnectionFromConfig({
    provider: 'kiro',
    api_key: 'kiro-token',
    model: 'claude-sonnet-4-5',
  });
  assert.throws(
    () =>
      prepareChatRequest(connection, {
        messages: [{ role: 'assistant', content: 'Hello' }],
      } as ChatRequest),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_PARAM');
      return true;
    },
  );
  const prepared = prepareChatRequest(connection, {
    messages: [
      {
        role: 'user',
        content: [
          { type: 'text', text: 'See this' },
          { type: 'image', url: 'https://example.com/cat.png' },
        ],
      },
    ],
  });
  const state = (prepared.bodyJson as Json).conversationState;
  assert.match(state.currentMessage.userInputMessage.content, /\[image: https:\/\/example\.com\/cat\.png\]/);

  const streamCase = fixture.streams.find((item) => item.name === 'kiro_eventstream') as StreamCase;
  const bytes = fixtureChunks(streamCase);
  const corrupted = new Uint8Array((bytes[0] as Uint8Array).length);
  corrupted.set(bytes[0] as Uint8Array);
  corrupted[corrupted.length - 1] = (corrupted[corrupted.length - 1] as number) ^ 0xff;
  assert.throws(
    () => collectDecoderEvents(streamCase.config, [corrupted]),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_RESPONSE');
      return true;
    },
  );
  const firstFrame = bytes[0] as Uint8Array;
  assert.throws(
    () => collectDecoderEvents(streamCase.config, [firstFrame.slice(0, firstFrame.length - 3)]),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'INVALID_RESPONSE');
      return true;
    },
  );
});

test('fromConfig helpers resolve connections and parse snake_case requests', async () => {
  const responseCase = fixture.responses[0] as ResponseCase;
  const requests: HttpRequest[] = [];
  const transport = capturingTransport(jsonResponse(200, responseCase.body), requests);
  const response = await callModelFromConfig(
    responseCase.config,
    fixture.requests.basic,
    { transport },
  );
  const json = chatResponseToJson(response);
  const { raw: _raw, ...rest } = json;
  assert.deepEqual(rest, responseCase.expected);
  assert.equal(requests.length, 1);

  const streamCase = fixture.streams[0] as StreamCase;
  const streamRequests: HttpRequest[] = [];
  const streamTransport = capturingTransport(
    chunkedResponse(200, fixtureChunks(streamCase)),
    streamRequests,
  );
  const events: StreamEvent[] = [];
  for await (const event of streamModelFromConfig(
    streamCase.config,
    fixture.requests.basic,
    { transport: streamTransport },
  )) {
    events.push(event);
  }
  assert.deepEqual(events.map(streamEventToJson), streamCase.expected_events);

  const systemCase = fixture.systemone[0] as SystemOneCase;
  const systemRequests: HttpRequest[] = [];
  const systemTransport = capturingTransport(
    jsonResponse(systemCase.status, systemCase.response_body),
    systemRequests,
  );
  const result = await callSystemOneFromConfig(
    systemCase.config,
    systemCase.body,
    { transport: systemTransport },
  );
  assert.deepEqual(result, systemCase.expected?.result);
});

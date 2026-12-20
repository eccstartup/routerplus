import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ModelConfigError,
  listModels,
  listModelsFromConnection,
  parseModelsResponse,
  resolveConnection,
  type FetchLike,
} from '../src/index.js';

test('parseModelsResponse accepts a parsed object as well as text', () => {
  const models = parseModelsResponse({ data: [{ id: 'm1', display_name: 'Model One' }, { model: 'm2' }] }, 'openai');
  assert.deepEqual(models, [
    { id: 'm1', displayName: 'Model One' },
    { id: 'm2', displayName: null },
  ]);
  assert.throws(
    () => parseModelsResponse('[]', 'openai'),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'INVALID_RESPONSE',
  );
  assert.throws(
    () => parseModelsResponse('{"data": [{}]}', 'openai'),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'INVALID_RESPONSE',
  );
});

test('listModels fetches the resolved discovery URL with the resolved headers', async () => {
  const calls: Array<{ url: string; init?: { method?: string; headers?: Record<string, string> } }> = [];
  const mockFetch: FetchLike = async (url, init) => {
    calls.push({ url, init });
    return {
      ok: true,
      status: 200,
      text: async () => JSON.stringify({ data: [{ id: 'deepseek-chat' }, { id: 'deepseek-reasoner' }] }),
    };
  };
  const models = await listModels({ provider: 'deepseek', apiKey: 'sk-ds' }, mockFetch);
  assert.deepEqual(models, [
    { id: 'deepseek-chat', displayName: null },
    { id: 'deepseek-reasoner', displayName: null },
  ]);
  assert.equal(calls.length, 1);
  assert.equal(calls[0]!.url, 'https://api.deepseek.com/models');
  assert.equal(calls[0]!.init?.method, 'GET');
  const expected = resolveConnection({ provider: 'deepseek', apiKey: 'sk-ds' }).modelDiscovery!;
  assert.deepEqual(calls[0]!.init?.headers, { ...expected.headers });
  assert.equal(calls[0]!.init?.headers?.['content-type'], undefined);
  assert.equal(calls[0]!.init?.headers?.Authorization, 'Bearer sk-ds');
});

test('listModels surfaces HTTP failures as HTTP_ERROR', async () => {
  const mockFetch: FetchLike = async () => ({ ok: false, status: 401, text: async () => 'unauthorized' });
  await assert.rejects(
    () => listModels({ provider: 'openai', apiKey: 'bad' }, mockFetch),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'HTTP_ERROR' && err.message.includes('401'),
  );
});

test('listModels surfaces malformed bodies as INVALID_RESPONSE', async () => {
  const mockFetch: FetchLike = async () => ({ ok: true, status: 200, text: async () => '<html>oops</html>' });
  await assert.rejects(
    () => listModels({ provider: 'openai', apiKey: 'k' }, mockFetch),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'INVALID_RESPONSE',
  );
});

test('listModelsFromConnection rejects when discovery is null without calling fetch', async () => {
  const conn = resolveConnection({ provider: 'baidu', apiKey: 'k' });
  const mockFetch: FetchLike = async () => {
    throw new Error('should not fetch');
  };
  await assert.rejects(
    () => listModelsFromConnection(conn, mockFetch),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'MODEL_DISCOVERY_UNAVAILABLE',
  );
});

test('model discovery target for each built-in provider matches its endpoint type', () => {
  const gemini = resolveConnection({ provider: 'google_ai_studio', apiKey: 'k', model: 'gemini-2.5-flash' });
  assert.equal(gemini.modelDiscovery?.envelope, 'gemini');
  assert.ok(gemini.modelDiscovery?.url.endsWith('/v1beta/models'));

  const openai = resolveConnection({ provider: 'openai', apiKey: 'k' });
  assert.equal(openai.modelDiscovery?.envelope, 'openai');
  assert.ok(openai.modelDiscovery?.url.endsWith('/v1/models'));

  const cloudflare = resolveConnection({
    provider: 'cloudflare',
    apiKey: 'k',
    endpoint: 'gateway',
    params: { account_id: '0123456789abcdef0123456789abcdef', gateway_id: 'my-gw' },
  });
  assert.equal(cloudflare.modelDiscovery?.envelope, 'cloudflare');
  assert.ok(cloudflare.modelDiscovery?.url.includes('/accounts/0123456789abcdef0123456789abcdef/ai/models/search'));
  assert.equal((cloudflare.modelDiscovery?.headers as Record<string, string>)['cf-aig-gateway-id'], 'my-gw');
});

test('resolved connection works with a caller-supplied fetch from globalThis', async () => {
  const original = globalThis.fetch;
  const calls: string[] = [];
  globalThis.fetch = (async (input: string | URL | Request) => {
    calls.push(String(input));
    return new Response(JSON.stringify({ models: [{ name: 'models/gemini-2.5-pro', supportedGenerationMethods: ['generateContent'] }] }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  }) as typeof fetch;
  try {
    const models = await listModels({ provider: 'google_ai_studio', apiKey: 'k' });
    assert.deepEqual(models, [{ id: 'gemini-2.5-pro', displayName: null }]);
    assert.ok(calls[0]?.startsWith('https://generativelanguage.googleapis.com/v1beta/models'));
  } finally {
    globalThis.fetch = original;
  }
});

import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ModelConfigError,
  paramsUsed,
  requireProvider,
  resolveConnection,
  type Provider,
  type ProviderEndpoint,
} from '../src/index.js';

function cloneProvider(id: string): Provider {
  return JSON.parse(JSON.stringify(requireProvider(id))) as Provider;
}

function customProvider(overrides: Partial<Provider>): Provider {
  const base = cloneProvider('anthropic');
  return { ...base, id: 'custom', displayName: base.displayName, ...overrides };
}

test('resolveConnection handles every built-in provider with placeholder params', () => {
  for (const provider of requireProvider('anthropic').id ? [] : []) void provider;
  // Every endpoint of every provider resolves when given dummy params/keys/model.
  for (const id of ['aiberm', 'anthropic', 'cloudflare', 'deepseek', 'google_ai_studio', 'openrouter', 'zhipu']) {
    const provider = requireProvider(id);
    for (const ep of provider.endpoints) {
      const params: Record<string, string> = {};
      for (const p of provider.urlParams) params[p.id] = p.id === 'account_id' ? '0123456789abcdef0123456789abcdef' : 'abc123';
      const conn = resolveConnection({ provider: id, apiKey: 'sk-test', endpoint: ep.id, model: 'test-model', params });
      assert.equal(conn.endpointId, ep.id);
      assert.ok(!conn.url.includes('{'), `${id}/${ep.id} left an unresolved placeholder in ${conn.url}`);
      assert.ok(!Object.values(conn.headers).some((v) => v.includes('{api_key}') || v.includes('{model}')));
      if (conn.modelDiscovery) {
        assert.ok(!conn.modelDiscovery.url.includes('{'), `${id}/${ep.id} discovery url ${conn.modelDiscovery.url}`);
      }
    }
  }
});

test('defaultEndpoint is used when endpoint is omitted and first endpoint when null', () => {
  const conn = resolveConnection({ provider: 'anthropic', apiKey: 'k' });
  assert.equal(conn.endpointId, 'api_paygo');
  const provider = customProvider({ defaultEndpoint: null });
  const conn2 = resolveConnection({ provider, apiKey: 'k' });
  assert.equal(conn2.endpointId, provider.endpoints[0]!.id);
});

test('missing default endpoint in endpoints is reported as ENDPOINT_NOT_FOUND', () => {
  const provider = customProvider({ defaultEndpoint: 'nope' });
  assert.throws(
    () => resolveConnection({ provider, apiKey: 'k' }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'ENDPOINT_NOT_FOUND',
  );
});

test('provider without endpoints is INVALID_PROVIDER', () => {
  const provider = customProvider({ endpoints: [], defaultEndpoint: null });
  assert.throws(
    () => resolveConnection({ provider, apiKey: 'k' }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'INVALID_PROVIDER',
  );
});

test('url params are trimmed, validated, and only used params appear in the connection', () => {
  const accountId = '0123456789abcdef0123456789abcdef';
  const conn = resolveConnection({
    provider: 'cloudflare',
    apiKey: 'k',
    endpoint: 'direct',
    params: { account_id: `  ${accountId}  `, gateway_id: 'unused' },
  });
  assert.equal(conn.url, `https://api.cloudflare.com/client/v4/accounts/${accountId}/ai/v1/chat/completions`);
  assert.deepEqual({ ...conn.params }, { account_id: accountId });
  assert.throws(
    () => resolveConnection({ provider: 'cloudflare', apiKey: 'k', endpoint: 'direct', params: { account_id: 'bad' } }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'INVALID_PARAM',
  );
  assert.throws(
    () => resolveConnection({ provider: 'cloudflare', apiKey: 'k', endpoint: 'direct', params: { account_id: '   ' } }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'MISSING_PARAM',
  );
});

test('{model} is filled and required when present in messagesPath', () => {
  const params = { account_id: '0123456789abcdef0123456789abcdef' };
  const conn = resolveConnection({ provider: 'cloudflare_clef', apiKey: 'k', model: 'clef-flash', params });
  assert.ok(conn.messagesPath.endsWith('/clef-flash'));
  assert.ok(!conn.url.includes('{model}'));
  assert.throws(
    () => resolveConnection({ provider: 'cloudflare_clef', apiKey: 'k', params }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'MISSING_MODEL',
  );
  assert.throws(
    () => resolveConnection({ provider: 'cloudflare_clef', apiKey: 'k', model: '', params }),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'MISSING_MODEL',
  );
});

test('auth header always wins over extraHeaders and provider headers', () => {
  const conn = resolveConnection({
    provider: 'anthropic',
    apiKey: 'secret',
    extraHeaders: { 'X-CUSTOM': '1', 'x-api-key': 'spoofed', 'Content-Type': 'text/plain' },
  });
  assert.equal(conn.headers['x-api-key'], 'secret');
  assert.equal(conn.headers['X-CUSTOM'], '1');
  const contentTypeKeys = Object.keys(conn.headers).filter((k) => k.toLowerCase() === 'content-type');
  assert.deepEqual(contentTypeKeys, ['content-type']);
  assert.equal(conn.headers['content-type'], 'application/json');
  // Model discovery headers omit content-type.
  assert.equal(conn.modelDiscovery?.headers['content-type'], undefined);
  assert.equal(conn.modelDiscovery?.headers['X-CUSTOM'], '1');
  assert.equal(conn.modelDiscovery?.headers['x-api-key'], 'secret');
});

test('endpoint headers override provider required headers case-insensitively', () => {
  const provider = customProvider({
    requiredHeaders: { 'X-Title': 'Base', 'HTTP-Referer': 'https://base.example' },
    auth: { type: 'api_key', headerName: 'x-api-key', headerFormat: 'raw' },
    endpoints: [
      {
        ...cloneProvider('anthropic').endpoints[0]!,
        headers: { 'x-title': 'Endpoint' },
      } as ProviderEndpoint,
    ],
    defaultEndpoint: 'api_paygo',
    urlParams: [],
  });
  const conn = resolveConnection({ provider, apiKey: 'k' });
  const titleKeys = Object.keys(conn.headers).filter((k) => k.toLowerCase() === 'x-title');
  assert.deepEqual(titleKeys, ['x-title']);
  assert.equal(conn.headers['x-title'], 'Endpoint');
  assert.equal(conn.headers['HTTP-Referer'], 'https://base.example');
});

test('headers and params with {api_key} / url params are filled', () => {
  const provider = cloneProvider('cloudflare');
  const conn = resolveConnection({
    provider,
    apiKey: 'k-123',
    endpoint: 'gateway',
    params: { account_id: '0123456789abcdef0123456789abcdef', gateway_id: 'abc123' },
    extraHeaders: { 'x-trace': 'key={api_key}' },
  });
  assert.equal(conn.headers['x-trace'], 'key=k-123');
  assert.equal(conn.headers['cf-aig-authorization'], 'Bearer k-123');
  assert.equal(conn.headers['cf-aig-gateway-id'], 'abc123');
  assert.equal(conn.headers['Authorization'], 'Bearer k-123');
  assert.equal(
    conn.modelDiscovery?.url,
    'https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/models/search?task=Text%20Generation&per_page=100',
  );
});

test('oauth providers never expose generic model discovery', () => {
  for (const id of ['openai_codex', 'kiro']) {
    const provider = requireProvider(id);
    const conn = resolveConnection({ provider: id, apiKey: 'token' });
    assert.equal(conn.modelDiscovery, null, id);
    assert.ok(conn.exampleModels.length > 0, id);
    assert.ok(provider.endpoints.length > 0);
  }
});

test('disabled model discovery yields null but example models remain', () => {
  const provider = cloneProvider('baidu');
  const conn = resolveConnection({ provider, apiKey: 'k' });
  assert.equal(provider.modelDiscovery.enabled, false);
  assert.equal(conn.modelDiscovery, null);
  assert.ok(conn.exampleModels.length > 0);
});

test('connection, headers, params, and exampleModels are frozen', () => {
  const conn = resolveConnection({ provider: 'openai', apiKey: 'k' });
  assert.equal(Object.isFrozen(conn), true);
  assert.equal(Object.isFrozen(conn.headers), true);
  assert.equal(Object.isFrozen(conn.params), true);
  assert.equal(Object.isFrozen(conn.exampleModels), true);
  assert.ok(conn.modelDiscovery);
  assert.equal(Object.isFrozen(conn.modelDiscovery), true);
  assert.equal(Object.isFrozen(conn.modelDiscovery.headers), true);
});

test('endpoint exampleModels override provider-level examples, empty falls back', () => {
  const provider = requireProvider('openrouter');
  for (const ep of provider.endpoints) {
    const conn = resolveConnection({ provider: 'openrouter', apiKey: 'k', endpoint: ep.id });
    const expected = ep.exampleModels.length > 0 ? ep.exampleModels : provider.modelDiscovery.exampleModels;
    assert.deepEqual([...conn.exampleModels], [...expected]);
  }
});

test('paramsUsed ignores params only referenced by other endpoints', () => {
  const provider = requireProvider('cloudflare');
  const direct = provider.endpoints.find((e) => e.id === 'direct')!;
  const gateway = provider.endpoints.find((e) => e.id === 'gateway')!;
  assert.deepEqual(paramsUsed(provider, direct), ['account_id']);
  assert.deepEqual(paramsUsed(provider, gateway), ['account_id', 'gateway_id']);
});

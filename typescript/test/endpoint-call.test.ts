import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ModelConfigError,
  callEndpoint,
  resolveConnectionFromConfig,
  type EndpointFetchLike,
  type EndpointFetchResponseLike,
} from '../src/index.js';

const connection = resolveConnectionFromConfig({
  provider: 'openai',
  api_key: 'sk-test',
  endpoint: 'embeddings',
});

function reply(status: number, body: string, headers: Record<string, string> = {}): EndpointFetchResponseLike {
  const bytes = new TextEncoder().encode(body);
  return { status, ok: status >= 200 && status < 300, headers, arrayBuffer: async () => bytes.buffer };
}

test('callEndpoint sends JSON with the connection URL and auth headers', async () => {
  assert.equal(connection.family, 'embeddings');
  assert.equal(connection.apiStyle, 'openai_embeddings');
  let url = '';
  let init: { method: string; headers: Record<string, string>; body?: unknown } | undefined;
  const fetchImpl: EndpointFetchLike = async (seenUrl, seenInit) => {
    url = seenUrl;
    init = seenInit;
    return reply(200, '{"data":[{"embedding":[0.1]}]}', { 'content-type': 'application/json' });
  };
  const response = await callEndpoint(connection, { json: { model: 'text-embedding-3-small', input: 'hi' } }, { fetch: fetchImpl });
  assert.equal(url, connection.url);
  assert.equal(init?.method, 'POST');
  assert.equal(init?.headers.Authorization, 'Bearer sk-test');
  assert.equal(init?.headers['content-type'], 'application/json');
  assert.equal(init?.body, JSON.stringify({ model: 'text-embedding-3-small', input: 'hi' }));
  assert.equal(response.status, 200);
  assert.equal(response.ok, true);
  assert.deepEqual(JSON.parse(response.text()), { data: [{ embedding: [0.1] }] });
  assert.deepEqual(response.json(), { data: [{ embedding: [0.1] }] });
  assert.ok(response.bytes instanceof Uint8Array);
});

test('callEndpoint sends binary bodies and replaces the chat content-type', async () => {
  let init: { headers: Record<string, string>; body?: unknown } | undefined;
  let url = '';
  const fetchImpl: EndpointFetchLike = async (seenUrl, seenInit) => {
    url = seenUrl;
    init = seenInit;
    return reply(200, 'audio-bytes');
  };
  const audio = new Uint8Array([1, 2, 3]);
  const response = await callEndpoint(connection, { body: audio, headers: { 'Content-Type': 'audio/mpeg' }, query: { alt: 'raw' } }, { fetch: fetchImpl });
  assert.equal(init?.body, audio);
  const contentTypes = Object.keys(init?.headers ?? {}).filter((name) => name.toLowerCase() === 'content-type');
  assert.equal(contentTypes.length, 1);
  assert.equal(init?.headers[contentTypes[0]], 'audio/mpeg');
  assert.equal(response.text(), 'audio-bytes');
  assert.equal(url, connection.url + '?alt=raw');
});

test('callEndpoint returns non-2xx responses and rejects json with body', async () => {
  const fetchImpl: EndpointFetchLike = async () => reply(400, '{"error":"bad"}');
  const response = await callEndpoint(connection, { json: { input: 'x' } }, { fetch: fetchImpl });
  assert.equal(response.ok, false);
  assert.equal(response.status, 400);

  await assert.rejects(
    callEndpoint(connection, { json: { input: 'x' }, body: 'x' }, { fetch: fetchImpl }),
    (error: unknown) => error instanceof ModelConfigError && error.code === 'INVALID_PARAM',
  );
});

test('callEndpoint GET omits the body', async () => {
  let init: { method: string; headers: Record<string, string>; body?: unknown } | undefined;
  const fetchImpl: EndpointFetchLike = async (_url, seenInit) => {
    init = seenInit;
    return reply(200, '{}');
  };
  await callEndpoint(connection, { method: 'GET' }, { fetch: fetchImpl });
  assert.equal(init?.method, 'GET');
  assert.equal('body' in (init ?? {}), false);
});

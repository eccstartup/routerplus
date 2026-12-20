import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { ResolveOptions } from '../src/index.js';
import {
  ModelConfigError,
  listModels,
  parseModelsResponse,
  resolveConnection,
} from '../src/index.js';

interface Fixture {
  connections: Array<{
    name: string;
    options: ResolveOptions;
    expect: Record<string, unknown> & {
      headers: Record<string, string>;
      modelDiscovery:
        | { url: string; headers: Record<string, string>; envelope: string; cacheTtlHours: number; exampleModels: string[] }
        | null;
    };
  }>;
  errors: Array<{ name: string; options: ResolveOptions; code: string }>;
  modelResponses: Array<{
    name: string;
    envelope: 'openai' | 'gemini' | 'cloudflare';
    body: string;
    expect?: Array<{ id: string; displayName: string | null }>;
    errorCode?: string;
  }>;
  modelDiscoveryUnavailable: Array<{ provider: string; endpoint: string | null; apiKey: string }>;
}

const fixture: Fixture = JSON.parse(
  readFileSync(fileURLToPath(new URL('../../../testdata/cases.json', import.meta.url)), 'utf8'),
);

const neverFetch = async (): Promise<never> => {
  throw new Error('fetch must not be called');
};

for (const c of fixture.connections) {
  test(`connection fixture: ${c.name}`, () => {
    const conn = resolveConnection(c.options);
    const e = c.expect;
    assert.equal(conn.providerId, e.providerId);
    assert.equal(conn.endpointId, e.endpointId);
    assert.equal(conn.authType, e.authType);
    assert.equal(conn.apiStyle, e.apiStyle);
    assert.equal(conn.protocol, e.protocol);
    assert.equal(conn.systemoneWire, e.systemoneWire);
    assert.equal(conn.baseUrl, e.baseUrl);
    assert.equal(conn.messagesPath, e.messagesPath);
    assert.equal(conn.url, e.url);
    assert.deepEqual({ ...conn.headers }, e.headers);
    assert.deepEqual([...conn.exampleModels], e.exampleModels);
    assert.equal(conn.exposeReasoning, e.exposeReasoning);
    assert.equal(conn.defaultReasoningEffort, e.defaultReasoningEffort);
    assert.equal(conn.injectMissingThinkingPlaceholder, e.injectMissingThinkingPlaceholder);
    assert.deepEqual([...conn.serverTools], e.serverTools);

    if (e.modelDiscovery === null) {
      assert.equal(conn.modelDiscovery, null);
    } else {
      assert.ok(conn.modelDiscovery, 'expected modelDiscovery target');
      assert.equal(conn.modelDiscovery.url, e.modelDiscovery.url);
      assert.deepEqual({ ...conn.modelDiscovery.headers }, e.modelDiscovery.headers);
      assert.equal(conn.modelDiscovery.envelope, e.modelDiscovery.envelope);
      assert.equal(conn.modelDiscovery.cacheTtlHours, e.modelDiscovery.cacheTtlHours);
      assert.deepEqual([...conn.modelDiscovery.exampleModels], e.modelDiscovery.exampleModels);
    }
  });
}

for (const c of fixture.errors) {
  test(`error fixture: ${c.name}`, () => {
    assert.throws(
      () => resolveConnection(c.options),
      (err: unknown) => {
        assert.ok(err instanceof ModelConfigError);
        assert.equal(err.code, c.code);
        return true;
      },
    );
  });
}

for (const c of fixture.modelResponses) {
  test(`models response fixture: ${c.name}`, () => {
    if (c.errorCode) {
      assert.throws(
        () => parseModelsResponse(c.body, c.envelope),
        (err: unknown) => {
          assert.ok(err instanceof ModelConfigError);
          assert.equal(err.code, c.errorCode);
          return true;
        },
      );
    } else {
      const models = parseModelsResponse(c.body, c.envelope);
      assert.deepEqual(models.map((m) => ({ id: m.id, displayName: m.displayName })), c.expect);
    }
  });
}

for (const c of fixture.modelDiscoveryUnavailable) {
  test(`model discovery unavailable fixture: ${c.provider}`, async () => {
    const options: ResolveOptions = {
      provider: c.provider,
      apiKey: c.apiKey,
      ...(c.endpoint !== null ? { endpoint: c.endpoint } : {}),
    };
    await assert.rejects(
      () => listModels(options, neverFetch),
      (err: unknown) => {
        assert.ok(err instanceof ModelConfigError);
        assert.equal(err.code, 'MODEL_DISCOVERY_UNAVAILABLE');
        return true;
      },
    );
  });
}

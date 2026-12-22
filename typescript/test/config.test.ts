import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { FetchLike } from '../src/index.js';
import {
  ModelConfigError,
  listModelsFromConfig,
  parseConnectionConfig,
  parseProviderCatalog,
  parseProviderConfig,
  providers,
  resolveConnectionFromConfig,
} from '../src/index.js';

// The fixture is intentionally a loose JSON document shared by all three languages.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

interface ConfigFixture {
  providerConfigs: Record<string, Json>;
  providerExpectations: Record<string, Json>;
  providerCatalog: Json;
  connectionConfigs: Array<{ name: string; config: Json; expect: Json }>;
  connectionErrors: Array<{ name: string; config: Json; code: string }>;
  invalidProviderConfigs: Array<{ name: string; config: Json; code: string }>;
  invalidCatalogConfigs: Array<{ name: string; config: Json; code: string }>;
  invalidConnectionConfigs: Array<{ name: string; config: Json; code: string }>;
  invalidProviderJson: string[];
  invalidCatalogJson: string[];
  invalidConnectionJson: string[];
  modelList: {
    config: Json;
    configWithoutModel: Json;
    response: Json;
    expectedUrl: string;
    expectedHeaders: Record<string, string>;
    expectedIds: string[];
  };
}

const fixture: ConfigFixture = JSON.parse(
  readFileSync(fileURLToPath(new URL('../../../testdata/config-cases.json', import.meta.url)), 'utf8'),
);

function expectErrorCode(fn: () => unknown, code: string, label: string): void {
  assert.throws(fn, (err: unknown) => {
    assert.ok(err instanceof ModelConfigError, `${label}: expected ModelConfigError`);
    assert.equal(err.code, code, label);
    return true;
  });
}

function assertConnection(conn: ReturnType<typeof resolveConnectionFromConfig>, e: Json, label: string): void {
  assert.equal(conn.providerId, e.providerId, label);
  assert.equal(conn.endpointId, e.endpointId, label);
  if (e.family !== undefined) assert.equal(conn.family, e.family, label);
  if (e.transport !== undefined) assert.equal(conn.transport, e.transport, label);
  if (e.path !== undefined) assert.equal(conn.path, e.path, label);
  assert.equal(conn.authType, e.authType, label);
  assert.equal(conn.apiStyle, e.apiStyle, label);
  assert.equal(conn.protocol, e.protocol, label);
  assert.equal(conn.systemoneWire, e.systemoneWire, label);
  assert.equal(conn.url, e.url, label);
  assert.deepEqual({ ...conn.headers }, e.headers, label);
  assert.deepEqual([...conn.exampleModels], e.exampleModels, label);
  if (e.modelDiscovery === null) {
    assert.equal(conn.modelDiscovery, null, label);
  } else {
    assert.ok(conn.modelDiscovery, `${label}: expected modelDiscovery`);
    assert.equal(conn.modelDiscovery.url, e.modelDiscovery.url, label);
    assert.deepEqual({ ...conn.modelDiscovery.headers }, e.modelDiscovery.headers, label);
    assert.equal(conn.modelDiscovery.envelope, e.modelDiscovery.envelope, label);
    assert.equal(conn.modelDiscovery.cacheTtlHours, e.modelDiscovery.cacheTtlHours, label);
    assert.deepEqual([...conn.modelDiscovery.exampleModels], e.modelDiscovery.exampleModels, label);
  }
}

test('shared catalog file parses with parseProviderCatalog', () => {
  const raw = readFileSync(
    fileURLToPath(new URL('../../../catalog/providers.json', import.meta.url)),
    'utf8',
  );
  const catalog = parseProviderCatalog(raw);
  assert.equal(catalog.length, 48);
  assert.equal(catalog.reduce((sum, p) => sum + p.endpoints.length, 0), 331);
  assert.equal(catalog[0].id, 'aiberm');
  assert.equal(providers.length, 48);
  assert.deepEqual(
    catalog.map((p) => p.id),
    providers.map((p) => p.id),
  );
  assert.ok(Object.isFrozen(catalog));
  assert.ok(Object.isFrozen(catalog[0]));
});

test('provider config fixture decodes defaults and localized fallbacks', () => {
  for (const [name, raw] of Object.entries(fixture.providerConfigs)) {
    const expected = fixture.providerExpectations[name];
    const parsed = parseProviderConfig(raw);
    const parsedFromString = parseProviderConfig(JSON.stringify(raw));
    assert.deepEqual(parsed, parsedFromString, `provider ${name}: object vs string`);
    assert.deepEqual({ ...parsed.displayName }, expected.displayName, `provider ${name}: display_name`);
    assert.equal(parsed.description === null, expected.description === null, `provider ${name}: description null`);
    if (expected.description !== null) {
      assert.deepEqual({ ...parsed.description }, expected.description, `provider ${name}: description`);
    }
    assert.equal(parsed.compatibility, expected.compatibility, `provider ${name}: compatibility`);
    assert.equal(parsed.category, expected.category, `provider ${name}: category`);
    assert.deepEqual(parsed.auth, expected.auth, `provider ${name}: auth`);
    assert.deepEqual(parsed.modelDiscovery, expected.modelDiscovery, `provider ${name}: modelDiscovery`);
    assert.deepEqual(parsed.balanceDiscovery, expected.balanceDiscovery, `provider ${name}: balanceDiscovery`);
    if (expected.apiKeyUrl !== undefined) {
      assert.equal(parsed.apiKeyUrl, expected.apiKeyUrl, `provider ${name}: apiKeyUrl`);
    }
    if (expected.compatibilityNotes !== undefined) {
      assert.deepEqual({ ...parsed.compatibilityNotes }, expected.compatibilityNotes, `provider ${name}: notes`);
    }
    if (expected.balanceDiscovery !== undefined) {
      assert.deepEqual(parsed.balanceDiscovery, expected.balanceDiscovery, `provider ${name}: balance`);
    }
    if (expected.exposeReasoning !== undefined) {
      assert.equal(parsed.exposeReasoning, expected.exposeReasoning, `provider ${name}: exposeReasoning`);
      assert.equal(
        parsed.defaultReasoningEffort,
        expected.defaultReasoningEffort,
        `provider ${name}: defaultReasoningEffort`,
      );
      assert.equal(
        parsed.injectMissingThinkingPlaceholder,
        expected.injectMissingThinkingPlaceholder,
        `provider ${name}: injectMissingThinkingPlaceholder`,
      );
      assert.deepEqual([...parsed.serverTools], expected.serverTools, `provider ${name}: serverTools`);
      assert.deepEqual([...parsed.forwardHeaders], expected.forwardHeaders, `provider ${name}: forwardHeaders`);
    }
    if (expected.endpointDefaults !== undefined) {
      assert.equal(parsed.endpoints.length, 1, `provider ${name}: endpoints`);
      const endpoint = parsed.endpoints[0];
      const defaults = expected.endpointDefaults;
      assert.deepEqual({ ...endpoint.label }, defaults.label, `provider ${name}: endpoint label`);
      assert.equal(endpoint.protocol, defaults.protocol, `provider ${name}: protocol`);
      assert.equal(endpoint.systemoneWire, defaults.systemoneWire, `provider ${name}: systemoneWire`);
      assert.equal(endpoint.description === null, defaults.description === null, `provider ${name}: endpoint description`);
      assert.deepEqual([...endpoint.exampleModels], defaults.exampleModels, `provider ${name}: endpoint examples`);
      assert.deepEqual({ ...endpoint.headers }, defaults.headers, `provider ${name}: endpoint headers`);
    }
    if (expected.endpoints !== undefined) {
      assert.equal(parsed.endpoints.length, expected.endpoints.length, `provider ${name}: endpoints`);
      expected.endpoints.forEach((ep: Json, index: number) => {
        const actual = parsed.endpoints[index];
        assert.equal(actual.family, ep.family, `provider ${name}: endpoint ${index} family`);
        assert.equal(actual.transport, ep.transport, `provider ${name}: endpoint ${index} transport`);
        assert.equal(actual.path, ep.path, `provider ${name}: endpoint ${index} path`);
        assert.equal(actual.messagesPath, ep.path, `provider ${name}: endpoint ${index} messagesPath alias`);
        assert.equal(actual.protocol, ep.protocol, `provider ${name}: endpoint ${index} protocol`);
        assert.equal(actual.apiStyle, ep.apiStyle, `provider ${name}: endpoint ${index} apiStyle`);
        assert.deepEqual(
          actual.auth === null
            ? null
            : {
                type: actual.auth.type,
                headerName: actual.auth.headerName,
                headerFormat: actual.auth.headerFormat,
              },
          ep.auth,
          `provider ${name}: endpoint ${index} auth`,
        );
        assert.equal(actual.sourceUrl, ep.sourceUrl, `provider ${name}: endpoint ${index} sourceUrl`);
        assert.equal(actual.verifiedAt, ep.verifiedAt, `provider ${name}: endpoint ${index} verifiedAt`);
        assert.deepEqual([...actual.exampleModels], ep.exampleModels, `provider ${name}: endpoint ${index} examples`);
        assert.deepEqual({ ...actual.headers }, ep.headers, `provider ${name}: endpoint ${index} headers`);
      });
    }
    if (expected.urlParams !== undefined) {
      assert.equal(parsed.urlParams.length, expected.urlParams.length, `provider ${name}: urlParams`);
      expected.urlParams.forEach((param: Json, index: number) => {
        const actual = parsed.urlParams[index];
        assert.equal(actual.id, param.id, `provider ${name}: url param id`);
        assert.deepEqual({ ...actual.label }, param.label, `provider ${name}: url param label`);
        assert.deepEqual(
          actual.placeholder === null ? null : { ...actual.placeholder },
          param.placeholder,
          `provider ${name}: url param placeholder`,
        );
        assert.equal(actual.pattern, param.pattern, `provider ${name}: url param pattern`);
      });
    }
  }
});

test('provider catalog fixture parses object form and bare array', () => {
  const fromDoc = parseProviderCatalog(JSON.stringify(fixture.providerCatalog));
  assert.deepEqual(
    fromDoc.map((p) => p.id),
    ['minimal', 'partial'],
  );
  assert.deepEqual({ ...fromDoc[1].displayName }, fixture.providerExpectations.partial.displayName);

  const fromArray = parseProviderCatalog(Object.values(fixture.providerConfigs));
  assert.deepEqual(
    fromArray.map((p) => p.id),
    ['minimal', 'partial', 'acme', 'multifamily'],
  );
  const parseInvalid = (raw: unknown) => () => parseProviderCatalog(raw);
  expectErrorCode(parseInvalid({ schema_version: true, providers: [] }), 'INVALID_PROVIDER', 'bool version');
});

test('invalid provider configs are rejected with INVALID_PROVIDER', () => {
  for (const c of fixture.invalidProviderConfigs) {
    expectErrorCode(() => parseProviderConfig(c.config), c.code, c.name);
    expectErrorCode(() => parseProviderConfig(JSON.stringify(c.config)), c.code, `${c.name} (string)`);
  }
  for (const raw of fixture.invalidProviderJson) {
    expectErrorCode(() => parseProviderConfig(raw), 'INVALID_PROVIDER', `invalid JSON ${raw}`);
  }
});

test('invalid catalog configs are rejected with INVALID_PROVIDER', () => {
  for (const c of fixture.invalidCatalogConfigs) {
    expectErrorCode(() => parseProviderCatalog(c.config), c.code, c.name);
    expectErrorCode(() => parseProviderCatalog(JSON.stringify(c.config)), c.code, `${c.name} (string)`);
  }
  for (const raw of fixture.invalidCatalogJson) {
    expectErrorCode(() => parseProviderCatalog(raw), 'INVALID_PROVIDER', `invalid JSON ${raw}`);
  }
});

test('connection config fixture resolves built-in and inline providers', () => {
  for (const c of fixture.connectionConfigs) {
    assertConnection(resolveConnectionFromConfig(c.config), c.expect, `${c.name} (object)`);
    const fromJson = resolveConnectionFromConfig(JSON.stringify(c.config));
    assertConnection(fromJson, c.expect, `${c.name} (json)`);
    const parsed = parseConnectionConfig(c.config);
    assert.equal(parsed.apiKey, c.config.api_key, `${c.name}: api_key`);
    if (typeof c.config.provider === 'string') {
      assert.equal(parsed.provider, c.config.provider, `${c.name}: provider id`);
    } else {
      assert.equal(typeof parsed.provider, 'object', `${c.name}: inline provider`);
      assert.equal((parsed.provider as { id: string }).id, c.config.provider.id, `${c.name}: inline id`);
    }
    assertConnection(resolveConnectionFromConfig(parsed), c.expect, `${c.name} (parsed)`);
  }
});

test('connection config resolution error codes match the shared fixture', () => {
  for (const c of fixture.connectionErrors) {
    expectErrorCode(
      () => resolveConnectionFromConfig(parseConnectionConfig(c.config)),
      c.code,
      `${c.name} (parsed)`,
    );
    expectErrorCode(
      () => resolveConnectionFromConfig(JSON.stringify(c.config)),
      c.code,
      `${c.name} (json)`,
    );
  }
});

test('invalid connection configs are rejected with INVALID_PROVIDER', () => {
  for (const c of fixture.invalidConnectionConfigs) {
    expectErrorCode(() => parseConnectionConfig(c.config), c.code, c.name);
    expectErrorCode(() => resolveConnectionFromConfig(c.config), c.code, `${c.name} (resolve)`);
  }
  for (const raw of fixture.invalidConnectionJson) {
    expectErrorCode(() => parseConnectionConfig(raw), 'INVALID_PROVIDER', `invalid JSON ${raw}`);
  }
});

test('listModelsFromConfig resolves inline provider and fetches discovery target', async () => {
  const ml = fixture.modelList;
  for (const [label, config] of [
    ['with model', ml.config],
    ['without model', ml.configWithoutModel],
  ] as const) {
    let fetchedUrl = '';
    const fakeFetch: FetchLike = async (url, init) => {
      fetchedUrl = url;
      assert.equal(url, ml.expectedUrl, label);
      assert.deepEqual({ ...(init?.headers ?? {}) }, ml.expectedHeaders, label);
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify(ml.response),
      };
    };
    const models = await listModelsFromConfig(config, fakeFetch);
    assert.equal(fetchedUrl, ml.expectedUrl, label);
    assert.deepEqual(
      models.map((m) => m.id),
      ml.expectedIds,
      label,
    );
  }
});

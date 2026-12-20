import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  ModelConfigError,
  connectionConfigToJson,
  createConnectionConfig,
  parseConnectionConfig,
  parseProviderConfig,
  providerCatalogToJson,
  providerToJson,
  updateConnectionConfig,
  updateProviderConfig,
  type ConnectionConfigInput,
  type ConnectionConfigPatch,
  type Provider,
} from '../src/index.js';
import {
  createConnectionConfigFile,
  createProviderCatalogFile,
  createProviderConfigFile,
  readConnectionConfigFile,
  readProviderCatalogFile,
  readProviderConfigFile,
  removeProviderFromCatalogFile,
  setProviderInCatalogFile,
  updateConnectionConfigFile,
  updateProviderConfigFile,
  updateProviderInCatalogFile,
  writeConnectionConfigFile,
  writeProviderCatalogFile,
  writeProviderConfigFile,
} from '../src/config-file.js';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

interface ConfigFileFixture {
  providerSerialization: Array<{ name: string; input: Json; expected: Json }>;
  providerPatches: Array<{ name: string; base: Json; patch: Json; expected: Json }>;
  providerPatchErrors: Array<{ name: string; base: Json; patch: Json; code: string }>;
  providerCatalogSerialization: Array<{
    name: string;
    providers: Json[];
    source: string | null;
    expected: Json;
  }>;
  connectionSerialization: Array<{ name: string; input: Json; expected: Json }>;
  connectionCreate: Array<{ name: string; input: Json; expected: Json }>;
  connectionPatches: Array<{
    name: string;
    base: Json;
    patch: Json;
    patch_ts: Json;
    expected: Json;
  }>;
  connectionPatchErrors: Array<{
    name: string;
    base: Json;
    patch: Json;
    patch_ts: Json;
    code: string;
  }>;
}

const fixture: ConfigFileFixture = JSON.parse(
  readFileSync(
    fileURLToPath(new URL('../../../testdata/config-file-cases.json', import.meta.url)),
    'utf8',
  ),
);

function expectErrorCode(fn: () => unknown, code: string, label: string): ModelConfigError {
  try {
    fn();
  } catch (error) {
    assert.ok(error instanceof ModelConfigError, `${label}: expected ModelConfigError`);
    assert.equal(error.code, code, label);
    return error;
  }
  assert.fail(`${label}: expected an error`);
}

function withTempDir(run: (dir: string) => void): void {
  const dir = mkdtempSync(join(tmpdir(), 'routerplus-config-'));
  try {
    run(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function minimalRaw(): Json {
  return fixture.providerSerialization[0].input;
}

function minimalCanonical(): Json {
  return fixture.providerSerialization[0].expected;
}

function fullRaw(): Json {
  return fixture.providerSerialization[1].input;
}

test('providerToJson serializes raw, decoded and JSON string inputs canonically', () => {
  for (const item of fixture.providerSerialization) {
    assert.deepEqual(providerToJson(item.input), item.expected, `${item.name}: raw`);
    const decoded = parseProviderConfig(item.input);
    assert.deepEqual(providerToJson(decoded), item.expected, `${item.name}: decoded`);
    assert.deepEqual(
      providerToJson(JSON.stringify(item.input)),
      item.expected,
      `${item.name}: string`,
    );
  }
});

test('providerToJson rejects invalid provider input with INVALID_PROVIDER', () => {
  expectErrorCode(() => providerToJson({ id: 'broken' }), 'INVALID_PROVIDER', 'missing auth');
  expectErrorCode(() => providerToJson('{not json'), 'INVALID_PROVIDER', 'bad json');
});

test('providerCatalogToJson emits schema_version 1 and optionally source', () => {
  for (const item of fixture.providerCatalogSerialization) {
    const options = item.source === null ? {} : { source: item.source };
    assert.deepEqual(
      providerCatalogToJson(item.providers, options),
      item.expected,
      `${item.name}: raw`,
    );
    assert.deepEqual(
      providerCatalogToJson(item.providers.map((p) => parseProviderConfig(p)), options),
      item.expected,
      `${item.name}: decoded`,
    );
  }
  expectErrorCode(
    () => providerCatalogToJson([], { source: 123 as unknown as string }),
    'INVALID_PROVIDER',
    'invalid source',
  );
  expectErrorCode(
    () => providerCatalogToJson('nope' as unknown as unknown[]),
    'INVALID_PROVIDER',
    'providers not array',
  );
});

test('connectionConfigToJson serializes raw, decoded and JSON string inputs canonically', () => {
  for (const item of fixture.connectionSerialization) {
    assert.deepEqual(connectionConfigToJson(item.input), item.expected, `${item.name}: raw`);
    const decoded = parseConnectionConfig(item.input);
    assert.deepEqual(
      connectionConfigToJson(decoded),
      item.expected,
      `${item.name}: decoded`,
    );
    assert.deepEqual(
      connectionConfigToJson(JSON.stringify(item.input)),
      item.expected,
      `${item.name}: string`,
    );
  }
});

test('createConnectionConfig builds validated canonical connection configs', () => {
  for (const item of fixture.connectionCreate) {
    const input: ConnectionConfigInput = {
      provider:
        typeof item.input.provider === 'string'
          ? item.input.provider
          : parseProviderConfig(item.input.provider),
      apiKey: item.input.apiKey,
      ...(item.input.endpoint !== undefined ? { endpoint: item.input.endpoint } : {}),
      ...(item.input.model !== undefined ? { model: item.input.model } : {}),
      ...(item.input.params !== undefined ? { params: item.input.params } : {}),
      ...(item.input.extraHeaders !== undefined
        ? { extraHeaders: item.input.extraHeaders }
        : {}),
    };
    const created = createConnectionConfig(input);
    assert.deepEqual(
      connectionConfigToJson(created),
      item.expected,
      item.name,
    );
    assert.ok(Object.isFrozen(created), `${item.name}: frozen`);
  }

  const withNulls = createConnectionConfig({
    provider: 'deepseek',
    apiKey: 'sk-test',
    endpoint: null,
    model: null,
  });
  assert.deepEqual(connectionConfigToJson(withNulls), {
    provider: 'deepseek',
    api_key: 'sk-test',
  });
  expectErrorCode(
    () => createConnectionConfig({ provider: 42 as unknown as string, apiKey: 'k' }),
    'INVALID_PROVIDER',
    'invalid provider',
  );
  expectErrorCode(
    () => createConnectionConfig({ provider: 'deepseek', apiKey: 7 as unknown as string }),
    'INVALID_PROVIDER',
    'invalid api key',
  );
});

test('updateProviderConfig applies JSON Merge Patch semantics', () => {
  for (const item of fixture.providerPatches) {
    const rawResult = updateProviderConfig(item.base, item.patch);
    assert.deepEqual(providerToJson(rawResult), item.expected, `${item.name}: raw base`);
    const decodedBase = parseProviderConfig(item.base);
    const decodedResult = updateProviderConfig(decodedBase, item.patch);
    assert.deepEqual(providerToJson(decodedResult), item.expected, `${item.name}: decoded base`);
    // Input provider is not mutated.
    assert.deepEqual(providerToJson(decodedBase), expectedCanonicalBase(item.base), item.name);
  }
  for (const item of fixture.providerPatchErrors) {
    expectErrorCode(
      () => updateProviderConfig(item.base, item.patch),
      item.code,
      `provider patch error: ${item.name}`,
    );
  }
});

const canonicalBaseCache = new Map<string, Json>();

function expectedCanonicalBase(base: Json): Json {
  const key = JSON.stringify(base);
  let cached = canonicalBaseCache.get(key);
  if (cached === undefined) {
    cached = providerToJson(base);
    canonicalBaseCache.set(key, cached);
  }
  return cached;
}

test('updateConnectionConfig applies partial patches without mutating input', () => {
  for (const item of fixture.connectionPatches) {
    const patch: ConnectionConfigPatch = mapConnectionPatch(item.patch_ts);
    const result = updateConnectionConfig(item.base, patch);
    assert.deepEqual(connectionConfigToJson(result), item.expected, `${item.name}: raw base`);
    const snapshot = JSON.parse(JSON.stringify(item.base));
    const decodedBase = parseConnectionConfig(item.base);
    const decodedResult = updateConnectionConfig(decodedBase, patch);
    assert.deepEqual(
      connectionConfigToJson(decodedResult),
      item.expected,
      `${item.name}: decoded base`,
    );
    assert.deepEqual(item.base, snapshot, `${item.name}: base not mutated`);
  }
  for (const item of fixture.connectionPatchErrors) {
    expectErrorCode(
      () => updateConnectionConfig(item.base, mapConnectionPatch(item.patch_ts)),
      item.code,
      `connection patch error: ${item.name}`,
    );
  }
});

function mapConnectionPatch(raw: Json): ConnectionConfigPatch {
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) {
    return raw as unknown as ConnectionConfigPatch;
  }
  const patch: Record<string, unknown> = { ...raw };
  if (typeof patch.provider === 'object' && patch.provider !== null) {
    patch.provider = parseProviderConfig(patch.provider);
  }
  return patch as ConnectionConfigPatch;
}

test('connection config file create/read/write/update lifecycle', () => {
  withTempDir((dir) => {
    const path = join(dir, 'nested', 'connection.json');
    const input = fixture.connectionCreate[0].input as ConnectionConfigInput;
    const expected = fixture.connectionCreate[0].expected;
    const created = createConnectionConfigFile(path, {
      ...input,
      provider:
        typeof input.provider === 'string'
          ? input.provider
          : parseProviderConfig(input.provider),
    });
    assert.deepEqual(connectionConfigToJson(created), expected);
    const text = readFileSync(path, 'utf8');
    assert.equal(text, `${JSON.stringify(expected, null, 2)}\n`);
    assert.ok(text.includes('\n  "provider"'));
    assert.deepEqual(connectionConfigToJson(readConnectionConfigFile(path)), expected);

    expectErrorCode(
      () => createConnectionConfigFile(path, input),
      'FILE_EXISTS',
      'create existing file',
    );
    const overwritten = createConnectionConfigFile(
      path,
      { provider: 'deepseek', apiKey: 'sk-overwritten' },
      { overwrite: true, pretty: false },
    );
    assert.deepEqual(connectionConfigToJson(overwritten), {
      provider: 'deepseek',
      api_key: 'sk-overwritten',
    });
    const compact = readFileSync(path, 'utf8');
    assert.equal(compact, JSON.stringify({ provider: 'deepseek', api_key: 'sk-overwritten' }));
    assert.equal(compact.includes('\n'), false);

    const written = writeConnectionConfigFile(path, {
      provider: 'deepseek',
      apiKey: 'sk-written',
      params: { account_id: 'acc' },
      extraHeaders: { 'X-Test': '1' },
    });
    assert.deepEqual(connectionConfigToJson(written), {
      provider: 'deepseek',
      api_key: 'sk-written',
      params: { account_id: 'acc' },
      extra_headers: { 'X-Test': '1' },
    });

    const updated = updateConnectionConfigFile(path, {
      endpoint: 'cn',
      model: 'deepseek-chat',
      params: { account_id: null, region: 'us' },
      extraHeaders: { 'X-New': '2' },
    });
    assert.deepEqual(connectionConfigToJson(updated), {
      provider: 'deepseek',
      api_key: 'sk-written',
      endpoint: 'cn',
      model: 'deepseek-chat',
      params: { region: 'us' },
      extra_headers: { 'X-Test': '1', 'X-New': '2' },
    });
    assert.deepEqual(connectionConfigToJson(readConnectionConfigFile(path)), connectionConfigToJson(updated));

    const cleared = updateConnectionConfigFile(
      path,
      { endpoint: null, model: null, params: null, extraHeaders: null },
      { pretty: false },
    );
    assert.deepEqual(connectionConfigToJson(cleared), {
      provider: 'deepseek',
      api_key: 'sk-written',
    });
    assert.equal(readFileSync(path, 'utf8').includes('\n'), false);

    // Invalid patch does not rewrite the file.
    const beforeInvalid = readFileSync(path, 'utf8');
    expectErrorCode(
      () => updateConnectionConfigFile(path, { endpoint: 5 as unknown as string }),
      'INVALID_PROVIDER',
      'update invalid patch',
    );
    assert.equal(readFileSync(path, 'utf8'), beforeInvalid);
  });
});

test('connection file helpers report IO and JSON errors', () => {
  withTempDir((dir) => {
    const missing = join(dir, 'missing.json');
    expectErrorCode(() => readConnectionConfigFile(missing), 'IO_ERROR', 'missing file');
    const noParent = join(dir, 'no-parent', 'connection.json');
    expectErrorCode(
      () =>
        createConnectionConfigFile(
          noParent,
          { provider: 'deepseek', apiKey: 'sk' },
          { createDirectories: false },
        ),
      'IO_ERROR',
      'missing parent without createDirectories',
    );
    const invalid = join(dir, 'invalid.json');
    writeFileSync(invalid, '{not json', 'utf8');
    expectErrorCode(() => readConnectionConfigFile(invalid), 'INVALID_PROVIDER', 'invalid json');
  });
});

test('provider config file create/read/write/update lifecycle', () => {
  withTempDir((dir) => {
    const path = join(dir, 'providers', 'minimal.json');
    const created = createProviderConfigFile(path, minimalRaw());
    assert.deepEqual(providerToJson(created), minimalCanonical());
    const text = readFileSync(path, 'utf8');
    assert.equal(text, `${JSON.stringify(minimalCanonical(), null, 2)}\n`);
    assert.deepEqual(providerToJson(readProviderConfigFile(path)), minimalCanonical());

    expectErrorCode(
      () => createProviderConfigFile(path, minimalRaw()),
      'FILE_EXISTS',
      'provider file exists',
    );

    const patch = fixture.providerPatches[0].patch;
    const updated = updateProviderConfigFile(path, patch);
    assert.deepEqual(providerToJson(updated), fixture.providerPatches[0].expected);
    assert.deepEqual(
      providerToJson(readProviderConfigFile(path)),
      fixture.providerPatches[0].expected,
    );

    // Unicode is preserved in the file.
    const unicodePath = join(dir, 'providers', 'full.json');
    createProviderConfigFile(unicodePath, fullRaw(), { pretty: false });
    const unicodeText = readFileSync(unicodePath, 'utf8');
    assert.equal(unicodeText.includes('完整'), true);
    assert.equal(unicodeText.includes('\n'), false);
    assert.equal(unicodeText, JSON.stringify(providerToJson(fullRaw())));
    writeProviderConfigFile(unicodePath, minimalRaw());
    assert.deepEqual(providerToJson(readProviderConfigFile(unicodePath)), minimalCanonical());
  });
});

test('provider file writes reject invalid providers before touching disk', () => {
  withTempDir((dir) => {
    const path = join(dir, 'invalid.json');
    expectErrorCode(
      () => createProviderConfigFile(path, { id: 'broken' }),
      'INVALID_PROVIDER',
      'invalid provider',
    );
    assert.throws(() => readFileSync(path));
  });
});

test('provider catalog file create/read/set/update/remove lifecycle', () => {
  withTempDir((dir) => {
    const path = join(dir, 'catalog', 'providers.json');
    const second = { ...minimalRaw(), id: 'minimal_two', display_name: 'Minimal Two' };
    const created = createProviderCatalogFile(path, [minimalRaw(), second], {
      source: 'test/catalog',
    });
    assert.equal(created.length, 2);
    const expectedDoc = providerCatalogToJson([minimalRaw(), second], { source: 'test/catalog' });
    assert.equal(readFileSync(path, 'utf8'), `${JSON.stringify(expectedDoc, null, 2)}\n`);
    assert.deepEqual(
      readProviderCatalogFile(path).map((p) => p.id),
      ['minimal', 'minimal_two'],
    );

    expectErrorCode(
      () => createProviderCatalogFile(path, [minimalRaw()]),
      'FILE_EXISTS',
      'catalog exists',
    );
    writeProviderCatalogFile(path, [minimalRaw()]);
    const withoutSource = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal('source' in withoutSource, false);
    assert.equal(withoutSource.schema_version, 1);

    createProviderCatalogFile(path, [minimalRaw()], {
      source: 'preserved/source',
      overwrite: true,
    });
    const added = setProviderInCatalogFile(path, second);
    assert.deepEqual(
      added.map((p) => p.id),
      ['minimal', 'minimal_two'],
    );
    let doc = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal(doc.source, 'preserved/source');
    assert.equal(doc.schema_version, 1);

    const replaced = { ...second, homepage: 'https://replaced.example' };
    const afterReplace = setProviderInCatalogFile(path, replaced, { pretty: false });
    assert.equal(afterReplace.length, 2);
    assert.equal(
      readFileSync(path, 'utf8').includes('\n'),
      false,
      'compact catalog write has no newline',
    );
    doc = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal(doc.source, 'preserved/source');
    assert.equal(doc.providers[1].homepage, 'https://replaced.example');

    const afterUpdate = updateProviderInCatalogFile(path, 'minimal', {
      homepage: 'https://updated.example',
      description: 'Updated catalog provider',
    });
    assert.equal(afterUpdate[0].homepage, 'https://updated.example');
    doc = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal(doc.source, 'preserved/source');
    assert.equal(doc.providers[0].description.en, 'Updated catalog provider');

    expectErrorCode(
      () => updateProviderInCatalogFile(path, 'missing', { homepage: null }),
      'PROVIDER_NOT_FOUND',
      'update missing provider',
    );
    expectErrorCode(
      () => removeProviderFromCatalogFile(path, 'missing'),
      'PROVIDER_NOT_FOUND',
      'remove missing provider',
    );
    expectErrorCode(
      () => updateProviderInCatalogFile(path, 7 as unknown as string, {}),
      'INVALID_PROVIDER',
      'non-string provider id',
    );
    expectErrorCode(
      () => removeProviderFromCatalogFile(path, 7 as unknown as string),
      'INVALID_PROVIDER',
      'non-string provider id remove',
    );

    const afterRemove = removeProviderFromCatalogFile(path, 'minimal_two');
    assert.deepEqual(
      afterRemove.map((p) => p.id),
      ['minimal'],
    );
    doc = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal(doc.source, 'preserved/source');
    assert.deepEqual(
      doc.providers.map((p: Provider) => p.id),
      ['minimal'],
    );
  });
});

test('catalog helpers accept bare arrays and canonicalize on write', () => {
  withTempDir((dir) => {
    const path = join(dir, 'bare.json');
    writeFileSync(path, JSON.stringify([minimalRaw()]), 'utf8');
    assert.deepEqual(
      readProviderCatalogFile(path).map((p) => p.id),
      ['minimal'],
    );
    const added = setProviderInCatalogFile(path, {
      ...minimalRaw(),
      id: 'minimal_two',
      display_name: 'Minimal Two',
    });
    assert.deepEqual(
      added.map((p) => p.id),
      ['minimal', 'minimal_two'],
    );
    const doc = JSON.parse(readFileSync(path, 'utf8'));
    assert.equal(doc.schema_version, 1);
    assert.equal('source' in doc, false);
    assert.equal(doc.providers.length, 2);

    const invalidPath = join(dir, 'bad.json');
    writeFileSync(invalidPath, '{nope', 'utf8');
    expectErrorCode(
      () => readProviderCatalogFile(invalidPath),
      'INVALID_PROVIDER',
      'invalid catalog json',
    );
    expectErrorCode(
      () => setProviderInCatalogFile(invalidPath, minimalRaw()),
      'INVALID_PROVIDER',
      'invalid catalog json on set',
    );
    expectErrorCode(
      () => readProviderCatalogFile(join(dir, 'absent.json')),
      'IO_ERROR',
      'missing catalog',
    );
  });
});

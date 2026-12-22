import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  chmodSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { FetchLike } from '../src/index.js';
import {
  ModelConfigError,
  connectionCatalogToJson,
  listConnectionCatalogTemplate,
  listModelsFromCatalog,
  parseConnectionCatalog,
  providers,
  resolveConnectionFromCatalog,
} from '../src/index.js';
import {
  createConnectionCatalogFile,
  ensureConnectionCatalogFile,
  readConnectionCatalogFile,
  removeConnectionFromCatalogFile,
  setConnectionInCatalogFile,
  syncConnectionCatalogFileWithTemplate,
  updateConnectionInCatalogFile,
  writeConnectionCatalogFile,
  writeConnectionConfigFile,
} from '../src/config-file.js';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Json = any;

interface ConnectionCatalogFixture {
  catalog: Json;
  canonical: Json;
  serialization: Array<{ name: string; input: Json; expected: Json }>;
  invalid: Array<{ name: string; input: Json; code: string }>;
  invalidJson: string[];
  resolve: Array<{ name: string; id: string; model?: string; catalog?: Json; expect: Json }>;
  resolveErrors: Array<{
    name: string;
    id: string;
    model?: string;
    catalog?: Json;
    code: string;
  }>;
  modelList: {
    id: string;
    response: Json;
    expectedUrl: string;
    expectedHeaders: Record<string, string>;
    expectedIds: string[];
  };
  modelListErrors: Array<{ name: string; id: string; code: string }>;
  template: {
    count: number;
    first: Json;
    last: Json;
    cloudflareIds: string[];
    urlParamProviderTemplates: string[];
  };
}

interface ConfigFileFixture {
  connectionCatalogSerialization: Array<{ name: string; input: Json; expected: Json }>;
  connectionCatalogPatches: Array<{ name: string; base: Json; patch: Json; expected: Json }>;
  connectionCatalogPatchErrors: Array<{
    name: string;
    base: Json;
    patch: Json;
    code: string;
  }>;
}

const fixture: ConnectionCatalogFixture = JSON.parse(
  readFileSync(
    fileURLToPath(new URL('../../../testdata/connection-catalog-cases.json', import.meta.url)),
    'utf8',
  ),
);
const configFileFixture: ConfigFileFixture = JSON.parse(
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
  const dir = mkdtempSync(join(tmpdir(), 'routerplus-catalog-'));
  try {
    run(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function assertConnection(conn: ReturnType<typeof resolveConnectionFromCatalog>, e: Json, label: string): void {
  assert.equal(conn.providerId, e.providerId, label);
  assert.equal(conn.endpointId, e.endpointId, label);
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

function connectionJson(entry: Json): Json {
  return (connectionCatalogToJson([entry]) as { connections: Json[] }).connections[0];
}

test('connection catalog fixture serializes canonically and accepts bare arrays', () => {
  for (const item of fixture.serialization) {
    const parsed = parseConnectionCatalog(item.input);
    assert.deepEqual(connectionCatalogToJson(parsed), item.expected, `${item.name}: parsed`);
    assert.deepEqual(connectionCatalogToJson(item.input), item.expected, `${item.name}: raw`);
    assert.deepEqual(
      connectionCatalogToJson(JSON.stringify(item.input)),
      item.expected,
      `${item.name}: json string`,
    );
    assert.deepEqual(
      parseConnectionCatalog(JSON.stringify(item.input)),
      parsed,
      `${item.name}: parse string matches object`,
    );
    assert.ok(Object.isFrozen(parsed), `${item.name}: array frozen`);
    assert.ok(Object.isFrozen(parsed[0]), `${item.name}: entry frozen`);
  }
  // The fixture catalog itself is accepted too.
  const main = parseConnectionCatalog(fixture.catalog);
  assert.equal(main.length, 4);
  assert.deepEqual(
    main.map((entry) => entry.id),
    ['deepseek-personal', 'deepseek-work', 'acme-inline', 'anthropic-placeholder'],
  );
  assert.equal(main[0].apiKey, 'sk-personal');
  assert.equal(main[0].label, 'DeepSeek · 个人');
  assert.deepEqual({ ...main[0].extraHeaders }, { 'X-Trace': 'personal' });
  assert.equal('model' in main[0], false);
  assert.equal(main[3].apiKey, '');
  assert.deepEqual(main[3].params, {});
  assert.deepEqual(connectionCatalogToJson(main), fixture.canonical);
});

test('connection catalog rejects invalid documents with INVALID_PROVIDER and paths', () => {
  for (const item of fixture.invalid) {
    const fromObject = expectErrorCode(
      () => parseConnectionCatalog(item.input),
      item.code,
      item.name,
    );
    assert.ok(fromObject.message.length > 0, `${item.name}: message`);
    expectErrorCode(
      () => parseConnectionCatalog(JSON.stringify(item.input)),
      item.code,
      `${item.name} (string)`,
    );
  }
  for (const raw of fixture.invalidJson) {
    expectErrorCode(() => parseConnectionCatalog(raw), 'INVALID_PROVIDER', `invalid JSON ${raw}`);
  }
  const duplicate = fixture.invalid.find((item) => item.name === 'duplicate id')!;
  const error = expectErrorCode(
    () => parseConnectionCatalog(duplicate.input),
    'INVALID_PROVIDER',
    'duplicate path',
  );
  assert.match(error.message, /connections\[1\]\.id/);
  const badProvider = fixture.invalid.find(
    (item) => item.name === 'provider must be a string or preset',
  )!;
  assert.match(
    expectErrorCode(
      () => parseConnectionCatalog(badProvider.input),
      'INVALID_PROVIDER',
      'provider path',
    ).message,
    /connections\[0\]\.provider/,
  );
});

test('resolveConnectionFromCatalog picks entries by id and keeps model selection app-owned', () => {
  for (const item of fixture.resolve) {
    const catalog = item.catalog ?? fixture.catalog;
    const conn = resolveConnectionFromCatalog(catalog, item.id, item.model);
    assertConnection(conn, item.expect, item.name);
    const parsed = parseConnectionCatalog(catalog);
    assertConnection(
      resolveConnectionFromCatalog(parsed, item.id, item.model),
      item.expect,
      `${item.name} (parsed)`,
    );
  }
  assert.equal(resolveConnectionFromCatalog(fixture.catalog, 'deepseek-personal').url.endsWith('/messages'), true);
});

test('resolveConnectionFromCatalog reports shared fixture error codes', () => {
  for (const item of fixture.resolveErrors) {
    const catalog = item.catalog ?? fixture.catalog;
    expectErrorCode(
      () => resolveConnectionFromCatalog(catalog, item.id, item.model),
      item.code,
      item.name,
    );
  }
});

test('listModelsFromCatalog resolves one connection and fetches its model list', async () => {
  const ml = fixture.modelList;
  let fetchedUrl = '';
  const fakeFetch: FetchLike = async (url, init) => {
    fetchedUrl = url;
    assert.equal(url, ml.expectedUrl);
    assert.deepEqual({ ...(init?.headers ?? {}) }, ml.expectedHeaders);
    return { ok: true, status: 200, text: async () => JSON.stringify(ml.response) };
  };
  const models = await listModelsFromCatalog(fixture.catalog, ml.id, fakeFetch);
  assert.equal(fetchedUrl, ml.expectedUrl);
  assert.deepEqual(
    models.map((model) => model.id),
    ml.expectedIds,
  );
  for (const item of fixture.modelListErrors) {
    await assert.rejects(
      () =>
        listModelsFromCatalog(fixture.catalog, item.id, async () => {
          throw new Error('fetch must not be called');
        }),
      (error: unknown) => {
        assert.ok(error instanceof ModelConfigError);
        assert.equal(error.code, item.code, item.name);
        return true;
      },
    );
  }
  await assert.rejects(
    () => listModelsFromCatalog(fixture.catalog, 'missing-connection', async () => {
      throw new Error('fetch must not be called');
    }),
    (error: unknown) => {
      assert.ok(error instanceof ModelConfigError);
      assert.equal(error.code, 'PROVIDER_NOT_FOUND');
      return true;
    },
  );
});

test('built-in connection catalog template mirrors the provider catalog', () => {
  const template = listConnectionCatalogTemplate();
  const expectedIds = providers.flatMap((provider) =>
    provider.endpoints.map((endpoint) => `${provider.id}-${endpoint.id}`),
  );
  assert.equal(template.length, fixture.template.count);
  assert.equal(template.length, expectedIds.length);
  assert.deepEqual(
    template.map((entry) => entry.id),
    expectedIds,
  );
  assert.ok(Object.isFrozen(template));
  assert.ok(Object.isFrozen(template[0]));
  assert.deepEqual(connectionCatalogToJson([template[0]]), {
    schema_version: 1,
    connections: [fixture.template.first],
  });
  assert.deepEqual(connectionCatalogToJson([template[template.length - 1]]), {
    schema_version: 1,
    connections: [fixture.template.last],
  });
  for (const entry of template) {
    assert.equal(entry.apiKey, '', `${entry.id}: empty api_key`);
    assert.equal('model' in entry, false, `${entry.id}: no model`);
    assert.deepEqual({ ...entry.params }, {}, `${entry.id}: empty params`);
  }
  for (const id of fixture.template.cloudflareIds) {
    const entry = template.find((item) => item.id === id);
    assert.ok(entry, `template ${id}`);
    assert.deepEqual({ ...entry.params }, {});
  }
  for (const id of fixture.template.urlParamProviderTemplates) {
    assert.ok(template.some((entry) => entry.id === id), `url param template ${id}`);
  }
});

test('connection catalog file lifecycle: create/read/write/set/update/remove', () => {
  withTempDir((dir) => {
    const path = join(dir, 'nested', 'connections.json');
    const item = configFileFixture.connectionCatalogSerialization[0];
    const created = createConnectionCatalogFile(path, item.input);
    assert.deepEqual(connectionCatalogToJson(created), item.expected);
    const text = readFileSync(path, 'utf8');
    assert.equal(text, `${JSON.stringify(item.expected, null, 2)}\n`);
    assert.deepEqual(connectionCatalogToJson(readConnectionCatalogFile(path)), item.expected);
    if (process.platform !== 'win32') {
      assert.equal(statSync(path).mode & 0o777, 0o600, 'new catalog file is 0600');
      chmodSync(path, 0o644);
    }

    expectErrorCode(
      () => createConnectionCatalogFile(path, item.input),
      'FILE_EXISTS',
      'create existing catalog',
    );
    const compact = createConnectionCatalogFile(
      path,
      [{ id: 'compact', provider: 'deepseek', api_key: 'sk' }],
      { overwrite: true, pretty: false },
    );
    assert.equal(compact.length, 1);
    assert.equal(
      readFileSync(path, 'utf8'),
      JSON.stringify({ schema_version: 1, connections: [{ id: 'compact', provider: 'deepseek', api_key: 'sk' }] }),
    );
    if (process.platform !== 'win32') {
      assert.equal(statSync(path).mode & 0o777, 0o600, 'overwrite restores 0600');
    }

    const written = writeConnectionCatalogFile(path, item.input, { pretty: false });
    assert.deepEqual(connectionCatalogToJson(written), item.expected);
    assert.equal(readFileSync(path, 'utf8').includes('\n'), false);

    const added = setConnectionInCatalogFile(path, {
      id: 'added',
      provider: 'deepseek',
      api_key: 'sk-added',
      model: 'ignored',
    });
    assert.deepEqual(
      added.map((entry) => entry.id),
      ['deepseek-personal', 'anthropic', 'added'],
    );
    const replaced = setConnectionInCatalogFile(path, {
      id: 'added',
      label: 'Replaced',
      provider: 'deepseek',
      api_key: 'sk-replaced',
    });
    assert.equal(replaced[2].label, 'Replaced');
    assert.equal(replaced[2].apiKey, 'sk-replaced');
    assert.equal(replaced[2].endpoint, undefined);
  });
});

test('updateConnectionInCatalogFile applies JSON Merge Patch and protects id', () => {
  withTempDir((dir) => {
    const path = join(dir, 'connections.json');
    const bases = configFileFixture.connectionCatalogPatches.map((item) => item.base);
    createConnectionCatalogFile(path, bases);
    for (const item of configFileFixture.connectionCatalogPatches) {
      const updated = updateConnectionInCatalogFile(path, item.base.id, item.patch);
      const actual = updated.find((entry) => entry.id === item.base.id);
      assert.ok(actual, item.name);
      assert.deepEqual(
        connectionJson(actual),
        item.expected,
        item.name,
      );
      const entry = parseConnectionCatalog([item.expected])[0];
      assert.equal('model' in entry, false, `${item.name}: model patch ignored`);
    }
    for (const item of configFileFixture.connectionCatalogPatchErrors) {
      createConnectionCatalogFile(path, [item.base], { overwrite: true });
      const before = readFileSync(path, 'utf8');
      expectErrorCode(
        () => updateConnectionInCatalogFile(path, item.base.id, item.patch),
        item.code,
        item.name,
      );
      assert.equal(readFileSync(path, 'utf8'), before, `${item.name}: file untouched`);
    }
    expectErrorCode(
      () => updateConnectionInCatalogFile(path, 'missing', {}),
      'PROVIDER_NOT_FOUND',
      'update missing connection',
    );
    expectErrorCode(
      () => removeConnectionFromCatalogFile(path, 'missing'),
      'PROVIDER_NOT_FOUND',
      'remove missing connection',
    );
    expectErrorCode(
      () => updateConnectionInCatalogFile(path, 7 as unknown as string, {}),
      'INVALID_PROVIDER',
      'non-string connection id',
    );
    expectErrorCode(
      () => removeConnectionFromCatalogFile(path, 7 as unknown as string),
      'INVALID_PROVIDER',
      'non-string connection id on remove',
    );
    createConnectionCatalogFile(path, bases, { overwrite: true });
    const remaining = removeConnectionFromCatalogFile(path, 'deepseek-personal');
    assert.equal(remaining.some((entry) => entry.id === 'deepseek-personal'), false);
    assert.deepEqual(connectionCatalogToJson(readConnectionCatalogFile(path)), {
      schema_version: 1,
      connections: remaining.map((entry) => connectionJson(entry)),
    });
  });
});

test('connection catalog file helpers report IO and JSON errors and accept bare arrays', () => {
  withTempDir((dir) => {
    const path = join(dir, 'bare.json');
    writeFileSync(path, JSON.stringify([{ id: 'bare', provider: 'deepseek', api_key: 'sk' }]), 'utf8');
    assert.deepEqual(
      readConnectionCatalogFile(path).map((entry) => entry.id),
      ['bare'],
    );
    const missing = join(dir, 'missing.json');
    expectErrorCode(() => readConnectionCatalogFile(missing), 'IO_ERROR', 'missing catalog file');
    const bad = join(dir, 'bad.json');
    writeFileSync(bad, '{nope', 'utf8');
    expectErrorCode(() => readConnectionCatalogFile(bad), 'INVALID_PROVIDER', 'invalid catalog json');
    const noParent = join(dir, 'no-parent', 'catalog.json');
    expectErrorCode(
      () =>
        createConnectionCatalogFile(
          noParent,
          [{ id: 'x', provider: 'deepseek' }],
          { createDirectories: false },
        ),
      'IO_ERROR',
      'missing parent without createDirectories',
    );
  });
});

test('ensure creates from template and sync only appends missing template entries', () => {
  withTempDir((dir) => {
    const path = join(dir, 'config', 'connections.json');
    const ensured = ensureConnectionCatalogFile(path);
    assert.equal(ensured.length, fixture.template.count);
    assert.deepEqual(
      connectionCatalogToJson(ensured),
      connectionCatalogToJson(listConnectionCatalogTemplate()),
    );
    if (process.platform !== 'win32') {
      assert.equal(statSync(path).mode & 0o777, 0o600, 'ensured catalog is 0600');
    }

    // Fill a key, edit a template, delete one template and add a user-owned connection.
    setConnectionInCatalogFile(path, {
      ...connectionJson(ensured[1]),
      id: ensured[1].id,
      api_key: 'sk-filled',
      label: 'My edited label',
    });
    const removedId = 'deepseek-anthropic_endpoint';
    removeConnectionFromCatalogFile(path, removedId);
    setConnectionInCatalogFile(path, {
      id: 'my-custom',
      label: 'Custom',
      provider: 'deepseek',
      api_key: 'sk-custom',
    });

    // ensure must not append missing templates to an existing file.
    const beforeSync = readConnectionCatalogFile(path);
    assert.equal(beforeSync.some((entry) => entry.id === removedId), false);
    assert.equal(ensureConnectionCatalogFile(path).length, beforeSync.length);
    assert.equal(readConnectionCatalogFile(path).some((entry) => entry.id === removedId), false);

    const synced = syncConnectionCatalogFileWithTemplate(path);
    assert.equal(synced.length, beforeSync.length + 1);
    assert.equal(synced.filter((entry) => entry.id === removedId).length, 1);
    const filled = synced.find((entry) => entry.id === ensured[1].id)!;
    assert.equal(filled.apiKey, 'sk-filled');
    assert.equal(filled.label, 'My edited label');
    assert.ok(synced.some((entry) => entry.id === 'my-custom'));
    assert.equal(synced[2].apiKey, '', 'new appended template has empty key');

    const textAfterSync = readFileSync(path, 'utf8');
    const syncedAgain = syncConnectionCatalogFileWithTemplate(path);
    assert.equal(syncedAgain.length, synced.length);
    assert.equal(readFileSync(path, 'utf8'), textAfterSync, 'idempotent sync does not rewrite');

    const partialPath = join(dir, 'partial.json');
    const partial = syncConnectionCatalogFileWithTemplate(partialPath, {
      ids: ['cloudflare-direct', removedId],
    });
    assert.deepEqual(
      partial.map((entry) => entry.id),
      ['cloudflare-direct', removedId],
    );
    expectErrorCode(
      () => syncConnectionCatalogFileWithTemplate(partialPath, { ids: ['not-a-template'] }),
      'INVALID_PROVIDER',
      'unknown template id',
    );
  });
});

test('legacy connection config file writes also use 0600 on POSIX', () => {
  if (process.platform === 'win32') return;
  withTempDir((dir) => {
    const path = join(dir, 'connection.json');
    writeConnectionConfigFile(path, { provider: 'deepseek', apiKey: 'sk-test' });
    assert.equal(statSync(path).mode & 0o777, 0o600);
  });
});

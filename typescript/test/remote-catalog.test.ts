import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ModelConfigError,
  catalogSnapshot,
  getProvider,
  installProviderCatalog,
  providerIds,
  providers,
  refreshProviderCatalog,
  resetProviderCatalog,
  type CatalogFetchLike,
  type CatalogFetchResponseLike,
} from '../src/index.js';

const catalogPath = fileURLToPath(new URL('../../../catalog/providers.json', import.meta.url));
const bundledCatalog = JSON.parse(readFileSync(catalogPath, 'utf8'));

function remoteDocument(): { text: string; doc: typeof bundledCatalog; firstId: string } {
  const doc = JSON.parse(JSON.stringify(bundledCatalog)) as typeof bundledCatalog;
  doc.providers[0].display_name.en = 'Remote Edited Name';
  const text = JSON.stringify(doc);
  return { text, doc, firstId: doc.providers[0].id };
}

function response(status: number, body: string, headers: Record<string, string> = {}): CatalogFetchResponseLike {
  return {
    status,
    ok: status >= 200 && status < 300,
    headers,
    text: async () => body,
  };
}

afterEach(() => {
  resetProviderCatalog();
});

test('refreshProviderCatalog installs a fetched catalog and reports its revision', async () => {
  const { text, doc, firstId } = remoteDocument();
  let seenUrl = '';
  let seenHeaders: Record<string, string> | undefined;
  const fetchImpl: CatalogFetchLike = async (url, init) => {
    seenUrl = url;
    seenHeaders = init?.headers;
    return response(200, text, { ETag: '"rev-1"' });
  };
  const snapshot = await refreshProviderCatalog({ url: 'https://catalog.example.test/catalog.json', fetch: fetchImpl });
  assert.equal(seenUrl, 'https://catalog.example.test/catalog.json');
  assert.equal(seenHeaders?.accept, 'application/json');
  assert.equal(snapshot.source, 'network');
  assert.equal(snapshot.stale, false);
  assert.equal(snapshot.error, null);
  assert.equal(snapshot.providerCount, doc.providers.length);
  assert.equal(snapshot.etag, '"rev-1"');
  assert.equal(snapshot.revision, createHash('sha256').update(text).digest('hex'));
  // Existing lookup functions now see the new catalog.
  assert.equal(getProvider(firstId)?.displayName.en, 'Remote Edited Name');
  assert.equal(providers.length, doc.providers.length);
  assert.ok(providerIds().includes(firstId));
  assert.equal(catalogSnapshot().source, 'network');
});

test('refreshProviderCatalog uses fresh cache, revalidates with ETag on force, and handles 304', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'routerplus-catalog-'));
  const cacheFile = join(dir, 'cache', 'catalog.json');
  try {
    const { text, firstId } = remoteDocument();
    await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => response(200, text, { etag: '"rev-1"' }),
      cacheFile,
    });
    resetProviderCatalog();
    assert.equal(getProvider(firstId)?.displayName.en, bundledCatalog.providers[0].display_name.en);

    let calls = 0;
    const fromCache = await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => {
        calls += 1;
        throw new Error('must not fetch a fresh cache');
      },
      cacheFile,
    });
    assert.equal(calls, 0);
    assert.equal(fromCache.source, 'cache');
    assert.equal(fromCache.stale, false);
    assert.equal(getProvider(firstId)?.displayName.en, 'Remote Edited Name');

    let ifNoneMatch: string | undefined;
    const revalidated = await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async (_url, init) => {
        calls += 1;
        ifNoneMatch = init?.headers?.['if-none-match'];
        return response(304, '');
      },
      cacheFile,
      force: true,
    });
    assert.equal(calls, 1);
    assert.equal(ifNoneMatch, '"rev-1"');
    assert.equal(revalidated.source, 'cache');
    assert.equal(revalidated.stale, false);
    // The cached document is still what gets installed after a 304.
    assert.equal(getProvider(firstId)?.displayName.en, 'Remote Edited Name');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('refreshProviderCatalog falls back to stale cache, then to the active catalog', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'routerplus-catalog-'));
  const cacheFile = join(dir, 'catalog.json');
  try {
    const { text, firstId } = remoteDocument();
    await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => response(200, text),
      cacheFile,
    });
    const stale = await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => {
        throw new Error('network down');
      },
      cacheFile,
      ttlSeconds: 0,
    });
    assert.equal(stale.source, 'cache');
    assert.equal(stale.stale, true);
    assert.match(stale.error ?? '', /network down/);
    assert.equal(getProvider(firstId)?.displayName.en, 'Remote Edited Name');

    resetProviderCatalog();
    const offline = await refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => {
        throw new Error('network still down');
      },
    });
    assert.equal(offline.source, 'bundled');
    assert.equal(offline.stale, true);
    assert.match(offline.error ?? '', /network still down/);
    assert.equal(providers.length, bundledCatalog.providers.length);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('invalid catalog data does not replace the active catalog', async () => {
  const before = catalogSnapshot();
  const result = await refreshProviderCatalog({
    url: 'https://catalog.example.test/catalog.json',
    fetch: async () => response(200, '{"schema_version":99,"providers":[]}'),
  });
  assert.equal(result.stale, true);
  assert.equal(result.providerCount, before.providerCount);
  assert.match(result.error ?? '', /unsupported version/);

  await assert.rejects(
    refreshProviderCatalog({
      url: 'https://catalog.example.test/catalog.json',
      fetch: async () => response(200, 'not json'),
      fallback: false,
    }),
    (error: unknown) => error instanceof ModelConfigError && error.code === 'INVALID_RESPONSE',
  );
  assert.equal(getProvider('deepseek')?.id, 'deepseek');
});

test('refreshProviderCatalog rejects plain http catalog URLs outside localhost', async () => {
  await assert.rejects(
    refreshProviderCatalog({
      url: 'http://catalog.example.test/catalog.json',
      fetch: async () => response(200, '{}'),
      fallback: false,
    }),
    (error: unknown) => error instanceof ModelConfigError && error.code === 'INVALID_PARAM',
  );
});

test('installProviderCatalog accepts a custom document and reset restores bundled data', () => {
  const { doc, text, firstId } = remoteDocument();
  const snapshot = installProviderCatalog(text);
  assert.equal(snapshot.source, 'custom');
  assert.equal(getProvider(firstId)?.displayName.en, 'Remote Edited Name');
  assert.equal(providers.length, doc.providers.length);
  resetProviderCatalog();
  assert.equal(catalogSnapshot().source, 'bundled');
  assert.equal(getProvider('deepseek')?.displayName.en, 'DeepSeek');
});

test('the checked-in site catalog and manifest match the canonical catalog', () => {
  const siteCatalog = readFileSync(fileURLToPath(new URL('../../../site/catalog.json', import.meta.url)), 'utf8');
  const canonical = readFileSync(catalogPath, 'utf8');
  assert.equal(siteCatalog, canonical);
  const manifest = JSON.parse(
    readFileSync(fileURLToPath(new URL('../../../site/manifest.json', import.meta.url)), 'utf8'),
  ) as { catalog_sha256: string; provider_count: number; endpoint_count: number };
  assert.equal(manifest.catalog_sha256, createHash('sha256').update(siteCatalog).digest('hex'));
  assert.equal(manifest.provider_count, bundledCatalog.providers.length);
  assert.equal(
    manifest.endpoint_count,
    bundledCatalog.providers.reduce((sum: number, provider: { endpoints: unknown[] }) => sum + provider.endpoints.length, 0),
  );
});

test('the static site exposes llms.txt and links to it from the index', () => {
  const llms = readFileSync(fileURLToPath(new URL('../../../site/llms.txt', import.meta.url)), 'utf8');
  assert.match(llms, /catalog\.json/);
  assert.match(llms, /schema_version/);
  assert.match(llms, /github\.com\/eccstartup\/routerplus/);
  assert.match(llms, /git clone https:\/\/github\.com\/eccstartup\/routerplus\.git/);
  assert.match(llms, /Do not re-implement/i);
  const html = readFileSync(fileURLToPath(new URL('../../../site/index.html', import.meta.url)), 'utf8');
  assert.match(html, /href="llms\.txt"/);
  assert.match(html, /refreshProviderCatalog/);
});

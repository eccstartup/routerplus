import { parseProviderCatalog } from './config.js';
import { CATALOG_CONFIG } from './generated/catalog.js';
import { ModelConfigError } from './errors.js';
import type { Language, LocalizedText, ModelMatch, Provider } from './types.js';

/** Normalize a provider id: trim, lowercase, turn hyphens into underscores. */
export function normalizeProviderId(id: string): string {
  return id.trim().toLowerCase().replace(/-/g, '_');
}

const ALL_PROVIDERS: readonly Provider[] = parseProviderCatalog(CATALOG_CONFIG);

const BY_ID: ReadonlyMap<string, Provider> = (() => {
  const map = new Map<string, Provider>();
  for (const provider of ALL_PROVIDERS) {
    map.set(provider.id, provider);
    map.set(normalizeProviderId(provider.id), provider);
  }
  return map;
})();

/** All built-in providers in alphabetical order (frozen). */
export const providers: readonly Provider[] = ALL_PROVIDERS;

/** Provider ids in catalog order. */
export function providerIds(): string[] {
  return ALL_PROVIDERS.map((p) => p.id);
}

/**
 * Look up a provider by id. Ids are case-insensitive and accept hyphens in place
 * of underscores (`google-ai-studio` → `google_ai_studio`).
 */
export function getProvider(id: string): Provider | undefined {
  return BY_ID.get(id) ?? BY_ID.get(normalizeProviderId(id));
}

/** Like `getProvider`, but throws `PROVIDER_NOT_FOUND` when the id is unknown. */
export function requireProvider(id: string): Provider {
  const provider = getProvider(id);
  if (!provider) {
    throw new ModelConfigError(
      'PROVIDER_NOT_FOUND',
      `Unknown provider "${id}". Known providers: ${providerIds().join(', ')}`,
    );
  }
  return provider;
}

/** Pick one language from a `LocalizedText` (defaults to English). */
export function localizedText(text: LocalizedText, language: Language = 'en'): string {
  return text[language];
}

/**
 * Search the example models shipped with the catalog.
 * Case-insensitive substring match; an empty query returns every known example.
 */
export function findModels(query: string): ModelMatch[] {
  const needle = query.trim().toLowerCase();
  const matches: ModelMatch[] = [];
  for (const provider of ALL_PROVIDERS) {
    const seen = new Set<string>();
    const all = [...provider.modelDiscovery.exampleModels, ...provider.endpoints.flatMap((e) => e.exampleModels)];
    for (const model of all) {
      if (seen.has(model)) continue;
      seen.add(model);
      if (needle === '' || model.toLowerCase().includes(needle)) {
        matches.push({ providerId: provider.id, providerName: provider.displayName.en, model });
      }
    }
  }
  return matches;
}

/**
 * Node.js helpers for creating, reading, writing and updating routerplus
 * configuration files in the shared snake_case JSON format.
 *
 * This module uses `node:fs`; import it from `routerplus/config-file` so the
 * main `routerplus` entry point stays browser-safe.
 */

import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

import {
  connectionConfigToJson,
  parseConnectionConfig,
  parseProviderCatalog,
  parseProviderConfig,
  providerCatalogToJson,
  providerToJson,
  updateConnectionConfig,
  updateProviderConfig,
  type ConnectionConfig,
  type ConnectionConfigPatch,
} from './config.js';
import { ModelConfigError } from './errors.js';
import type { Provider } from './types.js';

/** Options accepted by `write*File` and `update*File` helpers. */
export interface WriteConfigFileOptions {
  /** Pretty-print with two-space indentation and a trailing newline (default `true`). */
  readonly pretty?: boolean;
  /** Create missing parent directories (default `true`). */
  readonly createDirectories?: boolean;
}

/** Options accepted by `create*File` helpers. */
export interface CreateConfigFileOptions extends WriteConfigFileOptions {
  /** Replace an existing file instead of failing with `FILE_EXISTS` (default `false`). */
  readonly overwrite?: boolean;
}

/** Options accepted by `createProviderCatalogFile` / `writeProviderCatalogFile`. */
export interface CreateProviderCatalogFileOptions extends CreateConfigFileOptions {
  /** Informational catalog `source`; omitted when `null` or `undefined`. */
  readonly source?: string | null;
}

function ioError(action: string, filePath: string, error: unknown): never {
  const detail = error instanceof Error ? error.message : String(error);
  throw new ModelConfigError('IO_ERROR', `Failed to ${action} ${filePath}: ${detail}`);
}

function readText(filePath: string): string {
  try {
    return readFileSync(filePath, 'utf8');
  } catch (error) {
    ioError('read', filePath, error);
  }
}

function formatJson(value: unknown, pretty: boolean): string {
  const text = pretty ? JSON.stringify(value, null, 2) : JSON.stringify(value);
  if (text === undefined) {
    throw new ModelConfigError('INVALID_PROVIDER', 'Config value is not JSON-serializable');
  }
  return pretty ? `${text}\n` : text;
}

function writeText(filePath: string, text: string, createDirectories: boolean): void {
  try {
    if (createDirectories) {
      const dir = dirname(filePath);
      if (dir !== '' && dir !== '.' && !existsSync(dir)) {
        mkdirSync(dir, { recursive: true });
      }
    }
    writeFileSync(filePath, text, 'utf8');
  } catch (error) {
    ioError('write', filePath, error);
  }
}

function ensureCreateTarget(filePath: string, overwrite: boolean): void {
  if (!overwrite && existsSync(filePath)) {
    throw new ModelConfigError('FILE_EXISTS', `Config file already exists: ${filePath}`);
  }
}

function prettyOption(options: WriteConfigFileOptions): boolean {
  return options.pretty ?? true;
}

function createDirectoriesOption(options: WriteConfigFileOptions): boolean {
  return options.createDirectories ?? true;
}

function normalizeProviderInput(input: unknown): Provider {
  return parseProviderConfig(providerToJson(input));
}

interface CatalogDocument {
  readonly source: string | null;
  readonly providers: readonly Provider[];
}

function readCatalogDocument(filePath: string): CatalogDocument {
  const text = readText(filePath);
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    throw new ModelConfigError('INVALID_PROVIDER', `Invalid provider catalog JSON: ${detail}`);
  }
  const providers = parseProviderCatalog(raw);
  let source: string | null = null;
  if (raw !== null && typeof raw === 'object' && !Array.isArray(raw)) {
    const candidate = (raw as Record<string, unknown>).source;
    if (typeof candidate === 'string') source = candidate;
  }
  return { source, providers };
}

function writeCatalogFile(
  filePath: string,
  providers: readonly unknown[],
  source: string | null,
  options: WriteConfigFileOptions,
): readonly Provider[] {
  const json = providerCatalogToJson(providers, { source });
  const normalized = parseProviderCatalog(json);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Read and parse a connection config file. */
export function readConnectionConfigFile(filePath: string): ConnectionConfig {
  return parseConnectionConfig(readText(filePath));
}

/**
 * Create a connection config file. Fails with `FILE_EXISTS` when the target
 * exists unless `overwrite: true`. Returns the validated config.
 */
export function createConnectionConfigFile(
  filePath: string,
  config: unknown,
  options: CreateConfigFileOptions = {},
): ConnectionConfig {
  const json = connectionConfigToJson(config);
  const normalized = parseConnectionConfig(json);
  ensureCreateTarget(filePath, options.overwrite ?? false);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Create or replace a connection config file. */
export function writeConnectionConfigFile(
  filePath: string,
  config: unknown,
  options: WriteConfigFileOptions = {},
): ConnectionConfig {
  const json = connectionConfigToJson(config);
  const normalized = parseConnectionConfig(json);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Read, patch, validate and rewrite a connection config file. */
export function updateConnectionConfigFile(
  filePath: string,
  patch: ConnectionConfigPatch,
  options: WriteConfigFileOptions = {},
): ConnectionConfig {
  const current = readConnectionConfigFile(filePath);
  const updated = updateConnectionConfig(current, patch);
  const json = connectionConfigToJson(updated);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return updated;
}

/** Read and parse a single provider preset file. */
export function readProviderConfigFile(filePath: string): Provider {
  return parseProviderConfig(readText(filePath));
}

/**
 * Create a provider preset file. Fails with `FILE_EXISTS` when the target
 * exists unless `overwrite: true`. Returns the validated provider.
 */
export function createProviderConfigFile(
  filePath: string,
  provider: unknown,
  options: CreateConfigFileOptions = {},
): Provider {
  const normalized = normalizeProviderInput(provider);
  const json = providerToJson(normalized);
  ensureCreateTarget(filePath, options.overwrite ?? false);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Create or replace a provider preset file. */
export function writeProviderConfigFile(
  filePath: string,
  provider: unknown,
  options: WriteConfigFileOptions = {},
): Provider {
  const normalized = normalizeProviderInput(provider);
  const json = providerToJson(normalized);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Read a provider preset file, apply a JSON Merge Patch, and rewrite it. */
export function updateProviderConfigFile(
  filePath: string,
  patch: Record<string, unknown>,
  options: WriteConfigFileOptions = {},
): Provider {
  const current = readProviderConfigFile(filePath);
  const updated = updateProviderConfig(current, patch);
  writeText(
    filePath,
    formatJson(providerToJson(updated), prettyOption(options)),
    createDirectoriesOption(options),
  );
  return updated;
}

/** Read and parse a provider catalog file (object document or bare array). */
export function readProviderCatalogFile(filePath: string): readonly Provider[] {
  return parseProviderCatalog(readText(filePath));
}

/**
 * Create a provider catalog file (`schema_version: 1`). Fails with
 * `FILE_EXISTS` when the target exists unless `overwrite: true`.
 */
export function createProviderCatalogFile(
  filePath: string,
  providers: readonly unknown[],
  options: CreateProviderCatalogFileOptions = {},
): readonly Provider[] {
  const json = providerCatalogToJson(providers, { source: options.source });
  const normalized = parseProviderCatalog(json);
  ensureCreateTarget(filePath, options.overwrite ?? false);
  writeText(
    filePath,
    formatJson(json, prettyOption(options)),
    createDirectoriesOption(options),
  );
  return normalized;
}

/** Create or replace a provider catalog file (`schema_version: 1`). */
export function writeProviderCatalogFile(
  filePath: string,
  providers: readonly unknown[],
  options: CreateProviderCatalogFileOptions = {},
): readonly Provider[] {
  return writeCatalogFile(filePath, providers, options.source ?? null, options);
}

/**
 * Insert or replace a provider (matched by `id`) in an existing catalog file,
 * preserving the catalog `source`. Returns the updated provider list.
 */
export function setProviderInCatalogFile(
  filePath: string,
  provider: unknown,
  options: WriteConfigFileOptions = {},
): readonly Provider[] {
  const document = readCatalogDocument(filePath);
  const normalized = normalizeProviderInput(provider);
  const providers = [...document.providers];
  const index = providers.findIndex((item) => item.id === normalized.id);
  if (index === -1) providers.push(normalized);
  else providers[index] = normalized;
  return writeCatalogFile(filePath, providers, document.source, options);
}

/**
 * Apply a JSON Merge Patch to one provider (matched by `id`) in an existing
 * catalog file, preserving the catalog `source`.
 */
export function updateProviderInCatalogFile(
  filePath: string,
  providerId: string,
  patch: Record<string, unknown>,
  options: WriteConfigFileOptions = {},
): readonly Provider[] {
  if (typeof providerId !== 'string') {
    throw new ModelConfigError('INVALID_PROVIDER', 'providerId: must be a string');
  }
  const document = readCatalogDocument(filePath);
  const providers = [...document.providers];
  const index = providers.findIndex((item) => item.id === providerId);
  if (index === -1) {
    throw new ModelConfigError(
      'PROVIDER_NOT_FOUND',
      `Provider "${providerId}" was not found in catalog file ${filePath}`,
    );
  }
  providers[index] = updateProviderConfig(providers[index], patch);
  return writeCatalogFile(filePath, providers, document.source, options);
}

/** Remove a provider (matched by `id`) from an existing catalog file. */
export function removeProviderFromCatalogFile(
  filePath: string,
  providerId: string,
  options: WriteConfigFileOptions = {},
): readonly Provider[] {
  if (typeof providerId !== 'string') {
    throw new ModelConfigError('INVALID_PROVIDER', 'providerId: must be a string');
  }
  const document = readCatalogDocument(filePath);
  const index = document.providers.findIndex((item) => item.id === providerId);
  if (index === -1) {
    throw new ModelConfigError(
      'PROVIDER_NOT_FOUND',
      `Provider "${providerId}" was not found in catalog file ${filePath}`,
    );
  }
  const providers = document.providers.filter((_, itemIndex) => itemIndex !== index);
  return writeCatalogFile(filePath, providers, document.source, options);
}

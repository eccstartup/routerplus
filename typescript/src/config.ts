/**
 * Shared configuration format (schema_version 1).
 *
 * Provider presets use the same snake_case JSON shape as `catalog/providers.json`.
 * Connection configs are snake_case JSON objects with `provider`, `api_key` and
 * optional `endpoint`, `model`, `params`, `extra_headers`. The TypeScript, Python
 * and Rust packages accept exactly the same documents.
 */

import { resolveConnection } from './connection.js';
import { listModels } from './discovery.js';
import { ModelConfigError } from './errors.js';
import type {
  Auth,
  AuthHeaderFormat,
  AuthType,
  BalanceDiscovery,
  BalanceHttpMethod,
  BalanceParser,
  Compatibility,
  Connection,
  EndpointProtocol,
  FetchLike,
  HeaderMap,
  JsonBalanceSpec,
  LocalizedText,
  ModelDiscovery,
  ModelInfo,
  ModelsEnvelopeKind,
  Provider,
  ProviderCategory,
  ProviderEndpoint,
  ReasoningEffort,
  ResolveOptions,
  ServerTool,
  SystemoneWire,
  UrlParam,
} from './types.js';

const AUTH_TYPES: readonly AuthType[] = [
  'api_key',
  'chatgpt_oauth',
  'kiro_oauth',
  'gemini_api_key',
  'openai_responses_api_key',
  'openai_chat_completions_api_key',
  'gemini_interactions_api_key',
];
const AUTH_HEADER_FORMATS: readonly AuthHeaderFormat[] = ['raw', 'bearer'];
const ENDPOINT_PROTOCOLS: readonly EndpointProtocol[] = ['messages', 'systemone'];
const SYSTEMONE_WIRES: readonly SystemoneWire[] = ['standard', 'cloudflare_run'];
const MODELS_ENVELOPES: readonly ModelsEnvelopeKind[] = ['openai', 'gemini', 'cloudflare'];
const COMPATIBILITIES: readonly Compatibility[] = ['verified', 'partial', 'untested'];
const PROVIDER_CATEGORIES: readonly ProviderCategory[] = ['first_party', 'second_party', 'aggregator'];
const BALANCE_PARSERS: readonly BalanceParser[] = ['deepseek', 'openrouter', 'json'];
const BALANCE_METHODS: readonly BalanceHttpMethod[] = ['GET', 'POST'];
const REASONING_EFFORTS: readonly ReasoningEffort[] = ['minimal', 'low', 'medium', 'high', 'xhigh', 'max'];
const SERVER_TOOLS: readonly ServerTool[] = ['web_search'];
const UINT32_MAX = 4294967295;

function invalid(path: string, message: string): never {
  throw new ModelConfigError('INVALID_PROVIDER', `${path}: ${message}`);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function expectRecord(value: unknown, path: string): Record<string, unknown> {
  if (!isRecord(value)) invalid(path, 'must be an object');
  return value;
}

function has(obj: Record<string, unknown>, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(obj, key) && obj[key] !== undefined;
}

function requiredString(obj: Record<string, unknown>, key: string, path: string): string {
  const value = obj[key];
  if (typeof value !== 'string') invalid(`${path}.${key}`, 'must be a string');
  return value;
}

function optionalString(obj: Record<string, unknown>, key: string, path: string): string | null {
  if (!has(obj, key) || obj[key] === null) return null;
  const value = obj[key];
  if (typeof value !== 'string') invalid(`${path}.${key}`, 'must be a string or null');
  return value;
}

function optionalBoolean(
  obj: Record<string, unknown>,
  key: string,
  path: string,
  fallback: boolean,
): boolean {
  if (!has(obj, key)) return fallback;
  const value = obj[key];
  if (typeof value !== 'boolean') invalid(`${path}.${key}`, 'must be a boolean');
  return value;
}

function requiredNumber(obj: Record<string, unknown>, key: string, path: string): number {
  const value = obj[key];
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    invalid(`${path}.${key}`, 'must be a number');
  }
  return value;
}

function optionalNumber(obj: Record<string, unknown>, key: string, path: string): number | null {
  if (!has(obj, key) || obj[key] === null) return null;
  return requiredNumber(obj, key, path);
}

function optionalUint32(
  obj: Record<string, unknown>,
  key: string,
  path: string,
  fallback: number,
): number {
  if (!has(obj, key)) return fallback;
  const value = obj[key];
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0 || value > UINT32_MAX) {
    invalid(`${path}.${key}`, 'must be a non-negative integer');
  }
  return value;
}

function requiredEnum<T extends string>(
  value: unknown,
  allowed: readonly T[],
  path: string,
): T {
  if (typeof value !== 'string' || !(allowed as readonly string[]).includes(value)) {
    invalid(path, `must be one of ${allowed.join(', ')}`);
  }
  return value as T;
}

function optionalEnum<T extends string>(
  obj: Record<string, unknown>,
  key: string,
  path: string,
  allowed: readonly T[],
  fallback: T,
): T {
  if (!has(obj, key)) return fallback;
  return requiredEnum(obj[key], allowed, `${path}.${key}`);
}

function decodeLocalized(value: unknown, path: string): LocalizedText {
  if (typeof value === 'string') {
    return Object.freeze({ zh: value, 'zh-Hant': value, en: value, ja: value });
  }
  const obj = expectRecord(value, path);
  let zh: string | undefined;
  let zhHant: string | undefined;
  let en: string | undefined;
  let ja: string | undefined;
  for (const [key, item] of Object.entries(obj)) {
    if (item === undefined) continue;
    if (typeof item !== 'string') invalid(`${path}.${key}`, 'must be a string');
    if (key === 'zh') zh = item;
    else if (key === 'zh-Hant' || key === 'zh_hant') zhHant = item;
    else if (key === 'en') en = item;
    else if (key === 'ja') ja = item;
  }
  const english = en ?? '';
  return Object.freeze({
    zh: zh ?? english,
    'zh-Hant': zhHant ?? english,
    en: english,
    ja: ja ?? '',
  });
}

function optionalLocalized(
  obj: Record<string, unknown>,
  key: string,
  path: string,
): LocalizedText | null {
  if (!has(obj, key) || obj[key] === null) return null;
  return decodeLocalized(obj[key], `${path}.${key}`);
}

const EMPTY_LOCALIZED: LocalizedText = Object.freeze({ zh: '', 'zh-Hant': '', en: '', ja: '' });

function requiredLocalized(obj: Record<string, unknown>, key: string, path: string): LocalizedText {
  if (!has(obj, key)) invalid(`${path}.${key}`, 'is required');
  return decodeLocalized(obj[key], `${path}.${key}`);
}

function decodeStringList(obj: Record<string, unknown>, key: string, path: string): readonly string[] {
  if (!has(obj, key)) return Object.freeze([]);
  const value = obj[key];
  if (!Array.isArray(value)) invalid(`${path}.${key}`, 'must be an array of strings');
  return Object.freeze(
    value.map((item, index) => {
      if (typeof item !== 'string') invalid(`${path}.${key}[${index}]`, 'must be a string');
      return item;
    }),
  );
}

const EMPTY_HEADERS: HeaderMap = Object.freeze({});

function decodeStringMapValue(value: unknown, path: string): HeaderMap {
  const obj = expectRecord(value, path);
  const out: Record<string, string> = {};
  for (const [key, item] of Object.entries(obj)) {
    if (item === undefined) continue;
    if (typeof item !== 'string') invalid(`${path}.${key}`, 'must be a string');
    out[key] = item;
  }
  return Object.freeze(out);
}

function decodeOptionalStringMap(
  obj: Record<string, unknown>,
  key: string,
  path: string,
): HeaderMap {
  if (!has(obj, key)) return EMPTY_HEADERS;
  return decodeStringMapValue(obj[key], `${path}.${key}`);
}

function decodeUrlParam(value: unknown, path: string): UrlParam {
  const obj = expectRecord(value, path);
  const id = requiredString(obj, 'id', path);
  const label = has(obj, 'label') ? decodeLocalized(obj.label, `${path}.label`) : EMPTY_LOCALIZED;
  const placeholder = optionalLocalized(obj, 'placeholder', path);
  const pattern = requiredString(obj, 'pattern', path);
  return Object.freeze({ id, label, placeholder, pattern });
}

function decodeEndpoint(value: unknown, path: string): ProviderEndpoint {
  const obj = expectRecord(value, path);
  const id = requiredString(obj, 'id', path);
  const label = has(obj, 'label') ? decodeLocalized(obj.label, `${path}.label`) : EMPTY_LOCALIZED;
  const description = optionalLocalized(obj, 'description', path);
  const baseUrl = requiredString(obj, 'base_url', path);
  const messagesPath = requiredString(obj, 'messages_path', path);
  const region = optionalString(obj, 'region', path);
  const billing = optionalString(obj, 'billing', path);
  const protocol = optionalEnum(obj, 'protocol', path, ENDPOINT_PROTOCOLS, 'messages');
  const exampleModels = decodeStringList(obj, 'example_models', path);
  const headers = decodeOptionalStringMap(obj, 'headers', path);
  const systemoneWire = optionalEnum(obj, 'systemone_wire', path, SYSTEMONE_WIRES, 'standard');
  return Object.freeze({
    id,
    label,
    description,
    baseUrl,
    messagesPath,
    region,
    billing,
    protocol,
    exampleModels,
    headers,
    systemoneWire,
  });
}

function decodeAuth(value: unknown, path: string): Auth {
  const obj = expectRecord(value, path);
  const type = requiredEnum(obj.type, AUTH_TYPES, `${path}.type`);
  const headerName = requiredString(obj, 'header_name', path);
  const headerFormat = optionalEnum(obj, 'header_format', path, AUTH_HEADER_FORMATS, 'raw');
  return Object.freeze({ type, headerName, headerFormat });
}

function decodeModelDiscovery(
  obj: Record<string, unknown>,
  path: string,
): ModelDiscovery {
  if (!has(obj, 'model_discovery')) {
    return Object.freeze({
      enabled: true,
      path: '/v1/models',
      url: null,
      cacheTtlHours: 24,
      exampleModels: Object.freeze([]),
      envelope: null,
    });
  }
  const md = expectRecord(obj.model_discovery, `${path}.model_discovery`);
  const mdPath = `${path}.model_discovery`;
  const enabled = optionalBoolean(md, 'enabled', mdPath, true);
  const pathValue = has(md, 'path') ? requiredString(md, 'path', mdPath) : '/v1/models';
  const url = optionalString(md, 'url', mdPath);
  const cacheTtlHours = optionalUint32(md, 'cache_ttl_hours', mdPath, 24);
  const exampleModels = decodeStringList(md, 'example_models', mdPath);
  let envelope: ModelsEnvelopeKind | null = null;
  if (has(md, 'envelope') && md.envelope !== null) {
    envelope = requiredEnum(md.envelope, MODELS_ENVELOPES, `${mdPath}.envelope`);
  }
  return Object.freeze({ enabled, path: pathValue, url, cacheTtlHours, exampleModels, envelope });
}

function decodeJsonBalance(value: unknown, path: string): JsonBalanceSpec {
  const obj = expectRecord(value, path);
  const remaining = requiredString(obj, 'remaining', path);
  const used = optionalString(obj, 'used', path);
  const available = optionalString(obj, 'available', path);
  const divisor = optionalNumber(obj, 'divisor', path);
  const unit = requiredString(obj, 'unit', path);
  const lowBelow = optionalNumber(obj, 'low_below', path);
  return Object.freeze({ remaining, used, available, divisor, unit, lowBelow });
}

function decodeBalanceDiscovery(
  obj: Record<string, unknown>,
  path: string,
): BalanceDiscovery | null {
  if (!has(obj, 'balance_discovery') || obj.balance_discovery === null) return null;
  const balancePath = `${path}.balance_discovery`;
  const b = expectRecord(obj.balance_discovery, balancePath);
  const enabled = optionalBoolean(b, 'enabled', balancePath, true);
  const url = requiredString(b, 'url', balancePath);
  const method = optionalEnum(b, 'method', balancePath, BALANCE_METHODS, 'GET');
  const parser = optionalEnum(b, 'parser', balancePath, BALANCE_PARSERS, 'deepseek');
  const cacheTtlMinutes = optionalUint32(b, 'cache_ttl_minutes', balancePath, 10);
  let json: JsonBalanceSpec | null = null;
  if (has(b, 'json') && b.json !== null) {
    json = decodeJsonBalance(b.json, `${balancePath}.json`);
  }
  return Object.freeze({ enabled, url, method, parser, cacheTtlMinutes, json });
}

function decodeProvider(value: unknown, path: string): Provider {
  const obj = expectRecord(value, path);
  const id = requiredString(obj, 'id', path);
  const displayName = requiredLocalized(obj, 'display_name', path);
  const description = optionalLocalized(obj, 'description', path);
  const homepage = optionalString(obj, 'homepage', path);
  const docsUrl = optionalString(obj, 'docs_url', path);
  const apiKeyUrl = optionalString(obj, 'api_key_url', path);
  const compatibility = optionalEnum(obj, 'compatibility', path, COMPATIBILITIES, 'untested');
  const compatibilityNotes = optionalLocalized(obj, 'compatibility_notes', path);
  const category = optionalEnum(obj, 'category', path, PROVIDER_CATEGORIES, 'first_party');

  let urlParams: readonly UrlParam[] = Object.freeze([]);
  if (has(obj, 'url_params')) {
    if (!Array.isArray(obj.url_params)) invalid(`${path}.url_params`, 'must be an array');
    urlParams = Object.freeze(
      obj.url_params.map((item, i) => decodeUrlParam(item, `${path}.url_params[${i}]`)),
    );
  }

  let endpoints: readonly ProviderEndpoint[] = Object.freeze([]);
  if (has(obj, 'endpoints')) {
    if (!Array.isArray(obj.endpoints)) invalid(`${path}.endpoints`, 'must be an array');
    endpoints = Object.freeze(
      obj.endpoints.map((item, i) => decodeEndpoint(item, `${path}.endpoints[${i}]`)),
    );
  }

  const defaultEndpoint = optionalString(obj, 'default_endpoint', path);
  if (!has(obj, 'auth')) invalid(`${path}.auth`, 'is required');
  const auth = decodeAuth(obj.auth, `${path}.auth`);
  const requiredHeaders = decodeOptionalStringMap(obj, 'required_headers', path);
  const forwardHeaders = decodeStringList(obj, 'forward_headers', path);
  const modelDiscovery = decodeModelDiscovery(obj, path);
  const balanceDiscovery = decodeBalanceDiscovery(obj, path);
  const exposeReasoning = optionalBoolean(obj, 'expose_reasoning', path, false);
  let defaultReasoningEffort: ReasoningEffort | null = null;
  if (has(obj, 'default_reasoning_effort') && obj.default_reasoning_effort !== null) {
    defaultReasoningEffort = requiredEnum(
      obj.default_reasoning_effort,
      REASONING_EFFORTS,
      `${path}.default_reasoning_effort`,
    );
  }
  const injectMissingThinkingPlaceholder = optionalBoolean(
    obj,
    'inject_missing_thinking_placeholder',
    path,
    false,
  );
  const serverToolsRaw = decodeStringList(obj, 'server_tools', path);
  const serverTools = Object.freeze(
    serverToolsRaw.map((tool, i) =>
      requiredEnum(tool, SERVER_TOOLS, `${path}.server_tools[${i}]`),
    ),
  );

  return Object.freeze({
    id,
    displayName,
    description,
    homepage,
    docsUrl,
    apiKeyUrl,
    compatibility,
    compatibilityNotes,
    category,
    urlParams,
    endpoints,
    defaultEndpoint,
    auth,
    requiredHeaders,
    forwardHeaders,
    modelDiscovery,
    balanceDiscovery,
    exposeReasoning,
    defaultReasoningEffort,
    injectMissingThinkingPlaceholder,
    serverTools,
  });
}

function parseJsonInput(input: unknown, what: string): unknown {
  if (typeof input !== 'string') return input;
  try {
    return JSON.parse(input);
  } catch (error) {
    throw new ModelConfigError(
      'INVALID_PROVIDER',
      `Invalid ${what} JSON: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

/** Parse one provider preset in the shared snake_case configuration format. */
export function parseProviderConfig(input: unknown): Provider {
  const raw = parseJsonInput(input, 'provider config');
  return decodeProvider(raw, 'provider');
}

/**
 * Parse a provider catalog document (`{ schema_version: 1, providers: [...] }`)
 * or a bare array of provider presets in the shared configuration format.
 */
export function parseProviderCatalog(input: unknown): readonly Provider[] {
  const raw = parseJsonInput(input, 'provider catalog');
  if (Array.isArray(raw)) {
    return Object.freeze(raw.map((item, i) => decodeProvider(item, `providers[${i}]`)));
  }
  const obj = expectRecord(raw, 'catalog');
  if (has(obj, 'schema_version') && obj.schema_version !== 1) {
    invalid('catalog.schema_version', `unsupported version ${String(obj.schema_version)}`);
  }
  if (!Array.isArray(obj.providers)) invalid('catalog.providers', 'must be an array');
  return Object.freeze(
    obj.providers.map((item, i) => decodeProvider(item, `catalog.providers[${i}]`)),
  );
}

/** Connection configuration in the shared format, decoded into TypeScript names. */
export interface ConnectionConfig {
  /** Built-in provider id, or an inline provider preset. */
  readonly provider: string | Provider;
  /** API key (or OAuth access token). */
  readonly apiKey: string;
  readonly endpoint?: string;
  readonly model?: string;
  readonly params?: Readonly<Record<string, string>>;
  readonly extraHeaders?: HeaderMap;
}

/** Parse a shared snake_case connection config object (or its JSON string). */
export function parseConnectionConfig(input: unknown): ConnectionConfig {
  const raw = parseJsonInput(input, 'connection config');
  const obj = expectRecord(raw, 'config');
  let provider: string | Provider;
  const rawProvider = obj.provider;
  if (typeof rawProvider === 'string') {
    provider = rawProvider;
  } else if (isRecord(rawProvider)) {
    provider = decodeProvider(rawProvider, 'config.provider');
  } else {
    invalid('config.provider', 'must be a provider id string or a provider config object');
  }
  const apiKey = requiredString(obj, 'api_key', 'config');
  const endpoint = optionalString(obj, 'endpoint', 'config');
  const model = optionalString(obj, 'model', 'config');
  const params = decodeOptionalStringMap(obj, 'params', 'config');
  const extraHeaders = decodeOptionalStringMap(obj, 'extra_headers', 'config');
  return Object.freeze({
    provider,
    apiKey,
    ...(endpoint !== null ? { endpoint } : {}),
    ...(model !== null ? { model } : {}),
    params,
    extraHeaders,
  });
}

function isConnectionConfigInput(input: unknown): input is ConnectionConfig {
  return (
    isRecord(input) &&
    !Object.prototype.hasOwnProperty.call(input, 'api_key') &&
    typeof (input as { apiKey?: unknown }).apiKey === 'string' &&
    ('provider' in input)
  );
}

function coerceConnectionConfig(input: unknown): ConnectionConfig {
  if (typeof input === 'string') return parseConnectionConfig(input);
  if (isConnectionConfigInput(input)) return input;
  return parseConnectionConfig(input);
}

function optionsFromConfig(config: ConnectionConfig): ResolveOptions {
  return {
    provider: config.provider,
    apiKey: config.apiKey,
    ...(config.endpoint !== undefined ? { endpoint: config.endpoint } : {}),
    ...(config.model !== undefined ? { model: config.model } : {}),
    ...(config.params !== undefined ? { params: config.params } : {}),
    ...(config.extraHeaders !== undefined ? { extraHeaders: config.extraHeaders } : {}),
  };
}

/**
 * Resolve a connection from a shared connection config object or JSON string.
 * `provider` may be a built-in id or an inline provider preset.
 */
export function resolveConnectionFromConfig(input: ConnectionConfig | string | unknown): Connection {
  return resolveConnection(optionsFromConfig(coerceConnectionConfig(input)));
}

/**
 * Resolve a shared connection config and fetch the provider's model list.
 * `provider` may be a built-in id or an inline provider preset.
 */
export async function listModelsFromConfig(
  input: ConnectionConfig | string | unknown,
  fetchImpl?: FetchLike,
): Promise<ModelInfo[]> {
  return listModels(optionsFromConfig(coerceConnectionConfig(input)), fetchImpl);
}

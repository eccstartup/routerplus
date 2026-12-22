import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ModelConfigError,
  findModels,
  getProvider,
  joinBasePath,
  localizedText,
  normalizeProviderId,
  placeholders,
  providerIds,
  providers,
  requireProvider,
  resolveModelsEnvelope,
  resolveTemplate,
  fillApiKey,
  fillModel,
  validateProvider,
  AUTH_TYPES,
  apiStyleFor,
  authHeaderValue,
  defaultModelsPath,
  paramsUsed,
  validateJsonPath,
} from '../src/index.js';

test('catalog contains the 49 providers and 337 endpoints', () => {
  assert.equal(providers.length, 49);
  assert.equal(providers.reduce((n, p) => n + p.endpoints.length, 0), 337);
  assert.equal(new Set(providerIds()).size, 49);
  assert.deepEqual(providerIds(), [...providerIds()].sort());
  assert.equal(providers[0]?.id, 'aiberm');
});

test('catalog objects are deep-frozen', () => {
  assert.equal(Object.isFrozen(providers), true);
  const anthropic = requireProvider('anthropic');
  assert.equal(Object.isFrozen(anthropic), true);
  assert.equal(Object.isFrozen(anthropic.endpoints), true);
  assert.equal(Object.isFrozen(anthropic.endpoints[0]), true);
  assert.equal(Object.isFrozen(anthropic.displayName), true);
  assert.equal(Object.isFrozen(anthropic.modelDiscovery.exampleModels), true);
});

test('provider lookup normalizes case and hyphens', () => {
  assert.equal(getProvider('deepseek')?.id, 'deepseek');
  assert.equal(getProvider('GOOGLE-AI-STUDIO')?.id, 'google_ai_studio');
  assert.equal(getProvider(' Openai_Codex ')?.id, 'openai_codex');
  assert.equal(getProvider('does-not-exist'), undefined);
  assert.equal(normalizeProviderId(' Fei-Shu '), 'fei_shu');
  assert.throws(
    () => requireProvider('does-not-exist'),
    (err: unknown) => err instanceof ModelConfigError && err.code === 'PROVIDER_NOT_FOUND',
  );
});

test('localizedText picks the requested language with English default', () => {
  const openai = requireProvider('openai');
  assert.equal(localizedText(openai.displayName), 'OpenAI API');
  assert.equal(localizedText(openai.displayName, 'zh'), 'OpenAI 官方 API');
  assert.equal(localizedText(openai.displayName, 'ja'), 'OpenAI 公式 API');
  assert.equal(localizedText(openai.displayName, 'zh-Hant'), 'OpenAI 官方 API');
});

test('every built-in provider passes semantic validation', () => {
  for (const provider of providers) {
    assert.deepEqual(validateProvider(provider), [], `provider ${provider.id} should be valid`);
  }
});

test('validateProvider reports broken custom providers', () => {
  const clone = JSON.parse(JSON.stringify(requireProvider('anthropic'))) as typeof providers[number] & {
    defaultEndpoint: string | null;
  };
  clone.defaultEndpoint = 'missing_endpoint';
  const problems = validateProvider(clone);
  assert.ok(problems.some((p) => p.includes('default_endpoint')));

  const bad = JSON.parse(JSON.stringify(requireProvider('openai')));
  bad.auth.type = 'gemini_api_key';
  bad.serverTools = ['web_search', 'web_search'];
  const badProblems = validateProvider(bad);
  assert.ok(badProblems.some((p) => p.includes('server_tools')));
});

test('findModels searches example models across providers', () => {
  const hits = findModels('gemini-2.5-flash');
  assert.ok(hits.some((h) => h.providerId === 'google_ai_studio' && h.model === 'gemini-2.5-flash'));
  assert.ok(hits.every((h) => h.model.toLowerCase().includes('gemini-2.5-flash')));

  const jev = findModels('TYPESAFE/JEV-1.13');
  assert.ok(jev.some((h) => h.providerId === 'openrouter' && h.model === 'typesafe/jev-1.13'));
  assert.ok(findModels('').length > 100);
  assert.ok(findModels('no-such-model-xyz').length === 0);
});

test('template helpers match the provider preset template rules', () => {
  assert.deepEqual(placeholders('https://x/accounts/{account_id}/ai/run/{model}'), ['account_id', 'model']);
  assert.deepEqual(placeholders('{"a":1} {Account} {a-b} {'), []);
  assert.deepEqual(placeholders('no braces'), []);
  assert.deepEqual(placeholders('{a}{b}'), ['a', 'b']);

  assert.equal(
    resolveTemplate('/accounts/{account_id}/run/{model}', { account_id: 'abc' }),
    '/accounts/abc/run/{model}',
  );
  assert.equal(resolveTemplate('{a}-{a}', { a: 'x' }), 'x-x');
  assert.equal(fillModel('/run/@cf/cloudflare/{model}', 'clef-flash'), '/run/@cf/cloudflare/clef-flash');
  assert.equal(fillApiKey('Bearer {api_key}', 'k1'), 'Bearer k1');
  assert.equal(fillApiKey('no template', 'k1'), 'no template');

  assert.equal(joinBasePath('https://api.example.com/', '/v1/messages'), 'https://api.example.com/v1/messages');
  assert.equal(joinBasePath('https://api.example.com', 'v1/messages'), 'https://api.example.com/v1/messages');
  assert.equal(joinBasePath('https://api.example.com/', ''), 'https://api.example.com/');
});

test('auth header formatting and api style mapping', () => {
  assert.equal(authHeaderValue({ headerFormat: 'raw' }, 'k'), 'k');
  assert.equal(authHeaderValue({ headerFormat: 'bearer' }, 'k'), 'Bearer k');
  assert.equal(authHeaderValue({ headerFormat: 'token' }, 'k'), 'Token k');
  assert.equal(authHeaderValue({ headerFormat: 'key' }, 'k'), 'Key k');
  assert.equal(AUTH_TYPES.length, 10);
  assert.equal(apiStyleFor('api_key'), 'anthropic_messages');
  assert.equal(apiStyleFor('api_key', 'systemone'), 'systemone');
  assert.equal(apiStyleFor('openai_responses_api_key'), 'openai_responses');
  assert.equal(apiStyleFor('openai_chat_completions_api_key'), 'openai_chat_completions');
  assert.equal(apiStyleFor('gemini_api_key'), 'gemini_generate_content');
  assert.equal(apiStyleFor('gemini_interactions_api_key'), 'gemini_interactions');
  assert.equal(apiStyleFor('chatgpt_oauth'), 'openai_responses');
  assert.equal(apiStyleFor('kiro_oauth'), 'kiro_codewhisperer');
  assert.equal(apiStyleFor('bearer'), 'other');
  assert.equal(apiStyleFor('api_key', 'other', 'openai_embeddings'), 'openai_embeddings');
  assert.equal(defaultModelsPath('gemini_api_key'), '/v1beta/models');
  assert.equal(defaultModelsPath('gemini_interactions_api_key'), '/v1beta/models');
  assert.equal(defaultModelsPath('api_key'), '/v1/models');
  assert.equal(resolveModelsEnvelope('gemini_api_key', null), 'gemini');
  assert.equal(resolveModelsEnvelope('api_key', null), 'openai');
  assert.equal(resolveModelsEnvelope('gemini_api_key', 'openai'), 'openai');
});

test('paramsUsed follows declaration order and scans all template sites', () => {
  const cloudflare = requireProvider('cloudflare');
  const direct = cloudflare.endpoints.find((e) => e.id === 'direct')!;
  const gateway = cloudflare.endpoints.find((e) => e.id === 'gateway')!;
  assert.deepEqual(paramsUsed(cloudflare, direct), ['account_id']);
  assert.deepEqual(paramsUsed(cloudflare, gateway), ['account_id', 'gateway_id']);
  const anthropic = requireProvider('anthropic');
  assert.deepEqual(paramsUsed(anthropic, anthropic.endpoints[0]!), []);
});

test('validateJsonPath accepts the supported subset and rejects bad paths', () => {
  assert.equal(validateJsonPath('$'), null);
  assert.equal(validateJsonPath('$.data.quota'), null);
  assert.equal(validateJsonPath('$.data.list[0].n'), null);
  for (const bad of ['data.quota', '$.', '$.a[', '$.a[x]', '$.a b', '$..a']) {
    assert.notEqual(validateJsonPath(bad), null, bad);
  }
});

test('provider balance discovery metadata is carried through', () => {
  const deepseek = requireProvider('deepseek');
  assert.deepEqual(deepseek.balanceDiscovery, {
    enabled: true,
    url: 'https://api.deepseek.com/user/balance',
    method: 'GET',
    parser: 'deepseek',
    cacheTtlMinutes: 10,
    json: null,
  });
  const plain = requireProvider('anthropic');
  assert.equal(plain.balanceDiscovery, null);
});

#!/usr/bin/env ruby
# frozen_string_literal: true

# 从 provider 预设 YAML 文件生成三语言库共用的 provider 目录。
#
#   ruby scripts/generate.rb <providers_dir>
#
# 生成:
#   catalog/providers.json                       -> 规范化后的规范数据 (snake_case)
#   typescript/src/generated/catalog.ts          -> TS 数据 (共享 snake_case 格式的 CATALOG_CONFIG)
#   python/src/routerplus/catalog.json           -> Python 包数据 (snake_case)
#   rust/data/catalog.json                       -> Rust crate 内嵌数据 (snake_case)
#
# 所有字符串在写出前都会做品牌归一化：去除旧品牌名与图标字段，统一为 routerplus。

require 'yaml'
require 'json'
require 'fileutils'

ROOT = File.expand_path('..', __dir__)
SRC_DIR = ARGV[0] || ENV['ROUTERPLUS_PROVIDERS_DIR']

LANGS = %w[zh zh-Hant en ja].freeze

TOP_KEYS = %w[
  id display_name description homepage docs_url api_key_url compatibility
  compatibility_notes category url_params endpoints default_endpoint auth
  required_headers forward_headers model_discovery balance_discovery
  expose_reasoning default_reasoning_effort inject_missing_thinking_placeholder
  server_tools
].freeze
ENDPOINT_KEYS = %w[
  id label description base_url messages_path path region billing protocol
  example_models headers systemone_wire family transport api_style auth
  source_url verified_at
].freeze
MD_KEYS = %w[enabled path url cache_ttl_hours example_models envelope].freeze
BALANCE_KEYS = %w[enabled url method parser cache_ttl_minutes json].freeze

def fail!(msg)
  abort "generate.rb: #{msg}"
end

BRAND_NAME = 'routerplus'
UPSTREAM_BRAND = /cc[-_]?router/i

# Rewrite any upstream brand references (names, domains) to the routerplus brand.
def rebrand(value)
  case value
  when String
    value.gsub(UPSTREAM_BRAND, BRAND_NAME)
  when Array
    value.map { |item| rebrand(item) }
  when Hash
    value.each_with_object({}) { |(key, item), out| out[key] = rebrand(item) }
  else
    value
  end
end

def localized(value, path)
  return nil if value.nil?

  case value
  when String
    LANGS.to_h { |lang| [lang, value] }
  when Hash
    missing = LANGS - value.keys
    fail!("#{path}: missing language(s) #{missing.join(', ')}") unless missing.empty?
    unknown = value.keys - LANGS
    fail!("#{path}: unknown language key(s) #{unknown.join(', ')}") unless unknown.empty?
    LANGS.to_h { |lang| [lang, value[lang].to_s] }
  else
    fail!("#{path}: expected string or localized map, got #{value.class}")
  end
end

def string_list(value, path)
  return [] if value.nil?

  fail!("#{path}: expected array") unless value.is_a?(Array)
  value.map(&:to_s)
end

def string_map(value, path)
  return {} if value.nil?

  fail!("#{path}: expected map") unless value.is_a?(Hash)
  value.to_h { |k, v| [k.to_s, v.to_s] }
end

def normalize_url_param(raw, path)
  unknown = raw.keys - %w[id label placeholder pattern]
  warn "warning: #{path}: unknown key(s) #{unknown.join(', ')}" unless unknown.empty?
  %w[id label pattern].each { |k| fail!("#{path}: missing #{k}") if raw[k].nil? }
  {
    'id' => raw['id'].to_s,
    'label' => localized(raw['label'], "#{path}.label"),
    'placeholder' => localized(raw['placeholder'], "#{path}.placeholder"),
    'pattern' => raw['pattern'].to_s
  }
end

def normalize_endpoint(raw, path)
  unknown = raw.keys - ENDPOINT_KEYS
  warn "warning: #{path}: unknown key(s) #{unknown.join(', ')}" unless unknown.empty?
  %w[id label base_url].each { |k| fail!("#{path}: missing #{k}") if raw[k].nil? }
  endpoint_path = raw['path'].nil? ? raw['messages_path'] : raw['path']
  fail!("#{path}: missing path") if endpoint_path.nil?
  protocol = raw['protocol'].nil? ? 'messages' : raw['protocol'].to_s
  wire = raw['systemone_wire'].nil? ? 'standard' : raw['systemone_wire'].to_s
  auth = raw['auth']
  auth = nil if auth.nil?
  unless auth.nil?
    %w[type header_name].each { |k| fail!("#{path}.auth: missing #{k}") if auth[k].nil? }
    auth = {
      'type' => auth['type'].to_s,
      'header_name' => auth['header_name'].to_s,
      'header_format' => (auth['header_format'] || 'raw').to_s
    }
  end
  {
    'id' => raw['id'].to_s,
    'label' => localized(raw['label'], "#{path}.label"),
    'description' => localized(raw['description'], "#{path}.description"),
    'family' => (raw['family'] || 'chat').to_s,
    'transport' => (raw['transport'] || 'http').to_s,
    'base_url' => raw['base_url'].to_s,
    'path' => endpoint_path.to_s,
    'region' => raw['region']&.to_s,
    'billing' => raw['billing']&.to_s,
    'protocol' => protocol,
    'api_style' => raw['api_style']&.to_s,
    'auth' => auth,
    'example_models' => string_list(raw['example_models'], "#{path}.example_models"),
    'headers' => string_map(raw['headers'], "#{path}.headers"),
    'systemone_wire' => wire,
    'source_url' => raw['source_url']&.to_s,
    'verified_at' => raw['verified_at']&.to_s
  }
end

def normalize_balance(raw, path)
  return nil if raw.nil?

  unknown = raw.keys - BALANCE_KEYS
  warn "warning: #{path}: unknown key(s) #{unknown.join(', ')}" unless unknown.empty?
  %w[url parser].each { |k| fail!("#{path}: missing #{k}") if raw[k].nil? }
  json_spec = raw['json']
  unless json_spec.nil?
    unknown = json_spec.keys - %w[remaining used available divisor unit low_below]
    warn "warning: #{path}.json: unknown key(s) #{unknown.join(', ')}" unless unknown.empty?
    fail!("#{path}.json: missing remaining") if json_spec['remaining'].nil?
    fail!("#{path}.json: missing unit") if json_spec['unit'].nil?
    json_spec = {
      'remaining' => json_spec['remaining'],
      'used' => json_spec['used'],
      'available' => json_spec['available'],
      'divisor' => json_spec['divisor'],
      'unit' => json_spec['unit'],
      'low_below' => json_spec['low_below']
    }
  end
  {
    'enabled' => raw.key?('enabled') ? raw['enabled'] : true,
    'url' => raw['url'].to_s,
    'method' => raw['method'].nil? ? 'GET' : raw['method'].to_s,
    'parser' => raw['parser'].to_s,
    'cache_ttl_minutes' => raw['cache_ttl_minutes'].nil? ? 10 : Integer(raw['cache_ttl_minutes']),
    'json' => json_spec
  }
end

def normalize_provider(raw, file)
  # Icons reference the upstream app's asset set; the standalone catalog omits them.
  raw = raw.reject { |key, _| key == 'icon' }
  unknown = raw.keys - TOP_KEYS
  warn "warning: #{file}: unknown key(s) #{unknown.join(', ')}" unless unknown.empty?
  %w[id display_name compatibility endpoints auth].each do |k|
    fail!("#{file}: missing #{k}") if raw[k].nil?
  end
  auth = raw['auth']
  %w[type header_name header_format].each { |k| fail!("#{file}: missing auth.#{k}") if auth[k].nil? }

  md = raw['model_discovery'] || {}
  unknown = md.keys - MD_KEYS
  warn "warning: #{file}: unknown model_discovery key(s) #{unknown.join(', ')}" unless unknown.empty?

  endpoints = raw['endpoints']
  fail!("#{file}: endpoints must be a non-empty array") unless endpoints.is_a?(Array) && !endpoints.empty?

  {
    'id' => raw['id'].to_s,
    'display_name' => localized(raw['display_name'], "#{file}.display_name"),
    'description' => localized(raw['description'], "#{file}.description"),
    'homepage' => raw['homepage']&.to_s,
    'docs_url' => raw['docs_url']&.to_s,
    'api_key_url' => raw['api_key_url']&.to_s,
    'compatibility' => raw['compatibility'].to_s,
    'compatibility_notes' => localized(raw['compatibility_notes'], "#{file}.compatibility_notes"),
    'category' => raw['category'].nil? ? 'first_party' : raw['category'].to_s,
    'url_params' => (raw['url_params'] || []).each_with_index.map do |u, i|
      normalize_url_param(u, "#{file}.url_params[#{i}]")
    end,
    'endpoints' => endpoints.each_with_index.map { |e, i| normalize_endpoint(e, "#{file}.endpoints[#{i}]") },
    'default_endpoint' => raw['default_endpoint']&.to_s,
    'auth' => {
      'type' => auth['type'].to_s,
      'header_name' => auth['header_name'].to_s,
      'header_format' => auth['header_format'].to_s
    },
    'required_headers' => string_map(raw['required_headers'], "#{file}.required_headers"),
    'forward_headers' => string_list(raw['forward_headers'], "#{file}.forward_headers"),
    'model_discovery' => {
      'enabled' => md.key?('enabled') ? md['enabled'] : true,
      'path' => md.key?('path') ? md['path'].to_s : '/v1/models',
      'url' => md['url']&.to_s,
      'cache_ttl_hours' => md['cache_ttl_hours'].nil? ? 24 : Integer(md['cache_ttl_hours']),
      'example_models' => string_list(md['example_models'], "#{file}.model_discovery.example_models"),
      'envelope' => md['envelope']&.to_s
    },
    'balance_discovery' => normalize_balance(raw['balance_discovery'], "#{file}.balance_discovery"),
    'expose_reasoning' => raw.key?('expose_reasoning') ? raw['expose_reasoning'] : false,
    'default_reasoning_effort' => raw['default_reasoning_effort']&.to_s,
    'inject_missing_thinking_placeholder' => raw.key?('inject_missing_thinking_placeholder') ? raw['inject_missing_thinking_placeholder'] : false,
    'server_tools' => string_list(raw['server_tools'], "#{file}.server_tools")
  }
end

# --- main ---

fail!('usage: ruby scripts/generate.rb <providers_dir>') if SRC_DIR.nil? || SRC_DIR.empty?
fail!("providers dir not found: #{SRC_DIR}") unless File.directory?(SRC_DIR)
files = Dir.glob(File.join(SRC_DIR, '*.yaml')).sort
fail!("no provider yaml found in #{SRC_DIR}") if files.empty?

providers = files.map do |file|
  raw = rebrand(YAML.load_file(file))
  fail!("#{file}: top level must be a mapping") unless raw.is_a?(Hash)
  normalize_provider(raw, File.basename(file))
end

ids = providers.map { |p| p['id'] }
dups = ids.group_by { |id| id }.select { |_, list| list.length > 1 }.keys
fail!("duplicate provider id(s): #{dups.join(', ')}") unless dups.empty?

providers.sort_by! { |p| p['id'] }

catalog = {
  'schema_version' => 1,
  'source' => 'routerplus/provider-presets',
  'providers' => providers
}
catalog_json = "#{JSON.pretty_generate(catalog)}\n"

FileUtils.mkdir_p(File.join(ROOT, 'catalog'))
File.write(File.join(ROOT, 'catalog', 'providers.json'), catalog_json)

ts_dir = File.join(ROOT, 'typescript', 'src', 'generated')
FileUtils.mkdir_p(ts_dir)
ts_source = <<~TS
  // Generated by scripts/generate.rb from provider preset YAML files. Do not edit by hand.
  // Run `ruby scripts/generate.rb <providers_dir>` to refresh after provider configs change.
  // The payload uses the shared snake_case provider config format (schema_version 1).
  export const CATALOG_CONFIG: unknown = #{JSON.pretty_generate(catalog)};
TS
File.write(File.join(ts_dir, 'catalog.ts'), ts_source)

py_data_dir = File.join(ROOT, 'python', 'src', 'routerplus')
FileUtils.mkdir_p(py_data_dir)
File.write(File.join(py_data_dir, 'catalog.json'), catalog_json)

rust_data_dir = File.join(ROOT, 'rust', 'data')
FileUtils.mkdir_p(rust_data_dir)
File.write(File.join(rust_data_dir, 'catalog.json'), catalog_json)

# Regenerate the built-in Connection Catalog template from the catalog just written.
template_script = File.join(ROOT, 'scripts', 'generate-connection-template.rb')
system(RbConfig.ruby, template_script) || fail!('failed to generate connection template')

site_script = File.join(ROOT, 'scripts', 'build-site.rb')
system(RbConfig.ruby, site_script) || fail!('failed to build the static catalog site')

puts "generated #{providers.length} providers (#{providers.sum { |p| p['endpoints'].length }} endpoints)"
puts "  catalog/providers.json"
puts "  typescript/src/generated/catalog.ts"
puts "  python/src/routerplus/catalog.json"
puts "  rust/data/catalog.json"
puts "  catalog/connection-template.json (+ per-language connection template data)"

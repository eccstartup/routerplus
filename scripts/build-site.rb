#!/usr/bin/env ruby
# frozen_string_literal: true

# Build the static provider catalog published on GitHub Pages.
#
#   ruby scripts/build-site.rb
#
# Reads `catalog/providers.json` (the single source of truth) and writes:
#   site/catalog.json     – the catalog document applications fetch
#   site/manifest.json    – counts, SHA-256 and family summary
#   site/schemas/*.json   – the JSON Schemas for the shared config format
#   site/.nojekyll        – serve files verbatim on GitHub Pages
#
# `site/index.html` is a hand-written static browser for the same data and is
# not touched here. Run this script after editing catalog/providers.json (the
# generator scripts do it automatically).

require 'json'
require 'fileutils'
require 'digest'

ROOT = File.expand_path('..', __dir__)
CATALOG_PATH = File.join(ROOT, 'catalog', 'providers.json')
SCHEMA_DIR = File.join(ROOT, 'schema')
SITE_DIR = File.join(ROOT, 'site')

abort "build-site.rb: missing #{CATALOG_PATH}" unless File.file?(CATALOG_PATH)

catalog = JSON.parse(File.read(CATALOG_PATH))
providers = catalog['providers']
abort 'build-site.rb: catalog must contain a providers array' unless providers.is_a?(Array)

catalog_json = "#{JSON.pretty_generate(catalog)}\n"
FileUtils.mkdir_p(SITE_DIR)
File.write(File.join(SITE_DIR, 'catalog.json'), catalog_json)

families = Hash.new(0)
endpoints = 0
verified_dates = []
providers.each do |provider|
  provider.fetch('endpoints').each do |endpoint|
    endpoints += 1
    families[endpoint['family'] || 'chat'] += 1
    verified_dates << endpoint['verified_at'] if endpoint['verified_at'].is_a?(String)
  end
end

manifest = {
  'name' => 'routerplus-catalog',
  'schema_version' => catalog.fetch('schema_version', 1),
  'source' => catalog['source'],
  'catalog' => 'catalog.json',
  'catalog_sha256' => Digest::SHA256.hexdigest(catalog_json),
  'catalog_bytes' => catalog_json.bytesize,
  'provider_count' => providers.length,
  'endpoint_count' => endpoints,
  'families' => families.sort.to_h,
  'data_verified_at' => verified_dates.max,
  'generated_by' => 'scripts/build-site.rb'
}
File.write(File.join(SITE_DIR, 'manifest.json'), "#{JSON.pretty_generate(manifest)}\n")

schemas_dir = File.join(SITE_DIR, 'schemas')
FileUtils.mkdir_p(schemas_dir)
Dir[File.join(SCHEMA_DIR, '*.json')].sort.each do |schema|
  FileUtils.cp(schema, File.join(schemas_dir, File.basename(schema)))
end

File.write(File.join(SITE_DIR, '.nojekyll'), '')

puts "built site from #{providers.length} providers (#{endpoints} endpoints)"
puts '  site/catalog.json'
puts '  site/manifest.json'
puts '  site/schemas/*.json'

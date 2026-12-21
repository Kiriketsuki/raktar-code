// The manifest, ktemplate.json: the toggle tree, the presets, the canonical
// form, the toggle rules and the validation rules V1 to V9.
// Contract: docs/specs/todo/modular-toggles-spec.md, sections Manifest,
// Presets and Validation.

import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const MANIFEST_FILE = 'ktemplate.json'

// The default templateRef is the tag of the running package. The owner tags a
// release with the version of package.json, so init needs no --template-ref.
const PACKAGE_JSON = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'package.json')
export const PACKAGE_VERSION = JSON.parse(readFileSync(PACKAGE_JSON, 'utf8')).version
export const DEFAULT_TEMPLATE_REF = `v${PACKAGE_VERSION}`
export const PRESET_NAMES = Object.freeze(['minimal', 'standard', 'agentic'])

const setting = (def, type, values) => Object.freeze({ def, type, values })
const bool = (def) => Object.freeze({ kind: 'bool', def })
const choice = (values, def, onDefault) => Object.freeze({ kind: 'enum', values, def, onDefault })
const object = (def, settings = {}, children = {}) => Object.freeze({ kind: 'object', def, settings, children })
const group = (children) => Object.freeze({ kind: 'group', children })

// The toggle tree in schema order. The default of each toggle is its "true"
// value, so the harness defaults are the agentic values (spec, Toggle forms).
export const TREE = Object.freeze({
  ci: object(true, { run: setting([], 'string[]'), runsOn: setting('ubuntu-latest', 'string') }),
  release: object(true, { scheme: setting('semver', 'enum', ['semver', 'calver']) }),
  branching: choice(['local', 'legacy-action', 'off'], 'local', 'local'),
  hierarchy: object(true, { skin: setting('legacy', 'enum', ['legacy', 'industry']) }),
  harness: object(true, {}, {
    agentsMd: object(true, { maxLines: setting(60, 'integer') }),
    fitness: object(true, { maxFileLines: setting(800, 'integer'), requireDenyList: setting(false, 'boolean') }),
    immutableVerifier: object(true, {
      code: setting(['src/**', 'scripts/**'], 'string[]'),
      verifier: setting(['test/fixtures/**', '**/*.golden', 'fitness/**'], 'string[]'),
      approveLabel: setting('verifier-change-ok', 'string'),
    }),
    testSizes: object(true, {}, {
      small: object(true, { cmd: setting('npm run test:small', 'string'), budgetSeconds: setting(10, 'number') }),
      medium: object(true, { cmd: setting('npm run test:medium', 'string'), select: setting('tia', 'enum', ['tia', 'all']) }),
      large: object(true, { cmd: setting('npm run test:large', 'string') }),
    }),
    sim: bool(true),
    entropySweep: object(true, { staleDays: setting(7, 'integer') }),
    adapters: group({ cos: bool(true), t3Owner: bool(true), skiss: bool(true), kifune: bool(true), kimemory: bool(true) }),
  }),
  steLint: choice(['off', 'local', 'ci'], 'local', 'local'),
  docs: bool(false),
  publish: group({ docker: bool(false), npm: bool(false) }),
})

export class ManifestError extends Error {
  constructor(lines) {
    super(lines.join('\n'))
    this.lines = lines
  }
}

const isObj = (x) => x !== null && typeof x === 'object' && !Array.isArray(x)
const clone = (x) => structuredClone(x)

// Builds the default value of a node: its "true" form for a toggle.
function defaultOf(node, on = node.def) {
  if (node.kind === 'bool') return on
  if (node.kind === 'enum') return on === false ? 'off' : on === true ? node.def : on
  if (node.kind === 'group') return Object.fromEntries(Object.entries(node.children).map(([k, c]) => [k, defaultOf(c)]))
  const out = { enabled: on }
  for (const [k, s] of Object.entries(node.settings)) out[k] = clone(s.def)
  for (const [k, c] of Object.entries(node.children)) out[k] = defaultOf(c)
  return out
}

// Converts shorthand to the canonical form and puts keys in schema order.
// Unknown keys stay, so that validation can name them.
function canonicalNode(node, value) {
  if (node.kind === 'bool' || node.kind === 'enum') {
    if (node.kind === 'enum' && typeof value === 'boolean') return value ? node.onDefault : 'off'
    return value === undefined ? defaultOf(node) : value
  }
  if (node.kind === 'group') {
    const src = isObj(value) ? value : {}
    return orderedWithExtras(src, Object.entries(node.children).map(([k, c]) => [k, canonicalNode(c, src[k])]))
  }
  if (typeof value === 'boolean') return defaultOf(node, value)
  if (!isObj(value)) return value === undefined ? defaultOf(node) : value
  const entries = [['enabled', value.enabled ?? true]]
  for (const [k, s] of Object.entries(node.settings)) entries.push([k, value[k] === undefined ? clone(s.def) : value[k]])
  for (const [k, c] of Object.entries(node.children)) entries.push([k, canonicalNode(c, value[k])])
  return orderedWithExtras(value, entries)
}

function orderedWithExtras(src, entries) {
  const known = new Set(entries.map(([k]) => k))
  return Object.fromEntries([...entries, ...Object.entries(src).filter(([k]) => !known.has(k))])
}

export function canonical(raw) {
  const m = isObj(raw) ? raw : {}
  const out = {}
  if (m.$schema !== undefined) out.$schema = m.$schema
  out.v = m.v ?? 1
  out.preset = m.preset
  out.templateRef = m.templateRef ?? DEFAULT_TEMPLATE_REF
  const mods = isObj(m.modules) ? m.modules : {}
  out.modules = orderedWithExtras(mods, Object.entries(TREE).map(([k, n]) => [k, canonicalNode(n, mods[k])]))
  const keep = isObj(m.keep) ? m.keep : {}
  out.keep = { files: keep.files ?? [], remote: keep.remote ?? [] }
  for (const [k, v] of Object.entries(m)) if (!(k in out)) out[k] = v
  return out
}

export function schemaUrl(ref) {
  return `https://raw.githubusercontent.com/Kiriketsuki/kTemplate/${ref}/schemas/ktemplate.schema.json`
}

export function presetManifest(name, templateRef = DEFAULT_TEMPLATE_REF) {
  if (!PRESET_NAMES.includes(name)) throw new ManifestError([`V1 preset must be one of: ${PRESET_NAMES.join(', ')}.`])
  const modules = canonical({}).modules
  if (name !== 'agentic') {
    modules.harness.enabled = false
    modules.steLint = 'off'
  } else {
    modules.steLint = 'ci'
  }
  if (name === 'minimal') modules.hierarchy.enabled = false
  return canonical({ $schema: schemaUrl(templateRef), v: 1, preset: name, templateRef, modules })
}

// Finds the node of a dotted path. Returns { node, parentNode, key, isSetting }.
export function nodeAt(path) {
  const parts = path.split('.')
  let node = { kind: 'group', children: TREE }
  for (let i = 0; i < parts.length; i++) {
    const key = parts[i]
    const children = node.children ?? {}
    if (key in children) {
      node = children[key]
      continue
    }
    if (i === parts.length - 1 && node.settings && key in node.settings) {
      return { node: node.settings[key], isSetting: true }
    }
    return null
  }
  return { node, isSetting: false }
}

export function getAt(manifest, path) {
  return path.split('.').reduce((v, k) => (isObj(v) ? v[k] : undefined), manifest.modules)
}

function setAt(manifest, path, value) {
  const next = clone(manifest)
  const parts = path.split('.')
  const parent = parts.slice(0, -1).reduce((v, k) => v[k], next.modules)
  parent[parts[parts.length - 1]] = value
  return next
}

// A toggle is on when its own value and every ancestor toggle are on.
export function isOn(manifest, path) {
  if (manifest === null) return false
  const parts = path.split('.')
  let node = { kind: 'group', children: TREE }
  let value = manifest.modules
  for (const key of parts) {
    node = node.children?.[key]
    value = isObj(value) ? value[key] : undefined
    if (node === undefined) return false
    if (!toggleOn(node, value)) return false
  }
  return true
}

function toggleOn(node, value) {
  if (node.kind === 'group') return true
  if (node.kind === 'bool') return value === true
  if (node.kind === 'enum') return value !== undefined && value !== 'off' && value !== false
  return value === true || (isObj(value) && value.enabled === true)
}

// Applies "toggle <path> on|off|<value>". Returns a new canonical manifest.
// It never changes "preset" (spec, Toggle forms).
export function toggle(manifest, path, value) {
  const at = nodeAt(path)
  if (at === null) throw new ManifestError([`V1 unknown module "${path}".`])
  const { node, isSetting } = at
  if (isSetting) {
    if (node.type === 'enum' && !node.values.includes(value)) {
      throw new ManifestError([`V1 ${path} must be one of: ${node.values.join(', ')}.`])
    }
    return canonical(setAt(manifest, path, coerceSetting(node, path, value)))
  }
  if (node.kind === 'group') throw new ManifestError([`V1 "${path}" is a group. Toggle one of its members.`])
  if (node.kind === 'object') {
    if (value !== 'on' && value !== 'off') throw new ManifestError([`V1 "${path}" takes on or off.`])
    const current = canonicalNode(node, getAt(manifest, path))
    return canonical(setAt(manifest, path, { ...current, enabled: value === 'on' }))
  }
  if (node.kind === 'bool') {
    if (value !== 'on' && value !== 'off') throw new ManifestError([`V1 "${path}" takes on or off.`])
    return canonical(setAt(manifest, path, value === 'on'))
  }
  if (value === 'on') {
    const fromPreset = manifest.preset && PRESET_NAMES.includes(manifest.preset) ? getAt(presetManifest(manifest.preset), path) : 'off'
    return canonical(setAt(manifest, path, fromPreset === 'off' ? node.onDefault : fromPreset))
  }
  if (!node.values.includes(value)) throw new ManifestError([`V1 "${path}" takes: on, ${node.values.join(', ')}.`])
  return canonical(setAt(manifest, path, value))
}

// A setting value from the command line arrives as text. This turns it into
// the type of the setting, so "toggle ci.run" stores a list and not a string.
// A list takes a JSON array, or one item as plain text.
export function coerceSetting(node, path, value) {
  if (typeof value !== 'string') return value
  if (node.type === 'string[]') {
    if (!value.trimStart().startsWith('[')) return [value]
    try {
      return JSON.parse(value)
    } catch {
      throw new ManifestError([`V1 ${path} takes a JSON array of strings, for example ["npm ci","npm test"].`])
    }
  }
  if (node.type === 'integer' || node.type === 'number') return /^\d+(\.\d+)?$/.test(value) ? Number(value) : value
  if (node.type === 'boolean') return value === 'true' ? true : value === 'false' ? false : value
  return value
}

// V1: the manifest matches the schema. Returns error lines.
function schemaErrors(m) {
  const errors = []
  if (!isObj(m)) return ['V1 the manifest must be a JSON object.']
  const top = new Set(['$schema', 'v', 'preset', 'templateRef', 'modules', 'keep'])
  for (const k of Object.keys(m)) if (!top.has(k)) errors.push(`V1 unknown top-level key "${k}".`)
  if (m.v !== 1) errors.push('V1 "v" must be 1.')
  if (!PRESET_NAMES.includes(m.preset)) errors.push(`V1 "preset" must be one of: ${PRESET_NAMES.join(', ')}.`)
  if (typeof m.templateRef !== 'string' || !/^v\d+\.\d+\.\d+$/.test(m.templateRef)) {
    errors.push('V1 "templateRef" must be a tag of the form vX.Y.Z.')
  }
  if (!isObj(m.modules)) return [...errors, 'V1 "modules" must be an object.']
  walk({ kind: 'group', children: TREE }, m.modules, 'modules', errors)
  const keep = m.keep ?? {}
  if (!isObj(keep) || !Array.isArray(keep.files ?? []) || !Array.isArray(keep.remote ?? [])) {
    errors.push('V1 "keep" must hold the lists "files" and "remote".')
  }
  return errors
}

function walk(node, value, where, errors) {
  if (node.kind === 'bool') {
    if (typeof value !== 'boolean') errors.push(`V1 ${where} must be true or false.`)
    return
  }
  if (node.kind === 'enum') {
    if (!node.values.includes(value)) errors.push(`V1 ${where} must be one of: ${node.values.join(', ')}.`)
    return
  }
  if (typeof value === 'boolean' && node.kind === 'object') return
  if (!isObj(value)) {
    errors.push(`V1 ${where} must be an object.`)
    return
  }
  const allowed = new Set([...(node.kind === 'object' ? ['enabled'] : []), ...Object.keys(node.settings ?? {}), ...Object.keys(node.children)])
  for (const k of Object.keys(value)) if (!allowed.has(k)) errors.push(`V1 unknown key ${where}.${k}.`)
  if (node.kind === 'object' && typeof value.enabled !== 'boolean') errors.push(`V1 ${where}.enabled must be true or false.`)
  for (const [k, s] of Object.entries(node.settings ?? {})) settingErrors(s, value[k], `${where}.${k}`, errors)
  for (const [k, c] of Object.entries(node.children)) {
    if (value[k] === undefined) errors.push(`V1 ${where}.${k} is missing.`)
    else walk(c, value[k], `${where}.${k}`, errors)
  }
}

function settingErrors(s, v, where, errors) {
  const ok = {
    string: typeof v === 'string',
    number: typeof v === 'number' && v > 0,
    integer: Number.isInteger(v) && v > 0,
    boolean: typeof v === 'boolean',
    'string[]': Array.isArray(v) && v.every((x) => typeof x === 'string'),
    enum: s.values?.includes(v),
  }[s.type]
  if (!ok) errors.push(`V1 ${where} must be ${s.type === 'enum' ? `one of: ${s.values.join(', ')}` : `a ${s.type}`}.`)
}

// Runs V1 to V9. Returns { errors, warnings }. tagExists answers V9 when it can.
export function validate(m, { tagExists = () => null } = {}) {
  const errors = schemaErrors(m)
  const warnings = []
  if (errors.length > 0) return { errors, warnings }
  const on = (p) => isOn(m, p)
  if (m.modules.steLint === 'ci' && !on('ci')) errors.push('V2 steLint "ci" needs ci on.')
  if ((on('publish.docker') || on('publish.npm')) && !on('release')) errors.push('V3 publish.docker and publish.npm need release on.')
  if (on('harness.sim') && !on('harness.adapters.kimemory')) errors.push('V4 harness.sim needs harness.adapters.kimemory.')
  if (on('harness.testSizes.large') && !on('harness.adapters.kifune')) errors.push('V5 harness.testSizes.large needs harness.adapters.kifune.')
  if (on('harness.entropySweep') && !on('harness.adapters.t3Owner')) errors.push('V6 harness.entropySweep needs harness.adapters.t3Owner.')
  if (!on('ci') && ['harness.testSizes.medium', 'harness.fitness', 'harness.immutableVerifier'].some(on)) {
    warnings.push('V7 the medium, fitness and verifier jobs need ci on. They run only in the hook or by hand.')
  }
  const harness = m.modules.harness
  if (harness.enabled === false && JSON.stringify(harness) !== JSON.stringify(defaultOf(TREE.harness, false))) {
    warnings.push('V8 harness is off, so its sub-toggles have no effect.')
  }
  const tag = tagExists(m.templateRef)
  if (tag === false) errors.push(`V9 templateRef "${m.templateRef}" is not a kTemplate tag.`)
  if (tag === null) warnings.push(`V9 templateRef "${m.templateRef}" not verified. Run check --remote to confirm the tag.`)
  return { errors, warnings }
}

// Lists the toggles that differ from the named preset, as "diverged" lines.
export function diverged(m) {
  if (!PRESET_NAMES.includes(m.preset)) return []
  const base = presetManifest(m.preset, m.templateRef)
  const out = []
  const visit = (a, b, where) => {
    if (isObj(a) && isObj(b)) {
      for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) visit(a[k], b[k], where ? `${where}.${k}` : k)
    } else if (JSON.stringify(a) !== JSON.stringify(b)) {
      out.push(`diverged ${where}: ${JSON.stringify(a)} (preset ${m.preset}: ${JSON.stringify(b)})`)
    }
  }
  visit(m.modules, base.modules, '')
  return out
}

export function serialize(m) {
  return `${JSON.stringify(canonical(m), null, 2)}\n`
}

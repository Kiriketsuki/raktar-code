// @size small
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { DEFAULT_TEMPLATE_REF, ManifestError, canonical, diverged, isOn, presetManifest, serialize, toggle, validate } from '../../scripts/lib/manifest.mjs'

const errorsOf = (m) => validate(m).errors.map((e) => e.split(' ')[0])

test('every preset is valid and uses the canonical object form', () => {
  for (const name of ['minimal', 'standard', 'agentic']) {
    const m = presetManifest(name)
    assert.deepEqual(validate(m).errors, [], name)
    assert.equal(m.templateRef, DEFAULT_TEMPLATE_REF)
    assert.equal(typeof m.modules.harness, 'object')
    assert.equal(typeof m.modules.harness.enabled, 'boolean')
  }
})

// The default ref is the tag of the running package. This test reads
// package.json on its own, so a release that bumps only one side fails here.
test('the default templateRef equals v plus the package.json version', () => {
  const root = new URL('../../', import.meta.url)
  const { version } = JSON.parse(readFileSync(new URL('package.json', root), 'utf8'))
  assert.match(version, /^\d+\.\d+\.\d+$/)
  assert.equal(DEFAULT_TEMPLATE_REF, `v${version}`)
  assert.equal(presetManifest('standard').templateRef, `v${version}`)
  assert.equal(canonical({}).templateRef, `v${version}`)
  const schema = JSON.parse(readFileSync(new URL('schemas/ktemplate.schema.json', root), 'utf8'))
  assert.ok(schema.$id.includes(`/kTemplate/v${version}/`), 'the schema $id names the same tag')
})

test('an explicit templateRef overrides the default', () => {
  assert.equal(presetManifest('standard', 'v9.9.9').templateRef, 'v9.9.9')
  assert.equal(canonical({ templateRef: 'v1.2.3' }).templateRef, 'v1.2.3')
})

test('the presets match the spec table', () => {
  const minimal = presetManifest('minimal')
  const standard = presetManifest('standard')
  const agentic = presetManifest('agentic')
  assert.equal(isOn(minimal, 'hierarchy'), false)
  assert.equal(isOn(standard, 'hierarchy'), true)
  assert.equal(isOn(standard, 'harness'), false)
  assert.equal(standard.modules.steLint, 'off')
  assert.equal(agentic.modules.steLint, 'ci')
  for (const p of ['harness.sim', 'harness.testSizes.large', 'harness.adapters.cos', 'harness.entropySweep']) assert.ok(isOn(agentic, p), p)
  for (const m of [minimal, standard, agentic]) {
    assert.ok(isOn(m, 'ci'))
    assert.ok(isOn(m, 'release'))
    assert.equal(m.modules.branching, 'local')
    assert.equal(isOn(m, 'docs'), false)
  }
})

test('a sub-toggle is on only when every ancestor is on', () => {
  const m = toggle(presetManifest('agentic'), 'harness', 'off')
  assert.equal(m.modules.harness.sim, true)
  assert.equal(isOn(m, 'harness.sim'), false)
})

test('off then on gives the same manifest bytes', () => {
  for (const [path, preset] of [['harness', 'agentic'], ['steLint', 'agentic'], ['branching', 'standard'], ['hierarchy', 'standard'], ['harness.testSizes.small', 'agentic']]) {
    const m = presetManifest(preset)
    assert.equal(serialize(toggle(toggle(m, path, 'off'), path, 'on')), serialize(m), path)
  }
})

test('enum on takes the preset value, or the module default when the preset has it off', () => {
  assert.equal(toggle(presetManifest('standard'), 'steLint', 'on').modules.steLint, 'local')
  assert.equal(toggle(toggle(presetManifest('agentic'), 'steLint', 'off'), 'steLint', 'on').modules.steLint, 'ci')
})

test('toggle never changes the preset field and returns a new object', () => {
  const m = presetManifest('standard')
  const next = toggle(m, 'docs', 'on')
  assert.equal(next.preset, 'standard')
  assert.equal(m.modules.docs, false)
})

test('a hand-written bool for an object module becomes the object form', () => {
  const m = canonical({ ...presetManifest('minimal'), modules: { ...presetManifest('minimal').modules, harness: true } })
  assert.equal(m.modules.harness.enabled, true)
  assert.equal(m.modules.harness.agentsMd.maxLines, 60)
})

test('V1 to V6 catch each broken rule', () => {
  const agentic = presetManifest('agentic')
  assert.ok(errorsOf({ ...agentic, extra: 1 }).includes('V1'))
  assert.ok(errorsOf({ ...agentic, templateRef: 'main' }).includes('V1'))
  assert.ok(errorsOf(toggle(agentic, 'ci', 'off')).includes('V2'))
  assert.ok(errorsOf(toggle(toggle(presetManifest('standard'), 'release', 'off'), 'publish.npm', 'on')).includes('V3'))
  assert.ok(errorsOf(toggle(agentic, 'harness.adapters.kimemory', 'off')).includes('V4'))
  assert.ok(errorsOf(toggle(agentic, 'harness.adapters.kifune', 'off')).includes('V5'))
  assert.ok(errorsOf(toggle(agentic, 'harness.adapters.t3Owner', 'off')).includes('V6'))
})

test('V7 and V8 warn and do not stop', () => {
  const noCi = toggle(toggle(presetManifest('agentic'), 'steLint', 'off'), 'ci', 'off')
  assert.deepEqual(validate(noCi).errors, [])
  assert.ok(validate(noCi).warnings.some((w) => w.startsWith('V7')))
  const subOn = toggle(presetManifest('standard'), 'harness.sim', 'off')
  assert.ok(validate(subOn).warnings.some((w) => w.startsWith('V8')))
  assert.ok(!validate(presetManifest('standard')).warnings.some((w) => w.startsWith('V8')))
})

test('V9 fails for a missing tag, and warns when the tag cannot be checked', () => {
  const m = presetManifest('minimal')
  assert.ok(validate(m, { tagExists: () => false }).errors.some((e) => e.startsWith('V9')))
  assert.ok(validate(m, { tagExists: () => null }).warnings.some((w) => w.startsWith('V9')))
  assert.deepEqual(validate(m, { tagExists: () => true }).errors, [])
})

test('an unknown module, a group or a bad value is a manifest error', () => {
  const m = presetManifest('standard')
  assert.throws(() => toggle(m, 'nope', 'on'), ManifestError)
  assert.throws(() => toggle(m, 'publish', 'on'), ManifestError)
  assert.throws(() => toggle(m, 'steLint', 'loud'), ManifestError)
  assert.throws(() => toggle(m, 'hierarchy.skin', 'manga'), ManifestError)
})

test('diverged lists each toggle that differs from the preset', () => {
  const m = toggle(presetManifest('standard'), 'docs', 'on')
  assert.deepEqual(diverged(m), ['diverged docs: true (preset standard: false)'])
})

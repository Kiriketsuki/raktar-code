// @size small
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { CATALOG } from '../../scripts/lib/modules.mjs'
import { convertV0, isV0, toSkissMap, validateHierarchy } from '../../scripts/lib/hierarchy.mjs'

const read = (rel) => JSON.parse(readFileSync(join(CATALOG, rel), 'utf8'))
const legacy = () => read('skins/legacy.json')
const fixture = (name) => JSON.parse(readFileSync(new URL(`../fixtures/hierarchy/${name}`, import.meta.url), 'utf8'))

test('both shipped skins are valid', () => {
  for (const rel of ['skins/legacy.json', 'skins/industry.json']) {
    assert.deepEqual(validateHierarchy(read(rel)), [], rel)
  }
})

test('the industry skin names feature "Story" and keeps the canonical id', () => {
  const industry = read('skins/industry.json')
  assert.equal(industry.levels.feature.name, 'Story')
  assert.equal(industry.levels.feature.label, 'story')
  assert.ok('feature' in industry.levels)
})

test('a skin with a missing level names that level', () => {
  const doc = legacy()
  delete doc.levels.feature
  const reasons = validateHierarchy(doc)
  assert.ok(reasons.some((r) => r.includes('"feature"') && r.includes('missing')), reasons.join('\n'))
})

test('a repeated display name fails', () => {
  const doc = legacy()
  doc.levels.task.name = 'Epic'
  assert.ok(validateHierarchy(doc).some((r) => r.includes('repeats')))
})

test('a prefix that differs from its id fails', () => {
  const doc = legacy()
  doc.levels.feature.prefix = 'story'
  assert.ok(validateHierarchy(doc).some((r) => r.includes('prefix')))
})

test('a parent cycle fails', () => {
  const doc = legacy()
  doc.levels.milestone.parents = ['task']
  assert.ok(validateHierarchy(doc).some((r) => r.includes('cycle')))
})

test('a level in the wrong store fails', () => {
  const doc = legacy()
  doc.levels.saga.store = 'issue'
  assert.ok(validateHierarchy(doc).some((r) => r.includes('store')))
})

test('epic and saga are valid commit types, and a repeated or odd type fails', () => {
  const doc = legacy()
  assert.ok(doc.commitTypes.includes('epic') && doc.commitTypes.includes('saga'))
  assert.deepEqual(validateHierarchy(doc), [])
  doc.commitTypes = [...doc.commitTypes, 'epic']
  assert.ok(validateHierarchy(doc).some((r) => r.includes('repeated')))
  doc.commitTypes = ['feat', 'Task']
  assert.ok(validateHierarchy(doc).some((r) => r.includes('"Task"')))
})

test('an unknown level id fails', () => {
  const doc = legacy()
  doc.levels.arc = { name: 'Arc', store: 'issue' }
  assert.ok(validateHierarchy(doc).some((r) => r.includes('"arc"')))
})

test('the skiss export equals the skiss map for both skins', () => {
  const skiss = fixture('skiss-map.json')
  assert.deepEqual(toSkissMap(read('skins/legacy.json')), skiss.skins.legacy)
  assert.deepEqual(toSkissMap(read('skins/industry.json')), skiss.skins.industry)
})

test('D8 converts a v0 sKiss file and adds the repo level', () => {
  const v0 = fixture('skiss-map.json')
  assert.ok(isV0(v0))
  for (const skin of ['legacy', 'industry']) {
    const doc = convertV0(v0, skin, read(`skins/${skin}.json`))
    assert.deepEqual(validateHierarchy(doc), [], skin)
    assert.equal(doc.levels.repo.name, 'Repository')
    assert.deepEqual(toSkissMap(doc), v0.skins[skin])
  }
})

test('D8 keeps a custom v0 name', () => {
  const v0 = { skins: { legacy: { ...fixture('skiss-map.json').skins.legacy, task: 'Chore' } } }
  assert.equal(convertV0(v0, 'legacy', read('skins/legacy.json')).levels.task.name, 'Chore')
})

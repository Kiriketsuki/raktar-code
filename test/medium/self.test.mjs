// @size medium
// The module holds itself to its own rules: no hygiene hit in its own files,
// a schema in step with the toggle tree, and a check that stays under 2 s.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { runCheck } from '../../scripts/lib/check.mjs'
import { scanFiles } from '../../scripts/lib/hygiene.mjs'
import { TREE } from '../../scripts/lib/manifest.mjs'
import { KILINT_STUB, ROOT, presetRepo, removeDir } from '../helpers/repo.mjs'

const OWN_DIRS = ['scripts/lib', 'skins', 'schemas', 'templates', 'test', 'docs/harness']
const OWN_FILES = ['scripts/ktemplate.mjs']

function walk(rel) {
  return readdirSync(join(ROOT, rel), { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(`${rel}/${e.name}`) : [`${rel}/${e.name}`],
  )
}

const made = []
after(() => made.forEach(removeDir))

test('the files of this module hold no hygiene hit', () => {
  const files = [...OWN_DIRS.flatMap(walk), ...OWN_FILES].map((p) => ({ path: p, text: readFileSync(join(ROOT, p), 'utf8') }))
  assert.ok(files.length > 30)
  assert.deepEqual(scanFiles(files, { terms: [] }).hits, [])
})

test('the manifest schema lists every module of the toggle tree', () => {
  const schema = JSON.parse(readFileSync(join(ROOT, 'schemas/ktemplate.schema.json'), 'utf8'))
  assert.deepEqual(Object.keys(schema.properties.modules.properties), Object.keys(TREE))
  const harness = schema.properties.modules.properties.harness.oneOf[1].properties
  assert.deepEqual(Object.keys(harness).filter((k) => k !== 'enabled'), Object.keys(TREE.harness.children))
})

test('check on an agentic repo finishes in under 2 s', () => {
  const dir = presetRepo('agentic', 'timing')
  made.push(dir)
  const env = { ...process.env, KILINT_BIN: KILINT_STUB, KTEMPLATE_DENY_FILE: '', KTEMPLATE_DENY: '' }
  runCheck(dir, { env })
  const r = runCheck(dir, { env })
  assert.equal(r.code, 0, r.lines.join('\n'))
  assert.ok(r.ms < 2000, `check took ${r.ms} ms`)
})

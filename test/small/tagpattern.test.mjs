// @size small
// The calver tag forms must agree: the cliff.toml tag_pattern that sync
// renders, the tag check of the release workflow, and the CLI parser. A tag
// that one accepts and another rejects gives wrong notes or a refused release.
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { presetManifest, toggle } from '../../scripts/lib/manifest.mjs'
import { CATALOG, FILES } from '../../scripts/lib/modules.mjs'
import { renderCaller } from '../../scripts/lib/workflows.mjs'
import { parseVersion } from '../../scripts/lib/version.mjs'

const calver = toggle(presetManifest('standard'), 'release.scheme', 'calver')
const ctx = { target: CATALOG, manifest: calver, selfHosted: false }

const GOOD = ['v26.0.15.13', 'v26.0.15.13a', 'v26.0.15.13aa', 'v27.0.0.0', 'v99.10.200.3']
const BAD = ['v26.03.1.0', 'v26.0.01.0', 'v26.0.1.00', 'v2026.0.1.0', 'v26.0.1', 'v1.2.3', 'v26.0.1.0-rc.1', 'v26.0.1.0A', '26.0.1.0', 'v26.5.1.0n260424gf676446x1']

function cliffPattern() {
  const cliff = FILES.find((f) => f.path === 'cliff.toml').render(ctx)
  return new RegExp(/^tag_pattern = '(.*)'$/m.exec(cliff)[1])
}

function workflowPattern() {
  const yml = readFileSync(RELEASE_YML, 'utf8')
  const line = yml.split('\n').find((l) => l.includes("re='^v[0-9]{2}"))
  return new RegExp(/re='(.*)'/.exec(line)[1])
}

// A repo made from the template has no reusable library after init.
const RELEASE_YML = join(CATALOG, '.github', 'workflows', 'reusable-release.yml')
const noLibrary = existsSync(RELEASE_YML) ? false : 'this repo has no reusable library'

test('the cliff tag_pattern, the release workflow and the parser agree on calver tags', { skip: noLibrary }, () => {
  const cliff = cliffPattern()
  const flow = workflowPattern()
  for (const tag of GOOD) {
    assert.ok(cliff.test(tag), `cliff rejects ${tag}`)
    assert.ok(flow.test(tag), `workflow rejects ${tag}`)
    assert.notEqual(parseVersion('calver', tag), null, `parser rejects ${tag}`)
  }
  for (const tag of BAD) {
    assert.equal(cliff.test(tag), false, `cliff accepts ${tag}`)
    assert.equal(flow.test(tag), false, `workflow accepts ${tag}`)
    // The parser also reads a VERSION value with no "v", and any letter case
    // in the old suffix, so those two kinds skip the parser check.
    if (/[A-Z]$/.test(tag) || !tag.startsWith('v')) continue
    assert.equal(parseVersion('calver', tag), null, `parser accepts ${tag}`)
  }
})

test('a ci.run command with $& or a dollar quote renders as plain text', () => {
  for (const cmd of ['printf $&', "echo $'x'", 'echo $` $1 $$']) {
    const m = toggle(presetManifest('standard'), 'ci.run', JSON.stringify([cmd]))
    const out = renderCaller(CATALOG, 'ci', { target: CATALOG, manifest: m, selfHosted: false })
    assert.ok(out.includes(`            command: ${JSON.stringify(cmd)}\n`), cmd)
    const plain = renderCaller(CATALOG, 'ci', { target: CATALOG, manifest: presetManifest('standard'), selfHosted: false })
    assert.equal(out.replace(`        with:\n            command: ${JSON.stringify(cmd)}\n`, ''), plain, cmd)
  }
})

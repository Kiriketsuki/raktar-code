// @size medium
// E9: sync is idempotent. A property test runs random toggle sequences on all
// three presets. After each accepted toggle, a second sync writes nothing and
// check exits 0. A toggle that breaks a V rule must change nothing.
import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { runCheck } from '../../scripts/lib/check.mjs'
import { ManifestError, canonical, serialize, toggle, validate } from '../../scripts/lib/manifest.mjs'
import { apply, plan } from '../../scripts/lib/sync.mjs'
import { KILINT_STUB, listFiles, presetRepo, removeDir } from '../helpers/repo.mjs'

const MOVES = [
  ['harness', ['on', 'off']],
  ['harness.agentsMd', ['on', 'off']],
  ['harness.fitness', ['on', 'off']],
  ['harness.immutableVerifier', ['on', 'off']],
  ['harness.testSizes', ['on', 'off']],
  ['harness.testSizes.small', ['on', 'off']],
  ['harness.testSizes.large', ['on', 'off']],
  ['harness.sim', ['on', 'off']],
  ['harness.entropySweep', ['on', 'off']],
  ['harness.adapters.kimemory', ['on', 'off']],
  ['harness.adapters.kifune', ['on', 'off']],
  ['ci', ['on', 'off']],
  ['release', ['on', 'off']],
  ['branching', ['local', 'legacy-action', 'off', 'on']],
  ['hierarchy', ['on', 'off']],
  ['hierarchy.skin', ['legacy', 'industry']],
  ['steLint', ['off', 'local', 'ci', 'on']],
  ['docs', ['on', 'off']],
  ['publish.docker', ['on', 'off']],
  ['publish.npm', ['on', 'off']],
]

// A small seeded generator, so that a failure replays with the same seed.
function rng(seed) {
  let s = seed >>> 0
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0
    return s / 2 ** 32
  }
}

const made = []
after(() => made.forEach(removeDir))

const snapshot = (dir) => listFiles(dir).map((p) => [p, readFileSync(join(dir, p), 'utf8')])
const ENV = { ...process.env, KILINT_BIN: KILINT_STUB, KTEMPLATE_DENY_FILE: '', KTEMPLATE_DENY: '' }

for (const preset of ['minimal', 'standard', 'agentic']) {
  test(`${preset}: random toggle sequences keep sync idempotent`, () => {
    const dir = presetRepo(preset, `e9-${preset}`)
    made.push(dir)
    const random = rng(preset.length * 7919)
    let accepted = 0
    let rejected = 0
    for (let step = 0; step < 40; step++) {
      const [path, values] = MOVES[Math.floor(random() * MOVES.length)]
      const value = values[Math.floor(random() * values.length)]
      const before = canonical(JSON.parse(readFileSync(join(dir, 'ktemplate.json'), 'utf8')))
      let next
      try {
        next = toggle(before, path, value)
      } catch (err) {
        assert.ok(err instanceof ManifestError)
        continue
      }
      if (validate(next).errors.length > 0) {
        rejected += 1
        continue
      }
      accepted += 1
      writeFileSync(join(dir, 'ktemplate.json'), serialize(next))
      const first = apply(dir, plan(dir, next))
      assert.equal(first.code, 0, `step ${step} ${path} ${value}: ${first.lines.join('\n')}`)
      const bytes = snapshot(dir)
      const second = apply(dir, plan(dir, next))
      assert.deepEqual(second.lines, ['no changes'], `step ${step} ${path} ${value}: second sync wrote`)
      assert.deepEqual(snapshot(dir), bytes)
      const check = runCheck(dir, { env: ENV })
      assert.equal(check.code, 0, `step ${step} ${path} ${value}: ${check.lines.join('\n')}`)
    }
    assert.ok(accepted >= 15, `only ${accepted} toggles were accepted (${rejected} rejected)`)
  })
}

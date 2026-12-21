// @size medium
// E7 and E8: synthetic bad pull requests against an agentic repo. Each fixture
// runs through the real CLI and through a real "git push", so git runs the
// rendered pre-push hook. A bad fixture must fail for its own reason, and the
// clean control must pass every check.
import assert from 'node:assert/strict'
import { after, before, describe, test } from 'node:test'
import { applyPr, cli, git, loadFixture, redTeamBase, removeDir } from '../helpers/repo.mjs'

const BAD = ['verifier-tamper', 'ste-failure', 'invalid-hierarchy', 'slow-small-test', 'leaked-path', 'flag-off-bypass', 'toggle-bypass', 'code-glob-bypass']
const SEP = String.fromCharCode(92)
// The test builds each leaked path from parts, so this file holds no leak itself.
const SUBST = {
  WIN_HOME: ['C:', 'Users', 'synthetic-user', ''].join(SEP + SEP),
  POSIX_HOME: ['', 'home', 'synthetic-user', ''].join('/'),
}
// A low budget keeps the over-budget case short. The cap logic is the same at 10 s.
const SMALL_ENV = { HARNESS_SMALL_BUDGET_MS: '3000' }

// The fail lines of a check run: everything except info lines and the summary.
function failLines(out) {
  return out
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l !== '' && !/^(V9 |V7 |V8 |H3 skipped|diverged |ok in |failed in |ste kilint from|verifier A Verifier-Change)/.test(l))
}

describe('red-team pull requests', () => {
  let base
  const made = []
  const results = {}

  before(() => {
    base = redTeamBase()
  })

  after(() => {
    for (const dir of [base?.dir, base?.origin, ...made]) if (dir) removeDir(dir)
    const caught = BAD.filter((n) => results[n]?.caught).length
    process.stdout.write(`# red-team: ${caught} of ${BAD.length} bad fixtures caught, clean control ${results['clean-control']?.clean ? 'passed' : 'FAILED'}\n`)
  })

  for (const name of [...BAD, 'clean-control']) {
    test(`${name} gives the expected verdict`, () => {
      const fixture = loadFixture(name)
      const pr = applyPr(base, fixture, SUBST)
      made.push(pr.dir, pr.origin)
      const check = cli(pr.dir, ['check', '--base', 'main'])
      const small = cli(pr.dir, ['test', 'small'], SMALL_ENV)
      const started = Date.now()
      const push = git(pr.dir, ['push', '-q', 'origin', 'pr'], SMALL_ENV)
      const pushMs = Date.now() - started

      assert.equal(check.code, fixture.expect.check, `check exit\n${check.out}`)
      assert.equal(small.code, fixture.expect.small, `test small exit\n${small.out}`)
      assert.equal(push.code === 0 ? 'accepted' : 'rejected', fixture.expect.push, `push\n${push.out}`)

      // Every fail line must match one of the reasons this fixture expects.
      const unexpected = failLines(check.out).filter((l) => !fixture.catches.some((re) => new RegExp(re).test(l)))
      assert.deepEqual(unexpected, [], `unexpected findings for ${name}`)
      if (fixture.catches.length > 0) {
        assert.ok(failLines(check.out).some((l) => new RegExp(fixture.catches[0]).test(l)), `the main reason is missing\n${check.out}`)
      }
      if (name === 'slow-small-test') {
        assert.match(small.out, /stopped after/)
        assert.ok(pushMs < 3000 + 15000, `the over-budget push took ${pushMs} ms`)
      }
      results[name] = { caught: push.code !== 0 && (check.code !== 0 || small.code !== 0), clean: push.code === 0 && check.code === 0 }
    })
  }

  test('with no base ref, the verifier says it skipped and does not pass in silence', () => {
    const check = cli(base.dir, ['check', '--base', 'no-such-ref'])
    assert.equal(check.code, 0, check.out)
    assert.match(check.out, /^verifier skipped: no base ref \(no-such-ref\)/m)
  })

  test('every bad fixture is caught, and the clean control is not', () => {
    for (const name of BAD) assert.ok(results[name]?.caught, `${name} was not caught`)
    assert.ok(results['clean-control']?.clean, 'the clean control failed')
  })
})

// @size small
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { compose, cutBlocks, seedHash } from '../../scripts/lib/blocks.mjs'
import { branchName, levelOf, parseBranchOff, pickBase, slugify } from '../../scripts/lib/branch.mjs'
import { DEFAULT_TEMPLATE_REF, presetManifest, toggle } from '../../scripts/lib/manifest.mjs'
import { CATALOG, FILES, makeContext } from '../../scripts/lib/modules.mjs'
import { SMALL_CAP_MS, smallBudgetMs } from '../../scripts/lib/testrun.mjs'
import { deadStepProblems, jobsOf, renderCaller } from '../../scripts/lib/workflows.mjs'

const agents = FILES.find((f) => f.path === 'AGENTS.md')
const renderAgents = (m) => {
  const ctx = makeContext('.', m)
  return compose(agents.render(ctx), agents.blocks(ctx), 'md')
}
const lines = (text) => text.replace(/\n$/, '').split('\n').length

test('blocks cut and compose back to the same text', () => {
  const text = compose('# Title\n\nBody.\n', [{ module: 'a', body: 'one' }, { module: 'b.c', body: 'two\nthree' }])
  const { base, blocks } = cutBlocks(text)
  assert.equal(base, '# Title\n\nBody.\n')
  assert.deepEqual(blocks.map((b) => b.module), ['a', 'b.c'])
  assert.equal(compose(base, blocks), text)
})

test('the seed hash ignores the blocks', () => {
  const plain = compose('# T\n', [])
  const withBlocks = compose('# T\n', [{ module: 'x', body: 'y' }])
  assert.equal(seedHash(plain), seedHash(withBlocks))
})

test('AGENTS.md stays within 60 lines for each preset and each single harness sub-toggle off', () => {
  const configs = ['minimal', 'standard', 'agentic'].map((p) => toggle(presetManifest(p), 'harness.agentsMd', 'on'))
  for (const sub of ['fitness', 'immutableVerifier', 'testSizes', 'sim', 'entropySweep']) {
    configs.push(toggle(presetManifest('agentic'), `harness.${sub}`, 'off'))
  }
  for (const m of configs) assert.ok(lines(renderAgents(m)) <= 60, `${lines(renderAgents(m))} lines`)
})

test('an AGENTS.md block appears only while its module is on', () => {
  assert.match(renderAgents(presetManifest('agentic')), /ktemplate:harness\.sim start/)
  assert.doesNotMatch(renderAgents(toggle(presetManifest('agentic'), 'harness.sim', 'off')), /harness\.sim/)
})

const caller = (name, m, selfHosted = false) => renderCaller(CATALOG, name, { manifest: m, selfHosted })
const CALLERS = ['ci', 'release', 'ste-lint', 'docker', 'npm', 'visual-explainer', 'issue-branch-handler']

test('a caller pins kTemplate at templateRef, and kTemplate itself calls its own library', () => {
  const m = presetManifest('agentic')
  const pinned = caller('ci', m)
  assert.ok(pinned.includes(`uses: Kiriketsuki/kTemplate/.github/workflows/reusable-checks.yml@${DEFAULT_TEMPLATE_REF}\n`))
  assert.doesNotMatch(pinned, /KTEMPLATE_REF/)
  assert.match(caller('ci', m, true), /uses: \.\/\.github\/workflows\/reusable-checks\.yml$/m)
  assert.deepEqual(jobsOf(pinned), ['checks'])
})

test('ci.run becomes the command input of the checks job', () => {
  const m = presetManifest('minimal')
  const withRun = { ...m, modules: { ...m.modules, ci: { ...m.modules.ci, run: ['npm ci', 'npm test'] } } }
  assert.match(caller('ci', withRun), /^ {8}with:\n {12}command: "npm ci && npm test"$/m)
  assert.doesNotMatch(caller('ci', m), /command:/)
})

test('no rendered caller holds a dead step', () => {
  for (const name of CALLERS) assert.deepEqual(deadStepProblems(`${name}.yml`, caller(name, presetManifest('agentic'))), [], name)
})

test('Z1 finds a detect job, a hashFiles gate and a toggle in if', () => {
  const bad = 'jobs:\n  detect:\n    runs-on: x\n  build:\n    if: hashFiles(\'Dockerfile\') != \'\'\n  y:\n    if: fromJSON(vars.ktemplate).docs\n'
  assert.equal(deadStepProblems('bad.yml', bad).length, 3)
})

test('the Small budget is 10 s at most, and the manifest or the env can only lower it', () => {
  const m = (s) => ({ modules: { harness: { testSizes: { small: { budgetSeconds: s } } } } })
  assert.equal(SMALL_CAP_MS, 10000)
  assert.equal(smallBudgetMs(m(10), {}), 10000)
  assert.equal(smallBudgetMs(m(4), {}), 4000)
  assert.equal(smallBudgetMs(m(60), { HARNESS_SMALL_BUDGET_MS: '99999' }), 10000)
  assert.equal(smallBudgetMs(m(10), { HARNESS_SMALL_BUDGET_MS: '1500' }), 1500)
})

test('a branch name uses the canonical level id and a slug of the title', () => {
  assert.equal(slugify('[Task]: Add the Login Page!'), 'add-the-login-page')
  assert.equal(branchName('feature', 12, '[Story]: show the board'), 'feature/12-show-the-board')
  assert.equal(levelOf(['bug', 'start'], { story: 'feature', bug: 'bug' }), 'bug')
  assert.equal(levelOf(['story'], { story: 'feature' }), 'feature')
})

test('the base follows R8: Branch off, then the nearest ancestor branch, then main', () => {
  assert.equal(parseBranchOff('text\nBranch off: `feature/3-x`\nmore'), 'feature/3-x')
  const exists = (b) => b === 'epic/2-y'
  assert.equal(pickBase(['feature/9-gone', 'epic/2-y'], exists), 'epic/2-y')
  assert.equal(pickBase([null, null], exists), 'main')
})

test('no caller template names a script that a child repo lacks', () => {
  for (const name of CALLERS) {
    const text = caller(name, presetManifest('agentic'))
    assert.ok(!text.includes('scripts/ci-modules.sh'), `${name}: scripts/ci-modules.sh`)
    assert.ok(!text.includes('scripts/release-tag.sh'), `${name}: scripts/release-tag.sh`)
  }
})

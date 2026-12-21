// @size small
// The remote branch rule of issue #24 and the E11 back-test on the fixtures.
// historical.txt holds the remote branch names of six repos with each slug
// letter masked to "a", because three repos are private. provider.txt holds the
// labelled positives: the three local t3/ names of kTemplate and synthetic names.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { test } from 'node:test'
import { BRANCH_TYPES, PROVIDER_PREFIXES, REF_ALLOW, REF_TYPES, isValidRemoteRef, remoteRefProblem } from '../../scripts/lib/branch.mjs'
import { branchRefProblems } from '../../scripts/lib/check.mjs'
import { CATALOG } from '../../scripts/lib/modules.mjs'

const lines = (rel) => readFileSync(join(CATALOG, rel), 'utf8').split('\n').filter(Boolean)
const historical = lines('test/fixtures/refs/historical.txt')
const provider = lines('test/fixtures/refs/provider.txt')

test('the pattern accepts issue branches and rejects the rest', () => {
  for (const ok of ['task/20-add-x', 'feature/7-y', 'bugfix/2-x', 'refs/heads/task/1-x', 'main', 'release/0.2.0', 'gh-pages']) {
    assert.ok(isValidRemoteRef(ok), ok)
  }
  for (const bad of ['t3/foo', 'claude/x', 'codex/20-x', 'copilot/task/7-y', 'task/abc', 'Task/20-x', 'task/20-Add', 'feat/no-number', 'wip']) {
    assert.ok(!isValidRemoteRef(bad), bad)
  }
})

test('a provider prefix fails even when the allowlist names it', () => {
  const allow = [...REF_ALLOW, ...PROVIDER_PREFIXES.map((p) => `${p}/`), 't3/x']
  for (const p of PROVIDER_PREFIXES) {
    assert.match(remoteRefProblem(`${p}/x`, { allow }), /provider prefix/)
    assert.ok(!isValidRemoteRef(`${p}/1-x`, { allow, types: [...REF_TYPES, p] }))
  }
})

test('REF_TYPES is the union of the skin ids, the commit types and the branch types', () => {
  const want = new Set(BRANCH_TYPES)
  for (const skin of ['legacy', 'industry']) {
    const doc = JSON.parse(readFileSync(join(CATALOG, `skins/${skin}.json`), 'utf8'))
    for (const id of [...Object.keys(doc.levels), ...Object.keys(doc.kinds), ...doc.commitTypes]) want.add(id)
  }
  assert.deepEqual([...REF_TYPES].sort(), [...want].sort())
})

test('the masked fixture holds no slug text', () => {
  const kept = new Set([...REF_TYPES, ...PROVIDER_PREFIXES, 'dependabot', 'renovate'])
  for (const name of historical) {
    if (['main', 'gh-pages', 'visual-explainer'].includes(name)) continue
    const [first, ...rest] = name.split('/')
    const tail = rest.length > 0 && kept.has(first) ? rest.join('/') : name
    assert.match(tail, /^[aA0-9./_-]+$/, name)
  }
})

test('E11: the back-test on the remote names gives the recorded matrix', () => {
  const flagged = historical.filter((n) => !isValidRemoteRef(n))
  assert.equal(historical.length, 235)
  assert.equal(historical.length - flagged.length, 231)
  // The four flags carry no issue number. Each one breaks the rule.
  assert.deepEqual(flagged.map((n) => n.split('/')[0]).sort(), ['chore', 'chore', 'ci', 'feat'])
})

test('E11: every labelled positive fails', () => {
  assert.equal(provider.length, 11)
  for (const name of provider) assert.ok(!isValidRemoteRef(name), name)
})

test('the hook group reads KT_PUSH_REFS, skips tags and deletions, and warns by default', () => {
  const refs = [
    'refs/heads/a 1111 refs/heads/t3/x 0000',
    'refs/heads/a 1111 refs/heads/task/1-x 0000',
    'refs/tags/v1 1111 refs/tags/v1 0000',
    '(delete) 0000000000000000000000000000000000000000 refs/heads/t3/old 2222',
  ].join('\n')
  const warn = branchRefProblems(CATALOG, { KT_PUSH_REFS: refs })
  assert.equal(warn.fails.length, 0)
  assert.equal(warn.warnings.length, 1)
  assert.match(warn.warnings[0], /^warning branch-guard\[hook\] t3\/x: /)
  const enforce = branchRefProblems(CATALOG, { KT_PUSH_REFS: refs, KTEMPLATE_BRANCH_GUARD: 'enforce' })
  assert.equal(enforce.fails.length, 1)
  assert.deepEqual(branchRefProblems(CATALOG, {}), { warnings: [], fails: [] })
})

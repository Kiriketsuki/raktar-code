// @size small
// Branch name parity, moved from the retired test/ci/branch_name_test.sh.
// ktemplate branch follows the sKiss BranchName rule, and it drops the type
// prefix of the issue title first (owner decision O1).
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { MAX_BRANCH, branchName, stripTypePrefix } from '../../scripts/lib/branch.mjs'

// A byte-for-byte port of BranchName in sKiss (internal/forge/github/branchname.go).
function skiss(prefix, issue, title) {
  let slug = ''
  let pending = false
  for (let c of Buffer.from(title, 'utf8')) {
    if (c >= 65 && c <= 90) c += 32
    if ((c >= 97 && c <= 122) || (c >= 48 && c <= 57)) {
      if (pending && slug.length > 0) slug += '-'
      pending = false
      slug += String.fromCharCode(c)
    } else {
      pending = true
    }
  }
  const head = `${prefix}/${issue}`
  let name = `${head}-${slug}`
  if (name.length > 100) {
    name = name.slice(0, 100).replace(/-+$/, '')
    if (name === head) name = `${head}-issue`
  }
  return name
}

const TITLES = [
  'Add the council fix loop',
  '[Task]: Wire the reusable checks',
  '[Feature] Show the board',
  'Fix $(rm -rf /) and `id` in titles',
  '-n leading dash title',
  `${String.fromCharCode(252)}n${String.fromCharCode(239)}code ${String.fromCharCode(0x2014)} em dash and ${String.fromCharCode(0x6f22, 0x5b57)} title`,
  '!!!',
  '',
  'Version 2.0.1 / v3 tags',
  'word '.repeat(40),
  `${'a'.repeat(81)} bcdef`,
  'MiXeD CaSe   spaces\tand tabs',
]

test('the name equals the sKiss rule on the title with its type prefix dropped', () => {
  for (const type of ['feature', 'bug', 'task']) {
    for (const title of TITLES) {
      assert.equal(branchName(type, 1234, title), skiss(type, 1234, stripTypePrefix(title)), JSON.stringify(title))
    }
  }
})

test('a title with no type prefix gives the exact sKiss name', () => {
  for (const title of TITLES.filter((t) => !t.startsWith('['))) {
    assert.equal(branchName('feature', 7, title), skiss('feature', 7, title))
  }
})

test('the type prefix goes, and the level id still leads the name', () => {
  assert.equal(branchName('task', 20, '[Task]: Add the modular toggles CLI and its fitness checks'), 'task/20-add-the-modular-toggles-cli-and-its-fitness-checks')
  assert.equal(stripTypePrefix('[Bug] Crash on start'), 'Crash on start')
  assert.equal(stripTypePrefix('Use [brackets] inside'), 'Use [brackets] inside')
})

test('a long title gives at most 100 bytes, and an empty slug ends in -issue', () => {
  assert.ok(branchName('feature', 7, 'word '.repeat(40)).length <= MAX_BRANCH)
  assert.equal(branchName('feature', 7, '!!!'), 'feature/7-')
  assert.equal(skiss('feature', 7, '!!!'), 'feature/7-')
})

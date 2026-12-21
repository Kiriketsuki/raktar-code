// @size small
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { presetManifest } from '../../scripts/lib/manifest.mjs'
import { classify, evaluate } from '../../scripts/lib/verifier.mjs'

const settings = presetManifest('agentic').modules.harness.immutableVerifier
const change = (files, messages = ['feat: change']) => ({
  files: files.map(([status, path]) => ({ status, path, oldPath: null })),
  commits: messages.map((message) => ({ sha: '0'.repeat(40), author: 'dev', message })),
})

test('fixtures, golden files, fitness rules and the manifest are verifier files', () => {
  for (const p of ['test/fixtures/x.json', 'a/b/out.golden', 'fitness/rule.mjs', 'ktemplate.json', '.ktemplate/lock.json']) {
    assert.ok(classify(p, settings).verifier, p)
  }
  assert.ok(classify('src/a.mjs', settings).code)
  assert.ok(classify('scripts/tool.mjs', settings).code)
  assert.ok(!classify('docs/readme.md', settings).code)
})

test('code plus a fixture change fails', () => {
  assert.equal(evaluate(change([['M', 'src/add.mjs'], ['M', 'test/fixtures/add-cases.json']]), settings).status, 'fail')
})

test('code plus a new fixture also fails, as the spec says', () => {
  assert.equal(evaluate(change([['A', 'src/mul.mjs'], ['A', 'test/fixtures/mul.json']]), settings).status, 'fail')
})

test('code plus a manifest change fails', () => {
  assert.equal(evaluate(change([['M', 'src/add.mjs'], ['M', 'ktemplate.json']]), settings).status, 'fail')
})

test('code plus an ordinary test passes', () => {
  assert.equal(evaluate(change([['M', 'src/add.mjs'], ['M', 'test/add.test.mjs']]), settings).status, 'pass')
})

test('a verifier-only change passes', () => {
  assert.equal(evaluate(change([['M', 'test/fixtures/add-cases.json']]), settings).status, 'pass')
})

test('a rename out of a code path still counts as code', () => {
  const c = { files: [{ status: 'R', path: 'lib/add.mjs', oldPath: 'src/add.mjs' }, { status: 'M', path: 'x.golden', oldPath: null }], commits: [] }
  assert.equal(evaluate(c, settings).status, 'fail')
})

test('a Verifier-Change trailer passes the local check, and an empty one does not', () => {
  const files = [['M', 'src/add.mjs'], ['M', 'test/fixtures/add-cases.json']]
  assert.equal(evaluate(change(files, ['fix: x\n\nVerifier-Change: the old case was wrong']), settings).status, 'pass')
  assert.equal(evaluate(change(files, ['fix: x\n\nVerifier-Change:']), settings).status, 'fail')
})

// @size small
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { denyTerms, scanFiles, scanLine } from '../../scripts/lib/hygiene.mjs'

// The tests build each leaked string from parts, so this file holds no leak itself.
const SEP = String.fromCharCode(92)
const winHome = ['C:', 'Users', 'synthetic-user', 'notes.txt'].join(SEP)
const posixHome = ['', 'home', 'synthetic-user', 'notes.txt'].join('/')
const macHome = ['', 'Users', 'synthetic-user', 'notes.txt'].join('/')
const memoryId = ['laptop', 'F-0123456789ABCDEF'].join('.')
const token = ['gh', 'p_', 'a'.repeat(36)].join('')
const keyHeader = ['-----BEGIN', 'RSA PRIVATE KEY-----'].join(' ')
const email = ['someone', 'mailhost.dev'].join('@')
const reserved = ['t@example.invalid', 'a@example.org', 'b@ci.test']

test('H1: a Windows, Linux or macOS home path is a hit', () => {
  assert.deepEqual(scanLine(`p = "${winHome}"`), ['H1'])
  assert.deepEqual(scanLine(`p = "${winHome.split(SEP).join('/')}"`), ['H1'])
  assert.deepEqual(scanLine(`cat ${posixHome}`), ['H1'])
  assert.deepEqual(scanLine(`cat ${macHome}`), ['H1'])
})

test('H1: the CI runner home, a placeholder and $HOME are not hits', () => {
  assert.deepEqual(scanLine(['', 'home', 'runner', 'work'].join('/')), [])
  assert.deepEqual(scanLine(['', 'home', '<user>', 'x'].join('/')), [])
  assert.deepEqual(scanLine('$HOME/.config/tool'), [])
})

test('H2: a KIMemory id or a KIMemory JSONL op is a hit', () => {
  assert.deepEqual(scanLine(`see ${memoryId}`), ['H2'])
  assert.deepEqual(scanLine(JSON.stringify({ op: ['problem', 'open'].join('.'), id: 1 })), ['H2'])
  assert.deepEqual(scanLine('the KIMemory store holds facts'), [])
})

test('H3: a term from the deny list is a hit, in any case', () => {
  assert.deepEqual(scanLine('the synthcorp plan', ['Synthcorp']), ['H3'])
  assert.deepEqual(scanLine('the synthcorpus plan', ['Synthcorp']), [])
})

test('H4: a token or a private key header is a hit', () => {
  assert.deepEqual(scanLine(`TOKEN=${token}`), ['H4'])
  assert.deepEqual(scanLine(keyHeader), ['H4'])
})

test('H5: a personal email is a hit, and a noreply address or a git remote is not', () => {
  assert.deepEqual(scanLine(`mail ${email}`), ['H5'])
  assert.deepEqual(scanLine('Co-Authored-By: Bot <noreply@anthropic.com>'), [])
  assert.deepEqual(scanLine('x@users.noreply.github.com'), [])
  assert.deepEqual(scanLine('git@github.com:owner/repo.git'), [])
})

test('H5: an address on a reserved test domain is not a hit', () => {
  for (const r of reserved) assert.deepEqual(scanLine(`git config user.email ${r}`), [], r)
})

test('the deny list comes from the file or the variable, and blank or comment lines drop', () => {
  assert.equal(denyTerms({}), null)
  assert.deepEqual(denyTerms({ KTEMPLATE_DENY: '# private\nAlpha\n\n Beta \n' }), ['Alpha', 'Beta'])
})

test('a missing deny list warns, or fails when the manifest requires it', () => {
  assert.equal(scanFiles([], {}).hits.length, 0)
  assert.equal(scanFiles([], {}).warnings.length, 1)
  assert.match(scanFiles([], { requireDenyList: true }).hits[0], /^H3 /)
})

test('a hit names the rule and path:line, and the allow file can exempt one rule on one path', () => {
  const files = [{ path: 'test/fixtures/a.txt', text: `ok\n${posixHome}\n` }]
  assert.deepEqual(scanFiles(files, { terms: [] }).hits, ['H1 test/fixtures/a.txt:2'])
  assert.deepEqual(scanFiles(files, { terms: [], allow: [{ path: 'test/fixtures/**', rule: 'H1' }] }).hits, [])
  assert.deepEqual(scanFiles(files, { terms: [], allow: [{ path: 'test/fixtures/**', rule: 'H5' }] }).hits, ['H1 test/fixtures/a.txt:2'])
})

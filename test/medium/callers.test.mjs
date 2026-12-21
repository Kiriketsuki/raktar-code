// @size medium
// ktemplate sync and scripts/ci-modules.sh write the same caller bytes, so the
// two tools never fight over a file in .github/workflows/.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { DEFAULT_TEMPLATE_REF } from '../../scripts/lib/manifest.mjs'
import { ROOT, cli, initRepo, readJson, removeDir, tempDir, writeJson } from '../helpers/repo.mjs'

const made = []
after(() => made.forEach(removeDir))

const hasBash = spawnSync('bash', ['-c', 'exit 0']).status === 0
const MODULES = { ci: 'ci', release: 'release', 'ste-lint': 'ste-lint', docker: 'docker', npm: 'npm', 'visual-explainer': 'visual-explainer' }

test('each caller that sync writes equals the ci-modules.sh render', { skip: hasBash ? false : 'bash is not on the path' }, () => {
  const ours = tempDir('callers-kt')
  const theirs = tempDir('callers-sh')
  made.push(ours, theirs)
  initRepo(ours)
  initRepo(theirs)
  assert.equal(cli(ours, ['init', '--preset', 'agentic']).code, 0)
  const m = readJson(ours, 'ktemplate.json')
  m.modules.docs = true
  m.modules.publish = { docker: true, npm: true }
  writeJson(ours, 'ktemplate.json', m)
  const sync = cli(ours, ['sync'])
  assert.equal(sync.code, 0, sync.out)
  const script = join(ROOT, 'scripts', 'ci-modules.sh').split('\\').join('/')
  const r = spawnSync('bash', [script, 'enable', ...Object.keys(MODULES), '--ref', DEFAULT_TEMPLATE_REF, '--no-self'], {
    cwd: theirs,
    encoding: 'utf8',
    env: { ...process.env, CI_TEMPLATES_DIR: join(ROOT, '.github', 'ci-templates').split('\\').join('/') },
  })
  assert.equal(r.status, 0, r.stderr)
  for (const name of Object.values(MODULES)) {
    const rel = join('.github', 'workflows', `${name}.yml`)
    assert.equal(readFileSync(join(ours, rel), 'utf8'), readFileSync(join(theirs, rel), 'utf8'), name)
  }
})

const SHA = /^[0-9a-f]{40}$/
const PIN = /\n\s+kilint-ref: (\S+)\n/
const pinOf = (text, re = PIN) => re.exec(text)?.[1]

// A repo made from the template has no reusable library after ci-modules.sh init.
const hasLibrary = existsSync(join(ROOT, '.github', 'workflows', 'reusable-ste-lint.yml'))

test('the ste-lint caller pins kilint to a full SHA, equal to the reusable default', { skip: hasLibrary ? false : 'no reusable library' }, () => {
  const caller = readFileSync(join(ROOT, '.github', 'ci-templates', 'ste-lint.yml'), 'utf8')
  const reusable = readFileSync(join(ROOT, '.github', 'workflows', 'reusable-ste-lint.yml'), 'utf8')
  const pin = pinOf(caller)
  assert.match(pin, SHA, 'the caller template passes a 40-character SHA')
  assert.equal(pinOf(reusable, /kilint-ref:[\s\S]*?default: (\S+)\n/), pin, 'the reusable default is the same pin')
  assert.ok(!/kilint-ref: main/.test(caller + reusable), 'no caller or default follows main')
})

test('sync renders the ste-lint caller with the pinned SHA', () => {
  const dir = tempDir('ste-pin')
  made.push(dir)
  initRepo(dir)
  assert.equal(cli(dir, ['init', '--preset', 'standard', '--set', 'steLint=ci']).code, 0)
  const rendered = readFileSync(join(dir, '.github', 'workflows', 'ste-lint.yml'), 'utf8')
  const template = readFileSync(join(ROOT, '.github', 'ci-templates', 'ste-lint.yml'), 'utf8')
  assert.match(pinOf(rendered), SHA)
  assert.equal(pinOf(rendered), pinOf(template))
})

// @size medium
// The retrofit path for a repo on the old kTemplate CI: init --set, the
// calver callers, and release --dry-run from a VERSION file that git holds.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { ROOT, cli, commitAll, gitOk, initRepo, readJson, removeDir, tempDir, writeFiles } from '../helpers/repo.mjs'

const made = []
after(() => made.forEach(removeDir))

function legacyRepo(version) {
  const dir = tempDir('legacy')
  made.push(dir)
  initRepo(dir)
  writeFiles(dir, { 'README.md': ['# Legacy'], VERSION: [version] })
  commitAll(dir, 'feat: start the repo')
  commitAll(dir, `ci: bump version to ${version} [skip ci]`)
  return dir
}

const release = (dir, today) => cli(dir, ['release', '--dry-run'], { KTEMPLATE_TODAY: today })
const read = (dir, rel) => readFileSync(join(dir, rel), 'utf8')

test('the ledger modules list names only modules with outside state', () => {
  const dir = legacyRepo('26.0.2.5')
  const r = cli(dir, ['init', '--preset', 'standard', '--set', 'steLint=ci', '--set', 'branching=legacy-action'])
  assert.equal(r.code, 0, r.out)
  const ledger = readJson(dir, '.ktemplate/lock.json')
  // ci and steLint write files only, so the OUTSIDE table has no entry for them.
  assert.deepEqual(ledger.modules, ['branching=legacy-action', 'hierarchy', 'release'])
  assert.equal(ledger.files['.github/workflows/ste-lint.yml'].module, 'steLint')
  assert.equal(ledger.files['.github/workflows/ci.yml'].module, 'ci')
})

test('init without --template-ref pins the callers to the package version', () => {
  const dir = legacyRepo('26.0.2.5')
  const { version } = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8'))
  const r = cli(dir, ['init', '--preset', 'standard'])
  assert.equal(r.code, 0, r.out)
  assert.equal(readJson(dir, 'ktemplate.json').templateRef, `v${version}`)
  assert.equal(readJson(dir, '.ktemplate/lock.json').templateRef, `v${version}`)
  assert.ok(read(dir, '.github/workflows/ci.yml').includes(`/reusable-checks.yml@v${version}\n`))
})

test('init --template-ref overrides the package version', () => {
  const dir = legacyRepo('26.0.2.5')
  const r = cli(dir, ['init', '--preset', 'standard', '--template-ref', 'v9.8.7'])
  assert.equal(r.code, 0, r.out)
  assert.equal(readJson(dir, 'ktemplate.json').templateRef, 'v9.8.7')
})

test('init --set keeps STE lint in CI and the calver scheme', () => {
  const dir = legacyRepo('26.0.2.5')
  const r = cli(dir, ['init', '--preset', 'standard', '--set', 'steLint=ci', '--set', 'release.scheme=calver', '--set', 'ci.run=["npm ci","npm test"]'])
  assert.equal(r.code, 0, r.out)
  const m = readJson(dir, 'ktemplate.json')
  assert.equal(m.modules.steLint, 'ci')
  assert.equal(m.modules.release.scheme, 'calver')
  assert.deepEqual(m.modules.ci.run, ['npm ci', 'npm test'])
  assert.ok(existsSync(join(dir, '.github/workflows/ste-lint.yml')))
  assert.ok(!existsSync(join(dir, '.githooks/pre-push')), 'steLint ci adds no hook')
  const caller = read(dir, '.github/workflows/release.yml')
  assert.match(caller, /- "v\[0-9\]\[0-9\]\.\[0-9\]\+\.\[0-9\]\+\.\[0-9\]\+"/)
  assert.match(caller, /\n {12}scheme: calver\n/)
  assert.equal(cli(dir, ['check', '--only', 'drift']).code, 0)
})

test('init --set refuses a bad pair or a bad value, and writes nothing', () => {
  const dir = legacyRepo('26.0.2.5')
  assert.equal(cli(dir, ['init', '--set', 'steLint']).code, 2)
  assert.equal(cli(dir, ['init', '--set', 'release.scheme=yearly']).code, 2)
  assert.ok(!existsSync(join(dir, 'ktemplate.json')))
})

test('calver release --dry-run continues from VERSION, also after the retrofit removes it', () => {
  const dir = legacyRepo('26.0.2.5')
  assert.equal(cli(dir, ['init', '--preset', 'standard', '--set', 'release.scheme=calver']).code, 0)
  let r = release(dir, '2026-12-02')
  assert.match(r.out, /The VERSION value has no tag yet/)
  assert.match(r.out, /next version: v26\.0\.2\.5$/m)
  rmSync(join(dir, 'VERSION'))
  commitAll(dir, 'chore: move onto the ktemplate modules')
  commitAll(dir, 'feat(api): add a route')
  r = release(dir, '2026-12-02')
  assert.match(r.out, /baseline: VERSION 26\.0\.2\.5/)
  assert.match(r.out, /next version: v26\.0\.3\.0$/m)
  assert.match(r.out, /tag command: git tag -a v26\.0\.3\.0 -m v26\.0\.3\.0 && git push origin v26\.0\.3\.0/)
  r = release(dir, '2027-01-05')
  assert.match(r.out, /year rollover: 26 to 27/)
  assert.match(r.out, /next version: v27\.0\.0\.0$/m)
})

test('calver release --dry-run starts from the latest tag and makes a hotfix suffix', () => {
  const dir = legacyRepo('26.0.2.5')
  assert.equal(cli(dir, ['init', '--preset', 'standard', '--set', 'release.scheme=calver']).code, 0)
  commitAll(dir, 'feat: add a page')
  gitOk(dir, ['tag', '-a', 'v26.1.0.0', '-m', 'v26.1.0.0'])
  commitAll(dir, 'hotfix: repair the page')
  let r = release(dir, '2026-12-02')
  assert.match(r.out, /baseline: tag v26\.1\.0\.0/)
  assert.match(r.out, /next version: v26\.1\.0\.0a$/m)
  commitAll(dir, 'fix: one more')
  r = release(dir, '2026-12-02')
  assert.match(r.out, /next version: v26\.1\.0\.1$/m)
})

test('semver release --dry-run reads a semver VERSION when the repo has no tag', () => {
  const dir = legacyRepo('1.52.2')
  assert.equal(cli(dir, ['init', '--preset', 'standard']).code, 0)
  commitAll(dir, 'fix(ui): align the board')
  const r = release(dir, '2026-12-02')
  assert.match(r.out, /scheme: semver/)
  assert.match(r.out, /next version: v1\.52\.3$/m)
})

test('a calver repo gets a cliff.toml that reads calver tags', () => {
  const dir = legacyRepo('26.0.2.5')
  assert.equal(cli(dir, ['init', '--preset', 'standard', '--set', 'release.scheme=calver']).code, 0)
  const cliff = read(dir, 'cliff.toml')
  const part = String.raw`(0|[1-9][0-9]*)`
  assert.ok(cliff.includes(String.raw`tag_pattern = '^v[0-9]{2}\.${part}\.${part}\.${part}[a-z]*$'`))
  assert.doesNotMatch(cliff, /\(-\[0-9A-Za-z\.-\]\+\)\?\$'/)
})

test('cliff.toml gives a calver repo no semver initial_tag, and no repo names a script it lacks', () => {
  const calver = legacyRepo('26.0.2.5')
  assert.equal(cli(calver, ['init', '--preset', 'standard', '--set', 'release.scheme=calver']).code, 0)
  const semver = legacyRepo('26.0.2.5')
  assert.equal(cli(semver, ['init', '--preset', 'standard']).code, 0)
  const calverCliff = read(calver, 'cliff.toml')
  const semverCliff = read(semver, 'cliff.toml')
  assert.doesNotMatch(calverCliff, /^initial_tag/m, 'a calver repo has no semver first tag')
  assert.match(calverCliff, /^\[bump\]$/m)
  assert.match(semverCliff, /^initial_tag = "v0\.1\.0"$/m)
  for (const [name, text] of [['calver', calverCliff], ['semver', semverCliff]]) {
    assert.ok(!text.includes('scripts/release-tag.sh'), `${name}: no scripts/release-tag.sh`)
    assert.ok(!text.includes('scripts/ci-modules.sh'), `${name}: no scripts/ci-modules.sh`)
    assert.ok(text.includes('npx github:Kiriketsuki/kTemplate#<ref> release --dry-run'), `${name}: names the ktemplate command`)
  }
  assert.equal(cli(calver, ['check', '--only', 'drift']).code, 0)
})

test('--set on any command other than init exits 2 with a clear message', () => {
  const dir = legacyRepo('26.0.2.5')
  assert.equal(cli(dir, ['init', '--preset', 'standard']).code, 0)
  for (const args of [['toggle', 'steLint', 'ci'], ['sync'], ['release', '--dry-run'], ['check']]) {
    const r = cli(dir, [...args, '--set', 'steLint=ci'])
    assert.equal(r.code, 2, args.join(' '))
    assert.match(r.out, /--set works with init only/)
  }
})

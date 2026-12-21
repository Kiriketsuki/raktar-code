// @size small
// The version schemes of the release module: parse, compare, bump, the
// calver year rollover and the baseline choice between a tag and VERSION.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { findBaseline } from '../../scripts/lib/release.mjs'
import { bumpOf, compareVersions, formatVersion, latestTag, maxBump, nextVersion, parseVersion, tagFilters } from '../../scripts/lib/version.mjs'
import { coerceSetting, nodeAt, presetManifest, toggle, validate } from '../../scripts/lib/manifest.mjs'

const DEC_2026 = new Date('2026-12-02T00:00:00Z')
const JAN_2027 = new Date('2027-01-05T00:00:00Z')
const cal = (s) => parseVersion('calver', s)
const next = (scheme, last, bump, today = DEC_2026) => {
  const v = nextVersion(scheme, last === null ? null : parseVersion(scheme, last), bump, today)
  return v === null ? null : formatVersion(scheme, v)
}

test('calver parses the old four-part form with and without a suffix', () => {
  assert.deepEqual(cal('26.0.15.13'), { yy: 26, major: 0, minor: 15, patch: 13, suffix: '', pre: '' })
  assert.equal(cal('v26.3.2.1a').suffix, 'a')
  for (const bad of ['1.52.2', 'v26.03.1.0', '26.0.1', '2026.1.0.0', 'v26.5.1.0n260424gf676446x1']) assert.equal(cal(bad), null, bad)
})

test('semver parses X.Y.Z with an optional prerelease', () => {
  assert.equal(parseVersion('semver', 'v1.52.2').minor, 52)
  assert.equal(parseVersion('semver', '1.0.0-rc.1').pre, '-rc.1')
  assert.equal(parseVersion('semver', '26.0.1.3'), null)
})

test('calver bumps match the old version-bump workflow', () => {
  assert.equal(next('calver', '26.0.15.13', 'major'), '26.1.0.0')
  assert.equal(next('calver', '26.0.15.13', 'minor'), '26.0.16.0')
  assert.equal(next('calver', '26.0.15.13', 'patch'), '26.0.15.14')
  assert.equal(next('calver', '26.0.15.13', 'hotfix'), '26.0.15.13a')
  assert.equal(next('calver', '26.0.15.13a', 'hotfix'), '26.0.15.13b')
  assert.equal(next('calver', '26.0.15.13z', 'hotfix'), '26.0.15.13aa')
  assert.equal(next('calver', '26.0.15.13az', 'hotfix'), '26.0.15.13ba')
  assert.equal(next('calver', '26.0.15.13c', 'patch'), '26.0.15.14')
  assert.equal(next('calver', '26.0.15.13', 'none'), null)
})

test('calver resets to YY.0.0.0 in a new year, for every bump', () => {
  for (const bump of ['major', 'minor', 'patch', 'hotfix']) assert.equal(next('calver', '26.4.2.1', bump, JAN_2027), '27.0.0.0', bump)
  assert.equal(next('calver', null, 'patch', JAN_2027), '27.0.0.0')
})

test('semver bumps follow Conventional Commits, and 0.x breaking changes bump the minor', () => {
  assert.equal(next('semver', '1.52.2', 'patch'), '1.52.3')
  assert.equal(next('semver', '1.52.2', 'minor'), '1.53.0')
  assert.equal(next('semver', '1.52.2', 'major'), '2.0.0')
  assert.equal(next('semver', '0.4.1', 'major'), '0.5.0')
  assert.equal(next('semver', '1.0.0-rc.2', 'patch'), '1.0.0')
  assert.equal(next('semver', null, 'patch'), '0.0.1')
})

test('bumpOf reads the type, the bang and the breaking footer', () => {
  assert.equal(bumpOf('feat(ui): add a thing'), 'minor')
  assert.equal(bumpOf('fix: x'), 'patch')
  assert.equal(bumpOf('chore: x'), 'patch')
  assert.equal(bumpOf('hotfix: x'), 'hotfix')
  assert.equal(bumpOf('epic: x'), 'major')
  assert.equal(bumpOf('refactor!: x'), 'major')
  assert.equal(bumpOf('fix: x', 'BREAKING CHANGE: the api changed'), 'major')
  assert.equal(bumpOf('ci: bump version to 26.0.1.2 [skip ci]'), 'none')
  assert.equal(bumpOf('Merge pull request #3'), 'none')
  assert.equal(maxBump(['patch', 'hotfix', 'minor', 'none']), 'minor')
  assert.equal(maxBump([]), 'none')
})

test('latestTag skips malformed tags and tags of the other scheme', () => {
  const tags = ['v26.03.1.0', 'v2.1.0', 'v26.5.1.0n260424gf676446', 'v26.4.0.0', 'v26.4.0.0a', 'v26.3.9.9']
  assert.equal(latestTag('calver', tags).tag, 'v26.4.0.0a')
  assert.equal(latestTag('semver', tags).tag, 'v2.1.0')
  assert.equal(latestTag('calver', ['v1.0.0']), null)
})

test('compareVersions puts a semver release above its prereleases', () => {
  const s = (x) => parseVersion('semver', x)
  assert.ok(compareVersions(s('1.0.0'), s('1.0.0-rc.1')) > 0)
  assert.ok(compareVersions(s('1.0.0-rc.1'), s('1.0.0')) < 0)
  assert.ok(compareVersions(cal('26.1.0.0'), cal('26.0.99.99z')) > 0)
})

test('the baseline is the higher of the latest tag and the last VERSION', () => {
  const file = { sha: 'a'.repeat(40), text: '26.3.4.1' }
  assert.equal(findBaseline('calver', ['v26.03.0.0'], file).kind, 'file')
  assert.equal(findBaseline('calver', ['v26.4.0.0'], file).kind, 'tag')
  assert.equal(findBaseline('calver', ['v26.3.4.1'], file).kind, 'tag')
  assert.equal(findBaseline('calver', [], null), null)
  assert.equal(findBaseline('semver', [], { sha: 'b'.repeat(40), text: '26.0.1.0' }), null)
})

test('the calver tag filters match the calver tags and no semver tag', () => {
  const glob = (f) => new RegExp(`^${f.replace(/\./g, '\\.').replace(/\[a-z\]\+$/, '[a-z]+')}$`)
  const [plain, suffixed] = tagFilters('calver').map(glob)
  assert.ok(plain.test('v26.0.15.13'))
  assert.ok(suffixed.test('v26.0.15.13a'))
  assert.ok(!plain.test('v1.2.3') && !suffixed.test('v1.2.3'))
})

test('release.scheme is a validated setting, and semver is the default', () => {
  assert.equal(presetManifest('standard').modules.release.scheme, 'semver')
  const m = toggle(presetManifest('standard'), 'release.scheme', 'calver')
  assert.equal(m.modules.release.scheme, 'calver')
  assert.deepEqual(validate(m).errors, [])
  assert.throws(() => toggle(m, 'release.scheme', 'yearly'), /semver, calver/)
  assert.equal(toggle(m, 'release', 'off').modules.release.scheme, 'calver')
})

test('a setting from the command line takes the type of the setting', () => {
  const run = nodeAt('ci.run').node
  assert.deepEqual(coerceSetting(run, 'ci.run', 'npm test'), ['npm test'])
  assert.deepEqual(coerceSetting(run, 'ci.run', '["npm ci","npm test"]'), ['npm ci', 'npm test'])
  assert.throws(() => coerceSetting(run, 'ci.run', '[npm ci'), /JSON array/)
  assert.equal(coerceSetting(nodeAt('harness.fitness.maxFileLines').node, 'x', '900'), 900)
  assert.deepEqual(validate(toggle(presetManifest('standard'), 'ci.run', 'make test')).errors, [])
})

test('a calver clock in an earlier year never resets, and never goes below the baseline', () => {
  const DEC_2026_CLOCK = new Date('2026-12-02T00:00:00Z')
  assert.equal(next('calver', '27.1.0.0', 'patch', DEC_2026_CLOCK), '27.1.0.1')
  assert.equal(next('calver', '27.1.0.0', 'minor', DEC_2026_CLOCK), '27.1.1.0')
  assert.ok(compareVersions(cal(next('calver', '27.1.0.0', 'patch', DEC_2026_CLOCK)), cal('27.1.0.0')) > 0)
})

test('numeric prerelease parts compare as numbers', () => {
  const s = (x) => parseVersion('semver', x)
  assert.ok(compareVersions(s('1.0.0-rc.10'), s('1.0.0-rc.9')) > 0)
  assert.ok(compareVersions(s('1.0.0-rc.9'), s('1.0.0-rc.10')) < 0)
  assert.ok(compareVersions(s('1.0.0-alpha'), s('1.0.0-alpha.1')) < 0)
  assert.ok(compareVersions(s('1.0.0-1'), s('1.0.0-alpha')) < 0)
  assert.ok(compareVersions(s('1.0.0-beta.2'), s('1.0.0-alpha.9')) > 0)
  assert.equal(compareVersions(s('1.0.0-rc.1'), s('1.0.0-rc.1')), 0)
})

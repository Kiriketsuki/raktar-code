// Version schemes of the release module: semver vX.Y.Z[-pre] and calver
// vYY.MAJOR.MINOR.PATCH[suffix]. The calver form matches the old kTemplate
// version-bump workflow, so a retrofitted repo keeps its version line.
// git-cliff cannot bump a four-part version, so this module computes the next
// version for both schemes from the Conventional Commit subjects.

export const SCHEMES = Object.freeze(['semver', 'calver'])

const SEMVER_RE = /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$/
// The old workflow accepted any letters as the hotfix suffix. This module
// writes lower case only, and reads both.
const CALVER_RE = /^v?(\d{2})\.(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)([a-zA-Z]*)$/

// Returns { yy, major, minor, patch, suffix, pre } or null.
export function parseVersion(scheme, text) {
  const s = String(text ?? '').trim()
  if (scheme === 'calver') {
    const m = CALVER_RE.exec(s)
    if (m === null) return null
    return { yy: Number(m[1]), major: Number(m[2]), minor: Number(m[3]), patch: Number(m[4]), suffix: m[5].toLowerCase(), pre: '' }
  }
  const m = SEMVER_RE.exec(s)
  if (m === null) return null
  return { yy: 0, major: Number(m[1]), minor: Number(m[2]), patch: Number(m[3]), suffix: '', pre: m[4] ?? '' }
}

export function formatVersion(scheme, v) {
  if (scheme === 'calver') return `${String(v.yy).padStart(2, '0')}.${v.major}.${v.minor}.${v.patch}${v.suffix}`
  return `${v.major}.${v.minor}.${v.patch}${v.pre}`
}

// The suffix counts in bijective base 26: a..z, aa..az, ba..zz, aaa.
function suffixRank(s) {
  return [...s].reduce((n, c) => n * 26 + (c.charCodeAt(0) - 96), 0)
}

function nextSuffix(s) {
  let n = suffixRank(s) + 1
  let out = ''
  while (n > 0) {
    out = String.fromCharCode(97 + ((n - 1) % 26)) + out
    n = Math.floor((n - 1) / 26)
  }
  return out
}

// Compares two parsed versions of one scheme. A semver release beats its own
// prereleases.
export function compareVersions(a, b) {
  for (const k of ['yy', 'major', 'minor', 'patch']) if (a[k] !== b[k]) return a[k] - b[k]
  if (a.suffix !== b.suffix) return suffixRank(a.suffix) - suffixRank(b.suffix)
  if (a.pre === b.pre) return 0
  if (a.pre === '') return 1
  if (b.pre === '') return -1
  return comparePre(a.pre.slice(1), b.pre.slice(1))
}

// Semver rule 11: compare the dot-separated parts in order. Two numeric parts
// compare as numbers, so rc.10 follows rc.9. A numeric part comes before a
// text part. With an equal start, the shorter list comes first.
function comparePre(a, b) {
  const x = a.split('.')
  const y = b.split('.')
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    if (x[i] === y[i]) continue
    const xn = /^\d+$/.test(x[i])
    const yn = /^\d+$/.test(y[i])
    if (xn && yn) return Number(x[i]) - Number(y[i])
    if (xn) return -1
    if (yn) return 1
    return x[i] < y[i] ? -1 : 1
  }
  return x.length - y.length
}

const BUMP_RANK = Object.freeze({ none: 0, hotfix: 1, patch: 2, minor: 3, major: 4 })
const SUBJECT_RE = /^([A-Za-z]+)(\([^)]*\))?(!)?: /

// The bump of one commit. A breaking change or an epic is major, feat is
// minor, hotfix is a calver suffix, and any other Conventional type is patch.
// A subject that is not a Conventional Commit, or a version bump commit of
// the old workflow, adds no bump.
export function bumpOf(subject, body = '') {
  const m = SUBJECT_RE.exec(subject)
  if (m === null) return 'none'
  if (/\[skip ci\]/.test(subject) && /bump version|sync version|release version/i.test(subject)) return 'none'
  const type = m[1].toLowerCase()
  if (m[3] === '!' || /^BREAKING[ -]CHANGE: /m.test(body) || type === 'epic' || type === 'saga') return 'major'
  if (type === 'feat') return 'minor'
  if (type === 'hotfix') return 'hotfix'
  return 'patch'
}

export function maxBump(bumps) {
  return bumps.reduce((best, b) => (BUMP_RANK[b] > BUMP_RANK[best] ? b : best), 'none')
}

// The next version after "last" for a bump. today is a Date. For calver, a
// later year resets the version to YY.0.0.0, as the old workflow did. An
// earlier year, for example a wrong clock, never resets, so the next version
// never falls below the baseline.
export function nextVersion(scheme, last, bump, today = new Date()) {
  if (bump === 'none') return null
  if (scheme === 'calver') {
    const yy = today.getUTCFullYear() % 100
    if (last === null || yy > last.yy) return { yy, major: 0, minor: 0, patch: 0, suffix: '', pre: '' }
    if (bump === 'major') return { ...last, major: last.major + 1, minor: 0, patch: 0, suffix: '' }
    if (bump === 'minor') return { ...last, minor: last.minor + 1, patch: 0, suffix: '' }
    if (bump === 'patch') return { ...last, patch: last.patch + 1, suffix: '' }
    return { ...last, suffix: nextSuffix(last.suffix) }
  }
  const base = last ?? { yy: 0, major: 0, minor: 0, patch: 0, suffix: '', pre: '' }
  // A prerelease of the same core ends in its release.
  if (base.pre !== '') return { ...base, pre: '' }
  // Before 1.0.0, a breaking change bumps the minor part, as git-cliff does.
  if (bump === 'major' && base.major > 0) return { ...base, major: base.major + 1, minor: 0, patch: 0 }
  if (bump === 'major' || bump === 'minor') return { ...base, minor: base.minor + 1, patch: 0 }
  return { ...base, patch: base.patch + 1 }
}

// The latest version tag of a scheme from a tag list. Tags of the other
// scheme, and malformed tags such as v26.03.1.0, do not count.
export function latestTag(scheme, tags) {
  let best = null
  for (const tag of tags) {
    if (!tag.startsWith('v')) continue
    const v = parseVersion(scheme, tag)
    if (v === null) continue
    if (best === null || compareVersions(v, best.v) > 0) best = { tag, v }
  }
  return best
}

// The GitHub tag filters of a scheme, for the "on.push.tags" list of a caller.
export function tagFilters(scheme) {
  if (scheme === 'calver') return ['v[0-9][0-9].[0-9]+.[0-9]+.[0-9]+', 'v[0-9][0-9].[0-9]+.[0-9]+.[0-9]+[a-z]+']
  return ['v[0-9]+.[0-9]+.[0-9]+', 'v[0-9]+.[0-9]+.[0-9]+-*']
}

// release --dry-run: finds the baseline version, reads the Conventional
// Commits since it, and prints the next tag and the command that pushes it.
// It pushes nothing. A person or the Owner thread pushes the tag (spec P4).
//
// The baseline is the higher of two values:
//   1. the latest tag of the scheme,
//   2. the last VERSION file that git holds. The old kTemplate workflows
//      wrote it on each merge and made few tags, so a retrofitted repo has
//      its real version only there. git keeps it after the retrofit removes
//      the file, so the next release continues the same version line.

import { spawnSync } from 'node:child_process'
import { bumpOf, compareVersions, formatVersion, latestTag, maxBump, nextVersion, parseVersion } from './version.mjs'

const RECORD = '\x1e'
const FIELD = '\x1f'

function git(target, args) {
  const r = spawnSync('git', args, { cwd: target, encoding: 'utf8' })
  return r.status === 0 ? r.stdout : null
}

// The last VERSION value in history: { sha, text } or null.
function versionFileBaseline(target) {
  const sha = (git(target, ['log', '-1', '--format=%H', '--diff-filter=AM', '--', 'VERSION']) ?? '').trim()
  if (sha === '') return null
  const text = git(target, ['show', `${sha}:VERSION`])
  return text === null ? null : { sha, text: text.trim() }
}

function commitsSince(target, from) {
  const range = from === null ? ['HEAD'] : [`${from}..HEAD`]
  const out = git(target, ['log', "--format=%s%x1f%b%x1e", ...range]) ?? ''
  return out
    .split(RECORD)
    .map((r) => r.replace(/^\n/, ''))
    .filter((r) => r !== '')
    .map((r) => {
      const [subject, body = ''] = r.split(FIELD)
      return { subject, body }
    })
}

// Picks the baseline. Returns { version, from, label } or null.
export function findBaseline(scheme, tags, file) {
  const tag = latestTag(scheme, tags)
  const fileVersion = file === null ? null : parseVersion(scheme, file.text)
  const fromFile = fileVersion === null ? null : { kind: 'file', version: fileVersion, from: file.sha, label: `VERSION ${file.text} (commit ${file.sha.slice(0, 12)})` }
  const fromTag = tag === null ? null : { kind: 'tag', version: tag.v, from: tag.tag, label: `tag ${tag.tag}` }
  if (fromTag === null) return fromFile
  if (fromFile === null) return fromTag
  return compareVersions(fromFile.version, fromTag.version) > 0 ? fromFile : fromTag
}

export function planRelease(target, scheme, today) {
  const tags = (git(target, ['tag', '--list', 'v*']) ?? '').split('\n').filter(Boolean)
  const file = versionFileBaseline(target)
  const base = findBaseline(scheme, tags, file)
  const lines = [`scheme: ${scheme}`, `baseline: ${base === null ? 'none' : base.label}`]
  const commits = commitsSince(target, base?.from ?? null)
  const bump = maxBump(commits.map((c) => bumpOf(c.subject, c.body)))
  lines.push(`commits since the baseline: ${commits.length}, bump: ${bump}`)
  if (base === null && commits.length === 0) {
    lines.push('next version: none, because the repo has no commits')
    return { lines, next: null }
  }
  // With no baseline, the first release starts the version line.
  const effective = base === null && bump === 'none' ? 'patch' : bump
  // A VERSION value that no tag holds yet is the first tag of the line.
  const untagged = base !== null && base.kind === 'file' && bump === 'none'
  const next = untagged ? base.version : nextVersion(scheme, base?.version ?? null, effective, today)
  if (untagged) lines.push('The VERSION value has no tag yet, so the next tag is that value.')
  if (next === null) {
    lines.push('next version: none, because no Conventional Commit follows the baseline')
    return { lines, next: null }
  }
  // A guard for every path: the next tag never sits below the baseline.
  if (base !== null && !untagged && compareVersions(next, base.version) <= 0) {
    lines.push(`next version: none, because ${formatVersion(scheme, next)} is not above the baseline. Check the clock and the tags.`)
    return { lines, next: null }
  }
  if (scheme === 'calver' && base !== null && !untagged && base.version.yy !== next.yy) {
    lines.push(`year rollover: ${String(base.version.yy).padStart(2, '0')} to ${String(next.yy).padStart(2, '0')}, so the version starts at YY.0.0.0`)
  }
  const tag = `v${formatVersion(scheme, next)}`
  if (tags.includes(tag)) {
    lines.push(`next version: ${tag} exists already. Check the tags by hand.`)
    return { lines, next: null }
  }
  lines.push(`next version: ${tag}`, `tag command: git tag -a ${tag} -m ${tag} && git push origin ${tag}`)
  return { lines, next: tag }
}

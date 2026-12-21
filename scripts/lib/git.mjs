// Reads a change set from git: the changed files, the added lines and the commits
// between a base ref and HEAD. The diff checks take this object, so a test can
// build one by hand with no git at all.

import { spawnSync } from 'node:child_process'

function git(root, args) {
  const r = spawnSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  return r.status === 0 ? r.stdout : null
}

export function isRepo(root) {
  return git(root, ['rev-parse', '--git-dir']) !== null
}

// Picks the base: the given ref, else origin/main, else main. Returns the merge base.
export function resolveBase(root, ref) {
  const candidates = ref ? [ref] : ['origin/main', 'main']
  for (const c of candidates) {
    const mb = git(root, ['merge-base', c, 'HEAD'])
    if (mb !== null) return { ref: c, sha: mb.trim() }
  }
  return null
}

export function showFile(root, sha, path) {
  return git(root, ['show', `${sha}:${path}`])
}

export function trackedFiles(root) {
  const out = git(root, ['ls-files', '-z'])
  return out === null ? [] : out.split('\0').filter(Boolean)
}

// Returns { files: [{ path, status, oldPath }], added: Map(path -> [{ line, text }]), commits }.
export function changeSet(root, baseSha) {
  const status = git(root, ['diff', '--name-status', '-M', '-z', `${baseSha}...HEAD`]) ?? ''
  const patch = git(root, ['diff', '-U0', '--no-color', '--no-ext-diff', `${baseSha}...HEAD`]) ?? ''
  const log = git(root, ['log', '--no-merges', '--format=%H%x1f%an%x1f%B%x1e', `${baseSha}..HEAD`]) ?? ''
  return Object.freeze({
    files: parseNameStatus(status),
    added: parseAddedLines(patch),
    commits: parseLog(log),
  })
}

export function parseNameStatus(text) {
  const parts = text.split('\0').filter((p) => p !== '')
  const files = []
  for (let i = 0; i < parts.length; ) {
    const code = parts[i++]
    const kind = code[0]
    if (kind === 'R' || kind === 'C') {
      files.push({ status: kind, oldPath: parts[i++], path: parts[i++] })
    } else {
      files.push({ status: kind, oldPath: null, path: parts[i++] })
    }
  }
  return files
}

export function parseAddedLines(patch) {
  const added = new Map()
  let current = null
  let lineNo = 0
  for (const raw of patch.split('\n')) {
    const line = raw.replace(/\r$/, '')
    if (line.startsWith('+++ ')) {
      current = line === '+++ /dev/null' ? null : line.slice(6)
      if (current !== null && !added.has(current)) added.set(current, [])
    } else if (line.startsWith('@@')) {
      const m = /\+(\d+)/.exec(line)
      lineNo = m ? Number(m[1]) : 0
    } else if (current !== null && line.startsWith('+')) {
      added.get(current).push({ line: lineNo, text: line.slice(1) })
      lineNo += 1
    }
  }
  return added
}

export function parseLog(text) {
  return text
    .split('\x1e')
    .map((r) => r.replace(/^\n/, ''))
    .filter((r) => r.trim() !== '')
    .map((r) => {
      const [sha, author, body] = r.split('\x1f')
      return { sha, author, message: (body ?? '').trim() }
    })
}

// Public-repo hygiene, rules H1 to H5 (spec, Public-repo hygiene). A hit prints
// the rule id and path:line. For H3 it never prints the term.
//
// Private terms never enter the repo (spec D10). The CLI reads them from the
// file named in KTEMPLATE_DENY_FILE, or from the KTEMPLATE_DENY variable that
// CI fills from a secret. Exemptions sit in .ktemplate/hygiene-allow.txt, one
// "path rule-id reason" per line.

import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { globToRegExp } from './glob.mjs'

export const ALLOW_FILE = '.ktemplate/hygiene-allow.txt'
// RFC 2606 and RFC 6761 reserve these domains for tests, so an address there
// is never a personal address.
const RESERVED_DOMAIN_RE = /(^|\.)(example\.(com|net|org)|example|invalid|test|localhost)$/i
const BINARY_RE =/\.(png|jpe?g|gif|ico|webp|pdf|zip|gz|tgz|woff2?|ttf|otf|exe|dll|so|dylib|jar)$/i

const RULES = Object.freeze([
  {
    id: 'H1',
    what: 'a home or machine path',
    test: (line) =>
      /[A-Za-z]:[\\/]{1,2}Users[\\/]{1,2}[A-Za-z0-9._ -]+[\\/]/i.test(line) ||
      /(^|[^A-Za-z0-9_.-])\/(home|Users)\/(?!runner\/)[A-Za-z0-9._-]+\//.test(line),
  },
  {
    id: 'H2',
    what: 'a KIMemory record',
    test: (line) =>
      /\b[a-z0-9][a-z0-9-]*\.[EFPA]-[0-9A-HJKMNP-TV-Z]{16}\b/.test(line) ||
      /"op"\s*:\s*"(fact|problem|attempt)\./.test(line),
  },
  {
    id: 'H4',
    what: 'a secret',
    test: (line) =>
      /\b(gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,}|sk-[A-Za-z0-9_-]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35})\b/.test(line) ||
      /-----BEGIN [A-Z ]*PRIVATE KEY-----/.test(line),
  },
  {
    id: 'H5',
    what: 'a personal email address',
    test: (line) =>
      [...line.matchAll(/(?<![\w.+-])([A-Za-z0-9._%+-]+)@([A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})/g)].some(
        (m) => !/noreply/i.test(m[0]) && m[1] !== 'git' && !RESERVED_DOMAIN_RE.test(m[2]),
      ),
  },
])

// Reads the private terms. Returns null when no list exists.
export function denyTerms(env = process.env) {
  let text = null
  if (env.KTEMPLATE_DENY_FILE && existsSync(env.KTEMPLATE_DENY_FILE)) text = readFileSync(env.KTEMPLATE_DENY_FILE, 'utf8')
  else if (env.KTEMPLATE_DENY) text = env.KTEMPLATE_DENY
  if (text === null) return null
  return text
    .split(/\r?\n/)
    .map((t) => t.trim())
    .filter((t) => t !== '' && !t.startsWith('#'))
}

function termMatcher(terms) {
  if (terms === null || terms.length === 0) return null
  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  return new RegExp(`(^|[^A-Za-z0-9])(${escaped.join('|')})([^A-Za-z0-9]|$)`, 'i')
}

export function readAllow(target) {
  const path = join(target, ALLOW_FILE)
  if (!existsSync(path)) return []
  return readFileSync(path, 'utf8')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l !== '' && !l.startsWith('#'))
    .map((l) => {
      const [path, rule] = l.split(/\s+/)
      return { path, rule }
    })
}

const globRe = globToRegExp

// Scans one line. Returns the rule ids it breaks.
export function scanLine(line, terms = null) {
  const hits = RULES.filter((r) => r.test(line)).map((r) => r.id)
  const re = termMatcher(terms)
  if (re !== null && re.test(line)) hits.push('H3')
  return hits.sort()
}

// Scans files: [{ path, text }]. Returns { hits: ['H1 path:line'], warnings }.
export function scanFiles(files, { terms = null, requireDenyList = false, allow = [] } = {}) {
  const hits = []
  const warnings = []
  if (terms === null) {
    if (requireDenyList) hits.push('H3 no private term list. Set KTEMPLATE_DENY_FILE.')
    else warnings.push('H3 skipped: no private term list. Set KTEMPLATE_DENY_FILE to check private terms.')
  }
  const allowed = (path, rule) => allow.some((a) => a.rule === rule && globRe(a.path).test(path))
  for (const { path, text } of files) {
    if (BINARY_RE.test(path) || path === ALLOW_FILE) continue
    text.split('\n').forEach((line, i) => {
      for (const rule of scanLine(line, terms)) {
        if (!allowed(path, rule)) hits.push(`${rule} ${path}:${i + 1}`)
      }
    })
  }
  return { hits, warnings }
}

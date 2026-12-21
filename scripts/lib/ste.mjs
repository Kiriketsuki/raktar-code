// STE lint. Wraps kilint with the same fail rule as the CI job (ste-lint.yml):
// lint each changed Markdown file and each commit message, and fail on any
// finding of severity "error". kilint exits 0 on a short text with errors, so
// the wrapper reads the JSON report, not the exit code.
//
// Resolution order: KILINT_BIN (a script path), then "kilint" on the PATH. The
// wrapper probes the command with --version. If no kilint runs, the check
// fails and prints where to get kilint.

import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { extname, join } from 'node:path'

const DOC_RE = /\.(md|mdx|markdown)$/i
const BOT_AUTHORS = new Set(['github-actions[bot]', 'dependabot[bot]'])

// Returns { argv, source } for a runnable kilint, or { argv: null, reason }.
export function resolveKilint(env = process.env) {
  if (env.HARNESS_KILINT === 'off') return { argv: null, reason: 'HARNESS_KILINT is "off".' }
  const candidates = []
  if (env.KILINT_BIN) candidates.push({ argv: commandFor(env.KILINT_BIN, env), source: 'KILINT_BIN' })
  candidates.push({ argv: ['kilint'], source: 'PATH' })
  for (const c of candidates) {
    const probe = spawnSync(c.argv[0], [...c.argv.slice(1), '--version'], { encoding: 'utf8', env })
    if (probe.status === 0) return c
  }
  return { argv: null, reason: 'No kilint found. Set KILINT_BIN to the kilint script, or put kilint on the PATH.' }
}

function commandFor(bin, env) {
  const ext = extname(bin).toLowerCase()
  if (ext === '.mjs' || ext === '.js' || ext === '.cjs') return [process.execPath, bin]
  if (ext === '.exe' || ext === '.cmd' || ext === '.bat') return [bin]
  const python = env.KILINT_PYTHON || (process.platform === 'win32' ? 'python' : 'python3')
  return [python, bin]
}

function lint(argv, paths, { cwd, profile, env }) {
  const args = [...argv.slice(1), '--format', 'json', '--no-fail', ...(profile ? ['--profile', profile] : []), ...paths]
  const r = spawnSync(argv[0], args, { cwd, encoding: 'utf8', env, maxBuffer: 32 * 1024 * 1024 })
  if (r.status !== 0) throw new Error(`kilint failed with exit ${r.status}: ${(r.stderr || '').trim()}`)
  return JSON.parse(r.stdout).files
}

function errorsOf(files, labelOf = (p) => p) {
  const out = []
  for (const f of files) {
    for (const v of f.violations ?? []) {
      if (v.severity === 'error') out.push(`${labelOf(f.path)}:${v.line}: ${v.rule_id} ${v.message}`)
    }
  }
  return out
}

// The spec says a missing kilint fails the check with the fix. It never skips in silence.
export function run(ctx) {
  if (ctx.change === null) return { status: 'skip', messages: ['No base ref, so no diff to lint.'] }
  const env = ctx.env ?? process.env
  const kilint = resolveKilint(env)
  if (kilint.argv === null) {
    return { status: 'fail', messages: [kilint.reason, 'Get kilint from Kiriketsuki/agenKic-hub, skills/writing/kilint.'] }
  }
  const docs = ctx.change.files.filter((f) => f.status !== 'D' && DOC_RE.test(f.path)).map((f) => f.path)
  const commits = ctx.change.commits.filter((c) => !BOT_AUTHORS.has(c.author) && c.message !== '')
  const errors = []
  if (docs.length > 0) errors.push(...errorsOf(lint(kilint.argv, docs, { cwd: ctx.target, env })))
  if (commits.length > 0) {
    const dir = mkdtempSync(join(tmpdir(), 'harness-ste-'))
    try {
      const label = new Map()
      const paths = commits.map((c) => {
        const p = join(dir, `commit-${c.sha.slice(0, 12)}.md`)
        writeFileSync(p, `${c.message}\n`)
        label.set(p, `commit ${c.sha.slice(0, 7)}`)
        return p
      })
      const files = lint(kilint.argv, paths, { cwd: ctx.target, profile: 'flavored', env })
      errors.push(...errorsOf(files, (p) => label.get(p) ?? label.get(join(p)) ?? p))
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  }
  const note = `kilint from ${kilint.source}: ${docs.length} docs, ${commits.length} commit messages.`
  return { status: errors.length === 0 ? 'pass' : 'fail', messages: [note, ...errors] }
}

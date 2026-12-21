// sweep: prints the weekly entropy checklist with facts from the repo
// (spec, Harness, entropySweep). It writes nothing.

import { spawnSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { driftProblems } from './check.mjs'
import { isOn } from './manifest.mjs'

function sh(cmd, args, cwd) {
  const r = spawnSync(cmd, args, { cwd, encoding: 'utf8' })
  return r.status === 0 ? (r.stdout ?? '').trim() : null
}

function mergedBranches(target) {
  const out = sh('git', ['branch', '-r', '--merged', 'origin/main'], target)
  if (out === null) return null
  return out.split('\n').map((s) => s.trim()).filter((b) => b && !/HEAD|origin\/main$/.test(b))
}

function mergedWorktrees(target, merged) {
  const out = sh('git', ['worktree', 'list', '--porcelain'], target)
  if (out === null || merged === null) return null
  const names = new Set(merged.map((b) => b.replace(/^origin\//, '')))
  return out
    .split('\n')
    .filter((l) => l.startsWith('branch refs/heads/'))
    .map((l) => l.slice('branch refs/heads/'.length))
    .filter((b) => names.has(b))
}

function stalePrs(target, days) {
  const out = sh('gh', ['pr', 'list', '--state', 'open', '--json', 'number,updatedAt'], target)
  if (out === null) return null
  const cutoff = Date.now() - days * 86400000
  return JSON.parse(out).filter((p) => Date.parse(p.updatedAt) < cutoff).map((p) => `#${p.number}`)
}

// A spec is done when every row of its task table has the status "done".
export function doneSpecs(target) {
  const dir = join(target, 'docs/specs/todo')
  if (!existsSync(dir)) return []
  return readdirSync(dir)
    .filter((f) => f.endsWith('.md'))
    .filter((f) => {
      const rows = readFileSync(join(dir, f), 'utf8').split('\n').filter((l) => /^\|\s*T\d+\s*\|/.test(l))
      return rows.length > 0 && rows.every((l) => /\|\s*done\s*\|/i.test(l))
    })
}

export function sweep(target, manifest) {
  const fact = (v) => (v === null ? 'unknown (tool not available)' : v.length === 0 ? 'none' : v.join(', '))
  const merged = mergedBranches(target)
  const lines = ['Weekly entropy sweep', '']
  lines.push(`- [ ] Merged branches that still exist on the remote: ${fact(merged)}`)
  lines.push(`- [ ] Worktrees whose branch has merged: ${fact(mergedWorktrees(target, merged))}`)
  lines.push(`- [ ] Open PRs with no activity for ${manifest.modules.harness.entropySweep.staleDays} days: ${fact(stalePrs(target, manifest.modules.harness.entropySweep.staleDays))}`)
  lines.push(`- [ ] ktemplate check drift: ${fact(driftProblems(target, manifest))}`)
  if (isOn(manifest, 'harness.adapters.skiss')) lines.push('- [ ] Live sKiss claims older than one lease: read them in sKiss')
  if (isOn(manifest, 'hierarchy')) lines.push('- [ ] Epics whose children sit in two or more milestones: read the epics in the milestone view')
  lines.push(`- [ ] Specs in docs/specs/todo/ whose tasks are all done: ${fact(doneSpecs(target))}`)
  return { code: 0, lines }
}

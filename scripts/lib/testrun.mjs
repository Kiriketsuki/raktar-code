// test small|medium|large (spec, Harness, testSizes). Each size is a budget, not
// a folder. Small stops at its budget and fails. The budget is 10 s at most:
// the manifest and HARNESS_SMALL_BUDGET_MS can lower it, never raise it.

import { spawn, spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { changeSet, resolveBase } from './git.mjs'
import { isOn } from './manifest.mjs'

export const SMALL_CAP_MS = 10000

export function smallBudgetMs(manifest, env = process.env) {
  const fromManifest = manifest?.modules?.harness?.testSizes?.small?.budgetSeconds * 1000
  const candidates = [SMALL_CAP_MS, fromManifest, Number(env.HARNESS_SMALL_BUDGET_MS)]
  return Math.min(...candidates.filter((n) => Number.isFinite(n) && n > 0))
}

// Runs a shell command with an optional budget. Resolves { code, ms, overBudget }.
export function runCommand(cmd, { cwd, env, budgetMs = null, stdio = 'inherit' }) {
  const started = Date.now()
  return new Promise((resolve) => {
    const child = spawn(cmd, { cwd, env, stdio, shell: true, detached: process.platform !== 'win32' })
    let overBudget = false
    const timer = budgetMs === null ? null : setTimeout(() => {
      overBudget = true
      killTree(child.pid)
    }, budgetMs)
    child.on('exit', (code) => {
      if (timer !== null) clearTimeout(timer)
      resolve({ code: overBudget ? 1 : code ?? 1, ms: Date.now() - started, overBudget })
    })
  })
}

// A test runner starts children. A child that outlives its parent holds the
// output pipes open, so the whole tree goes.
function killTree(pid) {
  if (process.platform === 'win32') {
    spawnSync('taskkill', ['/pid', String(pid), '/T', '/F'], { stdio: 'ignore' })
    return
  }
  try {
    process.kill(-pid, 'SIGKILL')
  } catch {
    // The group already ended.
  }
}

export async function runSize(target, manifest, size, { env = process.env, base } = {}) {
  const path = `harness.testSizes.${size}`
  if (!isOn(manifest, path)) return { code: 0, lines: [`${path} is off. Nothing to run.`] }
  const settings = manifest.modules.harness.testSizes[size]
  if (size === 'large') {
    if (env.GITHUB_ACTIONS === 'true') return { code: 1, lines: ['Large tests never run on a GitHub runner. Use a kifune sandbox.'] }
    if (env.KIFUNE_SANDBOX !== '1') {
      return { code: 1, lines: [`Large tests run on a kifune sandbox. Push the branch, start a sandbox, and run there: KIFUNE_SANDBOX=1 ${settings.cmd}`] }
    }
  }
  // A parent node --test sets NODE_TEST_CONTEXT. A child test run that inherits
  // it skips every file, so the runner drops it.
  const runEnv = { ...env }
  delete runEnv.NODE_TEST_CONTEXT
  let tmp = null
  if (size === 'medium' && settings.select === 'tia') {
    const resolved = resolveBase(target, base)
    tmp = mkdtempSync(join(tmpdir(), 'ktemplate-tia-'))
    const file = join(tmp, 'changed.txt')
    const files = resolved === null ? [] : changeSet(target, resolved.sha).files.map((f) => f.path)
    writeFileSync(file, files.join('\n') + (files.length ? '\n' : ''))
    runEnv.KTEMPLATE_CHANGED_FILE = file
  }
  const budgetMs = size === 'small' ? smallBudgetMs(manifest, env) : null
  try {
    const r = await runCommand(settings.cmd, { cwd: target, env: runEnv, budgetMs })
    if (r.overBudget) return { code: 1, lines: [`FAIL small: stopped after ${r.ms} ms of a ${budgetMs} ms budget. Make the tests faster, or move them to medium.`] }
    const budget = budgetMs === null ? '' : ` of a ${budgetMs} ms budget`
    return { code: r.code === 0 ? 0 : 1, lines: [`${r.code === 0 ? 'PASS' : 'FAIL'} ${size} in ${r.ms} ms${budget}.`] }
  } finally {
    if (tmp !== null) rmSync(tmp, { recursive: true, force: true })
  }
}

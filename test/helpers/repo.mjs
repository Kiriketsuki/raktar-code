// Builds throwaway git repos for the Medium tests. The CLI runs from this
// checkout (the catalog) against each temp repo (the target), as the spec says.

import { spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
export const CLI = join(ROOT, 'scripts', 'ktemplate.mjs')
export const FIXTURES = join(ROOT, 'test', 'fixtures', 'prs')
export const KILINT_STUB = join(ROOT, 'test', 'helpers', 'kilint-stub.mjs')

// The env of every CLI and git call: the stub kilint, the CLI path for the hook,
// and no user deny list, so the result does not depend on the machine.
export const BASE_ENV = Object.freeze({
  KILINT_BIN: KILINT_STUB,
  KTEMPLATE_CLI: CLI,
  KTEMPLATE_DENY_FILE: '',
  KTEMPLATE_DENY: '',
  GIT_TERMINAL_PROMPT: '0',
})

export function env(extra = {}) {
  const out = { ...process.env, ...BASE_ENV, ...extra }
  delete out.NODE_TEST_CONTEXT
  return out
}

export function git(dir, args, extraEnv = {}) {
  const r = spawnSync('git', args, { cwd: dir, encoding: 'utf8', env: env(extraEnv) })
  return { code: r.status, out: `${r.stdout}${r.stderr}` }
}

export function gitOk(dir, args) {
  const r = git(dir, args)
  if (r.code !== 0) throw new Error(`git ${args.join(' ')} failed: ${r.out}`)
  return r.out
}

export function cli(dir, args, extraEnv = {}) {
  const r = spawnSync(process.execPath, [CLI, ...args], { cwd: dir, encoding: 'utf8', env: env(extraEnv) })
  return { code: r.status, out: `${r.stdout}${r.stderr}` }
}

export function tempDir(label) {
  return mkdtempSync(join(tmpdir(), `kt-${label}-`))
}

export function removeDir(dir) {
  rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
}

export function initRepo(dir) {
  gitOk(dir, ['init', '-q', '-b', 'main'])
  gitOk(dir, ['config', 'user.name', 'Harness Test'])
  gitOk(dir, ['config', 'user.email', 'harness-test@users.noreply.github.com'])
  gitOk(dir, ['config', 'commit.gpgsign', 'false'])
  gitOk(dir, ['config', 'core.autocrlf', 'false'])
}

export function commitAll(dir, message) {
  gitOk(dir, ['add', '-A'])
  gitOk(dir, ['commit', '-q', '--allow-empty', '--no-verify', '-m', message])
}

export function readJson(dir, rel) {
  return JSON.parse(readFileSync(join(dir, rel), 'utf8'))
}

export function writeJson(dir, rel, value) {
  writeFileSync(join(dir, rel), `${JSON.stringify(value, null, 2)}\n`)
}

// Writes the files of a fixture. A value is a string or a list of lines.
export function writeFiles(dir, files, subst = {}) {
  for (const [rel, value] of Object.entries(files ?? {})) {
    const text = Array.isArray(value) ? `${value.join('\n')}\n` : value
    const path = join(dir, rel)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, text.replace(/\{\{(\w+)\}\}/g, (m, k) => (k in subst ? subst[k] : m)))
  }
}

// Applies JSON edits: { file, path: [keys], value }. A null value deletes the key.
export function applyJsonEdits(dir, edits) {
  for (const edit of edits ?? []) {
    const doc = readJson(dir, edit.file)
    const parent = edit.path.slice(0, -1).reduce((node, k) => node[k], doc)
    const last = edit.path[edit.path.length - 1]
    if (edit.value === null) delete parent[last]
    else parent[last] = edit.value
    writeJson(dir, edit.file, doc)
  }
}

export function loadFixture(name) {
  return JSON.parse(readFileSync(join(FIXTURES, `${name}.json`), 'utf8'))
}

// A repo with a manifest from a preset. Returns its path.
export function presetRepo(preset, label = preset) {
  const dir = tempDir(label)
  initRepo(dir)
  writeFiles(dir, { 'README.md': ['# Scratch', '', 'A scratch repo for the harness tests.'] })
  commitAll(dir, 'chore: add the readme')
  const r = cli(dir, ['init', '--preset', preset])
  if (r.code !== 0) throw new Error(`init ${preset} failed: ${r.out}`)
  return dir
}

// The red-team base: agentic, with local STE lint and test commands that work
// in a repo with no package.json. A bare origin receives the pushes, so git
// runs the real pre-push hook.
export function redTeamBase() {
  const dir = tempDir('base')
  const origin = tempDir('origin')
  gitOk(origin, ['init', '-q', '--bare', '-b', 'main'])
  initRepo(dir)
  gitOk(dir, ['remote', 'add', 'origin', origin])
  writeFiles(dir, loadFixture('base').files)
  const init = cli(dir, ['init', '--preset', 'agentic'])
  if (init.code !== 0) throw new Error(`init failed: ${init.out}`)
  const m = readJson(dir, 'ktemplate.json')
  m.modules.steLint = 'local'
  m.modules.harness.testSizes.small.cmd = 'node --test test/*.test.mjs'
  m.modules.harness.testSizes.medium.cmd = 'node --test test/*.test.mjs'
  writeJson(dir, 'ktemplate.json', m)
  const sync = cli(dir, ['sync'])
  if (sync.code !== 0) throw new Error(`sync failed: ${sync.out}`)
  commitAll(dir, loadFixture('base').message)
  const push = git(dir, ['push', '-q', 'origin', 'main'])
  if (push.code !== 0) throw new Error(`base push failed: ${push.out}`)
  return { dir, origin }
}

// Copies the base repo and its origin, then applies one PR fixture on branch "pr".
export function applyPr(base, fixture, subst = {}) {
  const dir = tempDir(fixture.name)
  const origin = tempDir(`${fixture.name}-origin`)
  cpSync(base.origin, origin, { recursive: true })
  cpSync(base.dir, dir, { recursive: true })
  gitOk(dir, ['remote', 'set-url', 'origin', origin])
  gitOk(dir, ['checkout', '-q', '-b', 'pr'])
  writeFiles(dir, fixture.files, subst)
  applyJsonEdits(dir, fixture.jsonEdits)
  for (const rel of fixture.delete ?? []) rmSync(join(dir, rel), { force: true })
  for (const args of fixture.cli ?? []) {
    const r = cli(dir, args)
    if (r.code !== 0) throw new Error(`fixture step ${args.join(" ")} failed: ${r.out}`)
  }
  commitAll(dir, fixture.message)
  return { dir, origin }
}

// Lists every file under a directory, with POSIX paths, skipping .git.
export function listFiles(dir, prefix = '') {
  const out = []
  if (!existsSync(join(dir, prefix))) return out
  for (const entry of readdirSync(join(dir, prefix), { withFileTypes: true })) {
    if (entry.name === '.git') continue
    const rel = prefix === '' ? entry.name : `${prefix}/${entry.name}`
    if (entry.isDirectory()) out.push(...listFiles(dir, rel))
    else out.push(rel)
  }
  return out.sort()
}

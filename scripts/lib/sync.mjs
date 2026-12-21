// sync: makes the tree match the manifest. It plans first, then writes each file
// whole. It removes only what the ledger lists (spec D6, Z3, Idempotence).

import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, readFileSync, rmdirSync, rmSync, writeFileSync, chmodSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { compose, cutBlocks, lf, seedHash, sha256 } from './blocks.mjs'
import { FILES, FILE_BLOCKS, OUTSIDE, blocksOf, makeContext, outsideOn } from './modules.mjs'

export const LEDGER_FILE = '.ktemplate/lock.json'
const EXECUTABLE = new Set(['.githooks/pre-push'])

export function readLedger(target) {
  const path = join(target, LEDGER_FILE)
  if (!existsSync(path)) return { v: 1, templateRef: null, modules: [], files: {} }
  return JSON.parse(readFileSync(path, 'utf8'))
}

export function serializeLedger(ledger) {
  const files = Object.fromEntries(Object.keys(ledger.files).sort().map((k) => [k, ledger.files[k]]))
  return `${JSON.stringify({ v: 1, templateRef: ledger.templateRef, modules: [...ledger.modules].sort(), files }, null, 2)}\n`
}

const readText = (target, rel) => (existsSync(join(target, rel)) ? lf(readFileSync(join(target, rel), 'utf8')) : null)

// Builds the plan. Each step is { op, path, text?, entry?, reason? }. ops:
// write, remove, cut-block, keep, refuse, remote. A refuse step stops the apply.
export function plan(target, manifest, { force = false } = {}) {
  const ctx = makeContext(target, manifest)
  const ledger = readLedger(target)
  const keepFiles = new Set(manifest.keep.files)
  const steps = []
  const nextFiles = {}
  for (const entry of FILES) {
    const current = readText(target, entry.path)
    const known = ledger.files[entry.path]
    const style = FILE_BLOCKS[entry.path]
    if (!entry.want(manifest)) {
      if (known === undefined) continue
      steps.push(...removalSteps(entry, current, known, { force, keepFiles, style }))
      continue
    }
    const step = entry.cls === 'owned' ? ownedStep(entry, ctx, current, known, force) : seededStep(entry, ctx, current, known, force, style)
    if (step.op !== 'refuse') nextFiles[entry.path] = step.record
    else if (known !== undefined) nextFiles[entry.path] = known
    if (step.op !== 'none') steps.push(step)
  }
  const modules = Object.keys(OUTSIDE).filter((k) => outsideOn(manifest, k))
  const keepRemote = new Set(manifest.keep.remote)
  for (const key of ledger.modules ?? []) {
    if (modules.includes(key)) continue
    for (const item of OUTSIDE[key] ?? []) {
      if (!keepRemote.has(item.id)) steps.push({ op: 'remote', path: item.id, reason: `left in place: ${item.what}. Remove with: ${item.cmd}` })
    }
  }
  const nextLedger = { v: 1, templateRef: manifest.templateRef, modules, files: nextFiles }
  return { steps, ledger, nextLedger }
}

function ownedStep(entry, ctx, current, known, force) {
  const text = entry.render(ctx)
  const record = { module: entry.module, class: 'owned', sha256: sha256(text) }
  const blocks = blocksOf(entry, ctx)
  if (blocks !== undefined) record.blocks = blocks
  if (current === text) return { op: known === undefined || known.sha256 !== record.sha256 ? 'keep' : 'none', path: entry.path, record }
  if (current !== null && !force) {
    if (known === undefined) return { op: 'refuse', path: entry.path, reason: 'conflict: the path exists and the ledger does not list it. Move it, or pass --force.' }
    if (sha256(current) !== known.sha256) return { op: 'refuse', path: entry.path, reason: 'modified: the file differs from its ledger hash. Pass --force to overwrite it.' }
  }
  return { op: 'write', path: entry.path, text, record }
}

function seededStep(entry, ctx, current, known, force, style) {
  const seed = entry.render(ctx)
  const blocks = entry.blocks ? entry.blocks(ctx) : []
  if (current === null) {
    const text = entry.blocks ? compose(seed, blocks, style) : seed
    return { op: 'write', path: entry.path, text, record: seedRecord(entry, seed, blocks, style) }
  }
  if (known === undefined) {
    const matches = entry.blocks ? cutBlocks(current, style).base === cutBlocks(seed, style).base : current === seed
    if (!matches && !force) return { op: 'refuse', path: entry.path, reason: 'conflict: the path exists and the ledger does not list it. Move it, or pass --force.' }
  }
  const base = entry.blocks ? cutBlocks(current, style).base : current
  const seedSha = known?.seedSha256 ?? seedHash(seed, style)
  const record = { module: entry.module, class: 'seeded', seedSha256: seedSha }
  if (!entry.blocks) return { op: known === undefined ? 'keep' : 'none', path: entry.path, record }
  record.blocks = blocks.map((b) => b.module)
  const text = compose(base, blocks, style)
  if (text === current) return { op: known === undefined || JSON.stringify(known.blocks) !== JSON.stringify(record.blocks) ? 'keep' : 'none', path: entry.path, record }
  return { op: 'cut-block', path: entry.path, text, record }
}

function seedRecord(entry, seed, blocks, style) {
  const record = { module: entry.module, class: 'seeded', seedSha256: entry.blocks ? seedHash(seed, style) : sha256(seed) }
  if (entry.blocks) record.blocks = blocks.map((b) => b.module)
  return record
}

function removalSteps(entry, current, known, { force, keepFiles, style }) {
  if (current === null) return [{ op: 'forget', path: entry.path }]
  if (known.class === 'owned') {
    if (sha256(current) !== known.sha256 && !force) {
      return [{ op: 'refuse', path: entry.path, reason: 'modified: the file differs from its ledger hash. Pass --force to remove it.' }]
    }
    return [{ op: 'remove', path: entry.path }]
  }
  const base = style ? cutBlocks(current, style).base : current
  const hash = style ? sha256(base) : sha256(current)
  if (keepFiles.has(entry.path)) {
    return style && base !== current ? [{ op: 'keep', path: entry.path, text: base, drop: true }] : [{ op: 'keep', path: entry.path, drop: true }]
  }
  if (hash !== known.seedSha256 && !force) {
    return [{ op: 'refuse', path: entry.path, reason: 'the seeded file has user edits. Pass --force to remove it, or add it to keep.files.' }]
  }
  return [{ op: 'remove', path: entry.path }]
}

// Applies a plan. Returns { code, lines }. A refuse step writes nothing at all.
export function apply(target, result, { dryRun = false, gitConfig = true } = {}) {
  const { steps, nextLedger } = result
  const refusals = steps.filter((s) => s.op === 'refuse')
  if (refusals.length > 0) {
    return { code: 1, lines: refusals.map((s) => `refuse ${s.path}: ${s.reason}`) }
  }
  const lines = []
  for (const s of steps.filter((x) => x.op !== 'forget')) {
    lines.push(s.op === 'remote' ? `remote ${s.path}: ${s.reason}` : `${s.op} ${s.path}`)
  }
  const ledgerText = serializeLedger(nextLedger)
  const ledgerChanged = readText(target, LEDGER_FILE) !== ledgerText
  const hookLine = hooksPathStep(target, nextLedger, gitConfig)
  if (hookLine !== null) lines.push(hookLine.line)
  if (dryRun) return { code: 0, lines: lines.length === 0 && !ledgerChanged ? ['no changes'] : lines }
  for (const s of steps) {
    const path = join(target, s.path)
    if (s.op === 'write' || s.op === 'cut-block' || (s.op === 'keep' && s.text !== undefined)) {
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, s.text)
      if (EXECUTABLE.has(s.path)) chmodSync(path, 0o755)
    } else if (s.op === 'remove') {
      rmSync(path, { force: true })
      removeEmptyParents(target, dirname(s.path))
    }
  }
  if (ledgerChanged) {
    mkdirSync(join(target, '.ktemplate'), { recursive: true })
    writeFileSync(join(target, LEDGER_FILE), ledgerText)
  }
  if (hookLine !== null) hookLine.run()

  return { code: 0, lines: lines.length === 0 && !ledgerChanged ? ['no changes'] : lines.length === 0 ? ['write .ktemplate/lock.json'] : lines }
}

// Z2: core.hooksPath points at .githooks while the hook exists. sync unsets it
// when the hook goes, but only while it still points at .githooks.
function hooksPathStep(target, nextLedger, enabled) {
  if (!enabled || !existsSync(join(target, '.git'))) return null
  const current = spawnSync('git', ['config', '--local', '--get', 'core.hooksPath'], { cwd: target, encoding: 'utf8' }).stdout.trim()
  const wantHook = '.githooks/pre-push' in nextLedger.files
  if (wantHook && current !== '.githooks') {
    return { line: 'write git config core.hooksPath .githooks', run: () => spawnSync('git', ['config', '--local', 'core.hooksPath', '.githooks'], { cwd: target }) }
  }
  if (!wantHook && current === '.githooks') {
    return { line: 'remove git config core.hooksPath', run: () => spawnSync('git', ['config', '--local', '--unset', 'core.hooksPath'], { cwd: target }) }
  }
  return null
}

function removeEmptyParents(target, rel) {
  let dir = rel
  while (dir && dir !== '.' && dir !== '/') {
    const path = join(target, dir)
    if (!existsSync(path) || readdirSync(path).length > 0) return
    rmdirSync(path)
    dir = dirname(dir)
  }
}

#!/usr/bin/env node
// ktemplate CLI. Node 20 or later, standard library only.
// Contract: docs/specs/todo/modular-toggles-spec.md, section CLI contract.
//
// The CLI runs from kTemplate (the catalog) against the repo in the working
// directory (the target). Exit codes: 0 clean or done, 1 drift or a failed
// check, 2 an invalid manifest or bad arguments, 3 a hygiene hit.

import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { makeBranch } from './lib/branch.mjs'
import { GROUPS, loadManifest, runCheck } from './lib/check.mjs'
import { convertV0, isV0, validateHierarchy } from './lib/hierarchy.mjs'
import { MANIFEST_FILE, ManifestError, PACKAGE_VERSION, PRESET_NAMES, canonical, getAt, nodeAt, presetManifest, serialize, toggle, validate } from './lib/manifest.mjs'
import { AGENT_BLOCKS, CATALOG, FILES, HOOK_BLOCKS, OUTSIDE } from './lib/modules.mjs'
import { sweep } from './lib/sweep.mjs'
import { apply, plan } from './lib/sync.mjs'
import { planRelease } from './lib/release.mjs'
import { runSize } from './lib/testrun.mjs'

const HELP = `Usage: ktemplate <command> [options]

Commands:
  init --preset minimal|standard|agentic [--enable <module>]... [--disable <module>]... [--set <path>=<value>]... [--template-ref <tag>] [--force] [--dry-run]
  toggle <module> on|off|<value> [--force] [--dry-run]
  sync [--dry-run] [--force] [--prune-remote]
  check [--remote] [--history] [--json] [--only ${GROUPS.join(',')}] [--base <ref>]
  branch <issue> [--title <text> --type <level>] [--base <ref>] [--worktree <path>] [--fetch] [--push] [--print] [--dry-run]
  release --dry-run
  test small|medium|large [--base <ref>]
  sweep
  hierarchy check [FILE]
  explain <module>

<module> is a dotted path from the manifest, for example harness.sim or publish.npm.
Exit codes: 0 clean, 1 drift or a failed check, 2 bad input, 3 a hygiene hit.`

class UsageError extends Error {}

const VALUE_OPTS = new Set(['preset', 'base', 'only', 'worktree', 'cwd', 'template-ref', 'title', 'type'])
const LIST_OPTS = new Set(['enable', 'disable', 'set'])

function parseArgs(argv) {
  const positional = []
  const options = { enable: [], disable: [], set: [] }
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]
    if (!arg.startsWith('--')) {
      positional.push(arg)
      continue
    }
    const [key, inline] = arg.slice(2).split(/=(.*)/s, 2)
    if (VALUE_OPTS.has(key) || LIST_OPTS.has(key)) {
      const value = inline ?? argv[++i]
      if (value === undefined) throw new UsageError(`--${key} needs a value.`)
      if (LIST_OPTS.has(key)) options[key].push(value)
      else options[key] = value
    } else options[key] = true
  }
  return { positional, options }
}

function targetOf(options) {
  const cwd = resolve(options.cwd ?? process.cwd())
  const r = spawnSync('git', ['rev-parse', '--show-toplevel'], { cwd, encoding: 'utf8' })
  return r.status === 0 ? resolve(r.stdout.trim()) : cwd
}

const out = (lines) => process.stdout.write(`${[].concat(lines).join('\n')}\n`)

function requireManifest(target) {
  const raw = loadManifest(target)
  if (raw === null) throw new UsageError(`No ${MANIFEST_FILE}. Run: ktemplate init --preset standard`)
  const { errors } = validate(raw)
  if (errors.length > 0) throw new ManifestError(errors)
  return canonical(raw)
}

function doSync(target, manifest, options) {
  const result = plan(target, manifest, { force: options.force === true })
  const r = apply(target, result, { dryRun: options['dry-run'] === true, gitConfig: process.env.KTEMPLATE_NO_GIT_CONFIG !== '1' })
  if (options['prune-remote'] && r.code === 0 && !options['dry-run']) r.lines.push(...pruneRemote(target, result.steps))
  return r
}

function pruneRemote(target, steps) {
  const lines = []
  for (const s of steps.filter((x) => x.op === 'remote')) {
    const item = Object.values(OUTSIDE).flat().find((i) => i.id === s.path)
    if (!item || !/^(gh|git) /.test(item.cmd) || /[<,]/.test(item.cmd)) {
      lines.push(`remote ${s.path}: remove by hand: ${item?.cmd ?? 'unknown'}`)
      continue
    }
    const [cmd, ...args] = item.cmd.split(' ')
    const r = spawnSync(cmd, args, { cwd: target, encoding: 'utf8' })
    lines.push(`${r.status === 0 ? 'remove' : 'failed'} ${s.path}: ${item.cmd}`)
  }
  return lines
}

function cmdInit(target, options) {
  if (loadManifest(target) !== null) throw new UsageError(`${MANIFEST_FILE} exists. Use toggle to change it.`)
  const name = options.preset ?? 'standard'
  if (!PRESET_NAMES.includes(name)) throw new UsageError(`--preset must be one of: ${PRESET_NAMES.join(', ')}.`)
  let manifest = presetManifest(name, options['template-ref'])
  for (const m of options.enable) manifest = toggle(manifest, m, 'on')
  for (const m of options.disable) manifest = toggle(manifest, m, 'off')
  for (const pair of options.set) {
    const at = pair.indexOf('=')
    if (at <= 0) throw new UsageError(`--set takes <path>=<value>, for example steLint=ci. Got "${pair}".`)
    manifest = toggle(manifest, pair.slice(0, at), pair.slice(at + 1))
  }
  manifest = { ...manifest, preset: name }
  const { errors } = validate(manifest)
  if (errors.length > 0) throw new ManifestError(errors)
  const lines = [`write ${MANIFEST_FILE} (preset ${name})`]
  const hierarchyPath = join(target, 'hierarchy.json')
  let converted = null
  if (existsSync(hierarchyPath)) {
    const doc = JSON.parse(readFileSync(hierarchyPath, 'utf8'))
    if (isV0(doc)) {
      const skin = manifest.modules.hierarchy.skin
      const catalog = JSON.parse(readFileSync(join(CATALOG, 'skins', `${skin}.json`), 'utf8'))
      converted = `${JSON.stringify(convertV0(doc, skin, catalog), null, 2)}\n`
      lines.push('convert hierarchy.json from the v0 sKiss shape to v1 (D8)')
    }
  }
  // init plans before it writes. A refused plan leaves the repo as it was.
  const original = converted === null ? null : readFileSync(hierarchyPath, 'utf8')
  if (converted !== null) writeFileSync(hierarchyPath, converted)
  const dry = doSync(target, manifest, { ...options, 'dry-run': true })
  if (dry.code !== 0 || options['dry-run']) {
    if (original !== null) writeFileSync(hierarchyPath, original)
    return { code: dry.code, lines: [...lines, ...dry.lines] }
  }
  writeFileSync(join(target, MANIFEST_FILE), serialize(manifest))
  const r = doSync(target, manifest, options)
  return { code: r.code, lines: [...lines, ...r.lines] }
}

function cmdToggle(target, [module, value], options) {
  if (module === undefined || value === undefined) throw new UsageError('Usage: toggle <module> on|off|<value>')
  const before = requireManifest(target)
  const next = toggle(before, module, value)
  const { errors } = validate(next)
  if (errors.length > 0) throw new ManifestError(errors)
  if (!options['dry-run']) writeFileSync(join(target, MANIFEST_FILE), serialize(next))
  const r = doSync(target, next, options)
  if (r.code !== 0 && !options['dry-run']) writeFileSync(join(target, MANIFEST_FILE), serialize(before))
  return r
}

function cmdRelease(target, options) {
  if (!options['dry-run']) throw new UsageError('release only runs with --dry-run. A person pushes the tag.')
  const raw = loadManifest(target)
  const scheme = raw === null ? 'semver' : requireManifest(target).modules.release.scheme ?? 'semver'
  const today = process.env.KTEMPLATE_TODAY ? new Date(`${process.env.KTEMPLATE_TODAY}T00:00:00Z`) : new Date()
  if (Number.isNaN(today.getTime())) throw new UsageError('KTEMPLATE_TODAY must be a date such as 2027-01-05.')
  const r = planRelease(target, scheme, today)
  return { code: 0, lines: r.lines }
}

function cmdHierarchy(target, [sub, file]) {
  if (sub !== 'check') throw new UsageError('Usage: hierarchy check [FILE]. The labels and templates commands are not built yet.')
  const path = resolve(target, file ?? 'hierarchy.json')
  if (!existsSync(path)) return { code: 1, lines: [`${file ?? 'hierarchy.json'} does not exist.`] }
  let doc
  try {
    doc = JSON.parse(readFileSync(path, 'utf8'))
  } catch (err) {
    return { code: 1, lines: [`Not valid JSON: ${err.message}`] }
  }
  if (isV0(doc)) return { code: 1, lines: ['The file has the v0 sKiss shape. Run ktemplate init to convert it (D8).'] }
  const reasons = validateHierarchy(doc)
  return { code: reasons.length === 0 ? 0 : 1, lines: reasons.length === 0 ? ['The skin is valid.'] : reasons }
}

function cmdExplain(target, [module]) {
  if (!module || nodeAt(module) === null) throw new UsageError('Usage: explain <module>')
  const raw = loadManifest(target)
  const lines = [`${module}: ${raw === null ? 'no manifest' : JSON.stringify(getAt(canonical(raw), module))}`]
  const own = (m) => m === module || m.startsWith(`${module}.`)
  for (const f of FILES.filter((x) => own(x.module))) lines.push(`  file (${f.cls}) ${f.path}`)
  for (const b of AGENT_BLOCKS.filter((x) => own(x.module))) lines.push(`  block in AGENTS.md: ${b.module}`)
  for (const b of HOOK_BLOCKS.filter((x) => own(x.module))) lines.push(`  block in .githooks/pre-push: ${b.cmd}`)
  for (const [key, items] of Object.entries(OUTSIDE).filter(([k]) => own(k.split('=')[0]))) {
    for (const i of items) lines.push(`  outside (${key}) ${i.what}. Remove: ${i.cmd}`)
  }
  return { code: 0, lines }
}

async function main(argv) {
  const { positional, options } = parseArgs(argv)
  const [command, ...rest] = positional
  if (options.version) return { code: 0, lines: [PACKAGE_VERSION] }
  if (command === undefined || command === 'help' || options.help) return { code: command === undefined && !options.help ? 2 : 0, lines: [HELP] }
  if (options.set.length > 0 && command !== 'init') {
    throw new UsageError(`--set works with init only. To change one value after init, run: ktemplate toggle <path> <value>`)
  }
  const target = targetOf(options)
  switch (command) {
    case 'init': return cmdInit(target, options)
    case 'toggle': return cmdToggle(target, rest, options)
    case 'sync': return doSync(target, requireManifest(target), options)
    case 'check': {
      const only = typeof options.only === 'string' ? options.only.split(',') : undefined
      if (only && only.some((g) => !GROUPS.includes(g))) throw new UsageError(`--only takes: ${GROUPS.join(', ')}.`)
      const r = runCheck(target, { only, base: options.base, remote: options.remote === true, history: options.history === true })
      return options.json ? { code: r.code, lines: [JSON.stringify(r, null, 2)] } : r
    }
    case 'branch': {
      if (!/^\d+$/.test(rest[0] ?? '')) throw new UsageError('Usage: branch <issue> [--title <text> --type <level>] [--print] [--dry-run]')
      // A repo with no manifest keeps working. It gets the local branch rule.
      const branching = loadManifest(target) === null ? 'local' : requireManifest(target).modules.branching
      return makeBranch(target, Number(rest[0]), {
        title: options.title,
        type: options.type,
        base: options.base,
        worktree: options.worktree ?? null,
        fetch: options.fetch === true,
        push: options.push === true,
        print: options.print === true,
        dryRun: options['dry-run'] === true,
        branching,
      })
    }
    case 'release': return cmdRelease(target, options)
    case 'test': {
      if (!['small', 'medium', 'large'].includes(rest[0])) throw new UsageError('Usage: test small|medium|large')
      const raw = loadManifest(target)
      if (raw === null) return { code: 0, lines: [`No ${MANIFEST_FILE}. Nothing to run.`] }
      return runSize(target, canonical(raw), rest[0], { base: options.base })
    }
    case 'sweep': return sweep(target, requireManifest(target))
    case 'hierarchy': return cmdHierarchy(target, rest)
    case 'explain': return cmdExplain(target, rest)
    default: throw new UsageError(`Unknown command "${command}". Run: ktemplate help`)
  }
}

try {
  const r = await main(process.argv.slice(2))
  out(r.lines)
  process.exitCode = r.code
} catch (err) {
  if (err instanceof UsageError || err instanceof ManifestError) {
    process.stderr.write(`${err.message}\n`)
    process.exitCode = 2
  } else {
    throw err
  }
}

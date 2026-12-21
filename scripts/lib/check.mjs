// check: writes nothing. Runs V1 to V9, the drift states, Z1 to Z4, the fitness
// checks F2 to F7 and the diff checks (verifier, local STE lint).
// Exit codes: 0 clean, 1 drift or a failed check, 2 an invalid manifest, 3 a hygiene hit.

import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { cutBlocks, lf, sha256 } from './blocks.mjs'
import { REF_ALLOW, refTypes, remoteRefProblem } from './branch.mjs'
import { changeSet, parseAddedLines, resolveBase, showFile, trackedFiles } from './git.mjs'
import { validateHierarchy } from './hierarchy.mjs'
import { denyTerms, readAllow, scanFiles } from './hygiene.mjs'
import { MANIFEST_FILE, canonical, diverged, isOn, validate } from './manifest.mjs'
import { CATALOG, FILES, FILE_BLOCKS, makeContext } from './modules.mjs'
import { readLedger } from './sync.mjs'
import { evaluate as evaluateVerifier } from './verifier.mjs'
import { run as runSte } from './ste.mjs'
import { CI_JOBS, deadStepProblems, jobsOf } from './workflows.mjs'

const BINARY_RE = /\.(png|jpe?g|gif|ico|webp|pdf|zip|gz|tgz|woff2?|ttf|otf|exe|dll|so|dylib|jar)$/i
export const GROUPS = Object.freeze(['drift', 'fitness', 'verifier', 'ste', 'branchref'])

export function loadManifest(target) {
  const path = join(target, MANIFEST_FILE)
  if (!existsSync(path)) return null
  return JSON.parse(readFileSync(path, 'utf8'))
}

function git(cwd, args) {
  const r = spawnSync('git', args, { cwd, encoding: 'utf8' })
  return r.status === 0 ? r.stdout.trim() : null
}

// V9: true or false when the tag can be checked, null when it cannot.
export function tagChecker({ remote, selfHosted }) {
  return (ref) => {
    if (remote) {
      const out = git(CATALOG, ['ls-remote', '--tags', 'https://github.com/Kiriketsuki/kTemplate.git', `refs/tags/${ref}`])
      return out === null ? null : out !== ''
    }
    if (!selfHosted) return null
    const tags = git(CATALOG, ['tag', '-l'])
    if (tags === null || tags === '') return null
    return tags.split('\n').includes(ref)
  }
}

// The drift states of the spec: missing, modified, orphan, stale, conflict.
export function driftProblems(target, manifest) {
  const ctx = makeContext(target, manifest)
  const ledger = readLedger(target)
  const problems = []
  if (ledger.templateRef !== null && ledger.templateRef !== manifest.templateRef) {
    problems.push(`stale .ktemplate/lock.json is at ${ledger.templateRef}, the manifest at ${manifest.templateRef}. Run sync.`)
  }
  for (const entry of FILES) {
    const path = join(target, entry.path)
    const current = existsSync(path) ? lf(readFileSync(path, 'utf8')) : null
    const known = ledger.files[entry.path]
    const want = entry.want(manifest)
    if (!want) {
      if (known !== undefined && current !== null) problems.push(`orphan ${entry.path} belongs to "${entry.module}", which is off.`)
      continue
    }
    if (current === null) {
      problems.push(`missing ${entry.path}. Run sync.`)
      continue
    }
    if (known === undefined) {
      problems.push(`conflict ${entry.path} exists, and the ledger does not list it.`)
      continue
    }
    if (entry.cls === 'owned') {
      if (sha256(current) !== known.sha256) problems.push(`modified ${entry.path} differs from its ledger hash.`)
      else if (current !== entry.render(ctx)) problems.push(`stale ${entry.path} differs from the template. Run sync.`)
      continue
    }
    if (entry.blocks) {
      const style = FILE_BLOCKS[entry.path]
      const have = cutBlocks(current, style).blocks.map((b) => b.module)
      const want = entry.blocks(ctx).map((b) => b.module)
      for (const m of have.filter((x) => !want.includes(x))) problems.push(`orphan block "${m}" in ${entry.path}: the module is off.`)
      for (const m of want.filter((x) => !have.includes(x))) problems.push(`missing block "${m}" in ${entry.path}. Run sync.`)
    }
  }
  for (const path of Object.keys(ledger.files)) {
    if (!FILES.some((f) => f.path === path)) problems.push(`orphan ${path} is in the ledger, and no module owns it.`)
  }
  return problems
}

// Z1 and Z2.
export function zeroResidueProblems(target, manifest) {
  const problems = []
  const ledger = readLedger(target)
  for (const path of Object.keys(ledger.files).filter((p) => p.startsWith('.github/workflows/'))) {
    const full = join(target, path)
    if (!existsSync(full)) continue
    const text = lf(readFileSync(full, 'utf8'))
    problems.push(...deadStepProblems(path, text))
    if (path === '.github/workflows/ci.yml') {
      for (const job of jobsOf(text)) {
        if (!(job in CI_JOBS) || !isOn(manifest, CI_JOBS[job])) problems.push(`Z1 ${path} job "${job}" maps to no module that is on.`)
      }
    }
  }
  const hookExists = existsSync(join(target, '.githooks/pre-push'))
  if (existsSync(join(target, '.git'))) {
    const hooksPath = git(target, ['config', '--local', '--get', 'core.hooksPath']) ?? ''
    if (hookExists && hooksPath !== '.githooks') problems.push('Z2 .githooks/pre-push exists, and core.hooksPath is not .githooks. Run sync.')
    if (!hookExists && hooksPath === '.githooks') problems.push('Z2 core.hooksPath points at .githooks, and no hook exists. Run sync.')
  }
  return problems
}

function trackedTexts(target) {
  return trackedFiles(target)
    .filter((p) => !BINARY_RE.test(p))
    .map((p) => {
      try {
        return { path: p, text: lf(readFileSync(join(target, p), 'utf8')) }
      } catch {
        return null
      }
    })
    .filter(Boolean)
}

// F3, F4, F6 and F7. F5 (hygiene) runs apart because its exit code is 3.
export function fitnessProblems(target, manifest, texts) {
  const problems = []
  const h = manifest.modules.harness
  if (isOn(manifest, 'harness.agentsMd') && existsSync(join(target, 'AGENTS.md'))) {
    const text = lf(readFileSync(join(target, 'AGENTS.md'), 'utf8'))
    const lines = text.replace(/\n$/, '').split('\n').length
    if (lines > h.agentsMd.maxLines) problems.push(`F3 AGENTS.md has ${lines} lines. The cap is ${h.agentsMd.maxLines}.`)
    for (const m of text.matchAll(/\]\(([^)\s]+)\)/g)) {
      const link = m[1].split('#')[0]
      if (link === '' || /^[a-z]+:/i.test(link)) continue
      if (!existsSync(join(target, link))) problems.push(`F3 AGENTS.md links to ${link}, which does not exist.`)
    }
  }
  for (const { path, text } of texts) {
    const n = text.replace(/\n$/, '').split('\n').length
    if (n > h.fitness.maxFileLines) problems.push(`F4 ${path} has ${n} lines. The cap is ${h.fitness.maxFileLines}.`)
  }
  problems.push(...hierarchyProblems(target, manifest))
  const actionlint = spawnSync('actionlint', ['-version'], { encoding: 'utf8' })
  if (actionlint.status === 0 && existsSync(join(target, '.github/workflows'))) {
    const r = spawnSync('actionlint', [], { cwd: target, encoding: 'utf8' })
    if (r.status !== 0) problems.push(`F7 actionlint: ${(r.stdout || r.stderr).trim().split('\n')[0]}`)
  }
  return problems
}

export function hierarchyProblems(target, manifest) {
  if (!isOn(manifest, 'hierarchy')) return []
  const path = join(target, 'hierarchy.json')
  if (!existsSync(path)) return []
  try {
    return validateHierarchy(JSON.parse(readFileSync(path, 'utf8'))).map((r) => `F6 hierarchy.json: ${r}`)
  } catch (err) {
    return [`F6 hierarchy.json is not valid JSON: ${err.message}`]
  }
}

// check --history: scans every commit on HEAD, like the prior art in spec S7.
// It reads each commit message and each added line. A hit names the commit.
export function historyHits(target, { terms, allow }) {
  const run = (args) => spawnSync('git', args, { cwd: target, encoding: 'utf8', maxBuffer: 512 * 1024 * 1024 })
  const log = run(['log', '--format=%x01%H%x1f%B', 'HEAD'])
  const patch = run(['log', '-p', '-U0', '--no-color', '--no-ext-diff', '--format=%x01%H', 'HEAD'])
  if (log.status !== 0 || patch.status !== 0) return ['H0 git log failed, so the history scan did not run.']
  const hits = []
  for (const entry of log.stdout.split('\x01').filter(Boolean)) {
    const [sha, message = ''] = entry.split('\x1f')
    const r = scanFiles([{ path: `${sha.slice(0, 7)} message`, text: message }], { terms: terms ?? [], allow: [] })
    hits.push(...r.hits)
  }
  for (const entry of patch.stdout.split('\x01').filter(Boolean)) {
    const nl = entry.indexOf('\n')
    const sha = entry.slice(0, nl).trim()
    for (const [path, lines] of parseAddedLines(entry.slice(nl + 1))) {
      const text = lines.map((l) => l.text).join('\n')
      for (const hit of scanFiles([{ path, text }], { terms: terms ?? [], allow }).hits) {
        const [rule, where] = hit.split(' ')
        const index = Number(where.split(':').pop()) - 1
        hits.push(`${rule} ${sha.slice(0, 7)} ${path}:${lines[index]?.line ?? '?'}`)
      }
    }
  }
  return hits
}

// The branch guard of the pre-push hook (issue #24). The hook head saves the
// pre-push stdin in KT_PUSH_REFS once, so this group never reads stdin. Each
// line is "<local ref> <local sha> <remote ref> <remote sha>". A tag push and a
// deletion (a local sha of zeros) pass. KTEMPLATE_BRANCH_GUARD=enforce turns a
// warning into a failure.
export const ZERO_SHA = /^0+$/
export function branchRefProblems(target, env) {
  const text = env.KT_PUSH_REFS ?? ''
  const enforce = env.KTEMPLATE_BRANCH_GUARD === 'enforce'
  const out = { warnings: [], fails: [] }
  if (text.trim() === '') return out
  const types = refTypes(target)
  for (const line of text.split(/\r?\n/)) {
    const [, localSha, remoteRef] = line.trim().split(/\s+/)
    if (!remoteRef?.startsWith('refs/heads/') || ZERO_SHA.test(localSha ?? '')) continue
    const problem = remoteRefProblem(remoteRef, { types, allow: REF_ALLOW })
    if (problem === null) continue
    const name = remoteRef.slice('refs/heads/'.length)
    const msg = `branch-guard[hook] ${name}: ${problem}. Use <type>/<issue>-<slug>, for example task/24-add-the-guard.`
    if (enforce) out.fails.push(msg)
    else out.warnings.push(`warning ${msg}`)
  }
  return out
}

// The union rule: one diff cannot narrow the globs that judge it. With a base
// manifest, the check uses the union of the base and head "code" and "verifier"
// globs, so a diff that empties "code" still counts its own code paths.
function verifierSettings(head, base) {
  const own = head.modules.harness.immutableVerifier
  if (base === null) return own
  const prior = base.modules.harness.immutableVerifier
  const primary = isOn(head, 'harness.immutableVerifier') ? own : prior
  const merge = (key) => [...new Set([...(prior[key] ?? []), ...(own[key] ?? [])])]
  return { ...primary, code: merge('code'), verifier: merge('verifier') }
}

// The diff for the verifier and STE groups, with the base manifest for the union rule.
function diffContext(target, base) {
  const resolved = existsSync(join(target, '.git')) ? resolveBase(target, base) : null
  if (resolved === null) return { change: null, baseManifest: null, base: null }
  const text = showFile(target, resolved.sha, MANIFEST_FILE)
  let baseManifest = null
  try {
    baseManifest = text === null ? null : canonical(JSON.parse(text))
  } catch {
    baseManifest = null
  }
  return { change: changeSet(target, resolved.sha), baseManifest, base: resolved.ref }
}

export function runCheck(target, options = {}) {
  const started = performance.now()
  const env = options.env ?? process.env
  const raw = loadManifest(target)
  if (raw === null && options.history) {
    // T12 runs the history scan on a repo with no manifest, so it needs none.
    const terms = denyTerms(env)
    const hits = historyHits(target, { terms, allow: readAllow(target) })
    const note = terms === null ? ['H3 skipped: no private term list. Set KTEMPLATE_DENY_FILE to check private terms.'] : []
    return { code: hits.length > 0 ? 3 : 0, lines: [...note, ...hits, hits.length > 0 ? 'history scan: hits found' : 'history scan: clean'] }
  }
  if (raw === null) return { code: 0, lines: [`No ${MANIFEST_FILE}. Nothing to check.`] }
  const manifest = canonical(raw)
  const ctx = makeContext(target, manifest)
  const { errors, warnings } = validate(raw, { tagExists: tagChecker({ remote: options.remote, selfHosted: ctx.selfHosted }) })
  if (errors.length > 0) return { code: 2, lines: errors }
  const only = options.only ? new Set(options.only) : new Set(GROUPS)
  const lines = [...warnings, ...diverged(manifest)]
  const fails = []
  let hygieneHits = []
  // P4: an Owner thread may merge, tag and prune, but kTemplate keeps its own
  // fitness checks on.
  if (ctx.selfHosted && !isOn(manifest, 'harness.fitness')) fails.push('P4 harness.fitness stays on in kTemplate itself.')
  if (only.has('drift')) fails.push(...driftProblems(target, manifest), ...zeroResidueProblems(target, manifest))
  if (only.has('fitness')) {
    const fitnessOn = isOn(manifest, 'harness.fitness')
    const texts = fitnessOn || ctx.selfHosted ? trackedTexts(target) : []
    if (fitnessOn) fails.push(...fitnessProblems(target, manifest, texts))
    else fails.push(...hierarchyProblems(target, manifest))
    if (fitnessOn || ctx.selfHosted) {
      const scan = scanFiles(texts, {
        terms: denyTerms(env),
        requireDenyList: manifest.modules.harness.fitness.requireDenyList,
        allow: readAllow(target),
      })
      hygieneHits = scan.hits
      lines.push(...scan.warnings)
    }
  }
  if (options.history) hygieneHits = [...hygieneHits, ...historyHits(target, { terms: denyTerms(env), allow: readAllow(target) })]
  const wantsVerifier = only.has('verifier')
  const wantsSte = only.has('ste') && manifest.modules.steLint === 'local'
  if (wantsVerifier || wantsSte) {
    const diff = diffContext(target, options.base)
    const union = diff.baseManifest !== null && isOn(diff.baseManifest, 'harness.immutableVerifier')
    // With no base ref, the check has no diff. It says so, so a skip is never silent.
    const skipped = `skipped: no base ref (${options.base ?? 'origin/main or main'}). Fetch it or pass --base <ref>.`
    if (wantsVerifier && diff.change === null && isOn(manifest, 'harness.immutableVerifier')) lines.push(`verifier ${skipped}`)
    if (wantsSte && diff.change === null) lines.push(`ste ${skipped}`)
    if (wantsVerifier && (isOn(manifest, 'harness.immutableVerifier') || union) && diff.change !== null) {
      const r = evaluateVerifier(diff.change, verifierSettings(manifest, diff.baseManifest))
      if (r.status === 'fail') fails.push(...r.messages.map((m) => `verifier ${m}`))
      else lines.push(...r.messages.map((m) => `verifier ${m}`))
    }
    if (wantsSte && diff.change !== null) {
      const r = runSte({ target, change: diff.change, env })
      if (r.status === 'fail') fails.push(...r.messages.map((m) => `ste ${m}`))
      else lines.push(...r.messages.map((m) => `ste ${m}`))
    }
  }
  if (only.has('branchref')) {
    const r = branchRefProblems(target, env)
    lines.push(...r.warnings)
    fails.push(...r.fails)
  }
  const ms = Math.round(performance.now() - started)
  const all = [...lines, ...hygieneHits, ...fails]
  const code = hygieneHits.length > 0 ? 3 : fails.length > 0 ? 1 : 0
  all.push(code === 0 ? `ok in ${ms} ms` : `failed in ${ms} ms`)
  return { code, lines: all, hygieneHits, fails, ms }
}

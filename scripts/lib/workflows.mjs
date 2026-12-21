// Renders the thin workflow callers from .github/ci-templates/. The render
// matches scripts/ci-modules.sh byte for byte: a caller pins kTemplate at
// templateRef, and kTemplate itself calls its own library by ./ path. The CLI
// decides at render time which callers exist, so no rendered workflow reads a
// toggle in an "if:" and no job starts only to skip (spec D5, S1 and Z1).

import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { lf } from './blocks.mjs'
import { tagFilters } from './version.mjs'

const UPSTREAM = 'Kiriketsuki/kTemplate'
const PLACEHOLDER = '@KTEMPLATE_REF'

// Each ci.yml job and the module that turns it on. The fitness, verifier and
// medium jobs of the spec wait for their reusable workflows.
export const CI_JOBS = Object.freeze({ checks: 'ci' })

export function renderCaller(catalog, name, ctx) {
  const text = lf(readFileSync(join(catalog, '.github', 'ci-templates', `${name}.yml`), 'utf8'))
  const ref = ctx.manifest.templateRef
  const out = ctx.selfHosted
    ? text.replace(/Kiriketsuki\/kTemplate\/\.github\/workflows\/([A-Za-z0-9._-]*)@KTEMPLATE_REF/g, './.github/workflows/$1')
    : text.replaceAll(PLACEHOLDER, `@${ref}`)
  if (SCHEME_CALLERS.has(name)) return withScheme(out, ctx.manifest.modules.release?.scheme ?? 'semver')
  if (name !== 'ci') return out
  return withCommand(out, ctx.manifest.modules.ci.run)
}

// The callers that run on a release tag. Their tag filters and the "scheme"
// input follow release.scheme.
const SCHEME_CALLERS = new Set(['release', 'docker', 'npm'])

// The semver render stays equal to the ci-modules.sh render. Only the CLI
// renders the calver form, because ci-modules.sh has no manifest to read.
function withScheme(text, scheme) {
  if (scheme === 'semver') return text
  const from = tagFilters('semver')
  const to = tagFilters(scheme)
  let out = text
  from.forEach((f, i) => {
    out = out.replace(`- "${f}"\n`, `- "${to[i]}"\n`)
  })
  if (/\n {8}with:\n/.test(out)) return out.replace(/(\n {8}with:\n)/, `$1            scheme: ${scheme}\n`)
  return out.replace(/(\n {8}uses: [^\n]*reusable-(?:release|docker|npm)\.yml[^\n]*\n)/, `$1        with:\n            scheme: ${scheme}\n`)
}

// ci.run becomes the "command" input of the checks job. An empty list keeps the
// caller equal to the ci-modules.sh render, and the job runs scripts/checks.sh.
function withCommand(text, run) {
  if (!Array.isArray(run) || run.length === 0) return text
  const command = JSON.stringify(run.join(' && '))
  // A function replacement, because the command is user text. In a
  // replacement string, "$&" or "$'" would splice in parts of the caller.
  return text.replace(/(\n {8}uses: [^\n]*reusable-checks\.yml[^\n]*\n)/, (line) => `${line}        with:\n            command: ${command}\n`)
}

export const upstream = UPSTREAM

// Z1: returns the problems of one rendered workflow text.
export function deadStepProblems(path, text) {
  const problems = []
  if (/^\s{2,8}detect:\s*$/m.test(text)) problems.push(`Z1 ${path} holds a "detect" job.`)
  if (/hashFiles\(/.test(text)) problems.push(`Z1 ${path} holds a hashFiles gate.`)
  for (const line of text.split('\n')) {
    if (/^\s*if:/.test(line) && /ktemplate|toggle|modules\./i.test(line)) problems.push(`Z1 ${path} has an "if:" that reads a toggle.`)
  }
  return problems
}

// The jobs of a workflow: the keys one level under "jobs:".
export function jobsOf(text) {
  const body = text.split(/^jobs:\s*$/m)[1] ?? ''
  const indent = /^( +)[\w-]+:\s*$/m.exec(body)?.[1] ?? '  '
  return [...body.matchAll(new RegExp(`^${indent}([\\w-]+):\\s*$`, 'gm'))].map((m) => m[1])
}

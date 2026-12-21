// The module registry: the files each module owns or seeds, the marked blocks it
// adds, and the outside state it can leave behind (spec, Modules and Harness).
// sync, check, explain and the tests all read this one table.

import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { compose, lf } from './blocks.mjs'
import { isOn } from './manifest.mjs'
import { renderCaller } from './workflows.mjs'

export const CATALOG = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
const read = (rel) => lf(readFileSync(join(CATALOG, rel), 'utf8'))

// The command an agent or a hook uses. kTemplate itself runs its own script.
export function cliFor(ctx) {
  return ctx.selfHosted ? 'node scripts/ktemplate.mjs' : `npx github:Kiriketsuki/kTemplate#${ctx.manifest.templateRef}`
}

export function makeContext(target, manifest) {
  const selfHosted = existsSync(target) && realpathSync(target) === realpathSync(CATALOG)
  return { target, manifest, selfHosted }
}

const fill = (text, ctx) =>
  text
    .replaceAll('{{cli}}', cliFor(ctx))
    .replaceAll('{{docs}}', `https://github.com/Kiriketsuki/kTemplate/blob/${ctx.manifest.templateRef}/docs/harness`)

// The AGENTS.md blocks, in file order. Each adds at most five lines.
export const AGENT_BLOCKS = Object.freeze([
  { module: 'hierarchy', on: (m) => isOn(m, 'hierarchy') },
  { module: 'steLint', on: (m) => m.modules.steLint !== 'off' },
  { module: 'harness.fitness', on: (m) => isOn(m, 'harness.fitness') },
  { module: 'harness.immutableVerifier', on: (m) => isOn(m, 'harness.immutableVerifier') },
  { module: 'harness.testSizes', on: (m) => isOn(m, 'harness.testSizes') },
  { module: 'harness.sim', on: (m) => isOn(m, 'harness.sim') },
  { module: 'harness.entropySweep', on: (m) => isOn(m, 'harness.entropySweep') },
])

// The pre-push blocks. The hook exists only while one or more blocks are on (Z2).
export const HOOK_BLOCKS = Object.freeze([
  { module: 'harness.fitness', on: (m) => isOn(m, 'harness.fitness'), cmd: 'kt check --only drift,fitness,verifier || exit $?' },
  { module: 'harness.immutableVerifier', on: (m) => isOn(m, 'harness.immutableVerifier'), cmd: 'kt check --only verifier || exit $?' },
  { module: 'harness.testSizes.small', on: (m) => isOn(m, 'harness.testSizes.small'), cmd: 'kt test small || exit $?' },
  { module: 'steLint', on: (m) => m.modules.steLint === 'local', cmd: 'kt check --only ste || exit $?' },
  // The branch guard turns on only with the harness, so a standard repo gets no
  // new hook. Its CI step still checks the branch name.
  { module: 'hierarchy', on: (m) => isOn(m, 'hierarchy') && isOn(m, 'harness'), cmd: 'kt check --only branchref || exit $?' },
])

function agentBlocks(ctx) {
  return AGENT_BLOCKS.filter((b) => b.on(ctx.manifest)).map((b) => ({
    module: b.module,
    body: fill(read(`templates/agents/blocks/${b.module}.md`), ctx),
  }))
}

function hookBlocks(ctx) {
  return HOOK_BLOCKS.filter((b) => b.on(ctx.manifest)).map((b) => ({ module: b.module, body: b.cmd }))
}

function renderHook(ctx) {
  const ref = ctx.manifest.templateRef
  const head = [
    '#!/bin/sh',
    '# Owned by ktemplate. Edit ktemplate.json, then run ktemplate sync.',
    '# sync sets git config core.hooksPath to .githooks, so git runs this file.',
    `REF="${ref}"`,
    'kt() {',
    '  if [ -n "${KTEMPLATE_CLI:-}" ]; then',
    '    node "$KTEMPLATE_CLI" "$@"',
    '  elif [ -f scripts/ktemplate.mjs ] && [ -d skins ]; then',
    '    node scripts/ktemplate.mjs "$@"',
    '  else',
    '    npx --offline --yes "github:Kiriketsuki/kTemplate#$REF" "$@"',
    '  fi',
    '}',
    'if ! kt --version >/dev/null 2>&1; then',
    '  echo "ktemplate: the CLI at $REF is not in the npm cache. Run: npx --yes github:Kiriketsuki/kTemplate#$REF sync" >&2',
    '  exit 1',
    'fi',
    '# git gives the pushed refs on stdin. The head reads stdin once, so a block',
    '# that reads stdin first cannot hide the refs from the branch guard. A hook',
    '# that a person runs in a terminal reads nothing.',
    'KT_PUSH_REFS=""',
    'if [ ! -t 0 ]; then',
    '  KT_PUSH_REFS=$(cat)',
    'fi',
    'export KT_PUSH_REFS',
  ].join('\n')
  return `${compose(head, hookBlocks(ctx), 'sh').replace(/\n$/, '')}\nexit 0\n`
}

function renderHierarchy(ctx) {
  const doc = JSON.parse(read(`skins/${ctx.manifest.modules.hierarchy.skin}.json`))
  return `${JSON.stringify(doc, null, 2)}\n`
}

// git-cliff finds the previous release by tag_pattern. A calver repo needs the
// calver form there, or the notes of each release start at the first commit.
const SEMVER_TAG_PATTERN = String.raw`# Strict semver tags only. The old calendar tags (v26.0.1.4) have four parts,
# so git-cliff skips them.
tag_pattern = '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'`
const CALVER_TAG_PATTERN = String.raw`# Calver tags only (release.scheme calver): vYY.MAJOR.MINOR.PATCH[suffix].
# The parts after YY take no leading zero, as in the release workflow. So a
# zero-padded tag such as v26.03.1.0 does not match, and git-cliff skips it.
tag_pattern = '^v[0-9]{2}\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)[a-z]*$'`

// A calver repo takes no first tag from git-cliff, because "initial_tag" holds
// a semver value. The [bump] table keeps only the pointer to the real command.
const CALVER_BUMP = String.raw`[bump]
# The calver scheme takes its tag from the calendar, not from git-cliff. To see
# the tag to push, run: npx github:Kiriketsuki/kTemplate#<ref> release --dry-run
`

const BUMP_TABLE = /^\[bump\]\n[\s\S]*$/m

function renderCliff(ctx) {
  const text = read('cliff.toml')
  if (ctx.manifest.modules.release?.scheme !== 'calver') return text
  if (!text.includes(SEMVER_TAG_PATTERN)) throw new Error('cliff.toml has no semver tag_pattern block to replace.')
  if (!BUMP_TABLE.test(text)) throw new Error('cliff.toml has no [bump] table to replace.')
  // Function replacements, because "$'" in a replacement string is special.
  return text.replace(SEMVER_TAG_PATTERN, () => CALVER_TAG_PATTERN).replace(BUMP_TABLE, () => CALVER_BUMP)
}

const owned = (path, module, want, render) => Object.freeze({ path, module, cls: 'owned', want, render })
const seeded = (path, module, want, render, blocks = null) => Object.freeze({ path, module, cls: 'seeded', want, render, blocks })

export const FILES = Object.freeze([
  owned('.github/workflows/ci.yml', 'ci', (m) => isOn(m, 'ci'), (c) => renderCaller(CATALOG, 'ci', c)),
  owned('.github/workflows/release.yml', 'release', (m) => isOn(m, 'release'), (c) => renderCaller(CATALOG, 'release', c)),
  seeded('cliff.toml', 'release', (m) => isOn(m, 'release'), renderCliff),
  owned('.github/workflows/issue-branch-handler.yml', 'branching', (m) => m.modules.branching === 'legacy-action', (c) => renderCaller(CATALOG, 'issue-branch-handler', c)),
  owned('.github/actions/sanitize-branch-name/action.yml', 'branching', (m) => m.modules.branching === 'legacy-action', () => read('.github/actions/sanitize-branch-name/action.yml')),
  owned('hierarchy.json', 'hierarchy', (m) => isOn(m, 'hierarchy'), renderHierarchy),
  seeded('AGENTS.md', 'harness.agentsMd', (m) => isOn(m, 'harness.agentsMd'), (c) => fill(read('templates/agents/AGENTS.md'), c), agentBlocks),
  seeded('CLAUDE.md', 'harness.agentsMd', (m) => isOn(m, 'harness.agentsMd'), () => read('templates/agents/CLAUDE.md')),
  owned('.github/workflows/ste-lint.yml', 'steLint', (m) => m.modules.steLint === 'ci' && isOn(m, 'ci'), (c) => renderCaller(CATALOG, 'ste-lint', c)),
  owned('.github/workflows/visual-explainer.yml', 'docs', (m) => isOn(m, 'docs'), (c) => renderCaller(CATALOG, 'visual-explainer', c)),
  owned('.github/workflows/docker.yml', 'publish.docker', (m) => isOn(m, 'publish.docker'), (c) => renderCaller(CATALOG, 'docker', c)),
  owned('.github/workflows/npm.yml', 'publish.npm', (m) => isOn(m, 'publish.npm'), (c) => renderCaller(CATALOG, 'npm', c)),
  owned('.githooks/pre-push', 'core', (m) => HOOK_BLOCKS.some((b) => b.on(m)), renderHook),
])

export const FILE_BLOCKS = Object.freeze({ 'AGENTS.md': 'md', '.githooks/pre-push': 'sh' })

// The blocks a file holds under a manifest, for the ledger.
export function blocksOf(entry, ctx) {
  if (entry.path === '.githooks/pre-push') return hookBlocks(ctx).map((b) => b.module)
  if (entry.blocks) return entry.blocks(ctx).map((b) => b.module)
  return undefined
}

export { agentBlocks }

// Outside state per module. Each item has an id for keep.remote and the command
// that removes it (spec D7, Z4).
export const OUTSIDE = Object.freeze({
  release: [{ id: 'releases', what: 'tags and GitHub releases', cmd: 'gh release list, then gh release delete <tag> --cleanup-tag' }],
  'branching=legacy-action': [
    { id: 'label:start', what: 'the "start" label', cmd: 'gh label delete start --yes' },
    { id: 'variable:BRANCH_BASE', what: 'the BRANCH_BASE repo variable', cmd: 'gh variable delete BRANCH_BASE' },
  ],
  hierarchy: [{ id: 'labels:hierarchy', what: 'the type labels of the skin', cmd: 'gh label delete <label> --yes, once per type label' }],
  docs: [
    { id: 'branch:visual-explainer', what: 'the visual-explainer branch', cmd: 'git push origin --delete visual-explainer' },
    { id: 'pages', what: 'the GitHub Pages site', cmd: 'gh api -X DELETE repos/{owner}/{repo}/pages' },
  ],
  'publish.docker': [{ id: 'images', what: 'the ghcr.io images', cmd: 'delete the package versions in GitHub Packages by hand' }],
  'publish.npm': [{ id: 'packages:npm', what: 'the npm versions in GitHub Packages', cmd: 'delete the package versions in GitHub Packages by hand' }],
  'harness.immutableVerifier': [{ id: 'label:approve', what: 'the verifier approve label', cmd: 'gh label delete verifier-change-ok --yes' }],
  'harness.sim': [{ id: 'kimemory', what: 'the KIMemory events tagged with this repo', cmd: 'archive them in the KIMemory store by hand' }],
  'harness.entropySweep': [{ id: 'schedule', what: 'the weekly sweep on the Owner thread', cmd: 'remove the schedule from the Owner thread' }],
})

export function outsideOn(m, key) {
  if (key === 'branching=legacy-action') return m.modules.branching === 'legacy-action'
  return isOn(m, key)
}

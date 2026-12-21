import { execFileSync } from 'node:child_process'
import { writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { FILES, AGENT_BLOCKS, HOOK_BLOCKS } from '../../scripts/lib/modules.mjs'
import {
  TREE,
  PRESET_NAMES,
  presetManifest,
  getAt,
  isOn,
} from '../../scripts/lib/manifest.mjs'

const repo = fileURLToPath(new URL('../../', import.meta.url))
const git = (...args) =>
  execFileSync('git', args, { cwd: repo, encoding: 'utf8' }).trim()
// These are verified public PR head refs. Git retains the merge and tag after a head is deleted.
const cases = [
  {
    tag: 'v0.1.0',
    issue: 27,
    branch: 'task/27-prepare-ktemplate-to-retrofit-the-legacy-repos',
  },
  {
    tag: 'v0.1.1',
    issue: 29,
    branch: 'task/29-fix-the-defects-from-the-first-retrofit-pilot',
  },
]
const history = git(
  'log',
  '--first-parent',
  '--reverse',
  '--format=%H%x09%as%x09%s',
  cases.at(-1).tag,
)
  .split('\n')
  .map((line) => {
    const [sha, date, subject] = line.split('\t')
    const pr = Number(subject.match(/\(#(\d+)\)$/)?.[1]) || null
    const files = git(
      'diff-tree',
      '--root',
      '--no-commit-id',
      '--name-only',
      '-r',
      sha,
    )
      .split('\n')
      .filter(Boolean).length
    return { sha, date, pr, files, subject: subject.replace(/ \(#\d+\)$/, '') }
  })
const releases = cases.map((example) => {
  const sha = git('rev-parse', example.tag + '^{commit}')
  const merge = history.find((entry) => entry.sha === sha)
  if (!merge?.pr) throw Error('Missing release PR for ' + example.tag)
  return { ...example, ...merge }
})
const presets = Object.fromEntries(
  PRESET_NAMES.map((name) => [name, presetManifest(name)]),
)
const modules = []
function collect(tree, prefix = '') {
  for (const [key, node] of Object.entries(tree)) {
    const path = prefix + key
    if (node.kind !== 'group') {
      const defaults = Object.fromEntries(
        Object.entries(presets).map(([name, m]) => {
          const raw = getAt(m, path)
          return [
            name,
            {
              enabled: isOn(m, path),
              value: typeof raw === 'object' ? raw.enabled : raw,
            },
          ]
        }),
      )
      const files = FILES.filter((f) => f.module === path).map(
        ({ path, cls }) => ({ path, role: cls }),
      )
      if (AGENT_BLOCKS.some((b) => b.module === path))
        files.push({ path: 'AGENTS.md', role: 'block' })
      if (HOOK_BLOCKS.some((b) => b.module === path))
        files.push({ path: '.githooks/pre-push', role: 'block' })
      modules.push({
        path,
        defaults,
        values: node.values ?? ['on', 'off'],
        settings: node.settings ?? {},
        files,
      })
    }
    if (node.children) collect(node.children, path + '.')
  }
}
collect(TREE)
const data = {
  history,
  releases,
  modules,
  presets,
  sharedFiles: FILES.filter((f) => f.module === 'core').map((f) => f.path),
}
await writeFile(
  new URL('../../docs/site/atlas.json', import.meta.url),
  JSON.stringify(data, null, 2) + '\n',
)
console.log(
  'Built ' +
    modules.length +
    ' module entries and ' +
    history.length +
    ' historical revisions.',
)

// @size medium
// The acceptance scenarios of the modular toggles spec that need a real repo:
// presets, the harness master switch, seeded files, hooks, outside state,
// invalid manifests and hygiene exit codes.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, describe, test } from 'node:test'
import { FILES } from '../../scripts/lib/modules.mjs'
import { canonical } from '../../scripts/lib/manifest.mjs'
import { cli, commitAll, git, listFiles, presetRepo, readJson, removeDir, tempDir, writeFiles, writeJson } from '../helpers/repo.mjs'

const made = []
const repo = (preset) => {
  const dir = presetRepo(preset)
  made.push(dir)
  return dir
}
after(() => made.forEach(removeDir))

const read = (dir, rel) => readFileSync(join(dir, rel), 'utf8')
const hooksPath = (dir) => git(dir, ['config', '--local', '--get', 'core.hooksPath']).out.trim()

describe('each preset passes its own check', () => {
  for (const preset of ['minimal', 'standard', 'agentic']) {
    test(`${preset}: check exits 0, no file of an off module, a second sync prints no changes`, () => {
      const dir = repo(preset)
      const check = cli(dir, ['check'])
      assert.equal(check.code, 0, check.out)
      const m = canonical(readJson(dir, 'ktemplate.json'))
      const present = new Set(listFiles(dir))
      for (const f of FILES) assert.equal(present.has(f.path), f.want(m), `${preset}: ${f.path}`)
      assert.match(cli(dir, ['sync']).out, /^no changes$/m)
    })
  }

  test('minimal holds no harness file and no dead step', () => {
    const dir = repo('minimal')
    const files = listFiles(dir)
    for (const p of ['AGENTS.md', 'CLAUDE.md', '.githooks/pre-push', 'hierarchy.json']) assert.ok(!files.includes(p), p)
    for (const p of files.filter((x) => x.startsWith('.github/workflows/'))) {
      assert.doesNotMatch(read(dir, p), /detect|hashFiles/, p)
    }
    assert.equal(hooksPath(dir), '')
  })
})

describe('the harness turns off as one unit', () => {
  test('harness off removes every harness file, job and hook block', () => {
    const dir = repo('agentic')
    const r = cli(dir, ['toggle', 'harness', 'off'])
    assert.equal(r.code, 0, r.out)
    assert.ok(!existsSync(join(dir, 'AGENTS.md')))
    assert.ok(!existsSync(join(dir, 'CLAUDE.md')))
    const ci = read(dir, '.github/workflows/ci.yml')
    for (const job of ['fitness', 'verifier', 'medium']) assert.doesNotMatch(ci, new RegExp(`^  ${job}:`, 'm'))
    if (existsSync(join(dir, '.githooks/pre-push'))) assert.doesNotMatch(read(dir, '.githooks/pre-push'), /ktemplate:harness/)
    assert.equal(cli(dir, ['check']).code, 0)
  })

  test('off and on again gives the same bytes', () => {
    const dir = repo('agentic')
    commitAll(dir, 'chore: add the agentic preset')
    assert.equal(cli(dir, ['toggle', 'harness', 'off']).code, 0)
    assert.equal(cli(dir, ['toggle', 'harness', 'on']).code, 0)
    assert.equal(git(dir, ['status', '--porcelain']).out.trim(), '')
  })

  test('an edited seeded file stops the toggle', () => {
    const dir = repo('agentic')
    writeFileSync(join(dir, 'AGENTS.md'), `${read(dir, 'AGENTS.md')}\nA local note from the user.\n`)
    const r = cli(dir, ['toggle', 'harness.agentsMd', 'off'])
    assert.equal(r.code, 1, r.out)
    assert.match(r.out, /AGENTS\.md/)
    assert.match(r.out, /--force/)
    assert.match(r.out, /keep\.files/)
    assert.equal(canonical(readJson(dir, 'ktemplate.json')).modules.harness.agentsMd.enabled, true, 'a refused toggle leaves the manifest')
  })

  test('a block change never counts as a user edit of AGENTS.md', () => {
    const dir = repo('agentic')
    assert.equal(cli(dir, ['toggle', 'harness.sim', 'off']).code, 0)
    assert.doesNotMatch(read(dir, 'AGENTS.md'), /ktemplate:harness\.sim/)
    const r = cli(dir, ['toggle', 'harness', 'off'])
    assert.equal(r.code, 0, r.out)
    assert.ok(!existsSync(join(dir, 'AGENTS.md')))
  })
})

describe('hooks and outside state', () => {
  test('the last hook block takes the hook and core.hooksPath with it', () => {
    const dir = repo('standard')
    assert.equal(cli(dir, ['toggle', 'steLint', 'local']).code, 0)
    assert.ok(existsSync(join(dir, '.githooks/pre-push')))
    assert.equal(hooksPath(dir), '.githooks')
    assert.equal(cli(dir, ['toggle', 'steLint', 'off']).code, 0)
    assert.ok(!existsSync(join(dir, '.githooks/pre-push')))
    assert.equal(hooksPath(dir), '')
  })

  test('sync leaves a foreign core.hooksPath alone', () => {
    const dir = repo('standard')
    git(dir, ['config', 'core.hooksPath', '.husky'])
    assert.equal(cli(dir, ['sync']).code, 0)
    assert.equal(hooksPath(dir), '.husky')
  })

  test('disabling docs leaves the Pages branch and prints the command', () => {
    const dir = repo('standard')
    assert.equal(cli(dir, ['toggle', 'docs', 'on']).code, 0)
    const r = cli(dir, ['toggle', 'docs', 'off'])
    assert.equal(r.code, 0, r.out)
    assert.match(r.out, /git push origin --delete visual-explainer/)
  })

  test('keep.remote hides an outside item that the user keeps', () => {
    const dir = repo('standard')
    assert.equal(cli(dir, ['toggle', 'docs', 'on']).code, 0)
    const m = readJson(dir, 'ktemplate.json')
    m.keep.remote = ['branch:visual-explainer']
    writeJson(dir, 'ktemplate.json', m)
    const r = cli(dir, ['toggle', 'docs', 'off'])
    assert.doesNotMatch(r.out, /visual-explainer branch/)
    assert.match(r.out, /pages/)
  })
})

describe('invalid manifests stop early', () => {
  test('STE lint in CI with CI off exits 2 and names V2', () => {
    const dir = repo('standard')
    assert.equal(cli(dir, ['toggle', 'ci', 'off']).code, 0)
    const r = cli(dir, ['toggle', 'steLint', 'ci'])
    assert.equal(r.code, 2)
    assert.match(r.out, /V2/)
  })

  test('an unknown key exits 2 and names V1', () => {
    const dir = repo('minimal')
    const m = readJson(dir, 'ktemplate.json')
    m.modules.extra = true
    writeJson(dir, 'ktemplate.json', m)
    const r = cli(dir, ['check'])
    assert.equal(r.code, 2)
    assert.match(r.out, /V1/)
  })

  test('init refuses an existing manifest with exit 2', () => {
    const dir = repo('minimal')
    assert.equal(cli(dir, ['init', '--preset', 'agentic']).code, 2)
  })

  test('toggle never changes the preset field', () => {
    const dir = repo('standard')
    assert.equal(cli(dir, ['toggle', 'release', 'off']).code, 0)
    assert.equal(readJson(dir, 'ktemplate.json').preset, 'standard')
    assert.match(cli(dir, ['check']).out, /diverged release/)
  })

  test('a repo with no manifest passes check with exit 0', () => {
    const dir = tempDir('bare')
    made.push(dir)
    assert.equal(cli(dir, ['check']).code, 0)
  })
})

describe('hygiene blocks leaks with exit 3', () => {
  const SEP = String.fromCharCode(92)
  const leaks = {
    H1: `const p = '${['C:', 'Users', 'synthetic-user', 'x'].join(SEP + SEP)}'`,
    H2: `id: ${['laptop', 'P-0123456789ABCDEF'].join('.')}`,
    H3: 'a note about Synthcorp plans',
  }
  for (const [rule, line] of Object.entries(leaks)) {
    test(`a tracked file with ${rule} fails`, () => {
      const dir = repo('agentic')
      writeFiles(dir, { 'notes.txt': [line] })
      git(dir, ['add', 'notes.txt'])
      const deny = join(dir, '..', `${rule}-deny.txt`)
      writeFileSync(deny, 'Synthcorp\n')
      made.push(deny)
      const r = cli(dir, ['check'], { KTEMPLATE_DENY_FILE: deny })
      assert.equal(r.code, 3, r.out)
      assert.match(r.out, new RegExp(`^${rule} notes\\.txt:1$`, 'm'))
      assert.doesNotMatch(r.out, /Synthcorp/, 'an H3 hit never prints the term')
    })
  }

  test('requireDenyList fails closed when no list exists', () => {
    const dir = repo('agentic')
    const m = readJson(dir, 'ktemplate.json')
    m.modules.harness.fitness.requireDenyList = true
    writeJson(dir, 'ktemplate.json', m)
    assert.equal(cli(dir, ['check']).code, 3)
  })
})

describe('D8: a v0 sKiss hierarchy.json converts on init', () => {
  test('the v0 file converts, adds repo and passes hierarchy check', () => {
    const dir = tempDir('v0')
    made.push(dir)
    const v0 = JSON.parse(readFileSync(new URL('../fixtures/hierarchy/skiss-map.json', import.meta.url), 'utf8'))
    writeJson(dir, 'hierarchy.json', { skins: v0.skins })
    const r = cli(dir, ['init', '--preset', 'standard'])
    assert.equal(r.code, 0, r.out)
    assert.match(r.out, /convert hierarchy\.json/)
    const doc = readJson(dir, 'hierarchy.json')
    assert.equal(doc.levels.repo.name, 'Repository')
    assert.equal(cli(dir, ['hierarchy', 'check']).code, 0)
    assert.equal(cli(dir, ['check']).code, 0)
  })
})

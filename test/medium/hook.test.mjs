// @size medium
// E8 and E10: the rendered pre-push hook. git runs it through a real push, so the
// shell is the one git ships on each platform (Git Bash on Windows, sh on Linux).
import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, test } from 'node:test'
import { DEFAULT_TEMPLATE_REF } from '../../scripts/lib/manifest.mjs'
import { git, gitOk, presetRepo, removeDir, tempDir } from '../helpers/repo.mjs'

const made = []
after(() => made.forEach(removeDir))

function withOrigin(preset) {
  const dir = presetRepo(preset)
  const origin = tempDir('hook-origin')
  made.push(dir, origin)
  gitOk(origin, ['init', '-q', '--bare', '-b', 'main'])
  gitOk(dir, ['remote', 'add', 'origin', origin])
  gitOk(dir, ['add', '-A'])
  gitOk(dir, ['commit', '-q', '--no-verify', '-m', 'chore: add the manifest'])
  return dir
}

test('the hook is POSIX sh with LF line ends', () => {
  const dir = withOrigin('agentic')
  const text = readFileSync(join(dir, '.githooks/pre-push'), 'utf8')
  assert.ok(text.startsWith('#!/bin/sh\n'))
  assert.ok(!text.includes('\r'))
  assert.doesNotMatch(text, /\[\[|^function |\$\{[^}]*\/\/|local /m)
})

test('a clean agentic repo pushes through the hook', () => {
  const dir = withOrigin('agentic')
  const m = JSON.parse(readFileSync(join(dir, 'ktemplate.json'), 'utf8'))
  // The repo has no package.json, so the Small slot runs a command that passes.
  m.modules.harness.testSizes.small.cmd = 'node -e 0'
  writeFileSync(join(dir, 'ktemplate.json'), `${JSON.stringify(m, null, 2)}\n`)
  gitOk(dir, ['commit', '-q', '--no-verify', '-am', 'chore: set the small command'])
  const push = git(dir, ['push', '-q', 'origin', 'main'])
  assert.equal(push.code, 0, push.out)
})

test('E10: with an empty npm cache and no network, the hook exits 1 and prints the sync command', () => {
  const dir = withOrigin('agentic')
  const cache = tempDir('npm-cache')
  made.push(cache)
  const push = git(dir, ['push', '-q', 'origin', 'main'], {
    KTEMPLATE_CLI: '',
    npm_config_cache: cache,
    npm_config_offline: 'true',
  })
  assert.notEqual(push.code, 0)
  assert.ok(push.out.includes(`not in the npm cache. Run: npx --yes github:Kiriketsuki/kTemplate#${DEFAULT_TEMPLATE_REF} sync`), push.out)
})

// E13: the branch guard through a real git push. The Small slot runs first in
// the hook. In the attack case that slot reads all of stdin, so the guard sees
// the refs only because the hook head saved them.
function guardRepo(smallCmd = 'node -e 0') {
  const dir = withOrigin('agentic')
  const m = JSON.parse(readFileSync(join(dir, 'ktemplate.json'), 'utf8'))
  m.modules.harness.testSizes.small.cmd = smallCmd
  writeFileSync(join(dir, 'ktemplate.json'), `${JSON.stringify(m, null, 2)}\n`)
  gitOk(dir, ['commit', '-q', '--no-verify', '-am', 'chore: set the small command'])
  gitOk(dir, ['push', '-q', '--no-verify', 'origin', 'main'])
  return dir
}

test('E13: the hook holds the branch guard after the Small slot', () => {
  const text = readFileSync(join(guardRepo(), '.githooks/pre-push'), 'utf8')
  assert.ok(text.indexOf('KT_PUSH_REFS=$(cat)') < text.indexOf('kt test small'))
  assert.ok(text.indexOf('kt test small') < text.indexOf('kt check --only branchref'))
})

test('E13: warn mode lets a provider push through with a hook warning', () => {
  const dir = guardRepo()
  const push = git(dir, ['push', 'origin', 'HEAD:t3/x'])
  assert.equal(push.code, 0, push.out)
  assert.match(push.out, /branch-guard\[hook\] t3\/x: "t3\/" is a provider prefix/)
})

test('E13: enforce mode refuses a provider push and passes the rest', () => {
  const dir = guardRepo()
  const enforce = { KTEMPLATE_BRANCH_GUARD: 'enforce' }
  const bad = git(dir, ['push', 'origin', 'HEAD:t3/x'], enforce)
  assert.notEqual(bad.code, 0, bad.out)
  assert.match(bad.out, /branch-guard\[hook\] t3\/x/)
  assert.equal(git(dir, ['push', '-q', 'origin', 'HEAD:task/1-x'], enforce).code, 0)
  gitOk(dir, ['tag', 'v0.0.1'])
  assert.equal(git(dir, ['push', '-q', 'origin', 'v0.0.1'], enforce).code, 0)
  gitOk(dir, ['push', '-q', '--no-verify', 'origin', 'HEAD:refs/heads/claude/old'])
  const del = git(dir, ['push', '-q', 'origin', '--delete', 'claude/old'], enforce)
  assert.equal(del.code, 0, del.out)
})

test('E13 attack: a block that drains stdin first does not blind the guard', () => {
  const dir = guardRepo('node -e "process.stdin.resume()"')
  const bad = git(dir, ['push', 'origin', 'HEAD:codex/20-x'], { KTEMPLATE_BRANCH_GUARD: 'enforce' })
  assert.notEqual(bad.code, 0, bad.out)
  assert.match(bad.out, /branch-guard\[hook\] codex\/20-x/)
})

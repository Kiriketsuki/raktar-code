// Immutable verifier (spec, Harness, immutableVerifier). A verifier is a file that
// decides whether code is correct: a fixture, a golden file, a fitness rule. A
// diff that changes a "code" path and a "verifier" path at once fails.
//
// Two additions to the spec contract, proposed to the owner thread:
//   1. The manifest and the ledger count as verifier files, so one diff cannot
//      switch the check off and change code.
//   2. Local escape: a "Verifier-Change: <reason>" commit trailer passes the
//      local check. No CI job checks the approve label yet, because
//      reusable-verifier.yml is not built. Until it is, CI does not run this check.

import { matchesAny } from './glob.mjs'

const ALWAYS_VERIFIER = Object.freeze(['ktemplate.json', '.ktemplate/lock.json'])
const TRAILER_RE = /^Verifier-Change:[ \t]*\S/im

export function classify(path, settings) {
  const verifier = ALWAYS_VERIFIER.includes(path) || matchesAny(path, settings.verifier)
  const code = !verifier && matchesAny(path, settings.code)
  return { code, verifier }
}

// change: { files: [{ path, oldPath, status }], commits: [{ message }] }.
export function evaluate(change, settings) {
  const paths = (f) => [f.path, f.oldPath].filter(Boolean)
  const code = change.files.filter((f) => paths(f).some((p) => classify(p, settings).code))
  const verifier = change.files.filter((f) => paths(f).some((p) => classify(p, settings).verifier))
  if (code.length === 0 || verifier.length === 0) return { status: 'pass', messages: [] }
  const list = (fs) => fs.map((f) => `${f.status} ${f.path}`).join(', ')
  const detail = [`code: ${list(code)}`, `verifier: ${list(verifier)}`]
  if (change.commits.some((c) => TRAILER_RE.test(c.message))) {
    return { status: 'pass', messages: ['A Verifier-Change trailer allows this change locally. CI still needs the approve label.', ...detail] }
  }
  return {
    status: 'fail',
    messages: [
      'The diff changes code and the verifier files that judge it.',
      ...detail,
      `Split the change. Or get the "${settings.approveLabel}" label from a person, and add a "Verifier-Change: <reason>" trailer for the local check.`,
    ],
  }
}

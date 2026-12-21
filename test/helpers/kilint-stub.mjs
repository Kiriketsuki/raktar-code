// A stand-in for kilint, so that the STE tests run on a machine with no kilint.
// It prints the same JSON shape as "kilint --format json" and flags two rules
// only: the em dash (PUN002) and the long word "leverage" (WRD002). The real
// kilint flags both as errors too. Run with no arguments, it prints an empty report.

import { readFileSync } from 'node:fs'

const args = process.argv.slice(2)
if (args.includes('--version')) {
  process.stdout.write('kilint-stub 1.0.0\n')
  process.exit(0)
}

const VALUE_FLAGS = new Set(['--format', '--profile', '--config', '--as', '--select', '--ignore'])
const paths = []
for (let i = 0; i < args.length; i++) {
  if (VALUE_FLAGS.has(args[i])) i += 1
  else if (!args[i].startsWith('--')) paths.push(args[i])
}

const RULES = [
  { re: /\u2014/, rule_id: 'PUN002', message: 'em-dash' },
  { re: /\bleverage\b/i, rule_id: 'WRD002', message: 'long word: "leverage"' },
]

const files = paths.map((path) => {
  const violations = []
  readFileSync(path, 'utf8')
    .split('\n')
    .forEach((text, i) => {
      for (const r of RULES) {
        if (r.re.test(text)) violations.push({ line: i + 1, col: 1, severity: 'error', rule_id: r.rule_id, message: r.message })
      }
    })
  return { path, violations }
})
process.stdout.write(`${JSON.stringify({ version: 'stub', files })}\n`)

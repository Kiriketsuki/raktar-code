// Marked blocks inside a shared file (spec, Zero-residue rules, Markers).
// Markdown: <!-- ktemplate:<module> start --> ... <!-- ktemplate:<module> end -->
// Shell and YAML: # ktemplate:<module> start ... # ktemplate:<module> end

import { createHash } from 'node:crypto'

const STYLES = Object.freeze({
  md: Object.freeze({ start: (m) => `<!-- ktemplate:${m} start -->`, end: (m) => `<!-- ktemplate:${m} end -->`, re: /^<!-- ktemplate:([\w.=-]+) (start|end) -->$/ }),
  sh: Object.freeze({ start: (m) => `# ktemplate:${m} start`, end: (m) => `# ktemplate:${m} end`, re: /^# ktemplate:([\w.=-]+) (start|end)$/ }),
})

export const sha256 = (text) => createHash('sha256').update(text, 'utf8').digest('hex')
export const lf = (text) => text.replace(/\r\n/g, '\n')

// Splits a file into its base text and its marked blocks.
export function cutBlocks(text, style = 'md') {
  const s = STYLES[style]
  const base = []
  const blocks = []
  let open = null
  for (const line of lf(text).split('\n')) {
    const m = s.re.exec(line.trim())
    if (m && m[2] === 'start' && open === null) open = { module: m[1], lines: [] }
    else if (m && m[2] === 'end' && open !== null && m[1] === open.module) {
      blocks.push({ module: open.module, body: open.lines.join('\n') })
      open = null
    } else if (open !== null) open.lines.push(line)
    else base.push(line)
  }
  if (open !== null) base.push(s.start(open.module), ...open.lines)
  return { base: tidy(base.join('\n')), blocks }
}

// Collapses runs of blank lines and ends the text with one newline.
export function tidy(text) {
  return `${text.replace(/[ \t]+$/gm, '').replace(/\n{3,}/g, '\n\n').replace(/\s+$/, '')}\n`
}

// Puts the blocks after the base text, in the given order.
export function compose(base, blocks, style = 'md') {
  const s = STYLES[style]
  const parts = [tidy(base).replace(/\n$/, '')]
  for (const b of blocks) parts.push(`${s.start(b.module)}\n${b.body.replace(/\n$/, '')}\n${s.end(b.module)}`)
  return `${parts.join('\n\n')}\n`
}

// The seed hash covers the file with every block cut out, so a block change
// never counts as a user edit.
export function seedHash(text, style = 'md') {
  return sha256(cutBlocks(text, style).base)
}

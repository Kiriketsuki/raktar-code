// Converts a path glob to a regular expression. "**/" matches zero or more
// directories, "**" matches anything, and "*" matches within one segment.
const SPECIAL = new Set(['.', '+', '^', '$', '{', '}', '(', ')', '|', '[', ']', '\\'])

export function globToRegExp(glob) {
  let out = ''
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i]
    if (c === '*' && glob[i + 1] === '*') {
      const slash = glob[i + 2] === '/'
      out += slash ? '(?:.*/)?' : '.*'
      i += slash ? 2 : 1
    } else if (c === '*') out += '[^/]*'
    else if (c === '?') out += '[^/]'
    else out += SPECIAL.has(c) ? `\\${c}` : c
  }
  return new RegExp(`^${out}$`)
}

export const matchesAny = (path, globs) => globs.some((g) => globToRegExp(g).test(path))

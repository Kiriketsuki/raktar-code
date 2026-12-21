#!/usr/bin/env node
// Standalone release earcons. Node 20+ and git are the only dependencies.
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const rate = 44100
const usage = `Render a stereo release cue from an inclusive end tag and an exclusive start tag.

  node scripts/sonify.mjs FROM_TAG TO_TAG --out FILE.wav
  node scripts/sonify.mjs --pack DIRECTORY

Run the release command inside the repository that owns both tags.
Choose a new output path. The command preserves existing files.`

function git(...args) {
  return execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
}

function resolveTag(tag) {
  const ref = 'refs/tags/' + tag
  try {
    git('check-ref-format', ref)
    return git('rev-parse', '--verify', '--end-of-options', ref + '^{commit}')
  } catch {
    throw new Error('Expected a tag that points to a commit: ' + tag)
  }
}

function event(at, pitch, voice = 'glass', level = 0.28, pan = 0) {
  return { at, pitch, voice, level, pan }
}

const stings = {
  'check-pass': [event(0, 74, 'wood'), event(0.14, 81, 'glass')],
  'check-fail': [event(0, 61, 'reed'), event(0.15, 60, 'reed'), event(0.37, 54, 'wood')],
  release: [event(0, 62, 'wood'), event(0.15, 69), event(0.3, 74), event(0.49, 78), event(0.7, 81)],
}

function releaseCue(from, to) {
  const base = resolveTag(from)
  const head = resolveTag(to)
  if (git('merge-base', base, head) !== base)
    throw new Error('The start tag must be an ancestor of the end tag.')
  const range = base + '..' + head
  const count = Number(git('rev-list', '--count', range))
  if (!count) throw new Error('The tag interval contains no commits.')
  const phrase = []
  const degrees = [0, 2, 4, 7, 9]
  // Sample at most twelve positions across the newest-first topological order.
  // Each git invocation returns one bounded record even for large repositories.
  const size = Math.min(12, count)
  for (let i = 0; i < size; i++) {
    const skip = size === 1 ? 0 : Math.round(((size - 1 - i) * (count - 1)) / (size - 1))
    const record = git('log', '--topo-order', '--skip=' + skip, '-1', '--format=%H%x09%s', range)
    const [hash, subject = ''] = record.split('\t')
    const seed = parseInt(hash.slice(0, 8), 16)
    const root = 62 + degrees[seed % degrees.length]
    const voice = /^fix(?:\(|!?:)/.test(subject) ? 'wood' : /^feat(?:\(|!?:)/.test(subject) ? 'reed' : 'glass'
    const at = 0.08 + 0.3 * i
    phrase.push(event(at, root, voice, 0.28, (((seed >>> 8) % 101) - 50) / 100))
    if (seed & 1) phrase.push(event(at + 0.13, root + 12, 'glass', 0.1, 0.45))
  }
  const cadence = stings.release.map((note) => ({ ...note, at: note.at + size * 0.3 + 0.25 }))
  return { notes: phrase.concat(cadence), count }
}

function wav(notes) {
  const frames = Math.ceil((Math.max(...notes.map((n) => n.at)) + 1.25) * rate)
  const left = new Float32Array(frames)
  const right = new Float32Array(frames)
  for (const { at, pitch, voice, level, pan } of notes) {
    const first = Math.round(at * rate)
    const hz = 440 * 2 ** ((pitch - 69) / 12)
    const decay = voice === 'wood' ? 12 : voice === 'reed' ? 6 : 5
    for (let i = 0; i < Math.min(rate * 1.16, frames - first); i++) {
      const t = i / rate
      const phase = 2 * Math.PI * hz * t
      let tone = Math.sin(phase)
      if (voice === 'glass') tone += 0.45 * Math.sin(phase * 2.71) * Math.exp(-5 * t)
      if (voice === 'wood') tone = Math.sin(phase + 2.9 * Math.exp(-25 * t) * Math.sin(phase * 1.5))
      if (voice === 'reed') tone += 0.22 * Math.sin(phase * 3) + 0.11 * Math.sin(phase * 5)
      const amp = level * Math.min(1, t * 170, (1.16 - t) * 20) * Math.exp(-decay * t)
      left[first + i] += amp * tone * Math.sqrt((1 - pan) / 2)
      right[first + i] += amp * tone * Math.sqrt((1 + pan) / 2)
    }
  }
  const data = Buffer.alloc(44 + 4 * frames)
  data.write('RIFF', 0)
  data.writeUInt32LE(data.length - 8, 4)
  data.write('WAVEfmt ', 8)
  data.writeUInt32LE(16, 16)
  data.writeUInt16LE(1, 20)
  data.writeUInt16LE(2, 22)
  data.writeUInt32LE(rate, 24)
  data.writeUInt32LE(rate * 4, 28)
  data.writeUInt16LE(4, 32)
  data.writeUInt16LE(16, 34)
  data.write('data', 36)
  data.writeUInt32LE(frames * 4, 40)
  for (let i = 0; i < frames; i++) {
    data.writeInt16LE(Math.round(Math.tanh(left[i]) * 32767), 44 + 4 * i)
    data.writeInt16LE(Math.round(Math.tanh(right[i]) * 32767), 46 + 4 * i)
  }
  return data
}

function main(args) {
  if (args.length === 1 && ['--help', '-h'].includes(args[0])) return console.log(usage)
  if (args.length === 2 && args[0] === '--pack') {
    mkdirSync(args[1], { recursive: true })
    const occupied = Object.keys(stings).find((name) => existsSync(join(args[1], name + '.wav')))
    if (occupied) throw new Error('Output already exists: ' + occupied + '.wav')
    for (const [name, notes] of Object.entries(stings)) {
      writeFileSync(join(args[1], name + '.wav'), wav(notes), { flag: 'wx' })
    }
    return
  }
  if (args.length !== 4 || args[2] !== '--out' || !/\.wav$/i.test(args[3])) throw new Error(usage)
  const { notes, count } = releaseCue(args[0], args[1])
  writeFileSync(args[3], wav(notes), { flag: 'wx' })
  console.log(`Rendered ${count} commit(s) from ${args[0]}..${args[1]} to ${args[3]}`)
}

try {
  main(process.argv.slice(2))
} catch (error) {
  console.error('sonify: ' + error.message)
  process.exitCode = 1
}

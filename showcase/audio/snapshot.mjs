// Run from a checkout with the archived release's module catalog.
import { execFileSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import { FILES } from '../../scripts/lib/modules.mjs'
import { PRESET_NAMES, isOn, presetManifest } from '../../scripts/lib/manifest.mjs'

const ref = '5d30c84ae1000714a3206ec997d4413ef8ff7699'
const map = execFileSync('git', ['show', ref + ':docs/retrofit/README.md'], { encoding: 'utf8' })
const waves = ['pilot A', 'pilot B', '1', '2', '3', 'last']
const counts = waves.map(() => 0)
for (const line of map.split('\n')) {
  const cells = line
    .trim()
    .split('|')
    .slice(1, -1)
    .map((cell) => cell.trim())
  if (['semver', 'calver'].includes(cells[1])) counts[waves.indexOf(cells.at(-1))]++
}
if (counts.reduce((a, b) => a + b, 0) !== 15) throw Error('Expected fifteen stations in the archive.')
const keys = ['ci', 'steLint', 'release', 'hierarchy', 'branching', 'harness']
const catalog = keys.map((key) => ({
  key,
  paths: FILES.filter((f) => f.module.split('.')[0] === key).map((f) => f.path),
}))
const presets = Object.fromEntries(
  PRESET_NAMES.map((name) => [name, keys.map((key) => isOn(presetManifest(name), key))]),
)
writeFileSync(
  new URL('fleet-data.js', import.meta.url),
  'globalThis.fleetData = ' + JSON.stringify({ ref, waves, counts, catalog, presets }, null, 2) + ';\n',
)

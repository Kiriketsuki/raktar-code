import { atlas, get, repo, reduced, element } from './common.js'
const { releases } = await atlas
const labels = ['Issue', 'Branch', 'Pull request', 'Merge', 'Tag']
const points = [
  [85, 175],
  [285, 88],
  [490, 88],
  [700, 175],
  [900, 70],
]
const route =
  'M85 175 C195 175 180 88 285 88 L490 88 C605 88 590 175 700 175 L800 175 C875 175 848 70 900 70'
const svg = (parent, tag, attrs) => {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag)
  for (const [key, val] of Object.entries(attrs)) el.setAttribute(key, val)
  parent.append(el)
  return el
}
const tracks = get('tracks')
svg(tracks, 'path', {
  d: 'M18 175 H977',
  stroke: '#6f8e77',
  'stroke-width': 2,
  fill: 'none',
})
svg(tracks, 'text', { x: 22, y: 202 }).textContent = 'main'
svg(tracks, 'path', {
  d: route,
  stroke: '#667e6d',
  'stroke-width': 3,
  fill: 'none',
})
const trail = svg(tracks, 'path', {
  d: route,
  stroke: '#ff995e',
  'stroke-width': 4,
  fill: 'none',
})
const light = svg(tracks, 'circle', {
  r: 11,
  fill: '#ff8a50',
  filter: 'url(#glow)',
})
const pulse = svg(tracks, 'circle', { r: 4, fill: '#fff0c3' })
const beacon = get('beacon')
svg(beacon, 'ellipse', {
  cx: 900,
  cy: 176,
  rx: 41,
  ry: 9,
  fill: 'none',
  stroke: '#ffaa6c',
})
svg(beacon, 'path', {
  d: 'M900 175V66',
  stroke: '#ff954f',
  'stroke-width': 10,
  filter: 'url(#glow)',
})
svg(beacon, 'path', { d: 'M900 175V66', stroke: '#ffe6a7', 'stroke-width': 2 })
const nodes = points.map(([x, y], i) => {
  const node = svg(get('dots'), 'g', {})
  const ring = svg(node, 'circle', {
    cx: x,
    cy: y,
    r: 8,
    stroke: '#abbb9f',
    'stroke-width': 2,
    fill: '#18251d',
  })
  const label = svg(node, 'text', { x, y: y - 24, 'text-anchor': 'middle' })
  return { ring, label }
})
const duration = 5,
  total = duration * labels.length
let release = releases.at(-1),
  elapsed = 0,
  paused = reduced,
  last = null,
  active = -1
const size = trail.getTotalLength()
// Find arc lengths at the recorded stage coordinates.
const stops = points.map(([x, y]) => {
  let best = Infinity,
    at = 0
  for (let l = 0; l <= size; l += 2) {
    const p = trail.getPointAtLength(l),
      d = (p.x - x) ** 2 + (p.y - y) ** 2
    if (d < best) {
      best = d
      at = l
    }
  }
  return at
})
stops[stops.length - 1] = size
const controls = labels.map((name, i) => {
  const btn = element('button', '', get('steps'))
  element('span', '0' + (i + 1), btn)
  btn.append(name)
  btn.onclick = () => {
    elapsed = i * duration
    paused = true
    draw()
  }
  return btn
})
function details() {
  return [
    [
      'Issue #' + release.issue,
      'The issue records the work and supplies the number for the task branch.',
      '/issues/' + release.issue,
    ],
    [
      release.branch,
      'The task branch carries the issue number through development.',
      '/pull/' + release.pr + '/commits',
    ],
    [
      'PR #' + release.pr,
      release.subject.replace(/^[^:]+: /, '') +
        '. Review and checks run on the proposed change.',
      '/pull/' + release.pr,
    ],
    [
      'main · ' + release.sha.slice(0, 7),
      'The squash merge places the change on main in one commit.',
      '/commit/' + release.sha,
    ],
    [
      release.tag,
      'The release tag points to the merged commit. A tag push starts the release workflow.',
      '/releases/tag/' + release.tag,
    ],
  ]
}
function draw() {
  const i = Math.min(4, Math.floor(elapsed / duration)),
    f = elapsed / duration - i
  const p =
    stops[i] +
    ((stops[i + 1] ?? size) - stops[i]) *
      Math.min(1, Math.max(0, (f - 0.2) / 0.8))
  trail.style.strokeDasharray = p + ' ' + (size + 1)
  const spot = trail.getPointAtLength(p)
  for (const dot of [light, pulse]) {
    dot.setAttribute('cx', spot.x)
    dot.setAttribute('cy', spot.y)
  }
  const rise = i === 4 ? 1 : i === 3 ? Math.max(0, (f - 0.45) / 0.55) : 0
  beacon.setAttribute(
    'transform',
    'translate(0 ' + 175 * (1 - rise) + ') scale(1 ' + rise + ')',
  )
  beacon.setAttribute('opacity', rise)
  if (active !== i) {
    const [title, copy, link] = details()[i]
    get('headline').textContent = title
    get('explain').textContent = copy
    get('chapter').textContent = release.tag + ' / ' + labels[i]
    get('evidence').textContent =
      'View ' + labels[i].toLowerCase() + ' record ↗'
    get('evidence').href = repo + link
    controls.forEach((b, j) => b.setAttribute('aria-pressed', i === j))
    nodes.forEach(({ ring }, j) =>
      ring.setAttribute('fill', j <= i ? '#ffa06e' : '#18251d'),
    )
    active = i
  }
  get('play').textContent = paused ? 'Play' : 'Pause'
}
for (const r of releases) element('option', r.tag, get('version'))
function reset() {
  release = releases.find((r) => r.tag === get('version').value)
  elapsed = 0
  active = -1
  const refs = [
    '#' + release.issue,
    'task/' + release.issue,
    '#' + release.pr,
    release.sha.slice(0, 7),
    release.tag,
  ]
  nodes.forEach(({ label }, i) => (label.textContent = refs[i]))
  draw()
}
get('version').value = release.tag
get('version').onchange = reset
get('play').onclick = () => {
  paused = !paused
  draw()
}
function frame(now) {
  if (!paused && last !== null) {
    elapsed = (elapsed + Math.min(0.15, (now - last) / 1000)) % total
    draw()
  }
  last = now
  requestAnimationFrame(frame)
}
reset()
requestAnimationFrame(frame)

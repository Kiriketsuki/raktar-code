import { atlas, get, repo, reduced, element } from './common.js'
import { terrain } from './terrain.js'
const data = await atlas
const stage = get('stage'),
  selector = get('stations'),
  canvas = stage.querySelector('canvas')
const render = terrain(canvas)
if (!render)
  stage.querySelector('.legend').textContent =
    'Station map · 3D relief requires WebGL 2'
const keys = ['ci', 'release', 'branching', 'hierarchy', 'steLint', 'harness']
const names = Object.keys(data.presets)
const stations = Array.from({ length: 15 }, (_, i) => {
  const commit = data.history[Math.round((i * (data.history.length - 1)) / 14)]
  const seed = parseInt(commit.sha.slice(0, 6), 16)
  const preset = names[i % names.length]
  const layers = keys.map(
    (key) => data.modules.find((m) => m.path === key).defaults[preset].enabled,
  )
  return {
    id: 'R' + String(i + 1).padStart(2, '0'),
    preset,
    commit,
    layers,
    x: ((i % 5) - 2) * 1.75 + ((seed % 101) / 100 - 0.5) * 0.65,
    y: (Math.floor(i / 5) - 1) * 1.68 + ((seed % 79) / 78 - 0.5) * 0.75,
  }
})
let selected = 14,
  paused = reduced,
  time = 0,
  angle = 0.28,
  elevation = 0.48,
  drag = null,
  previous = 0,
  dirty = true
const pins = stations.map((s, i) => {
  const option = element('option', s.id, selector)
  option.value = i
  const pin = element('button', s.id, get('pins'))
  pin.className = 'pin'
  pin.setAttribute('aria-label', 'Inspect ' + s.id)
  pin.onclick = () => select(i)
  return pin
})
function updateManifest(station) {
  const manifest = structuredClone(data.presets[station.preset])
  keys.forEach((key, index) => {
    const value = manifest.modules[key],
      on = station.layers[index]
    if (typeof value === 'object') value.enabled = on
    else if (!on) manifest.modules[key] = 'off'
    else if (value === 'off') manifest.modules[key] = 'local'
  })
  get('manifest').textContent = JSON.stringify(manifest, null, 2)
}
function select(i) {
  selected = i
  dirty = true
  const s = stations[i]
  updateManifest(s)
  selector.value = i
  pins.forEach((pin, j) => pin.setAttribute('aria-pressed', i === j))
  get('station').textContent = s.id
  get('sample').textContent = 'Example manifest · ' + s.preset + ' preset'
  get('source').textContent = s.commit.sha.slice(0, 7) + ' ↗'
  get('source').href = repo + '/commit/' + s.commit.sha
  get('commit').textContent = s.commit.subject
  get('layers').replaceChildren()
  keys.forEach((key, index) => {
    const button = element('button', '', get('layers'))
    function label() {
      button.textContent = (s.layers[index] ? '＋ ' : '− ') + key
      button.setAttribute('aria-pressed', s.layers[index])
    }
    button.onclick = () => {
      s.layers[index] = !s.layers[index]
      dirty = true
      updateManifest(s)
      label()
    }
    label()
  })
}
selector.onchange = () => select(Number(selector.value))
function historyNote(commit) {
  get('histnote').textContent =
    commit.date + '  /  ' + commit.sha.slice(0, 7) + '  ·  ' + commit.subject
}
data.history.forEach((commit) => {
  const b = element('button', '', get('history'))
  b.style.height = 5 + Math.min(25, Math.log2(commit.files + 1) * 3.8) + 'px'
  b.title = commit.date + ' · ' + commit.subject
  b.setAttribute('aria-label', b.title)
  if (data.releases.some((r) => r.sha === commit.sha)) b.dataset.tag = ''
  b.onmouseenter = b.onfocus = b.onclick = () => historyNote(commit)
})
historyNote(data.history.at(-1))
function motionLabel() {
  get('motion').textContent = paused ? 'Resume orbit' : 'Pause orbit'
}
get('motion').onclick = () => {
  paused = !paused
  motionLabel()
}
canvas.onpointerdown = (e) => {
  drag = [e.clientX, e.clientY]
  canvas.setPointerCapture(e.pointerId)
}
canvas.onpointermove = (e) => {
  if (!drag) return
  angle += (e.clientX - drag[0]) * 0.008
  elevation = Math.max(
    0.26,
    Math.min(0.78, elevation + (e.clientY - drag[1]) * 0.003),
  )
  drag = [e.clientX, e.clientY]
  dirty = true
}
canvas.onpointerup = canvas.onpointercancel = () => {
  drag = null
}
function amplitude(s) {
  return (
    0.24 +
    Math.log2(1 + s.commit.files) * 0.135 +
    s.layers.reduce((h, on, i) => h + (on ? 0.095 + i * 0.009 : 0), 0)
  )
}
const heights = stations.map(amplitude)
function draw(now) {
  const dt = Math.min((now - previous) / 1000, 0.12)
  previous = now
  if (!paused && !drag) time += dt
  const easing = reduced ? 1 : 1 - Math.exp(-dt * 8)
  let moving = false
  stations.forEach((s, i) => {
    const target = amplitude(s)
    heights[i] += (target - heights[i]) * easing
    moving ||= Math.abs(target - heights[i]) > 0.001
  })
  if (dirty || !paused || moving) {
    const w = canvas.clientWidth,
      h = canvas.clientHeight
    const a = angle + 0.2 * Math.sin(time * 0.11),
      scale = Math.min(w / 11.45, h / 4.65)
    const peaks = stations.map((s, i) => [s.x, s.y, heights[i]])
    render?.(
      peaks,
      [a, elevation, (2 * scale) / w, (2 * scale) / h],
      time,
      selected,
    )
    stations.forEach(({ x, y }, i) => {
      const raw = peaks.reduce(
        (z, [px, py, amp]) =>
          z + amp * Math.exp(-1.9 * ((px - x) ** 2 + (py - y) ** 2)),
        0,
      )
      const z =
        raw *
        (1 +
          0.09 * Math.sin(x * 7 + y * 3) +
          0.075 * Math.sin(y * 8 - x * 4) +
          0.045 * Math.sin(x * 13 + y * 9))
      pins[i].style.left =
        w / 2 + scale * (x * Math.cos(a) - y * Math.sin(a)) + 'px'
      pins[i].style.top =
        h / 2 +
        scale *
          ((x * Math.sin(a) + y * Math.cos(a)) * elevation - z * 0.88 + 0.52) -
        7 +
        'px'
    })
    dirty = false
  }
  requestAnimationFrame(draw)
}
select(selected)
motionLabel()
new ResizeObserver(() => {
  dirty = true
}).observe(stage)
requestAnimationFrame(draw)

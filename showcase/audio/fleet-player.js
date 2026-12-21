const $ = (name) => document.getElementById(name)
const ctx2 = $('field').getContext('2d')
const colors = { passing: '#bde699', drifting: '#ff8854', releasing: '#c4a9ff' }
let audio,
  synth,
  origin = 0,
  timer,
  next = 0,
  selected = 0,
  playing = false
let bar = 0,
  currentState = 'passing',
  currentTier = 0,
  step = -1
const repaired = new Set()
const spectrum = new Uint8Array(1024),
  scope = new Uint8Array(2048)
const buttons = Fleet.stations.map((s, i) => {
  const b = document.createElement('button')
  b.textContent = s.id
  b.title = s.voice + ' · wave ' + s.wave
  b.onclick = () => {
    selected = i
    inspect()
    draw()
  }
  $('bank').append(b)
  return b
})
function inspect() {
  const s = Fleet.stations[selected],
    side = s.pan < 0 ? 'L' : s.pan > 0 ? 'R' : 'C'
  $('voice').textContent = s.id + ' / ' + s.voice
  $('detail').textContent =
    ' · ' +
    side +
    Math.round(Math.abs(s.pan) * 100) +
    ' · Wave ' +
    s.wave +
    ' · ' +
    (repaired.has(selected) ? 'Synced' : currentState)
  $('sync').textContent = 'Sync ' + s.id
  buttons.forEach((b, i) => b.setAttribute('aria-pressed', i === selected))
}
function settings() {
  const part = Fleet.section(bar)
  const state = $('state').value === 'auto' ? part.state : $('state').value
  currentTier = $('tier').value === 'auto' ? part.tier : Number($('tier').value)
  if (state !== currentState) repaired.clear()
  currentState = state
  const modules = fleetData.presets[$('preset').value]
  synth?.mix({ state, tier: currentTier, modules })
  $('mode').textContent = $('state').value === 'auto' && $('tier').value === 'auto' ? 'SCORE' : 'MANUAL'
  $('chapter').textContent = part.title + ' / ' + state
  $('modules').replaceChildren(
    ...fleetData.catalog.map(({ key, paths }, i) => {
      const span = document.createElement('span')
      span.textContent = key
      span.title = paths.join(', ')
      span.className = modules[i] ? '' : 'off'
      return span
    }),
  )
  document.documentElement.style.setProperty('--accent', colors[state])
  inspect()
  draw()
}
const elapsed = () => (audio ? Math.min(Fleet.duration, Math.max(0, audio.currentTime - origin)) : 0)
function controls(on) {
  $('play').textContent = on ? 'Ⅱ  Pause' : audio ? '▶  Resume' : '▶  Play score'
  for (const id of ['merge', 'tag', 'sync']) $(id).disabled = !on
}
function schedule() {
  if (!playing) return
  const time = elapsed(),
    n = Math.min(Fleet.bars - 1, Math.floor(time / Fleet.barLength))
  if (n !== bar) {
    bar = n
    settings()
  }
  while (next < Fleet.bars && origin + next * Fleet.barLength < audio.currentTime + 0.35) {
    synth.scoreBar(next, Math.max(audio.currentTime, origin + next * Fleet.barLength))
    next++
  }
  if (time >= Fleet.duration) {
    playing = false
    clearInterval(timer)
    audio.close()
    audio = null
    synth = null
    next = 0
    step = -1
    bar = 0
    settings()
    controls(false)
    $('event').textContent = 'Transmission complete.'
    draw()
  }
}
$('play').onclick = async () => {
  const btn = $('play')
  btn.disabled = true
  try {
    if (playing) {
      await audio.suspend()
      playing = false
      clearInterval(timer)
    } else {
      if (!audio) {
        audio = new AudioContext()
        synth = Fleet.engine(audio)
        origin = audio.currentTime + 0.12
        settings()
      }
      await audio.resume()
      playing = true
      schedule()
      timer = setInterval(schedule, 65)
      $('event').textContent = 'Receiving the fleet.'
      requestAnimationFrame(animate)
    }
    controls(playing)
  } catch (e) {
    $('event').textContent = e.message
  } finally {
    btn.disabled = false
    draw()
  }
}
for (const id of ['tier', 'state', 'preset']) $(id).onchange = settings
for (const id of ['merge', 'tag'])
  $(id).onclick = () => {
    synth.sting(id, audio.currentTime + 0.012)
    $('event').textContent =
      id === 'tag' ? 'Pushed tag · five-note cadence.' : 'Merged PR · three-note cadence.'
  }
$('sync').onclick = () => {
  synth.sync(selected, audio.currentTime + 0.012)
  if (currentState === 'drifting') repaired.add(selected)
  $('event').textContent = Fleet.stations[selected].id + ' received sync. Reply in tune.'
  inspect()
}
function animate() {
  draw()
  if (playing) requestAnimationFrame(animate)
}
function draw() {
  const canvas = $('field'),
    w = canvas.clientWidth,
    h = canvas.clientHeight
  const d = Math.min(window.devicePixelRatio || 1, 2)
  if (canvas.width !== Math.round(w * d) || canvas.height !== Math.round(h * d)) {
    canvas.width = Math.round(w * d)
    canvas.height = Math.round(h * d)
  }
  ctx2.setTransform(d, 0, 0, d, 0, 0)
  if (synth) {
    synth.analyser.getByteFrequencyData(spectrum)
    synth.analyser.getByteTimeDomainData(scope)
  } else {
    spectrum.fill(0)
    scope.fill(128)
  }
  const t = elapsed(),
    phase = (t % Fleet.barLength) / Fleet.barLength
  const phrase = Math.floor((phase * 4 - 1.02) / 0.98)
  const sender = (bar * 7) % 15
  const active = playing && phrase >= 0 ? (sender + Math.min(phrase, 2) * 5) % 15 : -1
  if (step !== active) {
    buttons.forEach((b, i) => b.classList.toggle('sounding', i === active))
    step = active
  }
  const c = ctx2,
    tint = colors[currentState]
  c.fillStyle = '#111915'
  c.fillRect(0, 0, w, h)
  c.lineWidth = 1
  // Layer perspective sections through the fifteen receiver peaks. Each peak samples
  // an FFT band. The trace printed above the terrain is the actual mixed waveform.
  const terrainTop = h * 0.25,
    terrainHeight = h * 0.6
  function project(x, z, elevation) {
    const dist = 0.81 + 0.19 * z
    return [w * (0.5 + (x - 0.5) * dist * 0.94), terrainTop + z * terrainHeight - elevation * h * 0.25]
  }
  const locs = Fleet.stations.map((s, i) => ({
    x: (i + 0.5) / 15,
    z: [0.6, 0.28, 0.78, 0.39, 0.67][i % 5],
    height: 0.34 + 0.25 * (0.5 + 0.5 * Math.sin(i * 2.3)) + spectrum[3 + i * 3] / 410,
  }))
  const labels = locs.map((p) => project(p.x, p.z, p.height))
  for (let row = 0; row < 61; row++) {
    const z = row / 60
    c.beginPath()
    for (let j = 0; j <= 190; j++) {
      const x = j / 190,
        center = Math.min(14, Math.floor(x * 15))
      let a = 0.013 * Math.sin(x * 61 + z * 15)
      for (let k = Math.max(0, center - 2); k <= Math.min(14, center + 2); k++) {
        const p = locs[k]
        const r = ((x - p.x) * 24) ** 2 + ((z - p.z) * 4.4) ** 2
        a += p.height * Math.exp(-r * 1.8) * (1 + 0.049 * Math.cos(x * 201 - z * 53))
      }
      const [px, py] = project(x, z, a)
      if (!j) c.moveTo(px, py)
      else c.lineTo(px, py)
    }
    c.strokeStyle = row % 5 === 0 ? tint : '#507660'
    c.globalAlpha = row % 5 === 0 ? 0.59 : 0.35
    c.stroke()
  }
  c.globalAlpha = 1
  c.font = '10px Consolas, monospace'
  c.textAlign = 'center'
  for (let i = 0; i < labels.length; i++) {
    const [x, y] = labels[i],
      lit = i === active || i === selected
    c.fillStyle = lit ? tint : '#a8baaa'
    c.fillRect(x - 1.7, y - 1.7, 3.4, 3.4)
    if (lit || w > 670 || i % 2 === 0) c.fillText(Fleet.stations[i].id, x, y - 8)
    if (i === active) {
      c.beginPath()
      c.arc(x, y, 7 + 3 * Math.sin(phase * 16) ** 2, 0, Math.PI * 2)
      c.strokeStyle = tint
      c.stroke()
    }
  }
  c.strokeStyle = tint
  c.lineWidth = 1.2
  c.beginPath()
  for (let j = 0; j < 280; j++) {
    const x = w * 0.045 + (w * 0.91 * j) / 279
    const y = h * 0.91 + ((scope[j * 5] - 128) / 128) * h * 0.135
    if (!j) c.moveTo(x, y)
    else c.lineTo(x, y)
  }
  c.stroke()
  c.textAlign = 'left'
  c.fillStyle = '#9eafa0'
  c.font = '11px Consolas, monospace'
  c.fillText('L  /  -89', w * 0.04, 19)
  c.textAlign = 'center'
  c.fillText('TX  /  ' + (playing && phrase >= 0 ? 'REPLY' : 'CENTRE'), w / 2, 19)
  c.textAlign = 'right'
  c.fillText('+89  /  R', w * 0.96, 19)
  $('clock').textContent =
    String(Math.floor(t / 60)).padStart(2, '0') + ':' + String(Math.floor(t % 60)).padStart(2, '0')
  $('progress').value = t
}
new ResizeObserver(draw).observe($('field'))
settings()
controls(false)

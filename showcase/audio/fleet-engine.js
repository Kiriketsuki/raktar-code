/* Fleet Chorus. All instruments and the room response are synthesized in Web Audio. */
globalThis.Fleet = (() => {
  const beat = 0.8,
    barLength = beat * 4,
    bars = 48,
    duration = bars * barLength + 3
  const names = [
    'Felt',
    'Reed',
    'Vitreous',
    'Bamboo',
    'Copper',
    'Oboe',
    'Porcelain',
    'Nylon',
    'Flute',
    'Bronze',
    'Tine',
    'Viola',
    'Crystal',
    'Cane',
    'Silver',
  ]
  const waves = fleetData.waves.flatMap((wave, i) => Array(fleetData.counts[i]).fill(wave))
  const stations = names.map((voice, i) => ({
    id: 'R' + String(i + 1).padStart(2, '0'),
    voice,
    wave: waves[i],
    pan: -0.89 + (i * 1.78) / 14,
  }))
  const parts = [
    { bar: 0, title: 'Carrier tone', state: 'passing', tier: 0, command: 'check' },
    { bar: 8, title: 'Roll call', state: 'passing', tier: 1, command: 'sync' },
    { bar: 16, title: 'Interference', state: 'drifting', tier: 2, command: 'check' },
    { bar: 27, title: 'Return to pitch', state: 'passing', tier: 1, command: 'sync' },
    { bar: 36, title: 'Tag procession', state: 'releasing', tier: 2, command: 'release' },
    { bar: 45, title: 'Last light', state: 'releasing', tier: 0, command: 'release' },
  ]
  const signals = { check: [0, 7], sync: [7, 2, 0], release: [0, 4, 7, 12] }
  const section = (bar) => parts.findLast((part) => part.bar <= bar) || parts[0]
  const noteHz = (midi) => 440 * 2 ** ((midi - 69) / 12)

  function engine(ctx) {
    const master = ctx.createGain()
    master.gain.value = 0.84
    const limiter = ctx.createDynamicsCompressor()
    limiter.threshold.value = -13
    limiter.knee.value = 8
    limiter.ratio.value = 3
    const analyser = ctx.createAnalyser()
    analyser.fftSize = 2048
    analyser.smoothingTimeConstant = 0.76
    master.connect(limiter).connect(analyser).connect(ctx.destination)

    // A short stereo room and a dotted echo give each reply a common acoustic space.
    const impulse = ctx.createBuffer(2, ctx.sampleRate * 1.15, ctx.sampleRate)
    let seed = 839137
    for (let ch = 0; ch < 2; ch++) {
      const samples = impulse.getChannelData(ch)
      for (let i = 0; i < samples.length; i++) {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
        samples[i] = (seed / 2147483648 - 1) * (1 - i / samples.length) ** 4
      }
    }
    const room = ctx.createConvolver(),
      wet = ctx.createGain()
    room.buffer = impulse
    wet.gain.value = 0.28
    room.connect(wet).connect(master)
    const delay = ctx.createDelay(),
      echo = ctx.createGain()
    delay.delayTime.value = 0.3
    echo.gain.value = 0.16
    delay.connect(echo).connect(room)
    const input = ctx.createGain()
    input.connect(master)
    input.connect(room)
    input.connect(delay)

    // Each bus belongs to one module, one intensity threshold and one fleet state.
    const buses = []
    const repaired = new Set()
    const choices = { state: 'passing', tier: 0, modules: [...fleetData.presets.agentic] }
    function target(bus) {
      return Number(
        choices.modules[bus.module] &&
          choices.tier >= bus.tier &&
          (bus.state === 'any' || (repaired.has(bus.receiver) ? 'passing' : choices.state) === bus.state),
      )
    }
    for (let module = 0; module < 6; module++)
      for (let tier = 0; tier < 3; tier++) {
        for (const state of ['any', 'passing', 'drifting', 'releasing']) {
          const bus = { module, tier, state, node: ctx.createGain() }
          bus.node.gain.value = target(bus)
          bus.node.connect(input)
          buses.push(bus)
        }
      }
    for (let receiver = 0; receiver < 15; receiver++)
      for (const state of ['passing', 'drifting', 'releasing']) {
        const bus = { module: 4, tier: 0, state, receiver, node: ctx.createGain() }
        bus.node.gain.value = target(bus)
        bus.node.connect(input)
        buses.push(bus)
      }
    function mix(settings, at = ctx.currentTime) {
      if (settings.state && settings.state !== choices.state) repaired.clear()
      Object.assign(choices, settings)
      for (const bus of buses) bus.node.gain.setTargetAtTime(target(bus), at, 0.12)
    }
    const tables = names.map((_, i) => {
      const harmonics = new Float32Array(17)
      harmonics[1] = 1
      for (let h = 2; h < 17; h++) {
        const resonance = Math.exp(-((h - (2 + (i % 7))) ** 2) / 3)
        const odd = i % 3 === 1 && h % 2 === 0 ? 0.06 : 1
        harmonics[h] = odd * (0.14 + resonance * 0.8) * Math.pow(h, -(0.38 + 0.1 * (i % 5)))
      }
      return ctx.createPeriodicWave(new Float32Array(17), harmonics)
    })
    function tone(at, pitch, duration, opt = {}) {
      const {
        module = 4,
        tier = 0,
        state = 'any',
        type = 'sine',
        station,
        pan = 0,
        gain = 0.15,
        attack = 0.009,
        bend = 0,
        endPitch,
        sustain = false,
      } = opt
      const osc = ctx.createOscillator(),
        env = ctx.createGain(),
        position = ctx.createStereoPanner()
      if (station !== undefined) osc.setPeriodicWave(tables[station])
      else osc.type = type
      osc.frequency.setValueAtTime(noteHz(pitch + bend), at)
      if (bend || endPitch !== undefined)
        osc.frequency.exponentialRampToValueAtTime(noteHz(endPitch ?? pitch), at + duration * 0.72)
      position.pan.value = pan
      env.gain.setValueAtTime(0.00001, at)
      env.gain.exponentialRampToValueAtTime(gain, at + attack)
      if (sustain) env.gain.exponentialRampToValueAtTime(gain * 0.82, at + duration * 0.68)
      env.gain.exponentialRampToValueAtTime(0.00001, at + duration)
      const bus = buses.find(
        (b) => b.module === module && b.tier === tier && b.state === state && b.receiver === opt.receiver,
      )
      osc.connect(env).connect(position).connect(bus.node)
      osc.start(at)
      osc.stop(at + duration + 0.002)
      osc.onended = () => {
        osc.disconnect()
        env.disconnect()
        position.disconnect()
      }
    }
    function reply(id, at, pitch, stage = 'passing') {
      const s = stations[id]
      const opt = {
        module: 4,
        receiver: id,
        pan: s.pan,
        station: id,
        gain: 0.22,
        attack: 0.009 + 0.007 * (id % 6),
      }
      const length = 0.54 + 0.13 * (id % 5)
      tone(at, pitch, length, { ...opt, state: stage, bend: stage === 'drifting' ? 0.58 : 0.04 })
      if (stage === 'drifting')
        tone(at + 0.025, pitch + 1.2, length * 0.91, { ...opt, state: stage, gain: 0.095 })
      if (stage === 'releasing')
        tone(at + 0.105, pitch + 12, 0.84, { ...opt, state: stage, gain: 0.085, pan: s.pan * 0.7 })
    }
    function command(name, at, root) {
      signals[name].forEach((interval, i) =>
        tone(at + i * 0.144, root + interval, 0.57, {
          module: 0,
          type: 'triangle',
          gain: 0.22,
          pan: 0,
        }),
      )
    }
    function sting(kind, at) {
      const pitches = kind === 'merge' ? [69, 74, 78] : [62, 69, 74, 78, 81]
      pitches.forEach((pitch, i) =>
        tone(at + i * (kind === 'merge' ? 0.095 : 0.14), pitch, 1.1, {
          module: 2,
          gain: 0.26,
          station: kind === 'merge' ? 3 : 12,
          pan: (i - 2) * 0.16,
        }),
      )
    }
    function sync(id, at) {
      if (choices.state === 'drifting') {
        repaired.add(id)
        mix({}, at)
      }
      command('sync', at, 62)
      tone(at + 0.43, 73, 1.18, {
        station: id,
        pan: stations[id].pan,
        endPitch: 69,
        gain: 0.25,
        sustain: true,
      })
      tone(at + 0.45, 69, 1.16, { gain: 0.13, pan: stations[id].pan })
    }
    function scoreBar(n, at) {
      const part = section(n),
        hash = historyScore[n % historyScore.length].hash
      const seed = parseInt(hash, 16)
      const root = [50, 46, 53, 48, 50, 55, 46, 45][Math.floor(n / 2) % 8]
      const sender = (n * 7) % 15
      const cmd = n % 4 === 0 ? part.command : ['check', 'sync', part.command][n % 3]
      command(cmd, at + 0.05, root + 12)
      for (let j = 0; j < 3; j++) {
        const id = (sender + j * 5) % 15
        const pitch = root + [7, 12, 14, 16, 19][(seed >>> (j * 4)) % 5] + (j === 2 ? 12 : 0)
        const when = at + beat * (1.02 + j * 0.98)
        for (const state of ['passing', 'drifting', 'releasing']) reply(id, when, pitch, state)
      }
      for (const interval of [0, 7, 14]) {
        tone(at + 0.025, root - 12 + interval, 3.05, {
          module: 5,
          gain: 0.072,
          type: 'sine',
          pan: (interval - 7) / 11,
          attack: 0.44,
          sustain: true,
        })
      }
      for (let j = 0; j < 4; j++) {
        tone(at + j * beat, root - 19 + (j === 3 ? 7 : 0), 0.66, {
          module: 3,
          tier: j % 2,
          gain: 0.37,
          type: 'sine',
          bend: 0.35,
        })
        tone(at + j * beat, 31, 0.16, { module: 0, tier: 1, gain: 0.3, bend: 22 })
        tone(at + (j + 0.5) * beat, 95 + (seed % 8), 0.075, {
          module: 1,
          tier: 1,
          gain: 0.06,
          type: 'square',
          pan: 0.54,
        })
        tone(at + (j + 0.77) * beat, 83, 0.08, {
          module: 1,
          tier: 2,
          gain: 0.07,
          type: 'triangle',
          pan: -0.6,
        })
        tone(at + (j + 0.25) * beat, root + 24 + [0, 4, 7, 12][j], 0.62, {
          module: 2,
          state: 'releasing',
          gain: 0.115,
          pan: j / 3 - 0.5,
        })
      }
      if (n === 15 || n === 34) sting('merge', at + 2.5)
      if (n === 36 || n === 47) sting('tag', at + 0.12)
      if (n === 27) sync(sender, at + 0.65)
    }
    return { analyser, mix, scoreBar, sting, sync, master, command }
  }

  async function render() {
    const rate = 32000
    const ctx = new OfflineAudioContext(2, Math.ceil(duration * rate), rate)
    const synth = engine(ctx)
    for (let n = 0; n < bars; n++) {
      const part = section(n)
      if (n === part.bar) synth.mix({ state: part.state, tier: part.tier }, n * barLength)
      synth.scoreBar(n, n * barLength)
    }
    return ctx.startRendering()
  }
  return { engine, render, barLength, bars, duration, stations, parts, section }
})()

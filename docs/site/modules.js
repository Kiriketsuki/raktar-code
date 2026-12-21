import { atlas, get, element } from './common.js'
const { modules, sharedFiles } = await atlas
const list = get('list'),
  entry = get('entry'),
  search = get('search')
let current
function renderList() {
  list.replaceChildren()
  const q = search.value.trim().toLowerCase()
  for (const m of modules.filter((m) =>
    [m.path, ...m.files.map((f) => f.path)].join(' ').toLowerCase().includes(q),
  )) {
    const link = element('a', m.path, list)
    link.href = '#' + m.path
    if (m === current) link.setAttribute('aria-current', 'location')
  }
  if (!list.childElementCount) element('p', 'No matching module or file.', list)
}
function show() {
  current = modules.find((m) => m.path === location.hash.slice(1)) ?? modules[0]
  const m = current
  entry.replaceChildren()
  element('small', 'Module reference', entry).className = 'eyebrow'
  element('h2', m.path, entry)
  element(
    'code',
    'ktemplate toggle ' + m.path + ' ' + m.values[0] + ' --dry-run',
    entry,
  )
  element('p', 'Toggle values · ' + m.values.join(', '), entry)
  element('h3', 'Preset defaults', entry)
  const defaults = element('div', '', entry)
  defaults.className = 'defaults'
  for (const [preset, d] of Object.entries(m.defaults)) {
    const card = element('div', '', defaults)
    element('small', preset, card)
    const value =
      typeof d.value === 'boolean' ? (d.value ? 'on' : 'off') : d.value
    element('strong', value, card)
    if (!d.enabled && d.value !== false && d.value !== 'off')
      element('small', 'parent off', card)
  }
  element('h3', 'Catalog files', entry)
  function row(label, value) {
    const r = element('div', '', entry)
    r.className = 'file'
    element('small', label, r)
    element('code', value, r)
  }
  for (const file of m.files) row(file.role, file.path)
  if (!m.files.length)
    element(
      'p',
      'This toggle has no direct file entry in the module registry.',
      entry,
    )
  if (m.files.some((f) => sharedFiles.includes(f.path)))
    element(
      'p',
      'The pre-push hook is shared. Its active blocks depend on the manifest.',
      entry,
    )
  if (m.files.length)
    element(
      'p',
      'Owned files follow sync. Seeded files start with template content. Blocks update a marked section when its conditions hold.',
      entry,
    )
  if (Object.keys(m.settings).length) {
    element('h3', 'Settings and defaults', entry)
    for (const [name, setting] of Object.entries(m.settings)) {
      row(
        setting.type,
        m.path + '.' + name + ' = ' + JSON.stringify(setting.def),
      )
      if (setting.values)
        element('p', 'Allowed values · ' + setting.values.join(', '), entry)
    }
  }
  renderList()
}
search.oninput = renderList
window.addEventListener('hashchange', show)
show()

// Validates a hierarchy.json skin (version 1). The rules come from the hierarchy
// skin spec, docs/specs/todo/hierarchy-skins-spec.md, requirements R1 to R4 and R12.
// Each function is pure. It takes parsed JSON and returns a list of reasons.

export const LEVEL_IDS = Object.freeze([
  'product',
  'initiative',
  'saga',
  'repo',
  'milestone',
  'epic',
  'feature',
  'task',
  'checklist',
])
export const KIND_IDS = Object.freeze(['bug', 'hotfix'])

// R4: the store of each level is fixed. Only the display names change per skin.
const STORE_OF = Object.freeze({
  product: 'project',
  initiative: 'project',
  saga: 'project',
  repo: 'repo',
  milestone: 'milestone',
  epic: 'issue',
  feature: 'issue',
  task: 'issue',
  checklist: 'tasklist',
})
const BRANCH_RULES = Object.freeze(['always', 'optional', 'worktree', 'none'])
const LABEL_RE = /^[a-z][a-z0-9-]*$/
const COLOR_RE = /^[0-9a-fA-F]{6}$/

// skiss ships a flat id-to-name map per skin, with no "repo" id. The export
// below drops "repo" so that the two files compare equal.
const SKISS_IDS = Object.freeze(LEVEL_IDS.filter((id) => id !== 'repo'))

const isObject = (x) => x !== null && typeof x === 'object' && !Array.isArray(x)

export function validateHierarchy(doc) {
  if (!isObject(doc)) return ['The file must hold a JSON object.']
  const reasons = []
  if (doc.v !== 1) reasons.push('"v" must be 1.')
  if (typeof doc.skin !== 'string' || doc.skin === '') reasons.push('"skin" must name the skin.')
  reasons.push(...checkLevels(doc.levels))
  reasons.push(...checkKinds(doc.kinds))
  if (reasons.length > 0) return reasons
  reasons.push(...checkNames(doc))
  reasons.push(...checkLabels(doc))
  reasons.push(...checkParents(doc.levels))
  reasons.push(...checkCommitTypes(doc.commitTypes))
  return reasons
}

function checkLevels(levels) {
  if (!isObject(levels)) return ['"levels" must be an object.']
  const reasons = []
  for (const id of LEVEL_IDS) {
    if (!isObject(levels[id])) reasons.push(`Level "${id}" is missing.`)
  }
  for (const id of Object.keys(levels)) {
    if (!LEVEL_IDS.includes(id)) reasons.push(`Level "${id}" is not a canonical id.`)
  }
  for (const id of LEVEL_IDS.filter((x) => isObject(levels[x]))) {
    reasons.push(...checkEntry(`Level "${id}"`, id, levels[id]))
    if (levels[id].store !== STORE_OF[id]) {
      reasons.push(`Level "${id}" must use store "${STORE_OF[id]}", not "${levels[id].store}".`)
    }
    if (STORE_OF[id] === 'issue') reasons.push(...checkIssueEntry(`Level "${id}"`, levels[id]))
  }
  return reasons
}

function checkKinds(kinds) {
  if (!isObject(kinds)) return ['"kinds" must be an object.']
  const reasons = []
  for (const id of KIND_IDS) {
    if (!isObject(kinds[id])) reasons.push(`Kind "${id}" is missing.`)
  }
  for (const id of Object.keys(kinds)) {
    if (!KIND_IDS.includes(id)) reasons.push(`Kind "${id}" is not a canonical id.`)
  }
  for (const id of KIND_IDS.filter((x) => isObject(kinds[x]))) {
    reasons.push(...checkEntry(`Kind "${id}"`, id, kinds[id]))
    reasons.push(...checkIssueEntry(`Kind "${id}"`, kinds[id]))
    if (typeof kinds[id].base !== 'string' || kinds[id].base === '') {
      reasons.push(`Kind "${id}" must name a base branch.`)
    }
  }
  return reasons
}

// R3: each prefix equals its id. Branch prefixes stay canonical in every skin.
function checkEntry(what, id, entry) {
  const reasons = []
  if (typeof entry.name !== 'string' || entry.name.trim() === '') reasons.push(`${what} needs a name.`)
  if (entry.prefix !== undefined && entry.prefix !== id) {
    reasons.push(`${what} has prefix "${entry.prefix}". The prefix must equal the id "${id}".`)
  }
  return reasons
}

function checkIssueEntry(what, entry) {
  const reasons = []
  if (typeof entry.label !== 'string' || !LABEL_RE.test(entry.label)) {
    reasons.push(`${what} needs a lower-case label.`)
  }
  if (!BRANCH_RULES.includes(entry.branch)) {
    reasons.push(`${what} branch must be one of: ${BRANCH_RULES.join(', ')}.`)
  }
  return reasons
}

// R3: no display name repeats, across levels and kinds, ignoring case.
function checkNames(doc) {
  const seen = new Map()
  const reasons = []
  const entries = [...Object.entries(doc.levels), ...Object.entries(doc.kinds)]
  for (const [id, entry] of entries) {
    const key = entry.name.trim().toLowerCase()
    if (seen.has(key)) reasons.push(`Name "${entry.name}" repeats on "${seen.get(key)}" and "${id}".`)
    else seen.set(key, id)
  }
  return reasons
}

function checkLabels(doc) {
  const reasons = []
  const owners = new Map()
  const labelled = [
    ...Object.entries(doc.levels).filter(([, e]) => e.store === 'issue'),
    ...Object.entries(doc.kinds),
  ]
  for (const [id, entry] of labelled) {
    if (owners.has(entry.label)) reasons.push(`Label "${entry.label}" repeats on "${owners.get(entry.label)}" and "${id}".`)
    else owners.set(entry.label, id)
  }
  if (!isObject(doc.labels)) return [...reasons, '"labels" must be an object.']
  const ids = new Set(labelled.map(([id]) => id))
  for (const [id, spec] of Object.entries(doc.labels)) {
    if (!ids.has(id)) reasons.push(`Label colour "${id}" names no issue level or kind.`)
    if (!isObject(spec) || !COLOR_RE.test(spec.color ?? '')) {
      reasons.push(`Label colour "${id}" must be six hex digits.`)
    }
  }
  return reasons
}

// R3: the parent rules have no cycle, and every parent is a known level.
function checkParents(levels) {
  const reasons = []
  for (const [id, entry] of Object.entries(levels)) {
    if (entry.parents === undefined) continue
    if (!Array.isArray(entry.parents)) {
      reasons.push(`Level "${id}" parents must be a list.`)
      continue
    }
    for (const p of entry.parents) {
      if (!LEVEL_IDS.includes(p)) reasons.push(`Level "${id}" names unknown parent "${p}".`)
      if (p === id) reasons.push(`Level "${id}" names itself as a parent.`)
    }
  }
  const cycle = findCycle(levels)
  if (cycle !== null) reasons.push(`The parent rules form a cycle: ${cycle.join(' -> ')}.`)
  return reasons
}

function findCycle(levels) {
  const state = new Map()
  const parentsOf = (id) => (Array.isArray(levels[id]?.parents) ? levels[id].parents : [])
  const visit = (id, path) => {
    if (state.get(id) === 'done') return null
    if (state.get(id) === 'open') return [...path.slice(path.indexOf(id)), id]
    state.set(id, 'open')
    for (const p of parentsOf(id)) {
      if (!LEVEL_IDS.includes(p) || p === id) continue
      const found = visit(p, [...path, id])
      if (found !== null) return found
    }
    state.set(id, 'done')
    return null
  }
  for (const id of LEVEL_IDS) {
    const found = visit(id, [])
    if (found !== null) return found
  }
  return null
}

// R12: the skin lists the allowed commit and PR types. The owner's global
// rules allow epic and saga, so the skins list them (2026-12-02, issue #27).
function checkCommitTypes(types) {
  if (!Array.isArray(types) || types.length === 0) return ['"commitTypes" must be a non-empty list.']
  const reasons = []
  for (const t of types) {
    if (typeof t !== 'string' || !/^[a-z]+$/.test(t)) reasons.push(`Commit type "${t}" must be lower-case letters.`)
  }
  if (new Set(types).size !== types.length) reasons.push('"commitTypes" has a repeated type.')
  return reasons
}

// Returns the flat skiss map of one skin: canonical id to display name.
export function toSkissMap(doc) {
  return Object.fromEntries(SKISS_IDS.map((id) => [id, doc.levels[id].name]))
}

// A v0 file is the sKiss shape: { skins: { <skin>: { <id>: <name> } } }.
export function isV0(doc) {
  return isObject(doc) && isObject(doc.skins) && doc.levels === undefined
}

// D8: converts a v0 file to the canonical v1 shape. It takes the names of the
// chosen skin, adds the "repo" level, and takes store, label, branch and
// parents from the catalog skin.
export function convertV0(doc, skin, catalogSkin) {
  const names = doc.skins?.[skin]
  if (!isObject(names)) throw new Error(`The v0 file has no skin "${skin}".`)
  const out = structuredClone(catalogSkin)
  out.skin = skin
  for (const id of LEVEL_IDS) {
    if (typeof names[id] === 'string' && names[id].trim() !== '') out.levels[id].name = names[id]
  }
  return out
}

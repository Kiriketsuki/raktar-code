export const atlas = fetch('./atlas.json').then((response) => {
  if (!response.ok) throw Error('Cannot load atlas.json')
  return response.json()
})
export const repo = 'https://github.com/Kiriketsuki/kTemplate'
export const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches
export const get = (id) => document.getElementById(id)
export function element(tag, text, parent) {
  const node = document.createElement(tag)
  node.textContent = text
  parent.append(node)
  return node
}

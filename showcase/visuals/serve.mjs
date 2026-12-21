import { createServer } from 'node:http'
import { readFile } from 'node:fs/promises'

const root = new URL('../../docs/site/', import.meta.url)
const types = {
  html: 'text/html',
  css: 'text/css',
  js: 'text/javascript',
  json: 'application/json',
}
const server = createServer(async (request, response) => {
  const path = request.url.split('?')[0].slice(1) || 'index.html'
  const extension = path.split('.').at(-1)
  if (!/^[\w.-]+$/.test(path) || !Object.hasOwn(types, extension))
    return response.writeHead(404).end()
  try {
    const body = await readFile(new URL(path, root))
    response
      .writeHead(200, { 'Content-Type': types[extension] + '; charset=utf-8' })
      .end(body)
  } catch {
    response.writeHead(404).end()
  }
})
server.listen(Number(process.env.PORT || 0), '127.0.0.1', () =>
  console.log('Fleet atlas at http://127.0.0.1:' + server.address().port),
)

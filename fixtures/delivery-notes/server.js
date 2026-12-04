import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
const routes = new Map([['/', ['index.html','text/html']], ['/notes.js',['notes.js','text/javascript']]]);
const server = createServer(async (request, response) => {
  const route = routes.get(new URL(request.url, 'http://localhost').pathname);
  if (!route) { response.writeHead(404); response.end('Not found'); return; }
  try { const body = await readFile(new URL(route[0], import.meta.url)); response.writeHead(200, {'Content-Type': `${route[1]}; charset=utf-8`, 'Cache-Control':'no-store'}); response.end(body); }
  catch { response.writeHead(500); response.end('Fixture unavailable'); }
});
server.listen(Number(process.env.PORT || 4178), '127.0.0.1', () => console.log(`Delivery Notes: http://127.0.0.1:${server.address().port}`));

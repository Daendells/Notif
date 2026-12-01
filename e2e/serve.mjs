import http from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('../docs/', import.meta.url)));
const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json',
  '.webmanifest': 'application/manifest+json',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
};

// `missing` lists paths (relative to /kabar/) that answer 404, to mimic a stale or partial deploy.
export async function serve({ port = 0, vapidKey, missing = [] } = {}) {
  const server = http.createServer(async (req, res) => {
    const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    if (req.method !== 'GET' || !path.startsWith('/kabar/')) return notFound(res);
    const rel = path.slice('/kabar/'.length) || 'index.html';
    if (missing.includes(rel)) return notFound(res);
    const file = resolve(join(ROOT, rel));
    if (!file.startsWith(ROOT + sep)) return notFound(res);
    try {
      const body =
        rel === 'config.js' && vapidKey
          ? `self.KABAR_CONFIG = { vapidPublicKey: '${vapidKey}' };\n`
          : await readFile(file);
      res.writeHead(200, { 'Content-Type': TYPES[extname(file)] ?? 'application/octet-stream' });
      res.end(body);
    } catch {
      notFound(res);
    }
  });
  await new Promise((done) => server.listen(port, '127.0.0.1', done));
  return {
    url: `http://127.0.0.1:${server.address().port}/kabar/`,
    close: () =>
      new Promise((done) => {
        server.close(done);
        server.closeAllConnections();
      }),
  };
}

function notFound(res) {
  res.writeHead(404, { 'Content-Type': 'text/plain' });
  res.end('Not found');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { url } = await serve({ port: Number(process.argv[2]) || 0 });
  console.log(`Serving ${url}`);
}

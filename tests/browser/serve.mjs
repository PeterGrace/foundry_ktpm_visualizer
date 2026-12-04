// Static server for browser tests: the release build, with data/ from tests/fixtures.
// Usage: node serve.mjs [port]. DIST overrides the build directory.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(new URL('.', import.meta.url));
const dist = resolve(process.env.DIST ?? join(here, '../../target/dx/ktpm-visualizer/release/web/public'));
const fixtures = resolve(here, '../fixtures');
const port = Number(process.argv[2] ?? process.env.PORT ?? 48714);
const manifest = JSON.stringify({ generated: '2026-01-01T00:00Z', regions: ['testregion'] });
const types = {
  '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css',
  '.wasm': 'application/wasm', '.json': 'application/json', '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon', '.png': 'image/png',
};

// Resolve rel under root, refusing anything that escapes it.
function within(root, rel) {
  const p = resolve(root, normalize(rel).replace(/^([/\\])+/, ''));
  return p === root || p.startsWith(root + sep) ? p : null;
}

createServer(async (req, res) => {
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  if (path === '/data/manifest.json') {
    res.writeHead(200, { 'content-type': 'application/json' }).end(manifest);
    return;
  }
  const file = path.startsWith('/data/')
    ? within(fixtures, path.slice('/data/'.length))
    : within(dist, path.endsWith('/') ? path + 'index.html' : path);
  try {
    if (!file) throw new Error('outside root');
    const body = await readFile(file);
    res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' }).end(body);
  } catch {
    res.writeHead(404).end('not found');
  }
}).listen(port, '127.0.0.1', () => console.log(`serving ${dist} on http://127.0.0.1:${port}/`));

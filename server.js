const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');

const rooms = new Map();
const files = { '/': ['index.html', 'text/html'], '/index.html': ['index.html', 'text/html'], '/app.js': ['app.js', 'text/javascript'], '/style.css': ['style.css', 'text/css'], '/voice.html': ['voice.html', 'text/html'], '/voice.js': ['voice.js', 'text/javascript'] };
function reply(res, status, body) {
  res.writeHead(status, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify(body));
}
async function readBody(req) {
  let body = '';
  for await (const chunk of req) {
    body += chunk;
    if (body.length > 64000) throw new Error('Request too large');
  }
  return JSON.parse(body || '{}');
}
function send(peer, data) { peer.stream.write(`data: ${JSON.stringify(data)}\n\n`); }
function remove(room, id) {
  const peers = rooms.get(room);
  if (!peers || !peers.has(id)) return;
  peers.delete(id);
  for (const peer of peers.values()) send(peer, { type: 'left' });
  if (!peers.size) rooms.delete(room);
}
const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  if (req.method === 'GET' && url.pathname === '/config.js') {
    const config = {
      spotifyClientId: process.env.SPOTIFY_CLIENT_ID || '',
      spotifyRedirectUri: process.env.SPOTIFY_REDIRECT_URI || 'http://127.0.0.1:3000/',
    };
    const source = `window.RIDEVOICE_CONFIG = ${JSON.stringify(config).replace(/</g, '\\u003c')};`;
    res.writeHead(200, { 'Content-Type': 'text/javascript; charset=utf-8', 'Cache-Control': 'no-store' });
    res.end(source);
    return;
  }
  if (req.method === 'GET' && files[url.pathname]) {
    const [file, type] = files[url.pathname];
    res.writeHead(200, { 'Content-Type': `${type}; charset=utf-8`, 'Cache-Control': 'no-cache' });
    fs.createReadStream(path.join(__dirname, 'public', file)).pipe(res);
    return;
  }
  if (req.method === 'GET' && url.pathname === '/events') {
    const room = url.searchParams.get('room');
    if (!/^[A-Z0-9]{6}$/.test(room || '')) return reply(res, 400, { error: 'Invalid room code' });
    const peers = rooms.get(room) || new Map();
    if (peers.size >= 2) return reply(res, 409, { error: 'Room is full' });
    const id = crypto.randomUUID();
    res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache', 'Connection': 'keep-alive' });
    const existing = [...peers.values()];
    peers.set(id, { stream: res });
    rooms.set(room, peers);
    send(peers.get(id), { type: 'ready', id, initiator: existing.length > 0 });
    for (const peer of existing) send(peer, { type: 'joined' });
    const heartbeat = setInterval(() => res.write(': heartbeat\n\n'), 15000);
    res.on('close', () => { clearInterval(heartbeat); remove(room, id); });
    return;
  }
  if (req.method === 'POST' && url.pathname === '/signal') {
    try {
      const { room, id, signal } = await readBody(req);
      const peers = rooms.get(room);
      if (!peers?.has(id)) return reply(res, 404, { error: 'Session ended' });
      for (const [otherId, peer] of peers) if (otherId !== id) send(peer, { type: 'signal', signal });
      return reply(res, 200, { ok: true });
    } catch { return reply(res, 400, { error: 'Invalid request' }); }
  }
  reply(res, 404, { error: 'Not found' });
});
server.listen(process.env.PORT || 3000, '0.0.0.0', () => console.log(`Ride voice prototype listening on port ${process.env.PORT || 3000}`));

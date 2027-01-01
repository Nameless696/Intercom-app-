const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');

const html = fs.readFileSync('public/index.html', 'utf8');
const app = fs.readFileSync('public/app.js', 'utf8');
const css = fs.readFileSync('public/style.css', 'utf8');
const server = fs.readFileSync('server.js', 'utf8');

test('group ride UI has account-free onboarding and working ride form hooks', () => {
  assert.match(html, /id="guestForm"/);
  assert.match(html, /id="createForm"/);
  assert.match(html, /id="joinForm"/);
  assert.match(app, /\/api\/guest\/session/);
  assert.match(app, /\/api\/rides\/join/);
  assert.match(app, /BarcodeDetector/);
  assert.match(app, /getUserMedia/);
  assert.match(app, /new WebSocket/);
  assert.match(app, /Reconnecting/);
  assert.doesNotMatch(html, /type="password"|type="email"|Sign in|Create account/);
});

test('public discovery and native capabilities are described without fake state', () => {
  assert.match(app, /\/api\/rides\/public/);
  assert.match(html, /Map provider not configured/);
  assert.match(html, /List in Explore/);
  assert.match(css, /prefers-reduced-motion/);
});

test('collaborative audio uses a host-local catalog and reports browser limits', () => {
  assert.match(html, /id="localTracks"/);
  assert.match(html, /id="connectSpotify"/);
  assert.match(html, /id="spotifyQueueForm"/);
  assert.match(html, /id="hostAudio"/);
  assert.match(app, /music\/local-catalog/);
  assert.match(app, /accounts\.spotify\.com\/authorize/);
  assert.match(app, /code_challenge_method: 'S256'/);
  assert.match(app, /api\.spotify\.com\/v1/);
  assert.match(app, /handleLocalMusicCommand/);
  assert.match(app, /URL\.createObjectURL/);
  assert.match(server, /spotifyClientId: process\.env\.SPOTIFY_CLIENT_ID/);
  assert.match(server, /SPOTIFY_REDIRECT_URI/);
  assert.match(html, /\/config\.js/);
  assert.match(html, /files stay on the host device/i);
  assert.match(css, /\.local-player/);
});

test('existing helmet voice page remains served separately', () => {
  assert.match(server, /'\/voice\.html': \['voice\.html'/);
  assert.match(server, /'\/voice\.js': \['voice\.js'/);
  assert.match(server, /SPOTIFY_CLIENT_ID/);
});

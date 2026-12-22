const $ = id => document.getElementById(id);
let events, peer, stream, room, self, muted = false, pending = [], generation = 0;
function status(message, active = false) {
  $('status').textContent = message;
  $('dot').classList.toggle('active', active);
}
function error(message = '') { $('error').textContent = message; }
function closePeer() {
  if (peer) { peer.onconnectionstatechange = null; peer.close(); peer = null; }
  pending = [];
  $('remote').srcObject = null;
}
function leave() {
  generation++;
  if (events) { events.close(); events = null; }
  closePeer();
  if (stream) { stream.getTracks().forEach(t => t.stop()); stream = null; }
  room = self = null; muted = false;
  $('session').hidden = true;
  $('create').hidden = false;
  $('joinForm').hidden = false;
  document.querySelector('.divider').hidden = false;
  $('mute').textContent = 'Mute mic';
  $('enableMic').hidden = true;
  $('enableMic').disabled = false;
  $('mute').disabled = false;
  $('create').disabled = false; $('join').disabled = false;
  status('Ready to connect');
}
function showRidePreview(code) {
  $('roomCode').textContent = code;
  $('session').hidden = false;
  $('create').hidden = true;
  $('joinForm').hidden = true;
  document.querySelector('.divider').hidden = true;
  $('enableMic').hidden = false;
  $('enableMic').disabled = false;
  $('mute').disabled = true;
  status('Ride ready · enable microphone to connect');
}
function microphoneMessage(e) {
  if (e.name === 'NotAllowedError' || e.name === 'PermissionDeniedError')
    return 'Microphone access was denied or blocked. Allow microphone access in your browser settings, then try again. If using the in-app preview, open this page in Chrome or Safari.';
  if (e.name === 'NotFoundError') return 'No microphone was found. Connect a microphone and try again.';
  if (e.name === 'NotReadableError') return 'The microphone could not be opened. Close other apps using it and try again.';
  return 'Microphone unavailable: ' + e.message;
}
async function signal(data) {
  const response = await fetch('/signal', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ room, id: self, signal: data })
  });
  if (!response.ok) throw new Error('Could not send connection details');
}
function makePeer() {
  const earlyCandidates = pending;
  closePeer();
  pending = earlyCandidates;
  const pc = new RTCPeerConnection({ iceServers: [] });
  peer = pc;
  stream.getTracks().forEach(track => pc.addTrack(track, stream));
  pc.onicecandidate = e => {
    if (e.candidate) signal({ candidate: e.candidate.toJSON() }).catch(e => error(e.message));
  };
  pc.ontrack = e => {
    $('remote').srcObject = e.streams[0];
    $('remote').play().catch(() => error('Tap the page to enable incoming audio.'));
  };
  pc.onconnectionstatechange = () => {
    if (pc.connectionState === 'connected') { status('Voice connected', true); error(); }
    if (pc.connectionState === 'connecting') status('Connecting voice…');
    if (pc.connectionState === 'failed' || pc.connectionState === 'disconnected') {
      status('Voice connection interrupted');
      error('Leave and rejoin if the connection does not recover.');
    }
  };
  return pc;
}
async function handle(message) {
  if (message.type === 'ready') {
    self = message.id;
    status('Waiting for passenger');
    if (message.initiator) {
      const pc = makePeer();
      await pc.setLocalDescription(await pc.createOffer());
      await signal({ description: pc.localDescription });
    }
  } else if (message.type === 'joined') {
    status('Connecting voice…');
  } else if (message.type === 'left') {
    closePeer(); status('Other person left');
  } else if (message.type === 'signal') {
    const data = message.signal;
    if (data.description) {
      const pc = peer || makePeer();
      await pc.setRemoteDescription(data.description);
      for (const candidate of pending) await pc.addIceCandidate(candidate);
      pending = [];
      if (data.description.type === 'offer') {
        await pc.setLocalDescription(await pc.createAnswer());
        await signal({ description: pc.localDescription });
      }
    } else if (data.candidate) {
      if (peer?.remoteDescription) await peer.addIceCandidate(data.candidate);
      else pending.push(data.candidate);
    }
  }
}
async function connect(code) {
  error();
  if (!/^[A-Z0-9]{6}$/.test(code)) return error('Enter a six-character ride code.');
  if (!window.isSecureContext || !navigator.mediaDevices?.getUserMedia) {
    return error('Microphone access needs HTTPS or localhost.');
  }
  $('create').disabled = true; $('join').disabled = true;
  const current = ++generation;
  try {
    status('Allow microphone access in your browser…');
    $('enableMic').disabled = true;
    const audio = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true }, video: false });
    if (current !== generation) { audio.getTracks().forEach(t => t.stop()); return; }
    stream = audio; room = code;
    $('enableMic').hidden = true;
    $('mute').disabled = false;
    $('roomCode').textContent = room;
    $('session').hidden = false; $('create').hidden = true; $('joinForm').hidden = true;
    document.querySelector('.divider').hidden = true;
    events = new EventSource('/events?room=' + room);
    let queue = Promise.resolve();
    events.onmessage = e => {
      queue = queue.then(() => current === generation && handle(JSON.parse(e.data))).catch(e => error(e.message));
    };
    events.onerror = () => {
      if (current !== generation) return;
      leave(); showRidePreview(code);
      error('Could not maintain the room connection. Check the code and try again.');
    };
  } catch (e) {
    if (current !== generation) return;
    leave();
    showRidePreview(code);
    error(microphoneMessage(e));
  }
}
$('create').onclick = () => {
  const chars = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  const code = Array.from({ length: 6 }, () => chars[Math.floor(Math.random() * chars.length)]).join('');
  showRidePreview(code);
  error();
};
$('enableMic').onclick = () => connect($('roomCode').textContent);
$('joinForm').onsubmit = e => { e.preventDefault(); connect($('code').value.trim().toUpperCase()); };
$('leave').onclick = leave;
$('mute').onclick = () => {
  if (!stream) return;
  muted = !muted;
  stream.getAudioTracks().forEach(t => t.enabled = !muted);
  $('mute').textContent = muted ? 'Unmute mic' : 'Mute mic';
};
document.addEventListener('click', () => {
  if ($('remote').srcObject) $('remote').play().catch(() => {});
});
window.addEventListener('pagehide', leave);

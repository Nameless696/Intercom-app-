(() => {
  const $ = (id) => document.getElementById(id);
  const apiBase = new URLSearchParams(location.search).get('api') || localStorage.getItem('rideApi') || `${location.protocol}//${location.hostname}:8080`;
  let guest = readGuest();
  let ride = null;
  let activeView = 'home';
  let refreshTimer = null;
  let locationWatch = null;
  let scannerStream = null;
  let scannerTimer = null;
  let scannerRunning = false;
  let eventSocket = null;
  let eventsWanted = false;
  let reconnectTimer = null;
  let reconnectDelay = 1000;
  let busy = false;
  const localAudioFiles = new Map();
  let localTrackHistory = [];
  let currentLocalTrackId = null;
  let lastLocationSentAt = 0;
  let lastLocationSentFix = null;
  let locationUpdateInFlight = false;
  let spotifyAuth = null;
  let spotifyPoller = null;
  let spotifyRefreshPromise = null;
  let activeMusicProvider = 'local_device';
  let hostCommandChain = Promise.resolve();
  const spotifyConfig = window.RIDEVOICE_CONFIG || {};

  function readGuest() {
    try { return JSON.parse(localStorage.getItem('rideGuest') || 'null'); }
    catch { localStorage.removeItem('rideGuest'); return null; }
  }
  const request = (method, body) => ({ method, ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
  async function api(path, options = {}) {
    let response;
    try {
      response = await fetch(`${apiBase}${path}`, { ...options, headers: { 'Content-Type': 'application/json', ...(guest?.session_token ? { Authorization: `Bearer ${guest.session_token}` } : {}), ...(options.headers || {}) } });
    } catch {
      throw new Error(`Ride service is offline at ${apiBase}. Start the Rust API and PostgreSQL, then try again.`);
    }
    if (!response.ok) {
      let body = {};
      try { body = await response.json(); } catch {}
      throw new Error(body.error || `Request failed (${response.status})`);
    }
    return response.status === 204 ? null : response.json();
  }
  const esc = (value) => String(value ?? '').replace(/[&<>"']/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char]);
  const initials = (name) => (name || 'R').trim().split(/\s+/).slice(0, 2).map((part) => part[0] || '').join('').toUpperCase() || 'R';
  function setNotice(text, ok = false) { $('serviceNotice').textContent = text; $('serviceNotice').classList.toggle('ok', ok); }
  const base64Url = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  function randomOAuthValue() { const bytes = crypto.getRandomValues(new Uint8Array(48)); return base64Url(bytes); }
  async function beginSpotifyConnect() {
    const clientId = spotifyConfig.spotifyClientId;
    const redirectUri = spotifyConfig.spotifyRedirectUri || `${location.origin}/`;
    if (!clientId || clientId.startsWith('replace-with-')) throw new Error('Spotify is not configured yet. The app owner must add a Spotify Developer Client ID.');
    if (location.origin !== new URL(redirectUri).origin) throw new Error(`Open RideVoice at ${new URL(redirectUri).origin} first so the guest session stays on the same device.`);
    const verifier = randomOAuthValue();
    const challenge = base64Url(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier)));
    const state = randomOAuthValue();
    sessionStorage.setItem('rideSpotifyVerifier', verifier);
    sessionStorage.setItem('rideSpotifyState', state);
    const authUrl = new URL('https://accounts.spotify.com/authorize');
    authUrl.search = new URLSearchParams({ client_id: clientId, response_type: 'code', redirect_uri: redirectUri, code_challenge_method: 'S256', code_challenge: challenge, state, scope: 'user-read-playback-state user-read-currently-playing user-modify-playback-state' }).toString();
    location.assign(authUrl);
  }
  async function finishSpotifyCallback() {
    const params = new URLSearchParams(location.search);
    const code = params.get('code');
    const state = params.get('state');
    const callbackError = params.get('error');
    if (!code && !callbackError) return;
    const verifier = sessionStorage.getItem('rideSpotifyVerifier');
    const expectedState = sessionStorage.getItem('rideSpotifyState');
    sessionStorage.removeItem('rideSpotifyVerifier');
    sessionStorage.removeItem('rideSpotifyState');
    params.delete('code'); params.delete('state'); params.delete('error');
    const remainingQuery = params.toString();
    history.replaceState(null, '', `${location.pathname}${remainingQuery ? `?${remainingQuery}` : ''}${location.hash}`);
    if (callbackError) throw new Error(`Spotify authorization was not completed: ${callbackError}`);
    if (!code || !verifier || !state || state !== expectedState) throw new Error('Spotify sign-in expired or its security check failed. Try Connect Spotify again.');
    const body = new URLSearchParams({ client_id: spotifyConfig.spotifyClientId, grant_type: 'authorization_code', code, redirect_uri: spotifyConfig.spotifyRedirectUri || `${location.origin}/`, code_verifier: verifier });
    const response = await fetch('https://accounts.spotify.com/api/token', { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' }, body });
    const data = await response.json().catch(() => ({}));
    if (!response.ok || !data.access_token) throw new Error(data.error_description || data.error || 'Spotify could not authorize this app. Check its Client ID and redirect URI.');
    spotifyAuth = { accessToken: data.access_token, refreshToken: data.refresh_token, expiresAt: Date.now() + data.expires_in * 1000 };
    activeMusicProvider = 'spotify';
  }
  async function spotifyToken() {
    if (!spotifyAuth) throw new Error('Connect the host Spotify account first.');
    if (spotifyAuth.expiresAt - Date.now() > 60_000) return spotifyAuth.accessToken;
    if (spotifyRefreshPromise) return spotifyRefreshPromise;
    spotifyRefreshPromise = (async () => {
      if (!spotifyAuth?.refreshToken) {
        spotifyAuth = null;
        showSpotifyConnected();
        throw new Error('Spotify sign-in expired. Connect Spotify again.');
      }
      const response = await fetch('https://accounts.spotify.com/api/token', { method: 'POST', headers: { 'Content-Type': 'application/x-www-form-urlencoded' }, body: new URLSearchParams({ client_id: spotifyConfig.spotifyClientId, grant_type: 'refresh_token', refresh_token: spotifyAuth.refreshToken }) });
      const data = await response.json().catch(() => ({}));
      if (!response.ok || !data.access_token) { spotifyAuth = null; showSpotifyConnected(); throw new Error(data.error_description || 'Spotify sign-in expired. Connect Spotify again.'); }
      spotifyAuth = { accessToken: data.access_token, refreshToken: data.refresh_token || spotifyAuth.refreshToken, expiresAt: Date.now() + data.expires_in * 1000 };
      return spotifyAuth.accessToken;
    })();
    try { return await spotifyRefreshPromise; }
    finally { spotifyRefreshPromise = null; }
  }
  async function spotifyRequest(path, method = 'GET', payload) {
    const token = await spotifyToken();
    const response = await fetch(`https://api.spotify.com/v1${path}`, { method, headers: { Authorization: `Bearer ${token}`, ...(payload === undefined ? {} : { 'Content-Type': 'application/json' }) }, ...(payload === undefined ? {} : { body: JSON.stringify(payload) }) });
    if (response.status === 204) return null;
    if (!response.ok) {
      let details = '';
      try { details = (await response.json()).error?.message || ''; } catch {}
      throw new Error(details || `Spotify rejected the request (${response.status}). Check Premium, the active device, and granted permissions.`);
    }
    return response.json();
  }
  async function reportSpotifyPlayback() {
    if (!spotifyAuth || activeMusicProvider !== 'spotify' || !ride || ride.host_id !== guest?.guest_id) return;
    try {
      const playback = await spotifyRequest('/me/player');
      if (!playback?.item) {
        $('spotifyStatus').textContent = 'Connected. Open Spotify on the host phone and start playback.';
        return;
      }
      const item = playback.item;
      const track = { provider_id: item.uri, title: item.name, artist: (item.artists || []).map((artist) => artist.name).join(', ') || 'Spotify', album: item.album?.name || null, artwork_url: item.album?.images?.[0]?.url || null };
      $('spotifyStatus').textContent = `Connected · ${playback.device?.name || 'Spotify device'}`;
      if (!ride.music_enabled) return;
      await api(`/api/rides/${ride.id}/music/playback`, request('POST', { provider: 'spotify', state: playback.is_playing ? 'Playing' : 'Paused', current_track: track, position_ms: playback.progress_ms || 0 }));
    } catch (error) { $('spotifyStatus').textContent = error.message; }
  }
  function showSpotifyConnected() {
    $('disconnectSpotify').hidden = !spotifyAuth;
    $('connectSpotify').textContent = spotifyAuth ? (activeMusicProvider === 'spotify' ? 'Using Spotify' : 'Use Spotify') : 'Connect Spotify';
    $('connectSpotify').disabled = false;
  }
  function normalizeSpotifyUri(input) {
    const value = input.trim();
    const uriMatch = value.match(/^spotify:track:([A-Za-z0-9]{22})$/);
    if (uriMatch) return `spotify:track:${uriMatch[1]}`;
    try {
      const url = new URL(value);
      const match = url.hostname === 'open.spotify.com' && url.pathname.match(/^\/track\/([A-Za-z0-9]{22})\/?$/);
      if (match) return `spotify:track:${match[1]}`;
    } catch {}
    throw new Error('Paste a Spotify song Share link or a spotify:track URI.');
  }
  function spotifyTrackUrl(uri) {
    const match = String(uri || '').match(/^spotify:(track|episode):([A-Za-z0-9]{22})$/);
    return match ? `https://open.spotify.com/${match[1]}/${match[2]}` : null;
  }
  function showApp() {
    const hasGuest = !!guest?.session_token;
    $('guestGate').hidden = hasGuest;
    $('appContent').hidden = !hasGuest;
    $('bottomNav').hidden = !hasGuest;
    $('headerProfile').hidden = !hasGuest;
    if (!hasGuest) return;
    $('welcomeName').textContent = guest.display_name;
    $('profileName').textContent = guest.display_name;
    $('profileNameInput').value = guest.display_name;
    $('guestId').textContent = guest.guest_id;
    $('profileAvatar').textContent = initials(guest.display_name);
    $('welcomeAvatar').textContent = initials(guest.display_name);
    $('headerProfile').textContent = initials(guest.display_name);
    navigate(activeView);
  }
  function navigate(name) {
    if (name === 'active' && !ride) name = 'home';
    if (name === 'create' && !ride) name = 'create';
    activeView = name;
    for (const page of ['home', 'create', 'explore', 'active', 'profile']) $(`${page}View`).hidden = name !== page;
    document.querySelectorAll('[data-nav]').forEach((button) => button.classList.toggle('active', button.dataset.nav === name));
    if (name === 'explore') loadPublicRides();
    if (name === 'active' && ride) refreshMusic();
    window.scrollTo({ top: 0, behavior: 'smooth' });
  }
  function setBusy(button, value, label) {
    button.disabled = value;
    if (value) { button.dataset.previousLabel = button.innerHTML; button.textContent = label; }
    else if (button.dataset.previousLabel) { button.innerHTML = button.dataset.previousLabel; delete button.dataset.previousLabel; }
  }

  $('guestForm').addEventListener('submit', async (event) => {
    event.preventDefault();
    const button = $('guestForm').querySelector('button[type="submit"]');
    $('guestError').textContent = '';
    if (busy) return;
    busy = true; setBusy(button, true, 'Starting your guest session…');
    try {
      const result = await api('/api/guest/session', request('POST', { display_name: $('guestName').value.trim() }));
      guest = { guest_id: result.guest_id, display_name: result.display_name, session_token: result.session_token, expires_at: Date.now() + result.expires_in * 1000 };
      localStorage.setItem('rideGuest', JSON.stringify(guest));
      showApp();
      setNotice('You’re in. Your guest session is stored on this device.', true);
      const invite = new URLSearchParams(location.search).get('invite');
      if (invite) {
        $('inviteCode').value = invite.match(/.{1,4}/g)?.join('-') || invite;
        try { await joinWithCode(invite); }
        catch { navigate('home'); }
      }
    } catch (error) { $('guestError').textContent = error.message; }
    finally { busy = false; setBusy(button, false); }
  });

  $('createForm').addEventListener('submit', async (event) => {
    event.preventDefault();
    $('createError').textContent = '';
    const button = $('createSubmit');
    if (busy) return;
    const separation = $('range').value === 'custom' ? Number($('rangeCustom').value) : Number($('range').value);
    if (!Number.isInteger(separation) || separation < 100 || separation > 20_000) {
      $('createError').textContent = 'Choose a custom separation from 100 to 20,000 meters.';
      return;
    }
    busy = true; setBusy(button, true, 'Creating your ride…');
    try {
      ride = await api('/api/rides', request('POST', {
        name: $('rideName').value.trim(),
        description: $('rideDescription').value.trim(),
        max_participants: Number($('capacity').value),
        max_separation_meters: $('range').value === 'custom' ? Number($('rangeCustom').value) : Number($('range').value),
        is_public: $('isPublic').checked,
        music_enabled: $('musicEnabled').checked,
        music_allow_all: $('allowAll').checked,
      }));
      enterRide();
    } catch (error) { $('createError').textContent = error.message; }
    finally { busy = false; setBusy(button, false); }
  });

  async function joinWithCode(code) {
    $('joinError').textContent = '';
    try {
      ride = await api('/api/rides/join', request('POST', { invite_code: code.trim() }));
      enterRide();
    } catch (error) { $('joinError').textContent = error.message; throw error; }
  }
  $('joinForm').addEventListener('submit', async (event) => {
    event.preventDefault();
    const button = $('joinForm').querySelector('button[type="submit"]');
    if (busy) return;
    busy = true; $('joinError').textContent = ''; setBusy(button, true, 'Joining…');
    try { await joinWithCode($('inviteCode').value); }
    catch {}
    finally { busy = false; setBusy(button, false); }
  });
  function inviteFromQr(rawValue) {
    let value = String(rawValue || '').trim();
    try { value = new URL(value).searchParams.get('invite') || value; } catch {}
    const code = value.toUpperCase().replace(/[^A-Z0-9]/g, '');
    return /^[A-F0-9]{16}$/.test(code) ? code : null;
  }
  function stopQrScanner() {
    scannerRunning = false;
    if (scannerTimer !== null) clearTimeout(scannerTimer);
    scannerTimer = null;
    scannerStream?.getTracks().forEach((track) => track.stop());
    scannerStream = null;
    $('scanVideo').srcObject = null;
  }
  $('closeScan').addEventListener('click', () => { stopQrScanner(); $('scanDialog').close(); });
  $('scanDialog').addEventListener('cancel', stopQrScanner);
  $('scanInvite').addEventListener('click', async () => {
    $('joinError').textContent = '';
    if (!('BarcodeDetector' in window) || !navigator.mediaDevices?.getUserMedia) {
      $('joinError').textContent = 'Live QR scanning is not supported here. Enter the 16-character invite code instead.';
      return;
    }
    let detector;
    try { detector = new BarcodeDetector({ formats: ['qr_code'] }); }
    catch { $('joinError').textContent = 'This browser cannot read QR codes. Enter the invite code instead.'; return; }
    $('scanDialog').showModal();
    $('scanMessage').textContent = 'Waiting for camera permission…';
    try {
      scannerStream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { facingMode: { ideal: 'environment' } } });
      $('scanVideo').srcObject = scannerStream;
      await $('scanVideo').play();
      scannerRunning = true;
      $('scanMessage').textContent = 'Point the camera at a RideVoice invitation QR.';
      const scanFrame = async () => {
        if (!scannerRunning) return;
        try {
          const results = await detector.detect($('scanVideo'));
          for (const result of results) {
            const code = inviteFromQr(result.rawValue);
            if (code) {
              $('inviteCode').value = code.match(/.{1,4}/g)?.join('-') || code;
              $('scanMessage').textContent = 'Invite code found. Close the camera and tap Join.';
              stopQrScanner();
              return;
            }
          }
        } catch { $('scanMessage').textContent = 'Could not read that QR. Try again or enter the code manually.'; }
        if (scannerRunning) scannerTimer = setTimeout(scanFrame, 250);
      };
      scanFrame();
    } catch (error) {
      stopQrScanner();
      $('scanMessage').textContent = error.name === 'NotAllowedError' ? 'Camera access was not allowed. You can still enter the invite code.' : `Camera unavailable: ${error.message}`;
    }
  });
  $('inviteCode').addEventListener('input', () => {
    const clean = $('inviteCode').value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 16);
    $('inviteCode').value = clean.match(/.{1,4}/g)?.join('-') || '';
  });
  function enterRide() {
    localStorage.setItem('rideId', ride.id);
    showApp();
    renderRide();
    navigate('active');
    startPolling();
    startSpotifyPolling();
    setNotice(`Joined ${ride.name}. Your crew is synced.`, true);
  }
  function startPolling() {
    clearInterval(refreshTimer);
    eventsWanted = true;
    connectRideEvents();
    refreshTimer = setInterval(async () => {
      if (!ride) return;
      try { ride = await api(`/api/rides/${ride.id}`); renderRide(); if (activeView === 'active') await refreshMusic(); }
      catch (error) { setNotice(`Ride sync is reconnecting: ${error.message}`); }
    }, 15_000);
  }
  function startSpotifyPolling() {
    clearInterval(spotifyPoller);
    spotifyPoller = null;
    if (spotifyAuth && ride && ride.host_id === guest?.guest_id) {
      void reportSpotifyPlayback();
      spotifyPoller = setInterval(reportSpotifyPlayback, 15_000);
    }
  }
  function stopRideEvents() {
    eventsWanted = false;
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
    const socket = eventSocket;
    eventSocket = null;
    if (socket && socket.readyState < WebSocket.CLOSING) socket.close();
  }
  function connectRideEvents() {
    if (!eventsWanted || !ride || !guest || eventSocket) return;
    try {
      const endpoint = new URL(`/api/rides/${ride.id}/events`, apiBase);
      endpoint.protocol = endpoint.protocol === 'https:' ? 'wss:' : 'ws:';
      const socket = new WebSocket(endpoint, [`ridevoice-auth.${guest.session_token}`]);
      eventSocket = socket;
      socket.onopen = () => {
        reconnectDelay = 1000;
        setNotice('Live ride sync connected.', true);
      };
      socket.onmessage = async (message) => {
        if (!ride || ride.id !== endpoint.pathname.split('/')[3]) return;
        try {
          const event = JSON.parse(message.data);
          if (event.type === 'music_command' && ride.host_id === guest.guest_id) {
            await dispatchHostMusicCommand(event.data.command);
          }
        } catch (error) { if (error instanceof SyntaxError) setNotice('Received an unreadable ride update.'); else $('musicError').textContent = error.message; }
        try {
          ride = await api(`/api/rides/${ride.id}`);
          renderRide();
          if (activeView === 'active') await refreshMusic();
        } catch (error) { setNotice(`Ride update paused: ${error.message}`); }
      };
      socket.onclose = () => {
        if (eventSocket === socket) eventSocket = null;
        if (eventsWanted && ride) {
          setNotice('Ride sync disconnected. Reconnecting…');
          reconnectTimer = setTimeout(connectRideEvents, reconnectDelay);
          reconnectDelay = Math.min(reconnectDelay * 2, 30_000);
        }
      };
      socket.onerror = () => socket.close();
    } catch {
      reconnectTimer = setTimeout(connectRideEvents, reconnectDelay);
      reconnectDelay = Math.min(reconnectDelay * 2, 30_000);
    }
  }
  function stopLocation() {
    if (locationWatch !== null && navigator.geolocation) navigator.geolocation.clearWatch(locationWatch);
    locationWatch = null;
  }
  async function leaveRide(end = false) {
    if (!ride) return;
    if (end && !confirm('End this ride for everyone? Location sharing and the shared music queue will stop.')) return;
    const endpoint = end ? `/api/rides/${ride.id}/end` : `/api/rides/${ride.id}/leave`;
    try {
      await api(endpoint, request('POST'));
      stopLocation(); stopRideEvents(); clearInterval(refreshTimer); clearInterval(spotifyPoller); spotifyPoller = null; ride = null;
      localStorage.removeItem('rideId');
      renderRide(); navigate('home');
      setNotice(end ? 'Ride ended. Location sharing has stopped.' : 'You left the ride. Location sharing has stopped.', true);
    } catch (error) { setNotice(error.message); }
  }
  $('endRide').addEventListener('click', () => leaveRide(true));
  $('headerProfile').addEventListener('click', () => navigate('profile'));
  $('homeCreate').addEventListener('click', () => navigate('create'));
  document.querySelectorAll('[data-nav]').forEach((button) => button.addEventListener('click', () => navigate(button.dataset.nav)));
  document.querySelectorAll('[data-capacity]').forEach((button) => button.addEventListener('click', () => {
    const next = Math.max(2, Math.min(50, Number($('capacity').value || 15) + Number(button.dataset.capacity)));
    $('capacity').value = String(next);
  }));
  $('musicEnabled').addEventListener('change', () => { $('musicAudience').hidden = !$('musicEnabled').checked; });
  $('range').addEventListener('change', () => { $('rangeCustom').hidden = $('range').value !== 'custom'; });

  function formatDistance(meters) { return meters < 1000 ? `${Math.round(meters)} m` : `${(meters / 1000).toFixed(1)} km`; }
  function mayControlMusic() {
    if (!ride?.music_enabled || !guest) return false;
    const me = ride.participants?.find((member) => member.id === guest.guest_id);
    return ride.host_id === guest.guest_id || ride.music_allow_all || !!me?.music_control_allowed;
  }
  function distance(a, b) {
    const rad = (value) => value * Math.PI / 180;
    const dLat = rad(b.latitude - a.latitude), dLon = rad(b.longitude - a.longitude);
    const h = Math.sin(dLat / 2) ** 2 + Math.cos(rad(a.latitude)) * Math.cos(rad(b.latitude)) * Math.sin(dLon / 2) ** 2;
    return 6_371_000 * 2 * Math.atan2(Math.sqrt(h), Math.sqrt(1 - h));
  }
  function renderRide() {
    if (!ride) {
      $('homeRideState').hidden = true;
      return;
    }
    const members = ride.participants || [];
    const host = members.find((member) => member.role === 'Host');
    const count = members.length;
    const limit = ride.config.max_participants;
    const isHost = ride.host_id === guest.guest_id;
    const maxSeparation = ride.config.max_separation_meters;
    $('homeRideState').hidden = false;
    $('homeRideState').innerHTML = `<div class="join-card"><p class="eyebrow">ACTIVE RIDE</p><strong>${esc(ride.name)}</strong><p>${count} of ${limit} riders · ${esc(host?.display_name || 'Host')} leading</p><button class="button button-light" data-open-ride type="button">Open ride</button></div>`;
    $('homeRideState').querySelector('[data-open-ride]').addEventListener('click', () => navigate('active'));
    $('activeRideName').textContent = ride.name;
    $('activeHost').textContent = `Hosted by ${host?.display_name || 'your crew'}`;
    $('rideInviteCode').textContent = ride.invite_code.match(/.{1,4}/g)?.join('-') || ride.invite_code;
    const inviteExpiry = new Date(ride.invite_expires_at);
    $('inviteExpiry').textContent = `Valid until ${inviteExpiry.toLocaleDateString()}`;
    $('capacityCount').textContent = `${count} / ${limit} riders`;
    $('slots').textContent = count >= limit ? 'Crew full' : `${limit - count} spots open`;
    $('fullNotice').hidden = count < limit;
    $('capacityBar').style.width = `${Math.min(100, count / limit * 100)}%`;
    $('crewCount').textContent = String(count).padStart(2, '0');
    $('endRide').hidden = !isHost;
    $('hostMusicSettings').hidden = !isHost;
    $('musicStatus').textContent = ride.music_enabled ? 'ON' : 'OFF';
    $('musicEnabledActive').checked = !!ride.music_enabled;
    $('allowAllActive').checked = !!ride.music_allow_all;
    document.querySelectorAll('#musicControls [data-command]').forEach((button) => { button.disabled = !mayControlMusic(); });
    $('musicStatus').textContent = `${ride.music_enabled ? 'ON' : 'OFF'}${isHost && spotifyAuth ? ` · ${activeMusicProvider === 'spotify' ? 'SPOTIFY' : 'LOCAL AUDIO'}` : ''}`;
    [...$('spotifyQueueForm').elements].forEach((control) => { control.disabled = !mayControlMusic(); });
    const withLocation = members.filter((member) => member.location_sharing && member.last_location && Date.now() - Date.parse(member.last_location.recorded_at) < 90_000);
    $('mapTitle').textContent = withLocation.length ? `${withLocation.length} fresh rider location${withLocation.length === 1 ? '' : 's'} · map tiles not connected` : 'Map provider not configured';
    $('rangeSummary').textContent = withLocation.length ? `Host separation limit ${formatDistance(maxSeparation)}. Distances are straight-line GPS estimates, not road distance; warnings account for reported accuracy.` : 'Live markers need a map provider. Fresh, opted-in GPS fixes can still show distance and separation status below.';
    const hostFix = host?.last_location;
    const hostAge = hostFix ? Math.max(0, Math.floor((Date.now() - Date.parse(hostFix.recorded_at)) / 1000)) : Infinity;
    const usableHostFix = host?.location_sharing && hostFix && hostAge < 90 ? hostFix : null;
    const freshFixes = members.filter((member) => member.location_sharing && member.last_location && Date.now() - Date.parse(member.last_location.recorded_at) < 90_000);
    let groupSpread = 0;
    for (let i = 0; i < freshFixes.length; i += 1) {
      for (let j = i + 1; j < freshFixes.length; j += 1) groupSpread = Math.max(groupSpread, distance(freshFixes[i].last_location, freshFixes[j].last_location));
    }
    if (freshFixes.length > 1) $('rangeSummary').textContent += ` Farthest fresh rider fixes are about ${formatDistance(groupSpread)} apart (straight-line).`;
    $('riderList').innerHTML = members.map((member) => {
      const fix = member.last_location;
      const age = fix ? Math.max(0, Math.floor((Date.now() - Date.parse(fix.recorded_at)) / 1000)) : null;
      const fromHost = member.location_sharing && fix && usableHostFix && age < 90 ? `${formatDistance(distance(usableHostFix, fix))} from host` : 'Location unavailable';
      const locationLabel = member.location_sharing && fix ? `${fromHost} · ${age < 90 ? `${age}s ago` : `stale ${Math.floor(age / 60)}m`} · ±${Math.round(fix.accuracy_meters)}m` : 'Location off';
      const separation = member.id !== host?.id && member.location_sharing && fix && usableHostFix && age < 90 ? distance(usableHostFix, fix) : null;
      const uncertainty = separation === null ? 0 : fix.accuracy_meters + usableHostFix.accuracy_meters;
      const rangeExceeded = separation !== null && separation - uncertainty > maxSeparation;
      const nearLimit = separation !== null && !rangeExceeded && separation + uncertainty > maxSeparation;
      const rangeLabel = rangeExceeded ? `<span class="range-status range-warning">Beyond ${formatDistance(maxSeparation)} range</span>` : nearLimit ? '<span class="range-status range-near">Near range limit · GPS uncertain</span>' : '';
      const actions = isHost && member.id !== guest.guest_id ? `<div class="member-actions"><button data-permission="${member.id}" data-allowed="${!member.music_control_allowed}" type="button">${member.music_control_allowed ? 'Revoke music' : 'Allow music'}</button><button data-transfer="${member.id}" type="button">Make host</button><button data-remove="${member.id}" type="button">Remove</button></div>` : '';
      return `<div class="member${rangeExceeded ? ' member-range-warning' : ''}"><div class="member-main"><span class="member-avatar">${esc(initials(member.display_name))}</span><div class="member-text"><strong>${esc(member.display_name)}${member.role === 'Host' ? ' · Host' : ''}</strong><small>${member.connected ? 'Online' : 'Offline'} · ${esc(locationLabel)}</small>${rangeLabel}</div></div>${actions}</div>`;
    }).join('') || '<p class="fine-print">No riders have joined yet.</p>';
    document.querySelectorAll('[data-permission]').forEach((button) => button.addEventListener('click', async () => {
      try { await api(`/api/rides/${ride.id}/music/permissions/${button.dataset.permission}`, request('POST', { allowed: button.dataset.allowed === 'true' })); ride = await api(`/api/rides/${ride.id}`); renderRide(); }
      catch (error) { setNotice(error.message); }
    }));
    document.querySelectorAll('[data-remove]').forEach((button) => button.addEventListener('click', async () => {
      if (!confirm('Remove this rider from the active ride?')) return;
      try { await api(`/api/rides/${ride.id}/participants/${button.dataset.remove}`, { method: 'DELETE' }); ride = await api(`/api/rides/${ride.id}`); renderRide(); }
      catch (error) { setNotice(error.message); }
    }));
    document.querySelectorAll('[data-transfer]').forEach((button) => button.addEventListener('click', async () => {
      if (!confirm('Transfer host controls to this rider?')) return;
      try { await api(`/api/rides/${ride.id}/host`, request('POST', { participant_id: button.dataset.transfer })); ride = await api(`/api/rides/${ride.id}`); renderRide(); }
      catch (error) { setNotice(error.message); }
    }));
    $('shareLocation').checked = !!members.find((member) => member.id === guest.guest_id)?.location_sharing;
  }

  $('shareInvite').addEventListener('click', async () => {
    if (!ride) return;
    const link = new URL(location.href);
    link.search = '';
    link.searchParams.set('invite', ride.invite_code);
    const data = { title: `Join ${ride.name} on RideVoice`, text: `Ride with ${guest.display_name}. Use code ${ride.invite_code}.`, url: link.href };
    try {
      if (navigator.share) await navigator.share(data);
      else { await navigator.clipboard.writeText(`${data.text}\n${data.url}`); setNotice('Invite link copied.', true); }
    } catch (error) { if (error.name !== 'AbortError') setNotice('Could not share the invite. Copy the code shown above.'); }
  });
  $('shareLocation').addEventListener('change', async () => {
    if (!ride) return;
    const enabled = $('shareLocation').checked;
    if (enabled && !navigator.geolocation) {
      $('shareLocation').checked = false;
      setNotice('Location is not supported by this browser.');
      return;
    }
    try {
      await api(`/api/rides/${ride.id}/location`, request('POST', { enabled, fix: null }));
      if (!enabled) { stopLocation(); lastLocationSentAt = 0; lastLocationSentFix = null; ride = await api(`/api/rides/${ride.id}`); renderRide(); return; }
      locationWatch = navigator.geolocation.watchPosition(async (position) => {
        if (!ride || !$('shareLocation').checked) return;
        const now = Date.now();
        const candidate = { latitude: position.coords.latitude, longitude: position.coords.longitude, accuracy_meters: position.coords.accuracy, recorded_at: new Date(position.timestamp).toISOString() };
        const movedMeters = lastLocationSentFix ? distance(lastLocationSentFix, candidate) : Infinity;
        const minimumInterval = movedMeters > 150 ? 5_000 : 10_000;
        if (locationUpdateInFlight || now - lastLocationSentAt < minimumInterval) return;
        locationUpdateInFlight = true;
        try {
          await api(`/api/rides/${ride.id}/location`, request('POST', { enabled: true, fix: candidate }));
          lastLocationSentAt = now; lastLocationSentFix = candidate;
        } catch (error) { setNotice(`Location update paused: ${error.message}`); }
        finally { locationUpdateInFlight = false; }
      }, (error) => {
        $('shareLocation').checked = false;
        stopLocation();
        void api(`/api/rides/${ride.id}/location`, request('POST', { enabled: false, fix: null })).catch(() => {});
        setNotice(`Location unavailable: ${error.message}`);
      }, { enableHighAccuracy: false, maximumAge: 10_000, timeout: 20_000 });
    } catch (error) {
      $('shareLocation').checked = false;
      stopLocation();
      if (enabled) void api(`/api/rides/${ride.id}/location`, request('POST', { enabled: false, fix: null })).catch(() => {});
      setNotice(error.message);
    }
  });

  $('musicEnabledActive').addEventListener('change', () => { $('musicStatus').textContent = $('musicEnabledActive').checked ? 'ON · UNSAVED' : 'OFF · UNSAVED'; });
  $('allowAllActive').addEventListener('change', () => { $('musicStatus').textContent = 'CHANGES UNSAVED'; });
  $('saveMusic').addEventListener('click', async () => {
    try {
      await api(`/api/rides/${ride.id}/music/settings`, request('POST', { enabled: $('musicEnabledActive').checked, allow_all: $('allowAllActive').checked }));
      ride = await api(`/api/rides/${ride.id}`); renderRide(); setNotice('Music access saved.', true);
    } catch (error) { setNotice(error.message); }
  });
  document.querySelectorAll('#musicControls [data-command]').forEach((button) => button.addEventListener('click', async () => {
    try {
      if (ride.host_id === guest.guest_id) {
        await dispatchHostMusicCommand(button.dataset.command);
      }
      else await api(`/api/rides/${ride.id}/music/command`, request('POST', { command_id: crypto.randomUUID(), command: button.dataset.command }));
      setNotice(ride.host_id === guest.guest_id ? (spotifyAuth ? 'Spotify command applied.' : 'Local playback command applied.') : 'Command sent to the host device.', true);
    }
    catch (error) { $('musicError').textContent = error.message; }
  }));
  $('localTracks').addEventListener('change', async (event) => {
    const selected = [...event.currentTarget.files];
    if (!ride || ride.host_id !== guest.guest_id) return;
    if (selected.length > 100) { $('musicError').textContent = 'Choose up to 100 audio files.'; event.currentTarget.value = ''; return; }
    for (const [id, item] of localAudioFiles) { URL.revokeObjectURL(item.url); localAudioFiles.delete(id); }
    const tracks = selected.map((file) => {
      const id = crypto.randomUUID();
      const title = file.name.replace(/\.[^.]+$/, '').slice(0, 300) || 'Local track';
      localAudioFiles.set(id, { file, url: URL.createObjectURL(file), title, artist: 'Host device' });
      return { provider_id: id, title, artist: 'Host device', album: null, artwork_url: null };
    });
    try {
      await api(`/api/rides/${ride.id}/music/local-catalog`, request('PUT', { tracks }));
      await refreshMusic();
      setNotice(`${tracks.length} local track${tracks.length === 1 ? '' : 's'} added to the crew catalog. Audio stays on this device.`, true);
    } catch (error) { $('musicError').textContent = error.message; }
  });
  $('startLocalPlayback').addEventListener('click', async () => {
    const tracks = [...localAudioFiles.entries()];
    if (!tracks.length) { $('musicError').textContent = 'Choose local audio files first.'; return; }
    try { await playLocalTrack(tracks[0][0]); }
    catch (error) { $('musicError').textContent = `Browser could not start audio: ${error.message}`; }
  });
  $('hostAudio').addEventListener('ended', () => { void dispatchHostMusicCommand('Next').catch((error) => { $('musicError').textContent = error.message; }); });
  $('hostAudio').addEventListener('play', () => { void reportLocalPlayback('Playing'); });
  $('hostAudio').addEventListener('pause', () => { if ($('hostAudio').src) void reportLocalPlayback('Paused'); });
  $('connectSpotify').addEventListener('click', async () => {
    try {
      if (spotifyAuth) {
        activeMusicProvider = 'spotify';
        $('hostAudio').pause();
        showSpotifyConnected();
        await reportSpotifyPlayback();
        setNotice('Ride controls now use Spotify on the host device.', true);
      } else await beginSpotifyConnect();
    }
    catch (error) { $('spotifyStatus').textContent = error.message; }
  });
  $('disconnectSpotify').addEventListener('click', () => {
    spotifyAuth = null;
    activeMusicProvider = 'local_device';
    clearInterval(spotifyPoller);
    spotifyPoller = null;
    showSpotifyConnected();
    $('spotifyStatus').textContent = 'Disconnected. Local audio playback is still available.';
  });
  $('spotifyQueueForm').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      const uri = normalizeSpotifyUri($('spotifyTrackUri').value);
      const title = $('spotifyTrackTitle').value.trim();
      const artist = $('spotifyTrackArtist').value.trim();
      await api(`/api/rides/${ride.id}/music/queue`, request('POST', { provider: 'spotify', track: { provider_id: uri, title, artist, album: null, artwork_url: null } }));
      event.currentTarget.reset(); await refreshMusic(); setNotice('Spotify track added to the shared ride queue.', true);
    } catch (error) { $('musicError').textContent = error.message; }
  });
  async function playLocalTrack(trackId) {
    const local = localAudioFiles.get(trackId);
    if (!local) throw new Error('This file is not loaded on the host device. The host must select it again after reconnecting.');
    if (activeMusicProvider === 'spotify' && spotifyAuth) await spotifyRequest('/me/player/pause', 'PUT');
    activeMusicProvider = 'local_device';
    showSpotifyConnected();
    const player = $('hostAudio');
    if (currentLocalTrackId !== trackId) {
      if (currentLocalTrackId) localTrackHistory.push(currentLocalTrackId);
      player.src = local.url; currentLocalTrackId = trackId;
    }
    await player.play();
    await reportLocalPlayback('Playing');
  }
  async function reportLocalPlayback(state) {
    if (activeMusicProvider !== 'local_device' || !ride || ride.host_id !== guest.guest_id || !ride.music_enabled) return;
    const local = localAudioFiles.get(currentLocalTrackId);
    try { await api(`/api/rides/${ride.id}/music/playback`, request('POST', { provider: 'local_device', state, current_track: local ? { provider_id: currentLocalTrackId, title: local.title, artist: local.artist, album: null, artwork_url: null } : null, position_ms: Math.round($('hostAudio').currentTime * 1000) })); }
    catch (error) { $('musicError').textContent = `Playback status not shared: ${error.message}`; }
  }
  async function handleLocalMusicCommand(command) {
    const player = $('hostAudio');
    if (command === 'Pause') { player.pause(); return; }
    if (command === 'Play') { if (!currentLocalTrackId) throw new Error('Host: select a local track and start playback once first.'); await player.play(); return; }
    if (command === 'SeekTo') return;
    const queue = await api(`/api/rides/${ride.id}/music/queue`);
    const entries = queue.entries.filter((entry) => entry.track && localAudioFiles.has(entry.track.provider_id));
    if (command === 'Previous') {
      if (localTrackHistory.length) { await playLocalTrack(localTrackHistory.pop()); return; }
      if (currentLocalTrackId) { player.currentTime = 0; await player.play(); return; }
      throw new Error('There is no previous local track yet.');
    }
    const next = entries.find((entry) => entry.track.provider_id !== currentLocalTrackId) || entries[0];
    if (!next) throw new Error('No queued track is loaded on the host device. Ask the host to select its audio files again.');
    await playLocalTrack(next.track.provider_id);
    await api(`/api/rides/${ride.id}/music/queue/${next.id}`, { method: 'DELETE' });
    await refreshMusic();
  }
  async function handleSpotifyMusicCommand(command) {
    if (!spotifyAuth) throw new Error('The host needs to connect Spotify first.');
    activeMusicProvider = 'spotify';
    showSpotifyConnected();
    if (!$('hostAudio').paused) $('hostAudio').pause();
    if (command === 'Pause') await spotifyRequest('/me/player/pause', 'PUT');
    else if (command === 'Play') await spotifyRequest('/me/player/play', 'PUT');
    else if (command === 'Previous') await spotifyRequest('/me/player/previous', 'POST');
    else if (command === 'Next') {
      const queue = await api(`/api/rides/${ride.id}/music/queue`);
      const queuedTrack = queue.entries.find((entry) => entry.provider === 'spotify' || entry.track.provider_id.startsWith('spotify:track:'));
      if (queuedTrack) {
        await spotifyRequest('/me/player/play', 'PUT', { uris: [queuedTrack.track.provider_id] });
        await api(`/api/rides/${ride.id}/music/queue/${queuedTrack.id}`, { method: 'DELETE' });
      } else await spotifyRequest('/me/player/next', 'POST');
    } else throw new Error('Spotify does not support this playback command.');
    await reportSpotifyPlayback();
  }
  function dispatchHostMusicCommand(command) {
    const action = hostCommandChain.then(() => activeMusicProvider === 'spotify' && spotifyAuth ? handleSpotifyMusicCommand(command) : handleLocalMusicCommand(command));
    hostCommandChain = action.catch(() => {});
    return action;
  }
  async function refreshMusic() {
    if (!ride) return;
    try {
      const queue = await api(`/api/rides/${ride.id}/music/queue`);
      const catalog = await api(`/api/rides/${ride.id}/music/local-catalog`);
      const canControl = mayControlMusic();
      $('localCatalog').innerHTML = catalog.tracks.length ? catalog.tracks.map((track) => `<div class="member"><div class="member-text"><strong>${esc(track.title)}</strong><small>${esc(track.artist)} · local to host</small></div><button class="text-button" data-add-track="${esc(track.provider_id)}" type="button" ${canControl ? '' : 'disabled'}>Add</button></div>`).join('') : '<p class="fine-print">The host has not shared a local track catalog.</p>';
      document.querySelectorAll('[data-add-track]').forEach((button) => button.addEventListener('click', async () => {
        const track = catalog.tracks.find((item) => item.provider_id === button.dataset.addTrack);
        try { await api(`/api/rides/${ride.id}/music/queue`, request('POST', { provider: 'local_device', track })); await refreshMusic(); setNotice('Added to the shared queue.', true); }
        catch (error) { $('musicError').textContent = error.message; }
      }));
      $('queueList').innerHTML = queue.entries.length ? queue.entries.map((entry) => { const spotifyUrl = spotifyTrackUrl(entry.track.provider_id); const canRemove = canControl && (ride.host_id === guest.guest_id || entry.requested_by === guest.guest_id); return `<div class="member"><div class="member-text"><strong>${esc(entry.track.title)}</strong><small>${esc(entry.track.artist)} · requested by ${esc(entry.requester_name)} · ${entry.votes} votes</small>${spotifyUrl ? `<a class="spotify-track-link" href="${esc(spotifyUrl)}" target="_blank" rel="noreferrer">Spotify ↗</a>` : ''}</div><div class="member-actions"><button class="text-button" data-vote="${entry.id}" type="button" ${canControl ? '' : 'disabled'}>Vote ↑</button>${canRemove ? `<button class="text-button" data-remove-queue="${entry.id}" type="button">Remove</button>` : ''}</div></div>`; }).join('') : '<p class="fine-print">Queue is empty. Add a track from the host catalog.</p>';
      document.querySelectorAll('[data-vote]').forEach((button) => button.addEventListener('click', async () => {
        try { await api(`/api/rides/${ride.id}/music/vote`, request('POST', { entry_id: button.dataset.vote })); await refreshMusic(); }
        catch (error) { $('musicError').textContent = error.message; }
      }));
      document.querySelectorAll('[data-remove-queue]').forEach((button) => button.addEventListener('click', async () => {
        button.disabled = true;
        try { await api(`/api/rides/${ride.id}/music/queue/${button.dataset.removeQueue}`, { method: 'DELETE' }); await refreshMusic(); }
        catch (error) { button.disabled = false; $('musicError').textContent = error.message; }
      }));
      try {
        const playback = await api(`/api/rides/${ride.id}/music/playback`);
        const art = playback.current_track?.artwork_url;
        const spotifyUrl = playback.provider === 'spotify' ? spotifyTrackUrl(playback.current_track?.provider_id) : null;
        const image = art && spotifyUrl && /^https:\/\//i.test(art) ? `<a class="record-art-link" href="${esc(spotifyUrl)}" target="_blank" rel="noreferrer" aria-label="Open this track in Spotify"><img class="record-art record-art-image" src="${esc(art)}" alt=""></a>` : '<span class="record-art" aria-hidden="true">♪</span>';
        const spotifyAttribution = spotifyUrl ? `<a class="spotify-track-link" href="${esc(spotifyUrl)}" target="_blank" rel="noreferrer">Open in Spotify ↗</a>` : '';
        $('playbackCard').innerHTML = `${image}<div><strong>${esc(playback.current_track?.title || 'No track title')}</strong><small>${esc(playback.current_track?.artist || playback.provider)} · ${esc(playback.state)}</small>${spotifyAttribution}</div>`;
      } catch { $('playbackCard').innerHTML = '<span class="record-art" aria-hidden="true">♪</span><div><strong>No playback reported</strong><small>The host adapter has not reported a track.</small></div>'; }
    } catch (error) { $('queueList').innerHTML = `<p class="inline-error">${esc(error.message)}</p>`; }
  }
  $('refreshQueue').addEventListener('click', refreshMusic);

  async function loadPublicRides() {
    $('publicRides').innerHTML = '<div class="empty-card"><strong>Finding public rides…</strong><p>Only rides their host chose to list appear here.</p></div>';
    try {
      const rides = await api('/api/rides/public');
      $('publicRides').innerHTML = rides.length ? rides.map((item) => `<article class="public-ride"><div class="public-ride-top"><strong>${esc(item.name)}</strong><span class="section-index">${item.participants}/${item.capacity}</span></div><p>${esc(item.description || 'No ride description yet.')}</p><small>Hosted by ${esc(item.host_name)} · ${item.available_slots} spots open</small><button class="button button-light" type="button" data-public-join="${item.id}" ${item.available_slots < 1 ? 'disabled' : ''}>${item.available_slots < 1 ? 'Full' : 'Join ride'}</button></article>`).join('') : '<div class="empty-card"><strong>No public rides yet</strong><p>When a host lists a ride, it will appear here. Private invites remain code-only.</p></div>';
      document.querySelectorAll('[data-public-join]').forEach((button) => button.addEventListener('click', async () => {
        button.disabled = true; button.textContent = 'Joining…';
        try { ride = await api(`/api/rides/${button.dataset.publicJoin}/participants`, request('POST')); enterRide(); }
        catch (error) { button.disabled = false; button.textContent = 'Join ride'; setNotice(error.message); }
      }));
    } catch (error) { $('publicRides').innerHTML = `<div class="empty-card"><strong>Explore is offline</strong><p>${esc(error.message)}</p></div>`; }
  }
  $('profileForm').addEventListener('submit', async (event) => {
    event.preventDefault(); $('profileError').textContent = '';
    try {
      const result = await api('/api/guest/profile', request('POST', { display_name: $('profileNameInput').value.trim() }));
      guest.display_name = result.display_name; localStorage.setItem('rideGuest', JSON.stringify(guest)); showApp(); setNotice('Display name saved.', true);
    } catch (error) { $('profileError').textContent = error.message; }
  });
  $('revokeSession').addEventListener('click', async () => {
    try { await api('/api/guest/session', { method: 'DELETE' }); }
    catch (error) { setNotice(`Could not revoke the server session: ${error.message}`); return; }
    stopLocation(); stopRideEvents(); clearInterval(refreshTimer); localStorage.removeItem('rideId'); localStorage.removeItem('rideGuest'); guest = null; ride = null; showApp(); setNotice('Guest session ended on this device.', true);
  });

  async function init() {
    try { await finishSpotifyCallback(); }
    catch (error) { setNotice(error.message); }
    showSpotifyConnected();
    try { await api('/health', { headers: {} }); setNotice('RideVoice service connected.', true); }
    catch (error) { setNotice(error.message); }
    showApp();
    const invite = new URLSearchParams(location.search).get('invite');
    if (guest && invite) $('inviteCode').value = invite.match(/.{1,4}/g)?.join('-') || invite;
    if (guest) {
      const rideId = new URLSearchParams(location.search).get('ride') || localStorage.getItem('rideId');
      if (rideId) {
        try { ride = await api(`/api/rides/${rideId}`); renderRide(); navigate('active'); startPolling(); startSpotifyPolling(); }
        catch (error) { localStorage.removeItem('rideId'); setNotice(`Could not restore ride: ${error.message}`); }
      }
    } else {
      $('guestName').focus({ preventScroll: true });
    }
  }
  init();
})();

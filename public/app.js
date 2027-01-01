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
    busy = true; setBusy(button, true, 'Creating your ride…');
    try {
      ride = await api('/api/rides', request('POST', {
        name: $('rideName').value.trim(),
        description: $('rideDescription').value.trim(),
        max_participants: Number($('capacity').value),
        max_separation_meters: Number($('range').value),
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
          if (event.type === 'music_command' && ride.host_id === guest.guest_id) await handleLocalMusicCommand(event.data.command);
        } catch (error) { if (error instanceof SyntaxError) setNotice('Received an unreadable ride update.'); }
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
    const endpoint = end ? `/api/rides/${ride.id}/end` : `/api/rides/${ride.id}/leave`;
    try {
      await api(endpoint, request('POST'));
      stopLocation(); stopRideEvents(); clearInterval(refreshTimer); ride = null;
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

  function formatDistance(meters) { return meters < 1000 ? `${Math.round(meters)} m` : `${(meters / 1000).toFixed(1)} km`; }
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
    const withLocation = members.filter((member) => member.location_sharing && member.last_location);
    $('mapTitle').textContent = withLocation.length ? `${withLocation.length} rider location${withLocation.length === 1 ? '' : 's'} shared` : 'Map provider not configured';
    $('rangeSummary').textContent = withLocation.length ? 'Distances are straight-line estimates, not road distances. Accuracy and update time are shown below.' : 'This screen has no map tiles connected yet. Shared GPS is listed with age and accuracy below; no location is fabricated.';
    const hostFix = host?.last_location;
    $('riderList').innerHTML = members.map((member) => {
      const fix = member.last_location;
      const age = fix ? Math.max(0, Math.floor((Date.now() - Date.parse(fix.recorded_at)) / 1000)) : null;
      const fromHost = fix && hostFix ? `${formatDistance(distance(hostFix, fix))} from host` : 'Location unavailable';
      const locationLabel = member.location_sharing && fix ? `${fromHost} · ${age < 90 ? `${age}s ago` : `stale ${Math.floor(age / 60)}m`} · ±${Math.round(fix.accuracy_meters)}m` : 'Location off';
      const actions = isHost && member.id !== guest.guest_id ? `<div class="member-actions"><button data-permission="${member.id}" data-allowed="${!member.music_control_allowed}" type="button">${member.music_control_allowed ? 'Revoke music' : 'Allow music'}</button><button data-transfer="${member.id}" type="button">Make host</button><button data-remove="${member.id}" type="button">Remove</button></div>` : '';
      return `<div class="member"><div class="member-main"><span class="member-avatar">${esc(initials(member.display_name))}</span><div class="member-text"><strong>${esc(member.display_name)}${member.role === 'Host' ? ' · Host' : ''}</strong><small>${member.connected ? 'Online' : 'Offline'} · ${esc(locationLabel)}</small></div></div>${actions}</div>`;
    }).join('') || '<p class="fine-print">No riders have joined yet.</p>';
    document.querySelectorAll('[data-permission]').forEach((button) => button.addEventListener('click', async () => {
      try { await api(`/api/rides/${ride.id}/music/permissions/${button.dataset.permission}`, request('POST', { allowed: button.dataset.allowed === 'true' })); ride = await api(`/api/rides/${ride.id}`); renderRide(); }
      catch (error) { setNotice(error.message); }
    }));
    document.querySelectorAll('[data-remove]').forEach((button) => button.addEventListener('click', async () => {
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
    try {
      await api(`/api/rides/${ride.id}/location`, request('POST', { enabled, fix: null }));
      if (!enabled) { stopLocation(); ride = await api(`/api/rides/${ride.id}`); renderRide(); return; }
      if (!navigator.geolocation) throw new Error('Location is not supported by this browser.');
      locationWatch = navigator.geolocation.watchPosition(async (position) => {
        if (!ride || !$('shareLocation').checked) return;
        try {
          await api(`/api/rides/${ride.id}/location`, request('POST', { enabled: true, fix: { latitude: position.coords.latitude, longitude: position.coords.longitude, accuracy_meters: position.coords.accuracy, recorded_at: new Date(position.timestamp).toISOString() } }));
        } catch (error) { setNotice(`Location update paused: ${error.message}`); }
      }, (error) => { $('shareLocation').checked = false; setNotice(`Location unavailable: ${error.message}`); }, { enableHighAccuracy: false, maximumAge: 10_000, timeout: 20_000 });
    } catch (error) { $('shareLocation').checked = false; setNotice(error.message); }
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
      if (ride.host_id === guest.guest_id) await handleLocalMusicCommand(button.dataset.command);
      else await api(`/api/rides/${ride.id}/music/command`, request('POST', { command_id: crypto.randomUUID(), command: button.dataset.command }));
      setNotice(ride.host_id === guest.guest_id ? 'Local playback command applied.' : 'Command sent to the host device.', true);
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
  $('hostAudio').addEventListener('ended', () => { void handleLocalMusicCommand('Next').catch((error) => { $('musicError').textContent = error.message; }); });
  $('hostAudio').addEventListener('play', () => { void reportLocalPlayback('Playing'); });
  $('hostAudio').addEventListener('pause', () => { if ($('hostAudio').src) void reportLocalPlayback('Paused'); });
  async function playLocalTrack(trackId) {
    const local = localAudioFiles.get(trackId);
    if (!local) throw new Error('This file is not loaded on the host device. The host must select it again after reconnecting.');
    const player = $('hostAudio');
    if (currentLocalTrackId !== trackId) {
      if (currentLocalTrackId) localTrackHistory.push(currentLocalTrackId);
      player.src = local.url; currentLocalTrackId = trackId;
    }
    await player.play();
    await reportLocalPlayback('Playing');
  }
  async function reportLocalPlayback(state) {
    if (!ride || ride.host_id !== guest.guest_id || !ride.music_enabled) return;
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
    if (command === 'Previous' && localTrackHistory.length) { await playLocalTrack(localTrackHistory.pop()); return; }
    const next = entries.find((entry) => entry.track.provider_id !== currentLocalTrackId) || entries[0];
    if (!next) throw new Error('No queued track is loaded on the host device. Ask the host to select its audio files again.');
    await playLocalTrack(next.track.provider_id);
    await api(`/api/rides/${ride.id}/music/queue/${next.id}`, { method: 'DELETE' });
    await refreshMusic();
  }
  async function refreshMusic() {
    if (!ride) return;
    try {
      const queue = await api(`/api/rides/${ride.id}/music/queue`);
      const catalog = await api(`/api/rides/${ride.id}/music/local-catalog`);
      $('localCatalog').innerHTML = catalog.tracks.length ? catalog.tracks.map((track) => `<div class="member"><div class="member-text"><strong>${esc(track.title)}</strong><small>${esc(track.artist)} · local to host</small></div><button class="text-button" data-add-track="${esc(track.provider_id)}" type="button">Add</button></div>`).join('') : '<p class="fine-print">The host has not shared a local track catalog.</p>';
      document.querySelectorAll('[data-add-track]').forEach((button) => button.addEventListener('click', async () => {
        const track = catalog.tracks.find((item) => item.provider_id === button.dataset.addTrack);
        try { await api(`/api/rides/${ride.id}/music/queue`, request('POST', { provider: 'local_device', track })); await refreshMusic(); setNotice('Added to the shared queue.', true); }
        catch (error) { $('musicError').textContent = error.message; }
      }));
      $('queueList').innerHTML = queue.entries.length ? queue.entries.map((entry) => `<div class="member"><div class="member-text"><strong>${esc(entry.track.title)}</strong><small>${esc(entry.track.artist)} · requested by ${esc(entry.requester_name)} · ${entry.votes} votes</small></div><button class="text-button" data-vote="${entry.id}" type="button">Vote ↑</button></div>`).join('') : '<p class="fine-print">Queue is empty. Add a track from the host catalog.</p>';
      document.querySelectorAll('[data-vote]').forEach((button) => button.addEventListener('click', async () => {
        try { await api(`/api/rides/${ride.id}/music/vote`, request('POST', { entry_id: button.dataset.vote })); await refreshMusic(); }
        catch (error) { $('musicError').textContent = error.message; }
      }));
      try {
        const playback = await api(`/api/rides/${ride.id}/music/playback`);
        $('playbackCard').innerHTML = `<span class="record-art" aria-hidden="true">♪</span><div><strong>${esc(playback.current_track?.title || 'No track title')}</strong><small>${esc(playback.current_track?.artist || playback.provider)} · ${esc(playback.state)}</small></div>`;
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
    try { await api('/health', { headers: {} }); setNotice('RideVoice service connected.', true); }
    catch (error) { setNotice(error.message); }
    showApp();
    const invite = new URLSearchParams(location.search).get('invite');
    if (guest && invite) $('inviteCode').value = invite.match(/.{1,4}/g)?.join('-') || invite;
    if (guest) {
      const rideId = new URLSearchParams(location.search).get('ride') || localStorage.getItem('rideId');
      if (rideId) {
        try { ride = await api(`/api/rides/${rideId}`); renderRide(); navigate('active'); startPolling(); }
        catch (error) { localStorage.removeItem('rideId'); setNotice(`Could not restore ride: ${error.message}`); }
      }
    } else {
      $('guestName').focus({ preventScroll: true });
    }
  }
  init();
})();

# Architecture and API

## Components

```text
Browser UI (HTML/CSS/JS) ── HTTP + WebSocket ── Rust Axum API ── SQLx ── PostgreSQL
        │
        └── Node HTTP + SSE/WebRTC signaling for the existing two-phone voice prototype

Android/Kotlin and iOS/Swift BLE voice prototypes remain separate clients.
```

The web UI uses the Rust API for group rides. Node continues serving static files and relaying signaling for the existing voice prototype. The API owns ride state and checks permissions; browser UI state is not trusted for authorization.

## Guest sessions

`POST /api/guest/session` accepts a display name. The server creates a random guest UUID and a signed session token; the database stores the session ID, expiry, and revocation state. The browser keeps the token in device-local storage and sends it only in the `Authorization: Bearer` header. Tokens last 30 days. `POST /api/guest/profile` changes the display name. `DELETE /api/guest/session` revokes the current session.

## Ride flow

- `POST /api/rides` creates a ride and makes the guest host. Capacity is 2–50.
- `POST /api/rides/join` joins by the 16-character invite code. Codes have 64 bits of random entropy and expire after seven days. Attempts are limited to 10 per minute per guest session.
- `GET /api/rides/public` returns only rides hosts explicitly listed. The response does not contain invite codes or participant locations.
- `GET /api/rides/{ride_id}` returns current group state to active participants.
- `POST /api/rides/{ride_id}/participants` joins a public ride by ID.
- Participants can leave; hosts can remove a rider, transfer host control, or end the ride.

Ride joins lock the ride row in a database transaction before checking capacity, preventing concurrent joins from exceeding the configured maximum.

## Location and music

Location sharing uses `POST /api/rides/{ride_id}/location` with explicit consent and a timestamped GPS fix. Distances are straight-line estimates. The browser currently presents rider locations and freshness but has no map-tile provider.

Ride hosts can choose a 500 m, 1 km, 2 km, or custom 100 m–20 km separation threshold. Range warnings only appear when both the host and rider have fresh, opted-in fixes, and reported GPS accuracy is included in the warning decision. Locations are removed when a rider leaves, is removed, re-joins, or the ride ends. Migration `0005_allow_imprecise_gps_fixes.sql` accepts lower-quality fixes up to 5 km accuracy so GPS lock can be reported without falsely rejecting the rider; such fixes are too imprecise to trigger a confident out-of-range warning.

Music queue, votes, permissions, commands, and playback reports are persisted. Commands are delivered over ride WebSockets. The host can publish metadata for up to 100 audio files selected in that browser; audio bytes stay on the host device. Riders may queue only catalog entries. The host browser handles local play, pause, next, and previous commands. Browser autoplay rules can reject a remote play request, and screen-lock/background playback is not guaranteed.

Spotify uses the host browser's Authorization Code with PKCE flow. The public Client ID and exact redirect URI come from web-server environment variables; no client secret is used. Access and refresh tokens stay in host-browser memory and are not stored in PostgreSQL. The host reconnects after reloading the page. Riders add Spotify track URIs to the server queue; the authorized host browser sends official playback requests to Spotify, while the server stores metadata and playback snapshots only. Spotify audio remains on the host's active Spotify device. Spotify Premium is required for playback controls. The RideVoice page must remain active to process remote commands; native background playback/control still needs Android and iOS integration. Registration steps and Spotify policy limitations are documented in the README.

## WebSocket

`/api/rides/{ride_id}/events` requires a valid guest session and an allowed web origin. Native HTTP clients use a bearer header; browser WebSocket clients send the token through a `ridevoice-auth.<token>` subprotocol header rather than a URL parameter. Events have IDs and timestamps. The web screen reconnects with backoff and keeps periodic HTTP refresh as a fallback. This initial service uses an in-process Tokio broadcast channel; it does not guarantee replay after process restarts or coordinate multiple API instances.

## Migrations

SQLx applies numbered migrations on startup. Migration `0003_guest_sessions.sql` keeps existing user and ride rows, makes email/password fields optional for old records, adds guest sessions and invite codes, and defaults existing rides to private. Migration `0004_local_music_catalog.sql` stores metadata for host-selected local audio. Existing email/password credentials are not accepted by the guest-only API.

Do not edit an applied migration. Add a new numbered migration for later schema changes.

# Group Ride Feature Plan

## Rust-first migration decision

This is an incremental migration. Do not replace the current app in one cutover.

### Target architecture

- **Backend:** A Rust workspace with an Axum service, Tokio runtime, SQLx, PostgreSQL, Serde, tracing, and generated OpenAPI. WebSockets carry authoritative ride events and reconnect snapshots.
- **Shared domain:** Rust types and business rules for rides, membership, capacities, locations, range alerts, music commands, and queue state. Keep database access and transport handlers separate from these rules.
- **Web UI:** Evaluate Dioxus 0.7 for a gradual web client migration. Dioxus documents Axum fullstack integration, WebSockets, and mobile targets. Preserve the existing visual identity and port one active-ride section at a time.
- **Mobile integrations:** Keep platform-specific Swift and Kotlin code for permissions, background location/audio, and Bluetooth. Use a thin native bridge to call shared Rust domain code where that is practical. Dioxus uses a WebView for its mobile rendering path, so native background services still require platform integration.
- **Persistence:** PostgreSQL stores users, groups, ride sessions, participants, ride configuration, and music queue/request state. Store current locations with timestamps and accuracy, and expire or prune history according to a documented retention policy.
- **Deployment:** Run a Rust web service beside the current Node service during migration. Use PostgreSQL and a shared real-time channel before enabling multiple service instances. Move traffic by feature and retain a rollback path until the Rust service has parity.

### Migration sequence

1. Add a Rust workspace and a compileable Axum health/API service alongside Node. Keep the current browser and installed Android app usable.
2. Add PostgreSQL configuration and SQLx migrations. Define typed models and transaction-backed ride creation/join/leave/capacity behavior.
3. Add WebSocket event contracts and reconnect snapshots. Move group participant state to Rust and verify simultaneous joins against PostgreSQL.
4. Add opt-in location updates, accuracy-aware Haversine calculations, stale status, host separation configuration, and a mobile map.
5. Add the Rust music provider trait and host playback adapter. Implement the shared queue and commands only through providers that support the requested operations.
6. Port the web active-ride UI to Dioxus incrementally. Preserve the current client until each flow has feature parity.
7. Add native GPS/background and music-control bridges, then test on physical iPhone and Android devices.
8. Cut traffic over only after migration, reconnect, permission, and device tests pass.

### Current worktree constraint

The checked-out workspace is not a Git repository, and Rust tooling is not installed. The supplied GitHub project was previously confirmed empty at the time of its first commit, but this workspace does not include that checkout. Rust implementation therefore needs a Rust toolchain and a version-controlled project checkout. The existing Android build tools under `.build-tools` are local test dependencies and should remain ignored.

## Audit findings

- The browser project is a Node.js HTTP server and vanilla JavaScript page.
- `server.js` stores rooms in a process-local `Map`. Rooms disappear when the process restarts.
- A room accepts at most two peers. It has no durable participant records, account system, ride state, GPS model, or music state.
- The browser voice connection uses server-sent events for signaling and a direct WebRTC connection between the two phones.
- The Android and iOS directories contain a separate, early BLE voice prototype. They do not use the browser server and do not support groups or shared state.
- There is no database schema or migration framework.
- The currently deployed Render configuration runs a single Node service. The current server has no authentication or application authorization layer.

## Proposed architecture

1. Keep the existing web prototype and its voice signaling available.
2. Add explicit ride, member, location, and music provider modules to the Node service.
3. Replace per-process-only room state with a shared store before promising durable counts, reconnect recovery, or multi-instance deployment. A small initial version can use SQLite on a persistent disk, with a migration file. A later multi-instance version should use a shared database and a real-time message bus.
4. Give each ride a host and short-lived member sessions. Enforce capacity, participant removal, location publishing, and music permissions on the server.
5. Keep location updates opt-in, timestamped, rate-limited, and described as straight-line estimates. Show stale timestamps and unavailable states. Use a host-configured separation threshold with GPS-accuracy tolerance.
6. Model music behind a provider interface. Remote members send commands to the host's provider session. The host's device remains the playback device. The server serializes commands and tracks queue, requester, votes, and current playback state.
7. Start with a local host-selected audio queue as a provider where browser playback permits it. Add licensed service providers only after the host completes that provider's authorization.

## Music integration constraints

- Spotify's Web Playback SDK creates a player in the host's browser and requires Spotify Premium. Spotify also supports control of Spotify Connect devices with the required playback scope. Browser playback can be affected by mobile autoplay restrictions. See [Spotify Web Playback SDK](https://developer.spotify.com/documentation/web-playback-sdk) and [Spotify transfer playback](https://developer.spotify.com/documentation/web-api/reference/transfer-a-users-playback).
- Apple Music's MusicKit supports playback from apps and websites after the user authorizes access. Playback and catalog access depend on user authorization and, for catalog playback, an active subscription. See [Apple MusicKit](https://developer.apple.com/musickit/).
- No service can be assumed to play unrestricted music in the background on the host without that service's supported SDK, user authorization, and applicable subscription.

## Implementation order

1. Define ride and participant lifecycle, host-owned capacity, join/full/leave behavior, and host removal controls.
2. Add durable ride state and server-authorized real-time updates. Test simultaneous joins and reconnects.
3. Add opt-in location reporting, a mobile map, straight-line distance calculations, stale/unavailable states, and separation warnings.
4. Add the provider interface and host-local playback provider, then synchronize current track, queue, votes, and serialized controls.
5. Add Spotify and Apple Music providers only after their sign-in flows, keys, product capabilities, and target platform behavior are configured.
6. Extend native Android and iOS clients after the web data contract is stable.

## Decisions needed before full production use

- A durable database and shared real-time service are needed for production reliability. The current single-process Render setup cannot preserve room state through restarts.
- Music source priority, provider-account ownership, and whether riders can switch between Spotify, Apple Music, and host-selected local tracks need product decisions.
- Map tiles and routing are separate from GPS distance. Initial range indicators should use straight-line distance only.
- Native Apple Music and Spotify integrations need service credentials and device testing. They cannot be verified from the existing repository alone.

## Progress update

- The Rust workspace now has an Axum service with account registration/login, Argon2 password hashes, JWT bearer authentication, PostgreSQL connection pooling, and startup migrations.
- Ride creation, join, leave, host removal, and ride ending use PostgreSQL-backed state. Join locks the ride row in a transaction before checking capacity.
- Location consent and validated, timestamped location writes are persisted. Per-ride WebSockets publish participant and location events.
- Domain and auth unit tests pass. API smoke tests passed against the earlier in-memory slice. PostgreSQL integration tests remain pending because no PostgreSQL instance is configured.
- Added shared music queue, votes, host permissions, host playback state, and idempotent playback command records. Remote commands are delivered to the host over the ride WebSocket.
- Music provider adapters remain unimplemented. Commands are accepted/delivered, but there is no Spotify, Apple Music, or YouTube Music integration, and the API must not report provider playback success before a host adapter confirms it.
- Remaining backend work includes durable WebSocket event recovery, account verification and rate limits, database-backed authorization tests, provider adapters, OpenAPI, and production deployment configuration.

# Ride Voice

For the experimental native offline Bluetooth version, see [native/README.md](native/README.md). The browser prototype below remains available for online testing.

## Rust workspace

The incremental Rust workspace lives at the repository root. `ride-domain` contains shared capacity, location, range, and music queue rules. `ride-server` exposes an initial ride API, per-ride WebSocket events, and `GET /health`. The Node browser prototype remains active while the Rust service is built out.

The Rust Axum service uses PostgreSQL and SQLx migrations for account and ride data. Copy `.env.example` to `.env`, set a private PostgreSQL connection string and a random JWT secret of at least 32 bytes, then run with those environment variables loaded. The service applies pending migrations at startup.

The Rust API is a development foundation, not production-ready. It currently has password registration/login, bearer-token authorization, transactional ride capacity, member leave/removal, location consent and updates, and per-ride WebSocket events. Rate limiting, token refresh/revocation, durable cross-instance event delivery, a full OpenAPI document, live map UI, music endpoints/provider adapters, and native client integration still need implementation and end-to-end tests against PostgreSQL.

The music API now stores a shared queue, votes, permissions, command IDs, and host playback reports. Playback commands are sent to the ride WebSocket for the host device to handle. There is no Spotify, Apple Music, or YouTube Music adapter in this build, so a command is only accepted and delivered to a connected host client. The API does not claim the host's music app actually changed state. Provider controls must be implemented through each provider's supported SDK and authorization flow.

Initial Rust endpoints use bearer tokens returned from `POST /api/auth/register` and `POST /api/auth/login`. Ride routes are `POST /api/rides`, `GET /api/rides/{ride_id}`, `POST /api/rides/{ride_id}/participants`, `POST /api/rides/{ride_id}/leave`, `DELETE /api/rides/{ride_id}/participants/{participant_id}`, and `POST /api/rides/{ride_id}/end`. Location consent/update uses `POST /api/rides/{ride_id}/location`. Music routes are `POST /api/rides/{ride_id}/music/settings`, `POST /api/rides/{ride_id}/music/permissions/{participant_id}`, `GET/POST /api/rides/{ride_id}/music/queue`, `DELETE /api/rides/{ride_id}/music/queue/{entry_id}`, `POST /api/rides/{ride_id}/music/vote`, `POST /api/rides/{ride_id}/music/command`, and `GET/POST /api/rides/{ride_id}/music/playback`. WebSocket events are at `/api/rides/{ride_id}/events` and require the bearer token in the upgrade request's Authorization header.

To format and test the Rust workspace, run `cargo fmt --all` and `cargo test --workspace`. On Windows, Rust's MSVC target also needs the Microsoft C++ build tools.

A browser prototype for rider-to-passenger voice chat. Each person uses a phone. The rider can pair a Bluetooth helmet headset directly with their phone. The passenger can use a headset with a microphone or the phone's audio.

## Run locally

Install Node.js 20 or later, then run `npm start` in this folder. Open http://localhost:3000 on the computer. Allow microphone access and create a ride. A second browser tab can join using the six-character code. Use headphones to avoid feedback.

## Test with phones

Both phones must open the same server URL. Mobile browsers require a trusted HTTPS origin for microphone access. Plain HTTP on a computer's LAN address will not work for microphone access. Deploy the Node application to an HTTPS hosting service to try it on phones. The prototype's voice connection uses local network candidates only, so keep both phones on the same local Wi-Fi network. Some networks may prevent direct device-to-device audio.

Pair the helmet with the rider's phone before opening the page. Create a ride on one phone and join with the code on the other. Check two-way audio, mute and leave while stationary. Browser audio routing depends on the phone and headset. This prototype does not guarantee Bluetooth microphone selection or background operation with the screen locked.

## Scope

This first version uses a shared server for connection setup and WebRTC for voice. It is a foreground browser experiment, not a native offline mobile app. It does not implement automatic reconnection, a native audio device picker, or KTM dashboard integration. A production mobile version would need dedicated testing on Android and iPhone, including mixed pairs, Bluetooth call audio and locked-screen operation.

## Shared phone testing on Render

This folder includes a `render.yaml` deployment definition. Render provides a public HTTPS address for a web service.

1. Put these project files in a Git repository you control.
2. In Render, create a Blueprint from that repository, or create a Web Service using the Node runtime.
3. For a Web Service, set the build command to `npm install` and the start command to `npm start`. Choose the free plan if available.
4. After deployment, open the service's HTTPS address on both phones connected to the same Wi-Fi.
5. Create a ride, enable the microphone, and wait for the room connection. On the second phone, enter the code and allow microphone access.

The service is public once deployed. Use it for short tests and avoid sensitive conversations. Voice is intended to travel directly between devices on the local network. Network restrictions may prevent this. Free hosting can take time to wake up after inactivity.

Render documentation: https://render.com/docs/web-services

# RideVoice implementation plan

## Phase 1 — audit and compatibility

- Keep Node's existing two-phone browser voice signaling available at `/voice.html`.
- Keep the Android and iOS BLE voice prototypes unchanged.
- Keep Rust as the authoritative group ride service and PostgreSQL as the durable store.
- Keep the current web stack while guest and ride API behavior reaches parity; evaluate Dioxus after that contract stabilizes.

## Phase 2 — account-free guest and invite flow

- Replace email/password endpoints with random guest sessions, editable display names, server expiry, and session revocation.
- Add high-entropy invitation codes, attempt throttling, invitation links, public/private ride visibility, and host transfer.
- Preserve existing database rows through additive migrations; do not expose prior email/password authentication in the guest API.

## Phase 3 — web design and feature integration

- Introduce the RideVoice visual tokens and mobile-first five-item navigation.
- Integrate guest onboarding, home, create, Explore, active ride, and profile with real API responses.
- Keep map markers, QR scanning, and playback reporting absent until real providers/platform paths exist.

## Phase 4 — open-source and self-hosting

- Add MIT source license, contributor/security/community guidance, architecture and platform docs, and dependency notes.
- Add Docker Compose for local PostgreSQL, Rust API, and Node web/voice signaling.
- Keep secrets out of Git and document secure deployment differences.

## Phase 5 — verification and later platform work

- Run Rust, Node, formatting, static frontend, migration, and service checks.
- Add PostgreSQL integration tests and real-phone verification when a local database and devices are available.
- Later work: cross-platform QR scanning, map provider, native group API integration, Dioxus evaluation with feature parity, music adapters, distributed WebSocket delivery, and production proxy/CORS/rate-limit hardening.

## Known blockers and limits

- The Rust API requires PostgreSQL and environment secrets; no local database was configured during the audit. Group creation cannot be end-to-end verified until that is available.
- The browser has no configured map-tile provider, QR camera flow, or supported host music playback adapter.
- Android and iOS currently implement offline two-phone voice only.
- The current WebSocket event bus is in-process and is not replayable across service restarts or multiple API instances.
- GitHub private vulnerability reporting may need to be enabled in repository settings.

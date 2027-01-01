# RideVoice

[![CI](https://github.com/Nameless696/Intercom-app-/actions/workflows/ci.yml/badge.svg?branch=rust-migration)](https://github.com/Nameless696/Intercom-app-/actions/workflows/ci.yml)

RideVoice is an open-source project for motorcycle crews. The web app is moving toward account-free group rides, while the existing browser voice prototype and native Bluetooth voice prototypes remain available.

> **Development status:** the guest session and ride API require PostgreSQL. The browser can load without the API, but creating or joining a group ride needs the Rust service and database running. QR image generation and web map tiles are not yet integrated. Spotify playback control requires a configured Spotify Developer Client ID, host authorization, Spotify Premium, and an active Spotify device.

## What works today

- Guest session with a locally stored display name; no email or password flow.
- Rust API sessions that expire after 30 days and can be revoked.
- Ride creation with capacity from 2 to 50, an optional public listing, music settings, and a 16-character invitation code that expires after seven days.
- Joining by invitation code or public ride listing; invite links open with the code prefilled. QR scanning uses the browser's Barcode Detection API where it is available, with manual code entry as the fallback.
- Server-checked membership, host controls, participant removal, host transfer, and database capacity enforcement.
- Opt-in GPS updates with straight-line range estimates and freshness information.
- Shared music queue, voting, permissions, Spotify playback controls, and host-selected local audio. Spotify audio stays on the host device; RideVoice does not relay it to riders. Local browser playback can pause when the screen locks.
- Existing two-phone browser WebRTC voice flow at `/voice.html` and experimental Android/iOS offline BLE voice prototypes.

The UI never invents map positions or public ride data. Public listings include ride details and participant counts only, never live coordinates.

## Screenshots

Screenshots will be added after the guest flow and active ride screens have been verified against a running database. No mock screenshots are presented as working product behavior.

## Architecture

- **Web:** responsive HTML, CSS, and JavaScript served by the small Node service. This keeps the existing browser voice signaling intact while the group screens use the Rust API.
- **API:** Rust workspace using Axum, Tokio, Serde, SQLx, and PostgreSQL. Ride rules live in `ride-domain`; database and HTTP handling live in `ride-server`.
- **Identity:** the API creates a random guest ID and signed session token. Sessions are stored server-side for expiry and revocation; the browser stores the token on the device and never puts it in a URL.
- **Database:** SQLx migrations create guest sessions, rides, participants, locations, music records, and invitation-code throttling.
- **Mobile:** Android/Kotlin and iOS/Swift contain standalone BLE voice prototypes. They are not yet group ride clients and do not use the Rust API.

## Requirements

- Node.js 20 or later.
- Rust 1.86 or later and the platform's Rust linker/build tools.
- PostgreSQL 15 or later, or Docker Compose for a local database and services.
- On Windows, the Rust MSVC target needs Microsoft C++ Build Tools.

## Run with Docker Compose

Copy `.env.example` to `.env`, change the local database password (keep it URL-safe) and JWT secret, then run:

```sh
docker compose up --build
```

Open `http://localhost:3000`. The Node web app serves the group ride UI and the existing voice prototype. The Rust API is published at `http://localhost:8080`.

`JWT_SECRET` must contain at least 32 bytes. These Compose defaults are for local development only. Use HTTPS, managed secrets, backups, and restricted origins before hosting for other people.

## Run services separately

1. Start PostgreSQL and create a database named `ridevoice`.
2. Set `DATABASE_URL`, `JWT_SECRET` (at least 32 bytes), and `RIDE_SERVER_ADDR=127.0.0.1:8080` in the shell running Rust.
3. From the repository root, run `cargo run -p ride-server`.
4. In another terminal, run `npm start`.
5. Open `http://localhost:3000`.

The API applies SQLx migrations when it starts. The web client's local API default is `http://localhost:8080`; an alternate API origin can be supplied as `?api=http://host:port`.

## Spotify host playback

RideVoice uses Spotify Authorization Code with PKCE in the host's browser and does not need a Spotify client secret. In the Spotify Developer Dashboard, create an app and register the exact redirect URI `http://127.0.0.1:3000/`. Set `SPOTIFY_CLIENT_ID` in `.env`, and set `SPOTIFY_REDIRECT_URI` to that same value. Recreate the web container after changing `.env`. Open the app at `http://127.0.0.1:3000` (not `localhost`) so OAuth returns to the same browser storage origin. Spotify Development Mode is for personal projects and currently limits an app to the owner plus five allowlisted users; the host Spotify account must be eligible and allowlisted. See [app setup](https://developer.spotify.com/documentation/web-api/concepts/apps), [user management](https://developer.spotify.com/documentation/web-api/concepts/user-management), and Spotify's [developer access update](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security).

The host taps **Connect Spotify**, authorizes playback and player-state access, then opens Spotify on the host phone and starts playback. Other riders can add a Spotify song by pasting its share link and entering its title and artist. Commands go to the host's active Spotify device, which can route audio to the paired helmet. RideVoice does not stream Spotify audio to other riders. Keep the RideVoice page open for remote commands; mobile browsers may suspend it when backgrounded or locked. Spotify tokens remain in browser memory, so the host reconnects after reloading RideVoice. Production use needs HTTPS and a matching HTTPS redirect URI. Spotify's platform rules restrict commercial streaming and non-interactive broadcasting; see [Spotify authorization](https://developer.spotify.com/documentation/web-api/concepts/authorization), [playback controls](https://developer.spotify.com/documentation/web-api/tutorials/control-playback), and [Developer Policy](https://developer.spotify.com/policy).

## Rust checks

```sh
cargo fmt --all -- --check
cargo test --workspace
```

The domain and token tests do not need PostgreSQL. API/database integration tests need a running database; see [local development](docs/LOCAL_DEVELOPMENT.md).

## Android and iOS prototypes

See [native setup and limitations](native/README.md). Android needs Android Studio, JDK 17, Android SDK 35, and a physical BLE-capable phone. iOS builds require macOS, Xcode, signing, and a physical iPhone. These prototypes are voice-only and do not yet implement guest group rides.

## Project documentation

- [Architecture and API](docs/ARCHITECTURE.md)
- [Local development and Docker](docs/LOCAL_DEVELOPMENT.md)
- [Platform status](docs/PLATFORM_STATUS.md)
- [Dependency and attribution notes](docs/DEPENDENCIES.md)
- [Contributing](CONTRIBUTING.md)
- [Security reporting](SECURITY.md)
- [Code of conduct](CODE_OF_CONDUCT.md)

## License

RideVoice source code is licensed under the MIT License. See [LICENSE](LICENSE). Third-party components remain under their own licenses; see [dependency notes](docs/DEPENDENCIES.md).

# Contributing

Thanks for helping improve RideVoice. Keep changes focused, preserve the browser voice flow and native BLE prototypes, and describe any new platform limits honestly.

## Before opening a change

1. Read [the architecture notes](docs/ARCHITECTURE.md) and [security notes](SECURITY.md).
2. Open an issue for a large feature or a database/API contract change so the migration and compatibility plan can be discussed.
3. Do not include real names, phone numbers, access tokens, precise locations, production logs, or `.env` files in a patch.

## Development

See [local development](docs/LOCAL_DEVELOPMENT.md) for Rust, Node, and PostgreSQL setup. The group API is Rust-first; keep authorization and capacity checks on the server. Do not add fake ride, location, or playback success data.

Before submitting, run:

```sh
cargo fmt --all -- --check
cargo test --workspace
npm test
node --check public/app.js
node --check server.js
```

If a change requires PostgreSQL or a phone, state which checks you ran and which device/database checks remain unverified. Add migrations for schema changes and test race-sensitive operations inside transactions.

## Pull requests

- Explain the user-visible change and why it is needed.
- Include screenshots for visual changes, captured from a working app.
- Describe API/schema changes and migration behavior.
- Call out permission, location, Bluetooth, audio-provider, or deployment implications.
- Keep third-party code and assets attributed and compatible with the project license.

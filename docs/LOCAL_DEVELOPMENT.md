# Local development

## Docker Compose

Install Docker Desktop, copy `.env.example` to `.env`, and replace the local-only `POSTGRES_PASSWORD` (use a URL-safe random value) and `JWT_SECRET` values. From the repository root:

```sh
docker compose up --build
```

The web app is at `http://localhost:3000`; the API health check is `http://localhost:8080/health`. Stop the services with Ctrl+C, or run `docker compose down`. The database volume remains after stopping; `docker compose down -v` removes it.

## Native services

1. Install PostgreSQL and create the `ridevoice` database and role, or start only the `db` Compose service.
2. Set `DATABASE_URL`, `JWT_SECRET` (32 bytes or more), and `RIDE_SERVER_ADDR=127.0.0.1:8080` in the terminal used for Rust.
3. Run `cargo run -p ride-server`. Migrations apply automatically.
4. In another terminal run `npm start`.
5. Open `http://localhost:3000`. Without the Rust API and PostgreSQL, guest onboarding, create, join, and Explore show a service error rather than pretending to succeed.

For Windows PowerShell, environment variables are set with `$env:NAME = 'value'`. Keep both service terminals open while testing. The Node server's `PORT` can be changed, for example `$env:PORT = '3001'`, when port 3000 is already in use.

## Database notes

The API uses PostgreSQL-specific SQL and SQLx. It runs all migrations on startup. Use a disposable development database for tests. Do not check in `.env`, database dumps, personal locations, or production records.

## LAN and phone testing

For browser access from another device, bind the Node and Rust services to a reachable interface, allow the ports through the local firewall, and configure the browser API URL. Browser geolocation requires a secure context; use HTTPS for non-localhost device testing. Do not publish the development CORS policy or JWT secret.

## Deployment

Use the Dockerfiles and Compose file as a self-hosting starting point. For a public deployment, terminate HTTPS at a trusted reverse proxy, set a precise allowed web origin, use managed secrets and backups, restrict database access, and replace the in-process WebSocket broadcast with shared delivery before running multiple API instances. Render's existing Node configuration only runs the voice/static service; it does not deploy the Rust API or PostgreSQL.

# Security policy

## Reporting a vulnerability

Please do not post an exploitable vulnerability, session token, or private rider data in a public issue. Use GitHub's private vulnerability reporting for this repository when available. If it is unavailable, contact a repository maintainer privately and include the affected version, impact, and a safe reproduction.

There is no guaranteed response-time commitment yet. Do not test against rides or accounts you do not own.

## Current security boundaries

- Guest IDs are not credentials. The API authorizes actions with a signed bearer session token and checks that its server-side guest session is active.
- Session tokens expire after 30 days and can be revoked. Tokens must not be placed in URLs, screenshots, logs, or issue reports.
- Ride codes are generated from 64 bits of cryptographic randomness and normalized before lookup. Failed code attempts are rate-limited per guest session.
- The API enforces host/member permissions and capacity; client-side visibility is not authorization.
- Location sharing is opt-in, tied to an active ride, timestamp-checked, and removed when sharing stops or a ride ends.
- The default development CORS policy is permissive. Production deployments must configure a restricted origin policy before serving untrusted websites.
- Do not expose the API or PostgreSQL with development secrets. Use HTTPS outside localhost.

This project is still under development. Production-grade rate limiting for guest-session creation, distributed session controls, hardened proxy handling, monitoring, and a full security review remain outstanding.

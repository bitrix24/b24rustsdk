# Handling sensitive data

- Keep webhook URLs, authorization codes, tokens, OAuth secrets and raw payloads out of logs, issues, pull requests and fixtures.
- Load portal addresses and the OAuth region from trusted configuration. Match the one-time state on callback. Store each grant separately and persist both tokens atomically. Coordinate refresh across processes in the application.
- Parse incoming callbacks, verify them before changing state and validate event data separately. Deactivate sessions when an installation is removed.
- Report suspected issues privately to the repository owner. Include a minimal example with synthetic data. If a credential was shared accidentally, revoke it at its issuer.

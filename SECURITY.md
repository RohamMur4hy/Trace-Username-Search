# Security Policy

Trace is a local-first desktop application that handles potentially sensitive
OSINT investigations and optional search-provider credentials. We welcome
responsible disclosure of security issues.

## Supported versions

| Version | Supported |
| --- | --- |
| 0.2.x | Yes |
| < 0.2 | No |

## Reporting a vulnerability

Please **do not** open a public issue for a security problem. Use GitHub's
private vulnerability reporting for this repository:

- Direct link: <https://github.com/RohamMur4hy/trace-username-search/security/advisories/new>
- Or open the repository's **Security** tab and select **Report a vulnerability**.

Include the affected version, reproduction steps, impact, and any suggested
fix or mitigation. Please avoid including real credentials, private
investigation data, or third-party personal data in reports.

We aim to acknowledge reports within 72 hours and to provide a remediation plan
as soon as the issue has been assessed. Please give us reasonable time to ship a
fix before public disclosure.

## Scope

In scope:

- The bundled Rust backend (`crates/` and `apps/desktop/server`) and its local
  HTTP/WebSocket API, including the per-launch auth token and CORS checks.
- The Electron shell (`apps/desktop/electron`), custom `trace://` protocol,
  preload bridge, IPC handlers, permission handlers, and packaging config.
- Credential storage and handling (Windows DPAPI, Linux ChaCha20-Poly1305
  key-file storage, search-provider keys).
- Report rendering (HTML/CSV/JSON) and export escaping.
- Dependency or supply-chain issues that affect the shipped application.
- Local data isolation, path traversal, command injection, or unintended
  network exposure.

Out of scope:

- Testing or attacking third-party sites that Trace probes.
- Denial-of-service tests against public sites or automated scanning beyond
  what the application already does.
- Social engineering, spam, or activity that violates a third party's terms of
  service.
- Vulnerabilities that require an already fully compromised local machine or
  account.

Please act in good faith, avoid privacy violations and data destruction, and
only test against data and accounts you own or are authorized to use.

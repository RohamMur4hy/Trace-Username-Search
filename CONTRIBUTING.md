# Contributing to Trace

Thanks for your interest in improving Trace! Trace is a local-first username
footprint scanner with a Rust backend and an Electron + React frontend.

## Ground rules

- Use Trace only for self-audits, consented investigations, research, and
  journalism. Contributions must not add login automation, CAPTCHA bypass,
  Cloudflare/anti-bot bypass, private-data access, or anything that violates a
  site's terms of service.
- Keep the application local-first. Do not add telemetry or upload scan data or
  credentials to a third-party service by default. Optional network features
  must be explicit, documented, and driven by the user.
- Never include real API keys, credentials, personal data, or private scan
  databases in issues, pull requests, tests, or fixtures. Use the test keys and
  synthetic usernames already used by the test suite.
- Be respectful and follow the [Code of Conduct](CODE_OF_CONDUCT.md). For
  security issues, follow [SECURITY.md](SECURITY.md) instead of opening a public
  issue.

## Development setup

Requirements:

- Rust stable with `rustfmt` and `clippy`, plus the MSVC Build Tools on Windows
  or a C toolchain on Linux (for example `build-essential` on Ubuntu/Debian)
- Node.js 20+ and npm
- Windows 10/11 x64 to build the NSIS installer, or Linux x86_64 with `dpkg`
  and `fakeroot` to build the AppImage and `.deb` packages

```bash
cd apps/desktop
npm install
npm run dev:electron
```

On Windows PowerShell, use `npm.cmd` if `npm.ps1` is blocked by execution
policy. `dev:electron` builds the debug Rust server (`cargo build -p trace-app`),
starts the Vite dev server on `127.0.0.1:1420`, and launches Electron against it.

## Checks before opening a pull request

Run these from the repository root unless noted:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

```bash
cd apps/desktop
npm run build
```

CI runs the same Rust checks on Windows and Ubuntu 22.04, and the frontend
type-check/build on Windows. If your change touches the UI, please also verify
both Persian (RTL) and English (LTR) layouts in dark and light themes, and check
keyboard navigation and focus behavior.

## Project guidelines

- **Architecture:** keep domain logic, networking, persistence, and reporting in
  the Rust crates. The React/TypeScript frontend is presentation-only and talks
  to the local server through the typed API (`apps/desktop/src/api.ts`).
- **Catalog changes:** `data/sites.json` is derived from WhatsMyName under
  CC BY-SA 4.0. If you add or fix sites, preserve attribution and share-alike
  terms and explain the change.
- **Probing behavior:** keep request pacing, rate-limit handling, and blocked
  detection conservative. A `found` result must be backed by evidence; prefer
  reporting `blocked` or `possible` over guessing.
- **UI style:** follow the existing design tokens in `apps/desktop/src/styles.css`
  and reuse existing primitives/components. Keep both `fa` and `en` strings in
  `apps/desktop/src/i18n.ts`.
- **Tests:** add focused tests for engine, storage, classifier, or report
  changes. Keep all test fixtures offline or backed by local mock servers.
- **Commits/PRs:** keep changes focused, explain the user-visible effect, and
  mention the checks you ran. Screenshots or short recordings are helpful for
  UI changes.

## Reporting bugs and requesting features

Use the GitHub issue templates. Include your OS, app version, steps to
reproduce, and expected vs. actual behavior. Redact usernames, URLs, tokens, and
other sensitive data from logs or screenshots before posting.

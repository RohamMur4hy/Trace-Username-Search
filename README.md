<div align="center">

# Trace

**Username search and digital footprint scanner for Windows and Linux**

[![CI](https://github.com/RohamMur4hy/trace-username-search/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/RohamMur4hy/trace-username-search/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/RohamMur4hy/trace-username-search?display_name=tag&style=flat-square)](https://github.com/RohamMur4hy/trace-username-search/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![Platform: Windows & Linux x64](https://img.shields.io/badge/platform-Windows%20%26%20Linux%20x64-0078D4?style=flat-square)](#installation)
[![Stack: Rust + Electron + React](https://img.shields.io/badge/stack-Rust%20%2B%20Electron%20%2B%20React-1f2328?style=flat-square)](#project-structure)

[**Download v0.2.1**](https://github.com/RohamMur4hy/trace-username-search/releases/tag/v0.2.1) · [Features](#features) · [Screenshots](#screenshots) · [Installation](#installation) · [How it works](#how-it-works) · [Build from source](#build-from-source) · [FAQ](#faq)

**English** · [فارسی](README.fa.md)

</div>

Trace is an open-source, **local-first username search** and **digital footprint scanner** for Windows and Linux. Enter a public username and Trace checks up to **639 public sites** for matching profiles, then can optionally search the web for mentions through Brave, Serper, Tavily, or SearXNG. Every result includes evidence, a confidence score, and a clear status — `found`, `possible`, `blocked`, `not_found`, or `error` — so a real profile is easier to distinguish from a login wall or a false positive.

The desktop app combines an **Electron** shell and a **React 19 + TypeScript** interface with a bundled **Rust** engine and local Axum server. Everything runs on `127.0.0.1`, scan history stays in local SQLite, optional search credentials are encrypted at rest (Windows DPAPI on Windows, ChaCha20-Poly1305 on Linux), and the installed app needs no Python, Node.js, or WebView2 runtime.

> **Public pages only.** Trace does not log in, use cookies, bypass CAPTCHAs or bot protection, or access private data. Use it for your own accounts, with consent, or for lawful research — and respect each site's terms of service.

<p align="center">
  <a href="docs/screenshots/landing-dark-en.png"><img src="docs/screenshots/landing-dark-en.png" width="860" alt="Trace start screen: username input, Quick, Standard and Deep scan modes, web search toggle, and radar panel"></a>
</p>

## At a glance

| Area | Details |
| --- | --- |
| **Platform** | Windows 10/11 x64 (NSIS installer, per-user) · Linux x86_64 (AppImage, `.deb`) |
| **Catalog** | 639 public sites · 56 priority sites · 17 categories (WhatsMyName-derived + curated) |
| **Scan modes** | Quick (56 priority) · Standard (639) · Deep (639 + error retries + extra web queries when enabled) |
| **Web search** | Optional: Brave, Serper, Tavily, or self-hosted SearXNG; off by default |
| **Results** | Evidence, confidence score, control-username verification, blocked detection |
| **Result statuses** | `found` · `possible` · `blocked` · `not_found` · `error` |
| **Exports** | JSON · CSV (formula-safe) · self-contained HTML report |
| **Interface** | Persian (RTL, default) and English (LTR) · dark and light themes |
| **Stack** | Rust workspace + Axum · Electron · React 19 + TypeScript + Vite + SQLite |
| **License** | MIT (code) · CC BY-SA 4.0 (site catalog) |

## Features

- **639-site public catalog** — 639 sites across 17 categories (social, coding, video, music, images, gaming, shopping, news, tech, business, finance, blog, art, health, hobby, political, misc), with 56 priority sites for quick scans. The catalog is derived from WhatsMyName plus curated entries and compiled into the binary.
- **Three scan modes** — `quick` checks the 56 priority sites, `standard` checks all 639, and `deep` checks all 639 plus retries checks that ended in `error` and spends extra query budget when web search is enabled. Web search is a separate toggle.
- **Evidence-first classification** — checks expected and missing markers, HTTP status codes, redirects, page metadata, and page text; attaches evidence, confidence, and notes to every result. A control/baseline username is probed with the same rule so match-all pages are downgraded to `possible` instead of `found`.
- **Blocked detection** — login walls, CAPTCHA/bot challenges, and JavaScript-only shells are reported as `blocked`, not as hits or misses.
- **Respectful networking** — a shared pooled HTTP/1.1 + rustls client, conservative per-host pacing and cooldowns after refusals or rate limits, no redirects followed, no cookies, bounded request bodies, and timeouts/deadlines. Scans can be cancelled at any time with partial results preserved.
- **Optional web mention search** — bring your own Brave, Serper, or Tavily API key, or point Trace at a SearXNG instance. Providers are disabled by default, configured engines are tried with fallback, and there is no HTML-scraping fallback.
- **Live desktop workflow** — progress and per-site results stream over a local WebSocket; review profile cards, the all-checks table, web mentions, a lead-map graph, and a detail drawer. Includes history with filters, export, and a command palette (`Ctrl+K`).
- **Local history and exports** — SQLite storage with normalized results, cached probes/baselines, incremental partial saves during a scan, cache maintenance, and JSON, CSV (with BOM and spreadsheet-formula protection), and escaped self-contained HTML reports.
- **Tuned for long scans** — live updates are coalesced to roughly 120 ms; a partial snapshot is appended every 12 completed probes; sort collation is cached; decorative animations pause while the window is hidden and respect `prefers-reduced-motion`.
- **Hardened local shell** — the local server listens only on loopback with a random port and a per-launch 256-bit token; Electron uses a sandboxed renderer, `contextIsolation`, no Node integration, a restrictive CSP, denied permission requests, and disabled DevTools in packaged builds. No telemetry or auto-updater is included.
- **Bilingual interface** — Persian (RTL, default) and English (LTR), with dark and light themes throughout.
- **Legacy database migration** — if an older v1 `trace.db` exists, Trace writes a timestamped backup before migrating it in place to the normalized v2 schema.

## Screenshots

Dark theme, English. These previews were captured from the Trace UI using a compact demo catalog and sample data — numbers such as 25 catalog sites or 180 checks are illustrative, not the shipped 639-site catalog, and no preview represents a real person's accounts. Click any image to open the full-resolution PNG.

| Scan results — live summary and profile cards | Profile evidence drawer |
| --- | --- |
| <a href="docs/screenshots/scan-dark-en-viewport.png"><img src="docs/screenshots/scan-dark-en-viewport.png" width="420" alt="Trace scan results view with status counters, filter chips, and profile cards"></a> | <a href="docs/screenshots/drawer-dark-en.png"><img src="docs/screenshots/drawer-dark-en.png" width="420" alt="Trace profile detail drawer showing confidence, evidence, metadata, and an Open profile button"></a> |

| Command palette (`Ctrl+K`) | Settings — Scanning &amp; search |
| --- | --- |
| <a href="docs/screenshots/palette-dark-en.png"><img src="docs/screenshots/palette-dark-en.png" width="420" alt="Trace command palette with New scan, History, Settings, export actions, and language toggle"></a> | <a href="docs/screenshots/settings-scanning-dark-en.png"><img src="docs/screenshots/settings-scanning-dark-en.png" width="420" alt="Trace settings page for engine defaults, encrypted web-search credentials, and custom providers"></a> |

## Installation

### Download the Windows installer

1. Download **[Trace-0.2.1-Setup.exe](https://github.com/RohamMur4hy/trace-username-search/releases/download/v0.2.1/Trace-0.2.1-Setup.exe)** from the [v0.2.1 release](https://github.com/RohamMur4hy/trace-username-search/releases/tag/v0.2.1) (about 110 MB).
2. Verify its SHA-256 checksum against [`SHA256SUMS.txt`](https://github.com/RohamMur4hy/trace-username-search/releases/download/v0.2.1/SHA256SUMS.txt):

   ```powershell
   Get-FileHash .\Trace-0.2.1-Setup.exe -Algorithm SHA256
   ```

   Compare the result with the matching line in `SHA256SUMS.txt`; if it does not match, do not run the file.

3. Run the installer and follow the NSIS wizard. It installs for the current user, lets you choose the folder, and creates Start Menu and desktop shortcuts.

The v0.2.1 installer is **not code-signed**, so Windows SmartScreen may show a warning. Confirm the checksum matches before choosing **More info → Run anyway**.

### Download the Linux packages

Two x86_64 packages are published for v0.2.1. Both are **not signed**; verify the downloaded file against [`SHA256SUMS.txt`](https://github.com/RohamMur4hy/trace-username-search/releases/download/v0.2.1/SHA256SUMS.txt) before running or installing it.

- **AppImage (portable):** download [`Trace-0.2.1-Linux-x86_64.AppImage`](https://github.com/RohamMur4hy/trace-username-search/releases/download/v0.2.1/Trace-0.2.1-Linux-x86_64.AppImage), then run:

  ```bash
  chmod +x Trace-0.2.1-Linux-x86_64.AppImage
  ./Trace-0.2.1-Linux-x86_64.AppImage
  ```

  Some distributions need FUSE 2 (`libfuse2`) to run AppImages. If FUSE is unavailable, run `APPIMAGE_EXTRACT_AND_RUN=1 ./Trace-0.2.1-Linux-x86_64.AppImage`.

- **Debian/Ubuntu package:** download [`Trace-0.2.1-Linux-amd64.deb`](https://github.com/RohamMur4hy/trace-username-search/releases/download/v0.2.1/Trace-0.2.1-Linux-amd64.deb), then install it:

  ```bash
  sudo apt install ./Trace-0.2.1-Linux-amd64.deb
  ```

  The package installs Trace under `/opt/Trace`, adds a desktop menu entry, and provides the `trace` command. Remove it with `sudo apt remove trace-desktop`.

**Runtime requirements:** Windows 10/11 x64, or Linux x86_64 with a desktop environment. The Linux packages are built on Ubuntu 22.04: the `.deb` targets Debian/Ubuntu, and the AppImage is intended for other x86_64 glibc distributions. No Python, Node.js, Rust, or WebView2 runtime is needed.

### Quick start

1. Enter a username such as `@user_1` (a leading `@` is stripped). Usernames must be 2–64 characters; Unicode letters are supported, and spaces or URL punctuation such as `/`, `\`, `?`, `#`, `&`, `%`, and `=` are rejected.
2. Pick a scan mode: **Quick** for the 56 priority sites, **Standard** for all 639 sites, or **Deep** for retries and extra search queries.
3. Optionally enable **Web search**. A provider must be configured first in **Settings → Scanning & search**; direct site checks work without one.
4. Start the scan. Watch progress and results arrive live, cancel at any time, and open any card or table row to inspect its evidence, confidence, metadata, and profile URL. Always verify a profile manually before drawing conclusions.
5. Export the scan as JSON, CSV, or HTML from the results toolbar or command palette (`Ctrl+K`), and revisit saved scans from **History**.

### Optional web search

| Provider | Credential | Type |
| --- | --- | --- |
| Brave Search API | Brave API key | API key |
| Serper | Serper API key | API key |
| Tavily | Tavily API key | API key |
| SearXNG | SearXNG instance URL (for example `https://searx.example.org`) | Self-hosted / compatible endpoint |

Configure providers under **Settings → Scanning & search → Web-search credentials**. Credentials are encrypted at rest and are never stored in the SQLite database. On Windows they use DPAPI (current-user scope) in `%APPDATA%\Trace\secrets.dat`; on Linux they use ChaCha20-Poly1305 in `$XDG_CONFIG_HOME/Trace/secrets.dat` (default `~/.config/Trace/secrets.dat`), with a per-user encryption key in `secrets.key` (`0600`) beside it. Clearing credentials deletes the encrypted file and the Linux key file. When web search is enabled, the username query is sent to the configured provider. Standard scans send one quoted-username query; Deep scans can use the remaining query budget for `profile`, `contact`, and `about` follow-ups.

### Settings

Settings cover:

- Engine defaults for new scans — request concurrency, request timeout, whole-scan deadline, and maximum web-search queries per scan.
- Interface language (Persian/English) and dark/light appearance.
- Platform-encrypted search credentials for Brave, Serper, Tavily, and SearXNG (Windows DPAPI; Linux ChaCha20-Poly1305 with a `0600` key file).
- Custom providers as JSON — an array of site objects or `{ "sites": [...] }`. A matching `id` overrides a built-in site; custom providers are stored in the roaming config directory (`%APPDATA%\Trace\providers.json` on Windows, `$XDG_CONFIG_HOME/Trace/providers.json` or `~/.config/Trace/providers.json` on Linux).
- System and data — database location, statistics, and expired-cache pruning.

## How it works

1. **Validate and normalize** the username. Leading `@` and outer whitespace are stripped, input is checked, and per-site variants are normalized (including Persian/Unicode forms) when probing.
2. **Probe** each public profile URL over HTTP/1.1 with rustls, using a pooled client, conservative concurrency, per-host pacing, and no redirects or cookies.
3. **Classify** each response using expected/missing markers, status codes, redirects, metadata, and page text. Protection metadata on catalog entries helps identify expected blocks.
4. **Verify** suspicious positives with a control username (baseline cache) and downgrade generic match-all responses.
5. **Score** the evidence into `found`, `possible`, `blocked`, `not_found`, or `error`, with a confidence value and notes.
6. **Stream and persist** progress and results over the local WebSocket (`/ws/scan-events`), with coalesced live update UI, incremental SQLite snapshots every 12 completed probes, and a full snapshot when the scan finishes or is cancelled.

### Result statuses

| Status | Meaning |
| --- | --- |
| `found` | Strong evidence of a matching public profile. |
| `possible` | Some signal, but unverified or ambiguous. Open the URL and check manually. |
| `not_found` | The site returned a genuine “no such user” response. |
| `blocked` | Login wall, CAPTCHA, bot challenge, or JavaScript-only shell — neither a hit nor a miss. |
| `error` | Network, timeout, or parse failure. |

## Privacy and security

- **Local-first data flow.** Scan history, cached probes, baselines, settings, and web results are stored on your machine. A scan sends the username only to the public sites being checked; if web search is enabled, the query is also sent to the search provider you configured.
- **No telemetry or auto-update.** Trace includes no analytics, crash reporting, tracking, or background update service.
- **Credential protection.** Optional search-provider credentials are stored outside the SQLite database and removed when cleared. On Windows they are encrypted with DPAPI for the current user; on Linux they are encrypted with ChaCha20-Poly1305 using a random per-user key file (`secrets.key`, mode `0600`) in the config directory. This protects credentials at rest from other local users and casual access, not from malware or processes running as your user (or root).
- **Local server hardening.** The bundled Rust Axum server binds to `127.0.0.1` on an OS-assigned random port. Electron passes a random 256-bit per-launch token via `TRACE_SERVER_TOKEN`; HTTP requests need `X-Trace-Token` and WebSocket connections need `?token=`. CORS is restricted to the app origin (`trace://app`) and the local Vite dev origin. `/shutdown` stops the server on app exit.
- **Desktop shell hardening.** Packaged desktop windows use `contextIsolation`, `sandbox: true`, no Node integration, a restrictive Content-Security-Policy, denied permission requests, restricted navigation/window-open handling, a privileged `trace://app` protocol, and disabled DevTools. External links open in the system browser only for `http:`, `https:`, `mailto:`, and `tel:` URLs.
- **Reports.** CSV exports neutralize spreadsheet-formula prefixes; HTML reports are self-contained and escaped.

### Local data locations

| Windows path | Linux path | Purpose |
| --- | --- | --- |
| `%LOCALAPPDATA%\Trace\trace.db` | `$XDG_DATA_HOME/Trace/trace.db` (`~/.local/share/Trace/trace.db`) | Scan history, normalized results, web results, cache, provider health, settings, and search usage (SQLite, schema v2). |
| `%LOCALAPPDATA%\Trace\backups\trace-pre-v2-<timestamp>.db` | `$XDG_DATA_HOME/Trace/backups/trace-pre-v2-<timestamp>.db` | Automatic backup of a legacy schema before the first v1→v2 migration. |
| `%APPDATA%\Trace\secrets.dat` | `$XDG_CONFIG_HOME/Trace/secrets.dat` (`~/.config/Trace/secrets.dat`) | Optional search-provider credentials: Windows DPAPI (current-user scope) or Linux ChaCha20-Poly1305. Removed when credentials are cleared. |
| — | `$XDG_CONFIG_HOME/Trace/secrets.key` (`~/.config/Trace/secrets.key`) | Linux per-user 32-byte encryption key (mode `0600`). Removed when credentials are cleared. |
| `%APPDATA%\Trace\providers.json` | `$XDG_CONFIG_HOME/Trace/providers.json` (`~/.config/Trace/providers.json`) | Optional custom provider catalog. Removed when custom providers are cleared. |
| `%LOCALAPPDATA%\Trace\electron\` | `$XDG_DATA_HOME/Trace/electron/` (`~/.local/share/Trace/electron/`) | Electron/Chromium profile, cache, and window state for the desktop shell. |

If an older v1 `trace.db` exists, Trace creates a timestamped backup, migrates the schema in place to v2, imports legacy scan rows/settings/cache, and marks scans that were active during a previous crash as `interrupted`. Legacy environment variables such as `TRACE_*` and `BRAVE_API_KEY` are no longer read; manage credentials and defaults in **Settings**.

### Reporting a vulnerability

Please do not open a public issue for security problems. Use [GitHub private vulnerability reporting](https://github.com/RohamMur4hy/trace-username-search/security/advisories/new); full scope and expectations are in [SECURITY.md](SECURITY.md).

## Build from source

### Requirements

- Windows 10/11 x64 with MSVC Build Tools, **or** Linux x86_64 with a C toolchain (for example `build-essential` on Ubuntu/Debian) and packaging tools (`dpkg`, `fakeroot`) for `.deb` output
- Rust stable with `rustfmt` and `clippy` (tested with Rust 1.100.1)
- Node.js 20+ and npm (tested with Node.js 24)
- No Python virtual environment or pip packages are required

### Development

```bash
cd apps/desktop
npm install
npm run dev:electron
```

On Windows PowerShell, use `npm.cmd` if `npm.ps1` is blocked by execution policy. `dev:electron` builds the debug Rust server (`cargo build -p trace-app`), starts the Vite dev server at `http://127.0.0.1:1420`, and launches Electron against it.

### Checks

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

CI runs Rust formatting, Clippy with warnings denied, and workspace tests on Windows and Ubuntu 22.04, plus the frontend type-check and production build on Windows.

### Release build

```bash
cd apps/desktop
npm run build:electron
```

This type-checks and bundles the frontend into `dist/`, builds the Rust server for the host platform, and packages the desktop app:

- **Windows:** a per-user NSIS installer at `apps/desktop/release/Trace-<version>-Setup.exe` plus `apps/desktop/release/win-unpacked/Trace.exe`.
- **Linux:** an AppImage and a `.deb` at `apps/desktop/release/Trace-<version>-Linux-x86_64.AppImage` and `Trace-<version>-Linux-amd64.deb`, plus `apps/desktop/release/linux-unpacked/`.

The [Release workflow](.github/workflows/release.yml) builds both platforms from the same tag on GitHub Actions, verifies the Linux packages, writes `SHA256SUMS.txt`, and uploads the assets to the GitHub release. Build outputs (`target/`, `dist/`, `release/`) are git-ignored.

## Tests

`cargo test --workspace` runs 77 tests on Windows and 78 on Linux (the extra test checks Linux key-file permissions and deletion):

| Crate | Coverage highlights |
| --- | --- |
| `trace-core` | Classification regressions, metadata extraction, Unicode/Persian normalization, URL deduplication, query plans, username validation |
| `trace-engine` | End-to-end scans against a local HTTP fixture: verification, deep retries, rate limits/cooldowns, timeouts, transport failures, deadlines, cancellation, delete-resistant persistence, partial snapshots every 12 probes, concurrent web-search phase, runtime pruning |
| `trace-providers` | Embedded catalog stats (639 sites, 56 priority, 17 categories), retired-site/category exclusions, custom provider merge and validation |
| `trace-search` | Unconfigured setup message, sanitization, rate-limit reporting, engine fallback |
| `trace-report` | CSV BOM and formula neutralization, HTML escaping and safe hrefs, JSON export |
| `trace-security` | Windows DPAPI / Linux ChaCha20-Poly1305 round-trip, Linux key-file permissions and deletion, tampered/invalid file rejection |
| `trace-storage` | History filters/sort with escaped LIKE wildcards, delete all, cache TTL/prune, settings/health/usage/dashboard, interrupted-scan recovery, incremental partial-save append, v1→v2 migration with backup |

## Project structure

```text
Cargo.toml                     Cargo workspace (release profile: thin LTO, stripped)
crates/
  trace-core/                  Domain types, validation, classification, metadata, URLs, text helpers
  trace-engine/                Scan manager, worker pools, probing, retries, pacing/cooldowns, events
  trace-providers/             Embedded catalog + custom provider merge/validation
  trace-search/                Brave / Serper / Tavily / SearXNG clients, fallback, rate-limit reporting
  trace-storage/               SQLite schema v2, cache, settings, v1 migration + backup
  trace-report/                JSON / CSV / HTML renderers with escaping and formula protection
  trace-security/              Platform credential protection (Windows DPAPI, Linux ChaCha20-Poly1305)
apps/desktop/                  Electron desktop app
  electron/                    Main process (window, trace:// protocol, server lifecycle) + sandboxed preload
  scripts/                     Dev runner (Rust debug build + Vite + Electron)
  server/                      Rust local HTTP + WebSocket server binary (trace-app, Axum)
  src/                         React 19 + TypeScript + Glisse UI (presentation only)
  electron-builder.config.cjs  NSIS, AppImage, and .deb packaging config
data/sites.json                Runtime catalog (639 sites), embedded at compile time
docs/screenshots/              Curated dark/English UI screenshots
README.fa.md                   Persian README
```

The original Python implementation was removed after the Rust rebuild; this repository ships only the Rust backend and Electron desktop app.

### Local API surface

The frontend reaches all functionality through 19 typed commands: `health`, `catalog`, `providers`, `create_scan`, `list_scans`, `get_scan`, `cancel_scan`, `delete_scan`, `delete_all_scans`, `export_scan`, `load_settings`, `save_settings`, `load_credentials`, `save_credentials`, `get_custom_providers`, `save_custom_providers`, `prune_cache`, `dashboard_stats`, and `app_info`. Each is a `POST /<command>` JSON endpoint guarded by the per-launch token. Live scan updates are broadcast as JSON from `/ws/scan-events?token=<token>`, and `/shutdown` stops the server cleanly on exit.

## Limitations

- Some sites (for example Instagram, Facebook, Threads, LinkedIn, Reddit, Medium, and npm) gate anonymous traffic. Trace reports those as `blocked` rather than guessing, and pauses further checks to a host after a refusal or rate limit. A JavaScript-only shell without public profile metadata is reported as blocked/unknown, not as a confirmed account.
- A `found` result is evidence, not proof of identity. Always open the profile and verify it manually.
- Results drift as sites change their markup and behavior; the catalog and custom-provider overrides are meant to be maintained. The upstream WhatsMyName dataset was archived in November 2026, so catalog fixes and additions are maintained in this repository.
- The v0.2.1 Windows installer and Linux packages are **not code-signed or GPG-signed**. Verify their SHA-256 checksums against `SHA256SUMS.txt` before running or installing them.
- Linux packages are built on Ubuntu 22.04 x86_64. CI checks the package layout and runs the bundled server from each package, but the desktop UI is not tested on every Linux distribution or desktop environment. Some systems may need FUSE 2 (`libfuse2`) for the AppImage, or `APPIMAGE_EXTRACT_AND_RUN=1`.
- Credential encryption protects data at rest from other local users; it does not protect against malware or processes running as your user (or root).
- Web search is optional and depends on your own provider credentials or SearXNG instance; quotas, coverage, and results belong to that provider.
- Rate limits and bot protection are respected, not circumvented.

## FAQ

### Is Trace free and open source?

Yes. The source code is MIT-licensed, the site catalog is CC BY-SA 4.0, and there is no paid tier, account requirement, or telemetry.

### Does Trace need Python or Node.js?

Not at runtime. The installed Windows and Linux apps bundle the Rust backend and Electron's Chromium runtime. Building from source needs Rust and Node.js.

### Can Trace access private accounts or bypass CAPTCHA?

No. Trace checks public pages only. It does not log in, keep cookies, solve CAPTCHAs, bypass Cloudflare or other bot protection, or access private content.

### Why does a site show `blocked` instead of `not_found`?

A blocked status means the site returned a login wall, challenge, rate-limit page, or JavaScript-only shell that could not be evaluated as a public profile. It is deliberately neither a hit nor a miss.

### Does a `found` result prove who owns an account?

No. It is evidence that a public page matches the username, with a confidence score and supporting details. Always open the URL and review it before drawing conclusions.

### Is there a macOS or Linux build?

Linux x86_64 is supported starting with v0.2.1 (AppImage and `.deb` packages), alongside Windows 10/11 x64. macOS is not supported.

### Why does Windows warn about the installer?

The v0.2.1 installer is not code-signed. Verify its SHA-256 checksum against `SHA256SUMS.txt` before running it.

### Are the Linux packages signed?

No. The AppImage and `.deb` packages are unsigned and are not distributed through a signed APT repository. Verify their SHA-256 checksums against `SHA256SUMS.txt` before running or installing them.

## Related projects

Trace is not the only username-search tool. For CLI-first workflows or different coverage, see [Sherlock](https://github.com/sherlock-project/sherlock), [Maigret](https://github.com/soxoj/maigret), [Blackbird](https://github.com/antoniaci/blackbird), [gosearch](https://github.com/ibnaleem/gosearch), and the [WhatsMyName](https://github.com/WebBreacher/WhatsMyName) dataset. Trace focuses on a desktop GUI for Windows and Linux, evidence-first result statuses, local history, and optional web-mention search.

## Contributing

Contributions, bug reports, and catalog updates are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md) and follow the [Code of Conduct](CODE_OF_CONDUCT.md). Use the issue templates for reproducible bugs and feature requests, and report security issues privately as described in [SECURITY.md](SECURITY.md). Please redact personal data and credentials from issues, logs, and screenshots.

## License and attribution

Trace is intended for self-audits, consented investigations, research, and journalism. Do not use it to harass, dox, stalk, or profile people without a lawful basis. Public data only — no logins, no CAPTCHA bypass, no private content.

- **Code:** MIT — see [LICENSE](LICENSE).
- **Site catalog (`data/sites.json`):** derivative of **WhatsMyName** under **CC BY-SA 4.0** — see [ATTRIBUTION.md](ATTRIBUTION.md) and [LICENSE-CC-BY-SA-4.0.txt](LICENSE-CC-BY-SA-4.0.txt).
- **Bundled fonts:** **Irancell** (Persian UI) — files are in `apps/desktop/public/fonts/`; verify the font's redistribution terms before distributing modified builds.
- Third-party software notices and attribution details are listed in [ATTRIBUTION.md](ATTRIBUTION.md).

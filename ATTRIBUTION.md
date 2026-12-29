# Attribution

Trace builds on open data and open-source software. This file records the sources and licenses.

## Site catalog

`data/sites.json` is a normalized, filtered derivative of the **WhatsMyName** project:

- Project: <https://github.com/WebBreacher/WhatsMyName>
- Upstream source: `wmn-data.json` from the WhatsMyName project (normalized into this repository's catalog)
- License: **Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)**
- License text: <https://creativecommons.org/licenses/by-sa/4.0/> (local copy: [LICENSE-CC-BY-SA-4.0.txt](LICENSE-CC-BY-SA-4.0.txt))

The upstream WhatsMyName project archived its dataset in November 2026. Trace
maintains this derived, normalized catalog in this repository and accepts
catalog fixes and additions through issues and pull requests.

### Changes made

- Converted the raw schema into Trace's runtime schema (`probe`, `display`, `expected_*`, `missing_*`, `protection`, `priority`, `experimental`, `notes`).
- Excluded adult/NSFW, dating, and archived categories by default.
- Excluded discontinued services (Periscope, Vine).
- Merged a small set of curated extra sites marked `experimental`.
- Added per-site overrides for sites whose behavior drifts (Instagram, Facebook, Threads, LinkedIn).
- Added priority flags, category grouping, and Persian/English UI labels.
- Deduplicated and normalized entries; some URLs and markers were corrected.

The derived catalog in this repository remains available under **CC BY-SA 4.0**. If you redistribute a modified catalog, keep this attribution and share alike.

## Fonts

Bundled with the desktop app for the Persian UI:

- **Irancell** (Regular, Medium, Bold, Light, ExtraLight) — files in `apps/desktop/public/fonts/`

The app does not request web fonts at runtime. Verify the font's redistribution
terms before distributing modified builds.

## Software

| Component | License |
| --- | --- |
| Electron | MIT |
| Rust crates (`axum`, `tower-http`, `futures-util`, `serde`, `serde_json`, `tokio`, `tokio-util`, `reqwest`, `rusqlite`, `parking_lot`, `uuid`, `chrono`, `sha2`, `hex`, `regex`, `once_cell`, `unicode-normalization`, `scraper`, `html-escape`, `percent-encoding`, `url`, `httpdate`, `encoding_rs`, `thiserror`, `csv`, `chacha20poly1305`, `getrandom`) | Apache-2.0 / MIT (see each crate) |
| React / React DOM | MIT |
| Glisse | MIT |
| Vite | MIT |
| TypeScript | Apache-2.0 |
| Framer Motion | MIT |
| lucide-react | ISC |
| @tanstack/react-virtual | MIT |

## Search providers

Optional integrations with Brave Search, Serper, Tavily, and SearXNG. Search queries are sent to the configured provider; returned results are shown in the local UI and stored in your local SQLite database. Use of each provider is subject to that provider's terms.

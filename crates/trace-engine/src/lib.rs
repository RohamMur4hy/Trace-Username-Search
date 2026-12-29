//! Scan engine for Trace.
//!
//! Owns the scan lifecycle (worker pool, per-host pacing/cooldown, cache and
//! control-username baseline verification, deep retries, optional web search)
//! and the pure-Rust orchestration around `trace-core`, `trace-providers`,
//! `trace-search` and `trace-storage`.

mod engine;
mod gate;
mod probe;
mod runtime;

pub use engine::{build_http_client, Engine, EngineConfig, EngineError, ScanManager};
pub use gate::DomainGate;
pub use runtime::{EngineDefaults, ScanEvent, ScanProgress, ScanRequest, ScanRuntime};

/// Default worker concurrency for new scans.
pub const DEFAULT_CONCURRENCY: usize = 8;
/// Upper bound accepted for scan concurrency (mirrors the legacy backend).
pub const MAX_CONCURRENCY: usize = trace_core::validation::MAX_CONCURRENCY;
/// Per-request timeout in seconds.
pub const REQUEST_TIMEOUT_SECONDS: f64 = 12.0;
/// Whole-scan deadline in seconds.
pub const SCAN_DEADLINE_SECONDS: f64 = 300.0;
/// Maximum number of web-search queries issued per scan.
pub const MAX_SEARCH_QUERIES: usize = 3;
/// TTL for cached probe results (6 hours).
pub const CACHE_TTL_SECONDS: u64 = 6 * 60 * 60;
/// TTL for cached control-username baseline results (24 hours).
pub const BASELINE_TTL_SECONDS: u64 = trace_core::BASELINE_TTL_SECONDS;
/// Finished runtimes stay in memory this long for late UI subscribers.
pub const FINISHED_RUNTIME_TTL_SECONDS: f64 = 300.0;
/// Retention cap for finished runtimes kept in memory.
pub const MAX_FINISHED_RUNTIMES: usize = 12;
/// Partial scan snapshot is persisted after this many completed probes.
pub const PARTIAL_SAVE_INTERVAL: usize = 12;

/// Evidence attached to results skipped because their host is cooling down.
pub const HOST_COOLDOWN_EVIDENCE: &str =
    "Further checks skipped because this host recently refused or rate-limited requests.";

/// Search error recorded when the web-search phase timed out.
pub const SEARCH_TIMEOUT_MESSAGE: &str =
    "Web search timed out before finishing. Direct profile checks are complete.";

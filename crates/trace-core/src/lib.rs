//! Shared data models and pure domain logic for Trace.
//!
//! This crate is deliberately free of networking, database and UI code so the
//! rules that decide what a search result means can be tested (and cross-checked
//! against the legacy Python reference with Rust Anything) in isolation.

pub mod classify;
pub mod metadata;
pub mod models;
pub mod text;
pub mod urls;
pub mod validation;

pub use classify::{classify, Classification, ClassificationInput};
pub use metadata::{extract_metadata, html_metadata, metadata_from_json, Metadata};
pub use models::{
    AppSettings, DashboardStats, ProviderHealth, ProviderOutcome, ScanDetail, ScanSummary,
    SearchCredentials, SearchUsage, Site, SiteResult, WebResult,
};
pub use text::{clean_search_text, clean_text, normalize_username, truncate_chars};
pub use urls::{
    build_query, dedupe_results, domain_of, normalize_result_url, relevance_score, result_key,
    search_queries,
};
pub use validation::{clamp_concurrency, validate_username, ScanMode};

use chrono::{SecondsFormat, Utc};

/// UTC timestamp in the same RFC 3339 form as the legacy backend.
pub fn utc_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub const APP_NAME: &str = "Trace";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CACHE_VERSION: &str = "4";
pub const STATUS_ORDER: [&str; 6] = [
    "found",
    "likely",
    "possible",
    "blocked",
    "error",
    "not_found",
];
pub const ACTIVE_STATUSES: [&str; 3] = ["queued", "running", "searching"];
pub const BASELINE_USERNAME: &str = "tracecheckab";
pub const BASELINE_TTL_SECONDS: u64 = 24 * 60 * 60;

pub fn status_rank(status: &str) -> usize {
    STATUS_ORDER
        .iter()
        .position(|item| *item == status)
        .unwrap_or(99)
}

pub fn is_positive(status: &str) -> bool {
    matches!(status, "found" | "likely")
}

pub fn is_active(status: &str) -> bool {
    ACTIVE_STATUSES.contains(&status)
}

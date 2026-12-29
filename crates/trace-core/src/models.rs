//! Serializable models shared by storage, engine, reporting and the desktop app.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Treat an explicit JSON `null` like a missing field (falls back to the
/// type's default). The shipped catalog uses `null` for optional-looking
/// values such as `sample_username`, which the legacy Pydantic model coerced
/// to an empty string.
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn default_method() -> String {
    "GET".to_string()
}

fn default_priority() -> u8 {
    3
}

fn default_reliability() -> String {
    "low".to_string()
}

fn default_category() -> String {
    "misc".to_string()
}

fn default_category_label() -> String {
    "Other".to_string()
}

/// A provider definition loaded from the built-in catalog or a custom file.
///
/// Field names and defaults intentionally match `data/sites.json` and the
/// legacy provider schema so existing catalog files load unchanged.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Site {
    pub id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub category: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub category_label: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub url: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub probe_url: String,
    #[serde(default = "default_method", deserialize_with = "null_as_default")]
    pub method: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub expected_code: Option<u16>,
    pub expected_marker: Option<String>,
    pub missing_code: Option<u16>,
    pub missing_marker: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocked_markers: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub strip_chars: String,
    #[serde(default = "default_priority", deserialize_with = "null_as_default")]
    pub priority: u8,
    #[serde(default = "default_reliability", deserialize_with = "null_as_default")]
    pub reliability: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub protection: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub experimental: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub sample_username: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub source: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub notes: String,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            category: default_category(),
            category_label: default_category_label(),
            url: String::new(),
            probe_url: String::new(),
            method: default_method(),
            headers: BTreeMap::new(),
            body: None,
            expected_code: None,
            expected_marker: None,
            missing_code: None,
            missing_marker: None,
            blocked_markers: Vec::new(),
            strip_chars: String::new(),
            priority: default_priority(),
            reliability: default_reliability(),
            protection: Vec::new(),
            experimental: false,
            sample_username: String::new(),
            source: String::new(),
            notes: String::new(),
        }
    }
}

impl Site {
    /// A representation suitable for the UI: never exposes probe bodies or
    /// internal headers that are not useful there? Everything in the catalog is
    /// public provider metadata, so the full definition is returned for editing.
    pub fn normalized(mut self) -> Self {
        if self.category.trim().is_empty() {
            self.category = default_category();
        }
        if self.category_label.trim().is_empty() {
            self.category_label = self.category.clone();
        }
        if self.method.trim().is_empty() {
            self.method = default_method();
        } else {
            self.method = self.method.trim().to_uppercase();
        }
        if self.reliability.trim().is_empty() {
            self.reliability = default_reliability();
        } else {
            self.reliability = self.reliability.trim().to_lowercase();
        }
        if self.priority == 0 || self.priority > 3 {
            self.priority = default_priority();
        }
        self.id = self.id.trim().to_string();
        self.name = self.name.trim().to_string();
        self.url = self.url.trim().to_string();
        self.probe_url = self.probe_url.trim().to_string();
        self.category = self.category.trim().to_string();
        self.category_label = self.category_label.trim().to_string();
        self
    }
}

/// Result of probing one provider for one username.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SiteResult {
    pub site_id: String,
    pub site_name: String,
    pub category: String,
    pub category_label: String,
    pub url: String,
    pub probe_url: String,
    pub status: String,
    pub confidence: i64,
    pub http_status: Option<u16>,
    pub title: String,
    pub description: String,
    pub avatar: String,
    pub evidence: String,
    pub reason: String,
    pub variant: String,
    pub exact: bool,
    pub elapsed_ms: i64,
    pub checked_at: String,
    pub cached: bool,
    pub verified: Option<bool>,
    pub protected: bool,
    pub protection: Vec<String>,
    pub priority: u8,
    pub reliability: String,
    pub experimental: bool,
    pub final_url: String,
}

impl Default for SiteResult {
    fn default() -> Self {
        Self {
            site_id: String::new(),
            site_name: String::new(),
            category: "misc".to_string(),
            category_label: "Other".to_string(),
            url: String::new(),
            probe_url: String::new(),
            status: "not_found".to_string(),
            confidence: 0,
            http_status: None,
            title: String::new(),
            description: String::new(),
            avatar: String::new(),
            evidence: String::new(),
            reason: String::new(),
            variant: String::new(),
            exact: true,
            elapsed_ms: 0,
            checked_at: String::new(),
            cached: false,
            verified: None,
            protected: false,
            protection: Vec::new(),
            priority: 3,
            reliability: "low".to_string(),
            experimental: false,
            final_url: String::new(),
        }
    }
}

/// A cleaned web-search hit from an optional search provider.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct WebResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: String,
    pub domain: String,
}

/// Persisted scan metadata (no result payload).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct ScanSummary {
    pub id: String,
    pub username: String,
    pub mode: String,
    pub status: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub total: i64,
    pub completed: i64,
    pub found_count: i64,
    pub possible_count: i64,
    pub elapsed_seconds: f64,
    pub saved: bool,
}

/// Full scan record returned to the UI, reports and exporter.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct ScanDetail {
    pub id: String,
    pub username: String,
    pub mode: String,
    pub status: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub total: i64,
    pub completed: i64,
    pub found_count: i64,
    pub possible_count: i64,
    pub elapsed_seconds: f64,
    pub saved: bool,
    pub results: Vec<SiteResult>,
    pub web_results: Vec<WebResult>,
    pub summary: BTreeMap<String, i64>,
    pub error: Option<String>,
    pub search_error: Option<String>,
    pub deadline_exceeded: bool,
    pub config: serde_json::Value,
}

impl ScanDetail {
    pub fn recompute_summary(&mut self) {
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for status in crate::STATUS_ORDER {
            counts.insert(status.to_string(), 0);
        }
        for result in &self.results {
            *counts.entry(result.status.clone()).or_insert(0) += 1;
        }
        counts.insert("total".to_string(), self.results.len() as i64);
        self.summary = counts;
    }
}

/// Aggregated dashboard statistics from SQLite.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct DashboardStats {
    pub total_scans: i64,
    pub sites_checked: i64,
    pub sites_completed: i64,
    pub found: i64,
    pub possible: i64,
    pub completed_scans: i64,
    pub cancelled_scans: i64,
    pub status_counts: HashMap<String, i64>,
    pub cache_entries: i64,
    pub recent: Vec<ScanSummary>,
    pub db_bytes: u64,
}

/// Rolling health counters for one provider.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct ProviderHealth {
    pub site_id: String,
    pub success: i64,
    pub failure: i64,
    pub blocked: i64,
    pub not_found: i64,
    pub found: i64,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_checked: Option<String>,
    pub cooldown_until: f64,
    pub last_elapsed_ms: i64,
    pub consecutive_failures: i64,
}

/// Search provider usage counters surfaced in Settings.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SearchUsage {
    pub queries: i64,
    pub results: i64,
    pub errors: i64,
    pub last_query_at: Option<String>,
    pub last_error: Option<String>,
}

/// Search provider credentials. Persisted only through the platform credential
/// protection in the desktop app (Windows DPAPI or Linux ChaCha20-Poly1305 with
/// a 0600 key file); never written to SQLite, logs or exports.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SearchCredentials {
    pub brave_api_key: String,
    pub serper_api_key: String,
    pub tavily_api_key: String,
    pub searxng_url: String,
}

impl SearchCredentials {
    pub fn normalized(mut self) -> Self {
        self.brave_api_key = self.brave_api_key.trim().to_string();
        self.serper_api_key = self.serper_api_key.trim().to_string();
        self.tavily_api_key = self.tavily_api_key.trim().to_string();
        self.searxng_url = self.searxng_url.trim().trim_end_matches('/').to_string();
        self
    }

    /// Engine names in priority order.
    pub fn engines(&self) -> Vec<&'static str> {
        let mut engines = Vec::new();
        if !self.brave_api_key.is_empty() {
            engines.push("brave");
        }
        if !self.serper_api_key.is_empty() {
            engines.push("serper");
        }
        if !self.tavily_api_key.is_empty() {
            engines.push("tavily");
        }
        if !self.searxng_url.is_empty() {
            engines.push("searxng");
        }
        engines
    }

    pub fn configured(&self) -> bool {
        !self.engines().is_empty()
    }
}

/// User-facing application settings persisted in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppSettings {
    /// Default concurrency for new scans (clamped to 4..=64).
    pub concurrency: u32,
    /// Per-request timeout in seconds.
    pub request_timeout_seconds: f64,
    /// Whole-scan deadline in seconds.
    pub scan_deadline_seconds: f64,
    /// Maximum number of search queries per scan.
    pub max_search_queries: u32,
    /// UI language code (`fa` or `en`).
    pub language: String,
    /// UI theme (`dark` or `light`).
    pub theme: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            concurrency: 8,
            request_timeout_seconds: 12.0,
            scan_deadline_seconds: 300.0,
            max_search_queries: 3,
            language: "fa".to_string(),
            theme: "dark".to_string(),
        }
    }
}

impl AppSettings {
    /// Clamp values into safe ranges and fix unknown enum-like fields.
    pub fn sanitized(mut self) -> Self {
        self.concurrency = self.concurrency.clamp(4, 64);
        if !self.request_timeout_seconds.is_finite() {
            self.request_timeout_seconds = 12.0;
        }
        self.request_timeout_seconds = self.request_timeout_seconds.clamp(2.0, 60.0);
        if !self.scan_deadline_seconds.is_finite() {
            self.scan_deadline_seconds = 300.0;
        }
        self.scan_deadline_seconds = self.scan_deadline_seconds.clamp(10.0, 1800.0);
        self.max_search_queries = self.max_search_queries.clamp(1, 10);
        if self.language != "fa" && self.language != "en" {
            self.language = "fa".to_string();
        }
        if self.theme != "dark" && self.theme != "light" {
            self.theme = "dark".to_string();
        }
        self
    }
}

/// One provider outcome to persist in a batch.
#[derive(Debug, Clone)]
pub struct ProviderOutcome {
    pub site_id: String,
    pub status: String,
    pub elapsed_ms: i64,
    pub error: Option<String>,
}

/// One search hit extracted by `trace-search` before dedupe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawSearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub engine: String,
}

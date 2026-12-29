//! Runtime state for an in-progress or recently finished scan.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio_util::sync::CancellationToken;
use trace_core::{utc_now, AppSettings, ProviderOutcome, ScanDetail, SiteResult, WebResult};

/// Progress payload broadcast while a scan is running.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScanProgress {
    pub id: String,
    pub status: String,
    pub total: i64,
    pub completed: i64,
    pub found_count: i64,
    pub possible_count: i64,
    pub results_count: usize,
    pub elapsed_seconds: f64,
    pub deadline_exceeded: bool,
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self {
            id: String::new(),
            status: "queued".into(),
            total: 0,
            completed: 0,
            found_count: 0,
            possible_count: 0,
            results_count: 0,
            elapsed_seconds: 0.0,
            deadline_exceeded: false,
        }
    }
}

/// Events emitted by the engine for UI clients. Serialized with an `event`
/// discriminator: `{"event":"progress","scan_id":"…","data":{…}}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ScanEvent {
    Progress {
        scan_id: String,
        data: ScanProgress,
    },
    Result {
        scan_id: String,
        index: usize,
        replaced: bool,
        data: SiteResult,
    },
    Done {
        scan_id: String,
        data: ScanDetail,
    },
}

impl ScanEvent {
    pub fn scan_id(&self) -> &str {
        match self {
            ScanEvent::Progress { scan_id, .. } => scan_id,
            ScanEvent::Result { scan_id, .. } => scan_id,
            ScanEvent::Done { scan_id, .. } => scan_id,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            ScanEvent::Progress { .. } => "progress",
            ScanEvent::Result { .. } => "result",
            ScanEvent::Done { .. } => "done",
        }
    }
}

/// Parameters for starting a scan.
#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub username: String,
    pub mode: String,
    pub include_search: bool,
    pub concurrency: Option<usize>,
}

impl ScanRequest {
    pub fn new(username: impl Into<String>, mode: impl Into<String>, include_search: bool) -> Self {
        Self {
            username: username.into(),
            mode: mode.into(),
            include_search,
            concurrency: None,
        }
    }

    pub fn with_concurrency(mut self, concurrency: Option<usize>) -> Self {
        self.concurrency = concurrency;
        self
    }
}

/// Defaults used for newly started scans. The desktop app derives these from
/// the persisted `AppSettings`; tests can set short deadlines/timeouts.
#[derive(Debug, Clone)]
pub struct EngineDefaults {
    pub default_concurrency: usize,
    pub request_timeout: Duration,
    pub scan_deadline: Duration,
    pub max_search_queries: usize,
}

impl Default for EngineDefaults {
    fn default() -> Self {
        Self {
            default_concurrency: crate::DEFAULT_CONCURRENCY,
            request_timeout: Duration::from_secs_f64(crate::REQUEST_TIMEOUT_SECONDS),
            scan_deadline: Duration::from_secs_f64(crate::SCAN_DEADLINE_SECONDS),
            max_search_queries: crate::MAX_SEARCH_QUERIES,
        }
    }
}

impl From<&AppSettings> for EngineDefaults {
    fn from(settings: &AppSettings) -> Self {
        let clean = settings.clone().sanitized();
        Self {
            default_concurrency: clean.concurrency as usize,
            request_timeout: Duration::from_secs_f64(clean.request_timeout_seconds.max(0.05)),
            scan_deadline: Duration::from_secs_f64(clean.scan_deadline_seconds.max(0.05)),
            max_search_queries: clean.max_search_queries.max(1) as usize,
        }
    }
}

/// Per-scan snapshot of the limits that apply to all probes in that scan.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuntimeOptions {
    pub request_timeout: Duration,
    pub scan_deadline: Duration,
    pub max_search_queries: usize,
}

/// Search activity recorded for one scan, persisted in `search_usage`.
#[derive(Debug, Clone, Default)]
pub(crate) struct SearchUsageRecord {
    pub queries: i64,
    pub results: i64,
    pub errors: i64,
    pub last_error: Option<String>,
}

pub(crate) struct RuntimeState {
    pub status: String,
    pub total: i64,
    pub completed: i64,
    pub found_count: i64,
    pub possible_count: i64,
    pub results: Vec<SiteResult>,
    pub web_results: Vec<WebResult>,
    pub error: Option<String>,
    pub search_error: Option<String>,
    pub finished_at: Option<String>,
    pub deadline_exceeded: bool,
    pub started: Instant,
    pub finished_monotonic: Option<Instant>,
    pub outcomes: Vec<(ProviderOutcome, f64)>,
    pub search_usage: Option<SearchUsageRecord>,
}

impl RuntimeState {
    /// Append a result and keep the aggregate counters in sync in O(1).
    pub(crate) fn push_result(&mut self, result: SiteResult) -> usize {
        match result.status.as_str() {
            "found" | "likely" => self.found_count += 1,
            "possible" => self.possible_count += 1,
            _ => {}
        }
        self.results.push(result);
        self.results.len() - 1
    }

    /// Replace a result in place (deep retry), adjusting counters for status
    /// changes. Returns `false` when the position no longer exists.
    pub(crate) fn replace_result(&mut self, position: usize, result: SiteResult) -> bool {
        let Some(slot) = self.results.get_mut(position) else {
            return false;
        };
        match slot.status.as_str() {
            "found" | "likely" => self.found_count -= 1,
            "possible" => self.possible_count -= 1,
            _ => {}
        }
        match result.status.as_str() {
            "found" | "likely" => self.found_count += 1,
            "possible" => self.possible_count += 1,
            _ => {}
        }
        *slot = result;
        true
    }
}

/// Shared handle to one scan's state. Cloned as `Arc<ScanRuntime>`.
pub struct ScanRuntime {
    pub id: String,
    pub username: String,
    pub mode: String,
    pub concurrency: usize,
    pub include_search: bool,
    pub created_at: String,
    pub(crate) options: RuntimeOptions,
    pub(crate) config: serde_json::Value,
    pub(crate) state: Mutex<RuntimeState>,
    pub(crate) save_lock: AsyncMutex<()>,
    pub(crate) last_progress_emit: Mutex<Option<Instant>>,
    pub(crate) cancel: CancellationToken,
    suppress_save: AtomicBool,
    pub(crate) persisted_results: AtomicUsize,
    finished_tx: watch::Sender<bool>,
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

impl ScanRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        id: String,
        username: String,
        mode: String,
        concurrency: usize,
        include_search: bool,
        options: RuntimeOptions,
        config: serde_json::Value,
    ) -> Self {
        let (finished_tx, _) = watch::channel(false);
        Self {
            id,
            username,
            mode,
            concurrency,
            include_search,
            created_at: utc_now(),
            options,
            config,
            state: Mutex::new(RuntimeState {
                status: "queued".to_string(),
                total: 0,
                completed: 0,
                found_count: 0,
                possible_count: 0,
                results: Vec::new(),
                web_results: Vec::new(),
                error: None,
                search_error: None,
                finished_at: None,
                deadline_exceeded: false,
                started: Instant::now(),
                finished_monotonic: None,
                outcomes: Vec::new(),
                search_usage: None,
            }),
            save_lock: AsyncMutex::new(()),
            last_progress_emit: Mutex::new(None),
            cancel: CancellationToken::new(),
            suppress_save: AtomicBool::new(false),
            persisted_results: AtomicUsize::new(0),
            finished_tx,
        }
    }

    pub fn request_timeout(&self) -> Duration {
        self.options.request_timeout
    }

    pub fn scan_deadline(&self) -> Duration {
        self.options.scan_deadline
    }

    pub fn max_search_queries(&self) -> usize {
        self.options.max_search_queries
    }

    pub fn status(&self) -> String {
        self.state.lock().status.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(crate) fn set_status(&self, status: &str) {
        self.state.lock().status = status.to_string();
    }

    pub(crate) fn suppress_save(&self) {
        self.suppress_save.store(true, Ordering::Release);
    }

    pub(crate) fn should_suppress_save(&self) -> bool {
        self.suppress_save.load(Ordering::Acquire)
    }

    pub(crate) fn mark_finished(&self) {
        // `send` is a no-op when no receiver exists yet; a scan can finish
        // before anyone awaits it, so always update the stored value.
        self.finished_tx.send_replace(true);
    }

    /// Wait until the scan task has finished. Returns `false` on timeout.
    pub(crate) async fn wait_finished(&self, timeout: Duration) -> bool {
        let mut rx = self.finished_tx.subscribe();
        if *rx.borrow() {
            return true;
        }
        let finished = matches!(
            tokio::time::timeout(timeout, rx.wait_for(|done| *done)).await,
            Ok(Ok(_))
        );
        finished
    }

    /// Current scan progress snapshot for live UI updates.
    pub fn progress(&self) -> ScanProgress {
        let state = self.state.lock();
        ScanProgress {
            id: self.id.clone(),
            status: state.status.clone(),
            total: state.total,
            completed: state.completed,
            found_count: state.found_count,
            possible_count: state.possible_count,
            results_count: state.results.len(),
            elapsed_seconds: round1(state.started.elapsed().as_secs_f64()),
            deadline_exceeded: state.deadline_exceeded,
        }
    }

    /// Full scan snapshot for API responses, exports, and persistence.
    pub fn detail(&self) -> ScanDetail {
        let state = self.state.lock();
        let mut detail = ScanDetail {
            id: self.id.clone(),
            username: self.username.clone(),
            mode: self.mode.clone(),
            status: state.status.clone(),
            created_at: self.created_at.clone(),
            finished_at: state.finished_at.clone(),
            total: state.total,
            completed: state.completed,
            found_count: state.found_count,
            possible_count: state.possible_count,
            elapsed_seconds: round1(state.started.elapsed().as_secs_f64()),
            saved: true,
            results: state.results.clone(),
            web_results: state.web_results.clone(),
            summary: Default::default(),
            error: state.error.clone(),
            search_error: state.search_error.clone(),
            deadline_exceeded: state.deadline_exceeded,
            config: self.config.clone(),
        };
        drop(state);
        detail.recompute_summary();
        detail
    }

    /// Snapshot for an incremental partial save. Returns a detail carrying only
    /// the results from `start` onward (already persisted rows are omitted)
    /// plus the total number of results persisted after this save.
    pub fn partial_detail(&self, start: usize) -> (ScanDetail, usize) {
        let state = self.state.lock();
        let persisted = state.results.len();
        let clamped = start.min(persisted);
        let detail = ScanDetail {
            id: self.id.clone(),
            username: self.username.clone(),
            mode: self.mode.clone(),
            status: state.status.clone(),
            created_at: self.created_at.clone(),
            finished_at: state.finished_at.clone(),
            total: state.total,
            completed: state.completed,
            found_count: state.found_count,
            possible_count: state.possible_count,
            elapsed_seconds: round1(state.started.elapsed().as_secs_f64()),
            saved: true,
            results: state.results[clamped..].to_vec(),
            web_results: Vec::new(),
            summary: Default::default(),
            error: state.error.clone(),
            search_error: state.search_error.clone(),
            deadline_exceeded: state.deadline_exceeded,
            config: self.config.clone(),
        };
        (detail, persisted)
    }
}

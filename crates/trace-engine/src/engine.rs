//! Scan manager: lifecycle, worker pools, deep retries, web-search phase and
//! live event broadcasting.
//!
//! The orchestration mirrors the legacy `ScanManager` while using Tokio tasks
//! and cancellation tokens. Workers race each probe against a stop token so a
//! deadline or cancellation drops in-flight network waits promptly without
//! dropping an in-progress partial save.

use crate::gate::DomainGate;
use crate::probe::error_result;
use crate::runtime::{
    EngineDefaults, RuntimeOptions, ScanEvent, ScanRequest, ScanRuntime, SearchUsageRecord,
};
use crate::{
    BASELINE_TTL_SECONDS, CACHE_TTL_SECONDS, FINISHED_RUNTIME_TTL_SECONDS, MAX_FINISHED_RUNTIMES,
    PARTIAL_SAVE_INTERVAL, SEARCH_TIMEOUT_MESSAGE,
};
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::sync::broadcast;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use trace_core::classify::host_key;
use trace_core::urls::{dedupe_results, search_queries};
use trace_core::{
    clamp_concurrency, is_active, utc_now, validate_username, ProviderOutcome, ScanDetail,
    ScanMode, SearchCredentials, Site, SiteResult, WebResult,
};
use trace_providers::{Catalog, CatalogPayload, CatalogStats};
use trace_search::{ProviderStatus, SearchService};
use trace_storage::{Storage, StorageError};
use uuid::Uuid;

/// Minimum interval between per-result progress broadcasts. Result events keep
/// streaming for every site, while progress updates are coalesced so a fast
/// scan does not flood the UI process with redundant snapshots.
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);

/// Errors returned by manager-level operations (request validation and
/// storage writes). Network failures never surface here; they become `error`
/// or `blocked` results inside the scan.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("{0}")]
    InvalidRequest(String),
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
}

impl EngineError {
    pub fn message(&self) -> String {
        self.to_string()
    }
}

/// Tunable defaults for an [`Engine`] instance.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub defaults: EngineDefaults,
    pub gate_interval: Duration,
    pub cache_ttl_seconds: u64,
    pub baseline_ttl_seconds: u64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            defaults: EngineDefaults::default(),
            gate_interval: Duration::from_secs(1),
            cache_ttl_seconds: CACHE_TTL_SECONDS,
            baseline_ttl_seconds: BASELINE_TTL_SECONDS,
        }
    }
}

/// Build the shared HTTP client used for profile probes and web search.
///
/// Redirects are never followed (matches the legacy `follow_redirects=False`),
/// so a 3xx response is classified directly instead of silently chasing a
/// login page.
pub fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(8)
        .tcp_nodelay(true)
        .build()
        .expect("valid HTTP client configuration")
}

/// The scan manager. Cheap to share as `Arc<Engine>` (server state); all public
/// methods are safe to call concurrently.
pub struct Engine {
    storage: Storage,
    catalog: RwLock<Catalog>,
    search: SearchService,
    client: reqwest::Client,
    gate: DomainGate,
    defaults: RwLock<EngineDefaults>,
    cache_ttl_seconds: u64,
    baseline_ttl_seconds: u64,
    events: broadcast::Sender<ScanEvent>,
    runtimes: Mutex<HashMap<String, Arc<ScanRuntime>>>,
}

/// Legacy name for [`Engine`], kept for readability in callers that think of
/// the type as the scan manager.
pub type ScanManager = Engine;

enum RunFailure {
    Cancelled,
    Error(String),
}

enum SearchPhase {
    Completed,
    TimedOut,
    Cancelled,
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

/// Mirror the legacy `remaining = max(0.05, deadline_at - now)` grace window
/// for phases that run after the main probe pool.
fn effective_deadline(deadline: Instant) -> Instant {
    let now = Instant::now();
    let remaining = deadline.saturating_duration_since(now);
    now + remaining.max(Duration::from_millis(50))
}

impl Engine {
    /// Create an engine with a fresh event channel and default limits.
    pub fn new(
        catalog: Catalog,
        storage: Storage,
        search: SearchService,
        client: reqwest::Client,
    ) -> Arc<Self> {
        Self::with_config(catalog, storage, search, client, EngineConfig::default())
    }

    pub fn with_config(
        catalog: Catalog,
        storage: Storage,
        search: SearchService,
        client: reqwest::Client,
        config: EngineConfig,
    ) -> Arc<Self> {
        let (events, _) = broadcast::channel::<ScanEvent>(4096);
        Arc::new(Self {
            storage,
            catalog: RwLock::new(catalog),
            search,
            client,
            gate: DomainGate::new(config.gate_interval),
            defaults: RwLock::new(config.defaults),
            cache_ttl_seconds: config.cache_ttl_seconds,
            baseline_ttl_seconds: config.baseline_ttl_seconds,
            events,
            runtimes: Mutex::new(HashMap::new()),
        })
    }

    // ------------------------------------------------------------- accessors

    pub(crate) fn storage(&self) -> &Storage {
        &self.storage
    }

    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub(crate) fn gate(&self) -> &DomainGate {
        &self.gate
    }

    pub(crate) fn cache_ttl_seconds(&self) -> u64 {
        self.cache_ttl_seconds
    }

    pub(crate) fn baseline_ttl_seconds(&self) -> u64 {
        self.baseline_ttl_seconds
    }

    /// Storage handle used by the desktop app for history, settings and
    /// exports (the engine owns the migrated database connection).
    pub fn storage_handle(&self) -> &Storage {
        &self.storage
    }

    /// The shared search service (credential updates apply to future scans).
    pub fn search_service(&self) -> &SearchService {
        &self.search
    }

    pub fn set_search_credentials(&self, credentials: SearchCredentials) {
        self.search.set_credentials(credentials);
    }

    pub fn search_status(&self) -> ProviderStatus {
        self.search.status()
    }

    /// Subscribe to live scan progress/result/done events.
    pub fn subscribe(&self) -> broadcast::Receiver<ScanEvent> {
        self.events.subscribe()
    }

    /// Swap the active catalog (e.g. after custom providers are reloaded).
    pub fn replace_catalog(&self, catalog: Catalog) {
        *self.catalog.write() = catalog;
    }

    pub fn catalog_payload(&self) -> CatalogPayload {
        self.catalog.read().payload()
    }

    pub fn catalog_stats(&self) -> CatalogStats {
        self.catalog.read().stats().clone()
    }

    /// Update defaults applied to scans started from now on.
    pub fn set_defaults(&self, defaults: EngineDefaults) {
        *self.defaults.write() = defaults;
    }

    pub fn defaults(&self) -> EngineDefaults {
        self.defaults.read().clone()
    }

    pub fn get(&self, scan_id: &str) -> Option<Arc<ScanRuntime>> {
        self.runtimes.lock().get(scan_id).cloned()
    }

    pub fn active_scan_count(&self) -> usize {
        self.runtimes
            .lock()
            .values()
            .filter(|runtime| is_active(&runtime.status()))
            .count()
    }

    /// Number of runtimes currently retained (active + recently finished).
    pub fn retained_runtime_count(&self) -> usize {
        self.runtimes.lock().len()
    }

    // -------------------------------------------------------------- lifecycle

    /// Start a scan: validate input, persist the queued row, spawn the task.
    pub async fn start(
        self: &Arc<Self>,
        request: ScanRequest,
    ) -> Result<Arc<ScanRuntime>, EngineError> {
        let username = validate_username(&request.username).map_err(EngineError::InvalidRequest)?;
        let mode = ScanMode::parse(&request.mode).ok_or_else(|| {
            EngineError::InvalidRequest("mode must be quick, standard or deep".into())
        })?;
        self.prune_runtimes();

        let defaults = self.defaults();
        let concurrency = clamp_concurrency(request.concurrency, defaults.default_concurrency);
        let options = RuntimeOptions {
            request_timeout: defaults.request_timeout,
            scan_deadline: defaults.scan_deadline,
            max_search_queries: defaults.max_search_queries,
        };
        let scan_id = Uuid::new_v4().simple().to_string()[..12].to_string();
        let config = serde_json::json!({
            "include_search": request.include_search,
            "concurrency": concurrency,
        });
        let runtime = Arc::new(ScanRuntime::new(
            scan_id.clone(),
            username,
            mode.as_str().to_string(),
            concurrency,
            request.include_search,
            options,
            config,
        ));
        self.runtimes
            .lock()
            .insert(scan_id.clone(), runtime.clone());

        if let Err(error) = self.storage.save_scan_owned(runtime.detail()).await {
            self.runtimes.lock().remove(&scan_id);
            return Err(EngineError::Storage(error));
        }

        let engine = Arc::clone(self);
        let task_runtime = runtime.clone();
        tokio::spawn(async move {
            engine.run_scan(task_runtime).await;
        });
        Ok(runtime)
    }

    /// Request cancellation and wait briefly for the scan task to persist its
    /// final snapshot. Returns `false` if the scan id is unknown.
    pub async fn cancel(&self, scan_id: &str) -> bool {
        let Some(runtime) = self.get(scan_id) else {
            return false;
        };
        runtime.cancel();
        let _ = runtime.wait_finished(Duration::from_secs(5)).await;
        true
    }

    /// Delete one scan, suppressing a late final save if it is still running.
    pub async fn delete_scan(&self, scan_id: &str) -> Result<bool, EngineError> {
        if let Some(runtime) = self.get(scan_id) {
            runtime.suppress_save();
            runtime.cancel();
            let _ = runtime.wait_finished(Duration::from_secs(5)).await;
            self.runtimes.lock().remove(scan_id);
        }
        Ok(self.storage.delete_scan(scan_id).await?)
    }

    /// Delete every scan and stop all in-memory runtimes first so nothing can
    /// resurrect a deleted row.
    pub async fn delete_all_scans(&self) -> Result<i64, EngineError> {
        let runtimes: Vec<Arc<ScanRuntime>> = self.runtimes.lock().values().cloned().collect();
        for runtime in &runtimes {
            runtime.suppress_save();
            runtime.cancel();
        }
        for runtime in &runtimes {
            let _ = runtime.wait_finished(Duration::from_secs(5)).await;
        }
        self.runtimes.lock().clear();
        Ok(self.storage.delete_all_scans().await?)
    }

    /// Cancel every running scan (used on application shutdown).
    pub async fn shutdown(&self) {
        let runtimes: Vec<Arc<ScanRuntime>> = self.runtimes.lock().values().cloned().collect();
        for runtime in &runtimes {
            runtime.cancel();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        for runtime in &runtimes {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let _ = runtime.wait_finished(remaining).await;
        }
    }

    // ------------------------------------------------------------- run phases

    async fn run_scan(self: Arc<Self>, runtime: Arc<ScanRuntime>) {
        let outcome = self.execute(&runtime).await;
        match outcome {
            Ok(()) => {}
            Err(RunFailure::Cancelled) => {
                runtime.cancel();
                runtime.set_status("cancelled");
            }
            Err(RunFailure::Error(message)) => {
                runtime.set_status("error");
                runtime.state.lock().error = Some(message);
            }
        }
        {
            let mut state = runtime.state.lock();
            state.finished_at = Some(utc_now());
            state.finished_monotonic = Some(Instant::now());
        }
        self.flush_side_records(&runtime).await;
        // Reuse the persisted snapshot for the done event instead of cloning
        // every result twice at the end of a scan.
        let final_detail = self.persist_snapshot(&runtime).await.ok().flatten();
        let detail = final_detail.unwrap_or_else(|| runtime.detail());
        self.emit(ScanEvent::Done {
            scan_id: runtime.id.clone(),
            data: detail,
        });
        runtime.mark_finished();
        self.prune_runtimes();
    }

    async fn execute(self: &Arc<Self>, runtime: &Arc<ScanRuntime>) -> Result<(), RunFailure> {
        runtime.set_status("running");
        let jobs = Arc::new(self.catalog.read().for_mode(&runtime.mode));
        runtime.state.lock().total = jobs.len() as i64;
        self.persist(runtime)
            .await
            .map_err(|error| RunFailure::Error(format!("StorageError: {error}")))?;
        self.emit_progress(runtime);
        if runtime.is_cancelled() {
            return Err(RunFailure::Cancelled);
        }

        let scan_deadline = runtime.scan_deadline().max(Duration::from_millis(50));
        let deadline = Instant::now() + scan_deadline;
        let stop = CancellationToken::new();
        // Start web search alongside the direct probes instead of after them.
        // A long probe phase (or hitting the scan deadline) must not starve the
        // optional search phase.
        let search_task = if runtime.include_search {
            let engine = Arc::clone(self);
            let search_runtime = Arc::clone(runtime);
            Some(tokio::spawn(async move {
                engine.execute_search(&search_runtime).await;
            }))
        } else {
            None
        };
        let deadline_exceeded = self.run_job_pool(runtime, &jobs, &stop, deadline).await;
        if deadline_exceeded {
            runtime.state.lock().deadline_exceeded = true;
        }
        if runtime.is_cancelled() {
            if let Some(handle) = search_task {
                handle.abort();
                let _ = handle.await;
            }
            return Err(RunFailure::Cancelled);
        }

        if runtime.mode == "deep" && !deadline_exceeded {
            let retry_stop = CancellationToken::new();
            let retry_deadline = effective_deadline(deadline);
            if self
                .run_retry_pool(runtime, &jobs, &retry_stop, retry_deadline)
                .await
            {
                runtime.state.lock().deadline_exceeded = true;
            }
            if runtime.is_cancelled() {
                if let Some(handle) = search_task {
                    handle.abort();
                    let _ = handle.await;
                }
                return Err(RunFailure::Cancelled);
            }
        }

        if let Some(handle) = search_task {
            match self.finish_search_phase(runtime, handle, deadline).await {
                SearchPhase::Completed | SearchPhase::TimedOut => {}
                SearchPhase::Cancelled => return Err(RunFailure::Cancelled),
            }
        }

        runtime.set_status("done");
        Ok(())
    }

    async fn run_job_pool(
        self: &Arc<Self>,
        runtime: &Arc<ScanRuntime>,
        jobs: &Arc<Vec<Site>>,
        stop: &CancellationToken,
        deadline: Instant,
    ) -> bool {
        let worker_count = runtime.concurrency.min(jobs.len());
        if worker_count == 0 {
            return false;
        }
        let cursor = Arc::new(AtomicUsize::new(0));
        let mut set: JoinSet<()> = JoinSet::new();
        for _ in 0..worker_count {
            let engine = Arc::clone(self);
            let runtime = Arc::clone(runtime);
            let jobs = Arc::clone(jobs);
            let cursor = Arc::clone(&cursor);
            let stop = stop.clone();
            set.spawn(async move {
                engine.job_worker(runtime, jobs, cursor, stop).await;
            });
        }
        supervise_pool(&mut set, runtime, stop, deadline).await
    }

    async fn job_worker(
        self: Arc<Self>,
        runtime: Arc<ScanRuntime>,
        jobs: Arc<Vec<Site>>,
        cursor: Arc<AtomicUsize>,
        stop: CancellationToken,
    ) {
        let username = runtime.username.clone();
        loop {
            if stop.is_cancelled() || runtime.is_cancelled() {
                break;
            }
            let index = cursor.fetch_add(1, Ordering::SeqCst);
            let Some(site) = jobs.get(index) else {
                break;
            };
            let check = self.check_site(&runtime, site, &username, true, true);
            let outcome = tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                outcome = check => outcome,
            };
            let result = match outcome {
                Ok(result) => result,
                Err(message) => error_result(site, &username, true, &message, None),
            };
            let event_result = result.clone();
            let outcome = self.provider_outcome(site, &result);
            let (result_index, completed) = {
                let mut state = runtime.state.lock();
                state.completed += 1;
                let completed = state.completed;
                let result_index = state.push_result(result);
                state.outcomes.push(outcome);
                (result_index, completed)
            };
            self.emit_result(&runtime, result_index, false, event_result);
            self.emit_progress_throttled(&runtime);
            if completed > 0
                && (completed as usize).is_multiple_of(PARTIAL_SAVE_INTERVAL)
                && !runtime.should_suppress_save()
            {
                let _ = self.persist(&runtime).await;
            }
        }
    }

    async fn run_retry_pool(
        self: &Arc<Self>,
        runtime: &Arc<ScanRuntime>,
        jobs: &Arc<Vec<Site>>,
        stop: &CancellationToken,
        deadline: Instant,
    ) -> bool {
        let positions: HashMap<String, usize> = {
            let state = runtime.state.lock();
            state
                .results
                .iter()
                .enumerate()
                .filter(|(_, result)| result.status == "error")
                .map(|(index, result)| (result.site_id.clone(), index))
                .collect()
        };
        if positions.is_empty() {
            return false;
        }
        let retry_jobs: Arc<Vec<Site>> = Arc::new(
            jobs.iter()
                .filter(|site| positions.contains_key(&site.id))
                .cloned()
                .collect(),
        );
        if retry_jobs.is_empty() {
            return false;
        }
        let positions = Arc::new(positions);
        let worker_count = runtime.concurrency.min(retry_jobs.len());
        let cursor = Arc::new(AtomicUsize::new(0));
        let mut set: JoinSet<()> = JoinSet::new();
        for _ in 0..worker_count {
            let engine = Arc::clone(self);
            let runtime = Arc::clone(runtime);
            let retry_jobs = Arc::clone(&retry_jobs);
            let positions = Arc::clone(&positions);
            let cursor = Arc::clone(&cursor);
            let stop = stop.clone();
            set.spawn(async move {
                engine
                    .retry_worker(runtime, retry_jobs, positions, cursor, stop)
                    .await;
            });
        }
        supervise_pool(&mut set, runtime, stop, deadline).await
    }

    async fn retry_worker(
        self: Arc<Self>,
        runtime: Arc<ScanRuntime>,
        jobs: Arc<Vec<Site>>,
        positions: Arc<HashMap<String, usize>>,
        cursor: Arc<AtomicUsize>,
        stop: CancellationToken,
    ) {
        let username = runtime.username.clone();
        loop {
            if stop.is_cancelled() || runtime.is_cancelled() {
                break;
            }
            let index = cursor.fetch_add(1, Ordering::SeqCst);
            let Some(site) = jobs.get(index) else {
                break;
            };
            let check = self.check_site(&runtime, site, &username, true, false);
            let outcome = tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                outcome = check => outcome,
            };
            // Unexpected (storage) failures during a deep retry keep the
            // original error result, matching the legacy worker.
            let Ok(result) = outcome else {
                continue;
            };
            let Some(&position) = positions.get(&site.id) else {
                continue;
            };
            let outcome = self.provider_outcome(site, &result);
            let event_result = {
                let mut state = runtime.state.lock();
                if position < state.results.len() {
                    let event_result = result.clone();
                    if state.replace_result(position, result) {
                        state.outcomes.push(outcome);
                        Some(event_result)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(event_result) = event_result {
                self.emit_result(&runtime, position, true, event_result);
                self.emit_progress_throttled(&runtime);
            }
        }
    }

    async fn finish_search_phase(
        self: &Arc<Self>,
        runtime: &Arc<ScanRuntime>,
        mut handle: tokio::task::JoinHandle<()>,
        deadline: Instant,
    ) -> SearchPhase {
        if runtime.is_cancelled() {
            handle.abort();
            let _ = handle.await;
            return SearchPhase::Cancelled;
        }
        if !handle.is_finished() {
            runtime.set_status("searching");
            self.emit_progress(runtime);
        }
        let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
        tokio::pin!(sleep);
        tokio::select! {
            biased;
            _ = runtime.cancel.cancelled() => {
                handle.abort();
                let _ = handle.await;
                SearchPhase::Cancelled
            }
            result = &mut handle => {
                if let Err(error) = result {
                    if !error.is_cancelled() {
                        runtime.state.lock().search_error = Some(format!(
                            "Web search failed: {error}. Direct profile checks are unaffected."
                        ));
                    }
                }
                SearchPhase::Completed
            }
            _ = &mut sleep => {
                handle.abort();
                let _ = handle.await;
                runtime.state.lock().search_error = Some(SEARCH_TIMEOUT_MESSAGE.to_string());
                SearchPhase::TimedOut
            }
        }
    }

    async fn execute_search(self: &Arc<Self>, runtime: &Arc<ScanRuntime>) {
        let queries = search_queries(
            &runtime.username,
            &runtime.mode,
            runtime.max_search_queries(),
        );
        let mut raw_results: Vec<WebResult> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for query in queries {
            {
                let mut state = runtime.state.lock();
                let usage = state
                    .search_usage
                    .get_or_insert_with(SearchUsageRecord::default);
                usage.queries += 1;
            }
            match self.search.search(&query, 10).await {
                Ok(results) => {
                    let count = results.len() as i64;
                    {
                        let mut state = runtime.state.lock();
                        let usage = state
                            .search_usage
                            .get_or_insert_with(SearchUsageRecord::default);
                        usage.results += count;
                    }
                    raw_results.extend(results);
                }
                Err(error) => {
                    let message = error.to_string();
                    {
                        let mut state = runtime.state.lock();
                        let usage = state
                            .search_usage
                            .get_or_insert_with(SearchUsageRecord::default);
                        usage.errors += 1;
                        usage.last_error = Some(message.clone());
                    }
                    errors.push(message);
                    // A failed primary query usually means the provider is down
                    // or rate-limited; don't hammer it with follow-up queries.
                    break;
                }
            }
        }
        let web_results = dedupe_results(raw_results, 30, Some(&runtime.username));
        let mut state = runtime.state.lock();
        if let Some(usage) = state.search_usage.as_mut() {
            usage.results = web_results.len() as i64;
        }
        state.web_results = web_results;
        if let Some(last_error) = errors.last() {
            let web_empty = state.web_results.is_empty();
            state.search_error = Some(if web_empty {
                format!("Web search stopped: {last_error}. Direct profile checks are unaffected.")
            } else {
                format!(
                    "Some web-search queries failed: {last_error}. Direct profile checks are complete."
                )
            });
        }
    }

    // ----------------------------------------------------------- persistence

    /// Serialize saves through `save_lock` and skip if a delete suppressed
    /// persistence. Workers are never aborted mid-save, so the final snapshot
    /// can never be overwritten by a stale partial save.
    async fn persist(&self, runtime: &ScanRuntime) -> Result<(), StorageError> {
        let _guard = runtime.save_lock.lock().await;
        if runtime.should_suppress_save() {
            return Ok(());
        }
        let start = runtime
            .persisted_results
            .load(std::sync::atomic::Ordering::Relaxed);
        let (detail, persisted) = runtime.partial_detail(start);
        self.storage
            .save_scan_incremental(detail, start.min(persisted))
            .await?;
        runtime
            .persisted_results
            .store(persisted, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// Persist the final snapshot and return it so the done event can reuse
    /// the same detail without building a second copy.
    async fn persist_snapshot(
        &self,
        runtime: &ScanRuntime,
    ) -> Result<Option<ScanDetail>, StorageError> {
        let _guard = runtime.save_lock.lock().await;
        if runtime.should_suppress_save() {
            return Ok(None);
        }
        let detail = runtime.detail();
        self.storage.save_scan(&detail).await?;
        Ok(Some(detail))
    }

    async fn flush_side_records(&self, runtime: &ScanRuntime) {
        let (outcomes, usage) = {
            let mut state = runtime.state.lock();
            (
                std::mem::take(&mut state.outcomes),
                state.search_usage.clone(),
            )
        };
        if !outcomes.is_empty() {
            let _ = self.storage.record_provider_outcomes(outcomes).await;
        }
        if let Some(usage) = usage {
            if usage.queries > 0 {
                let _ = self
                    .storage
                    .record_search_usage(
                        usage.queries,
                        usage.results,
                        usage.errors,
                        usage.last_error,
                    )
                    .await;
            }
        }
    }

    fn provider_outcome(&self, site: &Site, result: &SiteResult) -> (ProviderOutcome, f64) {
        let host = host_key(&result.probe_url);
        let cooldown_until = self
            .gate
            .cooldown_remaining(&host)
            .map(|remaining| now_unix() + remaining.as_secs_f64())
            .unwrap_or(0.0);
        let outcome = ProviderOutcome {
            site_id: site.id.clone(),
            status: result.status.clone(),
            elapsed_ms: result.elapsed_ms,
            error: if result.status == "error" {
                Some(result.evidence.clone())
            } else {
                None
            },
        };
        (outcome, cooldown_until)
    }

    // --------------------------------------------------------------- events

    fn emit(&self, event: ScanEvent) {
        // No subscribers is a normal condition (e.g. scans started from tests
        // or exports); ignore the send error.
        let _ = self.events.send(event);
    }

    fn emit_progress(&self, runtime: &ScanRuntime) {
        *runtime.last_progress_emit.lock() = Some(Instant::now());
        self.emit(ScanEvent::Progress {
            scan_id: runtime.id.clone(),
            data: runtime.progress(),
        });
    }

    fn emit_progress_throttled(&self, runtime: &ScanRuntime) {
        let now = Instant::now();
        {
            let mut last = runtime.last_progress_emit.lock();
            if let Some(previous) = *last {
                if now.saturating_duration_since(previous) < PROGRESS_EMIT_INTERVAL {
                    return;
                }
            }
            *last = Some(now);
        }
        self.emit(ScanEvent::Progress {
            scan_id: runtime.id.clone(),
            data: runtime.progress(),
        });
    }

    fn emit_result(&self, runtime: &ScanRuntime, index: usize, replaced: bool, data: SiteResult) {
        self.emit(ScanEvent::Result {
            scan_id: runtime.id.clone(),
            index,
            replaced,
            data,
        });
    }

    // --------------------------------------------------------------- pruning

    fn prune_runtimes(&self) {
        let now = Instant::now();
        let mut runtimes = self.runtimes.lock();
        let mut finished: Vec<(String, Instant)> = runtimes
            .iter()
            .filter_map(|(scan_id, runtime)| {
                let state = runtime.state.lock();
                let finished = state.finished_monotonic?;
                if is_active(&state.status) {
                    None
                } else {
                    Some((scan_id.clone(), finished))
                }
            })
            .collect();
        finished.sort_by_key(|(_, finished_at)| *finished_at);
        let excess = finished.len().saturating_sub(MAX_FINISHED_RUNTIMES);
        for (index, (scan_id, finished_at)) in finished.into_iter().enumerate() {
            let age = now.saturating_duration_since(finished_at);
            if index < excess || age.as_secs_f64() > FINISHED_RUNTIME_TTL_SECONDS {
                runtimes.remove(&scan_id);
            }
        }
    }
}

/// Wait for a worker pool until all workers finish, the scan is cancelled, or
/// the deadline passes. On cancellation/deadline the stop token is triggered
/// and the remaining workers are drained so any partial save they are awaiting
/// completes before the scan is finalized.
async fn supervise_pool(
    set: &mut JoinSet<()>,
    runtime: &ScanRuntime,
    stop: &CancellationToken,
    deadline: Instant,
) -> bool {
    let sleep = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
    tokio::pin!(sleep);
    let mut deadline_hit = false;
    loop {
        tokio::select! {
            biased;
            _ = runtime.cancel.cancelled() => {
                stop.cancel();
                break;
            }
            joined = set.join_next() => {
                match joined {
                    Some(_) => {
                        if set.is_empty() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            _ = &mut sleep => {
                deadline_hit = true;
                stop.cancel();
                break;
            }
        }
    }
    while set.join_next().await.is_some() {}
    deadline_hit
}

/// Scan snapshot helper used by the exported engine API.
impl Engine {
    /// Return the live runtime snapshot or the persisted scan detail.
    pub async fn get_scan_detail(&self, scan_id: &str) -> Result<Option<ScanDetail>, EngineError> {
        if let Some(runtime) = self.get(scan_id) {
            return Ok(Some(runtime.detail()));
        }
        Ok(self.storage.get_scan(scan_id).await?)
    }
}

#[cfg(test)]
mod tests;

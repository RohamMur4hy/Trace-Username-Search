//! Trace desktop local HTTP + WebSocket server.
//!
//! The desktop shell is intentionally thin: every domain rule lives in the
//! Rust workspace crates. The shell only resolves app paths, adapts the
//! existing command request/response shapes for HTTP, serves a WebSocket
//! fan-out for the engine's `ScanEvent` broadcast, and shuts the engine down
//! cleanly when the Electron host exits.
//!
//! Local data layout:
//! - Windows: `%LOCALAPPDATA%\Trace\trace.db` (SQLite database) and
//!   `%APPDATA%\Trace\{secrets.dat,providers.json}` (encrypted credentials and
//!   custom providers).
//! - Linux: `$XDG_DATA_HOME/Trace/trace.db` (or `~/.local/share/Trace/trace.db`)
//!   and `$XDG_CONFIG_HOME/Trace/{secrets.dat,secrets.key,providers.json}` (or
//!   `~/.config/Trace/...`).
//!
//! The Electron main process passes the resolved data directories through
//! `TRACE_LOCAL_DATA_DIR` / `TRACE_ROAMING_DATA_DIR`; the environment fallback
//! keeps direct standalone runs identical to the Electron shell.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Request, State,
    },
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::future::IntoFuture;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowOrigin, CorsLayer};
use trace_core::{AppSettings, DashboardStats, ScanDetail, ScanSummary, SearchCredentials};
use trace_engine::{build_http_client, Engine, EngineConfig, EngineDefaults, ScanRequest};
use trace_providers::{Catalog, CatalogPayload, CatalogStats};
use trace_report::{export_scan as render_export, ExportFormat};
use trace_search::ProviderStatus;
use trace_security::SecretStore;
use trace_storage::{ScanFilter, Storage};

const APP_NAME: &str = "Trace";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_CONCURRENCY: usize = trace_engine::MAX_CONCURRENCY;
const DEFAULT_CACHE_PRUNE_SECONDS: u64 = trace_engine::CACHE_TTL_SECONDS;

/// Shared application state managed by the server.
pub struct AppState {
    engine: Arc<Engine>,
    secrets: SecretStore,
    custom_providers_path: PathBuf,
    db_path: PathBuf,
    /// Serializes settings/credential/catalog mutations so concurrent windows or
    /// rapid commands cannot interleave writes to the same files.
    admin_lock: tokio::sync::Mutex<()>,
    /// Last settings snapshot loaded from or saved to SQLite.
    settings: RwLock<AppSettings>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub catalog: CatalogStats,
    pub providers: ProviderStatus,
    pub active_scans: usize,
    pub concurrency_default: usize,
    pub concurrency_max: usize,
}

#[derive(Debug, Deserialize)]
pub struct CreateScanPayload {
    pub username: String,
    pub mode: String,
    #[serde(default)]
    pub include_search: bool,
    #[serde(default)]
    pub concurrency: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct CreateScanResponse {
    pub id: String,
    pub username: String,
    pub mode: String,
    pub status: String,
    pub total: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ListScansFilters {
    pub q: Option<String>,
    pub status: Option<String>,
    pub mode: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct ScanListResponse {
    pub scans: Vec<ScanSummary>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Serialize)]
pub struct OkResponse {
    pub ok: bool,
}

#[derive(Debug, Serialize)]
pub struct DeleteAllResponse {
    pub ok: bool,
    pub deleted: i64,
}

#[derive(Debug, Serialize)]
pub struct ExportResponse {
    pub saved: bool,
    pub path: Option<String>,
    pub filename: String,
}

#[derive(Debug, Serialize)]
pub struct CustomProvidersResponse {
    pub json: String,
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct PruneCacheResponse {
    pub deleted: usize,
}

fn app_dirs() -> (PathBuf, PathBuf) {
    let local_override = std::env::var_os("TRACE_LOCAL_DATA_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let roaming_override = std::env::var_os("TRACE_ROAMING_DATA_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let (default_local, default_roaming) = default_data_bases();
    (
        local_override.unwrap_or_else(|| default_local.join("Trace")),
        roaming_override.unwrap_or_else(|| default_roaming.join("Trace")),
    )
}

#[cfg(windows)]
fn default_data_bases() -> (PathBuf, PathBuf) {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| local.clone());
    (local, roaming)
}

#[cfg(target_os = "linux")]
fn default_data_bases() -> (PathBuf, PathBuf) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let local = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|path| path.join(".local").join("share")))
        .unwrap_or_else(std::env::temp_dir);
    let roaming = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|path| path.join(".config")))
        .unwrap_or_else(|| local.clone());
    (local, roaming)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn default_data_bases() -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir();
    (base.clone(), base)
}

fn read_custom_sites(path: &Path) -> Vec<trace_core::Site> {
    match fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => match Catalog::parse_custom(&text) {
            Ok(sites) => sites,
            Err(error) => {
                eprintln!(
                    "Trace: ignoring invalid custom providers file {}: {error}",
                    path.display()
                );
                Vec::new()
            }
        },
        _ => Vec::new(),
    }
}

fn error_message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

// ------------------------------------------------------------------- commands

fn health(state: &AppState) -> HealthResponse {
    let settings = state.settings.read().clone();
    HealthResponse {
        status: "ok",
        name: APP_NAME,
        version: APP_VERSION,
        catalog: state.engine.catalog_stats(),
        providers: state.engine.search_status(),
        active_scans: state.engine.active_scan_count(),
        concurrency_default: settings.concurrency as usize,
        concurrency_max: MAX_CONCURRENCY,
    }
}

fn catalog(state: &AppState) -> CatalogPayload {
    state.engine.catalog_payload()
}

fn providers(state: &AppState) -> ProviderStatus {
    state.engine.search_status()
}

async fn create_scan(
    state: &AppState,
    payload: CreateScanPayload,
) -> Result<CreateScanResponse, String> {
    let request = ScanRequest::new(payload.username, payload.mode, payload.include_search)
        .with_concurrency(payload.concurrency);
    let runtime = state
        .engine
        .start(request)
        .await
        .map_err(|error| error.message())?;
    Ok(CreateScanResponse {
        id: runtime.id.clone(),
        username: runtime.username.clone(),
        mode: runtime.mode.clone(),
        status: runtime.status(),
        total: runtime.progress().total,
    })
}

async fn list_scans(
    state: &AppState,
    filters: Option<ListScansFilters>,
) -> Result<ScanListResponse, String> {
    let filters = filters.unwrap_or_default();
    let limit = filters.limit.unwrap_or(40).clamp(1, 200);
    let offset = filters.offset.unwrap_or(0).max(0);
    let sort = match filters.sort.as_deref() {
        Some("oldest") => "oldest",
        Some("found") => "found",
        _ => "newest",
    };
    let query = filters
        .q
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let status = filters
        .status
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let mode = filters
        .mode
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    let storage = state.engine.storage_handle();
    let row_filter = ScanFilter {
        query: query.clone(),
        status: status.clone(),
        mode: mode.clone(),
        sort: Some(sort.to_string()),
        limit: Some(limit),
        offset: Some(offset),
    };
    let count_filter = ScanFilter {
        query,
        status,
        mode,
        ..ScanFilter::default()
    };

    let mut rows = storage
        .list_scans(row_filter)
        .await
        .map_err(error_message)?;
    for row in &mut rows {
        if let Some(runtime) = state.engine.get(&row.id) {
            let live = runtime.detail();
            row.status = live.status;
            row.total = live.total;
            row.completed = live.completed;
            row.found_count = live.found_count;
            row.possible_count = live.possible_count;
            row.finished_at = live.finished_at;
        }
    }
    let total = storage
        .count_scans(count_filter)
        .await
        .map_err(error_message)?;
    Ok(ScanListResponse {
        scans: rows,
        total,
        limit,
        offset,
    })
}

async fn get_scan(state: &AppState, scan_id: String) -> Result<ScanDetail, String> {
    state
        .engine
        .get_scan_detail(&scan_id)
        .await
        .map_err(|error| error.message())?
        .ok_or_else(|| "Scan not found".to_string())
}

async fn cancel_scan(state: &AppState, scan_id: String) -> Result<OkResponse, String> {
    if state.engine.cancel(&scan_id).await {
        Ok(OkResponse { ok: true })
    } else {
        Err("Active scan not found".to_string())
    }
}

async fn delete_scan(state: &AppState, scan_id: String) -> Result<OkResponse, String> {
    let deleted = state
        .engine
        .delete_scan(&scan_id)
        .await
        .map_err(|error| error.message())?;
    if deleted {
        Ok(OkResponse { ok: true })
    } else {
        Err("Scan not found".to_string())
    }
}

async fn delete_all_scans(state: &AppState) -> Result<DeleteAllResponse, String> {
    let deleted = state
        .engine
        .delete_all_scans()
        .await
        .map_err(|error| error.message())?;
    Ok(DeleteAllResponse { ok: true, deleted })
}

async fn export_scan(
    state: &AppState,
    scan_id: String,
    format: String,
    path: Option<String>,
) -> Result<ExportResponse, String> {
    let format = ExportFormat::parse(&format).map_err(error_message)?;
    let scan = state
        .engine
        .get_scan_detail(&scan_id)
        .await
        .map_err(|error| error.message())?
        .ok_or_else(|| "Scan not found".to_string())?;
    let report = render_export(&scan, format).map_err(error_message)?;
    let target = path
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let Some(target) = target else {
        return Ok(ExportResponse {
            saved: false,
            path: None,
            filename: report.filename,
        });
    };
    let target = PathBuf::from(target);
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(error_message)?;
        }
    }
    fs::write(&target, &report.content).map_err(error_message)?;
    Ok(ExportResponse {
        saved: true,
        path: Some(target.to_string_lossy().into_owned()),
        filename: report.filename,
    })
}

async fn load_settings(state: &AppState) -> Result<AppSettings, String> {
    let settings = state
        .engine
        .storage_handle()
        .load_settings()
        .await
        .map_err(error_message)?;
    *state.settings.write() = settings.clone();
    Ok(settings)
}

async fn save_settings(state: &AppState, settings: AppSettings) -> Result<AppSettings, String> {
    let _guard = state.admin_lock.lock().await;
    let saved = state
        .engine
        .storage_handle()
        .save_settings(&settings)
        .await
        .map_err(error_message)?;
    state.engine.set_defaults(EngineDefaults::from(&saved));
    *state.settings.write() = saved.clone();
    Ok(saved)
}

fn load_credentials(state: &AppState) -> Result<SearchCredentials, String> {
    match state.secrets.load() {
        Ok(Some(credentials)) => Ok(credentials.normalized()),
        Ok(None) => Ok(SearchCredentials::default()),
        Err(error) => Err(format!("Could not read saved credentials: {error}")),
    }
}

async fn save_credentials(
    state: &AppState,
    credentials: SearchCredentials,
) -> Result<ProviderStatus, String> {
    let _guard = state.admin_lock.lock().await;
    let clean = credentials.normalized();
    if clean.configured() {
        state.secrets.save(&clean).map_err(error_message)?;
    } else {
        state.secrets.delete().map_err(error_message)?;
    }
    state.engine.set_search_credentials(clean);
    Ok(state.engine.search_status())
}

async fn get_custom_providers(state: &AppState) -> Result<CustomProvidersResponse, String> {
    let path = &state.custom_providers_path;
    let json = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read custom providers: {error}")),
    };
    let count = if json.trim().is_empty() {
        0
    } else {
        Catalog::parse_custom(&json).map_err(error_message)?.len()
    };
    Ok(CustomProvidersResponse { json, count })
}

async fn save_custom_providers(state: &AppState, json: String) -> Result<CatalogPayload, String> {
    let _guard = state.admin_lock.lock().await;
    let builtin = Catalog::builtin().map_err(error_message)?;
    let trimmed = json.trim();
    let merged = if trimmed.is_empty() {
        match fs::remove_file(&state.custom_providers_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not remove custom providers: {error}")),
        }
        builtin
    } else {
        let sites = Catalog::parse_custom(trimmed).map_err(error_message)?;
        if let Some(parent) = state.custom_providers_path.parent() {
            fs::create_dir_all(parent).map_err(error_message)?;
        }
        fs::write(&state.custom_providers_path, trimmed).map_err(error_message)?;
        builtin.with_custom(&sites)
    };
    state.engine.replace_catalog(merged.clone());
    Ok(merged.payload())
}

async fn prune_cache(
    state: &AppState,
    max_age_seconds: Option<u64>,
) -> Result<PruneCacheResponse, String> {
    let deleted = state
        .engine
        .storage_handle()
        .prune_cache(max_age_seconds.unwrap_or(DEFAULT_CACHE_PRUNE_SECONDS))
        .await
        .map_err(error_message)?;
    Ok(PruneCacheResponse { deleted })
}

async fn dashboard_stats(state: &AppState) -> Result<DashboardStats, String> {
    state
        .engine
        .storage_handle()
        .dashboard_stats()
        .await
        .map_err(error_message)
}

fn app_info(state: &AppState) -> AppInfoResponse {
    AppInfoResponse {
        version: APP_VERSION.to_string(),
        db_path: state.db_path.to_string_lossy().into_owned(),
        secrets_path: state.secrets.path().to_string_lossy().into_owned(),
        custom_providers_path: state.custom_providers_path.to_string_lossy().into_owned(),
        migration: state.engine.storage_handle().migration_report(),
    }
}

#[derive(Debug, Serialize)]
pub struct AppInfoResponse {
    pub version: String,
    pub db_path: String,
    pub secrets_path: String,
    pub custom_providers_path: String,
    pub migration: Option<trace_storage::MigrationReport>,
}

// ------------------------------------------------------------- transport types

#[derive(Debug, Deserialize)]
struct CreateScanArgs {
    payload: CreateScanPayload,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ListScansArgs {
    filters: Option<ListScansFilters>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScanIdArgs {
    scan_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportScanArgs {
    scan_id: String,
    format: String,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SaveSettingsArgs {
    settings: AppSettings,
}

#[derive(Debug, Deserialize)]
struct SaveCredentialsArgs {
    credentials: SearchCredentials,
}

#[derive(Debug, Deserialize)]
struct SaveCustomProvidersArgs {
    json: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PruneCacheArgs {
    max_age_seconds: Option<u64>,
}

type ApiResult<T> = Result<Json<T>, (StatusCode, String)>;

fn api_error(message: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, message)
}

// ---------------------------------------------------------------- HTTP handlers

async fn health_http(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    Json(health(&state))
}

async fn catalog_http(State(state): State<Arc<AppState>>) -> Json<CatalogPayload> {
    Json(catalog(&state))
}

async fn providers_http(State(state): State<Arc<AppState>>) -> Json<ProviderStatus> {
    Json(providers(&state))
}

async fn create_scan_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<CreateScanArgs>,
) -> ApiResult<CreateScanResponse> {
    create_scan(&state, args.payload)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn list_scans_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<ListScansArgs>,
) -> ApiResult<ScanListResponse> {
    list_scans(&state, args.filters)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn get_scan_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<ScanIdArgs>,
) -> ApiResult<ScanDetail> {
    get_scan(&state, args.scan_id)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn cancel_scan_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<ScanIdArgs>,
) -> ApiResult<OkResponse> {
    cancel_scan(&state, args.scan_id)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn delete_scan_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<ScanIdArgs>,
) -> ApiResult<OkResponse> {
    delete_scan(&state, args.scan_id)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn delete_all_scans_http(State(state): State<Arc<AppState>>) -> ApiResult<DeleteAllResponse> {
    delete_all_scans(&state).await.map(Json).map_err(api_error)
}

async fn export_scan_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<ExportScanArgs>,
) -> ApiResult<ExportResponse> {
    export_scan(&state, args.scan_id, args.format, args.path)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn load_settings_http(State(state): State<Arc<AppState>>) -> ApiResult<AppSettings> {
    load_settings(&state).await.map(Json).map_err(api_error)
}

async fn save_settings_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<SaveSettingsArgs>,
) -> ApiResult<AppSettings> {
    save_settings(&state, args.settings)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn load_credentials_http(State(state): State<Arc<AppState>>) -> ApiResult<SearchCredentials> {
    load_credentials(&state).map(Json).map_err(api_error)
}

async fn save_credentials_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<SaveCredentialsArgs>,
) -> ApiResult<ProviderStatus> {
    save_credentials(&state, args.credentials)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn get_custom_providers_http(
    State(state): State<Arc<AppState>>,
) -> ApiResult<CustomProvidersResponse> {
    get_custom_providers(&state)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn save_custom_providers_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<SaveCustomProvidersArgs>,
) -> ApiResult<CatalogPayload> {
    save_custom_providers(&state, args.json)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn prune_cache_http(
    State(state): State<Arc<AppState>>,
    Json(args): Json<PruneCacheArgs>,
) -> ApiResult<PruneCacheResponse> {
    prune_cache(&state, args.max_age_seconds)
        .await
        .map(Json)
        .map_err(api_error)
}

async fn dashboard_stats_http(State(state): State<Arc<AppState>>) -> ApiResult<DashboardStats> {
    dashboard_stats(&state).await.map(Json).map_err(api_error)
}

async fn app_info_http(State(state): State<Arc<AppState>>) -> Json<AppInfoResponse> {
    Json(app_info(&state))
}

fn api_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/health", post(health_http))
        .route("/catalog", post(catalog_http))
        .route("/providers", post(providers_http))
        .route("/create_scan", post(create_scan_http))
        .route("/list_scans", post(list_scans_http))
        .route("/get_scan", post(get_scan_http))
        .route("/cancel_scan", post(cancel_scan_http))
        .route("/delete_scan", post(delete_scan_http))
        .route("/delete_all_scans", post(delete_all_scans_http))
        .route("/export_scan", post(export_scan_http))
        .route("/load_settings", post(load_settings_http))
        .route("/save_settings", post(save_settings_http))
        .route("/load_credentials", post(load_credentials_http))
        .route("/save_credentials", post(save_credentials_http))
        .route("/get_custom_providers", post(get_custom_providers_http))
        .route("/save_custom_providers", post(save_custom_providers_http))
        .route("/prune_cache", post(prune_cache_http))
        .route("/dashboard_stats", post(dashboard_stats_http))
        .route("/app_info", post(app_info_http))
}

// -------------------------------------------------------- WebSocket scan events

struct EventHub {
    clients: Mutex<HashMap<u64, mpsc::UnboundedSender<String>>>,
    next_id: AtomicU64,
}

impl EventHub {
    fn new() -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    fn subscribe(&self) -> (u64, mpsc::UnboundedReceiver<String>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.clients.lock().insert(id, sender);
        (id, receiver)
    }

    fn unsubscribe(&self, id: u64) {
        self.clients.lock().remove(&id);
    }

    /// Fan out one serialized event to every connected client. Each client has
    /// its own unbounded queue, so a slow client never causes the hub to drop
    /// events for other clients (and never silently drops its own events).
    fn broadcast(&self, payload: String) {
        let mut clients = self.clients.lock();
        clients.retain(|_, sender| sender.send(payload.clone()).is_ok());
    }

    fn close_all(&self) {
        self.clients.lock().clear();
    }
}

#[derive(Clone)]
struct WsState {
    hub: Arc<EventHub>,
    shutdown: CancellationToken,
}

fn ws_router() -> Router<WsState> {
    Router::new()
        .route("/ws/scan-events", get(scan_events_ws))
        .route("/shutdown", post(shutdown_http))
}

async fn scan_events_ws(ws: WebSocketUpgrade, State(ws_state): State<WsState>) -> Response {
    // Register before upgrading so an event emitted immediately after the
    // WebSocket opens is queued for this client rather than lost.
    let (client_id, receiver) = ws_state.hub.subscribe();
    let hub = Arc::clone(&ws_state.hub);
    let shutdown = ws_state.shutdown.clone();
    ws.on_upgrade(move |socket| handle_socket(socket, hub, client_id, receiver, shutdown))
}

async fn handle_socket(
    socket: WebSocket,
    hub: Arc<EventHub>,
    client_id: u64,
    mut receiver: mpsc::UnboundedReceiver<String>,
    shutdown: CancellationToken,
) {
    let (mut sender, mut incoming) = socket.split();
    let mut send_task = tokio::spawn(async move {
        while let Some(payload) = receiver.recv().await {
            if sender.send(Message::Text(payload.into())).await.is_err() {
                break;
            }
        }
        let _ = sender.close().await;
    });

    let read_task = async {
        loop {
            match incoming.next().await {
                Some(Ok(Message::Close(_))) | None => break,
                Some(Ok(_)) => {}
                Some(Err(_)) => break,
            }
        }
    };

    tokio::select! {
        _ = shutdown.cancelled() => {}
        _ = read_task => {}
        _ = &mut send_task => {}
    }

    hub.unsubscribe(client_id);
    send_task.abort();
}

/// When Electron launches the server it passes a random per-launch token.
/// Every browser/HTTP request must present it as `X-Trace-Token` (commands) or
/// `?token=` (WebSocket upgrades), so other local pages cannot call the API.
/// Standalone runs without `TRACE_SERVER_TOKEN` keep the old local behavior.
async fn require_auth(State(expected): State<String>, request: Request, next: Next) -> Response {
    if expected.is_empty() || request.method() == Method::OPTIONS {
        return next.run(request).await;
    }
    let header_token = request
        .headers()
        .get("x-trace-token")
        .and_then(|value| value.to_str().ok());
    let query_token = request.uri().query().and_then(|query| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == "token").then_some(value)
        })
    });
    match header_token.or(query_token) {
        Some(token) if token == expected => next.run(request).await,
        _ => (StatusCode::UNAUTHORIZED, "Unauthorized").into_response(),
    }
}

/// Only the Electron app shell (and the Vite dev origin) may call the API
/// from a browser context. Combined with the per-launch token this keeps
/// arbitrary websites from reaching the localhost server.
fn cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::list([
            HeaderValue::from_static("trace://app"),
            HeaderValue::from_static("http://127.0.0.1:1420"),
            HeaderValue::from_static("http://localhost:1420"),
        ]))
        .allow_methods([Method::POST])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-trace-token"),
        ])
}

async fn shutdown_http(State(ws_state): State<WsState>) -> Json<OkResponse> {
    ws_state.shutdown.cancel();
    Json(OkResponse { ok: true })
}

fn spawn_forwarder(engine: Arc<Engine>, hub: Arc<EventHub>) {
    // Keep the engine's internal broadcast subscription exactly as-is; only
    // the delivery mechanism changes from AppHandle::emit to a WS fan-out.
    let mut receiver = engine.subscribe();
    tokio::spawn(async move {
        loop {
            match receiver.recv().await {
                Ok(event) => match serde_json::to_string(&event) {
                    Ok(payload) => hub.broadcast(payload),
                    Err(error) => {
                        eprintln!("Trace: failed to serialize scan event: {error}");
                    }
                },
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    eprintln!("Trace: scan event listener lagged, skipped {skipped} events");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

// ---------------------------------------------------------------- app startup

async fn build_state() -> Result<Arc<AppState>, Box<dyn std::error::Error>> {
    let (local_dir, roaming_dir) = app_dirs();
    fs::create_dir_all(&local_dir)?;
    fs::create_dir_all(&roaming_dir)?;

    let db_path = local_dir.join("trace.db");
    let secrets_path = roaming_dir.join("secrets.dat");
    let custom_providers_path = roaming_dir.join("providers.json");

    let storage = Storage::open(&db_path)?;
    let settings = storage
        .load_settings()
        .await
        .unwrap_or_default()
        .sanitized();

    let builtin = Catalog::builtin()?;
    let custom_sites = read_custom_sites(&custom_providers_path);
    let catalog = if custom_sites.is_empty() {
        builtin
    } else {
        builtin.with_custom(&custom_sites)
    };

    let secrets = SecretStore::new(&secrets_path);
    let credentials = match secrets.load() {
        Ok(Some(credentials)) => credentials,
        Ok(None) => SearchCredentials::default(),
        Err(error) => {
            eprintln!(
                "Trace: could not decrypt saved search credentials ({}): {error}",
                secrets_path.display()
            );
            SearchCredentials::default()
        }
    };

    let client = build_http_client();
    let search = trace_search::SearchService::new(client.clone(), credentials);
    let engine = Engine::with_config(
        catalog,
        storage,
        search,
        client,
        EngineConfig {
            defaults: EngineDefaults::from(&settings),
            ..EngineConfig::default()
        },
    );

    Ok(Arc::new(AppState {
        engine: Arc::clone(&engine),
        secrets,
        custom_providers_path,
        db_path,
        admin_lock: tokio::sync::Mutex::new(()),
        settings: RwLock::new(settings),
    }))
}

fn spawn_shutdown_sources(shutdown: CancellationToken) {
    // Parent process (Electron) shutting down its stdin pipe triggers exit.
    // Use a detached OS thread rather than tokio's blocking pool so a still-open
    // stdin pipe can never keep the runtime alive after shutdown completes.
    let token = shutdown.clone();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut handle = stdin.lock();
        let mut buffer = [0u8; 256];
        loop {
            match handle.read(&mut buffer) {
                Ok(0) | Err(_) => {
                    token.cancel();
                    break;
                }
                Ok(_) => {}
            }
        }
    });

    let token = shutdown.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            token.cancel();
        }
    });

    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let token = shutdown.clone();
        tokio::spawn(async move {
            if let Ok(mut terminate) = signal(SignalKind::terminate()) {
                terminate.recv().await;
                token.cancel();
            }
        });
    }
}

/// Run the local Trace server until shutdown is requested.
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state().await?;
    let hub = Arc::new(EventHub::new());
    let shutdown = CancellationToken::new();

    spawn_forwarder(Arc::clone(&state.engine), Arc::clone(&hub));
    spawn_shutdown_sources(shutdown.clone());

    {
        let hub = Arc::clone(&hub);
        let token = shutdown.clone();
        tokio::spawn(async move {
            token.cancelled().await;
            hub.close_all();
        });
    }

    let ws_state = WsState {
        hub: Arc::clone(&hub),
        shutdown: shutdown.clone(),
    };
    let server_token = std::env::var("TRACE_SERVER_TOKEN").unwrap_or_default();
    let app = Router::new()
        .merge(api_router().with_state(Arc::clone(&state)))
        .merge(ws_router().with_state(ws_state))
        .layer(middleware::from_fn_with_state(server_token, require_auth))
        .layer(cors_layer());

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    println!("TRACE_PORT:{port}");
    std::io::stdout().flush()?;

    let serve_token = shutdown.clone();
    let serve_future = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            serve_token.cancelled().await;
        })
        .into_future();
    tokio::pin!(serve_future);
    let serve_result = tokio::select! {
        result = &mut serve_future => result,
        _ = shutdown.cancelled() => {
            // Let active connections finish/close, but never let an idle
            // keep-alive connection hold process shutdown open indefinitely.
            match tokio::time::timeout(Duration::from_millis(500), &mut serve_future).await {
                Ok(result) => result,
                Err(_) => Ok(()),
            }
        }
    };

    // Mirror the legacy desktop shell's exit shutdown path.
    state.engine.shutdown().await;
    serve_result?;
    Ok(())
}

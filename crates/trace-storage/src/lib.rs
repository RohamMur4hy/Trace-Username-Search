//! SQLite storage for Trace.
//!
//! The schema is normalized (scans, per-result rows, web results, cache,
//! provider health, settings, search usage) while preserving compatibility with
//! the legacy v1 `scans.payload` database. Opening a legacy database takes a
//! timestamped backup first, then migrates rows in a single transaction.

use chrono::{SecondsFormat, Utc};
use parking_lot::{Mutex, RwLock};
use rusqlite::backup::Backup;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use trace_core::{
    AppSettings, DashboardStats, ProviderHealth, ProviderOutcome, ScanDetail, ScanSummary,
    SearchUsage, SiteResult, WebResult,
};

pub const SCHEMA_VERSION: i64 = 2;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("storage error: {0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// Summary of what happened when the database was opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MigrationReport {
    pub migrated: bool,
    pub backup_path: Option<String>,
    pub source_scans: usize,
    pub migrated_scans: usize,
    pub fallback_payloads: usize,
}

/// Filters and pagination for scan history queries.
#[derive(Debug, Clone, Default)]
pub struct ScanFilter {
    pub query: Option<String>,
    pub status: Option<String>,
    pub mode: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

struct Inner {
    path: PathBuf,
    conn: Mutex<Connection>,
    migration: RwLock<Option<MigrationReport>>,
}

/// Cloneable, thread-safe SQLite handle. Public methods run on Tokio's
/// blocking worker pool so async callers never block the UI runtime.
#[derive(Clone)]
pub struct Storage {
    inner: Arc<Inner>,
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn utc_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false)
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS scans (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    mode TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    total INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    found_count INTEGER NOT NULL DEFAULT 0,
    possible_count INTEGER NOT NULL DEFAULT 0,
    elapsed_seconds REAL NOT NULL DEFAULT 0,
    deadline_exceeded INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    search_error TEXT,
    config_json TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS scan_results (
    scan_id TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    site_id TEXT NOT NULL,
    status TEXT NOT NULL,
    confidence INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (scan_id, position)
);
CREATE INDEX IF NOT EXISTS idx_scan_results_scan_status ON scan_results(scan_id, status);
CREATE INDEX IF NOT EXISTS idx_scan_results_site ON scan_results(site_id);
CREATE TABLE IF NOT EXISTS scan_web_results (
    scan_id TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    url TEXT NOT NULL DEFAULT '',
    domain TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    snippet TEXT NOT NULL DEFAULT '',
    engine TEXT NOT NULL DEFAULT '',
    payload_json TEXT NOT NULL,
    PRIMARY KEY (scan_id, position)
);
CREATE TABLE IF NOT EXISTS cache (
    key TEXT PRIMARY KEY,
    payload TEXT NOT NULL,
    created_at REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cache_created ON cache(created_at);
CREATE TABLE IF NOT EXISTS provider_health (
    site_id TEXT PRIMARY KEY,
    success INTEGER NOT NULL DEFAULT 0,
    failure INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0,
    not_found INTEGER NOT NULL DEFAULT 0,
    found INTEGER NOT NULL DEFAULT 0,
    last_status TEXT,
    last_error TEXT,
    last_checked TEXT,
    cooldown_until REAL NOT NULL DEFAULT 0,
    last_elapsed_ms INTEGER NOT NULL DEFAULT 0,
    consecutive_failures INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS search_usage (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    queries INTEGER NOT NULL DEFAULT 0,
    results INTEGER NOT NULL DEFAULT 0,
    errors INTEGER NOT NULL DEFAULT 0,
    last_query_at TEXT,
    last_error TEXT
);
CREATE INDEX IF NOT EXISTS idx_scans_created ON scans(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_scans_status ON scans(status);
CREATE INDEX IF NOT EXISTS idx_scans_mode ON scans(mode);
"#;

impl Storage {
    /// Open (and if necessary create or migrate) a file-backed database.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut conn = Connection::open(&path)?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
        )?;

        let has_scans_table = table_exists(&conn, "scans")?;
        let scan_columns = if has_scans_table {
            table_columns(&conn, "scans")?
        } else {
            Vec::new()
        };
        let is_legacy = scan_columns.iter().any(|column| column == "payload");

        let migration = if is_legacy {
            let report = migrate_legacy(&mut conn, &path)?;
            Some(report)
        } else {
            conn.execute_batch(SCHEMA_SQL)?;
            let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
            if version < SCHEMA_VERSION {
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            None
        };
        // Any scan that was running when the process died can no longer make
        // progress. Keep partial results, but do not advertise it as live.
        conn.execute(
            "UPDATE scans SET status = 'interrupted' WHERE status IN ('queued','running','searching')",
            [],
        )?;
        Ok(Self {
            inner: Arc::new(Inner {
                path,
                conn: Mutex::new(conn),
                migration: RwLock::new(migration),
            }),
        })
    }

    /// Open a fresh in-memory database (tests and ephemeral tools).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        conn.execute_batch(SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self {
            inner: Arc::new(Inner {
                path: PathBuf::new(),
                conn: Mutex::new(conn),
                migration: RwLock::new(None),
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    pub fn migration_report(&self) -> Option<MigrationReport> {
        self.inner.migration.read().clone()
    }

    async fn with_conn<T, F>(&self, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = inner.conn.lock();
            operation(&mut conn)
        })
        .await
        .map_err(|error| StorageError::Other(format!("storage worker failed: {error}")))?
    }

    // ------------------------------------------------------------------ scans

    pub async fn save_scan(&self, scan: &ScanDetail) -> Result<()> {
        self.save_scan_owned(scan.clone()).await
    }

    /// Save an owned scan snapshot without cloning it again for the blocking
    /// storage worker.
    pub async fn save_scan_owned(&self, scan: ScanDetail) -> Result<()> {
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            write_scan(&tx, &scan)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Persist scan metadata and append only the results that were not part of
    /// an earlier partial save. `scan.results` must contain the entries that
    /// start at `start_position` (already persisted rows are left untouched).
    pub async fn save_scan_incremental(
        &self,
        scan: ScanDetail,
        start_position: usize,
    ) -> Result<()> {
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            write_scan_meta(&tx, &scan)?;
            tx.execute(
                "DELETE FROM scan_web_results WHERE scan_id = ?1",
                params![scan.id],
            )?;
            insert_scan_results(&tx, &scan.id, &scan.results, start_position)?;
            insert_scan_web_results(&tx, &scan.id, &scan.web_results)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn get_scan(&self, scan_id: &str) -> Result<Option<ScanDetail>> {
        let scan_id = scan_id.to_string();
        self.with_conn(move |conn| {
            let scan = conn
                .query_row(
                    "SELECT id, username, mode, status, created_at, finished_at, total, completed,
                            found_count, possible_count, elapsed_seconds, deadline_exceeded,
                            error, search_error, config_json
                     FROM scans WHERE id = ?1",
                    params![scan_id],
                    |row| {
                        let config_json: String = row.get(14)?;
                        Ok(ScanDetail {
                            id: row.get(0)?,
                            username: row.get(1)?,
                            mode: row.get(2)?,
                            status: row.get(3)?,
                            created_at: row.get(4)?,
                            finished_at: row.get(5)?,
                            total: row.get(6)?,
                            completed: row.get(7)?,
                            found_count: row.get(8)?,
                            possible_count: row.get(9)?,
                            elapsed_seconds: row.get(10)?,
                            deadline_exceeded: row.get::<_, i64>(11)? != 0,
                            error: row.get(12)?,
                            search_error: row.get(13)?,
                            config: serde_json::from_str(&config_json)
                                .unwrap_or_else(|_| serde_json::json!({})),
                            saved: true,
                            ..ScanDetail::default()
                        })
                    },
                )
                .optional()?;
            let Some(mut scan) = scan else {
                return Ok(None);
            };
            {
                let mut stmt = conn.prepare(
                    "SELECT payload_json FROM scan_results WHERE scan_id = ?1 ORDER BY position ASC",
                )?;
                let rows = stmt.query_map(params![scan_id], |row| row.get::<_, String>(0))?;
                for row in rows {
                    if let Ok(result) = serde_json::from_str::<SiteResult>(&row?) {
                        scan.results.push(result);
                    }
                }
            }
            {
                let mut stmt = conn.prepare(
                    "SELECT payload_json FROM scan_web_results WHERE scan_id = ?1 ORDER BY position ASC",
                )?;
                let rows = stmt.query_map(params![scan_id], |row| row.get::<_, String>(0))?;
                for row in rows {
                    if let Ok(result) = serde_json::from_str::<WebResult>(&row?) {
                        scan.web_results.push(result);
                    }
                }
            }
            scan.recompute_summary();
            Ok(Some(scan))
        })
        .await
    }

    pub async fn list_scans(&self, filter: ScanFilter) -> Result<Vec<ScanSummary>> {
        self.with_conn(move |conn| {
            let (where_sql, mut values) = build_scan_filters(&filter);
            let order_by = match filter.sort.as_deref().unwrap_or("newest") {
                "oldest" => "created_at ASC",
                "found" => "found_count DESC, created_at DESC",
                _ => "created_at DESC",
            };
            let limit = filter.limit.unwrap_or(40).clamp(1, 200);
            let offset = filter.offset.unwrap_or(0).max(0);
            values.push(SqlValue::Integer(limit));
            values.push(SqlValue::Integer(offset));
            let sql = format!(
                "SELECT id, username, mode, status, created_at, finished_at, total, completed,
                        found_count, possible_count, elapsed_seconds
                 FROM scans{where_sql} ORDER BY {order_by} LIMIT ? OFFSET ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
                Ok(ScanSummary {
                    id: row.get(0)?,
                    username: row.get(1)?,
                    mode: row.get(2)?,
                    status: row.get(3)?,
                    created_at: row.get(4)?,
                    finished_at: row.get(5)?,
                    total: row.get(6)?,
                    completed: row.get(7)?,
                    found_count: row.get(8)?,
                    possible_count: row.get(9)?,
                    elapsed_seconds: row.get(10)?,
                    saved: true,
                })
            })?;
            let mut scans = Vec::new();
            for row in rows {
                scans.push(row?);
            }
            Ok(scans)
        })
        .await
    }

    pub async fn count_scans(&self, filter: ScanFilter) -> Result<i64> {
        self.with_conn(move |conn| {
            let (where_sql, values) = build_scan_filters(&filter);
            let sql = format!("SELECT COUNT(*) FROM scans{where_sql}");
            let count: i64 =
                conn.query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
            Ok(count)
        })
        .await
    }

    pub async fn delete_scan(&self, scan_id: &str) -> Result<bool> {
        let scan_id = scan_id.to_string();
        self.with_conn(move |conn| {
            let changed = conn.execute("DELETE FROM scans WHERE id = ?1", params![scan_id])?;
            Ok(changed > 0)
        })
        .await
    }

    pub async fn delete_all_scans(&self) -> Result<i64> {
        self.with_conn(move |conn| {
            let changed = conn.execute("DELETE FROM scans", [])?;
            Ok(changed as i64)
        })
        .await
    }

    // ------------------------------------------------------------------ cache

    /// Fetch a cached JSON value if it is newer than `ttl_seconds`.
    pub async fn get_cache<T>(&self, key: &str, ttl_seconds: u64) -> Result<Option<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let key = key.to_string();
        let cutoff = now_unix() - ttl_seconds as f64;
        self.with_conn(move |conn| {
            let payload: Option<String> = conn
                .query_row(
                    "SELECT payload FROM cache WHERE key = ?1 AND created_at >= ?2",
                    params![key, cutoff],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(payload) = payload else {
                return Ok(None);
            };
            Ok(serde_json::from_str::<T>(&payload).ok())
        })
        .await
    }

    pub async fn set_cache<T>(&self, key: &str, value: &T) -> Result<()>
    where
        T: Serialize + ?Sized,
    {
        let key = key.to_string();
        let payload = serde_json::to_string(value)?;
        let created_at = now_unix();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO cache (key, payload, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET payload = excluded.payload, created_at = excluded.created_at",
                params![key, payload, created_at],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn prune_cache(&self, max_age_seconds: u64) -> Result<usize> {
        let cutoff = now_unix() - max_age_seconds as f64;
        self.with_conn(move |conn| {
            let changed =
                conn.execute("DELETE FROM cache WHERE created_at < ?1", params![cutoff])?;
            Ok(changed)
        })
        .await
    }

    // --------------------------------------------------------- provider health

    pub async fn record_provider_outcome(
        &self,
        outcome: ProviderOutcome,
        cooldown_until: f64,
    ) -> Result<()> {
        self.record_provider_outcomes(vec![(outcome, cooldown_until)])
            .await
    }

    /// Persist a batch of provider outcomes in one transaction. Used at scan
    /// boundaries so a full 639-site scan does not issue hundreds of separate
    /// SQLite write transactions.
    pub async fn record_provider_outcomes(
        &self,
        outcomes: Vec<(ProviderOutcome, f64)>,
    ) -> Result<()> {
        if outcomes.is_empty() {
            return Ok(());
        }
        let checked_at = utc_now();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            for (outcome, cooldown_until) in &outcomes {
                apply_provider_outcome(&tx, outcome, *cooldown_until, &checked_at)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn list_provider_health(&self) -> Result<Vec<ProviderHealth>> {
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT site_id, success, failure, blocked, not_found, found, last_status,
                        last_error, last_checked, cooldown_until, last_elapsed_ms, consecutive_failures
                 FROM provider_health ORDER BY site_id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ProviderHealth {
                    site_id: row.get(0)?,
                    success: row.get(1)?,
                    failure: row.get(2)?,
                    blocked: row.get(3)?,
                    not_found: row.get(4)?,
                    found: row.get(5)?,
                    last_status: row.get(6)?,
                    last_error: row.get(7)?,
                    last_checked: row.get(8)?,
                    cooldown_until: row.get(9)?,
                    last_elapsed_ms: row.get(10)?,
                    consecutive_failures: row.get(11)?,
                })
            })?;
            let mut output = Vec::new();
            for row in rows {
                output.push(row?);
            }
            Ok(output)
        })
        .await
    }

    // ---------------------------------------------------------------- settings

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        self.with_conn(move |conn| {
            let value: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(value)
        })
        .await
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let key = key.to_string();
        let value = value.to_string();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn load_settings(&self) -> Result<AppSettings> {
        let Some(raw) = self.get_setting("app").await? else {
            return Ok(AppSettings::default());
        };
        let settings: AppSettings = serde_json::from_str(&raw).unwrap_or_default();
        Ok(settings.sanitized())
    }

    pub async fn save_settings(&self, settings: &AppSettings) -> Result<AppSettings> {
        let clean = settings.clone().sanitized();
        let json = serde_json::to_string(&clean)?;
        self.set_setting("app", &json).await?;
        Ok(clean)
    }

    // ----------------------------------------------------------- search usage

    pub async fn get_search_usage(&self) -> Result<SearchUsage> {
        self.with_conn(move |conn| {
            let usage = conn
                .query_row(
                    "SELECT queries, results, errors, last_query_at, last_error
                     FROM search_usage WHERE id = 1",
                    [],
                    |row| {
                        Ok(SearchUsage {
                            queries: row.get(0)?,
                            results: row.get(1)?,
                            errors: row.get(2)?,
                            last_query_at: row.get(3)?,
                            last_error: row.get(4)?,
                        })
                    },
                )
                .optional()?;
            Ok(usage.unwrap_or_default())
        })
        .await
    }

    /// Add one scan's search activity to the persisted usage counters.
    pub async fn record_search_usage(
        &self,
        queries: i64,
        results: i64,
        errors: i64,
        last_error: Option<String>,
    ) -> Result<()> {
        let at = utc_now();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO search_usage (id, queries, results, errors, last_query_at, last_error)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                    queries = queries + excluded.queries,
                    results = results + excluded.results,
                    errors = errors + excluded.errors,
                    last_query_at = excluded.last_query_at,
                    last_error = excluded.last_error",
                params![queries, results, errors, at, last_error],
            )?;
            Ok(())
        })
        .await
    }

    // --------------------------------------------------------------- dashboard

    pub async fn dashboard_stats(&self) -> Result<DashboardStats> {
        let path = self.inner.path.clone();
        self.with_conn(move |conn| {
            let mut stats = DashboardStats {
                total_scans: conn.query_row("SELECT COUNT(*) FROM scans", [], |row| row.get(0))?,
                sites_checked: conn.query_row(
                    "SELECT COALESCE(SUM(total), 0) FROM scans",
                    [],
                    |row| row.get(0),
                )?,
                sites_completed: conn.query_row(
                    "SELECT COALESCE(SUM(completed), 0) FROM scans",
                    [],
                    |row| row.get(0),
                )?,
                found: conn.query_row(
                    "SELECT COALESCE(SUM(found_count), 0) FROM scans",
                    [],
                    |row| row.get(0),
                )?,
                possible: conn.query_row(
                    "SELECT COALESCE(SUM(possible_count), 0) FROM scans",
                    [],
                    |row| row.get(0),
                )?,
                completed_scans: conn.query_row(
                    "SELECT COUNT(*) FROM scans WHERE status = 'done'",
                    [],
                    |row| row.get(0),
                )?,
                cancelled_scans: conn.query_row(
                    "SELECT COUNT(*) FROM scans WHERE status = 'cancelled'",
                    [],
                    |row| row.get(0),
                )?,
                cache_entries: conn
                    .query_row("SELECT COUNT(*) FROM cache", [], |row| row.get(0))?,
                ..DashboardStats::default()
            };
            {
                let mut stmt =
                    conn.prepare("SELECT status, COUNT(*) FROM scans GROUP BY status")?;
                let rows = stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })?;
                for row in rows {
                    let (status, count) = row?;
                    stats.status_counts.insert(status, count);
                }
            }
            {
                let mut stmt = conn.prepare(
                    "SELECT id, username, mode, status, created_at, finished_at, total, completed,
                            found_count, possible_count, elapsed_seconds
                     FROM scans ORDER BY created_at DESC LIMIT 5",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok(ScanSummary {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        mode: row.get(2)?,
                        status: row.get(3)?,
                        created_at: row.get(4)?,
                        finished_at: row.get(5)?,
                        total: row.get(6)?,
                        completed: row.get(7)?,
                        found_count: row.get(8)?,
                        possible_count: row.get(9)?,
                        elapsed_seconds: row.get(10)?,
                        saved: true,
                    })
                })?;
                for row in rows {
                    stats.recent.push(row?);
                }
            }
            stats.db_bytes = database_size_bytes(&path);
            Ok(stats)
        })
        .await
    }

    /// Write a consistent copy of the database to `destination`.
    pub async fn backup_database(&self, destination: &Path) -> Result<()> {
        let destination = destination.to_path_buf();
        self.with_conn(move |conn| backup_connection(conn, &destination))
            .await
    }
}

// -------------------------------------------------------------------- helpers

fn apply_provider_outcome(
    conn: &Connection,
    outcome: &ProviderOutcome,
    cooldown_until: f64,
    checked_at: &str,
) -> Result<()> {
    let status = outcome.status.as_str();
    let success = i64::from(matches!(
        status,
        "found" | "likely" | "possible" | "not_found"
    ));
    let failure = i64::from(status == "error");
    let blocked = i64::from(status == "blocked");
    let not_found = i64::from(status == "not_found");
    let found = i64::from(matches!(status, "found" | "likely"));
    let initial_failures = i64::from(status == "error");
    conn.execute(
        "INSERT INTO provider_health
            (site_id, success, failure, blocked, not_found, found, last_status, last_error,
             last_checked, cooldown_until, last_elapsed_ms, consecutive_failures)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(site_id) DO UPDATE SET
            success = success + excluded.success,
            failure = failure + excluded.failure,
            blocked = blocked + excluded.blocked,
            not_found = not_found + excluded.not_found,
            found = found + excluded.found,
            last_status = excluded.last_status,
            last_error = excluded.last_error,
            last_checked = excluded.last_checked,
            cooldown_until = MAX(cooldown_until, excluded.cooldown_until),
            last_elapsed_ms = excluded.last_elapsed_ms,
            consecutive_failures = CASE WHEN excluded.last_status = 'error'
                THEN consecutive_failures + 1 ELSE 0 END",
        params![
            outcome.site_id,
            success,
            failure,
            blocked,
            not_found,
            found,
            outcome.status,
            outcome.error,
            checked_at,
            cooldown_until.max(0.0),
            outcome.elapsed_ms,
            initial_failures,
        ],
    )?;
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let found: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row?);
    }
    Ok(columns)
}

fn database_size_bytes(path: &Path) -> u64 {
    if path.as_os_str().is_empty() {
        return 0;
    }
    let mut total = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        total += fs::metadata(PathBuf::from(sidecar))
            .map(|meta| meta.len())
            .unwrap_or(0);
    }
    total
}

fn backup_connection(conn: &Connection, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut destination_conn = Connection::open(destination)?;
    let backup = Backup::new(conn, &mut destination_conn)?;
    backup.run_to_completion(64, Duration::from_millis(10), None)?;
    Ok(())
}

fn build_scan_filters(filter: &ScanFilter) -> (String, Vec<SqlValue>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(query) = filter.query.as_deref() {
        let escaped = query
            .trim()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        if !escaped.is_empty() {
            clauses.push("username LIKE ? ESCAPE '\\'".to_string());
            values.push(SqlValue::Text(format!("%{escaped}%")));
        }
    }
    if let Some(status) = filter.status.as_deref().filter(|value| !value.is_empty()) {
        clauses.push("status = ?".to_string());
        values.push(SqlValue::Text(status.to_string()));
    }
    if let Some(mode) = filter.mode.as_deref().filter(|value| !value.is_empty()) {
        clauses.push("mode = ?".to_string());
        values.push(SqlValue::Text(mode.to_string()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    (where_sql, values)
}

/// Insert or update one scan row plus all of its result and web-result rows.
/// Runs inside the caller's transaction when one is active.
fn write_scan_meta(conn: &Connection, scan: &ScanDetail) -> Result<()> {
    let config_json = if scan.config.is_null() {
        "{}".to_string()
    } else {
        serde_json::to_string(&scan.config)?
    };
    conn.execute(
        "INSERT INTO scans
            (id, username, mode, status, created_at, finished_at, total, completed,
             found_count, possible_count, elapsed_seconds, deadline_exceeded, error,
             search_error, config_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET
            username = excluded.username,
            mode = excluded.mode,
            status = excluded.status,
            created_at = excluded.created_at,
            finished_at = excluded.finished_at,
            total = excluded.total,
            completed = excluded.completed,
            found_count = excluded.found_count,
            possible_count = excluded.possible_count,
            elapsed_seconds = excluded.elapsed_seconds,
            deadline_exceeded = excluded.deadline_exceeded,
            error = excluded.error,
            search_error = excluded.search_error,
            config_json = excluded.config_json",
        params![
            scan.id,
            scan.username,
            scan.mode,
            scan.status,
            scan.created_at,
            scan.finished_at,
            scan.total,
            scan.completed,
            scan.found_count,
            scan.possible_count,
            scan.elapsed_seconds,
            i64::from(scan.deadline_exceeded),
            scan.error,
            scan.search_error,
            config_json,
        ],
    )?;
    Ok(())
}

fn insert_scan_results(
    conn: &Connection,
    scan_id: &str,
    results: &[SiteResult],
    start_position: usize,
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO scan_results
            (scan_id, position, site_id, status, confidence, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (offset, item) in results.iter().enumerate() {
        let position = start_position + offset;
        let payload = serde_json::to_string(item)?;
        stmt.execute(params![
            scan_id,
            position as i64,
            item.site_id,
            item.status,
            item.confidence,
            payload
        ])?;
    }
    Ok(())
}

fn insert_scan_web_results(
    conn: &Connection,
    scan_id: &str,
    web_results: &[WebResult],
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO scan_web_results
            (scan_id, position, url, domain, title, snippet, engine, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (position, item) in web_results.iter().enumerate() {
        let payload = serde_json::to_string(item)?;
        stmt.execute(params![
            scan_id,
            position as i64,
            item.url,
            item.domain,
            item.title,
            item.snippet,
            item.engine,
            payload
        ])?;
    }
    Ok(())
}

fn write_scan(conn: &Connection, scan: &ScanDetail) -> Result<()> {
    write_scan_meta(conn, scan)?;
    conn.execute(
        "DELETE FROM scan_results WHERE scan_id = ?1",
        params![scan.id],
    )?;
    conn.execute(
        "DELETE FROM scan_web_results WHERE scan_id = ?1",
        params![scan.id],
    )?;
    insert_scan_results(conn, &scan.id, &scan.results, 0)?;
    insert_scan_web_results(conn, &scan.id, &scan.web_results)?;
    Ok(())
}

struct LegacyScanRow {
    id: String,
    username: String,
    mode: String,
    status: String,
    created_at: String,
    finished_at: Option<String>,
    total: i64,
    completed: i64,
    found_count: i64,
    possible_count: i64,
    payload: String,
}

fn backup_destination(db_path: &Path) -> PathBuf {
    let directory = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let backups = directory.join("backups");
    let stamp = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let mut candidate = backups.join(format!("trace-pre-v2-{stamp}.db"));
    let mut counter = 1;
    while candidate.exists() {
        candidate = backups.join(format!("trace-pre-v2-{stamp}-{counter}.db"));
        counter += 1;
    }
    candidate
}

fn migrate_legacy(conn: &mut Connection, db_path: &Path) -> Result<MigrationReport> {
    let backup_path = backup_destination(db_path);
    backup_connection(conn, &backup_path)?;

    let tx = conn.transaction()?;
    // Read all legacy rows first so statements are dropped before DDL.
    let legacy_rows: Vec<LegacyScanRow> = {
        let mut stmt = tx.prepare(
            "SELECT id, username, mode, status, created_at, finished_at, total, completed,
                    found_count, possible_count, payload
             FROM scans ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LegacyScanRow {
                id: row.get(0)?,
                username: row.get(1)?,
                mode: row.get(2)?,
                status: row.get(3)?,
                created_at: row.get(4)?,
                finished_at: row.get(5)?,
                total: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
                completed: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
                found_count: row.get::<_, Option<i64>>(8)?.unwrap_or(0),
                possible_count: row.get::<_, Option<i64>>(9)?.unwrap_or(0),
                payload: row.get(10)?,
            })
        })?;
        let mut output = Vec::new();
        for row in rows {
            output.push(row?);
        }
        output
    };
    let source_scans = legacy_rows.len();

    tx.execute_batch(
        "ALTER TABLE scans RENAME TO scans_legacy_v1;
         DROP INDEX IF EXISTS idx_scans_created;
         DROP TABLE IF EXISTS scan_results;
         DROP TABLE IF EXISTS scan_web_results;",
    )?;
    tx.execute_batch(SCHEMA_SQL)?;

    let mut migrated_scans = 0usize;
    let mut fallback_payloads = 0usize;
    for row in legacy_rows {
        let parsed = serde_json::from_str::<ScanDetail>(&row.payload);
        let mut scan = match parsed {
            Ok(mut scan) => {
                if scan.id.is_empty() {
                    scan.id = row.id.clone();
                }
                if scan.username.is_empty() {
                    scan.username = row.username.clone();
                }
                if scan.mode.is_empty() {
                    scan.mode = row.mode.clone();
                }
                if scan.status.is_empty() {
                    scan.status = row.status.clone();
                }
                if scan.created_at.is_empty() {
                    scan.created_at = row.created_at.clone();
                }
                if scan.finished_at.is_none() {
                    scan.finished_at = row.finished_at.clone();
                }
                scan
            }
            Err(error) => {
                fallback_payloads += 1;
                ScanDetail {
                    id: row.id.clone(),
                    username: row.username.clone(),
                    mode: row.mode.clone(),
                    status: row.status.clone(),
                    created_at: row.created_at.clone(),
                    finished_at: row.finished_at.clone(),
                    total: row.total,
                    completed: row.completed,
                    found_count: row.found_count,
                    possible_count: row.possible_count,
                    error: Some(format!(
                        "Legacy scan payload could not be parsed during migration: {error}"
                    )),
                    ..ScanDetail::default()
                }
            }
        };
        // Never lose legacy metadata if the payload columns disagree/blank.
        if scan.total == 0 && row.total > 0 {
            scan.total = row.total;
        }
        if scan.completed == 0 && row.completed > 0 {
            scan.completed = row.completed;
        }
        scan.saved = true;
        scan.recompute_summary();
        write_scan(&tx, &scan)?;
        migrated_scans += 1;
    }

    tx.execute_batch("DROP TABLE scans_legacy_v1")?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;

    Ok(MigrationReport {
        migrated: true,
        backup_path: Some(backup_path.to_string_lossy().to_string()),
        source_scans,
        migrated_scans,
        fallback_payloads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn sample_scan(
        id: &str,
        username: &str,
        mode: &str,
        status: &str,
        created_at: &str,
    ) -> ScanDetail {
        ScanDetail {
            id: id.into(),
            username: username.into(),
            mode: mode.into(),
            status: status.into(),
            created_at: created_at.into(),
            finished_at: None,
            total: 0,
            completed: 0,
            found_count: 0,
            possible_count: 0,
            elapsed_seconds: 0.0,
            saved: true,
            results: Vec::new(),
            web_results: Vec::new(),
            summary: BTreeMap::new(),
            error: None,
            search_error: None,
            deadline_exceeded: false,
            config: serde_json::json!({}),
        }
    }

    #[tokio::test]
    async fn incremental_save_appends_new_results_without_rewriting_existing_rows() {
        let storage = Storage::open_in_memory().unwrap();
        let mut scan = sample_scan("inc", "sample", "quick", "running", "2026-01-01T00:00:00Z");
        scan.total = 3;
        scan.completed = 1;
        scan.found_count = 1;
        scan.results.push(SiteResult {
            site_id: "a".into(),
            status: "found".into(),
            ..Default::default()
        });
        storage
            .save_scan_incremental(scan.clone(), 0)
            .await
            .unwrap();

        let mut next = scan.clone();
        next.completed = 3;
        next.found_count = 2;
        next.results = vec![
            SiteResult {
                site_id: "b".into(),
                status: "not_found".into(),
                ..Default::default()
            },
            SiteResult {
                site_id: "c".into(),
                status: "found".into(),
                ..Default::default()
            },
        ];
        storage.save_scan_incremental(next, 1).await.unwrap();

        let loaded = storage.get_scan("inc").await.unwrap().unwrap();
        assert_eq!(loaded.completed, 3);
        assert_eq!(loaded.found_count, 2);
        assert_eq!(
            loaded
                .results
                .iter()
                .map(|result| result.site_id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
        assert_eq!(loaded.results[0].status, "found");
        assert_eq!(loaded.results[1].status, "not_found");
        assert_eq!(loaded.results[2].status, "found");
    }

    #[tokio::test]
    async fn history_search_escapes_like_wildcards_and_filters() {
        let storage = Storage::open_in_memory().unwrap();
        for (scan_id, username, mode, status) in [
            ("one", "ali_100%", "quick", "done"),
            ("two", "aliX100Z", "quick", "done"),
            ("three", "bob", "standard", "cancelled"),
            ("four", "ali_100%", "standard", "done"),
        ] {
            storage
                .save_scan(&sample_scan(
                    scan_id,
                    username,
                    mode,
                    status,
                    "2026-01-01T00:00:00Z",
                ))
                .await
                .unwrap();
        }
        let rows = storage
            .list_scans(ScanFilter {
                query: Some("ali_100%".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ids: std::collections::HashSet<String> =
            rows.iter().map(|row| row.id.clone()).collect();
        assert_eq!(ids, ["one", "four"].into_iter().map(String::from).collect());
        assert_eq!(
            storage
                .count_scans(ScanFilter {
                    query: Some("ali_100%".into()),
                    ..Default::default()
                })
                .await
                .unwrap(),
            2
        );
        let quick = storage
            .list_scans(ScanFilter {
                query: Some("ali_100%".into()),
                mode: Some("quick".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            quick.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            vec!["one"]
        );
        let cancelled = storage
            .list_scans(ScanFilter {
                status: Some("cancelled".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            cancelled
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["three"]
        );
        assert_eq!(
            storage
                .count_scans(ScanFilter {
                    mode: Some("standard".into()),
                    ..Default::default()
                })
                .await
                .unwrap(),
            2
        );
        let page = storage
            .list_scans(ScanFilter {
                limit: Some(2),
                offset: Some(2),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(page.len(), 2);
    }

    #[tokio::test]
    async fn history_sort_modes() {
        let storage = Storage::open_in_memory().unwrap();
        for (scan_id, created_at, found_count) in [
            ("a", "2026-01-01T00:00:00Z", 1),
            ("b", "2026-01-02T00:00:00Z", 5),
            ("c", "2026-01-03T00:00:00Z", 2),
        ] {
            let mut scan = sample_scan(scan_id, scan_id, "quick", "done", created_at);
            scan.found_count = found_count;
            storage.save_scan(&scan).await.unwrap();
        }
        let ids = |rows: Vec<ScanSummary>| rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        assert_eq!(
            ids(storage
                .list_scans(ScanFilter {
                    sort: Some("newest".into()),
                    ..Default::default()
                })
                .await
                .unwrap()),
            vec!["c", "b", "a"]
        );
        assert_eq!(
            ids(storage
                .list_scans(ScanFilter {
                    sort: Some("oldest".into()),
                    ..Default::default()
                })
                .await
                .unwrap()),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            ids(storage
                .list_scans(ScanFilter {
                    sort: Some("found".into()),
                    ..Default::default()
                })
                .await
                .unwrap()),
            vec!["b", "c", "a"]
        );
        assert_eq!(
            ids(storage
                .list_scans(ScanFilter {
                    sort: Some("DROP TABLE scans".into()),
                    ..Default::default()
                })
                .await
                .unwrap()),
            vec!["c", "b", "a"]
        );
    }

    #[tokio::test]
    async fn save_get_delete_and_delete_all_round_trip() {
        let storage = Storage::open_in_memory().unwrap();
        let mut scan = sample_scan("scan1", "sample", "quick", "done", "2026-01-01T00:00:00Z");
        scan.total = 2;
        scan.completed = 2;
        scan.finished_at = Some("2026-01-01T00:01:00Z".into());
        scan.results = vec![
            SiteResult {
                site_id: "a".into(),
                site_name: "A".into(),
                status: "found".into(),
                confidence: 90,
                http_status: Some(200),
                ..SiteResult::default()
            },
            SiteResult {
                site_id: "b".into(),
                site_name: "B".into(),
                status: "not_found".into(),
                ..SiteResult::default()
            },
        ];
        scan.found_count = 1;
        scan.web_results = vec![WebResult {
            title: "Web".into(),
            url: "https://example.test/x".into(),
            domain: "example.test".into(),
            snippet: "snippet".into(),
            engine: "brave".into(),
        }];
        storage.save_scan(&scan).await.unwrap();
        let loaded = storage.get_scan("scan1").await.unwrap().unwrap();
        assert_eq!(loaded.results.len(), 2);
        assert_eq!(loaded.results[0].status, "found");
        assert_eq!(loaded.results[0].http_status, Some(200));
        assert_eq!(loaded.web_results.len(), 1);
        assert_eq!(loaded.summary.get("total"), Some(&2));
        assert_eq!(loaded.summary.get("found"), Some(&1));
        assert_eq!(loaded.config, serde_json::json!({}));

        // Deleting the scan cascades to result rows.
        assert!(storage.delete_scan("scan1").await.unwrap());
        assert!(!storage.delete_scan("scan1").await.unwrap());
        assert!(storage.get_scan("scan1").await.unwrap().is_none());
        let result_rows: i64 = {
            let conn = storage.inner.conn.lock();
            conn.query_row("SELECT COUNT(*) FROM scan_results", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(result_rows, 0);

        storage
            .save_scan(&sample_scan(
                "first",
                "sample",
                "standard",
                "done",
                "2026-01-01T00:00:00Z",
            ))
            .await
            .unwrap();
        storage
            .save_scan(&sample_scan(
                "second",
                "sample",
                "standard",
                "done",
                "2026-01-01T00:00:00Z",
            ))
            .await
            .unwrap();
        assert_eq!(storage.delete_all_scans().await.unwrap(), 2);
        assert!(storage
            .list_scans(ScanFilter::default())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(storage.delete_all_scans().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn cache_respects_ttl_and_prunes() {
        let storage = Storage::open_in_memory().unwrap();
        let result = SiteResult {
            site_id: "a".into(),
            site_name: "A".into(),
            status: "found".into(),
            confidence: 90,
            ..SiteResult::default()
        };
        storage.set_cache("key", &result).await.unwrap();
        let cached: Option<SiteResult> = storage.get_cache("key", 3600).await.unwrap();
        assert_eq!(cached.unwrap().status, "found");
        let expired: Option<SiteResult> = storage.get_cache("key", 0).await.unwrap();
        assert!(expired.is_none());
        {
            let conn = storage.inner.conn.lock();
            conn.execute(
                "UPDATE cache SET created_at = created_at - 700000 WHERE key = 'key'",
                [],
            )
            .unwrap();
        }
        assert_eq!(storage.prune_cache(7 * 24 * 3600).await.unwrap(), 1);
        assert_eq!(storage.prune_cache(7 * 24 * 3600).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn settings_provider_health_search_usage_and_dashboard() {
        let storage = Storage::open_in_memory().unwrap();
        assert_eq!(
            storage.load_settings().await.unwrap(),
            AppSettings::default()
        );
        let custom = AppSettings {
            concurrency: 12,
            request_timeout_seconds: 15.0,
            scan_deadline_seconds: 600.0,
            max_search_queries: 4,
            language: "en".into(),
            theme: "light".into(),
        };
        storage.save_settings(&custom).await.unwrap();
        assert_eq!(storage.load_settings().await.unwrap(), custom);

        storage
            .record_provider_outcome(
                ProviderOutcome {
                    site_id: "site-a".into(),
                    status: "error".into(),
                    elapsed_ms: 120,
                    error: Some("timed out".into()),
                },
                now_unix() + 300.0,
            )
            .await
            .unwrap();
        storage
            .record_provider_outcome(
                ProviderOutcome {
                    site_id: "site-a".into(),
                    status: "found".into(),
                    elapsed_ms: 80,
                    error: None,
                },
                0.0,
            )
            .await
            .unwrap();
        let health = storage.list_provider_health().await.unwrap();
        assert_eq!(health.len(), 1);
        assert_eq!(health[0].failure, 1);
        assert_eq!(health[0].found, 1);
        assert_eq!(health[0].consecutive_failures, 0);
        assert_eq!(health[0].last_status.as_deref(), Some("found"));
        assert!(health[0].cooldown_until > now_unix());

        storage
            .record_search_usage(2, 5, 1, Some("brave: rate limited".into()))
            .await
            .unwrap();
        storage.record_search_usage(1, 0, 0, None).await.unwrap();
        let usage = storage.get_search_usage().await.unwrap();
        assert_eq!(usage.queries, 3);
        assert_eq!(usage.results, 5);
        assert_eq!(usage.errors, 1);
        assert_eq!(usage.last_error, None);

        let mut scan = sample_scan("dash", "sample", "quick", "done", "2026-01-01T00:00:00Z");
        scan.total = 10;
        scan.completed = 10;
        scan.found_count = 2;
        scan.possible_count = 1;
        scan.elapsed_seconds = 3.5;
        storage.save_scan(&scan).await.unwrap();
        storage
            .save_scan(&sample_scan(
                "cancel",
                "sample",
                "quick",
                "cancelled",
                "2026-01-02T00:00:00Z",
            ))
            .await
            .unwrap();
        storage.set_cache("k", &1).await.unwrap();
        let stats = storage.dashboard_stats().await.unwrap();
        assert_eq!(stats.total_scans, 2);
        assert_eq!(stats.sites_checked, 10);
        assert_eq!(stats.found, 2);
        assert_eq!(stats.possible, 1);
        assert_eq!(stats.completed_scans, 1);
        assert_eq!(stats.cancelled_scans, 1);
        assert_eq!(stats.cache_entries, 1);
        assert_eq!(stats.recent.len(), 2);
        assert_eq!(stats.recent[0].id, "cancel");
    }

    #[tokio::test]
    async fn interrupted_active_scans_are_marked_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.db");
        let storage = Storage::open(&path).unwrap();
        for (id, status) in [
            ("q", "queued"),
            ("r", "running"),
            ("s", "searching"),
            ("d", "done"),
        ] {
            storage
                .save_scan(&sample_scan(
                    id,
                    "sample",
                    "quick",
                    status,
                    "2026-01-01T00:00:00Z",
                ))
                .await
                .unwrap();
        }
        drop(storage);
        let reopened = Storage::open(&path).unwrap();
        for id in ["q", "r", "s"] {
            assert_eq!(
                reopened.get_scan(id).await.unwrap().unwrap().status,
                "interrupted"
            );
        }
        assert_eq!(
            reopened.get_scan("d").await.unwrap().unwrap().status,
            "done"
        );
    }

    #[tokio::test]
    async fn migrates_legacy_v1_database_with_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE scans (
                    id TEXT PRIMARY KEY, username TEXT NOT NULL, mode TEXT NOT NULL,
                    status TEXT NOT NULL, created_at TEXT NOT NULL, finished_at TEXT,
                    total INTEGER DEFAULT 0, completed INTEGER DEFAULT 0,
                    found_count INTEGER DEFAULT 0, possible_count INTEGER DEFAULT 0,
                    payload TEXT NOT NULL
                 );
                 CREATE TABLE cache (key TEXT PRIMARY KEY, payload TEXT NOT NULL, created_at REAL NOT NULL);
                 CREATE INDEX idx_scans_created ON scans(created_at DESC);",
            )
            .unwrap();
            let payload = serde_json::json!({
                "id": "legacy1",
                "username": "sample",
                "mode": "quick",
                "status": "done",
                "created_at": "2026-01-01T00:00:00Z",
                "finished_at": "2026-01-01T00:01:00Z",
                "total": 1,
                "completed": 1,
                "found_count": 1,
                "possible_count": 0,
                "elapsed_seconds": 1.2,
                "results": [{
                    "site_id": "about-me", "site_name": "about.me", "category": "social",
                    "category_label": "Social", "url": "https://about.me/sample",
                    "probe_url": "https://about.me/sample", "status": "found", "confidence": 96,
                    "http_status": 200, "title": "Sample", "description": "", "avatar": "",
                    "evidence": "marker:  | about.me", "reason": "expected marker matched",
                    "variant": "sample", "exact": true, "elapsed_ms": 50,
                    "checked_at": "2026-01-01T00:00:05Z", "cached": false, "verified": true,
                    "protected": false, "protection": [], "priority": 1, "reliability": "high",
                    "experimental": false, "final_url": "https://about.me/sample"
                }],
                "web_results": [{"title": "Web", "url": "https://example.test/sample", "snippet": "x", "engine": "brave", "domain": "example.test"}],
                "summary": {"found": 1, "total": 1},
                "error": null, "search_error": null, "deadline_exceeded": false
            });
            conn.execute(
                "INSERT INTO scans VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    "legacy1",
                    "sample",
                    "quick",
                    "done",
                    "2026-01-01T00:00:00Z",
                    "2026-01-01T00:01:00Z",
                    1,
                    1,
                    1,
                    0,
                    payload.to_string()
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO scans VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    "broken",
                    "other",
                    "standard",
                    "cancelled",
                    "2026-01-02T00:00:00Z",
                    Option::<String>::None,
                    5,
                    3,
                    0,
                    0,
                    "{not valid json"
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO cache VALUES ('legacy-cache', '\"value\"', ?1)",
                params![now_unix()],
            )
            .unwrap();
        }
        let storage = Storage::open(&path).unwrap();
        let report = storage.migration_report().expect("migration report");
        assert!(report.migrated);
        assert_eq!(report.source_scans, 2);
        assert_eq!(report.migrated_scans, 2);
        assert_eq!(report.fallback_payloads, 1);
        let backup_path = PathBuf::from(report.backup_path.clone().unwrap());
        assert!(backup_path.is_file());
        assert!(backup_path.parent().unwrap().ends_with("backups"));
        // Backup retains the legacy schema and both rows.
        {
            let backup = Connection::open(&backup_path).unwrap();
            let count: i64 = backup
                .query_row("SELECT COUNT(*) FROM scans", [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 2);
        }
        let loaded = storage.get_scan("legacy1").await.unwrap().unwrap();
        assert_eq!(loaded.results.len(), 1);
        assert_eq!(loaded.results[0].verified, Some(true));
        assert_eq!(loaded.web_results.len(), 1);
        assert_eq!(loaded.summary.get("found"), Some(&1));
        let broken = storage.get_scan("broken").await.unwrap().unwrap();
        assert_eq!(broken.status, "cancelled");
        assert!(broken.error.unwrap().contains("could not be parsed"));
        assert_eq!(storage.count_scans(ScanFilter::default()).await.unwrap(), 2);
        assert_eq!(
            storage
                .get_cache::<serde_json::Value>("legacy-cache", 3600)
                .await
                .unwrap(),
            Some(serde_json::json!("value"))
        );
        drop(storage);

        // Re-opening a migrated database does not migrate or back up again.
        let reopened = Storage::open(&path).unwrap();
        assert!(reopened.migration_report().is_none());
        let backup_files = fs::read_dir(backup_path.parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .count();
        assert_eq!(backup_files, 1);
        assert_eq!(
            reopened.count_scans(ScanFilter::default()).await.unwrap(),
            2
        );
    }
}

//! Engine integration tests against a local HTTP fixture server.

use super::*;
use crate::runtime::{EngineDefaults, ScanEvent, ScanRequest, ScanRuntime};
use crate::EngineConfig;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use trace_core::SearchCredentials;
use trace_search::{SearchService, SEARCH_SETUP_MESSAGE};

// ---------------------------------------------------------------- fixtures

#[derive(Debug, Clone)]
struct FixtureRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: String,
}

#[derive(Debug, Clone)]
struct FixtureResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    delay: Duration,
}

impl FixtureResponse {
    fn ok(body: impl Into<String>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            delay: Duration::ZERO,
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: String::new(),
            delay: Duration::ZERO,
        }
    }

    fn json(body: Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn header(mut self, key: &str, value: &str) -> Self {
        self.headers.push((key.to_string(), value.to_string()));
        self
    }

    fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

struct Fixture {
    base: String,
    requests: Arc<StdMutex<Vec<FixtureRequest>>>,
}

impl Fixture {
    fn requests(&self) -> Vec<FixtureRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    async fn wait_for_requests(&self, count: usize, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.request_count() >= count {
                return;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!(
                    "expected at least {count} requests, saw {}",
                    self.request_count()
                );
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Minimal HTTP/1.1 fixture: one request per connection, `Connection: close`.
async fn spawn_fixture<F>(handler: F) -> Fixture
where
    F: Fn(&FixtureRequest, usize) -> FixtureResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests: Arc<StdMutex<Vec<FixtureRequest>>> = Arc::new(StdMutex::new(Vec::new()));
    let handler = Arc::new(handler);
    let requests_loop = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = handler.clone();
            let requests = requests_loop.clone();
            tokio::spawn(async move {
                let mut buffer: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 8192];
                let header_end = loop {
                    let Ok(read) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
                        break position;
                    }
                    if buffer.len() > 128 * 1024 {
                        return;
                    }
                };
                let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                let mut lines = head.split("\r\n");
                let request_line = lines.next().unwrap_or("");
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("").to_string();
                let mut headers = HashMap::new();
                for line in lines {
                    if let Some((key, value)) = line.split_once(':') {
                        headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
                    }
                }
                let content_length = headers
                    .get("content-length")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body_bytes = buffer[header_end + 4..].to_vec();
                while body_bytes.len() < content_length {
                    let Ok(read) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if read == 0 {
                        break;
                    }
                    body_bytes.extend_from_slice(&chunk[..read]);
                }
                let body_len = body_bytes.len().min(content_length);
                let body = String::from_utf8_lossy(&body_bytes[..body_len]).to_string();
                let request = FixtureRequest {
                    method,
                    target,
                    headers,
                    body,
                };
                let index = {
                    let mut log = requests.lock().unwrap();
                    log.push(request.clone());
                    log.len() - 1
                };
                let response = handler(&request, index);
                if !response.delay.is_zero() {
                    tokio::time::sleep(response.delay).await;
                }
                let reason = match response.status {
                    200 => "OK",
                    301 => "Moved Permanently",
                    302 => "Found",
                    400 => "Bad Request",
                    401 => "Unauthorized",
                    403 => "Forbidden",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    500 => "Internal Server Error",
                    503 => "Service Unavailable",
                    _ => "Status",
                };
                let has_content_type = response
                    .headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case("content-type"));
                let mut head = format!(
                    "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    response.status,
                    reason,
                    response.body.len()
                );
                if !has_content_type {
                    head.push_str("Content-Type: text/html; charset=utf-8\r\n");
                }
                for (key, value) in &response.headers {
                    head.push_str(&format!("{key}: {value}\r\n"));
                }
                head.push_str("\r\n");
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(response.body.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    Fixture {
        base: format!("http://{addr}"),
        requests,
    }
}

fn query_params(target: &str) -> HashMap<String, String> {
    url::Url::parse(&format!("http://fixture.test{target}"))
        .expect("valid fixture target")
        .query_pairs()
        .into_owned()
        .collect()
}

// --------------------------------------------------------- engine helpers

fn site_json(id: &str, base: &str, path: &str, extra: Value) -> Value {
    let probe_url = format!("{base}{path}");
    let mut value = json!({
        "id": id,
        "name": format!("Site {id}"),
        "category": "misc",
        "category_label": "Other",
        "url": probe_url,
        "probe_url": probe_url,
        "priority": 1,
        "reliability": "high",
    });
    if let (Some(object), Some(patch)) = (value.as_object_mut(), extra.as_object()) {
        for (key, item) in patch {
            object.insert(key.clone(), item.clone());
        }
    }
    value
}

fn test_catalog(sites: Vec<Value>) -> Catalog {
    let payload = json!({
        "version": 7,
        "generated_at": "2026-01-01T00:00:00Z",
        "license": "test",
        "sites": sites,
    });
    Catalog::from_json(&payload.to_string()).expect("valid test catalog")
}

fn fast_config() -> EngineConfig {
    EngineConfig {
        defaults: EngineDefaults {
            default_concurrency: 8,
            request_timeout: Duration::from_secs(2),
            scan_deadline: Duration::from_secs(8),
            max_search_queries: 3,
        },
        gate_interval: Duration::ZERO,
        ..Default::default()
    }
}

fn build_engine(
    catalog: Catalog,
    config: EngineConfig,
    storage: Storage,
    credentials: SearchCredentials,
) -> Arc<Engine> {
    let client = build_http_client();
    let search = SearchService::new(client.clone(), credentials);
    Engine::with_config(catalog, storage.clone(), search, client, config)
}

struct Harness {
    engine: Arc<Engine>,
    storage: Storage,
}

async fn harness(catalog: Catalog, config: EngineConfig) -> Harness {
    let storage = Storage::open_in_memory().unwrap();
    let engine = build_engine(
        catalog,
        config,
        storage.clone(),
        SearchCredentials::default(),
    );
    Harness { engine, storage }
}

async fn wait_finished(runtime: &ScanRuntime, timeout: Duration) {
    if !runtime.wait_finished(timeout).await {
        let detail = runtime.detail();
        panic!(
            "scan {} did not finish within {timeout:?}: status={} completed={}/{} results={} deadline_exceeded={} error={:?}",
            runtime.id,
            detail.status,
            detail.completed,
            detail.total,
            detail.results.len(),
            detail.deadline_exceeded,
            detail.error,
        );
    }
}

const PROFILE_PAGE: &str = "<html><head><title>{username} on Example</title>\
<meta name=\"description\" content=\"Public profile\"></head></html>";

// ------------------------------------------------------------------ tests

#[tokio::test]
async fn found_result_is_verified_cached_and_health_recorded() {
    let fixture = spawn_fixture(|request, _| match request.target.as_str() {
        "/profiles/sample" => FixtureResponse::ok(PROFILE_PAGE.replace("{username}", "sample")),
        "/profiles/tracecheckab" => FixtureResponse::status(404),
        _ => FixtureResponse::status(404),
    })
    .await;
    let site = site_json(
        "example",
        &fixture.base,
        "/profiles/{username}",
        json!({
            "expected_code": 200,
            "expected_marker": "Public profile",
            "missing_code": 404,
        }),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;

    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;

    assert_eq!(runtime.status(), "done");
    let detail = runtime.detail();
    assert_eq!(detail.total, 1);
    assert_eq!(detail.completed, 1);
    assert_eq!(detail.found_count, 1);
    assert_eq!(detail.results.len(), 1);
    assert!(detail.error.is_none());
    assert!(detail.search_error.is_none());
    assert!(!detail.deadline_exceeded);
    let result = &detail.results[0];
    assert_eq!(result.status, "found");
    assert_eq!(result.confidence, 98);
    assert_eq!(result.verified, Some(true));
    assert!(!result.cached);
    assert_eq!(result.reason, "expected marker matched");
    assert_eq!(
        result.evidence,
        "marker: Public profile · verified against a control username"
    );
    assert_eq!(result.url, format!("{}/profiles/sample", fixture.base));
    assert_eq!(
        result.probe_url,
        format!("{}/profiles/sample", fixture.base)
    );
    assert_eq!(result.final_url, result.probe_url);
    assert_eq!(result.http_status, Some(200));
    assert_eq!(result.title, "sample on Example");
    assert_eq!(result.description, "Public profile");
    assert_eq!(result.priority, 1);
    assert!(result.exact);

    let requests = fixture.requests();
    assert_eq!(
        requests
            .iter()
            .map(|r| r.target.as_str())
            .collect::<Vec<_>>(),
        vec!["/profiles/sample", "/profiles/tracecheckab"]
    );

    let saved = h
        .storage
        .get_scan(&runtime.id)
        .await
        .unwrap()
        .expect("saved");
    assert_eq!(saved.status, "done");
    assert!(saved.finished_at.is_some());
    assert_eq!(saved.total, 1);
    assert_eq!(saved.completed, 1);
    assert_eq!(saved.found_count, 1);
    assert_eq!(saved.results.len(), 1);
    assert_eq!(saved.results[0].verified, Some(true));
    assert_eq!(saved.summary.get("found"), Some(&1));
    assert_eq!(saved.summary.get("total"), Some(&1));

    let health = h.storage.list_provider_health().await.unwrap();
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].site_id, "example");
    assert_eq!(health[0].success, 1);
    assert_eq!(health[0].failure, 0);
    assert_eq!(health[0].found, 1);
    assert_eq!(health[0].last_status.as_deref(), Some("found"));

    // Second scan: both the probe result and the baseline come from cache.
    let runtime2 = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime2, Duration::from_secs(5)).await;
    let detail2 = runtime2.detail();
    let result2 = &detail2.results[0];
    assert!(result2.cached);
    assert_eq!(result2.elapsed_ms, 0);
    assert_eq!(result2.status, "found");
    assert_eq!(result2.verified, Some(true));
    assert_eq!(result2.confidence, 98);
    assert_eq!(
        result2.evidence,
        "marker: Public profile · verified against a control username"
    );
    assert_eq!(
        fixture.request_count(),
        2,
        "cached scan must not hit the network"
    );
    let health = h.storage.list_provider_health().await.unwrap();
    assert_eq!(health[0].success, 2);
    assert_eq!(health[0].found, 2);
}

#[tokio::test]
async fn control_username_positive_signal_downgrades_to_unstable_possible() {
    let fixture = spawn_fixture(|request, _| {
        let username = request.target.rsplit('/').next().unwrap_or("").to_string();
        FixtureResponse::ok(format!(
            "<html><head><title>{username}</title>\
             <meta name=\"description\" content=\"Public profile for {username}\"></head></html>"
        ))
    })
    .await;
    let site = site_json(
        "unstable",
        &fixture.base,
        "/u/{username}",
        json!({
            "expected_code": 200,
            "expected_marker": "Public profile for",
            "missing_code": 404,
        }),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert_eq!(detail.results.len(), 1);
    let result = &detail.results[0];
    assert_eq!(result.status, "possible");
    assert_eq!(result.confidence, 25);
    assert_eq!(result.verified, Some(false));
    assert_eq!(result.reason, "unstable check");
    assert!(result
        .evidence
        .contains("warning: the site returned a positive signal for a control username"));
    assert_eq!(detail.found_count, 0);
    assert_eq!(detail.possible_count, 1);
    assert_eq!(detail.summary.get("possible"), Some(&1));
    assert_eq!(fixture.request_count(), 2);

    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.results[0].status, "possible");
    assert_eq!(saved.found_count, 0);
    assert_eq!(saved.possible_count, 1);
}

#[tokio::test]
async fn deep_mode_retries_error_results_without_cache() {
    let sample_attempts = Arc::new(AtomicUsize::new(0));
    let attempts = sample_attempts.clone();
    let fixture = spawn_fixture(move |request, _| match request.target.as_str() {
        "/flaky/sample" => {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                FixtureResponse::status(500)
            } else {
                FixtureResponse::ok(PROFILE_PAGE.replace("{username}", "sample"))
            }
        }
        _ => FixtureResponse::status(404),
    })
    .await;
    let site = site_json(
        "flaky",
        &fixture.base,
        "/flaky/{username}",
        json!({
            "expected_code": 200,
            "expected_marker": "Public profile",
            "missing_code": 404,
        }),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let mut events = h.engine.subscribe();
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "deep", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;

    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(!detail.deadline_exceeded);
    assert_eq!(detail.completed, 1);
    assert_eq!(detail.found_count, 1);
    assert_eq!(detail.results.len(), 1);
    assert_eq!(detail.results[0].status, "found");
    assert_eq!(detail.results[0].verified, Some(true));
    assert_eq!(detail.results[0].confidence, 98);
    assert_eq!(sample_attempts.load(Ordering::SeqCst), 2);
    assert_eq!(
        fixture.request_count(),
        3,
        "two sample probes + one baseline probe"
    );
    // Only the successful retry result is cached.
    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.results[0].status, "found");
    assert_eq!(saved.completed, 1);

    // Events include the replaced (deep retry) result and the final done event.
    let mut replaced_event = false;
    let mut result_events = 0usize;
    let mut done_event = false;
    while let Ok(event) = events.try_recv() {
        match event {
            ScanEvent::Result {
                index,
                replaced,
                data,
                ..
            } => {
                result_events += 1;
                if replaced {
                    assert_eq!(index, 0);
                    assert_eq!(data.status, "found");
                    replaced_event = true;
                } else {
                    assert_eq!(index, 0);
                    assert_eq!(data.status, "error");
                }
            }
            ScanEvent::Done { data, .. } => {
                done_event = true;
                assert_eq!(data.status, "done");
                assert_eq!(data.found_count, 1);
            }
            ScanEvent::Progress { .. } => {}
        }
    }
    assert_eq!(result_events, 2);
    assert!(replaced_event);
    assert!(done_event);
}

#[tokio::test]
async fn standard_mode_does_not_retry_server_errors() {
    let fixture = spawn_fixture(|_, _| FixtureResponse::status(500)).await;
    let site = site_json(
        "broken",
        &fixture.base,
        "/broken/{username}",
        json!({"expected_code": 200, "missing_code": 404}),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "standard", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert_eq!(detail.completed, 1);
    assert_eq!(detail.found_count, 0);
    let result = &detail.results[0];
    assert_eq!(result.status, "error");
    assert_eq!(result.reason, "server error");
    assert_eq!(result.evidence, "HTTP 500");
    assert_eq!(result.http_status, Some(500));
    assert_eq!(result.confidence, 0);
    assert_eq!(result.title, "Site broken");
    assert!(result.verified.is_none());
    assert_eq!(fixture.request_count(), 1);
}

#[tokio::test]
async fn rate_limited_host_is_cooled_down_after_first_refusal() {
    let fixture =
        spawn_fixture(|_, _| FixtureResponse::status(429).header("Retry-After", "60")).await;
    let sites = vec![
        site_json("first", &fixture.base, "/first/{username}", json!({})),
        site_json("second", &fixture.base, "/second/{username}", json!({})),
    ];
    let h = harness(test_catalog(sites), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert_eq!(detail.completed, 2);
    assert_eq!(detail.results.len(), 2);
    assert_eq!(
        fixture.request_count(),
        1,
        "only one request should reach the rate-limited host"
    );
    let reasons: Vec<&str> = detail.results.iter().map(|r| r.reason.as_str()).collect();
    assert!(reasons.contains(&"blocked by site"), "reasons: {reasons:?}");
    assert!(reasons.contains(&"host cooldown"), "reasons: {reasons:?}");
    for result in &detail.results {
        assert_eq!(result.status, "blocked");
        assert!(result.http_status.is_some() || result.reason == "host cooldown");
        assert!(result.verified.is_none());
    }
    let refused = detail
        .results
        .iter()
        .find(|r| r.reason == "blocked by site")
        .unwrap();
    assert_eq!(refused.http_status, Some(429));
    assert_eq!(refused.confidence, 0);
    let cooldown = detail
        .results
        .iter()
        .find(|r| r.reason == "host cooldown")
        .unwrap();
    assert_eq!(cooldown.evidence, crate::HOST_COOLDOWN_EVIDENCE);
    assert_eq!(cooldown.http_status, None);
    assert_eq!(cooldown.confidence, 0);

    let health = h.storage.list_provider_health().await.unwrap();
    assert_eq!(health.len(), 2);
    for row in &health {
        assert_eq!(row.blocked, 1);
        assert_eq!(row.success, 0);
        assert_eq!(row.failure, 0);
        assert_eq!(row.consecutive_failures, 0);
        assert!(row.cooldown_until > 0.0);
    }
}

#[tokio::test]
async fn request_timeout_becomes_error_result() {
    let fixture = spawn_fixture(|_, _| {
        FixtureResponse::ok("<html></html>").delay(Duration::from_millis(400))
    })
    .await;
    let site = site_json("slow", &fixture.base, "/slow/{username}", json!({}));
    let mut config = fast_config();
    config.defaults.request_timeout = Duration::from_millis(100);
    let h = harness(test_catalog(vec![site]), config).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(detail.error.is_none());
    assert_eq!(detail.completed, 1);
    let result = &detail.results[0];
    assert_eq!(result.status, "error");
    assert_eq!(result.confidence, 0);
    assert_eq!(result.http_status, None);
    assert_eq!(result.reason, "request failed");
    assert_eq!(result.evidence, "Request timed out");
    assert_eq!(result.title, "Site slow");
    assert!(result.verified.is_none());
    assert_eq!(result.final_url, "");
    assert_eq!(fixture.request_count(), 1);

    let health = h.storage.list_provider_health().await.unwrap();
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].failure, 1);
    assert_eq!(health[0].success, 0);
    assert_eq!(health[0].last_status.as_deref(), Some("error"));
    assert_eq!(health[0].last_error.as_deref(), Some("Request timed out"));
    assert_eq!(health[0].consecutive_failures, 1);
}

#[tokio::test]
async fn transport_failure_is_reported_as_error_without_retry() {
    // Raw listener that reads the request head and drops the socket without a
    // response, mirroring a peer that closes the connection mid-request.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
    let requests_loop = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let requests = requests_loop.clone();
            tokio::spawn(async move {
                let mut buffer: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(read) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if find_bytes(&buffer, b"\r\n\r\n").is_some() {
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buffer).to_string();
                let target = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                requests.lock().unwrap().push(target);
                drop(socket);
            });
        }
    });
    let site = site_json(
        "dropped",
        &format!("http://{addr}"),
        "/u/{username}",
        json!({}),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(detail.error.is_none());
    assert_eq!(detail.completed, 1);
    let result = &detail.results[0];
    assert_eq!(result.status, "error");
    assert_eq!(result.confidence, 0);
    assert_eq!(result.http_status, None);
    assert_eq!(result.reason, "request failed");
    assert!(
        result
            .evidence
            .starts_with("Connection failed while sending the request"),
        "unexpected evidence: {}",
        result.evidence
    );
    // A transport failure is not retried in quick/standard mode.
    assert_eq!(requests.lock().unwrap().len(), 1);
    let health = h.storage.list_provider_health().await.unwrap();
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].failure, 1);
    assert_eq!(health[0].last_status.as_deref(), Some("error"));
}

#[tokio::test]
async fn post_probe_sends_json_body_and_handles_unavailable_baseline() {
    let fixture = spawn_fixture(|request, _| {
        if request.method == "POST" && request.body.contains("\"username\":\"sample\"") {
            FixtureResponse::json(json!({
                "login": "sample",
                "bio": "Public profile",
            }))
        } else {
            FixtureResponse::status(400)
        }
    })
    .await;
    let site = site_json(
        "post-site",
        &fixture.base,
        "/api/lookup",
        json!({
            "method": "POST",
            "body": "{\"username\":\"{username}\"}",
            "expected_code": 200,
            "expected_marker": "\"login\":\"sample\"",
            "missing_code": 404,
        }),
    );
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    let result = &detail.results[0];
    assert_eq!(result.status, "found");
    // Baseline probe got HTTP 400 (blocked) → unverified, evidence annotated.
    assert_eq!(result.verified, Some(false));
    assert_eq!(result.confidence, 96);
    assert_eq!(
        result.evidence,
        "marker: \"login\":\"sample\" · baseline unavailable (blocked)"
    );
    assert_eq!(result.title, "sample");
    assert_eq!(result.description, "Public profile");

    let requests = fixture.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].body, "{\"username\":\"sample\"}");
    assert_eq!(
        requests[0].headers.get("content-type").map(String::as_str),
        Some("application/json")
    );
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].body, "{\"username\":\"tracecheckab\"}");
}

#[tokio::test]
async fn deadline_stops_slow_checks_but_keeps_search_outcome() {
    let fixture = spawn_fixture(|_, _| {
        FixtureResponse::ok("<html></html>").delay(Duration::from_millis(600))
    })
    .await;
    let site = site_json("slow", &fixture.base, "/slow/{username}", json!({}));
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_millis(80);
    config.defaults.request_timeout = Duration::from_secs(2);
    let h = harness(test_catalog(vec![site]), config).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", true))
        .await
        .unwrap();
    let started = Instant::now();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "deadline should stop the scan promptly, took {:?}",
        started.elapsed()
    );
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(detail.deadline_exceeded);
    assert_eq!(detail.results.len(), 0);
    assert_eq!(detail.completed, 0);
    // The concurrent search ran and reported its real outcome instead of a
    // misleading "skipped because the deadline was exceeded" message.
    let expected = format!(
        "Web search stopped: {SEARCH_SETUP_MESSAGE}. Direct profile checks are unaffected."
    );
    assert_eq!(detail.search_error.as_deref(), Some(expected.as_str()));
    assert!(detail.web_results.is_empty());

    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert!(saved.deadline_exceeded);
    assert_eq!(saved.status, "done");
    assert_eq!(saved.search_error.as_deref(), Some(expected.as_str()));
    let usage = h.storage.get_search_usage().await.unwrap();
    assert_eq!(usage.queries, 1);
    assert_eq!(usage.errors, 1);
}

#[tokio::test]
async fn search_runs_concurrently_and_survives_probe_deadline() {
    let fixture = spawn_fixture(|request, _| {
        if request.target.starts_with("/searxng/search") {
            FixtureResponse::json(json!({
                "results": [{
                    "title": "sample mention",
                    "url": "https://example.test/sample",
                    "content": "public mention of sample"
                }]
            }))
        } else {
            FixtureResponse::ok("<html></html>").delay(Duration::from_millis(600))
        }
    })
    .await;
    let site = site_json("slow", &fixture.base, "/slow/{username}", json!({}));
    let storage = Storage::open_in_memory().unwrap();
    let credentials = SearchCredentials {
        searxng_url: format!("{}/searxng", fixture.base),
        ..Default::default()
    };
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_millis(80);
    config.defaults.request_timeout = Duration::from_secs(2);
    let engine = build_engine(
        test_catalog(vec![site]),
        config,
        storage.clone(),
        credentials,
    );
    let runtime = engine
        .start(ScanRequest::new("sample", "standard", true))
        .await
        .unwrap();
    let started = Instant::now();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "deadline should stop the scan promptly, took {:?}",
        started.elapsed()
    );
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(detail.deadline_exceeded);
    assert!(detail.results.is_empty());
    assert!(
        detail.search_error.is_none(),
        "search_error: {:?}",
        detail.search_error
    );
    assert_eq!(detail.web_results.len(), 1);
    assert_eq!(detail.web_results[0].url, "https://example.test/sample");

    let saved = storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.web_results.len(), 1);
    let usage = storage.get_search_usage().await.unwrap();
    assert_eq!(usage.queries, 1);
    assert_eq!(usage.results, 1);
    assert_eq!(usage.errors, 0);
}

#[tokio::test]
async fn cancelled_scan_is_saved_with_cancelled_status() {
    let fixture =
        spawn_fixture(|_, _| FixtureResponse::ok("<html></html>").delay(Duration::from_secs(5)))
            .await;
    let site = site_json("slow", &fixture.base, "/slow/{username}", json!({}));
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_secs(30);
    config.defaults.request_timeout = Duration::from_secs(10);
    let h = harness(test_catalog(vec![site]), config).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    fixture.wait_for_requests(1, Duration::from_secs(2)).await;
    let started = Instant::now();
    assert!(h.engine.cancel(&runtime.id).await);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(runtime.status(), "cancelled");
    let detail = runtime.detail();
    assert_eq!(detail.status, "cancelled");
    assert!(detail.finished_at.is_some());
    assert_eq!(detail.results.len(), 0);
    assert_eq!(detail.completed, 0);
    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.status, "cancelled");
    assert!(saved.finished_at.is_some());
    assert!(!h.engine.cancel("does-not-exist").await);
    // Finished runtimes stay readable for the retention window.
    assert!(h.engine.get(&runtime.id).is_some());
}

#[tokio::test]
async fn delete_scan_does_not_resurrect_deleted_scan() {
    let fixture = spawn_fixture(|_, _| {
        FixtureResponse::ok("<html></html>").delay(Duration::from_millis(250))
    })
    .await;
    let site = site_json("slow", &fixture.base, "/slow/{username}", json!({}));
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_secs(30);
    let h = harness(test_catalog(vec![site]), config).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    fixture.wait_for_requests(1, Duration::from_secs(2)).await;
    assert!(h.engine.delete_scan(&runtime.id).await.unwrap());
    assert!(h.engine.get(&runtime.id).is_none());
    assert!(h.storage.get_scan(&runtime.id).await.unwrap().is_none());
    assert!(h
        .storage
        .list_scans(Default::default())
        .await
        .unwrap()
        .is_empty());
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(h.storage.get_scan(&runtime.id).await.unwrap().is_none());
    assert!(h
        .storage
        .list_scans(Default::default())
        .await
        .unwrap()
        .is_empty());
    assert!(!h.engine.delete_scan(&runtime.id).await.unwrap());
}

#[tokio::test]
async fn unconfigured_search_reports_setup_message_and_records_usage() {
    let fixture = spawn_fixture(|_, _| FixtureResponse::status(404)).await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "standard", true))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert_eq!(detail.results[0].status, "not_found");
    assert!(detail.web_results.is_empty());
    let expected = format!(
        "Web search stopped: {SEARCH_SETUP_MESSAGE}. Direct profile checks are unaffected."
    );
    assert_eq!(detail.search_error.as_deref(), Some(expected.as_str()));
    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.search_error.as_deref(), Some(expected.as_str()));
    let usage = h.storage.get_search_usage().await.unwrap();
    assert_eq!(usage.queries, 1);
    assert_eq!(usage.results, 0);
    assert_eq!(usage.errors, 1);
    assert_eq!(usage.last_error.as_deref(), Some(SEARCH_SETUP_MESSAGE));
    // A 404 needs no baseline probe.
    assert_eq!(fixture.request_count(), 1);
}

#[tokio::test]
async fn deep_scan_search_runs_username_only_query_plan_and_dedupes() {
    let fixture = spawn_fixture(|request, _| {
        if request.target.starts_with("/searxng/search") {
            let params = query_params(&request.target);
            let query = params.get("q").cloned().unwrap_or_default();
            FixtureResponse::json(json!({
                "results": [
                    {
                        "title": format!("<b>sample</b> result for {query}"),
                        "url": "https://www.example.test/shared/?utm_source=newsletter",
                        "content": "Profile of sample"
                    },
                    {
                        "title": "Other",
                        "url": format!("https://other.test/{}", query.len()),
                        "content": "unrelated"
                    }
                ]
            }))
        } else {
            FixtureResponse::status(404)
        }
    })
    .await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let storage = Storage::open_in_memory().unwrap();
    let credentials = SearchCredentials {
        searxng_url: format!("{}/searxng", fixture.base),
        ..Default::default()
    };
    let engine = build_engine(
        test_catalog(vec![site]),
        fast_config(),
        storage.clone(),
        credentials,
    );
    let runtime = engine
        .start(ScanRequest::new("sample", "deep", true))
        .await
        .unwrap();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(!detail.deadline_exceeded);
    assert!(
        detail.search_error.is_none(),
        "search_error: {:?}",
        detail.search_error
    );

    // Deep budget of 3: primary + "profile" + "contact" (never other variants).
    let queries: Vec<String> = fixture
        .requests()
        .iter()
        .filter(|request| request.target.starts_with("/searxng/search"))
        .map(|request| {
            query_params(&request.target)
                .get("q")
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(
        queries,
        vec![
            "\"sample\"".to_string(),
            "\"sample\" profile".to_string(),
            "\"sample\" contact".to_string()
        ]
    );

    // The tracking-parameter variant of the shared URL is deduped across
    // queries; identical other.test URLs collapse too.
    assert_eq!(detail.web_results.len(), 3);
    let first = &detail.web_results[0];
    assert_eq!(
        first.url,
        "https://www.example.test/shared/?utm_source=newsletter"
    );
    assert_eq!(first.domain, "example.test");
    assert_eq!(first.title, "sample result for \"sample\"");
    assert_eq!(first.snippet, "Profile of sample");
    assert_eq!(first.engine, "searxng");
    assert!(detail.web_results[1..]
        .iter()
        .all(|item| item.domain == "other.test"));

    let saved = storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.web_results.len(), 3);
    let usage = storage.get_search_usage().await.unwrap();
    assert_eq!(usage.queries, 3);
    assert_eq!(usage.results, 3);
    assert_eq!(usage.errors, 0);
    assert!(usage.last_error.is_none());
    // Only the username probe runs: a 404 result is already definitive and
    // does not need a control-username baseline request.
    assert_eq!(
        fixture
            .requests()
            .iter()
            .filter(|request| request.target.starts_with("/u/"))
            .count(),
        1
    );
}

#[tokio::test]
async fn search_phase_timeout_keeps_direct_results_and_sets_message() {
    let fixture = spawn_fixture(|request, _| {
        if request.target.starts_with("/searxng/search") {
            FixtureResponse::ok("{}").delay(Duration::from_secs(2))
        } else {
            FixtureResponse::status(404)
        }
    })
    .await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let storage = Storage::open_in_memory().unwrap();
    let credentials = SearchCredentials {
        searxng_url: format!("{}/searxng", fixture.base),
        ..Default::default()
    };
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_millis(120);
    config.defaults.request_timeout = Duration::from_secs(2);
    let engine = build_engine(
        test_catalog(vec![site]),
        config,
        storage.clone(),
        credentials,
    );
    let runtime = engine
        .start(ScanRequest::new("sample", "standard", true))
        .await
        .unwrap();
    let started = Instant::now();
    wait_finished(&runtime, Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "search timeout should be prompt, took {:?}",
        started.elapsed()
    );
    let detail = runtime.detail();
    assert_eq!(detail.status, "done");
    assert!(
        !detail.deadline_exceeded,
        "a search timeout must not mark direct checks as deadline exceeded"
    );
    assert_eq!(detail.results.len(), 1);
    assert_eq!(detail.results[0].status, "not_found");
    assert!(detail.web_results.is_empty());
    assert_eq!(
        detail.search_error.as_deref(),
        Some(crate::SEARCH_TIMEOUT_MESSAGE)
    );
    let saved = storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(
        saved.search_error.as_deref(),
        Some(crate::SEARCH_TIMEOUT_MESSAGE)
    );
    assert_eq!(saved.results.len(), 1);
    let usage = storage.get_search_usage().await.unwrap();
    assert_eq!(usage.queries, 1);
    assert_eq!(usage.errors, 0);
}

#[tokio::test]
async fn partial_snapshot_is_saved_every_twelve_completed_probes() {
    let fixture = spawn_fixture(|request, _| {
        if request.target.starts_with("/slow/") {
            FixtureResponse::ok("<html></html>").delay(Duration::from_secs(3))
        } else {
            FixtureResponse::status(404)
        }
    })
    .await;
    let mut sites = Vec::new();
    for index in 0..12 {
        sites.push(site_json(
            &format!("fast-{index:02}"),
            &fixture.base,
            "/fast/{username}",
            json!({}),
        ));
    }
    sites.push(site_json(
        "slow",
        &fixture.base,
        "/slow/{username}",
        json!({}),
    ));
    let mut config = fast_config();
    config.defaults.scan_deadline = Duration::from_secs(15);
    config.defaults.request_timeout = Duration::from_secs(10);
    let h = harness(test_catalog(sites), config).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut partial = None;
    while tokio::time::Instant::now() < deadline {
        if let Some(saved) = h.storage.get_scan(&runtime.id).await.unwrap() {
            if saved.completed == 12 && saved.status == "running" {
                partial = Some(saved);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let partial = partial.expect("expected a partial snapshot after 12 completed probes");
    assert_eq!(partial.results.len(), 12);
    assert_eq!(partial.total, 13);
    assert_eq!(partial.completed, 12);
    assert_eq!(partial.finished_at, None);
    assert_eq!(runtime.status(), "running");

    assert!(h.engine.cancel(&runtime.id).await);
    assert_eq!(runtime.status(), "cancelled");
    let saved = h.storage.get_scan(&runtime.id).await.unwrap().unwrap();
    assert_eq!(saved.status, "cancelled");
    assert_eq!(saved.results.len(), 12);
    assert_eq!(saved.completed, 12);
    assert!(saved.finished_at.is_some());
}

#[tokio::test]
async fn start_validates_input_and_clamps_concurrency() {
    let fixture = spawn_fixture(|_, _| FixtureResponse::status(404)).await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let h = harness(test_catalog(vec![site]), fast_config()).await;

    match h.engine.start(ScanRequest::new("a", "quick", false)).await {
        Err(EngineError::InvalidRequest(message)) => {
            assert!(message.contains("at least 2 characters"), "{message}");
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(runtime) => panic!("expected validation error, started {}", runtime.id),
    }
    match h
        .engine
        .start(ScanRequest::new("sample", "turbo", false))
        .await
    {
        Err(EngineError::InvalidRequest(message)) => {
            assert!(message.contains("quick, standard or deep"), "{message}");
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(runtime) => panic!("expected validation error, started {}", runtime.id),
    }
    assert!(h
        .storage
        .list_scans(Default::default())
        .await
        .unwrap()
        .is_empty());

    let low = h
        .engine
        .start(ScanRequest::new("@sample", "quick", false).with_concurrency(Some(1)))
        .await
        .unwrap();
    assert_eq!(low.username, "sample");
    assert_eq!(low.concurrency, 4);
    let high = h
        .engine
        .start(ScanRequest::new("sample", "quick", false).with_concurrency(Some(500)))
        .await
        .unwrap();
    assert_eq!(high.concurrency, 64);
    let defaulted = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    assert_eq!(defaulted.concurrency, 8);
    for runtime in [low, high, defaulted] {
        wait_finished(&runtime, Duration::from_secs(5)).await;
        assert_eq!(runtime.status(), "done");
    }
    assert_eq!(h.engine.active_scan_count(), 0);
    assert_eq!(h.storage.count_scans(Default::default()).await.unwrap(), 3);
}

#[tokio::test]
async fn wait_finished_observes_scans_that_finished_before_waiting() {
    let fixture = spawn_fixture(|_, _| FixtureResponse::status(404)).await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let runtime = h
        .engine
        .start(ScanRequest::new("sample", "quick", false))
        .await
        .unwrap();
    // Let the scan finish without anyone awaiting it. Completion must still
    // be observable even though no watch receiver existed at finish time.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(runtime.status(), "done");
    assert!(runtime.wait_finished(Duration::from_millis(200)).await);
    // cancel() and delete_scan() rely on the same completion signal and must
    // not stall for their 5 s grace window on an already-finished scan.
    let started = Instant::now();
    assert!(h.engine.cancel(&runtime.id).await);
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn finished_runtimes_are_pruned_beyond_retention_cap() {
    let fixture = spawn_fixture(|_, _| FixtureResponse::status(404)).await;
    let site = site_json("example", &fixture.base, "/u/{username}", json!({}));
    let h = harness(test_catalog(vec![site]), fast_config()).await;
    let total = crate::MAX_FINISHED_RUNTIMES + 2;
    let mut ids = Vec::new();
    for _ in 0..total {
        let runtime = h
            .engine
            .start(ScanRequest::new("sample", "quick", false))
            .await
            .unwrap();
        wait_finished(&runtime, Duration::from_secs(5)).await;
        ids.push(runtime.id.clone());
    }
    assert_eq!(
        h.engine.retained_runtime_count(),
        crate::MAX_FINISHED_RUNTIMES
    );
    assert!(h.engine.get(&ids[0]).is_none());
    assert!(h.engine.get(&ids[1]).is_none());
    assert!(h.engine.get(&ids[total - 1]).is_some());
    // In-memory pruning never deletes persisted history.
    assert_eq!(
        h.storage.count_scans(Default::default()).await.unwrap(),
        total as i64
    );
}

//! Optional web-search providers for Trace.
//!
//! Direct profile checks are the core of Trace. This crate adds the long tail
//! through pluggable search providers (Brave, Serper, Tavily and SearXNG).
//! Providers are tried in priority order; if one returns nothing or errors, the
//! next configured provider is attempted. No HTML scraping fallback is used.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use trace_core::text::clean_search_text;
use trace_core::{SearchCredentials, WebResult};

pub const SEARCH_SETUP_MESSAGE: &str = "No search provider is configured. Add a Brave, Serper, or Tavily API key, or configure a SearXNG instance.";

#[derive(Debug, Error)]
#[error("{0}")]
pub struct SearchError(pub String);

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ProviderStatus {
    pub engines: Vec<String>,
    pub primary: String,
    pub configured: bool,
    pub last_error: Option<String>,
}

/// Endpoint overrides, mainly useful for tests or self-hosted proxies.
#[derive(Debug, Clone)]
pub struct SearchEndpoints {
    pub brave: String,
    pub serper: String,
    pub tavily: String,
}

impl Default for SearchEndpoints {
    fn default() -> Self {
        Self {
            brave: "https://api.search.brave.com/res/v1/web/search".into(),
            serper: "https://google.serper.dev/search".into(),
            tavily: "https://api.tavily.com/search".into(),
        }
    }
}

#[derive(Debug)]
enum ProviderError {
    Http(u16),
    Timeout,
    Network(&'static str),
    Invalid(&'static str),
}

struct Inner {
    client: reqwest::Client,
    credentials: RwLock<SearchCredentials>,
    last_error: RwLock<Option<String>>,
    endpoints: SearchEndpoints,
}

/// Cloneable, thread-safe search service.
#[derive(Clone)]
pub struct SearchService {
    inner: Arc<Inner>,
}

impl SearchService {
    pub fn new(client: reqwest::Client, credentials: SearchCredentials) -> Self {
        Self::with_endpoints(client, credentials, SearchEndpoints::default())
    }

    pub fn with_endpoints(
        client: reqwest::Client,
        credentials: SearchCredentials,
        endpoints: SearchEndpoints,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                client,
                credentials: RwLock::new(credentials.normalized()),
                last_error: RwLock::new(None),
                endpoints,
            }),
        }
    }

    pub fn credentials(&self) -> SearchCredentials {
        self.inner.credentials.read().clone()
    }

    pub fn set_credentials(&self, credentials: SearchCredentials) {
        *self.inner.credentials.write() = credentials.normalized();
        *self.inner.last_error.write() = None;
    }

    pub fn last_error(&self) -> Option<String> {
        self.inner.last_error.read().clone()
    }

    pub fn status(&self) -> ProviderStatus {
        let credentials = self.credentials();
        let engines: Vec<String> = credentials
            .engines()
            .into_iter()
            .map(str::to_string)
            .collect();
        ProviderStatus {
            configured: !engines.is_empty(),
            primary: engines
                .first()
                .cloned()
                .unwrap_or_else(|| "none".to_string()),
            engines,
            last_error: self.last_error(),
        }
    }

    /// Run a search query, trying each configured engine in priority order.
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<WebResult>, SearchError> {
        let credentials = self.credentials();
        let engines = credentials.engines();
        if engines.is_empty() {
            *self.inner.last_error.write() = Some(SEARCH_SETUP_MESSAGE.to_string());
            return Err(SearchError(SEARCH_SETUP_MESSAGE.to_string()));
        }
        let limit = limit.clamp(1, 20);
        let mut errors: Vec<String> = Vec::new();
        for engine in engines {
            let outcome = match engine {
                "brave" => self.brave(&credentials, query, limit).await,
                "serper" => self.serper(&credentials, query, limit).await,
                "tavily" => self.tavily(&credentials, query, limit).await,
                _ => self.searxng(&credentials, query, limit).await,
            };
            match outcome {
                Ok(results) => {
                    if !results.is_empty() {
                        *self.inner.last_error.write() = None;
                        return Ok(sanitize_results(results));
                    }
                }
                Err(error) => errors.push(match error {
                    ProviderError::Http(429) => {
                        format!("{engine}: rate limited (HTTP 429)")
                    }
                    ProviderError::Http(status) => {
                        format!("{engine}: provider returned HTTP {status}")
                    }
                    ProviderError::Timeout => format!("{engine}: request timed out"),
                    ProviderError::Network(kind) => {
                        format!("{engine}: network error ({kind})")
                    }
                    ProviderError::Invalid(kind) => {
                        format!("{engine}: invalid response ({kind})")
                    }
                }),
            }
        }
        if !errors.is_empty() {
            let start = errors.len().saturating_sub(2);
            let message = errors[start..].join("; ");
            *self.inner.last_error.write() = Some(message.clone());
            return Err(SearchError(message));
        }
        *self.inner.last_error.write() = None;
        Ok(Vec::new())
    }

    async fn send_json(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<serde_json::Value, ProviderError> {
        let response = request.send().await.map_err(classify_reqwest_error)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(ProviderError::Http(status));
        }
        response
            .json::<serde_json::Value>()
            .await
            .map_err(|_| ProviderError::Invalid("JSON"))
    }

    async fn brave(
        &self,
        credentials: &SearchCredentials,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebResult>, ProviderError> {
        let request = self
            .inner
            .client
            .get(&self.inner.endpoints.brave)
            .query(&[
                ("q", query.to_string()),
                ("count", limit.min(20).to_string()),
                ("safesearch", "moderate".to_string()),
            ])
            .header("X-Subscription-Token", &credentials.brave_api_key)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(18));
        let data = self.send_json(request).await?;
        let mut results = Vec::new();
        if let Some(items) = data
            .get("web")
            .and_then(|web| web.get("results"))
            .and_then(|value| value.as_array())
        {
            for item in items {
                results.push(WebResult {
                    title: string_field(item, "title"),
                    url: string_field(item, "url"),
                    snippet: string_field(item, "description"),
                    engine: "brave".into(),
                    domain: String::new(),
                });
            }
        }
        Ok(results)
    }

    async fn serper(
        &self,
        credentials: &SearchCredentials,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebResult>, ProviderError> {
        let request = self
            .inner
            .client
            .post(&self.inner.endpoints.serper)
            .json(&serde_json::json!({
                "q": query,
                "num": limit.min(20),
            }))
            .header("X-API-KEY", &credentials.serper_api_key)
            .header("Content-Type", "application/json")
            .timeout(Duration::from_secs(18));
        let data = self.send_json(request).await?;
        let mut results = Vec::new();
        if let Some(items) = data.get("organic").and_then(|value| value.as_array()) {
            for item in items {
                results.push(WebResult {
                    title: string_field(item, "title"),
                    url: string_field(item, "link"),
                    snippet: string_field(item, "snippet"),
                    engine: "serper".into(),
                    domain: String::new(),
                });
            }
        }
        Ok(results)
    }

    async fn tavily(
        &self,
        credentials: &SearchCredentials,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebResult>, ProviderError> {
        let request = self
            .inner
            .client
            .post(&self.inner.endpoints.tavily)
            .json(&serde_json::json!({
                "api_key": credentials.tavily_api_key,
                "query": query,
                "max_results": limit.min(20),
                "search_depth": "basic",
                "include_answer": false,
            }))
            .timeout(Duration::from_secs(22));
        let data = self.send_json(request).await?;
        let mut results = Vec::new();
        if let Some(items) = data.get("results").and_then(|value| value.as_array()) {
            for item in items {
                results.push(WebResult {
                    title: string_field(item, "title"),
                    url: string_field(item, "url"),
                    snippet: string_field(item, "content"),
                    engine: "tavily".into(),
                    domain: String::new(),
                });
            }
        }
        Ok(results)
    }

    async fn searxng(
        &self,
        credentials: &SearchCredentials,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebResult>, ProviderError> {
        let endpoint = format!("{}/search", credentials.searxng_url.trim_end_matches('/'));
        let request = self
            .inner
            .client
            .get(endpoint)
            .query(&[
                ("q", query.to_string()),
                ("format", "json".to_string()),
                ("safesearch", "1".to_string()),
            ])
            .timeout(Duration::from_secs(20));
        let data = self.send_json(request).await?;
        let mut results = Vec::new();
        if let Some(items) = data.get("results").and_then(|value| value.as_array()) {
            for item in items.iter().take(limit) {
                results.push(WebResult {
                    title: string_field(item, "title"),
                    url: string_field(item, "url"),
                    snippet: string_field(item, "content"),
                    engine: "searxng".into(),
                    domain: String::new(),
                });
            }
        }
        Ok(results)
    }
}

fn string_field(item: &serde_json::Value, key: &str) -> String {
    match item.get(key) {
        Some(serde_json::Value::String(value)) => value.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn classify_reqwest_error(error: reqwest::Error) -> ProviderError {
    if error.is_timeout() {
        ProviderError::Timeout
    } else if error.is_connect() {
        ProviderError::Network("ConnectError")
    } else if error.is_decode() {
        ProviderError::Invalid("DecodeError")
    } else {
        ProviderError::Network("RequestError")
    }
}

/// Strip provider markup, decode entities and trim URLs.
pub fn sanitize_results(results: Vec<WebResult>) -> Vec<WebResult> {
    results
        .into_iter()
        .map(|item| WebResult {
            title: clean_search_text(&item.title, 240),
            snippet: clean_search_text(&item.snippet, 420),
            url: item.url.trim().to_string(),
            engine: item.engine,
            domain: item.domain,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_fixture(status: u16, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 65536];
                    let mut filled = 0usize;
                    // Read headers and, if present, the request body.
                    loop {
                        let Ok(read) = socket.read(&mut buffer[filled..]).await else {
                            return;
                        };
                        if read == 0 {
                            break;
                        }
                        filled += read;
                        let text = String::from_utf8_lossy(&buffer[..filled]).to_string();
                        if let Some(header_end) = text.find("\r\n\r\n") {
                            let content_length = text
                                .lines()
                                .find_map(|line| {
                                    let lower = line.to_ascii_lowercase();
                                    lower
                                        .strip_prefix("content-length:")
                                        .and_then(|value| value.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            if filled >= header_end + 4 + content_length {
                                break;
                            }
                        }
                        if filled == buffer.len() {
                            break;
                        }
                    }
                    let reason = match status {
                        200 => "OK",
                        429 => "Too Many Requests",
                        500 => "Internal Server Error",
                        _ => "Error",
                    };
                    let response = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn unconfigured_search_reports_setup_instructions() {
        let service = SearchService::new(reqwest::Client::new(), SearchCredentials::default());
        let error = service.search("\"example\"", 10).await.unwrap_err();
        assert!(error
            .to_string()
            .contains("No search provider is configured"));
        let status = service.status();
        assert!(!status.configured);
        assert_eq!(status.primary, "none");
        assert_eq!(status.last_error.as_deref(), Some(SEARCH_SETUP_MESSAGE));
    }

    #[tokio::test]
    async fn searxng_results_are_sanitized_and_limited() {
        let base = spawn_fixture(
            200,
            r#"{"results":[
                {"title":" <b>Sample</b> &amp; Co ","url":" https://example.test/sample ","content":"Hello &lt;world&gt;"},
                {"title":"Second","url":"https://two.test/","content":"Two"}
            ]}"#,
        )
        .await;
        let creds = SearchCredentials {
            searxng_url: format!("{base}/"),
            ..Default::default()
        };
        let service = SearchService::new(reqwest::Client::new(), creds);
        let status = service.status();
        assert_eq!(status.engines, vec!["searxng"]);
        assert_eq!(status.primary, "searxng");
        let results = service.search("\"sample\"", 1).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Sample & Co");
        assert_eq!(results[0].url, "https://example.test/sample");
        assert_eq!(results[0].snippet, "Hello <world>");
        assert_eq!(results[0].engine, "searxng");
        assert_eq!(service.last_error(), None);
    }

    #[tokio::test]
    async fn rate_limit_is_reported_without_html_fallback() {
        let base = spawn_fixture(429, "{}").await;
        let creds = SearchCredentials {
            brave_api_key: "test-key".into(),
            ..Default::default()
        };
        let endpoints = SearchEndpoints {
            brave: format!("{base}/search"),
            ..Default::default()
        };
        let service = SearchService::with_endpoints(reqwest::Client::new(), creds, endpoints);
        let error = service.search("\"example\"", 10).await.unwrap_err();
        assert!(error.to_string().contains("brave: rate limited (HTTP 429)"));
        assert!(service
            .last_error()
            .unwrap_or_default()
            .contains("rate limited (HTTP 429)"));
    }

    #[tokio::test]
    async fn failing_primary_engine_falls_back_to_next_configured_engine() {
        let failing = spawn_fixture(500, "{}").await;
        let working = spawn_fixture(
            200,
            r#"{"results":[{"title":"Sample result","url":"https://ok.test/sample","content":"ok"}]}"#,
        )
        .await;
        let creds = SearchCredentials {
            brave_api_key: "test-key".into(),
            searxng_url: working,
            ..Default::default()
        };
        let endpoints = SearchEndpoints {
            brave: format!("{failing}/search"),
            ..Default::default()
        };
        let service = SearchService::with_endpoints(reqwest::Client::new(), creds, endpoints);
        let status = service.status();
        assert_eq!(status.engines, vec!["brave", "searxng"]);
        let results = service.search("\"sample\"", 10).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].engine, "searxng");
        assert_eq!(service.last_error(), None);
    }

    #[tokio::test]
    async fn all_failing_engines_report_last_two_errors() {
        let failing = spawn_fixture(500, "{}").await;
        let creds = SearchCredentials {
            brave_api_key: "a".into(),
            serper_api_key: "b".into(),
            tavily_api_key: "c".into(),
            ..Default::default()
        };
        let endpoints = SearchEndpoints {
            brave: format!("{failing}/search"),
            serper: format!("{failing}/search"),
            tavily: format!("{failing}/search"),
        };
        let service = SearchService::with_endpoints(reqwest::Client::new(), creds, endpoints);
        let error = service.search("\"example\"", 10).await.unwrap_err();
        let message = error.to_string();
        assert!(message.contains("serper: provider returned HTTP 500"));
        assert!(message.contains("tavily: provider returned HTTP 500"));
        assert!(!message.contains("brave:"));
    }

    #[test]
    fn sanitize_results_strips_markup() {
        let cleaned = sanitize_results(vec![WebResult {
            title: "  <b>Hello</b>   world ".into(),
            snippet: "a &lt; b &amp; c".into(),
            url: " https://x.test ".into(),
            engine: "brave".into(),
            domain: String::new(),
        }]);
        assert_eq!(cleaned[0].title, "Hello world");
        assert_eq!(cleaned[0].snippet, "a < b & c");
        assert_eq!(cleaned[0].url, "https://x.test");
    }
}

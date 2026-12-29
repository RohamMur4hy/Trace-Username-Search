//! HTTP probe execution, cache/baseline handling and response classification.
//!
//! This module is the only place that turns a `Site` definition into a real
//! HTTP request. Classification itself lives in `trace-core` so it stays pure.

use crate::engine::Engine;
use crate::runtime::ScanRuntime;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, CONTENT_TYPE, USER_AGENT,
};
use reqwest::Method;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use trace_core::classify::{
    build_target, classify, host_key, retry_after_seconds, ClassificationInput,
};
use trace_core::{truncate_chars, utc_now, Site, SiteResult, BASELINE_USERNAME, CACHE_VERSION};

/// Maximum number of response bytes read from a probe. The legacy backend
/// sliced the fully-buffered body to 800k characters; 4 MiB of UTF-8 is always
/// enough to cover that and keeps memory bounded on huge responses.
pub(crate) const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of characters considered by metadata/classification.
pub(crate) const MAX_BODY_CHARS: usize = 800_000;

pub(crate) fn user_agent() -> String {
    format!(
        "Trace/{} (local public-profile scanner)",
        trace_core::APP_VERSION
    )
}

/// SHA-256 cache key for one site/username probe. Matches the legacy key.
pub(crate) fn cache_key(site: &Site, username: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(
        format!(
            "{}|{}|{}|{}",
            CACHE_VERSION, site.id, username, site.probe_url
        )
        .as_bytes(),
    );
    hex::encode(hasher.finalize())
}

/// SHA-256 cache key for the control-username baseline of one site.
pub(crate) fn baseline_key(site: &Site) -> String {
    let mut hasher = Sha256::new();
    hasher.update(
        format!(
            "{}|baseline|{}|{}|{}",
            CACHE_VERSION, site.id, BASELINE_USERNAME, site.probe_url
        )
        .as_bytes(),
    );
    hex::encode(hasher.finalize())
}

/// Build an error result using the same defaults as the legacy backend.
pub(crate) fn error_result(
    site: &Site,
    username: &str,
    exact: bool,
    message: &str,
    started: Option<Instant>,
) -> SiteResult {
    let elapsed_ms = started
        .map(|start| start.elapsed().as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    let (probe_url, display_url, _) = build_target(site, username);
    SiteResult {
        site_id: site.id.clone(),
        site_name: site.name.clone(),
        category: site.category.clone(),
        category_label: site.category_label.clone(),
        url: display_url,
        probe_url,
        status: "error".to_string(),
        confidence: 0,
        http_status: None,
        title: site.name.clone(),
        description: String::new(),
        avatar: String::new(),
        evidence: truncate_chars(message, 300),
        reason: "request failed".to_string(),
        variant: username.to_string(),
        exact,
        elapsed_ms,
        checked_at: utc_now(),
        cached: false,
        verified: None,
        protected: !site.protection.is_empty(),
        protection: site.protection.clone(),
        priority: site.priority,
        reliability: site.reliability.clone(),
        experimental: site.experimental,
        final_url: String::new(),
    }
}

fn user_agent_header() -> HeaderValue {
    static VALUE: OnceLock<HeaderValue> = OnceLock::new();
    VALUE
        .get_or_init(|| {
            HeaderValue::from_str(&user_agent())
                .unwrap_or_else(|_| HeaderValue::from_static("Trace"))
        })
        .clone()
}

fn build_headers(site: &Site, body: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, user_agent_header());
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
        ),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("en-US,en;q=0.9,fa;q=0.7"),
    );
    headers.insert(
        HeaderName::from_static("upgrade-insecure-requests"),
        HeaderValue::from_static("1"),
    );
    for (key, value) in &site.headers {
        let Ok(name) = HeaderName::from_bytes(key.as_bytes()) else {
            continue;
        };
        let Ok(parsed) = HeaderValue::from_str(value) else {
            continue;
        };
        headers.insert(name, parsed);
    }
    if site.method.eq_ignore_ascii_case("POST") {
        if let Some(body) = body.filter(|value| !value.is_empty()) {
            if !headers.contains_key(CONTENT_TYPE) {
                let trimmed = body.trim_start();
                let content_type = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                    "application/json"
                } else {
                    "application/x-www-form-urlencoded"
                };
                headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
            }
        }
    }
    headers
}

async fn read_body_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, reqwest::Error> {
    let mut body = Vec::new();
    while body.len() < limit {
        match response.chunk().await? {
            Some(chunk) => {
                let remaining = limit - body.len();
                let take = remaining.min(chunk.len());
                body.extend_from_slice(&chunk[..take]);
                if take < chunk.len() {
                    break;
                }
            }
            None => break,
        }
    }
    Ok(body)
}

/// Decode a response body using the charset in `Content-Type`, falling back to
/// lossy UTF-8 (the same default as httpx's `Response.text`).
pub(crate) fn decode_body(bytes: &[u8], content_type: &str) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let charset = content_type.split(';').skip(1).find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        if key.trim().eq_ignore_ascii_case("charset") {
            let label = value.trim().trim_matches('"').trim_matches('\'');
            if !label.is_empty() {
                return Some(label.to_string());
            }
        }
        None
    });
    if let Some(label) = charset {
        if let Some(encoding) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            let (text, _, _) = encoding.decode(bytes);
            return text.into_owned();
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn error_chain(error: &reqwest::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |text: String| {
        let text = text.trim().to_string();
        if !text.is_empty()
            && !parts
                .last()
                .map(|last| last.contains(&text) || text.contains(last.as_str()))
                .unwrap_or(false)
        {
            parts.push(text);
        }
    };
    push(error.to_string());
    let mut source = std::error::Error::source(error);
    while let Some(current) = source {
        push(current.to_string());
        source = current.source();
    }
    parts.join(": ")
}

/// Translate a reqwest transport error into the legacy user-facing evidence.
pub(crate) fn request_error_message(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "Request timed out".to_string();
    }
    let detail = error_chain(error);
    let lowered = detail.to_lowercase();
    const WRITE_MARKERS: [&str; 10] = [
        "connection closed before message completed",
        "broken pipe",
        "connection reset by peer",
        "connection aborted",
        "connection closed",
        "failed to write",
        "unexpected eof",
        "peer closed",
        "not connected",
        "incomplete message",
    ];
    if WRITE_MARKERS.iter().any(|marker| lowered.contains(marker)) {
        let base =
            "Connection failed while sending the request; check the network and try again later.";
        if detail.is_empty() {
            return base.to_string();
        }
        return format!("{base} ({detail})");
    }
    const PROTOCOL_MARKERS: [&str; 5] = [
        "invalid http",
        "invalid header",
        "message head",
        "malformed",
        "protocol error",
    ];
    if PROTOCOL_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
    {
        let detail = if detail.is_empty() {
            "ProtocolError".to_string()
        } else {
            detail
        };
        return format!(
            "HTTP protocol error: {detail}. This is a connection failure, not a profile result."
        );
    }
    let detail = if detail.is_empty() {
        "RequestError".to_string()
    } else {
        detail
    };
    format!("Network error: {detail}")
}

impl Engine {
    /// Probe a site for a username with cache lookup and baseline verification.
    ///
    /// `Err` is reserved for unexpected storage failures (mirroring exceptions
    /// in the legacy worker); network failures become `error`/`blocked` results.
    pub(crate) async fn check_site(
        &self,
        runtime: &ScanRuntime,
        site: &Site,
        username: &str,
        exact: bool,
        use_cache: bool,
    ) -> Result<SiteResult, String> {
        let key = cache_key(site, username);
        let cached = if use_cache {
            self.storage()
                .get_cache::<SiteResult>(&key, self.cache_ttl_seconds())
                .await
                .map_err(|error| format!("StorageError: {error}"))?
        } else {
            None
        };
        let mut result = match cached {
            Some(cached) => {
                let mut result = cached;
                result.cached = true;
                result.elapsed_ms = 0;
                result
            }
            None => {
                let result = self
                    .perform_check(site, username, exact, runtime.request_timeout())
                    .await;
                if result.status != "error" && result.status != "blocked" {
                    let _ = self.storage().set_cache(&key, &result).await;
                }
                result
            }
        };
        if result.status == "found" || result.status == "likely" {
            result = self
                .verify_result(runtime, site, result)
                .await
                .map_err(|error| format!("StorageError: {error}"))?;
        }
        Ok(result)
    }

    /// Check a control username to detect sites whose positive marker is
    /// unreliable, then adjust the result exactly like the legacy verifier.
    pub(crate) async fn verify_result(
        &self,
        runtime: &ScanRuntime,
        site: &Site,
        result: SiteResult,
    ) -> Result<SiteResult, trace_storage::StorageError> {
        if result.verified.is_some() {
            return Ok(result);
        }
        let key = baseline_key(site);
        let mut baseline = self
            .storage()
            .get_cache::<SiteResult>(&key, self.baseline_ttl_seconds())
            .await?;
        if baseline.is_none() {
            let fresh = self
                .perform_check(site, BASELINE_USERNAME, false, runtime.request_timeout())
                .await;
            if fresh.status != "error" {
                let _ = self.storage().set_cache(&key, &fresh).await;
            }
            baseline = Some(fresh);
        }
        let baseline = baseline.expect("baseline was loaded or freshly checked");
        let mut result = result;
        match baseline.status.as_str() {
            "not_found" => {
                result.verified = Some(true);
                result.confidence = (result.confidence + 2).min(98);
                result.evidence =
                    format!("{} · verified against a control username", result.evidence);
            }
            "found" | "likely" | "possible" => {
                result.verified = Some(false);
                result.status = "possible".to_string();
                result.confidence = result.confidence.min(25);
                result.reason = "unstable check".to_string();
                result.evidence = format!(
                    "{} · warning: the site returned a positive signal for a control username",
                    result.evidence
                );
            }
            status => {
                result.verified = Some(false);
                result.evidence = format!("{} · baseline unavailable ({status})", result.evidence);
            }
        }
        Ok(result)
    }

    /// Execute one network probe (no cache and no baseline verification).
    pub(crate) async fn perform_check(
        &self,
        site: &Site,
        username: &str,
        exact: bool,
        request_timeout: Duration,
    ) -> SiteResult {
        let started = Instant::now();
        let (url, display_url, body) = build_target(site, username);
        let headers = build_headers(site, body.as_deref());
        let host = host_key(&url);

        let Some(_gate_guard) = self.gate().acquire(&host).await else {
            let mut result = error_result(
                site,
                username,
                exact,
                crate::HOST_COOLDOWN_EVIDENCE,
                Some(started),
            );
            result.status = "blocked".to_string();
            result.reason = "host cooldown".to_string();
            return result;
        };

        let is_post = site.method.eq_ignore_ascii_case("POST");
        let method = if is_post { Method::POST } else { Method::GET };
        let mut builder = self
            .client()
            .request(method.clone(), &url)
            .headers(headers)
            .timeout(request_timeout);
        if is_post {
            if let Some(body) = body {
                builder = builder.body(body);
            }
        }
        let response = match builder.send().await {
            Ok(response) => response,
            Err(error) => {
                let message = request_error_message(&error);
                return error_result(site, username, exact, &message, Some(started));
            }
        };

        let status_code = response.status().as_u16();
        let response_url = response.url().to_string();
        let mut header_pairs: Vec<(String, String)> = Vec::new();
        let mut content_type = String::new();
        let mut retry_after: Option<String> = None;
        for (name, value) in response.headers().iter() {
            let key = name.as_str().to_string();
            let val = value.to_str().unwrap_or("").to_string();
            if key.eq_ignore_ascii_case("content-type") && content_type.is_empty() {
                content_type = val.clone();
            }
            if key.eq_ignore_ascii_case("retry-after") && retry_after.is_none() {
                retry_after = Some(val.clone());
            }
            header_pairs.push((key, val));
        }

        // Body read/decode failures are best-effort: classify with empty text,
        // exactly like the legacy `_analyze` try/except around `response.text`.
        let text = match read_body_limited(response, MAX_BODY_BYTES).await {
            Ok(bytes) => truncate_chars(&decode_body(&bytes, &content_type), MAX_BODY_CHARS),
            Err(_) => String::new(),
        };

        let classification = classify(&ClassificationInput {
            site,
            username,
            exact,
            status_code,
            final_url: &response_url,
            requested_url: &url,
            display_url: &display_url,
            headers: &header_pairs,
            text: &text,
            content_type: &content_type,
        });

        if classification.status == "blocked" {
            let seconds = retry_after_seconds(retry_after.as_deref()).unwrap_or(300.0);
            self.gate().cool_down(&host, seconds);
        }

        let result = SiteResult {
            site_id: site.id.clone(),
            site_name: site.name.clone(),
            category: site.category.clone(),
            category_label: site.category_label.clone(),
            url: display_url,
            probe_url: url,
            status: classification.status,
            confidence: classification.confidence,
            http_status: Some(status_code),
            title: classification.title,
            description: classification.description,
            avatar: classification.avatar,
            evidence: classification.evidence,
            reason: classification.reason,
            variant: username.to_string(),
            exact,
            elapsed_ms: started.elapsed().as_millis().min(i64::MAX as u128) as i64,
            checked_at: utc_now(),
            cached: false,
            verified: None,
            protected: !site.protection.is_empty(),
            protection: site.protection.clone(),
            priority: site.priority,
            reliability: site.reliability.clone(),
            experimental: site.experimental,
            final_url: response_url,
        };
        drop(_gate_guard);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_match_legacy_sha256_format() {
        let mut site = Site {
            id: "example".into(),
            probe_url: "https://example.test/{username}".into(),
            ..Site::default()
        };
        // Known-answer check computed independently for
        // sha256("4|example|sample|https://example.test/{username}").
        assert_eq!(
            cache_key(&site, "sample"),
            "5804152dec21c5b077f571f98d60693140f5a79fb8017c4456f1ee8056d6512c"
        );
        assert_eq!(
            cache_key(&site, "sample"),
            cache_key(&site.clone(), "sample")
        );
        assert_ne!(cache_key(&site, "sample"), cache_key(&site, "other"));
        assert_ne!(cache_key(&site, "sample"), baseline_key(&site));
        assert_eq!(cache_key(&site, "sample").len(), 64);
        assert_eq!(baseline_key(&site).len(), 64);
        // Cache keys do not depend on display-only fields.
        site.strip_chars = ".".into();
        site.name = "Renamed".into();
        assert_eq!(
            cache_key(&site, "sample"),
            "5804152dec21c5b077f571f98d60693140f5a79fb8017c4456f1ee8056d6512c"
        );
    }

    #[test]
    fn decode_body_honours_charset_and_falls_back_to_utf8() {
        assert_eq!(
            decode_body("café".as_bytes(), "text/html; charset=utf-8"),
            "café"
        );
        // Windows-1256 bytes for "سلام" should decode when charset is given.
        let arabic = [0xD3, 0xE1, 0xC7, 0xE3];
        assert_eq!(
            decode_body(&arabic, "text/html; charset=windows-1256"),
            "سلام"
        );
        assert_eq!(
            decode_body(&[0xff, 0xfe, 0x41], "text/plain"),
            "\u{fffd}\u{fffd}A"
        );
        assert_eq!(decode_body(b"", "text/html"), "");
    }

    #[test]
    fn error_results_use_normalized_and_quoted_urls() {
        let mut medium = Site {
            id: "medium".into(),
            name: "Medium".into(),
            probe_url: "https://medium.com/@{username}/about".into(),
            url: "https://medium.com/@{username}".into(),
            strip_chars: ".".into(),
            ..Site::default()
        };
        let result = error_result(&medium, "john.doe", true, "boom", None);
        assert_eq!(result.probe_url, "https://medium.com/@johndoe/about");
        assert_eq!(result.url, "https://medium.com/@johndoe");
        assert_eq!(result.status, "error");
        assert_eq!(result.title, "Medium");
        assert_eq!(result.variant, "john.doe");
        assert_eq!(result.evidence, "boom");
        medium.strip_chars.clear();
        let unicode = error_result(&medium, "علی تست", false, "boom", None);
        assert!(unicode
            .probe_url
            .contains("%D8%B9%D9%84%DB%8C%20%D8%AA%D8%B3%D8%AA"));
        assert!(!unicode.exact);
    }

    #[test]
    fn build_headers_override_defaults_and_set_post_content_type() {
        let mut site = Site {
            id: "post".into(),
            method: "POST".into(),
            body: Some("  {\"u\":\"{username}\"}".into()),
            ..Site::default()
        };
        site.headers.insert("X-Custom".into(), "value".into());
        let headers = build_headers(&site, site.body.as_deref());
        assert_eq!(headers.get("x-custom").unwrap(), "value");
        assert_eq!(headers.get(CONTENT_TYPE).unwrap(), "application/json");
        assert!(headers
            .get(ACCEPT_LANGUAGE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("fa"));

        site.headers
            .insert("content-type".into(), "application/x-custom".into());
        let headers = build_headers(&site, site.body.as_deref());
        assert_eq!(headers.get(CONTENT_TYPE).unwrap(), "application/x-custom");

        let form_site = Site {
            body: Some("a=1&b={username}".into()),
            method: "POST".into(),
            ..Site::default()
        };
        let headers = build_headers(&form_site, form_site.body.as_deref());
        assert_eq!(
            headers.get(CONTENT_TYPE).unwrap(),
            "application/x-www-form-urlencoded"
        );
    }
}

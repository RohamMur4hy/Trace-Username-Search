//! Pure classification rules for profile probes.
//!
//! Every decision here mirrors the legacy `ScanManager._analyze` logic so the
//! regression contracts (site-specific markers winning over generic HTTP
//! heuristics, control-username baseline verification, JS-shell detection,
//! redirect handling) keep working without any networking dependency.

use crate::metadata::extract_metadata;
use crate::models::Site;
use crate::text::{normalize_username, truncate_chars};
use crate::urls::quote_component;
use std::sync::OnceLock;
use std::time::SystemTime;
use url::Url;

pub const COMMON_NOT_FOUND: [&str; 15] = [
    "page not found",
    "user not found",
    "profile not found",
    "this account doesn't exist",
    "this account does not exist",
    "sorry, this page",
    "couldn't find",
    "could not find",
    "no user",
    "doesn't exist",
    "does not exist",
    "isn't available",
    "is not available",
    "no longer available",
    "account suspended",
];

pub const BLOCK_STATUS_CODES: [u16; 7] = [401, 403, 407, 429, 451, 503, 999];
pub const CHALLENGE_MARKERS: [&str; 9] = [
    "client challenge",
    "checking your browser",
    "verify you are human",
    "verify you are a human",
    "enable javascript and cookies to continue",
    "just a moment...",
    "attention required",
    "captcha-delivery",
    "cf-chl",
];
pub const REJECT_STATUS_CODES: [u16; 6] = [202, 400, 406, 409, 418, 425];

const LOGIN_WALL_MARKERS: [&str; 6] = [
    "authwall",
    "sign in to continue",
    "log in to continue",
    "login to continue",
    "please log in",
    "please sign in",
];
const REDIRECT_LOGIN_MARKERS: [&str; 5] = ["login", "signin", "sign-in", "checkpoint", "consent"];
const REDIRECT_BOT_MARKERS: [&str; 4] = ["captcha", "challenge", "verify", "within.website"];
const HOME_REDIRECT_MARKERS: [&str; 6] = [
    "login",
    "signin",
    "sign-in",
    "consent",
    "authwall",
    "checkpoint",
];

/// Result of applying the classification rules to one HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub status: String,
    pub confidence: i64,
    pub evidence: String,
    pub reason: String,
    pub title: String,
    pub description: String,
    pub avatar: String,
}

/// Everything the pure classifier needs to know about a probe response.
pub struct ClassificationInput<'a> {
    pub site: &'a Site,
    pub username: &'a str,
    pub exact: bool,
    pub status_code: u16,
    pub final_url: &'a str,
    pub requested_url: &'a str,
    pub display_url: &'a str,
    pub headers: &'a [(String, String)],
    pub text: &'a str,
    pub content_type: &'a str,
}

/// Parse a `Retry-After` header value (seconds or HTTP date) into a delay of
/// at least one second.
pub fn retry_after_seconds(value: Option<&str>) -> Option<f64> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(seconds) = value.parse::<f64>() {
        if seconds.is_finite() {
            return Some(seconds.max(1.0));
        }
    }
    let retry_at = httpdate::parse_http_date(value).ok()?;
    let delay = match retry_at.duration_since(SystemTime::now()) {
        Ok(duration) => duration.as_secs_f64(),
        Err(error) => -error.duration().as_secs_f64(),
    };
    Some(delay.max(1.0))
}

/// Username exactly as it appears in a site's probe URL / body, after Unicode
/// normalization and per-site character stripping.
pub fn target_username(site: &Site, username: &str) -> String {
    let mut clean = normalize_username(username);
    for ch in site.strip_chars.chars() {
        clean = clean.replace(ch, "");
    }
    clean
}

/// Build the probe URL, display URL and optional POST body for a provider.
pub fn build_target(site: &Site, username: &str) -> (String, String, Option<String>) {
    let clean = target_username(site, username);
    let quoted = quote_component(&clean);
    let probe_template = if site.probe_url.is_empty() {
        site.url.as_str()
    } else {
        site.probe_url.as_str()
    };
    let display_template = if site.url.is_empty() {
        probe_template
    } else {
        site.url.as_str()
    };
    let probe = probe_template.replace("{username}", &quoted);
    let display = display_template.replace("{username}", &quoted);
    let body = site
        .body
        .as_ref()
        .filter(|body| !body.is_empty())
        .map(|body| body.replace("{username}", &clean));
    (probe, display, body)
}

/// True when the final URL differs from the requested URL and looks like a
/// redirect to a home page or login gate.
pub fn looks_like_home_redirect(final_url: &str, requested_url: &str) -> bool {
    let (Ok(final_url), Ok(requested)) = (Url::parse(final_url), Url::parse(requested_url)) else {
        return false;
    };
    let final_netloc = (
        final_url.host_str().unwrap_or("").to_lowercase(),
        final_url.port(),
    );
    let requested_netloc = (
        requested.host_str().unwrap_or("").to_lowercase(),
        requested.port(),
    );
    let final_path = final_url.path().trim_end_matches('/');
    let requested_path = requested.path().trim_end_matches('/');
    if final_netloc == requested_netloc && final_path == requested_path {
        return false;
    }
    if final_path.is_empty() && !requested_path.is_empty() {
        return true;
    }
    let lowered = final_path.to_lowercase();
    HOME_REDIRECT_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

pub fn looks_like_login_wall(text: &str) -> bool {
    let lowered = truncate_chars(text, 250_000).to_lowercase();
    LOGIN_WALL_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

pub fn has_generic_not_found(text: &str) -> bool {
    let lowered = truncate_chars(text, 300_000).to_lowercase();
    COMMON_NOT_FOUND
        .iter()
        .any(|marker| lowered.contains(marker))
}

pub fn is_challenge(text: &str) -> bool {
    let lowered = truncate_chars(text, 160_000).to_lowercase();
    CHALLENGE_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

pub fn is_blocked_status(code: u16, haystack: &str) -> bool {
    if BLOCK_STATUS_CODES.contains(&code) {
        return true;
    }
    let lowered = haystack.to_lowercase();
    CHALLENGE_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
}

fn lower_chars(value: &str) -> String {
    value.to_lowercase()
}

fn first_blocked_marker<'a>(site: &'a Site, haystack: &str) -> Option<&'a str> {
    site.blocked_markers
        .iter()
        .find(|marker| !marker.is_empty() && haystack.contains(marker.as_str()))
        .map(|marker| marker.as_str())
}

/// Apply all classification rules to one response.
pub fn classify(input: &ClassificationInput<'_>) -> Classification {
    let site = input.site;
    let code = input.status_code;

    let content_type = input.content_type;
    let text = input.text;
    let mut haystack = String::with_capacity(text.len() + 256);
    haystack.push_str(text);
    haystack.push('\n');
    for (index, (key, value)) in input.headers.iter().enumerate() {
        if index > 0 {
            haystack.push('\n');
        }
        haystack.push_str(key);
        haystack.push_str(": ");
        haystack.push_str(value);
    }

    let metadata = extract_metadata(text, content_type, input.final_url);
    let identity_text = format!("{} {}", metadata.title, metadata.description).to_lowercase();

    let target = target_username(site, input.username);
    let raw = normalize_username(input.username);
    let mut username_candidates: Vec<String> = Vec::new();
    for value in [target.as_str(), raw.as_str()] {
        if !value.is_empty() {
            let lowered = lower_chars(value);
            if !username_candidates.contains(&lowered) {
                username_candidates.push(lowered);
            }
        }
    }
    let username_present = username_candidates
        .iter()
        .any(|candidate| identity_text.contains(candidate.as_str()));

    let expected_code = site.expected_code;
    let missing_code = site.missing_code;
    let expected_marker = site
        .expected_marker
        .as_deref()
        .filter(|value| !value.is_empty());
    let missing_marker = site
        .missing_marker
        .as_deref()
        .filter(|value| !value.is_empty());
    let marker_hit = expected_marker
        .map(|marker| haystack.contains(marker))
        .unwrap_or(false);
    let missing_hit = missing_marker
        .map(|marker| haystack.contains(marker))
        .unwrap_or(false);
    let blocked_hit = first_blocked_marker(site, &haystack);

    let mut status = "possible";
    let mut confidence: i64 = 45;
    let mut evidence = format!("HTTP {code}");
    let mut reason = "ambiguous";

    if let Some(marker) = blocked_hit {
        status = "blocked";
        confidence = 0;
        reason = "login or anti-bot wall";
        evidence = format!("blocked marker: {}", truncate_chars(marker, 90));
    } else if expected_code == Some(code) && expected_marker.is_some() && marker_hit {
        status = "found";
        confidence = if site.reliability == "high" { 96 } else { 88 };
        reason = "expected marker matched";
        evidence = format!(
            "marker: {}",
            truncate_chars(expected_marker.unwrap_or_default(), 100)
        );
    } else if missing_hit {
        status = "not_found";
        confidence = 0;
        reason = "missing marker matched";
        evidence = format!(
            "missing marker: {}",
            truncate_chars(missing_marker.unwrap_or_default(), 80)
        );
    } else if expected_code == Some(code) && expected_marker.is_some() && !marker_hit {
        if looks_like_home_redirect(input.final_url, input.requested_url) {
            status = "blocked";
            confidence = 0;
            reason = "redirected away from profile";
            evidence = format!("redirected to {}", input.final_url);
        } else if looks_like_login_wall(text) {
            status = "blocked";
            confidence = 0;
            reason = "login wall";
            evidence = "the page appears to require a login".to_string();
        } else if has_generic_not_found(text) {
            status = "not_found";
            confidence = 0;
            reason = "generic missing marker";
            evidence = "generic 'not found' text detected".to_string();
        } else if !username_present {
            status = "blocked";
            confidence = 0;
            reason = "no profile metadata";
            evidence =
                "expected marker missing and the username is absent from page metadata; likely a JS shell or gate"
                    .to_string();
        } else {
            status = "possible";
            confidence = 42;
            reason = "expected page but marker missing";
            evidence =
                "expected marker not found; the page mentions the username but needs manual review"
                    .to_string();
        }
    } else if is_blocked_status(code, &haystack) || is_challenge(text) {
        status = "blocked";
        confidence = 0;
        reason = "blocked by site";
        evidence = format!("HTTP {code} — the site refused, throttled, or challenged the request");
    } else if expected_code == Some(200) && code == 200 && expected_marker.is_none() {
        if missing_code == Some(200) {
            if has_generic_not_found(text) {
                status = "not_found";
                confidence = 0;
                reason = "generic missing marker";
                evidence = "generic 'not found' text detected".to_string();
            } else if !username_present {
                status = "blocked";
                confidence = 0;
                reason = "no profile metadata";
                evidence =
                    "HTTP 200 without the username in profile metadata; likely a JS shell or gate"
                        .to_string();
            } else {
                status = "possible";
                confidence = 40;
                reason = "status-only rule is ambiguous";
            }
        } else if looks_like_login_wall(text) {
            status = "blocked";
            confidence = 0;
            reason = "login wall";
            evidence = "the page appears to require a login".to_string();
        } else if has_generic_not_found(text) {
            status = "not_found";
            confidence = 0;
            reason = "generic missing marker";
            evidence = "generic 'not found' text detected".to_string();
        } else if !username_present {
            status = "blocked";
            confidence = 0;
            reason = "no profile metadata";
            evidence =
                "HTTP 200 without the username in profile metadata; likely a JS shell or gate"
                    .to_string();
        } else {
            status = "found";
            confidence = 74;
            reason = "HTTP 200";
            evidence = "HTTP 200 (status-only rule)".to_string();
        }
    } else if REJECT_STATUS_CODES.contains(&code) {
        status = "blocked";
        confidence = 0;
        reason = "request rejected";
        evidence = format!("HTTP {code} — the site rejected the probe");
    } else if expected_code == Some(code) && expected_marker.is_none() {
        status = "found";
        confidence = 70;
        reason = "expected status code";
        evidence = format!("HTTP {code} (status-only rule)");
    } else if missing_code == Some(code) {
        status = "not_found";
        confidence = 0;
        reason = "missing status code";
        evidence = format!("HTTP {code} (missing)");
    } else if code == 404 || code == 410 {
        status = "not_found";
        confidence = 0;
        reason = "HTTP 404";
    } else if (300..400).contains(&code) {
        let location = input
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("location"))
            .map(|(_, value)| value.as_str())
            .unwrap_or("");
        let decoded = percent_encoding::percent_decode_str(location)
            .decode_utf8_lossy()
            .to_lowercase();
        let shown = truncate_chars(location, 140);
        if REDIRECT_LOGIN_MARKERS
            .iter()
            .any(|part| decoded.contains(part))
        {
            status = "blocked";
            confidence = 0;
            reason = "redirected to login";
            evidence = format!("HTTP {code} → {shown}");
        } else if REDIRECT_BOT_MARKERS
            .iter()
            .any(|part| decoded.contains(part))
        {
            status = "blocked";
            confidence = 0;
            reason = "redirected to a bot check";
            evidence = format!("HTTP {code} → {shown}");
        } else if username_candidates
            .iter()
            .any(|candidate| decoded.contains(candidate.as_str()))
        {
            status = "possible";
            confidence = 30;
            reason = "redirect keeps the username";
            evidence = format!("HTTP {code} → {shown}");
        } else {
            status = "not_found";
            confidence = 0;
            reason = "redirected away";
            evidence = format!("HTTP {code} → {shown} (no username in target)");
        }
    } else if (500..600).contains(&code) {
        status = "error";
        confidence = 0;
        reason = "server error";
        evidence = format!("HTTP {code}");
    } else if (200..300).contains(&code) {
        if has_generic_not_found(text) {
            status = "not_found";
            confidence = 0;
            reason = "generic missing marker";
            evidence = "generic 'not found' text detected".to_string();
        } else if !username_present {
            status = "not_found";
            confidence = 0;
            reason = "no profile metadata";
            evidence =
                "HTTP 200 but the page has no profile metadata for this username".to_string();
        } else {
            status = "possible";
            confidence = 38;
            reason = "HTTP 200 without strong marker";
            evidence = "HTTP 200 but no site-specific positive marker".to_string();
        }
    }

    if reason == "expected marker matched" && site.reliability == "medium" {
        confidence = confidence.min(88);
    }

    let title = if metadata.title.is_empty() {
        site.name.clone()
    } else {
        metadata.title.clone()
    };

    Classification {
        status: status.to_string(),
        confidence,
        evidence,
        reason: reason.to_string(),
        title,
        description: metadata.description,
        avatar: metadata.avatar,
    }
}

/// A tiny helper for callers that want the lowercase host key used by the
/// domain gate (explicit port included when present).
pub fn host_key(url: &str) -> String {
    static _UNUSED: OnceLock<()> = OnceLock::new();
    let _ = _UNUSED.get_or_init(|| ());
    match Url::parse(url) {
        Ok(parsed) => {
            let mut host = parsed.host_str().unwrap_or("").to_lowercase();
            if let Some(port) = parsed.port() {
                host.push(':');
                host.push_str(&port.to_string());
            }
            host
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(overrides: &str) -> Site {
        let mut site = Site {
            id: "test-profile".into(),
            name: "Test Profile".into(),
            category: "misc".into(),
            category_label: "Other".into(),
            probe_url: "https://profiles.example.test/{username}".into(),
            url: "https://profiles.example.test/{username}".into(),
            ..Site::default()
        };
        if !overrides.is_empty() {
            let mut value = serde_json::to_value(&site).unwrap();
            let patch: serde_json::Value = serde_json::from_str(overrides).unwrap();
            for (key, item) in patch.as_object().unwrap() {
                value[key] = item.clone();
            }
            site = serde_json::from_value(value).unwrap();
        }
        site
    }

    fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn run(
        site: &Site,
        username: &str,
        code: u16,
        text: &str,
        headers: &[(String, String)],
    ) -> Classification {
        let (requested, display, _) = build_target(site, username);
        let input = ClassificationInput {
            site,
            username,
            exact: true,
            status_code: code,
            final_url: &requested,
            requested_url: &requested,
            display_url: &display,
            headers,
            text,
            content_type: "text/html",
        };
        classify(&input)
    }

    #[test]
    fn site_specific_missing_marker_wins_over_blocked_status() {
        let skeb = site(
            r#"{
            "id":"skeb","name":"skeb","probe_url":"https://skeb.jp/@{username}",
            "url":"https://skeb.jp/@{username}","expected_code":200,
            "expected_marker":") | Skeb","missing_code":503,"missing_marker":"Skeb - Request Box"
        }"#,
        );
        let with_marker = run(
            &skeb,
            "sample",
            503,
            "<title>Skeb - Request Box</title>",
            &[],
        );
        assert_eq!(with_marker.status, "not_found");
        assert_eq!(with_marker.reason, "missing marker matched");

        let without_marker = run(
            &skeb,
            "sample",
            503,
            "<title>Service Unavailable</title>",
            &[],
        );
        assert_eq!(without_marker.status, "blocked");
        assert_eq!(without_marker.reason, "blocked by site");

        let streamlabs = site(
            r#"{
            "id":"streamlabs","name":"StreamLabs","expected_code":200,"expected_marker":"\"id\":",
            "missing_code":401,"missing_marker":"<title>Unauthorized</title>"
        }"#,
        );
        let unauthorized = run(
            &streamlabs,
            "sample",
            401,
            "<html><title>Unauthorized</title></html>",
            &[],
        );
        assert_eq!(unauthorized.status, "not_found");
    }

    #[test]
    fn expected_marker_on_non_200_expected_code_is_found() {
        let wordpress = site(
            r#"{
            "id":"wordpress-com-private","name":"WordPress.com (Private)","expected_code":403,
            "expected_marker":"\"message\":\"User cannot access this private blog.\"",
            "missing_code":404,"missing_marker":"\"error\":\"unknown_blog\""
        }"#,
        );
        let private = run(
            &wordpress,
            "sample",
            403,
            "{\"message\":\"User cannot access this private blog.\"}",
            &[],
        );
        assert_eq!(private.status, "found");
        assert_eq!(private.reason, "expected marker matched");
        assert_eq!(private.confidence, 88);

        let generic = run(&wordpress, "sample", 403, "<title>Forbidden</title>", &[]);
        assert_eq!(generic.status, "blocked");
    }

    #[test]
    fn stripped_username_is_matched_in_metadata_and_redirects() {
        let medium = site(
            r#"{
            "id":"medium","name":"Medium","probe_url":"https://medium.com/@{username}/about",
            "url":"https://medium.com/@{username}","strip_chars":".","expected_code":200,"missing_code":404
        }"#,
        );
        let page = run(
            &medium,
            "john.doe",
            200,
            "<html><head><title>johndoe – Medium</title><meta name=\"description\" content=\"Read writing from johndoe.\"></head></html>",
            &[],
        );
        assert_eq!(page.status, "found");
        let (_, display, _) = build_target(&medium, "john.doe");
        assert_eq!(display, "https://medium.com/@johndoe");

        let redirect_site = site(r#"{"strip_chars":"."}"#);
        let location = headers(&[("location", "https://profiles.example.test/users/johndoe")]);
        let redirect = run(&redirect_site, "john.doe", 302, "", &location);
        assert_eq!(redirect.status, "possible");
        assert_eq!(redirect.reason, "redirect keeps the username");
    }

    #[test]
    fn error_targets_are_normalized_and_quoted() {
        let medium = site(
            r#"{
            "probe_url":"https://medium.com/@{username}/about","url":"https://medium.com/@{username}","strip_chars":"."
        }"#,
        );
        let (probe, display, _) = build_target(&medium, "john.doe");
        assert_eq!(probe, "https://medium.com/@johndoe/about");
        assert_eq!(display, "https://medium.com/@johndoe");

        let (unicode_probe, _, _) = build_target(&site(""), "علی تست");
        assert!(unicode_probe.contains("%D8%B9%D9%84%DB%8C%20%D8%AA%D8%B3%D8%AA"));
    }

    #[test]
    fn javascript_shell_without_profile_metadata_is_not_a_hit() {
        let client =
            site(r#"{"expected_code":200,"expected_marker":"profile","missing_code":404}"#);
        let result = run(
            &client,
            "sample",
            200,
            "<html><title>Public channel</title><div id=\"root\"></div><script src=\"/app.js\"></script></html>",
            &[],
        );
        assert_eq!(result.status, "blocked");
        assert_eq!(result.reason, "no profile metadata");
    }

    #[test]
    fn http_403_remains_blocked() {
        let result = run(&site(""), "sample", 403, "", &[]);
        assert_eq!(result.status, "blocked");
        assert_eq!(result.reason, "blocked by site");
    }

    #[test]
    fn redirect_login_and_bot_checks_are_blocked() {
        let login = headers(&[(
            "location",
            "https://profiles.example.test/login?next=sample",
        )]);
        let result = run(&site(""), "sample", 302, "", &login);
        assert_eq!(result.status, "blocked");
        assert_eq!(result.reason, "redirected to login");

        let bot = headers(&[("location", "https://profiles.example.test/captcha")]);
        let result = run(&site(""), "sample", 302, "", &bot);
        assert_eq!(result.status, "blocked");
        assert_eq!(result.reason, "redirected to a bot check");

        let gone = headers(&[("location", "https://profiles.example.test/")]);
        let result = run(&site(""), "sample", 302, "", &gone);
        assert_eq!(result.status, "not_found");
        assert_eq!(result.reason, "redirected away");
    }

    #[test]
    fn retry_after_parses_seconds_and_http_dates() {
        assert_eq!(retry_after_seconds(Some("60")), Some(60.0));
        assert_eq!(retry_after_seconds(Some("0")), Some(1.0));
        assert_eq!(retry_after_seconds(None), None);
        assert!(retry_after_seconds(Some("Wed, 21 Oct 2015 07:28:00 GMT")).is_some());
    }

    #[test]
    fn high_reliability_marker_gets_96() {
        let high =
            site(r#"{"expected_code":200,"expected_marker":"@sample","reliability":"high"}"#);
        let result = run(&high, "sample", 200, "<title>@sample</title>", &[]);
        assert_eq!(result.status, "found");
        assert_eq!(result.confidence, 96);
    }
}

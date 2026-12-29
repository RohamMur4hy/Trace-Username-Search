//! URL canonicalization, domain extraction, result identity and web-result
//! de-duplication/relevance helpers.

use crate::models::{SiteResult, WebResult};
use crate::text::clean_search_text;
use crate::truncate_chars;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::collections::HashMap;
use url::Url;

const TRACKING_PARAMS: [&str; 9] = [
    "fbclid", "gclid", "igshid", "mc_cid", "mc_eid", "msclkid", "ref", "ref_src", "ref_url",
];

/// Characters Python's `urllib.parse.quote(value, safe="")` encodes. Everything
/// except ASCII letters, digits and `-._~` is percent-encoded (UTF-8 bytes),
/// with upper-case hex digits.
const QUOTE_SET: AsciiSet = NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn quote_component(value: &str) -> String {
    utf8_percent_encode(value, &QUOTE_SET).to_string()
}

fn is_tracking_key(key: &str) -> bool {
    let lowered = key.to_ascii_lowercase();
    TRACKING_PARAMS.contains(&lowered.as_str()) || lowered.starts_with("utm_")
}

fn form_encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match *byte {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

fn python_netloc(url: &str) -> String {
    let rest = if let Some(index) = url.find("://") {
        &url[index + 3..]
    } else if let Some(stripped) = url.strip_prefix("//") {
        stripped
    } else {
        return String::new();
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    authority
}

fn normalized_netloc(parsed: &Url) -> String {
    let mut netloc = parsed.host_str().unwrap_or_default().to_lowercase();
    if let Some(port) = parsed.port() {
        netloc.push(':');
        netloc.push_str(&port.to_string());
    }
    netloc
}

/// Return a lower-case host without a leading `www.`, matching the legacy
/// `urlparse(url).netloc.lower().removeprefix("www.")` helper.
pub fn domain_of(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let netloc = match Url::parse(url) {
        Ok(parsed) => normalized_netloc(&parsed),
        Err(_) => python_netloc(url),
    };
    netloc.strip_prefix("www.").unwrap_or(&netloc).to_string()
}

/// Canonical de-duplication key for a search result URL.
pub fn normalize_result_url(url: &str) -> String {
    let parsed = match Url::parse(url) {
        Ok(parsed) => parsed,
        Err(_) => return url.trim_end_matches('/').to_lowercase(),
    };
    let mut netloc = parsed.host_str().unwrap_or_default().to_lowercase();
    if let Some(port) = parsed.port() {
        netloc.push(':');
        netloc.push_str(&port.to_string());
    }
    let netloc = netloc.strip_prefix("www.").unwrap_or(&netloc).to_string();

    let mut query: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(key, _)| !is_tracking_key(key))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    query.sort();
    let query_string = query
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                form_encode_component(key),
                form_encode_component(value)
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let raw_path = parsed.path();
    let trimmed_path = raw_path.trim_end_matches('/');
    let path = if trimmed_path.is_empty() {
        "/"
    } else {
        trimmed_path
    };
    if query_string.is_empty() {
        format!("{netloc}{path}")
    } else {
        format!("{netloc}{path}?{query_string}")
    }
}

/// Relevance of a web result for the searched handle.
///
/// Title match: +3, domain/URL match: +3, snippet match: +1.
pub fn relevance_score(title: &str, snippet: &str, url: &str, domain: &str, username: &str) -> i64 {
    let needle = username.trim().to_lowercase();
    if needle.is_empty() {
        return 0;
    }
    let mut score = 0;
    if title.to_lowercase().contains(&needle) {
        score += 3;
    }
    if domain.to_lowercase().contains(&needle) || url.to_lowercase().contains(&needle) {
        score += 3;
    }
    if snippet.to_lowercase().contains(&needle) {
        score += 1;
    }
    score
}

/// Deduplicate web results by canonical URL, keep the most relevant copy and
/// rank by relevance. Stable, insertion-ordered like the legacy Python helper.
pub fn dedupe_results(
    results: Vec<WebResult>,
    limit: usize,
    username: Option<&str>,
) -> Vec<WebResult> {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut output: Vec<WebResult> = Vec::new();

    for item in results {
        let url = item.url.trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let key = normalize_result_url(&url);
        let mut entry = WebResult { url, ..item };
        entry.domain = domain_of(&entry.url);
        entry.snippet = clean_search_text(&entry.snippet, 420);
        let cleaned_title = clean_search_text(&entry.title, 240);
        entry.title = if cleaned_title.is_empty() {
            entry.domain.clone()
        } else {
            cleaned_title
        };

        match by_key.get(&key).copied() {
            None => {
                by_key.insert(key, output.len());
                output.push(entry);
            }
            Some(index) => {
                let needle = username.unwrap_or("");
                let new_score = relevance_score(
                    &entry.title,
                    &entry.snippet,
                    &entry.url,
                    &entry.domain,
                    needle,
                );
                let old = &output[index];
                let old_score =
                    relevance_score(&old.title, &old.snippet, &old.url, &old.domain, needle);
                if new_score > old_score {
                    output[index] = entry;
                }
            }
        }
    }

    if let Some(name) = username {
        if !name.is_empty() {
            output.sort_by(|left, right| {
                let right_score = relevance_score(
                    &right.title,
                    &right.snippet,
                    &right.url,
                    &right.domain,
                    name,
                );
                let left_score =
                    relevance_score(&left.title, &left.snippet, &left.url, &left.domain, name);
                right_score.cmp(&left_score)
            });
        }
    }
    output.truncate(limit);
    output
}

/// Stable identity for a site result inside one scan.
pub fn result_key(result: &SiteResult) -> String {
    format!(
        "{}\0{}\0{}",
        result.site_id,
        result.variant,
        if result.exact { "exact" } else { "variant" }
    )
}

/// Quoted search query used for web mentions.
pub fn build_query(username: &str) -> String {
    format!("\"{}\"", username)
}

/// Search query plan for a scan.
///
/// Standard scans issue the single quoted-username query (never guessed
/// username variants). Deep scans spend the remaining query budget on broad
/// follow-ups for the same username so pages without the handle in the URL are
/// still discoverable.
pub fn search_queries(username: &str, mode: &str, max_queries: usize) -> Vec<String> {
    let primary = build_query(username);
    let budget = max_queries.max(1);
    let mut queries = vec![primary.clone()];
    if mode == "deep" && budget > 1 {
        let extras = [
            format!("{primary} profile"),
            format!("{primary} contact"),
            format!("{primary} about"),
        ];
        queries.extend(extras.into_iter().take(budget - 1));
    }
    queries
}

/// Cap provider HTML/bodies before parsing, in code points like the legacy
/// Python slicing.
pub fn cap_text(value: &str, limit: usize) -> String {
    truncate_chars(value, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_extraction_matches_legacy_expectations() {
        assert_eq!(
            domain_of("https://www.Example.com:8443/page?x=1"),
            "example.com:8443"
        );
        assert_eq!(domain_of("https://example.com/page"), "example.com");
        assert_eq!(domain_of("not a url"), "");
        assert_eq!(domain_of("//www.example.com/x"), "example.com");
    }

    #[test]
    fn result_urls_ignore_tracking_params_fragments_and_www() {
        assert_eq!(
            normalize_result_url("https://www.Example.com/page/?utm_source=x&b=2&a=1#frag"),
            normalize_result_url("https://example.com/page?a=1&b=2")
        );
        assert_eq!(
            normalize_result_url("https://example.com/page/?utm_source=newsletter#top"),
            "example.com/page"
        );
    }

    #[test]
    fn dedupe_prefers_relevant_copy_and_keeps_raw_url() {
        let results = vec![
            WebResult {
                title: "<b>Other page</b>".into(),
                url: "https://www.example.com/page/?utm_source=newsletter#top".into(),
                snippet: "Nothing &amp; more".into(),
                engine: "brave".into(),
                domain: String::new(),
            },
            WebResult {
                title: "<strong>sample</strong> on Example".into(),
                url: "https://example.com/page?utm_medium=social".into(),
                snippet: "Profile of <em>sample</em>".into(),
                engine: "brave".into(),
                domain: String::new(),
            },
            WebResult {
                title: "Unrelated".into(),
                url: "https://unrelated.test/about".into(),
                snippet: "no mention here".into(),
                engine: "brave".into(),
                domain: String::new(),
            },
        ];
        let output = dedupe_results(results, 30, Some("sample"));
        assert_eq!(output.len(), 2);
        assert_eq!(output[0].title, "sample on Example");
        assert_eq!(output[0].snippet, "Profile of sample");
        assert_eq!(output[0].url, "https://example.com/page?utm_medium=social");
        assert_eq!(output[1].domain, "unrelated.test");
    }

    #[test]
    fn quote_matches_python_quote() {
        assert_eq!(quote_component("john.doe"), "john.doe");
        assert_eq!(
            quote_component("علی تست"),
            "%D8%B9%D9%84%DB%8C%20%D8%AA%D8%B3%D8%AA"
        );
        assert_eq!(quote_component("a/b?c=d"), "a%2Fb%3Fc%3Dd");
    }

    #[test]
    fn relevance_counts_fields() {
        assert_eq!(relevance_score("sample here", "", "", "", "sample"), 3);
        assert_eq!(
            relevance_score("", "sample", "https://x.test/sample", "x.test", "sample"),
            4
        );
        assert_eq!(relevance_score("", "", "", "", ""), 0);
    }

    #[test]
    fn deep_scan_spends_query_budget_on_username_only_queries() {
        assert_eq!(
            search_queries("sample_handle", "standard", 3),
            vec!["\"sample_handle\""]
        );
        assert_eq!(
            search_queries("sample_handle", "deep", 3),
            vec![
                "\"sample_handle\"",
                "\"sample_handle\" profile",
                "\"sample_handle\" contact"
            ]
        );
        assert_eq!(
            search_queries("sample_handle", "deep", 2),
            vec!["\"sample_handle\"", "\"sample_handle\" profile"]
        );
        assert_eq!(
            search_queries("sample_handle", "deep", 1),
            vec!["\"sample_handle\""]
        );
    }
}

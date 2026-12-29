//! Best-effort profile metadata extraction from JSON or HTML responses.
//!
//! Mirrors the legacy backend's `extract_metadata`: recursive JSON key lookup
//! followed by HTML meta-tag fallback, whitespace cleanup, truncation and
//! avatar URL resolution.

use crate::text::{clean_text, truncate_chars};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;
use url::Url;

const MAX_METADATA_CHARS: usize = 800_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Metadata {
    pub title: String,
    pub description: String,
    pub avatar: String,
}

const TITLE_KEYS: [&str; 7] = [
    "display_name",
    "displayName",
    "full_name",
    "name",
    "login",
    "username",
    "handle",
];
const DESCRIPTION_KEYS: [&str; 4] = ["bio", "description", "about", "summary"];
const AVATAR_KEYS: [&str; 7] = [
    "avatar_url",
    "avatarUrl",
    "avatar",
    "profile_image_url",
    "image_url",
    "picture",
    "image",
];

fn first_string(data: &Value, keys: &[&str], depth: usize) -> String {
    if depth > 4 {
        return String::new();
    }
    match data {
        Value::Object(map) => {
            for key in keys {
                if let Some(Value::String(value)) = map.get(*key) {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        return trimmed.to_string();
                    }
                }
            }
            for value in map.values() {
                let found = first_string(value, keys, depth + 1);
                if !found.is_empty() {
                    return found;
                }
            }
            String::new()
        }
        Value::Array(items) => {
            for item in items.iter().take(5) {
                let found = first_string(item, keys, depth + 1);
                if !found.is_empty() {
                    return found;
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

/// Extract metadata from a parsed JSON value using the same key priority and
/// traversal depth as the legacy backend.
pub fn metadata_from_json(data: &Value) -> Metadata {
    Metadata {
        title: first_string(data, &TITLE_KEYS, 0),
        description: first_string(data, &DESCRIPTION_KEYS, 0),
        avatar: first_string(data, &AVATAR_KEYS, 0),
    }
}

fn selector(css: &'static str) -> &'static Selector {
    static CACHE: OnceLock<
        std::sync::Mutex<std::collections::HashMap<&'static str, &'static Selector>>,
    > = OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = cache.lock().expect("selector cache poisoned");
    if let Some(found) = guard.get(css) {
        return found;
    }
    let parsed: &'static Selector =
        Box::leak(Box::new(Selector::parse(css).expect("valid selector")));
    guard.insert(css, parsed);
    guard.get(css).copied().expect("just inserted")
}

/// Fill empty title/description/avatar fields from HTML `<title>` and meta
/// tags. Existing JSON-derived values always take precedence.
pub fn html_metadata(text: &str, metadata: &mut Metadata) {
    let document = Html::parse_document(text);

    if metadata.title.is_empty() {
        if let Some(node) = document.select(selector("title")).next() {
            let title: String = node.text().collect::<Vec<_>>().join(" ");
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                metadata.title = trimmed.to_string();
            }
        }
    }

    let meta_fields = [
        ("meta[property=\"og:title\"]", 0usize),
        ("meta[name=\"twitter:title\"]", 0),
        ("meta[property=\"og:description\"]", 1),
        ("meta[name=\"description\"]", 1),
        ("meta[name=\"twitter:description\"]", 1),
        ("meta[property=\"og:image\"]", 2),
        ("meta[name=\"twitter:image\"]", 2),
    ];
    for (css, field) in meta_fields {
        if let Some(node) = document.select(selector(css)).next() {
            if let Some(content) = node.value().attr("content") {
                let trimmed = content.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let slot = match field {
                    0 => &mut metadata.title,
                    1 => &mut metadata.description,
                    _ => &mut metadata.avatar,
                };
                if slot.is_empty() {
                    *slot = trimmed.to_string();
                }
            }
        }
    }
}

/// Extract profile metadata from a response body.
pub fn extract_metadata(text: &str, content_type: &str, base_url: &str) -> Metadata {
    let mut metadata = Metadata::default();
    if text.is_empty() {
        return metadata;
    }
    let capped = truncate_chars(text, MAX_METADATA_CHARS);
    let lowered = content_type.to_lowercase();
    let trimmed_start = capped.trim_start();
    if lowered.contains("json") || trimmed_start.starts_with('{') || trimmed_start.starts_with('[')
    {
        if let Ok(data) = serde_json::from_str::<Value>(&capped) {
            metadata.title = first_string(&data, &TITLE_KEYS, 0);
            metadata.description = first_string(&data, &DESCRIPTION_KEYS, 0);
            metadata.avatar = first_string(&data, &AVATAR_KEYS, 0);
        }
    }
    if metadata.title.is_empty() || metadata.avatar.is_empty() {
        html_metadata(&capped, &mut metadata);
    }
    metadata.title = clean_text(&metadata.title, 220);
    metadata.description = clean_text(&metadata.description, 420);
    let avatar = std::mem::take(&mut metadata.avatar);
    if !avatar.is_empty()
        && !avatar.starts_with("http://")
        && !avatar.starts_with("https://")
        && !avatar.starts_with("data:")
    {
        metadata.avatar = match Url::parse(base_url).and_then(|base| base.join(&avatar)) {
            Ok(joined) => joined.to_string(),
            Err(_) => avatar,
        };
    } else {
        metadata.avatar = avatar;
    }
    metadata
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_metadata_prefers_known_keys_and_nested_profile() {
        let data = json!({
            "profile": {
                "displayName": "  Sample User  ",
                "bio": "Hello\n  world",
                "avatarUrl": "/img/avatar.png"
            }
        });
        let metadata = metadata_from_json(&data);
        assert_eq!(metadata.title, "Sample User");
        assert_eq!(metadata.description, "Hello\n  world");
        assert_eq!(metadata.avatar, "/img/avatar.png");
    }

    #[test]
    fn extracts_html_meta_and_resolves_relative_avatar() {
        let html = r#"
            <html><head>
            <title>  John Doe – Profile </title>
            <meta property="og:description" content="Read writing from John.">
            <meta property="og:image" content="/avatars/john.png">
            </head><body></body></html>
        "#;
        let metadata = extract_metadata(
            html,
            "text/html; charset=utf-8",
            "https://example.test/users/john",
        );
        assert_eq!(metadata.title, "John Doe – Profile");
        assert_eq!(metadata.description, "Read writing from John.");
        assert_eq!(metadata.avatar, "https://example.test/avatars/john.png");
    }

    #[test]
    fn json_title_wins_over_html_title_but_html_fills_missing_avatar() {
        let body = r#"{"name":"Json Name","bio":"JSON bio"}"#;
        let metadata = extract_metadata(body, "application/json", "https://example.test/");
        assert_eq!(metadata.title, "Json Name");
        assert_eq!(metadata.description, "JSON bio");
        assert_eq!(metadata.avatar, "");

        // HTML fallback fills only the empty slots and keeps JSON values.
        let mut merged = metadata_from_json(&serde_json::json!({"name": "Json Name"}));
        html_metadata(
            r#"<html><head><title>HTML</title><meta name="twitter:image" content="https://cdn.test/a.jpg"></head></html>"#,
            &mut merged,
        );
        assert_eq!(merged.title, "Json Name");
        assert_eq!(merged.avatar, "https://cdn.test/a.jpg");
    }

    #[test]
    fn empty_body_returns_empty_metadata() {
        let metadata = extract_metadata("", "text/html", "https://example.test/");
        assert_eq!(metadata, Metadata::default());
    }
}

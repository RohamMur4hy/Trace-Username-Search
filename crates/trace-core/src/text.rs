use once_cell::sync::Lazy;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

static DIACRITICS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\u064b-\u065f\u0670]").expect("valid diacritics regex"));
static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").expect("valid tag regex"));
static WHITESPACE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s+").expect("valid whitespace regex"));

/// Take at most `limit` Unicode scalar values (matching Python slicing).
pub fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

/// Normalize a handle without changing what the user can search for.
///
/// NFKC keeps compatibility forms stable, zero-width characters are removed,
/// Arabic diacritics are dropped, and common Arabic/Persian letter variants
/// are unified. This mirrors `normalize_username` in the legacy scanner.
pub fn normalize_username(value: &str) -> String {
    let normalized: String = value.nfkc().collect();
    let trimmed = normalized.trim().trim_start_matches('@');
    let mut output = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if matches!(
            ch,
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}'
        ) {
            continue;
        }
        if ('\u{064b}'..='\u{065f}').contains(&ch) || ch == '\u{0670}' {
            continue;
        }
        output.push(match ch {
            'ي' => 'ی',
            'ك' => 'ک',
            'ۀ' => 'ه',
            other => other,
        });
    }
    DIACRITICS.replace_all(&output, "").into_owned()
}

/// Collapse whitespace, trim and truncate by code points.
pub fn clean_text(value: &str, limit: usize) -> String {
    let collapsed = WHITESPACE_RE.replace_all(value, " ");
    let trimmed = collapsed.trim();
    truncate_chars(trimmed, limit)
}

/// Strip search-provider HTML highlight tags, decode entities, collapse
/// whitespace and truncate.
pub fn clean_search_text(value: &str, limit: usize) -> String {
    let stripped = TAG_RE.replace_all(value, " ");
    let decoded = html_escape::decode_html_entities(&stripped);
    let collapsed = WHITESPACE_RE.replace_all(&decoded, " ");
    let trimmed = collapsed.trim();
    truncate_chars(trimmed, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_handles_and_persian_variants() {
        assert_eq!(normalize_username("  @@علي\u{200c} ك "), "علی ک");
        assert_eq!(normalize_username("@Sample_Handle"), "Sample_Handle");
        assert_eq!(normalize_username("ۀ"), "ه");
    }

    #[test]
    fn cleans_and_truncates_text() {
        assert_eq!(clean_text("  hello \n\t world  ", 50), "hello world");
        assert_eq!(clean_text("abcdef", 3), "abc");
        assert_eq!(
            clean_search_text("<b>Hello</b> &amp; world", 100),
            "Hello & world"
        );
    }
}

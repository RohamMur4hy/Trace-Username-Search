//! Input validation shared by the desktop server commands and the engine.

use crate::text::normalize_username;

pub const DEFAULT_CONCURRENCY: usize = 8;
pub const MAX_CONCURRENCY: usize = 64;
pub const MIN_CONCURRENCY: usize = 4;
pub const MAX_USERNAME_CHARS: usize = 64;
pub const MIN_USERNAME_CHARS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Quick,
    Standard,
    Deep,
}

impl ScanMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "quick" => Some(Self::Quick),
            "standard" => Some(Self::Standard),
            "deep" => Some(Self::Deep),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Standard => "standard",
            Self::Deep => "deep",
        }
    }
}

/// Validate and normalize a username exactly like the legacy `ScanRequest`
/// schema: trim whitespace and leading `@`, allow Unicode letters, reject
/// whitespace and URL punctuation, and enforce 2..=64 characters.
pub fn validate_username(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches('@').trim();
    if trimmed.is_empty() {
        return Err("Username is required".into());
    }
    let char_count = trimmed.chars().count();
    if char_count < MIN_USERNAME_CHARS {
        return Err("Username must be at least 2 characters".into());
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '/' | '\\' | '?' | '#' | '&' | '%' | '='))
    {
        return Err("Username cannot contain spaces or URL punctuation".into());
    }
    if char_count > MAX_USERNAME_CHARS {
        return Err("Username is too long".into());
    }
    // Keep the user's original letter forms for display/queries while making
    // sure the stored value is clean (normalization is applied per-site when
    // probing so redirects/markers match what the site uses).
    let normalized = normalize_username(trimmed);
    if normalized.is_empty() {
        return Err("Username is required".into());
    }
    Ok(trimmed.to_string())
}

/// Clamp a requested concurrency into the supported range.
pub fn clamp_concurrency(requested: Option<usize>, default: usize) -> usize {
    let value = requested.filter(|value| *value > 0).unwrap_or(default);
    value.clamp(MIN_CONCURRENCY, MAX_CONCURRENCY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_unicode_and_strips_leading_at() {
        assert_eq!(validate_username("  @علی_تست ").unwrap(), "علی_تست");
        assert_eq!(validate_username("sample_handle").unwrap(), "sample_handle");
    }

    #[test]
    fn rejects_empty_short_or_punctuation_usernames() {
        assert_eq!(
            validate_username("  @ ").unwrap_err(),
            "Username is required"
        );
        assert_eq!(
            validate_username("a").unwrap_err(),
            "Username must be at least 2 characters"
        );
        assert_eq!(
            validate_username("a b").unwrap_err(),
            "Username cannot contain spaces or URL punctuation"
        );
        assert_eq!(
            validate_username("a/b").unwrap_err(),
            "Username cannot contain spaces or URL punctuation"
        );
        assert_eq!(
            validate_username(&"a".repeat(65)).unwrap_err(),
            "Username is too long"
        );
    }

    #[test]
    fn clamps_concurrency() {
        assert_eq!(clamp_concurrency(Some(2), 8), 4);
        assert_eq!(clamp_concurrency(Some(100), 8), 64);
        assert_eq!(clamp_concurrency(None, 12), 12);
    }
}

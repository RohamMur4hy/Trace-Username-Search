//! Provider catalog: the embedded built-in catalog plus user-defined custom
//! providers. A catalog is immutable; adding custom providers produces a new
//! merged catalog so the engine can swap it atomically.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use thiserror::Error;
use trace_core::Site;

/// The built-in catalog is compiled into the executable so the app needs no
/// external data files at runtime.
const BUILTIN_CATALOG_JSON: &str = include_str!("../../../data/sites.json");

pub const CATEGORY_ORDER: [&str; 18] = [
    "social",
    "coding",
    "video",
    "music",
    "gaming",
    "design",
    "art",
    "images",
    "blog",
    "tech",
    "news",
    "business",
    "shopping",
    "finance",
    "hobby",
    "health",
    "political",
    "misc",
];

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("invalid catalog JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid catalog: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct CategoryInfo {
    pub id: String,
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct CatalogStats {
    pub total: usize,
    pub priority: usize,
    pub experimental: usize,
    pub categories: usize,
    pub version: i64,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PublicSite {
    pub id: String,
    pub name: String,
    pub category: String,
    pub category_label: String,
    pub url: String,
    pub priority: u8,
    pub reliability: String,
    pub experimental: bool,
    pub protection: Vec<String>,
    pub notes: String,
    pub source: String,
    pub blocked_markers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct CatalogPayload {
    pub version: i64,
    pub generated_at: String,
    pub stats: CatalogStats,
    pub categories: Vec<CategoryInfo>,
    pub sites: Vec<PublicSite>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct RawCatalog {
    version: i64,
    generated_at: String,
    license: String,
    sites: Vec<Site>,
}

#[derive(Debug, Clone)]
pub struct Catalog {
    version: i64,
    generated_at: String,
    license: String,
    sites: Vec<Site>,
    by_id: HashMap<String, usize>,
    categories: Vec<CategoryInfo>,
    stats: CatalogStats,
}

impl Catalog {
    /// Parse the embedded catalog compiled into the binary.
    pub fn builtin() -> Result<Self, CatalogError> {
        Self::from_json(BUILTIN_CATALOG_JSON)
    }

    /// Parse a catalog JSON document (`{version, generated_at, sites: [...]}`).
    pub fn from_json(json: &str) -> Result<Self, CatalogError> {
        let raw: RawCatalog = serde_json::from_str(json)?;
        if raw.sites.is_empty() {
            return Err(CatalogError::Invalid("catalog has no sites".into()));
        }
        let mut sites = Vec::with_capacity(raw.sites.len());
        let mut seen = HashSet::new();
        for site in raw.sites {
            let site = site.normalized();
            validate_site(&site).map_err(CatalogError::Invalid)?;
            if !seen.insert(site.id.clone()) {
                return Err(CatalogError::Invalid(format!(
                    "duplicate site id: {}",
                    site.id
                )));
            }
            sites.push(site);
        }
        Ok(Self::assemble(
            raw.version,
            raw.generated_at,
            raw.license,
            sites,
        ))
    }

    /// Parse a user-provided custom provider document. Accepts either a JSON
    /// array of site definitions or an object with a `sites` array.
    pub fn parse_custom(json: &str) -> Result<Vec<Site>, CatalogError> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let raw_sites: Vec<Site> = match value {
            serde_json::Value::Array(_) => serde_json::from_value(value)?,
            serde_json::Value::Object(mut map) => match map.remove("sites") {
                Some(sites) => serde_json::from_value(sites)?,
                None => {
                    // Also accept a single site object.
                    let single: Site = serde_json::from_value(serde_json::Value::Object(map))?;
                    vec![single]
                }
            },
            _ => {
                return Err(CatalogError::Invalid(
                    "custom providers must be a JSON array or an object with a sites array".into(),
                ))
            }
        };
        if raw_sites.is_empty() {
            return Err(CatalogError::Invalid(
                "custom providers array is empty".into(),
            ));
        }
        let mut seen = HashSet::new();
        let mut sites = Vec::with_capacity(raw_sites.len());
        for site in raw_sites {
            let site = site.normalized();
            validate_site(&site).map_err(CatalogError::Invalid)?;
            if !seen.insert(site.id.clone()) {
                return Err(CatalogError::Invalid(format!(
                    "duplicate custom site id: {}",
                    site.id
                )));
            }
            sites.push(site);
        }
        Ok(sites)
    }

    /// Return a new catalog with custom providers merged in. A custom provider
    /// whose id matches a built-in one replaces it in place; new providers are
    /// appended.
    pub fn with_custom(&self, custom: &[Site]) -> Self {
        let mut sites = self.sites.clone();
        let positions: HashMap<String, usize> = sites
            .iter()
            .enumerate()
            .map(|(index, site)| (site.id.clone(), index))
            .collect();
        for site in custom {
            let site = site.clone().normalized();
            if let Some(index) = positions.get(&site.id) {
                sites[*index] = site;
            } else {
                sites.push(site);
            }
        }
        Self::assemble(
            self.version,
            self.generated_at.clone(),
            self.license.clone(),
            sites,
        )
    }

    fn assemble(version: i64, generated_at: String, license: String, sites: Vec<Site>) -> Self {
        let mut by_id = HashMap::with_capacity(sites.len());
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut labels: HashMap<String, String> = HashMap::new();
        let mut insertion_order: Vec<String> = Vec::new();
        for (index, site) in sites.iter().enumerate() {
            by_id.insert(site.id.clone(), index);
            let entry = counts.entry(site.category.clone()).or_insert(0);
            if *entry == 0 {
                insertion_order.push(site.category.clone());
            }
            *entry += 1;
            labels
                .entry(site.category.clone())
                .or_insert_with(|| site.category_label.clone());
        }
        let mut ordered: Vec<String> = CATEGORY_ORDER
            .iter()
            .filter(|category| counts.contains_key(**category))
            .map(|category| category.to_string())
            .collect();
        for category in &insertion_order {
            if !ordered.contains(category) {
                ordered.push(category.clone());
            }
        }
        let categories: Vec<CategoryInfo> = ordered
            .into_iter()
            .map(|category| CategoryInfo {
                label: labels
                    .get(&category)
                    .cloned()
                    .unwrap_or_else(|| category.clone()),
                count: counts.get(&category).copied().unwrap_or(0),
                id: category,
            })
            .collect();
        let priority = sites.iter().filter(|site| site.priority == 1).count();
        let experimental = sites.iter().filter(|site| site.experimental).count();
        let stats = CatalogStats {
            total: sites.len(),
            priority,
            experimental,
            categories: categories.len(),
            version,
            generated_at: generated_at.clone(),
        };
        Self {
            version,
            generated_at,
            license,
            sites,
            by_id,
            categories,
            stats,
        }
    }

    pub fn version(&self) -> i64 {
        self.version
    }

    pub fn generated_at(&self) -> &str {
        &self.generated_at
    }

    pub fn license(&self) -> &str {
        &self.license
    }

    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    pub fn site(&self, id: &str) -> Option<&Site> {
        self.by_id.get(id).map(|index| &self.sites[*index])
    }

    pub fn stats(&self) -> &CatalogStats {
        &self.stats
    }

    pub fn categories(&self) -> &[CategoryInfo] {
        &self.categories
    }

    /// Providers for a scan mode, ordered by priority, then non-experimental
    /// first, then case-insensitive name.
    pub fn for_mode(&self, mode: &str) -> Vec<Site> {
        let mut sites: Vec<Site> = if mode == "quick" {
            self.sites
                .iter()
                .filter(|site| site.priority == 1)
                .cloned()
                .collect()
        } else {
            self.sites.clone()
        };
        sites.sort_by(|left, right| {
            left.priority
                .cmp(&right.priority)
                .then_with(|| left.experimental.cmp(&right.experimental))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        sites
    }

    pub fn site_count_for_mode(&self, mode: &str) -> usize {
        if mode == "quick" {
            self.stats.priority
        } else {
            self.stats.total
        }
    }

    pub fn public_sites(&self) -> Vec<PublicSite> {
        self.sites
            .iter()
            .map(|site| PublicSite {
                id: site.id.clone(),
                name: site.name.clone(),
                category: site.category.clone(),
                category_label: site.category_label.clone(),
                url: site.url.clone(),
                priority: site.priority,
                reliability: site.reliability.clone(),
                experimental: site.experimental,
                protection: site.protection.clone(),
                notes: site.notes.clone(),
                source: site.source.clone(),
                blocked_markers: site.blocked_markers.clone(),
            })
            .collect()
    }

    pub fn payload(&self) -> CatalogPayload {
        CatalogPayload {
            version: self.version,
            generated_at: self.generated_at.clone(),
            stats: self.stats.clone(),
            categories: self.categories.clone(),
            sites: self.public_sites(),
        }
    }
}

/// Validate a site definition. Used for custom providers and catalog loading.
pub fn validate_site(site: &Site) -> Result<(), String> {
    if site.id.is_empty() {
        return Err("site id is required".into());
    }
    if site.id.len() > 64 {
        return Err(format!("site id is too long: {}", site.id));
    }
    if !site
        .id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err(format!(
            "site id '{}' may contain only letters, digits, '-', '_' and '.'",
            site.id
        ));
    }
    if site.name.is_empty() {
        return Err(format!("site '{}' has no name", site.id));
    }
    if site.name.len() > 120 {
        return Err(format!("site '{}' name is too long", site.id));
    }
    for (field, value) in [("url", &site.url), ("probe_url", &site.probe_url)] {
        if value.is_empty() {
            return Err(format!("site '{}' is missing {field}", site.id));
        }
        if !(value.starts_with("http://") || value.starts_with("https://")) {
            return Err(format!(
                "site '{}' {field} must start with http:// or https://",
                site.id
            ));
        }
        if value.len() > 2048 {
            return Err(format!("site '{}' {field} is too long", site.id));
        }
    }
    if !matches!(site.method.as_str(), "GET" | "POST") {
        return Err(format!("site '{}' method must be GET or POST", site.id));
    }
    if let Some(code) = site.expected_code {
        if !(100..=599).contains(&code) {
            return Err(format!("site '{}' expected_code is invalid", site.id));
        }
    }
    if let Some(code) = site.missing_code {
        if !(100..=599).contains(&code) {
            return Err(format!("site '{}' missing_code is invalid", site.id));
        }
    }
    if !matches!(site.reliability.as_str(), "high" | "medium" | "low") {
        return Err(format!(
            "site '{}' reliability must be high, medium or low",
            site.id
        ));
    }
    if !(1..=3).contains(&site.priority) {
        return Err(format!("site '{}' priority must be 1, 2 or 3", site.id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_matches_shipped_stats() {
        let catalog = Catalog::builtin().unwrap();
        assert_eq!(catalog.stats().total, 639);
        assert_eq!(catalog.stats().priority, 56);
        assert_eq!(catalog.stats().experimental, 11);
        assert_eq!(catalog.stats().categories, 17);
        assert_eq!(catalog.for_mode("quick").len(), 56);
        assert_eq!(catalog.for_mode("standard").len(), 639);
        assert_eq!(catalog.for_mode("deep").len(), 639);
        let quick = catalog.for_mode("quick");
        assert!(quick.iter().all(|site| site.priority == 1));
        // priority then non-experimental then case-insensitive name
        for pair in quick.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert!(
                (a.priority, a.experimental, a.name.to_lowercase())
                    <= (b.priority, b.experimental, b.name.to_lowercase())
            );
        }
        let payload = catalog.payload();
        assert_eq!(payload.sites.len(), 639);
        assert_eq!(payload.categories.len(), 17);
        assert_eq!(payload.categories[0].id, "social");
    }

    #[test]
    fn builtin_catalog_excludes_retired_services_and_keeps_active_ones() {
        // Port of legacy scripts.build_catalog should_block regressions:
        // discontinued services (Periscope, Vine) stay out of the shipped
        // catalog while active sites without a profile for one username
        // (MySpace, Clubhouse) are kept.
        let catalog = Catalog::builtin().unwrap();
        let ids: HashSet<&str> = catalog
            .sites()
            .iter()
            .map(|site| site.id.as_str())
            .collect();
        let names: HashSet<String> = catalog
            .sites()
            .iter()
            .map(|site| site.name.to_lowercase())
            .collect();
        for retired in ["periscope", "vine"] {
            assert!(!ids.contains(retired), "retired id present: {retired}");
            assert!(
                !names.iter().any(|name| name.contains(retired)),
                "retired name present: {retired}"
            );
        }
        assert!(ids.contains("myspace"));
        assert!(ids.contains("clubhouse"));
        // Adult/dating/archived categories are excluded from the catalog.
        let categories: HashSet<&str> = catalog
            .sites()
            .iter()
            .map(|site| site.category.as_str())
            .collect();
        for blocked in ["dating", "archived", "xx NSFW xx"] {
            assert!(
                !categories.contains(blocked),
                "blocked category present: {blocked}"
            );
        }
    }

    #[test]
    fn custom_providers_extend_and_override_catalog() {
        let catalog = Catalog::builtin().unwrap();
        let custom = Catalog::parse_custom(
            r#"[
              {"id":"my-site","name":"My Site","category":"tech","category_label":"Tech",
               "url":"https://my.example/{username}","probe_url":"https://my.example/u/{username}",
               "expected_code":200,"expected_marker":"Profile","priority":1},
              {"id":"about-me","name":"about.me (custom)","category":"social","category_label":"Social",
               "url":"https://about.me/{username}","probe_url":"https://about.me/{username}",
               "expected_code":200,"expected_marker":"custom","priority":1}
            ]"#,
        )
        .unwrap();
        let merged = catalog.with_custom(&custom);
        assert_eq!(merged.stats().total, 640);
        assert_eq!(merged.site("about-me").unwrap().name, "about.me (custom)");
        assert_eq!(merged.site("my-site").unwrap().priority, 1);
        assert_eq!(merged.stats().priority, 57);
        // original catalog is left untouched
        assert_eq!(catalog.site("about-me").unwrap().name, "about.me");
    }

    #[test]
    fn invalid_custom_provider_is_rejected() {
        assert!(Catalog::parse_custom("[]").is_err());
        assert!(Catalog::parse_custom(r#"[{"id":"bad id","name":"x","url":"https://x.test/{username}","probe_url":"https://x.test/{username}"}]"#).is_err());
        assert!(Catalog::parse_custom(r#"[{"id":"x","name":"x","url":"ftp://x.test/{username}","probe_url":"https://x.test/{username}"}]"#).is_err());
        assert!(Catalog::parse_custom(r#"[{"id":"x","name":"x","url":"https://x.test/{username}","probe_url":"https://x.test/{username}","method":"PUT"}]"#).is_err());
        assert!(Catalog::parse_custom(r#"[{"id":"x","name":"A","url":"https://x.test/{username}","probe_url":"https://x.test/{username}"},{"id":"x","name":"B","url":"https://y.test/{username}","probe_url":"https://y.test/{username}"}]"#).is_err());
    }
}

//! Export and reporting helpers for Trace.
//!
//! CSV exports are UTF-8 with BOM (so Excel shows Persian/Arabic usernames
//! correctly) and neutralise spreadsheet formula injection. HTML reports escape
//! every value and only link to http(s) URLs.

use csv::{Terminator, WriterBuilder};
use std::fmt::Write as _;
use thiserror::Error;
use trace_core::{ScanDetail, SiteResult, WebResult};
use url::Url;

#[derive(Debug, Error)]
pub enum ReportError {
    #[error("unsupported export format: {0}")]
    UnsupportedFormat(String),
    #[error("CSV serialization failed: {0}")]
    Csv(#[from] csv::Error),
    #[error("JSON serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Csv,
    Html,
}

impl ExportFormat {
    pub fn parse(value: &str) -> Result<Self, ReportError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            "html" => Ok(Self::Html),
            other => Err(ReportError::UnsupportedFormat(other.to_string())),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Html => "html",
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Json => "application/json; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Html => "text/html; charset=utf-8",
        }
    }

    pub fn filter_name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Html => "HTML report",
        }
    }
}

/// A rendered export ready to be written to disk or returned from a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedReport {
    pub filename: String,
    pub media_type: String,
    pub content: Vec<u8>,
}

/// Neutralise spreadsheet formula injection in exported cells. The legacy
/// backend prefixed values that start with `= + - @` (or a tab/CR, including
/// after leading whitespace) with a single quote.
pub fn csv_safe(value: &str) -> String {
    fn dangerous(ch: Option<char>) -> bool {
        matches!(ch, Some('=' | '+' | '-' | '@' | '\t' | '\r'))
    }
    if dangerous(value.chars().next()) || dangerous(value.trim_start().chars().next()) {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

/// Escape text for HTML element content and single/double-quoted attributes,
/// matching Python's `html.escape` defaults.
pub fn escape_html(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#x27;"),
            other => output.push(other),
        }
    }
    output
}

/// Only allow http(s) links in reports and exports.
pub fn safe_href(url: &str) -> String {
    let value = url.trim();
    match Url::parse(value) {
        Ok(parsed) if matches!(parsed.scheme(), "http" | "https") => value.to_string(),
        _ => "#".to_string(),
    }
}

/// Compute the export filename stem, e.g. `trace-scan-ab12cd34ef56`.
pub fn export_basename(scan: &ScanDetail) -> String {
    let safe_name: String = scan
        .username
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        .collect();
    let safe_name = safe_name.trim_matches(|ch| matches!(ch, '.' | '_' | '-'));
    let safe_name = if safe_name.is_empty() {
        "scan"
    } else {
        safe_name
    };
    format!("trace-{}-{}", safe_name, scan.id)
}

pub fn export_filename(scan: &ScanDetail, format: ExportFormat) -> String {
    format!("{}.{}", export_basename(scan), format.extension())
}

/// Render a scan in the requested export format.
pub fn export_scan(scan: &ScanDetail, format: ExportFormat) -> Result<ExportedReport, ReportError> {
    let filename = export_filename(scan, format);
    let content = match format {
        ExportFormat::Csv => export_csv(scan)?,
        ExportFormat::Html => export_html(scan).into_bytes(),
        ExportFormat::Json => serde_json::to_string_pretty(scan)?.into_bytes(),
    };
    Ok(ExportedReport {
        filename,
        media_type: format.media_type().to_string(),
        content,
    })
}

pub fn export_csv(scan: &ScanDetail) -> Result<Vec<u8>, ReportError> {
    let mut writer = WriterBuilder::new()
        .terminator(Terminator::CRLF)
        .from_writer(Vec::new());
    writer.write_record([
        "site",
        "category",
        "status",
        "confidence",
        "http_status",
        "variant",
        "exact",
        "url",
        "title",
        "evidence",
        "checked_at",
    ])?;
    for item in &scan.results {
        writer.write_record([
            csv_safe(&item.site_name),
            csv_safe(&item.category),
            csv_safe(&item.status),
            item.confidence.to_string(),
            item.http_status
                .map(|code| code.to_string())
                .unwrap_or_default(),
            csv_safe(&item.variant),
            if item.exact { "True" } else { "False" }.to_string(),
            csv_safe(&item.url),
            csv_safe(&item.title),
            csv_safe(&item.evidence),
            csv_safe(&item.checked_at),
        ])?;
    }
    writer.flush()?;
    let body = writer
        .into_inner()
        .map_err(|error| ReportError::Io(error.into_error()))?;
    let mut output = Vec::with_capacity(body.len() + 3);
    // UTF-8 BOM so Excel opens Persian/Unicode cells correctly.
    output.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    output.extend_from_slice(&body);
    Ok(output)
}

fn report_rows(results: &[SiteResult]) -> String {
    let mut ordered: Vec<&SiteResult> = results
        .iter()
        .filter(|item| item.status != "not_found")
        .collect();
    ordered.sort_by_key(|item| (item.status != "found", -item.confidence));
    let mut rows = String::new();
    for item in ordered {
        let _ = write!(
            rows,
            "<tr><td><span class='dot {}'></span>{}</td><td>{}</td><td>{} ({}%)</td><td class='mono'>{}</td><td><a href='{}'>{}</a></td><td>{}</td></tr>",
            escape_html(&item.status),
            escape_html(&item.site_name),
            escape_html(&item.category_label),
            escape_html(&item.status),
            item.confidence,
            escape_html(&item.variant),
            escape_html(&safe_href(&item.url)),
            escape_html(&item.url),
            escape_html(&item.evidence),
        );
    }
    rows
}

fn report_web_rows(web: &[WebResult]) -> String {
    let mut rows = String::new();
    for item in web {
        let title = if !item.title.is_empty() {
            item.title.as_str()
        } else if !item.domain.is_empty() {
            item.domain.as_str()
        } else {
            item.url.as_str()
        };
        let _ = write!(
            rows,
            "<li><a href='{}'>{}</a><span class='muted'> — {}</span><p>{}</p></li>",
            escape_html(&safe_href(&item.url)),
            escape_html(title),
            escape_html(&item.domain),
            escape_html(&item.snippet),
        );
    }
    rows
}

/// Build a self-contained, printable HTML report. Matches the legacy report's
/// content, ordering (found first, then highest confidence) and escaping.
pub fn export_html(scan: &ScanDetail) -> String {
    let rows = report_rows(&scan.results);
    let web_rows = report_web_rows(&scan.web_results);
    let profiles = if rows.is_empty() {
        "<tr><td colspan=\"6\">No positive signals.</td></tr>".to_string()
    } else {
        rows
    };
    let web_section = if web_rows.is_empty() {
        "<li class=\"muted\">No web mentions were collected.</li>".to_string()
    } else {
        web_rows
    };
    let username = escape_html(&scan.username);
    let mode = escape_html(&scan.mode);
    let generated = escape_html(
        scan.finished_at
            .as_deref()
            .filter(|value| !value.is_empty())
            .or(Some(scan.created_at.as_str()))
            .unwrap_or(""),
    );
    let scan_id = escape_html(&scan.id);
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Trace report — {username}</title>
<style>
:root{{--bg:#06080a;--panel:#0d1218;--text:#e7edf3;--muted:#8b98a5;--line:#202a33;--accent:#b8ff3d;--ok:#34d399;--warn:#fbbf24;--bad:#fb7185;}}
*{{box-sizing:border-box}}body{{margin:0;background:var(--bg);color:var(--text);font:14px/1.55 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;padding:40px}}
.wrap{{max-width:1180px;margin:0 auto}}h1{{font-size:42px;letter-spacing:-1.5px;margin:0 0 4px}}h2{{margin-top:38px;font-size:18px;letter-spacing:.02em}}
.muted{{color:var(--muted)}}.mono{{font-family:Consolas,monospace;font-size:12px}}a{{color:var(--accent);text-decoration:none;word-break:break-all}}
.grid{{display:grid;grid-template-columns:repeat(5,1fr);gap:12px;margin:26px 0}}
.card{{background:var(--panel);border:1px solid var(--line);border-radius:12px;padding:16px}}.card b{{display:block;font-size:26px}}
table{{width:100%;border-collapse:collapse;background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}}
th,td{{padding:11px 12px;border-bottom:1px solid var(--line);text-align:left;vertical-align:top}}th{{color:var(--muted);font-size:11px;text-transform:uppercase;letter-spacing:.08em}}
.dot{{display:inline-block;width:8px;height:8px;border-radius:50%;margin-right:8px;background:var(--muted)}}.dot.found,.dot.likely{{background:var(--ok)}}.dot.possible{{background:var(--warn)}}.dot.blocked,.dot.error{{background:var(--bad)}}
ul.web{{padding-left:0;list-style:none}}ul.web li{{padding:12px 0;border-bottom:1px solid var(--line)}}ul.web p{{margin:4px 0 0;color:var(--muted)}}
@media print{{body{{background:#fff;color:#111;padding:0}}.card,table{{background:#fff;border-color:#ddd}}a{{color:#0645ad}}}}
</style></head><body><div class="wrap">
<p class="muted mono">TRACE / LOCAL OSINT REPORT</p>
<h1>{username}</h1>
<p class="muted">Mode: {mode} · Generated: {generated} · Scan ID: {scan_id}</p>
<div class="grid">
<div class="card"><span class="muted">Found</span><b>{found}</b></div>
<div class="card"><span class="muted">Possible</span><b>{possible}</b></div>
<div class="card"><span class="muted">Checked</span><b>{completed}</b></div>
<div class="card"><span class="muted">Sites</span><b>{total}</b></div>
<div class="card"><span class="muted">Web mentions</span><b>{web_count}</b></div>
</div>
<h2>Profiles &amp; signals</h2>
<table><thead><tr><th>Site</th><th>Category</th><th>Status</th><th>Username</th><th>URL</th><th>Evidence</th></tr></thead><tbody>{profiles}</tbody></table>
<h2>Web mentions</h2>
<ul class="web">{web_section}</ul>
<p class="muted" style="margin-top:40px">Public data only. Trace does not log in, bypass CAPTCHAs, or access private content. Use responsibly.</p>
</div></body></html>"#,
        username = username,
        mode = mode,
        generated = generated,
        scan_id = scan_id,
        found = scan.found_count,
        possible = scan.possible_count,
        completed = scan.completed,
        total = scan.total,
        web_count = scan.web_results.len(),
        profiles = profiles,
        web_section = web_section,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn sample_scan() -> ScanDetail {
        let mut scan = ScanDetail {
            id: "scan123".into(),
            username: "کاربر".into(),
            mode: "quick".into(),
            status: "done".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            finished_at: Some("2026-01-01T00:01:00Z".into()),
            total: 1,
            completed: 1,
            found_count: 1,
            possible_count: 0,
            results: vec![SiteResult {
                site_name: "=HYPERLINK(\"http://evil.example\")".into(),
                category: "misc".into(),
                status: "found".into(),
                confidence: 90,
                http_status: Some(200),
                variant: "کاربر".into(),
                exact: true,
                url: "javascript:alert(1)".into(),
                title: "+SUM(1,1)".into(),
                evidence: "@cmd".into(),
                checked_at: "2026-01-01T00:01:00Z".into(),
                ..SiteResult::default()
            }],
            web_results: vec![WebResult {
                title: "<script>alert(1)</script>Web".into(),
                url: "javascript:alert(2)".into(),
                domain: "evil.example".into(),
                snippet: "x".into(),
                engine: "brave".into(),
            }],
            summary: BTreeMap::new(),
            ..ScanDetail::default()
        };
        scan.recompute_summary();
        scan
    }

    #[test]
    fn csv_export_neutralises_formulas_and_adds_bom_for_unicode_names() {
        let scan = sample_scan();
        let report = export_scan(&scan, ExportFormat::Csv).unwrap();
        assert_eq!(report.filename, "trace-scan-scan123.csv");
        assert_eq!(report.media_type, "text/csv; charset=utf-8");
        assert!(report.content.starts_with(&[0xEF, 0xBB, 0xBF]));
        let body = String::from_utf8(report.content[3..].to_vec()).unwrap();
        // Reparse with the csv crate to inspect cells.
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(body.as_bytes());
        let rows: Vec<csv::StringRecord> = reader.records().map(|row| row.unwrap()).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get(0), Some("site"));
        assert_eq!(rows[1].get(0), Some("'=HYPERLINK(\"http://evil.example\")"));
        assert_eq!(rows[1].get(8), Some("'+SUM(1,1)"));
        assert_eq!(rows[1].get(9), Some("'@cmd"));
        assert_eq!(rows[1].get(5), Some("کاربر"));
        assert_eq!(rows[1].get(6), Some("True"));
        assert_eq!(rows[1].get(4), Some("200"));
        assert_eq!(rows[1].get(7), Some("javascript:alert(1)"));
    }

    #[test]
    fn html_report_escapes_content_and_blocks_unsafe_hrefs() {
        let scan = sample_scan();
        let html = export_html(&scan);
        assert!(!html.contains("href='javascript:"));
        assert!(html.contains("href='#'"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;Web"));
        assert!(html.contains("Mode: quick"));
        assert!(html.contains("کاربر"));
        assert!(html.contains("TRACE / LOCAL OSINT REPORT"));
    }

    #[test]
    fn json_export_is_pretty_unicode_json() {
        let scan = sample_scan();
        let report = export_scan(&scan, ExportFormat::Json).unwrap();
        assert_eq!(report.filename, "trace-scan-scan123.json");
        let text = String::from_utf8(report.content).unwrap();
        assert!(text.contains("کاربر"));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["username"], "کاربر");
    }

    #[test]
    fn csv_safe_matches_legacy_prefix_rules() {
        assert_eq!(csv_safe("safe"), "safe");
        assert_eq!(csv_safe("=1+1"), "'=1+1");
        assert_eq!(csv_safe("  =1+1"), "'  =1+1");
        assert_eq!(csv_safe("\tcmd"), "'\tcmd");
        assert_eq!(csv_safe("-10"), "'-10");
        assert_eq!(csv_safe("A-10"), "A-10");
        assert_eq!(csv_safe(""), "");
    }

    #[test]
    fn safe_hrefs_only_allow_http_and_https() {
        assert_eq!(
            safe_href(" https://example.test/a?b=1 "),
            "https://example.test/a?b=1"
        );
        assert_eq!(safe_href("HTTP://EXAMPLE.TEST"), "HTTP://EXAMPLE.TEST");
        assert_eq!(safe_href("javascript:alert(1)"), "#");
        assert_eq!(safe_href("data:text/html,hi"), "#");
        assert_eq!(safe_href("//evil.test"), "#");
    }
}

export type ScanMode = "quick" | "standard" | "deep";
export type ScanState =
  | "queued"
  | "running"
  | "searching"
  | "done"
  | "error"
  | "cancelled"
  | "interrupted";
export type ResultStatus =
  | "found"
  | "likely"
  | "possible"
  | "blocked"
  | "error"
  | "not_found";

export interface ScanResult {
  site_id: string;
  site_name: string;
  category: string;
  category_label: string;
  url: string;
  probe_url: string;
  status: ResultStatus;
  confidence: number;
  http_status: number | null;
  title: string;
  description: string;
  avatar: string;
  evidence: string;
  reason: string;
  variant: string;
  exact: boolean;
  elapsed_ms: number;
  checked_at: string;
  cached: boolean;
  verified: boolean | null;
  protected: boolean;
  protection: string[];
  priority: number;
  reliability: string;
  experimental: boolean;
  final_url: string;
}

export interface WebResult {
  title: string;
  url: string;
  snippet: string;
  engine: string;
  domain: string;
}

export interface ScanSummary {
  id: string;
  username: string;
  mode: ScanMode;
  status: ScanState;
  created_at: string;
  finished_at: string | null;
  total: number;
  completed: number;
  found_count: number;
  possible_count: number;
}

export interface Scan extends ScanSummary {
  elapsed_seconds: number;
  results: ScanResult[];
  web_results: WebResult[];
  summary: Record<string, number>;
  error: string | null;
  search_error: string | null;
  deadline_exceeded?: boolean;
}

export interface Progress {
  id: string;
  status: ScanState;
  total: number;
  completed: number;
  found_count: number;
  possible_count: number;
  results_count: number;
  elapsed_seconds: number;
  deadline_exceeded?: boolean;
}

export interface SiteCategory {
  id: string;
  label: string;
  count: number;
}

export interface CatalogStats {
  total: number;
  priority: number;
  experimental: number;
  categories: number;
  version: number;
  generated_at: string;
}

export interface CatalogSite {
  id: string;
  name: string;
  category: string;
  category_label: string;
  url: string;
  priority: number;
  reliability: string;
  experimental: boolean;
  protection: string[];
  notes: string;
  source: string;
  blocked_markers: string[];
}

export interface CatalogData {
  version: number;
  generated_at: string;
  stats: CatalogStats;
  categories: SiteCategory[];
  sites: CatalogSite[];
}

export interface ProviderStatus {
  engines: string[];
  primary: string;
  configured: boolean;
  last_error: string | null;
}

export interface Health {
  status: string;
  name: string;
  version: string;
  catalog: CatalogStats;
  providers: ProviderStatus;
  active_scans: number;
  concurrency_default: number;
  concurrency_max?: number;
}

export interface ScanListResponse {
  scans: ScanSummary[];
  total?: number;
  limit?: number;
  offset?: number;
}

export type HistorySort = "newest" | "oldest" | "found";

export interface ScanHistoryFilters {
  query?: string;
  status?: string;
  mode?: string;
  sort?: HistorySort;
  limit?: number;
  offset?: number;
}

export interface HistoryFilterState {
  query: string;
  status: string;
  mode: string;
  sort: HistorySort;
}

export interface CreateScanResponse {
  id: string;
  username: string;
  mode: ScanMode;
  status: ScanState;
  total: number;
}

/** Events broadcast by the Rust engine on the `scan-event` channel. */
export type ScanEvent =
  | { event: "progress"; scan_id: string; data: Progress }
  | { event: "result"; scan_id: string; index: number; replaced: boolean; data: ScanResult }
  | { event: "done"; scan_id: string; data: Scan };

export interface AppSettings {
  concurrency: number;
  request_timeout_seconds: number;
  scan_deadline_seconds: number;
  max_search_queries: number;
  language: string;
  theme: string;
}

export interface SearchCredentials {
  brave_api_key: string;
  serper_api_key: string;
  tavily_api_key: string;
  searxng_url: string;
}

export interface MigrationReport {
  migrated: boolean;
  backup_path: string | null;
  source_scans: number;
  migrated_scans: number;
  fallback_payloads: number;
}

export interface AppInfo {
  version: string;
  db_path: string;
  secrets_path: string;
  custom_providers_path: string;
  migration: MigrationReport | null;
}

export interface CustomProvidersResponse {
  json: string;
  count: number;
}

export interface DashboardStats {
  total_scans: number;
  sites_checked: number;
  sites_completed: number;
  found: number;
  possible: number;
  completed_scans: number;
  cancelled_scans: number;
  status_counts: Record<string, number>;
  cache_entries: number;
  recent: ScanSummary[];
  db_bytes: number;
}

export interface ExportResponse {
  saved: boolean;
  path: string | null;
  filename: string;
}

export interface PruneCacheResponse {
  deleted: number;
}

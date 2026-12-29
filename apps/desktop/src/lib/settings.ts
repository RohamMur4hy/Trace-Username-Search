import type { AppSettings, SearchCredentials } from "../types";

export const EMPTY_CREDENTIALS: SearchCredentials = {
  brave_api_key: "",
  serper_api_key: "",
  tavily_api_key: "",
  searxng_url: "",
};

export const DEFAULT_SETTINGS: AppSettings = {
  concurrency: 8,
  request_timeout_seconds: 12,
  scan_deadline_seconds: 300,
  max_search_queries: 3,
  language: "fa",
  theme: "dark",
};

export function normalizeCredentials(input: SearchCredentials): SearchCredentials {
  return {
    brave_api_key: (input.brave_api_key || "").trim(),
    serper_api_key: (input.serper_api_key || "").trim(),
    tavily_api_key: (input.tavily_api_key || "").trim(),
    searxng_url: (input.searxng_url || "").trim(),
  };
}

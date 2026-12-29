import type { ResultStatus } from "../types";

export const STATUS_ORDER: Record<ResultStatus, number> = {
  found: 0,
  likely: 1,
  possible: 2,
  blocked: 3,
  error: 4,
  not_found: 5,
};

export const POSITIVE_STATUSES: ResultStatus[] = ["found", "likely", "possible"];

const NAME_COLLATOR = new Intl.Collator(undefined, { usage: "sort" });

export function compareNames(a: string, b: string): number {
  return NAME_COLLATOR.compare(a, b);
}

export function isPositive(status: ResultStatus): boolean {
  return POSITIVE_STATUSES.includes(status);
}

export function statusClass(status: ResultStatus): string {
  return `status-${status.replace("_", "-")}`;
}

export function categoryColor(category: string): string {
  const colors: Record<string, string> = {
    social: "#b8ff3d",
    coding: "#7dd3fc",
    video: "#fbbf24",
    music: "#f472b6",
    gaming: "#a78bfa",
    design: "#e879f9",
    art: "#fb923c",
    images: "#67e8f9",
    blog: "#facc15",
    tech: "#34d399",
    news: "#f87171",
    business: "#93c5fd",
    shopping: "#fda4af",
    finance: "#86efac",
    hobby: "#c4b5fd",
    health: "#5eead4",
    political: "#fdba74",
    misc: "#94a3b8",
  };
  return colors[category] || "#94a3b8";
}

export function initials(value: string): string {
  const clean = value.trim();
  if (!clean) return "?";
  const parts = clean.split(/[\s._-]+/).filter(Boolean);
  if (parts.length > 1) return (parts[0][0] + parts[1][0]).toUpperCase();
  return clean.slice(0, 2).toUpperCase();
}

export function safeHref(url: string | undefined | null): string {
  const value = (url || "").trim();
  if (!value) return "#";
  try {
    const parsed = new URL(value);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? value : "#";
  } catch {
    return "#";
  }
}

export function prettyUrl(url: string): string {
  try {
    const parsed = new URL(url);
    return `${parsed.hostname.replace(/^www\./, "")}${parsed.pathname === "/" ? "" : parsed.pathname}`;
  } catch {
    return url;
  }
}

export function displayDomain(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const exponent = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const value = bytes / 1024 ** exponent;
  return `${value.toFixed(exponent === 0 ? 0 : value >= 100 ? 0 : 1)} ${units[exponent]}`;
}

export function sortedResults<T extends { status: ResultStatus; confidence: number; site_name: string; priority: number }>(
  results: T[],
  sort: "confidence" | "name" | "priority",
): T[] {
  return [...results].sort((a, b) => {
    if (sort === "name") return compareNames(a.site_name, b.site_name);
    if (sort === "priority") {
      return a.priority - b.priority || compareNames(a.site_name, b.site_name);
    }
    return (
      STATUS_ORDER[a.status] - STATUS_ORDER[b.status] ||
      b.confidence - a.confidence ||
      compareNames(a.site_name, b.site_name)
    );
  });
}

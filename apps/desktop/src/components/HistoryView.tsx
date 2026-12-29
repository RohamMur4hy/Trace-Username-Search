import { Button, SearchField } from "glisse";
import {
  ArrowUpRight,
  History as HistoryIcon,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
} from "lucide-react";
import type { Lang } from "../i18n";
import { formatDate, formatNumber } from "../i18n";
import type { HistoryFilterState, HistorySort, ScanSummary } from "../types";
import { EmptyState, ScanStatusPill, Spinner } from "./Primitives";
import { Select } from "./Select";

const STATUS_OPTIONS = [
  "queued",
  "running",
  "searching",
  "done",
  "error",
  "cancelled",
  "interrupted",
] as const;
const MODE_OPTIONS = ["quick", "standard", "deep"] as const;
const SORT_OPTIONS: HistorySort[] = ["newest", "oldest", "found"];
const SORT_KEYS: Record<HistorySort, string> = {
  newest: "history.sortNewest",
  oldest: "history.sortOldest",
  found: "history.sortFound",
};

export function HistoryView({
  scans,
  total,
  loading,
  loadingMore,
  hasAny,
  filters,
  onFiltersChange,
  lang,
  t,
  onOpen,
  onDelete,
  onDeleteAll,
  deletingAll,
  onRefresh,
  onLoadMore,
  onNew,
}: {
  scans: ScanSummary[];
  total: number;
  loading: boolean;
  loadingMore: boolean;
  hasAny: boolean;
  filters: HistoryFilterState;
  onFiltersChange: (patch: Partial<HistoryFilterState>) => void;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onOpen: (id: string) => void;
  onDelete: (id: string) => void;
  onDeleteAll: () => void;
  deletingAll: boolean;
  onRefresh: () => void;
  onLoadMore: () => void;
  onNew: () => void;
}) {
  const activeFilters = filters.query.trim() !== "" || filters.status !== "" || filters.mode !== "";
  const showToolbar = hasAny || activeFilters || scans.length > 0;
  const hasMore = scans.length < total;

  const clearFilters = () => onFiltersChange({ query: "", status: "", mode: "" });

  const statusItems = [
    { value: "", label: t("history.allStatuses") },
    ...STATUS_OPTIONS.map((status) => ({
      value: status,
      label: t(`scan.${status}`, status),
    })),
  ];
  const modeItems = [
    { value: "", label: t("history.allModes") },
    ...MODE_OPTIONS.map((mode) => ({
      value: mode,
      label: t(`mode.${mode}`, mode),
    })),
  ];
  const sortItems = SORT_OPTIONS.map((sort) => ({
    value: sort,
    label: t(SORT_KEYS[sort]),
  }));

  return (
    <div className="page-view">
      <header className="page-header">
        <div>
          <span className="eyebrow">
            <HistoryIcon size={13} />
            {t("history.eyebrow")}
          </span>
          <h1>{t("history.title")}</h1>
          <p>{t("history.subtitle")}</p>
        </div>
        <div className="page-actions">
          {hasAny ? (
            <Button
              destructive
              icon={<Trash2 />}
              onClick={onDeleteAll}
              loading={deletingAll}
              disabled={deletingAll || loading}
            >
              {deletingAll ? t("history.deletingAll") : t("history.deleteAll")}
            </Button>
          ) : null}
          <Button
            icon={<RefreshCw />}
            onClick={onRefresh}
            loading={loading}
            disabled={loading}
          >
            {t("history.refresh")}
          </Button>
          <Button variant="filled" icon={<Plus />} onClick={onNew}>
            {t("scan.new")}
          </Button>
        </div>
      </header>

      {showToolbar ? (
        <div className="history-toolbar" role="search">
          <SearchField
            className="history-search-field"
            size="md"
            value={filters.query}
            onValueChange={(value) => onFiltersChange({ query: value })}
            placeholder={t("history.searchPlaceholder")}
            aria-label={t("history.searchPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            maxLength={64}
            dir="auto"
          />
          <div className="filter-controls">
            <Select
              className="filter-select"
              size="md"
              items={statusItems}
              value={filters.status}
              onValueChange={(value) => onFiltersChange({ status: value })}
              aria-label={t("history.filterStatus")}
            />
            <Select
              className="filter-select"
              size="md"
              items={modeItems}
              value={filters.mode}
              onValueChange={(value) => onFiltersChange({ mode: value })}
              aria-label={t("history.filterMode")}
            />
            <Select
              className="filter-select"
              size="md"
              items={sortItems}
              value={filters.sort}
              onValueChange={(value) => onFiltersChange({ sort: value as HistorySort })}
              aria-label={t("history.sort")}
            />
            {activeFilters ? (
              <Button size="md" icon={<RotateCcw />} onClick={clearFilters}>
                {t("history.clearFilters")}
              </Button>
            ) : null}
          </div>
        </div>
      ) : null}

      {scans.length === 0 ? (
        loading ? (
          <div className="searching-state">
            <Spinner label={t("common.loading")} />
          </div>
        ) : activeFilters ? (
          <EmptyState
            icon={<Search size={24} />}
            title={t("history.noMatches")}
            description={t("history.noMatchesDesc")}
            action={
              <Button icon={<RotateCcw />} onClick={clearFilters}>
                {t("history.clearFilters")}
              </Button>
            }
          />
        ) : (
          <EmptyState
            icon={<Search size={24} />}
            title={t("history.empty")}
            description={t("history.emptyDesc")}
            action={
              <Button variant="filled" icon={<Plus />} onClick={onNew}>
                {t("scan.new")}
              </Button>
            }
          />
        )
      ) : (
        <>
          <div className={`history-list ${loading ? "is-loading" : ""}`} aria-busy={loading}>
            {scans.map((scan, index) => (
              <article
                className="history-item"
                key={scan.id}
                style={{ animationDelay: `${Math.min(index, 16) * 30}ms` }}
              >
                <button type="button" className="history-main" onClick={() => onOpen(scan.id)}>
                  <span className="history-index mono">{String(index + 1).padStart(2, "0")}</span>
                  <span className="history-identity">
                    <span className="history-username mono" dir="auto">@{scan.username}</span>
                    <span className="history-sub">
                      {t(`mode.${scan.mode}`)} · {formatDate(scan.created_at, lang)}
                    </span>
                  </span>
                  <span className="history-status">
                    <ScanStatusPill status={scan.status} lang={lang} subtle />
                  </span>
                  <span className="history-metric">
                    <strong>{formatNumber(scan.found_count, lang)}</strong>
                    <small>{t("history.found")}</small>
                  </span>
                  <span className="history-metric history-metric--checked">
                    <strong>{formatNumber(scan.completed, lang)}/{formatNumber(scan.total, lang)}</strong>
                    <small>{t("history.checked")}</small>
                  </span>
                  <ArrowUpRight size={16} className="history-arrow" />
                </button>
                <Button
                  variant="glass"
                  destructive
                  size="sm"
                  className="history-delete"
                  onClick={() => onDelete(scan.id)}
                  aria-label={t("history.delete")}
                  title={t("history.delete")}
                  icon={<Trash2 />}
                />
              </article>
            ))}
          </div>
          <div className="history-foot">
            <span className="result-window mono">
              {t("results.showing")} {formatNumber(scans.length, lang)} {t("results.of")}{" "}
              {formatNumber(total, lang)}
            </span>
            {hasMore ? (
              <Button
                onClick={onLoadMore}
                loading={loadingMore}
                disabled={loading || loadingMore}
              >
                {t("history.loadMore")}
              </Button>
            ) : null}
          </div>
        </>
      )}
    </div>
  );
}

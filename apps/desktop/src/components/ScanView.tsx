import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Button, Menu, Progress, SearchField, SegmentedControl } from "glisse";
import {
  Activity,
  AlertTriangle,
  Download,
  ExternalLink,
  Globe2,
  ListFilter,
  Network,
  Plus,
  Radio,
  RotateCcw,
  Search,
  Square,
} from "lucide-react";
import type { Lang } from "../i18n";
import { formatElapsed, formatNumber, segmentedOrder } from "../i18n";
import type { Progress as ScanProgress, Scan, ScanResult } from "../types";
import { compareNames, displayDomain, isPositive, safeHref, sortedResults } from "../lib/format";
import { openExternal } from "../lib/external";
import { EmptyState, ProgressRing, Spinner } from "./Primitives";
import { ChecksTable } from "./ChecksTable";
import { ResultCard } from "./ResultCard";
import { GraphView } from "./GraphView";
import { CopyButton } from "./CopyButton";
import { Select } from "./Select";

interface ScanViewProps {
  scan: Scan | null;
  results: ScanResult[];
  progress: ScanProgress | null;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
  onCancel: () => void;
  onNew: () => void;
  onExport: (format: "json" | "csv" | "html") => void;
}

type Filter = "positive" | "found" | "possible" | "blocked" | "not_found" | "error" | "all";
type Tab = "profiles" | "web" | "graph" | "all";
type Sort = "confidence" | "name" | "priority";

const FILTERS: Array<{ id: Filter; key: string }> = [
  { id: "positive", key: "filters.positive" },
  { id: "found", key: "filters.found" },
  { id: "possible", key: "filters.possible" },
  { id: "blocked", key: "filters.blocked" },
  { id: "not_found", key: "filters.notFound" },
  { id: "error", key: "filters.errors" },
  { id: "all", key: "filters.all" },
];

const PROFILE_ROW_GAP = 10;
// Result cards use fixed row slots (243 px tall). The virtualizer adds the
// 10 px grid gap on top, so estimating the card height makes the initial row
// pitch (253 px) match the settled layout exactly.
const PROFILE_ROW_ESTIMATE = 243;
// Virtual items are full grid rows (4 cards at the default desktop width), so
// two rows of overscan keeps ~8 buffered cards on either side of the viewport.
const PROFILE_OVERSCAN_ROWS = 2;

function resultCardKey(result: ScanResult): string {
  return `${result.site_id}-${result.variant}-${result.exact ? "exact" : "variant"}`;
}

// Keep the real fractional row height. The default virtualizer measurer rounds
// to whole pixels, which subtly shifts variable-height rows and total height.
function measureProfileRow(element: HTMLElement, entry: ResizeObserverEntry | undefined): number {
  const borderBox = entry?.borderBoxSize;
  const box = Array.isArray(borderBox)
    ? borderBox[0]
    : (borderBox as ResizeObserverSize | undefined);
  if (box && typeof box.blockSize === "number") return box.blockSize;
  return element.getBoundingClientRect().height;
}

interface VirtualizedProfileGridProps {
  results: ScanResult[];
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
  // Changes whenever layout above the grid (status banners, progress panel,
  // result count) may have moved the grid origin inside .app-scroll.
  layoutVersion: string;
}

interface ProfileRow {
  identity: string;
  items: ScanResult[];
}

const VirtualizedProfileGrid = memo(function VirtualizedProfileGrid({
  results,
  lang,
  t,
  onSelect,
  layoutVersion,
}: VirtualizedProfileGridProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const probeRef = useRef<HTMLDivElement>(null);
  const pendingFocusRef = useRef<{ row: number; card: number } | null>(null);
  const [columns, setColumns] = useState(0);
  const [scrollMargin, setScrollMargin] = useState(0);

  const rows = useMemo<ProfileRow[]>(() => {
    if (columns <= 0 || results.length === 0) return [];
    const next: ProfileRow[] = [];
    for (let start = 0; start < results.length; start += columns) {
      const items = results.slice(start, start + columns);
      next.push({
        identity: `${lang}|${columns}|${items[0] ? resultCardKey(items[0]) : start}`,
        items,
      });
    }
    return next;
  }, [results, columns, lang]);

  const getScrollElement = useCallback(
    () => wrapRef.current?.closest<HTMLElement>(".app-scroll") ?? null,
    [],
  );
  const estimateSize = useCallback(() => PROFILE_ROW_ESTIMATE, []);
  const getItemKey = useCallback(
    (index: number) => rows[index]?.identity ?? index,
    [rows],
  );

  const virtualizer = useVirtualizer<HTMLElement, HTMLDivElement>({
    count: rows.length,
    getScrollElement,
    estimateSize,
    measureElement: measureProfileRow,
    overscan: PROFILE_OVERSCAN_ROWS,
    gap: PROFILE_ROW_GAP,
    scrollMargin,
    getItemKey,
  });

  const syncLayout = useCallback(() => {
    const wrap = wrapRef.current;
    const probe = probeRef.current;
    if (!wrap) return;
    const scroller = wrap.closest<HTMLElement>(".app-scroll");
    if (scroller) {
      const top =
        wrap.getBoundingClientRect().top -
        (scroller.getBoundingClientRect().top + scroller.clientTop) +
        scroller.scrollTop;
      setScrollMargin((current) => (Math.abs(current - top) > 0.01 ? top : current));
    }
    if (probe) {
      const template = getComputedStyle(probe).gridTemplateColumns;
      const parsed =
        template && template !== "none"
          ? template.trim().split(/\s+/).filter(Boolean).length
          : 0;
      const nextColumns =
        parsed > 0
          ? parsed
          : Math.max(1, Math.floor((wrap.clientWidth + PROFILE_ROW_GAP) / (292 + PROFILE_ROW_GAP)));
      setColumns((current) => (current === nextColumns ? current : nextColumns));
    }
  }, []);

  useLayoutEffect(() => {
    syncLayout();
  }, [syncLayout, layoutVersion, lang, results]);

  // Recompute columns and the scroll offset when the grid width changes.
  useEffect(() => {
    const wrap = wrapRef.current;
    if (!wrap || typeof ResizeObserver === "undefined") return;
    let lastWidth = wrap.clientWidth;
    const observer = new ResizeObserver(() => {
      const width = wrap.clientWidth;
      if (Math.abs(width - lastWidth) > 0.01) {
        lastWidth = width;
        syncLayout();
      }
    });
    observer.observe(wrap);
    return () => observer.disconnect();
  }, [syncLayout]);

  // Lazily loaded fonts (e.g. Irancell for Persian) can change spacing above
  // the grid. Row height changes are observed by the virtualizer's own
  // ResizeObserver, so only the list origin needs an explicit resync here.
  useEffect(() => {
    if (typeof document === "undefined" || !document.fonts) return;
    const fonts = document.fonts;
    let cancelled = false;
    const refresh = () => {
      if (cancelled) return;
      syncLayout();
    };
    fonts.addEventListener("loadingdone", refresh);
    if (fonts.status === "loading") {
      fonts.ready.then(refresh).catch(() => {});
    }
    return () => {
      cancelled = true;
      fonts.removeEventListener("loadingdone", refresh);
    };
  }, [syncLayout]);

  useLayoutEffect(() => {
    const pending = pendingFocusRef.current;
    if (!pending) return;
    const wrap = wrapRef.current;
    if (!wrap) return;
    const rowEl = wrap.querySelector<HTMLElement>(`[data-index="${pending.row}"]`);
    if (!rowEl) return;
    const cards = rowEl.querySelectorAll<HTMLElement>(".result-card");
    const target = cards[pending.card] ?? cards[0];
    if (!target) return;
    pendingFocusRef.current = null;
    target.focus({ preventScroll: true });
  });

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (event.key !== "Tab" || event.altKey || event.ctrlKey || event.metaKey) return;
      const target = event.target as HTMLElement | null;
      const card = target?.closest?.(".result-card") as HTMLElement | null;
      if (!card) return;
      const rowEl = card.closest<HTMLElement>("[data-index]");
      if (!rowEl) return;
      const rowIndex = Number(rowEl.dataset.index);
      if (!Number.isFinite(rowIndex)) return;
      const row = rows[rowIndex];
      if (!row) return;
      const cards = Array.from(rowEl.querySelectorAll<HTMLElement>(".result-card"));
      const cardIndex = cards.indexOf(card);
      if (cardIndex < 0) return;
      const mounted = virtualizer.getVirtualItems();
      const firstMounted = mounted[0]?.index ?? rowIndex;
      const lastMounted = mounted[mounted.length - 1]?.index ?? rowIndex;
      let nextRow = -1;
      let nextCard = 0;
      if (event.shiftKey) {
        if (rowIndex === firstMounted && cardIndex === 0 && rowIndex > 0) {
          nextRow = rowIndex - 1;
          nextCard = Math.max(0, (rows[nextRow]?.items.length ?? 1) - 1);
        }
      } else if (
        rowIndex === lastMounted &&
        cardIndex === row.items.length - 1 &&
        rowIndex < rows.length - 1
      ) {
        nextRow = rowIndex + 1;
        nextCard = 0;
      }
      if (nextRow < 0) return;
      event.preventDefault();
      pendingFocusRef.current = { row: nextRow, card: nextCard };
      virtualizer.scrollToIndex(nextRow, { align: "auto" });
    },
    [rows, virtualizer],
  );

  const virtualItems = virtualizer.getVirtualItems();
  const totalSize = virtualizer.getTotalSize();

  return (
    <div
      ref={wrapRef}
      className="result-grid-virtual"
      style={{ height: totalSize }}
      onKeyDown={handleKeyDown}
    >
      <div ref={probeRef} className="result-grid result-grid-probe" aria-hidden="true" />
      {virtualItems.map((virtualRow) => {
        const row = rows[virtualRow.index];
        if (!row) return null;
        return (
          <div
            key={row.identity}
            ref={virtualizer.measureElement}
            data-index={virtualRow.index}
            className="result-grid result-grid--virtual-row"
            style={{ top: virtualRow.start - scrollMargin }}
          >
            {row.items.map((result) => (
              <ResultCard
                key={resultCardKey(result)}
                result={result}
                lang={lang}
                t={t}
                onSelect={onSelect}
              />
            ))}
          </div>
        );
      })}
    </div>
  );
});

function matchesFilter(result: ScanResult, filter: Filter): boolean {
  if (filter === "all") return true;
  if (filter === "positive") return isPositive(result.status);
  if (filter === "found") return result.status === "found" || result.status === "likely";
  return result.status === filter;
}

export const ScanView = memo(function ScanView({
  scan,
  results,
  progress,
  lang,
  t,
  onSelect,
  onCancel,
  onNew,
  onExport,
}: ScanViewProps) {
  const [tab, setTab] = useState<Tab>("profiles");
  const [filter, setFilter] = useState<Filter>("positive");
  const [category, setCategory] = useState("all");
  const [sort, setSort] = useState<Sort>("confidence");
  const [query, setQuery] = useState("");
  const [webQuery, setWebQuery] = useState("");

  const scanId = scan?.id;
  useEffect(() => {
    setTab("profiles");
    setFilter("positive");
    setCategory("all");
    setSort("confidence");
    setQuery("");
    setWebQuery("");
  }, [scanId]);

  const status = progress?.status ?? scan?.status ?? "queued";
  const username = scan?.username ?? "";
  const total = progress?.total ?? scan?.total ?? 0;
  const completed = progress?.completed ?? scan?.completed ?? 0;
  const elapsed = progress?.elapsed_seconds ?? scan?.elapsed_seconds ?? 0;
  const active = ["queued", "running", "searching"].includes(status);
  const pct =
    status === "done"
      ? 100
      : status === "searching"
        ? 96
        : total > 0
          ? Math.min(95, (completed / total) * 95)
          : 0;
  const pctRounded = Math.round(pct);

  const counts = useMemo(() => {
    let found = 0;
    let possible = 0;
    let blocked = 0;
    let notFound = 0;
    let error = 0;
    for (const result of results) {
      switch (result.status) {
        case "found":
        case "likely":
          found += 1;
          break;
        case "possible":
          possible += 1;
          break;
        case "blocked":
          blocked += 1;
          break;
        case "not_found":
          notFound += 1;
          break;
        case "error":
          error += 1;
          break;
      }
    }
    return {
      found,
      possible,
      blocked,
      notFound,
      error,
      positive: found + possible,
      all: results.length,
    };
  }, [results]);

  const categories = useMemo(() => {
    const map = new Map<string, string>();
    for (const result of results) {
      map.set(result.category, t(`category.${result.category}`, result.category_label));
    }
    return Array.from(map.entries()).sort((a, b) => compareNames(a[1], b[1]));
  }, [results, t]);

  const categoryItems = useMemo(
    () => [
      { value: "all", label: `${t("filters.category")}: ${t("filters.all")}` },
      ...categories.map(([id, label]) => ({ value: id, label })),
    ],
    [categories, t],
  );

  const sortItems = useMemo(
    () => [
      { value: "confidence", label: t("filters.sortConfidence") },
      { value: "priority", label: t("filters.sortPriority") },
      { value: "name", label: t("filters.sortName") },
    ],
    [t],
  );

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const list = results.filter((result) => {
      if (!matchesFilter(result, filter)) return false;
      if (category !== "all" && result.category !== category) return false;
      if (!needle) return true;
      const haystack = [
        result.site_name,
        result.site_id,
        result.category,
        t(`category.${result.category}`, result.category_label),
        result.url,
        displayDomain(result.url),
        result.variant,
        result.title,
        result.description,
        result.evidence,
        result.reason,
        t(`status.${result.status}`, result.status),
      ]
        .join("\n")
        .toLowerCase();
      return haystack.includes(needle);
    });
    return sortedResults(list, sort);
  }, [results, filter, category, query, sort, t]);

  const webResults = useMemo(() => scan?.web_results ?? [], [scan?.web_results]);
  const filteredWeb = useMemo(() => {
    const needle = webQuery.trim().toLowerCase();
    if (!needle) return webResults;
    return webResults.filter((item) =>
      [item.title, item.snippet, item.domain, item.url, item.engine].some((value) =>
        (value || "").toLowerCase().includes(needle),
      ),
    );
  }, [webResults, webQuery]);

  const latest = useMemo(() => {
    const recent: ScanResult[] = [];
    for (let index = results.length - 1; index >= 0 && recent.length < 4; index -= 1) {
      if (results[index].status !== "not_found") recent.push(results[index]);
    }
    return recent;
  }, [results]);

  const modeLabel = t(`mode.${scan?.mode ?? "standard"}`);
  const gridLayoutVersion = [
    status,
    results.length,
    scan?.search_error ?? "",
    scan?.deadline_exceeded ? 1 : 0,
    progress?.deadline_exceeded ? 1 : 0,
    scan?.error ?? "",
  ].join("|");
  const showFilterBar = tab === "profiles" || tab === "all";

  const defaultFilter: Filter = tab === "all" ? "all" : "positive";
  const hasActiveFilters = filter !== defaultFilter || category !== "all" || query.trim() !== "";

  const chipCount: Record<Filter, number> = {
    positive: counts.positive,
    found: counts.found,
    possible: counts.possible,
    blocked: counts.blocked,
    not_found: counts.notFound,
    error: counts.error,
    all: counts.all,
  };

  const summaryItems: Array<{
    id: string;
    filter: Filter;
    tab: Tab;
    tone: string;
    icon: ReactNode;
    label: string;
    count: number;
  }> = [
    { id: "found", filter: "found", tab: "profiles", tone: "found", icon: <Activity size={16} />, label: "scan.found", count: counts.found },
    { id: "possible", filter: "possible", tab: "profiles", tone: "possible", icon: <Search size={16} />, label: "scan.possible", count: counts.possible },
    { id: "blocked", filter: "blocked", tab: "profiles", tone: "blocked", icon: <AlertTriangle size={16} />, label: "scan.blocked", count: counts.blocked },
    { id: "notFound", filter: "not_found", tab: "all", tone: "neutral", icon: <ListFilter size={16} />, label: "scan.notFound", count: counts.notFound },
    { id: "error", filter: "error", tab: "all", tone: "neutral", icon: <Globe2 size={16} />, label: "scan.errors", count: counts.error },
    { id: "all", filter: "all", tab: "all", tone: "neutral", icon: <Radio size={16} />, label: "scan.checked", count: counts.all },
  ];

  const barTotal = Math.max(total, results.length, 1);
  const pendingCount = active ? Math.max(0, barTotal - results.length) : 0;
  const segments = [
    { id: "found", label: "scan.found", count: counts.found },
    { id: "possible", label: "scan.possible", count: counts.possible },
    { id: "blocked", label: "scan.blocked", count: counts.blocked },
    { id: "error", label: "scan.errors", count: counts.error },
    { id: "notFound", label: "scan.notFound", count: counts.notFound },
    { id: "pending", label: "summary.pending", count: pendingCount },
  ].filter((segment) => segment.count > 0);
  const barLabel = segments
    .map((segment) => `${t(segment.label)}: ${formatNumber(segment.count, lang)}`)
    .join(lang === "fa" ? "، " : ", ");

  function resetFilters() {
    setFilter(defaultFilter);
    setCategory("all");
    setQuery("");
  }

  function selectTab(next: Tab) {
    if (next === "profiles") {
      setTab("profiles");
      setFilter((current) =>
        current === "all" || current === "not_found" || current === "error" ? "positive" : current,
      );
      return;
    }
    if (next === "all") {
      setTab("all");
      setFilter("all");
      return;
    }
    setTab(next);
  }

  function isSummaryActive(item: (typeof summaryItems)[number]): boolean {
    return showFilterBar && filter === item.filter && (item.id !== "all" || tab === "all");
  }

  function applySummary(item: (typeof summaryItems)[number]) {
    setCategory("all");
    setQuery("");
    if (isSummaryActive(item)) {
      // Second click on the active card goes back to the default view.
      setTab("profiles");
      setFilter("positive");
      return;
    }
    setTab(item.tab);
    setFilter(item.filter);
  }

  const tabItems = [
    {
      value: "profiles",
      label: (
        <>
          {t("tabs.profiles")}
          <span className="seg-count">{formatNumber(counts.positive, lang)}</span>
        </>
      ),
    },
    {
      value: "web",
      label: (
        <>
          {t("tabs.web")}
          <span className="seg-count">{formatNumber(webResults.length, lang)}</span>
        </>
      ),
    },
    { value: "graph", label: t("tabs.graph") },
    {
      value: "all",
      label: (
        <>
          {t("tabs.all")}
          <span className="seg-count">{formatNumber(results.length, lang)}</span>
        </>
      ),
    },
  ];

  const chipItems = FILTERS.map((item) => ({
    value: item.id,
    label: (
      <>
        <span className="chip-label">{t(item.key)}</span>
        <span className="seg-count">{formatNumber(chipCount[item.id], lang)}</span>
      </>
    ),
  }));

  const exportItems = useMemo(
    () => [
      { label: "JSON", onSelect: () => onExport("json") },
      { label: "CSV", onSelect: () => onExport("csv") },
      { label: "HTML", onSelect: () => onExport("html") },
    ],
    [onExport],
  );

  return (
    <div className="scan-view">
      <header className="scan-header">
        <div className="scan-title-block">
          <div className="scan-eyebrow">
            <span className={`status-dot ${active ? "is-live" : status === "done" ? "is-done" : "is-idle"}`} />
            <span>{t(`scan.${status}`)}</span>
            <span className="eyebrow-divider">/</span>
            <span>{modeLabel}</span>
            {scan ? (
              <span className="scan-id-group">
                <span className="scan-id mono">{scan.id}</span>
                {scan.id ? (
                  <CopyButton
                    compact
                    value={scan.id}
                    t={t}
                    labelKey="common.copyId"
                    className="scan-id-copy"
                  />
                ) : null}
              </span>
            ) : null}
          </div>
          <h1>
            <bdi className="scan-handle mono" dir="ltr">
              <span className="at-sign">@</span>
              <span dir="auto">{username || "…"}</span>
            </bdi>
          </h1>
          <div className="scan-meta-line">
            <span>
              {formatNumber(completed, lang)} / {formatNumber(total, lang)} {t("scan.checked")}
            </span>
            <span>
              {t("scan.elapsed")}: {formatElapsed(elapsed, lang)}
            </span>
          </div>
        </div>

        <div className="scan-actions">
          <ProgressRing value={pct} label={active ? t("scan.progress") : t("scan.done")} />
          <div className="scan-buttons">
            {active ? (
              <Button icon={<Square />} onClick={onCancel}>
                {t("scan.cancel")}
              </Button>
            ) : null}
            <Menu
              className="export-menu"
              aria-label={t("scan.export")}
              icon={<Download />}
              items={exportItems}
            />
            <Button variant="filled" icon={<Plus />} onClick={onNew}>
              {t("scan.new")}
            </Button>
          </div>
        </div>
      </header>

      <div
        className={`progress-panel ${active ? "is-active" : ""} ${
          status === "searching" ? "is-searching" : ""
        }`}
      >
        <Progress
          className="scan-progress"
          value={pctRounded}
          max={100}
          aria-label={t("scan.progress")}
          aria-valuetext={`${pctRounded}%`}
        />
        <div className="progress-caption">
          <span className="mono">{pctRounded}%</span>
          <span>
            {active
              ? status === "searching"
                ? t("scan.searching")
                : `${formatNumber(completed, lang)} / ${formatNumber(total, lang)}`
              : t("scan.done")}
          </span>
          <span className="mono">{formatElapsed(elapsed, lang)}</span>
        </div>
        {active && latest.length ? (
          <div className="live-feed">
            <span className="live-feed-label">
              <Radio size={12} />
              {t("scan.live")}
            </span>
            {latest.map((result) => (
              <button
                type="button"
                key={`${result.site_id}-${result.variant}-${result.checked_at}`}
                className="live-feed-item"
                onClick={() => onSelect(result)}
              >
                <span className={`feed-dot status-${result.status.replace("_", "-")}`} />
                <span>{result.site_name}</span>
                <small>
                  {result.status === "blocked" ? t("status.blocked") : `${result.confidence}%`}
                </small>
              </button>
            ))}
          </div>
        ) : active ? (
          <div className="live-feed live-feed--empty">
            <Spinner label={t("results.searching")} />
          </div>
        ) : null}
      </div>

      {scan?.search_error ? (
        <div className="warning-banner">
          <AlertTriangle size={15} />
          <span>{scan.search_error || t("scan.searchError")}</span>
        </div>
      ) : null}
      {progress?.deadline_exceeded || scan?.deadline_exceeded ? (
        <div className="warning-banner">
          <AlertTriangle size={15} />
          <span>{t("scan.deadlineExceeded")}</span>
        </div>
      ) : null}
      {scan?.error && scan.status === "error" ? (
        <div className="error-banner">
          <AlertTriangle size={15} />
          <span>{scan.error}</span>
        </div>
      ) : null}

      <section className="summary" aria-label={t("summary.title")}>
        <div className="summary-bar" role="img" aria-label={barLabel || t("summary.title")}>
          {segments.map((segment) => (
            <span
              key={segment.id}
              className={`summary-seg summary-seg--${segment.id}`}
              style={{ flexGrow: segment.count }}
              title={`${t(segment.label)}: ${formatNumber(segment.count, lang)}`}
            />
          ))}
        </div>
        <div className="stat-grid">
          {summaryItems.map((item) => {
            const isActive = isSummaryActive(item);
            return (
              <button
                type="button"
                key={item.id}
                className={`stat-card stat-card--${item.tone} ${isActive ? "is-active" : ""} ${
                  item.count === 0 ? "is-empty" : ""
                }`}
                aria-pressed={isActive}
                onClick={() => applySummary(item)}
              >
                <span className="stat-icon">{item.icon}</span>
                <div>
                  <strong>{formatNumber(item.count, lang)}</strong>
                  <span>{t(item.label)}</span>
                </div>
              </button>
            );
          })}
        </div>
        <p className="summary-hint">{t("summary.hint")}</p>
      </section>

      <div className="tabs-row">
        <SegmentedControl
          className="scan-tabs"
          items={segmentedOrder(tabItems, lang)}
          value={tab}
          onValueChange={(value) => selectTab(value as Tab)}
          aria-label={t("results.viewTabs")}
        />
        {showFilterBar ? (
          <span className="result-window mono">
            {t("results.showing")} {formatNumber(filtered.length, lang)} {t("results.of")}{" "}
            {formatNumber(results.length, lang)}
          </span>
        ) : tab === "web" ? (
          <span className="result-window mono">
            {t("results.showing")} {formatNumber(filteredWeb.length, lang)} {t("results.of")}{" "}
            {formatNumber(webResults.length, lang)}
          </span>
        ) : null}
      </div>

      {showFilterBar ? (
        <div className="filter-bar">
          <div className="filter-chips-scroll">
            <SegmentedControl
              className="filter-chips"
              items={segmentedOrder(chipItems, lang)}
              value={filter}
              onValueChange={(value) => setFilter(value as Filter)}
              aria-label={t("results.statusFilter")}
              size="sm"
            />
          </div>
          <div className="filter-controls">
            <Select
              className="filter-select filter-select--category"
              items={categoryItems}
              value={category}
              onValueChange={setCategory}
              aria-label={t("filters.category")}
              size="sm"
            />
            <Select
              className="filter-select filter-select--sort"
              items={sortItems}
              value={sort}
              onValueChange={(value) => setSort(value as Sort)}
              aria-label={t("filters.sort")}
              size="sm"
            />
            <SearchField
              className="filter-search-field"
              size="sm"
              value={query}
              onValueChange={setQuery}
              placeholder={t("filters.searchPlaceholder")}
              aria-label={t("filters.searchPlaceholder")}
              dir="auto"
              clearable
            />
            {hasActiveFilters ? (
              <Button size="sm" icon={<RotateCcw />} onClick={resetFilters}>
                {t("filters.clear")}
              </Button>
            ) : null}
          </div>
        </div>
      ) : null}

      {tab === "profiles" ? (
        active && counts.positive === 0 ? (
          <div className="result-grid skeleton-grid">
            {Array.from({ length: 6 }).map((_, index) => (
              <div className="skeleton-card" key={index}>
                <div className="skeleton-line skeleton-line--title" />
                <div className="skeleton-line" />
                <div className="skeleton-line skeleton-line--short" />
                <div className="skeleton-bar" />
              </div>
            ))}
          </div>
        ) : filtered.length ? (
          <>
            <VirtualizedProfileGrid
              results={filtered}
              lang={lang}
              t={t}
              onSelect={onSelect}
              layoutVersion={gridLayoutVersion}
            />
            <p className="result-disclaimer">{t("results.sameUsername")}</p>
          </>
        ) : (
          <EmptyState
            icon={<RadarIcon />}
            title={t("results.empty")}
            description={t("results.emptyDesc")}
            action={
              <div className="empty-actions">
                {counts.positive > 0 ? (
                  <Button onClick={() => setFilter("all")}>{t("filters.all")}</Button>
                ) : null}
                <Button variant="filled" icon={<Plus />} onClick={onNew}>
                  {t("scan.new")}
                </Button>
              </div>
            }
          />
        )
      ) : null}

      {tab === "all" ? (
        <ChecksTable rows={filtered} lang={lang} t={t} onSelect={onSelect} />
      ) : null}

      {tab === "web" ? (
        <div className="web-panel">
          {scan?.search_error ? (
            <div className="warning-banner compact">
              <AlertTriangle size={14} />
              <span>{scan.search_error}</span>
            </div>
          ) : null}
          {webResults.length > 0 ? (
            <div className="filter-bar web-filter-bar">
              <SearchField
                className="web-search-field"
                size="sm"
                value={webQuery}
                onValueChange={setWebQuery}
                placeholder={t("web.filterPlaceholder")}
                aria-label={t("web.filterPlaceholder")}
                dir="auto"
                clearable
              />
              {webQuery.trim() ? (
                <Button size="sm" icon={<RotateCcw />} onClick={() => setWebQuery("")}>
                  {t("web.clearSearch")}
                </Button>
              ) : null}
            </div>
          ) : null}
          {filteredWeb.length ? (
            <div className="web-list">
              {filteredWeb.map((item, index) => (
                <div key={`${item.url}-${index}`} className="web-item">
                  <a
                    className="web-item-link"
                    href={safeHref(item.url)}
                    onClick={(event) => {
                      event.preventDefault();
                      void openExternal(item.url);
                    }}
                  >
                    <span className="web-index mono">{String(index + 1).padStart(2, "0")}</span>
                    <span className="web-copy">
                      <span className="web-title" dir="auto">
                        {item.title || item.domain}
                      </span>
                      <span className="web-snippet" dir="auto">
                        {item.snippet}
                      </span>
                      <span className="web-meta">
                        <span className="mono" dir="ltr">
                          {item.domain}
                        </span>
                        <span>
                          {t("web.engine")}: {item.engine}
                        </span>
                      </span>
                    </span>
                    <ExternalLink size={15} aria-hidden="true" />
                  </a>
                  {item.url ? (
                    <CopyButton
                      compact
                      value={item.url}
                      t={t}
                      labelKey="common.copyLink"
                      className="web-copy-button"
                    />
                  ) : null}
                </div>
              ))}
            </div>
          ) : webResults.length > 0 ? (
            <EmptyState
              icon={<Search size={24} />}
              title={t("web.emptyFiltered")}
              description={t("web.emptyFilteredDesc")}
              action={
                <Button icon={<RotateCcw />} onClick={() => setWebQuery("")}>
                  {t("web.clearSearch")}
                </Button>
              }
            />
          ) : active && status === "searching" ? (
            <div className="searching-state">
              <Spinner label={t("scan.searching")} />
            </div>
          ) : (
            <EmptyState
              icon={<Globe2 size={24} />}
              title={t("web.empty")}
              description={t("web.emptyDesc")}
            />
          )}
        </div>
      ) : null}

      {tab === "graph" ? (
        <GraphView results={results} username={username} lang={lang} t={t} onSelect={onSelect} />
      ) : null}
    </div>
  );
});

function RadarIcon() {
  return <Network size={24} />;
}

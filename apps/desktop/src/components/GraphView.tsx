import { useEffect, useMemo, useRef, useState } from "react";
import { Button, SearchField, SegmentedControl } from "glisse";
import {
  Activity,
  Check,
  Crosshair,
  ExternalLink,
  Search,
  ShieldCheck,
} from "lucide-react";
import type { CSSProperties } from "react";
import type { ScanResult } from "../types";
import type { Lang } from "../i18n";
import { formatDate, formatNumber, segmentedOrder } from "../i18n";
import { categoryColor, compareNames, isPositive, safeHref, STATUS_ORDER } from "../lib/format";
import { openExternal } from "../lib/external";
import { EmptyState, StatusPill } from "./Primitives";
import { CopyButton } from "./CopyButton";
import { Select } from "./Select";

const CENTER = { x: 500, y: 390 };
const MAX_ACCOUNTS = 64;

interface AccountNode {
  result: ScanResult;
  x: number;
  y: number;
  key: string;
  index: number;
}

interface HandleNode {
  key: string;
  label: string;
  x: number;
  y: number;
  accounts: AccountNode[];
}

type SignalFilter = "all" | "strong" | "possible";

function shortLabel(value: string, limit: number): string {
  return value.length > limit ? `${value.slice(0, limit - 1)}…` : value;
}

function accountKey(result: ScanResult): string {
  return `${result.site_id}|${result.variant.normalize("NFKC").toLocaleLowerCase()}`;
}

export function GraphView({
  results,
  username,
  lang,
  t,
  onSelect,
}: {
  results: ScanResult[];
  username: string;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
}) {
  const [query, setQuery] = useState("");
  const [categoryFilter, setCategoryFilter] = useState("all");
  const [signalFilter, setSignalFilter] = useState<SignalFilter>("all");
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);

  const graph = useMemo(() => {
    const ranked = results
      .filter((result) => isPositive(result.status))
      .sort(
        (a, b) =>
          STATUS_ORDER[a.status] - STATUS_ORDER[b.status] ||
          Number(b.exact) - Number(a.exact) ||
          b.confidence - a.confidence ||
          compareNames(a.site_name, b.site_name),
      );
    const unique = new Map<string, ScanResult>();
    for (const result of ranked) {
      const key = accountKey(result);
      if (!unique.has(key)) unique.set(key, result);
    }

    const allAccounts = Array.from(unique.values());
    const visible = allAccounts.slice(0, MAX_ACCOUNTS);
    const grouped = new Map<string, { label: string; results: ScanResult[] }>();
    for (const result of visible) {
      const label = result.variant || username;
      const key = label.normalize("NFKC").toLocaleLowerCase();
      const group = grouped.get(key) ?? { label, results: [] };
      group.results.push(result);
      grouped.set(key, group);
    }

    const groups = Array.from(grouped.entries());
    const handles: HandleNode[] = groups.map(([key, group], groupIndex) => {
      const angle = (groupIndex / Math.max(1, groups.length)) * Math.PI * 2 - Math.PI / 2;
      const accounts = group.results.map((result, index) => {
        const spread = groups.length === 1
          ? Math.PI * 0.9
          : Math.min(0.66, (Math.PI / groups.length) * 0.72);
        const offset = group.results.length === 1
          ? 0
          : ((index / (group.results.length - 1)) * 2 - 1) * spread;
        const accountAngle = angle + offset;
        const radius = 292 + (index % 2) * 18;
        return {
          result,
          key: accountKey(result),
          index,
          x: CENTER.x + Math.cos(accountAngle) * radius,
          y: CENTER.y + Math.sin(accountAngle) * radius,
        };
      });
      return {
        key,
        label: group.label,
        x: CENTER.x + Math.cos(angle) * 137,
        y: CENTER.y + Math.sin(angle) * 137,
        accounts,
      };
    });

    const categories = new Map<string, { label: string; count: number }>();
    for (const result of visible) {
      const current = categories.get(result.category) ?? {
        label: t(`category.${result.category}`, result.category_label),
        count: 0,
      };
      current.count += 1;
      categories.set(result.category, current);
    }
    const averageConfidence = visible.length
      ? Math.round(visible.reduce((sum, item) => sum + item.confidence, 0) / visible.length)
      : 0;

    return {
      handles,
      accounts: handles.flatMap((handle) => handle.accounts),
      categories: Array.from(categories.entries()).sort((a, b) => b[1].count - a[1].count),
      accountCount: unique.size,
      omitted: Math.max(0, unique.size - visible.length),
      verified: visible.filter((result) => result.verified === true).length,
      strongCount: visible.filter((result) => result.status !== "possible").length,
      possibleCount: visible.filter((result) => result.status === "possible").length,
      averageConfidence,
    };
  }, [results, t, username]);

  const filteredAccounts = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    return graph.accounts.filter(({ result }) => {
      if (categoryFilter !== "all" && result.category !== categoryFilter) return false;
      if (signalFilter === "strong" && result.status === "possible") return false;
      if (signalFilter === "possible" && result.status !== "possible") return false;
      return !needle ||
        result.site_name.toLocaleLowerCase().includes(needle) ||
        result.category_label.toLocaleLowerCase().includes(needle) ||
        result.url.toLocaleLowerCase().includes(needle);
    });
  }, [categoryFilter, graph.accounts, query, signalFilter]);

  const selected = filteredAccounts.find((account) => account.key === selectedKey) ?? null;

  useEffect(() => {
    const stage = stageRef.current;
    if (stage) stage.scrollLeft = (stage.scrollWidth - stage.clientWidth) / 2;
  }, [graph.accounts.length]);

  if (!graph.accountCount) {
    return (
      <EmptyState
        icon={<Crosshair size={24} />}
        title={t("graph.empty")}
        description={t("graph.emptyDesc")}
      />
    );
  }

  const showLabels = filteredAccounts.length <= 28;
  const visibleKeys = new Set(filteredAccounts.map((account) => account.key));
  const activeHandles = graph.handles.filter((handle) =>
    handle.accounts.some((account) => visibleKeys.has(account.key)),
  );
  const usernameLabel = shortLabel(username, 18);
  const filterOptions: Array<{ id: SignalFilter; label: string }> = [
    { id: "all", label: t("graph.filterAll") },
    { id: "strong", label: t("graph.filterStrong") },
    { id: "possible", label: t("graph.filterPossible") },
  ];
  const categoryItems = [
    { value: "all", label: t("graph.allCategories") },
    ...graph.categories.map(([id, category]) => ({
      value: id,
      label: `${category.label} · ${category.count}`,
    })),
  ];

  return (
    <section className="graph-wrap" aria-label={t("graph.title")}>
      <header className="graph-head">
        <div className="graph-head-copy">
          <span className="eyebrow"><Crosshair size={13} /> {t("graph.title")}</span>
          <p>{t("graph.note")}</p>
        </div>
        <div className="graph-stats" aria-label={t("graph.overview")}>
          <span className="graph-stat"><b>{formatNumber(graph.accountCount, lang)}</b>{t("graph.accounts")}</span>
          <span className="graph-stat"><b>{formatNumber(graph.verified, lang)}</b>{t("graph.verified")}</span>
          <span className="graph-stat"><b>{formatNumber(graph.averageConfidence, lang)}%</b>{t("graph.avgConfidence")}</span>
        </div>
      </header>

      <div className="graph-controls">
        <SearchField
          className="graph-search-field"
          size="sm"
          value={query}
          onValueChange={setQuery}
          placeholder={t("graph.search")}
          aria-label={t("graph.search")}
          dir="auto"
        />
        <div className="graph-category-field">
          <span className="graph-category-label">{t("graph.category")}</span>
          <Select
            className="graph-category-control"
            size="sm"
            items={categoryItems}
            value={categoryFilter}
            onValueChange={setCategoryFilter}
            aria-label={t("graph.category")}
          />
        </div>
        <SegmentedControl
          className="graph-signal-control"
          items={segmentedOrder(
            filterOptions.map((option) => ({ value: option.id, label: option.label })),
            lang,
          )}
          value={signalFilter}
          onValueChange={(value) => setSignalFilter(value as SignalFilter)}
          aria-label={t("graph.signal")}
          size="sm"
        />
        <span className="graph-result-count">
          {formatNumber(filteredAccounts.length, lang)} / {formatNumber(graph.accounts.length, lang)} {t("graph.visible")}
        </span>
      </div>

      {filteredAccounts.length ? (
        <div className="graph-layout">
          <div className="graph-stage" ref={stageRef}>
            <svg
              viewBox="0 0 1000 780"
              className="graph-svg"
              role="img"
              aria-label={t("graph.title")}
              style={{ direction: "ltr" }}
            >
              <defs>
                <radialGradient id="graph-core-glow" cx="50%" cy="50%" r="50%">
                  <stop offset="0%" stopColor="#b8ff3d" stopOpacity="0.2" />
                  <stop offset="100%" stopColor="#b8ff3d" stopOpacity="0" />
                </radialGradient>
                <linearGradient id="graph-sweep-gradient" x1="0" y1="0" x2="1" y2="0">
                  <stop offset="0%" stopColor="#b8ff3d" stopOpacity="0.055" />
                  <stop offset="100%" stopColor="#b8ff3d" stopOpacity="0" />
                </linearGradient>
                <pattern id="graph-dot-grid" width="22" height="22" patternUnits="userSpaceOnUse">
                  <circle cx="1" cy="1" r="1" fill="#ffffff" opacity="0.045" />
                </pattern>
              </defs>
              <rect width="1000" height="780" fill="url(#graph-dot-grid)" />
              <circle className="graph-orbit graph-orbit--outer" cx={CENTER.x} cy={CENTER.y} r="342" />
              <circle className="graph-orbit graph-orbit--inner" cx={CENTER.x} cy={CENTER.y} r="216" />
              <circle className="graph-orbit graph-orbit--core" cx={CENTER.x} cy={CENTER.y} r="104" />
              <g className="graph-sweep">
                <path d="M500 390 L500 48 A342 342 0 0 1 742 148 Z" fill="url(#graph-sweep-gradient)" />
              </g>
              <text className="graph-ring-label" x="500" y="31" textAnchor="middle">{t("graph.signalField")}</text>
              <path className="graph-crosshair" d="M500 38v14 M500 728v14 M148 390h14 M838 390h14" />

              {activeHandles.map((handle) => (
                <g key={`handle-links-${handle.key}`}>
                  <line
                    className="graph-edge graph-edge--alias"
                    x1={CENTER.x}
                    y1={CENTER.y}
                    x2={handle.x}
                    y2={handle.y}
                  />
                  {handle.accounts.filter((account) => visibleKeys.has(account.key)).map((account) => (
                    <line
                      key={`edge-${account.key}`}
                      className={`graph-edge graph-edge--account ${account.result.status === "possible" ? "is-possible" : ""} ${selectedKey && selectedKey !== account.key ? "is-dimmed" : ""}`}
                      x1={handle.x}
                      y1={handle.y}
                      x2={account.x}
                      y2={account.y}
                      stroke={categoryColor(account.result.category)}
                      strokeOpacity={0.3 + account.result.confidence / 240}
                      strokeWidth={account.result.status === "found" ? 1.8 : 1}
                    />
                  ))}
                  {handle.accounts.filter((account) => visibleKeys.has(account.key)).map((account) => (
                    <line
                      key={`pulse-${account.key}`}
                      className={`graph-edge graph-edge-pulse ${selectedKey && selectedKey !== account.key ? "is-dimmed" : ""}`}
                      x1={handle.x}
                      y1={handle.y}
                      x2={account.x}
                      y2={account.y}
                      stroke={categoryColor(account.result.category)}
                    />
                  ))}
                </g>
              ))}

              <g className="graph-core">
                <circle className="graph-core-halo" cx={CENTER.x} cy={CENTER.y} r="88" fill="url(#graph-core-glow)" />
                <circle className="graph-core-ring" cx={CENTER.x} cy={CENTER.y} r="65" />
                <circle cx={CENTER.x} cy={CENTER.y} r="54" className="graph-core-disc" />
                <text x={CENTER.x} y={CENTER.y - 7} textAnchor="middle" className="graph-core-label">{t("graph.subject")}</text>
                <text
                  x={CENTER.x}
                  y={CENTER.y + 17}
                  textAnchor="middle"
                  className="graph-core-name"
                  style={{ unicodeBidi: "plaintext" }}
                >
                  @{usernameLabel}
                </text>
              </g>

              {activeHandles.map((handle) => (
                <g key={`handle-${handle.key}`} className="graph-handle">
                  <circle cx={handle.x} cy={handle.y} r="22" />
                  <circle className="graph-handle-dot" cx={handle.x} cy={handle.y} r="4" />
                  <text
                    x={handle.x}
                    y={handle.y + 34}
                    textAnchor="middle"
                    className="graph-handle-label"
                    style={{ unicodeBidi: "plaintext" }}
                  >
                    {shortLabel(handle.label, 14)}
                  </text>
                  <text x={handle.x} y={handle.y + 47} textAnchor="middle" className="graph-handle-count">
                    {handle.accounts.filter((account) => visibleKeys.has(account.key)).length} {t("graph.accounts")}
                  </text>
                </g>
              ))}

              {graph.accounts.filter((account) => visibleKeys.has(account.key)).map((account) => {
                const color = categoryColor(account.result.category);
                const onRight = account.x >= CENTER.x;
                const labelX = account.x + (onRight ? 13 : -13);
                const anchor = onRight ? "start" : "end";
                const isSelected = selectedKey === account.key;
                const dimmed = Boolean(selectedKey && !isSelected);
                const nodeStyle: CSSProperties = { animationDelay: `${Math.min(account.index * 14, 600)}ms` };
                return (
                  <g
                    key={account.key}
                    className={`graph-node graph-node--${account.result.status} ${isSelected ? "is-selected" : ""} ${dimmed ? "is-dimmed" : ""}`}
                    onClick={() => setSelectedKey(account.key)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" || event.key === " ") {
                        event.preventDefault();
                        setSelectedKey(account.key);
                      }
                    }}
                    style={nodeStyle}
                    tabIndex={0}
                    role="button"
                    aria-pressed={isSelected}
                    aria-label={`${account.result.site_name}, ${t(`status.${account.result.status}`, account.result.status)}, ${account.result.confidence}%`}
                  >
                    <title>
                      {account.result.site_name} · {account.result.status} · {account.result.confidence}% · {account.result.evidence}
                    </title>
                    <circle className="graph-node-halo" cx={account.x} cy={account.y} r="14" fill={color} />
                    <circle className="graph-node-dot" cx={account.x} cy={account.y} r="5.5" fill={color} />
                    {(showLabels || isSelected) && (
                      <text
                        x={labelX}
                        y={account.y + 3.5}
                        textAnchor={anchor}
                        className="graph-label"
                        fill={color}
                        style={{ unicodeBidi: "plaintext" }}
                      >
                        {shortLabel(account.result.site_name, 20)}
                      </text>
                    )}
                  </g>
                );
              })}
            </svg>
          </div>

          <aside className="graph-inspector" aria-live="polite">
            {selected ? (
              <SelectedAccount
                account={selected}
                lang={lang}
                t={t}
                onOpen={() => onSelect(selected.result)}
              />
            ) : (
              <GraphSummary
                graph={graph}
                lang={lang}
                t={t}
                selectedKey={selectedKey}
                onSelectCategory={(category) => setCategoryFilter(category)}
              />
            )}
          </aside>
        </div>
      ) : (
        <div className="graph-no-matches">
          <Search size={17} />
          <span>{t("graph.noMatches")}</span>
        </div>
      )}

      <footer className="graph-legend">
        <span className="graph-legend-note">{t("graph.legend")}</span>
        <div className="legend-items">
          {graph.categories.slice(0, 6).map(([category, info]) => (
            <span key={category} className="legend-item">
              <span className="legend-dot" style={{ background: categoryColor(category) }} />
              {info.label}
              <small>{info.count}</small>
            </span>
          ))}
          {graph.categories.length > 6 ? (
            <span className="graph-more-categories">
              +{formatNumber(graph.categories.length - 6, lang)} {t("graph.categories")}
            </span>
          ) : null}
        </div>
        {graph.omitted ? (
          <span className="graph-omitted">
            +{formatNumber(graph.omitted, lang)} {t("graph.omitted")}
          </span>
        ) : null}
      </footer>
    </section>
  );
}

function SelectedAccount({
  account,
  lang,
  t,
  onOpen,
}: {
  account: AccountNode;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onOpen: () => void;
}) {
  const { result } = account;
  const category = t(`category.${result.category}`, result.category_label);

  return (
    <div className="graph-selected">
      <div className="graph-inspector-topline">
        <span className="graph-inspector-kicker"><Activity size={13} /> {t("graph.selectedSignal")}</span>
        <StatusPill status={result.status} lang={lang} subtle />
      </div>
      <h2>{result.site_name}</h2>
      <div className="graph-selected-category">
        <span className="legend-dot" style={{ background: categoryColor(result.category) }} />
        {category}
        {result.verified === true ? <span className="graph-verified"><ShieldCheck size={12} /> {t("card.verified")}</span> : null}
        {result.verified !== true ? (
          <span className="graph-unverified">{result.verified === false ? t("card.unverified") : t("graph.notControlVerified")}</span>
        ) : null}
      </div>

      <div className="graph-confidence">
        <div className="graph-confidence-label">
          <span>{t("card.confidence")}</span>
          <strong>{formatNumber(result.confidence, lang)}%</strong>
        </div>
        <div
          className="graph-confidence-track"
          role="meter"
          aria-label={t("card.confidence")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={result.confidence}
        >
          <span style={{ width: `${Math.max(0, Math.min(100, result.confidence))}%` }} />
        </div>
      </div>

      <div className="graph-detail-grid">
        <div><span>{t("detail.http")}</span><b>{result.http_status ?? "—"}</b></div>
        <div><span>{t("detail.reliability")}</span><b>{t(`reliability.${result.reliability}`, result.reliability)}</b></div>
        <div><span>{t("detail.username")}</span><b dir="auto">{result.variant}</b></div>
        <div><span>{t("graph.checked")}</span><b>{formatDate(result.checked_at, lang)}</b></div>
        <div><span>{t("graph.responseTime")}</span><b>{formatNumber(Math.round(result.elapsed_ms), lang)} {t("unit.ms")}</b></div>
      </div>

      <div className="graph-evidence">
        <span>{t("detail.evidence")}</span>
        <p dir="auto">{result.evidence || result.reason || "—"}</p>
      </div>

      <div className="graph-profile-row">
        <a
          className="graph-profile-link"
          href={safeHref(result.url)}
          onClick={(event) => {
            event.preventDefault();
            void openExternal(result.url);
          }}
        >
          <span className="mono" dir="ltr">{result.url.replace(/^https?:\/\//, "")}</span>
          <ExternalLink size={14} />
        </a>
        {result.url ? (
          <CopyButton
            value={result.url}
            t={t}
            labelKey="common.copyLink"
            className="graph-profile-copy"
          />
        ) : null}
      </div>

      <Button
        className="graph-inspect-button"
        variant="filled"
        icon={<ExternalLink />}
        onClick={onOpen}
      >
        {t("graph.openEvidence")}
      </Button>
    </div>
  );
}

function GraphSummary({
  graph,
  lang,
  t,
  selectedKey,
  onSelectCategory,
}: {
  graph: {
    accounts: AccountNode[];
    categories: Array<[string, { label: string; count: number }]>;
    strongCount: number;
    possibleCount: number;
    averageConfidence: number;
    omitted: number;
  };
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  selectedKey: string | null;
  onSelectCategory: (category: string) => void;
}) {
  const distribution = [
    { id: "strong", label: t("graph.strongSignals"), count: graph.strongCount },
    { id: "possible", label: t("graph.possibleSignals"), count: graph.possibleCount },
  ];
  const total = graph.strongCount + graph.possibleCount;

  return (
    <div className="graph-summary">
      <div className="graph-inspector-topline">
        <span className="graph-inspector-kicker"><Activity size={13} /> {t("graph.overview")}</span>
        <span className="graph-live-indicator"><span /> {t("graph.liveMap")}</span>
      </div>
      <p className="graph-summary-intro">
        {selectedKey ? t("graph.selectVisible") : t("graph.selectNode")}
      </p>
      <div className="graph-summary-score">
        <span>{t("graph.avgConfidence")}</span>
        <strong>{formatNumber(graph.averageConfidence, lang)}<small>%</small></strong>
      </div>
      <div className="graph-distribution">
        {distribution.map((item) => (
          <div className="graph-distribution-row" key={item.id}>
            <span>{item.label}</span>
            <b>{formatNumber(item.count, lang)}</b>
            <span className={`graph-distribution-track graph-distribution-track--${item.id}`}>
              <i style={{ width: `${total ? (item.count / total) * 100 : 0}%` }} />
            </span>
          </div>
        ))}
      </div>
      <div className="graph-category-breakdown">
        <span className="graph-breakdown-title">{t("graph.categorySignals")}</span>
        {graph.categories.slice(0, 5).map(([id, category]) => (
          <button type="button" key={id} onClick={() => onSelectCategory(id)}>
            <span className="legend-dot" style={{ background: categoryColor(id) }} />
            <span>{category.label}</span>
            <span className="graph-category-track"><i style={{ width: `${(category.count / Math.max(1, graph.accounts.length)) * 100}%` }} /></span>
            <b>{formatNumber(category.count, lang)}</b>
          </button>
        ))}
      </div>
      <div className="graph-method-note">
        <Check size={13} />
        <span>{t("graph.methodNote")}</span>
      </div>
    </div>
  );
}

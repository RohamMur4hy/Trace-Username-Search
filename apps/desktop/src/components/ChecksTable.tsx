import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { ExternalLink } from "lucide-react";
import type { Lang } from "../i18n";
import type { ScanResult } from "../types";
import { StatusPill } from "./Primitives";

interface ChecksTableProps {
  rows: ScanResult[];
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
}

interface TableLayout {
  rows: ScanResult[];
  lang: Lang;
  nonce: number;
  widths: number[];
  heights: number[];
  offsets: number[];
  totalHeight: number;
  theadHeight: number;
}

interface VisibleRange {
  start: number;
  end: number;
}

const COLUMN_COUNT = 7;
const OVERSCAN_ROWS = 32;
const RANGE_SAFE_ROWS = 3;

function rowKey(result: ScanResult): string {
  return `${result.site_id}-${result.variant}-${result.checked_at}`;
}

function findFirstRowEndingAfter(offsets: number[], value: number, count: number): number {
  let lo = 0;
  let hi = count;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid + 1] <= value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

function findFirstRowStartingAtOrAfter(offsets: number[], value: number, count: number): number {
  let lo = 0;
  let hi = count;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid] < value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

function calculateVisibleRange(wrap: HTMLElement, layout: TableLayout): VisibleRange {
  const count = layout.heights.length;
  if (count === 0) return { start: 0, end: 0 };
  const scrollTop = wrap.scrollTop;
  const visibleTop = Math.max(0, scrollTop);
  const visibleBottom = scrollTop + Math.max(0, wrap.clientHeight - layout.theadHeight);
  let start = findFirstRowEndingAfter(layout.offsets, visibleTop, count);
  let end = findFirstRowStartingAtOrAfter(layout.offsets, visibleBottom, count);
  start = Math.max(0, Math.min(count - 1, start));
  end = Math.max(start + 1, Math.min(count, end));
  return { start, end };
}

function calculateRange(wrap: HTMLElement, layout: TableLayout): VisibleRange {
  const count = layout.heights.length;
  if (count === 0) return { start: 0, end: 0 };
  const visible = calculateVisibleRange(wrap, layout);
  const start = Math.max(0, visible.start - OVERSCAN_ROWS);
  const end = Math.min(count, visible.end + OVERSCAN_ROWS);
  return { start, end };
}

function sameRange(a: VisibleRange, b: VisibleRange): boolean {
  return a.start === b.start && a.end === b.end;
}

// Keep the rendered window stable while scrolling inside its buffer, so a
// continuous scroll does not trigger a React commit on every single frame.
function updateRange(current: VisibleRange, visible: VisibleRange, count: number): VisibleRange {
  if (current.end <= current.start) return calculateBufferedRange(visible, count);
  const outOfRange = visible.start < current.start || visible.end > current.end;
  const nearTop =
    current.start > 0 && visible.start < current.start + RANGE_SAFE_ROWS;
  const nearBottom =
    current.end < count && visible.end > current.end - RANGE_SAFE_ROWS;
  if (!outOfRange && !nearTop && !nearBottom) return current;
  return calculateBufferedRange(visible, count);
}

function calculateBufferedRange(visible: VisibleRange, count: number): VisibleRange {
  const start = Math.max(0, visible.start - OVERSCAN_ROWS);
  const end = Math.min(count, visible.end + OVERSCAN_ROWS);
  return { start, end };
}

export const ChecksTable = memo(function ChecksTable({
  rows,
  lang,
  t,
  onSelect,
}: ChecksTableProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const tableRef = useRef<HTMLTableElement>(null);
  const [layout, setLayout] = useState<TableLayout | null>(null);
  const [measureNonce, setMeasureNonce] = useState(0);
  const [viewportTick, setViewportTick] = useState(0);
  const [range, setRange] = useState<VisibleRange>({ start: 0, end: 0 });
  const pendingFocusRef = useRef<number | null>(null);

  const virtual =
    layout !== null &&
    layout.rows === rows &&
    layout.lang === lang &&
    layout.nonce === measureNonce;

  // Measure the full row set once per data/language/width change. The full
  // table exists only during this layout pass; the browser never paints it.
  useLayoutEffect(() => {
    if (virtual) return;
    const wrap = wrapRef.current;
    const table = tableRef.current;
    if (!wrap || !table) return;
    const headers = Array.from(table.querySelectorAll("thead th"));
    const rowEls = Array.from(table.querySelectorAll("tbody tr[data-checks-row]"));
    if (headers.length !== COLUMN_COUNT || rowEls.length !== rows.length) return;
    const widths = headers.map((header) => header.getBoundingClientRect().width);
    const heights = rowEls.map((row) => row.getBoundingClientRect().height);
    const offsets: number[] = new Array(rows.length + 1);
    offsets[0] = 0;
    for (let index = 0; index < heights.length; index += 1) {
      offsets[index + 1] = offsets[index] + heights[index];
    }
    const thead = table.querySelector("thead");
    const theadHeight = thead ? thead.getBoundingClientRect().height : 0;
    const next: TableLayout = {
      rows,
      lang,
      nonce: measureNonce,
      widths,
      heights,
      offsets,
      totalHeight: offsets[rows.length],
      theadHeight,
    };
    setLayout(next);
    setRange(calculateRange(wrap, next));
  }, [virtual, rows, lang, measureNonce]);

  // Fonts such as Irancell load lazily the first time Persian text is shown.
  // Re-measure once the font faces are ready so the fixed column widths and
  // row heights match the final metrics (and the non-windowed table).
  useEffect(() => {
    if (typeof document === "undefined" || !document.fonts) return;
    const fonts = document.fonts;
    const refresh = () => setMeasureNonce((value) => value + 1);
    fonts.addEventListener("loadingdone", refresh);
    let cancelled = false;
    if (fonts.status === "loading") {
      fonts.ready.then(() => {
        if (!cancelled) refresh();
      });
    }
    return () => {
      cancelled = true;
      fonts.removeEventListener("loadingdone", refresh);
    };
  }, []);

  // Track table-wrap width (re-measure on width changes) and height (update
  // the visible window on height changes).
  useEffect(() => {
    const wrap = wrapRef.current;
    if (!wrap || typeof ResizeObserver === "undefined") return;
    let lastWidth = wrap.clientWidth;
    let lastHeight = wrap.clientHeight;
    const observer = new ResizeObserver(() => {
      const width = wrap.clientWidth;
      const height = wrap.clientHeight;
      if (width !== lastWidth) {
        lastWidth = width;
        setMeasureNonce((value) => value + 1);
      }
      if (height !== lastHeight) {
        lastHeight = height;
        setViewportTick((value) => value + 1);
      }
    });
    observer.observe(wrap);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!virtual || !layout) return;
    const wrap = wrapRef.current;
    if (!wrap) return;
    const visible = calculateVisibleRange(wrap, layout);
    const count = layout.heights.length;
    setRange((current) => {
      const next = updateRange(current, visible, count);
      return sameRange(current, next) ? current : next;
    });
  }, [virtual, layout, viewportTick]);

  useLayoutEffect(() => {
    const index = pendingFocusRef.current;
    if (index === null || !virtual) return;
    const row = tableRef.current?.querySelector<HTMLTableRowElement>(
      `tr[data-checks-index="${index}"]`,
    );
    if (!row) return;
    pendingFocusRef.current = null;
    row.focus();
  }, [virtual, range, layout]);

  const handleScroll = useCallback(() => {
    if (!virtual || !layout) return;
    const wrap = wrapRef.current;
    if (!wrap) return;
    const visible = calculateVisibleRange(wrap, layout);
    const count = layout.heights.length;
    setRange((current) => {
      const next = updateRange(current, visible, count);
      return sameRange(current, next) ? current : next;
    });
  }, [virtual, layout]);

  // Keep sequential Tab navigation working across the window boundary: when
  // focus reaches the last (or first) rendered row, shift the window and hand
  // focus to the adjacent row that is about to be mounted.
  const handleKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key !== "Tab" || event.altKey || event.ctrlKey || event.metaKey) return;
      if (!virtual || !layout) return;
      const target = event.target as HTMLElement | null;
      const rowEl = target?.closest?.("tr[data-checks-index]") as HTMLElement | null;
      if (!rowEl) return;
      const index = Number(rowEl.dataset.checksIndex);
      if (!Number.isFinite(index)) return;
      const count = layout.heights.length;
      let nextIndex: number | null = null;
      if (event.shiftKey) {
        if (index === range.start && range.start > 0) nextIndex = index - 1;
      } else if (index === range.end - 1 && range.end < count) {
        nextIndex = index + 1;
      }
      if (nextIndex === null) return;
      event.preventDefault();
      pendingFocusRef.current = nextIndex;
      setRange({
        start: Math.max(0, nextIndex - OVERSCAN_ROWS),
        end: Math.min(count, nextIndex + 1 + OVERSCAN_ROWS),
      });
    },
    [virtual, layout, range.start, range.end],
  );

  const virtualRows = virtual && layout ? rows.slice(range.start, range.end) : null;
  const topSpacer = virtual && layout && range.start > 0 ? layout.offsets[range.start] : 0;
  const bottomSpacer =
    virtual && layout && range.end < rows.length
      ? layout.totalHeight - layout.offsets[range.end]
      : 0;

  return (
    <div className="table-wrap" ref={wrapRef} onScroll={handleScroll} onKeyDown={handleKeyDown}>
      <table
        ref={tableRef}
        className={`checks-table ${virtual ? "checks-table--windowed" : ""}`}
        aria-rowcount={rows.length > 0 ? rows.length + 1 : 1}
      >
        {virtual && layout ? (
          <colgroup>
            {layout.widths.map((width, index) => (
              <col key={index} style={{ width }} />
            ))}
          </colgroup>
        ) : null}
        <thead>
          <tr aria-rowindex={1}>
            <th>{t("filters.sortName")}</th>
            <th>{t("filters.category")}</th>
            <th>{t("detail.http")}</th>
            <th>{t("detail.username")}</th>
            <th>{t("card.confidence")}</th>
            <th>{t("detail.evidence")}</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {rows.length === 0 ? (
            <tr className="checks-empty">
              <td colSpan={COLUMN_COUNT}>{t("results.empty")}</td>
            </tr>
          ) : virtualRows ? (
            <>
              {topSpacer > 0 ? (
                <tr className="checks-spacer" aria-hidden="true">
                  <td className="checks-spacer-cell" colSpan={COLUMN_COUNT} style={{ height: topSpacer }} />
                </tr>
              ) : null}
              {virtualRows.map((result, offset) => (
                <ChecksRow
                  key={rowKey(result)}
                  result={result}
                  rowIndex={range.start + offset}
                  lang={lang}
                  t={t}
                  onSelect={onSelect}
                />
              ))}
              {bottomSpacer > 0 ? (
                <tr className="checks-spacer" aria-hidden="true">
                  <td className="checks-spacer-cell" colSpan={COLUMN_COUNT} style={{ height: bottomSpacer }} />
                </tr>
              ) : null}
            </>
          ) : (
            rows.map((result, index) => (
              <ChecksRow
                key={rowKey(result)}
                result={result}
                rowIndex={index}
                lang={lang}
                t={t}
                onSelect={onSelect}
              />
            ))
          )}
        </tbody>
      </table>
    </div>
  );
});

const ChecksRow = memo(function ChecksRow({
  result,
  rowIndex,
  lang,
  t,
  onSelect,
}: {
  result: ScanResult;
  rowIndex: number;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
}) {
  const handleKeyDown = (event: KeyboardEvent<HTMLTableRowElement>) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect(result);
    }
  };
  return (
    <tr
      data-checks-row=""
      data-checks-index={rowIndex}
      aria-rowindex={rowIndex + 2}
      tabIndex={0}
      onClick={() => onSelect(result)}
      onKeyDown={handleKeyDown}
    >
      <td>
        <span className={`table-dot status-${result.status.replace("_", "-")}`} />
        {result.site_name}
      </td>
      <td>{t(`category.${result.category}`, result.category_label)}</td>
      <td className="mono">{result.http_status ?? "—"}</td>
      <td className="mono" dir="auto">
        {result.variant}
      </td>
      <td>
        <StatusPill status={result.status} lang={lang} subtle />
      </td>
      <td className="table-evidence">{result.evidence}</td>
      <td>
        <ExternalLink size={13} />
      </td>
    </tr>
  );
});

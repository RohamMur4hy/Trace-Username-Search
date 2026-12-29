import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Button } from "glisse";
import {
  Command,
  History as HistoryIcon,
  Languages,
  Moon,
  Radar as RadarIcon,
  Settings as SettingsIcon,
  Sparkles,
  Sun,
} from "lucide-react";
import { api, type ExportFormat } from "./api";
import { formatNumber, interpolate, translate, type Lang } from "./i18n";
import { errorMessage } from "./lib/format";
import { DEFAULT_SETTINGS, EMPTY_CREDENTIALS, normalizeCredentials } from "./lib/settings";
import type {
  AppInfo,
  AppSettings,
  CatalogData,
  CustomProvidersResponse,
  DashboardStats,
  Health,
  HistoryFilterState,
  Progress,
  ProviderStatus,
  Scan,
  ScanEvent,
  ScanMode,
  ScanResult,
  ScanSummary,
  SearchCredentials,
} from "./types";
import { Landing } from "./components/Landing";
import { ScanView } from "./components/ScanView";
import { HistoryView } from "./components/HistoryView";
import { SettingsView } from "./components/SettingsView";
import { DetailDrawer } from "./components/DetailDrawer";
import { CommandPalette, type PaletteAction } from "./components/CommandPalette";
import { ConfirmDialog } from "./components/ConfirmDialog";

type View = "scan" | "history" | "settings";
type Theme = "dark" | "light";
export type ThemeOrigin = { x: number; y: number };
type PendingDelete = { type: "scan"; id: string } | { type: "all"; count: number };

const LANG_KEY = "trace.lang";
const CONCURRENCY_KEY = "trace.concurrency";
const THEME_KEY = "trace.theme";
const HISTORY_PAGE_SIZE = 50;
const RESULT_FLUSH_MS = 120;
const ACTIVE_SCAN_STATUSES: string[] = ["queued", "running", "searching"];
const EMPTY_HISTORY_FILTERS: HistoryFilterState = {
  query: "",
  status: "",
  mode: "",
  sort: "newest",
};
const EXPORT_FORMATS: ExportFormat[] = ["json", "csv", "html"];

function resultKey(result: ScanResult): string {
  return `${result.site_id}\0${result.variant}\0${result.exact ? "exact" : "variant"}`;
}

function uniqueResults(results: ScanResult[]): ScanResult[] {
  const seen = new Set<string>();
  return results.filter((result) => {
    const key = resultKey(result);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function readView(): View {
  const hash = window.location.hash.replace(/^#/, "");
  if (hash === "history" || hash === "settings") return hash;
  return "scan";
}

function readStoredLang(): Lang {
  try {
    const stored = localStorage.getItem(LANG_KEY);
    if (stored === "fa" || stored === "en") return stored;
  } catch {
    // Ignore storage errors.
  }
  return "fa";
}

function readStoredTheme(): Theme {
  try {
    const stored = localStorage.getItem(THEME_KEY);
    if (stored === "dark" || stored === "light") return stored;
  } catch {
    // Ignore storage errors.
  }
  return "dark";
}

function readStoredConcurrency(): number {
  try {
    const stored = Number(localStorage.getItem(CONCURRENCY_KEY));
    if (Number.isFinite(stored) && stored >= 4 && stored <= 64) return stored;
  } catch {
    // Ignore storage errors.
  }
  return 8;
}

function storeLocal(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Ignore storage errors.
  }
}

function normalizeLang(value: unknown, fallback: Lang): Lang {
  return value === "en" || value === "fa" ? value : fallback;
}

function normalizeTheme(value: unknown, fallback: Theme): Theme {
  return value === "light" || value === "dark" ? value : fallback;
}

export default function App() {
  const [lang, setLangState] = useState<Lang>(readStoredLang);
  const [theme, setThemeState] = useState<Theme>(readStoredTheme);
  const [view, setViewState] = useState<View>(readView);
  const [catalog, setCatalog] = useState<CatalogData | null>(null);
  const [health, setHealth] = useState<Health | null>(null);
  const [username, setUsername] = useState("");
  const [mode, setMode] = useState<ScanMode>("standard");
  const [includeSearch, setIncludeSearch] = useState(true);
  const [concurrency, setConcurrencyState] = useState(readStoredConcurrency);

  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [credentials, setCredentials] = useState<SearchCredentials>(EMPTY_CREDENTIALS);
  const [customProviders, setCustomProviders] = useState<CustomProvidersResponse>({ json: "", count: 0 });
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [dashboard, setDashboard] = useState<DashboardStats | null>(null);

  const [scan, setScan] = useState<Scan | null>(null);
  const [results, setResults] = useState<ScanResult[]>([]);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);

  const [history, setHistory] = useState<ScanSummary[]>([]);
  const [historyTotal, setHistoryTotal] = useState(0);
  const [historyHasAny, setHistoryHasAny] = useState(false);
  const [historyFilters, setHistoryFilters] = useState<HistoryFilterState>(EMPTY_HISTORY_FILTERS);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyLoadingMore, setHistoryLoadingMore] = useState(false);
  const [historyDeletingAll, setHistoryDeletingAll] = useState(false);
  const [historyDeletingId, setHistoryDeletingId] = useState<string | null>(null);
  const [pendingDelete, setPendingDelete] = useState<PendingDelete | null>(null);
  const [selected, setSelected] = useState<ScanResult | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const themeTransitionRef = useRef(false);

  const activeScanIdRef = useRef<string | null>(null);
  const lastEventAtRef = useRef(0);
  const pollTimerRef = useRef<number | null>(null);
  const pollKickRef = useRef<number | null>(null);
  const toastTimer = useRef<number | null>(null);
  const resultKeysRef = useRef(new Set<string>());
  const pendingResultsRef = useRef<ScanResult[]>([]);
  const pendingProgressRef = useRef<Progress | null>(null);
  const resultFlushTimerRef = useRef<number | null>(null);
  const historyFiltersRef = useRef<HistoryFilterState>(historyFilters);
  const historyRequestRef = useRef(0);
  const openRequestRef = useRef(0);
  const mainScrollRef = useRef<HTMLDivElement | null>(null);
  const shellRef = useRef<HTMLDivElement | null>(null);
  const settingsRef = useRef<AppSettings>(settings);
  const settingsHydratedRef = useRef(false);
  const langRef = useRef<Lang>(lang);
  const eventHandlerRef = useRef<(event: ScanEvent) => void>(() => undefined);
  historyFiltersRef.current = historyFilters;
  langRef.current = lang;

  const t = useCallback((key: string, fallback?: string) => translate(lang, key, fallback), [lang]);

  const notify = useCallback((message: string) => {
    setToast(message);
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2600);
  }, []);

  useEffect(
    () => () => {
      if (toastTimer.current) window.clearTimeout(toastTimer.current);
    },
    [],
  );

  const setView = useCallback((next: View) => {
    setViewState(next);
    if (window.location.hash !== `#${next}`) {
      window.history.replaceState(null, "", `#${next}`);
    }
  }, []);

  useEffect(() => {
    const onHashChange = () => setViewState(readView());
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  const applyLang = useCallback((next: Lang) => {
    setLangState(next);
    storeLocal(LANG_KEY, next);
  }, []);

  const applyTheme = useCallback((next: Theme) => {
    setThemeState(next);
    storeLocal(THEME_KEY, next);
  }, []);

  const applyConcurrency = useCallback((value: number) => {
    const clamped = Math.min(64, Math.max(4, Math.round(value)));
    setConcurrencyState(clamped);
    storeLocal(CONCURRENCY_KEY, String(clamped));
  }, []);

  const persistSettings = useCallback(
    async (candidate: AppSettings) => {
      const saved = await api.saveSettings(candidate);
      const next = { ...candidate, ...saved };
      settingsRef.current = next;
      settingsHydratedRef.current = true;
      setSettings(next);
      applyLang(normalizeLang(next.language, langRef.current));
      applyTheme(normalizeTheme(next.theme, "dark"));
      applyConcurrency(next.concurrency);
      setHealth((current) =>
        current ? { ...current, concurrency_default: next.concurrency } : current,
      );
      return next;
    },
    [applyConcurrency, applyLang, applyTheme],
  );

  const setLang = useCallback(
    (next: Lang) => {
      applyLang(next);
      const candidate: AppSettings = { ...settingsRef.current, language: next };
      settingsRef.current = candidate;
      setSettings(candidate);
      void api
        .saveSettings(candidate)
        .then((saved) => {
          const merged = { ...candidate, ...saved };
          settingsRef.current = merged;
          setSettings(merged);
        })
        .catch(() => undefined);
    },
    [applyLang],
  );

  const setTheme = useCallback(
    (next: Theme) => {
      applyTheme(next);
      document.documentElement.dataset.theme = next;
      const candidate: AppSettings = { ...settingsRef.current, theme: next };
      settingsRef.current = candidate;
      setSettings(candidate);
      void api
        .saveSettings(candidate)
        .then((saved) => {
          const merged = { ...candidate, ...saved };
          settingsRef.current = merged;
          setSettings(merged);
        })
        .catch(() => undefined);
    },
    [applyTheme],
  );

  const changeTheme = useCallback(
    (next: Theme, origin?: ThemeOrigin) => {
      if (next === theme || themeTransitionRef.current) return;

      const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      if (reducedMotion || !origin) {
        setTheme(next);
        return;
      }

      const startViewTransition =
        typeof document.startViewTransition === "function"
          ? document.startViewTransition.bind(document)
          : null;

      if (!startViewTransition) {
        setTheme(next);
        return;
      }

      themeTransitionRef.current = true;
      const radius = Math.hypot(
        Math.max(origin.x, window.innerWidth - origin.x),
        Math.max(origin.y, window.innerHeight - origin.y),
      );
      const clipRadius = Math.ceil(radius);
      document.documentElement.style.setProperty("--theme-x", `${origin.x}px`);
      document.documentElement.style.setProperty("--theme-y", `${origin.y}px`);
      document.documentElement.style.setProperty("--theme-radius", `${clipRadius}px`);

      // The engine still has to paint a full off-screen copy of the *new*
      // theme in order to snapshot it for the transition. The liquid-glass
      // surfaces (backdrop-filter + SVG displacement, used on nearly every
      // control in the app) are by far the most expensive thing on the page
      // to repaint, and they're not visible during the single frame they're
      // suppressed for, so we drop them only for the duration of that
      // capture. This is what was causing the multi-second freeze.
      document.documentElement.classList.add("vt-capturing");

      const transition = startViewTransition(() => {
        // React state updates are batched/async by default. Without forcing
        // a synchronous commit here, the browser can capture the "new"
        // snapshot before React has actually painted the new theme, which
        // is what produced the stale/mismatched frame.
        flushSync(() => {
          setTheme(next);
        });
      });

      void transition.ready
        .then(() => {
          document.documentElement.classList.remove("vt-capturing");
          document.documentElement.animate(
            [
              { clipPath: `circle(0px at ${origin.x}px ${origin.y}px)` },
              { clipPath: `circle(${clipRadius}px at ${origin.x}px ${origin.y}px)` },
            ],
            {
              duration: 700,
              easing: "cubic-bezier(0.22, 1, 0.36, 1)",
              pseudoElement: "::view-transition-new(root)",
            },
          );
        })
        .catch(() => {
          document.documentElement.classList.remove("vt-capturing");
        });

      void transition.finished
        .catch(() => undefined)
        .finally(() => {
          document.documentElement.classList.remove("vt-capturing");
          document.documentElement.style.removeProperty("--theme-x");
          document.documentElement.style.removeProperty("--theme-y");
          document.documentElement.style.removeProperty("--theme-radius");
          themeTransitionRef.current = false;
        });
    },
    [setTheme, theme],
  );

  const refreshStats = useCallback(async () => {
    try {
      const stats = await api.dashboardStats();
      setDashboard(stats);
    } catch {
      // Statistics are supplementary; ignore failures.
    }
  }, []);

  useEffect(() => {
    document.documentElement.lang = lang;
    document.documentElement.dir = lang === "fa" ? "rtl" : "ltr";
    document.title = lang === "fa" ? "Trace — اسکنر ردپای یوزرنیم" : "Trace — username footprint scanner";
  }, [lang]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  // Pause decorative CSS animations while the window is hidden/minimized.
  useEffect(() => {
    const syncVisibility = () => {
      document.documentElement.dataset.visibility = document.hidden ? "hidden" : "visible";
    };
    syncVisibility();
    document.addEventListener("visibilitychange", syncVisibility);
    return () => document.removeEventListener("visibilitychange", syncVisibility);
  }, []);

  // Initial catalog/health load.
  useEffect(() => {
    let cancelled = false;
    api
      .catalog()
      .then((data) => {
        if (!cancelled) setCatalog(data);
      })
      .catch(() => undefined);
    api
      .health()
      .then((data) => {
        if (!cancelled) setHealth(data);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  // Bootstrap persisted settings, credentials, custom providers, app info and stats.
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const [settingsResult, credsResult, providersResult, infoResult, statsResult] =
        await Promise.allSettled([
          api.loadSettings(),
          api.loadCredentials(),
          api.getCustomProviders(),
          api.appInfo(),
          api.dashboardStats(),
        ]);
      if (cancelled) return;

      if (settingsResult.status === "fulfilled" && settingsResult.value) {
        const loaded: AppSettings = { ...DEFAULT_SETTINGS, ...settingsResult.value };
        settingsRef.current = loaded;
        settingsHydratedRef.current = true;
        setSettings(loaded);
        applyLang(normalizeLang(loaded.language, langRef.current));
        applyTheme(normalizeTheme(loaded.theme, document.documentElement.dataset.theme === "light" ? "light" : "dark"));
        applyConcurrency(loaded.concurrency);
      } else if (settingsResult.status === "rejected") {
        notify(translate(langRef.current, "settings.bootstrapError"));
      }

      if (credsResult.status === "fulfilled" && credsResult.value) {
        setCredentials(normalizeCredentials(credsResult.value));
      }
      if (providersResult.status === "fulfilled" && providersResult.value) {
        setCustomProviders(providersResult.value);
      }
      if (infoResult.status === "fulfilled" && infoResult.value) {
        setAppInfo(infoResult.value);
      }
      if (statsResult.status === "fulfilled" && statsResult.value) {
        setDashboard(statsResult.value);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [applyConcurrency, applyLang, applyTheme, notify]);

  const resetResultBuffer = useCallback((initialResults: ScanResult[] = []) => {
    if (resultFlushTimerRef.current !== null) {
      window.clearTimeout(resultFlushTimerRef.current);
      resultFlushTimerRef.current = null;
    }
    pendingResultsRef.current = [];
    pendingProgressRef.current = null;
    resultKeysRef.current = new Set(initialResults.map(resultKey));
  }, []);

  const flushResultBuffer = useCallback(() => {
    resultFlushTimerRef.current = null;
    const batch = pendingResultsRef.current;
    pendingResultsRef.current = [];
    const nextProgress = pendingProgressRef.current;
    pendingProgressRef.current = null;
    if (batch.length) setResults((current) => current.concat(batch));
    if (nextProgress) setProgress(nextProgress);
  }, []);

  useEffect(
    () => () => {
      if (resultFlushTimerRef.current !== null) window.clearTimeout(resultFlushTimerRef.current);
    },
    [],
  );

  const stopPolling = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    if (pollKickRef.current !== null) {
      window.clearTimeout(pollKickRef.current);
      pollKickRef.current = null;
    }
  }, []);

  const closeSource = useCallback(() => {
    activeScanIdRef.current = null;
    stopPolling();
  }, [stopPolling]);

  useEffect(
    () => () => {
      activeScanIdRef.current = null;
      stopPolling();
    },
    [stopPolling],
  );

  const fetchHistory = useCallback(async (filters: HistoryFilterState, offset = 0, append = false) => {
    const requestId = ++historyRequestRef.current;
    if (append) {
      setHistoryLoadingMore(true);
    } else {
      setHistoryLoading(true);
      setHistoryLoadingMore(false);
    }
    try {
      const data = await api.listScans({
        query: filters.query,
        status: filters.status || undefined,
        mode: filters.mode || undefined,
        sort: filters.sort,
        limit: HISTORY_PAGE_SIZE,
        offset,
      });
      if (requestId !== historyRequestRef.current) return;
      const next = data.scans ?? [];
      const totalCount = data.total ?? next.length;
      if (append) {
        setHistory((current) => {
          const seen = new Set(current.map((item) => item.id));
          return current.concat(next.filter((item) => !seen.has(item.id)));
        });
      } else {
        setHistory(next);
      }
      setHistoryTotal(totalCount);
      if (totalCount > 0) setHistoryHasAny(true);
      else if (!filters.query.trim() && !filters.status && !filters.mode) setHistoryHasAny(false);
    } catch {
      // History is a convenience; a failure should not break the scan view.
    } finally {
      if (requestId === historyRequestRef.current) {
        if (append) setHistoryLoadingMore(false);
        else setHistoryLoading(false);
      }
    }
  }, []);

  const refreshHistory = useCallback(
    () => fetchHistory(historyFiltersRef.current, 0, false),
    [fetchHistory],
  );

  useEffect(() => {
    if (view !== "history") return;
    const delay = historyFilters.query.trim() ? 250 : 0;
    const timer = window.setTimeout(() => {
      void fetchHistory(historyFiltersRef.current, 0, false);
    }, delay);
    return () => window.clearTimeout(timer);
  }, [view, historyFilters, fetchHistory]);

  useEffect(() => {
    if (view !== "settings") return;
    let cancelled = false;
    api
      .health()
      .then((data) => {
        if (!cancelled) setHealth(data);
      })
      .catch(() => undefined);
    api
      .dashboardStats()
      .then((data) => {
        if (!cancelled) setDashboard(data);
      })
      .catch(() => undefined);
    api
      .appInfo()
      .then((data) => {
        if (!cancelled) setAppInfo(data);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [view]);

  const updateHistoryFilters = useCallback((patch: Partial<HistoryFilterState>) => {
    setHistoryFilters((current) => ({ ...current, ...patch }));
  }, []);

  const loadMoreHistory = useCallback(() => {
    if (historyLoading || historyLoadingMore) return;
    void fetchHistory(historyFiltersRef.current, history.length, true);
  }, [fetchHistory, history.length, historyLoading, historyLoadingMore]);

  useEffect(() => {
    setSelected(null);
  }, [view]);

  const finishScan = useCallback(
    (data: Scan) => {
      const nextResults = uniqueResults(data.results ?? []);
      resetResultBuffer(nextResults);
      setScan({ ...data, results: nextResults });
      setResults(nextResults);
      setProgress(null);
      activeScanIdRef.current = null;
      stopPolling();
      void refreshHistory();
      void refreshStats();
    },
    [refreshHistory, refreshStats, resetResultBuffer, stopPolling],
  );

  const applyResult = useCallback(
    (index: number, replaced: boolean, result: ScanResult) => {
      const key = resultKey(result);
      if (replaced) {
        // Retry passes replace an existing error result in place (or append if missing).
        const pendingIndex = pendingResultsRef.current.findIndex((item) => resultKey(item) === key);
        if (pendingIndex >= 0) {
          pendingResultsRef.current[pendingIndex] = result;
          return;
        }
        setResults((current) => {
          const existingIndex = current.findIndex((item) => resultKey(item) === key);
          if (existingIndex >= 0) {
            const next = current.slice();
            next[existingIndex] = result;
            return next;
          }
          if (index >= 0 && index < current.length) {
            const next = current.slice();
            next[index] = result;
            return next;
          }
          resultKeysRef.current.add(key);
          return current.concat(result);
        });
        return;
      }
      if (resultKeysRef.current.has(key)) return;
      resultKeysRef.current.add(key);
      pendingResultsRef.current.push(result);
      if (resultFlushTimerRef.current === null) {
        resultFlushTimerRef.current = window.setTimeout(flushResultBuffer, RESULT_FLUSH_MS);
      }
    },
    [flushResultBuffer],
  );

  const startPolling = useCallback(
    (scanId: string) => {
      stopPolling();
      let inFlight = false;
      const tick = async () => {
        if (activeScanIdRef.current !== scanId || inFlight) return;
        // Live server events are arriving; no need to poll yet.
        if (lastEventAtRef.current > 0 && Date.now() - lastEventAtRef.current < 6000) return;
        inFlight = true;
        try {
          const data = await api.getScan(scanId);
          if (activeScanIdRef.current !== scanId) return;
          if (ACTIVE_SCAN_STATUSES.includes(data.status)) {
            setScan((current) =>
              current && current.id === data.id
                ? { ...current, ...data, results: current.results }
                : { ...data, results: data.results ?? [] },
            );
            setProgress({
              id: data.id,
              status: data.status,
              total: data.total,
              completed: data.completed,
              found_count: data.found_count,
              possible_count: data.possible_count,
              results_count: data.results?.length ?? 0,
              elapsed_seconds: data.elapsed_seconds,
              deadline_exceeded: data.deadline_exceeded,
            });
          } else {
            finishScan(data);
          }
        } catch {
          // Keep polling; the scan may still be starting.
        } finally {
          inFlight = false;
        }
      };
      pollKickRef.current = window.setTimeout(() => void tick(), 3000);
      pollTimerRef.current = window.setInterval(() => void tick(), 3000);
    },
    [finishScan, stopPolling],
  );

  const connect = useCallback(
    (scanId: string) => {
      activeScanIdRef.current = scanId;
      lastEventAtRef.current = 0;
      startPolling(scanId);
    },
    [startPolling],
  );

  eventHandlerRef.current = (event: ScanEvent) => {
    if (event.scan_id !== activeScanIdRef.current) return;
    lastEventAtRef.current = Date.now();
    if (event.event === "progress") {
      // Coalesce progress updates into the same 100ms batch as results so a
      // fast scan cannot trigger a full React render per probe.
      pendingProgressRef.current = event.data;
      if (resultFlushTimerRef.current === null) {
        resultFlushTimerRef.current = window.setTimeout(flushResultBuffer, RESULT_FLUSH_MS);
      }
      return;
    }
    if (event.event === "result") {
      applyResult(event.index, event.replaced, event.data);
      return;
    }
    if (event.event === "done") {
      finishScan(event.data);
    }
  };

  // Subscribe once to the Rust server's live scan broadcast channel.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    api
      .onScanEvent((event) => eventHandlerRef.current(event))
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const startScan = useCallback(async () => {
    const clean = username.trim().replace(/^@+/, "");
    if (clean.length < 2 || starting) return;
    setStarting(true);
    setStartError(null);
    openRequestRef.current += 1;
    closeSource();
    resetResultBuffer();
    setResults([]);
    setProgress(null);
    setScan(null);
    setSelected(null);
    try {
      const created = await api.createScan({
        username: clean,
        mode,
        include_search: includeSearch,
        concurrency,
      });
      const base: Scan = {
        id: created.id,
        username: created.username,
        mode: created.mode,
        status: created.status,
        created_at: new Date().toISOString(),
        finished_at: null,
        total: created.total,
        completed: 0,
        found_count: 0,
        possible_count: 0,
        elapsed_seconds: 0,
        results: [],
        web_results: [],
        summary: {},
        error: null,
        search_error: null,
      };
      setScan(base);
      setView("scan");
      connect(created.id);
    } catch (error) {
      setStartError(errorMessage(error));
    } finally {
      setStarting(false);
    }
  }, [
    closeSource,
    concurrency,
    connect,
    includeSearch,
    mode,
    resetResultBuffer,
    setView,
    starting,
    username,
  ]);

  const cancelScan = useCallback(async () => {
    if (!scan?.id) return;
    try {
      await api.cancelScan(scan.id);
    } catch (error) {
      notify(errorMessage(error));
    }
  }, [notify, scan?.id]);

  const openScan = useCallback(
    async (id: string) => {
      const requestId = ++openRequestRef.current;
      closeSource();
      try {
        const data = await api.getScan(id);
        if (requestId !== openRequestRef.current) return;
        const nextResults = uniqueResults(data.results ?? []);
        resetResultBuffer(nextResults);
        setScan({ ...data, results: nextResults });
        setResults(nextResults);
        setProgress(null);
        setView("scan");
        if (ACTIVE_SCAN_STATUSES.includes(data.status)) connect(id);
      } catch (error) {
        if (requestId !== openRequestRef.current) return;
        notify(errorMessage(error));
      }
    },
    [closeSource, connect, notify, resetResultBuffer, setView],
  );

  const deleteScan = useCallback(
    async (id: string) => {
      setHistoryDeletingId(id);
      try {
        await api.deleteScan(id);
        notify(t("toast.deleted"));
        setPendingDelete(null);
        if (scan?.id === id) {
          closeSource();
          resetResultBuffer();
          setScan(null);
          setResults([]);
          setProgress(null);
          setSelected(null);
        }
        void refreshHistory();
        void refreshStats();
      } catch (error) {
        setPendingDelete(null);
        notify(errorMessage(error));
      } finally {
        setHistoryDeletingId(null);
      }
    },
    [closeSource, notify, refreshHistory, refreshStats, resetResultBuffer, scan?.id, t],
  );

  const deleteAllScans = useCallback(async () => {
    if ((!historyHasAny && !history.length) || historyDeletingAll) return;
    setHistoryDeletingAll(true);
    try {
      await api.deleteAllScans();
      openRequestRef.current += 1;
      closeSource();
      resetResultBuffer();
      setPendingDelete(null);
      setHistory([]);
      setHistoryTotal(0);
      setHistoryHasAny(false);
      setHistoryFilters(EMPTY_HISTORY_FILTERS);
      setScan(null);
      setResults([]);
      setProgress(null);
      setSelected(null);
      notify(t("toast.deletedAll"));
      void refreshStats();
    } catch (error) {
      setPendingDelete(null);
      notify(errorMessage(error));
    } finally {
      setHistoryDeletingAll(false);
    }
  }, [
    closeSource,
    history.length,
    historyDeletingAll,
    historyHasAny,
    notify,
    refreshStats,
    resetResultBuffer,
    t,
  ]);

  const exportScan = useCallback(
    async (format: ExportFormat) => {
      if (!scan?.id) return;
      try {
        const result = await api.exportScan(scan.id, format);
        if (result.saved && result.path) {
          notify(interpolate(t("toast.exportedTo"), { path: result.path }));
        } else if (result.saved) {
          notify(t("toast.exported"));
        } else {
          notify(t("toast.exportCancelled"));
        }
      } catch (error) {
        notify(errorMessage(error));
      }
    },
    [notify, scan?.id, t],
  );

  const resetScan = useCallback(() => {
    openRequestRef.current += 1;
    closeSource();
    resetResultBuffer();
    setScan(null);
    setResults([]);
    setProgress(null);
    setSelected(null);
    setStartError(null);
    setView("scan");
  }, [closeSource, resetResultBuffer, setView]);

  // Settings, credentials, providers and cache handlers shared with SettingsView.

  const handleSaveSettings = useCallback(
    async (next: AppSettings) => {
      const saved = await persistSettings(next);
      return saved;
    },
    [persistSettings],
  );

  const handleSaveCredentials = useCallback(
    async (input: SearchCredentials) => {
      const clean = normalizeCredentials(input);
      const status: ProviderStatus = await api.saveCredentials(clean);
      setCredentials(clean);
      setHealth((current) => (current ? { ...current, providers: status } : current));
      return status;
    },
    [],
  );

  const handleSaveCustomProviders = useCallback(async (json: string) => {
    const trimmed = json.trim();
    const payload = await api.saveCustomProviders(trimmed);
    setCatalog(payload);
    try {
      const info = await api.getCustomProviders();
      setCustomProviders(info);
    } catch {
      // Keep the catalog payload even if the count cannot be refreshed.
    }
    try {
      const nextHealth = await api.health();
      setHealth(nextHealth);
    } catch {
      // Health is supplementary.
    }
    return payload;
  }, []);

  const handlePruneCache = useCallback(async () => {
    const response = await api.pruneCache();
    await refreshStats();
    return response.deleted;
  }, [refreshStats]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  const paletteActions: PaletteAction[] = useMemo(
    () => [
      {
        id: "new-scan",
        label: t("command.newScan"),
        icon: "plus",
        hint: "N",
        run: resetScan,
      },
      {
        id: "history",
        label: t("command.history"),
        icon: "history",
        hint: "H",
        run: () => setView("history"),
      },
      {
        id: "settings",
        label: t("command.settings"),
        icon: "settings",
        hint: "S",
        run: () => setView("settings"),
      },
      ...(view === "scan" && scan?.id
        ? EXPORT_FORMATS.map((format) => ({
            id: `export-${format}`,
            label: t(`command.export${format === "json" ? "Json" : format === "csv" ? "Csv" : "Html"}`),
            icon: format as "json" | "csv" | "html",
            run: () => void exportScan(format),
          }))
        : []),
      {
        id: "toggle-lang",
        label: t("command.toggleLang"),
        icon: "lang",
        hint: lang === "fa" ? "EN" : "FA",
        run: () => setLang(lang === "fa" ? "en" : "fa"),
      },
    ],
    [exportScan, lang, resetScan, scan?.id, setLang, setView, t, view],
  );

  const closeDetail = useCallback(() => setSelected(null), []);
  const handlePaletteClose = useCallback(() => setPaletteOpen(false), []);
  const handleStart = useCallback(() => {
    void startScan();
  }, [startScan]);
  const handleCancel = useCallback(() => {
    void cancelScan();
  }, [cancelScan]);
  const handleExport = useCallback(
    (format: ExportFormat) => {
      void exportScan(format);
    },
    [exportScan],
  );
  const handleOpenScan = useCallback(
    (id: string) => {
      void openScan(id);
    },
    [openScan],
  );
  const handleDeleteScan = useCallback((id: string) => {
    setPendingDelete({ type: "scan", id });
  }, []);
  const handleDeleteAllRequest = useCallback(() => {
    setPendingDelete({ type: "all", count: historyTotal });
  }, [historyTotal]);
  const handleRefreshHistory = useCallback(() => {
    void refreshHistory();
  }, [refreshHistory]);
  const handleConfirmDelete = useCallback(() => {
    if (pendingDelete?.type === "all") void deleteAllScans();
    else if (pendingDelete?.type === "scan") void deleteScan(pendingDelete.id);
  }, [deleteAllScans, deleteScan, pendingDelete]);
  const handleConfirmClose = useCallback(() => {
    if (!historyDeletingAll && !historyDeletingId) setPendingDelete(null);
  }, [historyDeletingAll, historyDeletingId]);

  const active = scan ? ACTIVE_SCAN_STATUSES.includes(scan.status) : false;
  const showLanding = view === "scan" && !scan;

  // The app frame owns vertical scrolling (the header never scrolls), so a
  // route or scan change starts at the top of the content viewport.
  useEffect(() => {
    const node = mainScrollRef.current;
    if (node) node.scrollTop = 0;
  }, [view, scan?.id]);

  // Freeze purely decorative/continuous animations only while any surface is
  // actively scrolling (main viewport, checks table, or modal lists); they
  // resume from the same phase shortly after scrolling stops. A single
  // passive capture listener toggles one class on the shell, keeping scroll
  // frames off continuous SVG/transform repaint paths without changing the
  // resting design.
  useEffect(() => {
    const shell = shellRef.current;
    if (!shell) return;
    let idleTimer = 0;
    let scrolling = false;
    const onScroll = () => {
      if (!scrolling) {
        scrolling = true;
        shell.classList.add("is-scrolling");
      }
      window.clearTimeout(idleTimer);
      idleTimer = window.setTimeout(() => {
        scrolling = false;
        shell.classList.remove("is-scrolling");
      }, 180);
    };
    document.addEventListener("scroll", onScroll, { passive: true, capture: true });
    return () => {
      document.removeEventListener("scroll", onScroll, true);
      window.clearTimeout(idleTimer);
      shell.classList.remove("is-scrolling");
    };
  }, []);

  return (
    <div className="app-shell" ref={shellRef}>
      <div className="ambient ambient--one" aria-hidden="true" />
      <div className="ambient ambient--two" aria-hidden="true" />
      <div className="grid-overlay" aria-hidden="true" data-glisse-backdrop="" />

      <header className="app-header">
        <button type="button" className="brand" onClick={resetScan} aria-label="Trace">
          <span className="brand-mark">
            <RadarIcon size={17} />
          </span>
          <span className="brand-copy">
            <strong>TRACE</strong>
            <small>{t("brand.tagline")}</small>
          </span>
        </button>

        <nav className="app-nav" aria-label="Primary">
          <Button
            size="sm"
            tint={view === "scan" ? "var(--accent)" : undefined}
            icon={<Sparkles />}
            onClick={() => setView("scan")}
          >
            {t("nav.scan")}
          </Button>
          <Button
            size="sm"
            tint={view === "history" ? "var(--accent)" : undefined}
            icon={<HistoryIcon />}
            onClick={() => setView("history")}
          >
            {t("nav.history")}
          </Button>
          <Button
            size="sm"
            tint={view === "settings" ? "var(--accent)" : undefined}
            icon={<SettingsIcon />}
            onClick={() => setView("settings")}
          >
            {t("nav.settings")}
          </Button>
        </nav>

        <div className="header-actions">
          {active ? (
            <span className="header-live">
              <span className="status-dot is-live" />
              {formatNumber(progress?.completed ?? scan?.completed ?? 0, lang)}
            </span>
          ) : null}
          <Button
            size="sm"
            className="command-trigger"
            onClick={() => setPaletteOpen(true)}
            aria-label={t("command.title")}
            icon={<Command />}
          >
            <kbd>Ctrl K</kbd>
          </Button>
          <Button
            size="sm"
            className="header-icon-button"
            onClick={(event) => {
              const rect = event.currentTarget.getBoundingClientRect();
              changeTheme(theme === "dark" ? "light" : "dark", {
                x: rect.left + rect.width / 2,
                y: rect.top + rect.height / 2,
              });
            }}
            aria-label={t(theme === "dark" ? "theme.switchToLight" : "theme.switchToDark")}
            title={t(theme === "dark" ? "theme.switchToLight" : "theme.switchToDark")}
            icon={theme === "dark" ? <Sun /> : <Moon />}
          />
          <Button
            size="sm"
            className="header-lang-button"
            onClick={() => setLang(lang === "fa" ? "en" : "fa")}
            aria-label={t("settings.language")}
            icon={<Languages />}
          >
            <span>{lang === "fa" ? "EN" : "FA"}</span>
          </Button>
        </div>
      </header>

      <div
        className="app-scroll"
        ref={mainScrollRef}
        tabIndex={0}
        role="region"
        aria-label={t("app.mainContent")}
      >
        <main className="app-main">
        {view === "scan" && showLanding ? (
          <Landing
            lang={lang}
            t={t}
            catalog={catalog}
            username={username}
            setUsername={setUsername}
            mode={mode}
            setMode={setMode}
            includeSearch={includeSearch}
            setIncludeSearch={setIncludeSearch}
            onStart={handleStart}
            busy={starting}
            error={startError}
            searchConfigured={health ? health.providers.configured : null}
          />
        ) : null}

        {view === "scan" && !showLanding ? (
          <ScanView
            scan={scan}
            results={results}
            progress={progress}
            lang={lang}
            t={t}
            onSelect={setSelected}
            onCancel={handleCancel}
            onNew={resetScan}
            onExport={handleExport}
          />
        ) : null}

        {view === "history" ? (
          <HistoryView
            scans={history}
            total={historyTotal}
            loading={historyLoading}
            loadingMore={historyLoadingMore}
            hasAny={historyHasAny}
            filters={historyFilters}
            onFiltersChange={updateHistoryFilters}
            lang={lang}
            t={t}
            onOpen={handleOpenScan}
            onDelete={handleDeleteScan}
            onDeleteAll={handleDeleteAllRequest}
            deletingAll={historyDeletingAll}
            onRefresh={handleRefreshHistory}
            onLoadMore={loadMoreHistory}
            onNew={resetScan}
          />
        ) : null}

        {view === "settings" ? (
          <SettingsView
            lang={lang}
            t={t}
            health={health}
            settings={settings}
            theme={theme}
            credentials={credentials}
            customProviders={customProviders}
            appInfo={appInfo}
            dashboard={dashboard}
            setLang={setLang}
            setTheme={changeTheme}
            onSaveSettings={handleSaveSettings}
            onSaveCredentials={handleSaveCredentials}
            onSaveCustomProviders={handleSaveCustomProviders}
            onPruneCache={handlePruneCache}
            onRefreshStats={refreshStats}
            onToast={notify}
          />
        ) : null}
      </main>
      </div>

      <DetailDrawer result={selected} lang={lang} t={t} onClose={closeDetail} />

      <CommandPalette
        open={paletteOpen}
        onClose={handlePaletteClose}
        actions={paletteActions}
        lang={lang}
        t={t}
      />

      <ConfirmDialog
        open={pendingDelete !== null}
        title={t(pendingDelete?.type === "all" ? "history.confirmDeleteAllTitle" : "history.confirmDeleteTitle")}
        description={
          pendingDelete?.type === "all"
            ? interpolate(t("history.confirmDeleteAllDesc"), { count: formatNumber(pendingDelete.count, lang) })
            : t("history.confirmDeleteDesc")
        }
        confirmLabel={t("history.confirmDeleteAction")}
        busyLabel={t("history.deleting")}
        cancelLabel={t("history.cancelDelete")}
        busy={
          pendingDelete?.type === "all"
            ? historyDeletingAll
            : pendingDelete?.type === "scan" && historyDeletingId === pendingDelete.id
        }
        lang={lang}
        onConfirm={handleConfirmDelete}
        onClose={handleConfirmClose}
      />

      <div className={`toast ${toast ? "is-visible" : ""}`} role="status" aria-live="polite">
        {toast}
      </div>
    </div>
  );
}

import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button, Input, SegmentedControl, Slider, Stepper } from "glisse";
import {
  Activity,
  ArrowUpRight,
  Braces,
  Cpu,
  Database,
  Globe2,
  HardDrive,
  HelpCircle,
  Info,
  KeyRound,
  Moon,
  RefreshCw,
  Save,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  Trash2,
} from "lucide-react";
import type { Lang } from "../i18n";
import { formatNumber, interpolate, segmentedOrder } from "../i18n";
import type {
  AppInfo,
  AppSettings,
  CustomProvidersResponse,
  DashboardStats,
  Health,
  SearchCredentials,
} from "../types";
import { errorMessage, formatBytes } from "../lib/format";
import { openExternal } from "../lib/external";
import { EMPTY_CREDENTIALS, DEFAULT_SETTINGS, normalizeCredentials } from "../lib/settings";
import { CopyButton } from "./CopyButton";

type Theme = "dark" | "light";
type SettingsCategory = "general" | "scanning" | "data" | "about";

type DefaultsDraft = {
  concurrency: number;
  request_timeout_seconds: number;
  scan_deadline_seconds: number;
  max_search_queries: number;
};

function defaultsFromSettings(settings: AppSettings): DefaultsDraft {
  return {
    concurrency: settings.concurrency,
    request_timeout_seconds: settings.request_timeout_seconds,
    scan_deadline_seconds: settings.scan_deadline_seconds,
    max_search_queries: settings.max_search_queries,
  };
}

function NumericField({
  label,
  value,
  display,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  value: number;
  display: ReactNode;
  min: number;
  max: number;
  step: number;
  onChange: (value: number) => void;
}) {
  return (
    <div className="settings-field">
      <div className="settings-field-head">
        <span className="settings-field-label">{label}</span>
        <span className="settings-field-value mono">{display}</span>
      </div>
      <div className="settings-slider-row">
        <Slider
          className="settings-slider"
          min={min}
          max={max}
          step={step}
          value={value}
          onValueChange={onChange}
          aria-label={label}
        />
        <Stepper
          size="sm"
          value={value}
          min={min}
          max={max}
          step={step}
          onValueChange={onChange}
          aria-label={label}
        />
      </div>
    </div>
  );
}

export function SettingsView({
  lang,
  t,
  health,
  settings,
  theme,
  credentials,
  customProviders,
  appInfo,
  dashboard,
  setLang,
  setTheme,
  onSaveSettings,
  onSaveCredentials,
  onSaveCustomProviders,
  onPruneCache,
  onRefreshStats,
  onToast,
}: {
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  health: Health | null;
  settings: AppSettings;
  theme: Theme;
  credentials: SearchCredentials;
  customProviders: CustomProvidersResponse;
  appInfo: AppInfo | null;
  dashboard: DashboardStats | null;
  setLang: (lang: Lang) => void;
  setTheme: (theme: Theme, origin?: { x: number; y: number }) => void;
  onSaveSettings: (next: AppSettings) => Promise<AppSettings>;
  onSaveCredentials: (input: SearchCredentials) => Promise<unknown>;
  onSaveCustomProviders: (json: string) => Promise<unknown>;
  onPruneCache: () => Promise<number>;
  onRefreshStats: () => Promise<void>;
  onToast: (message: string) => void;
}) {
  const [draft, setDraft] = useState<DefaultsDraft>(() => defaultsFromSettings(settings));
  const [credDraft, setCredDraft] = useState<SearchCredentials>(() =>
    normalizeCredentials(credentials),
  );
  const [providersDraft, setProvidersDraft] = useState(customProviders.json);
  const [savingDefaults, setSavingDefaults] = useState(false);
  const [savingCreds, setSavingCreds] = useState(false);
  const [clearingCreds, setClearingCreds] = useState(false);
  const [savingProviders, setSavingProviders] = useState(false);
  const [clearingProviders, setClearingProviders] = useState(false);
  const [loadingStats, setLoadingStats] = useState(false);
  const [pruning, setPruning] = useState(false);
  const [category, setCategory] = useState<SettingsCategory>("general");

  const panelsRef = useRef<HTMLDivElement>(null);
  const previousCategoryRef = useRef<SettingsCategory>("general");

  useEffect(() => {
    setDraft({
      concurrency: settings.concurrency,
      request_timeout_seconds: settings.request_timeout_seconds,
      scan_deadline_seconds: settings.scan_deadline_seconds,
      max_search_queries: settings.max_search_queries,
    });
  }, [
    settings.concurrency,
    settings.request_timeout_seconds,
    settings.scan_deadline_seconds,
    settings.max_search_queries,
  ]);

  useEffect(() => {
    setCredDraft(normalizeCredentials(credentials));
  }, [credentials]);

  useEffect(() => {
    setProvidersDraft(customProviders.json);
  }, [customProviders.json]);

  // Keep the new section in view when switching categories from further down
  // the page without moving the page when the user is already at the top.
  useEffect(() => {
    if (previousCategoryRef.current === category) return;
    previousCategoryRef.current = category;
    const panel = panelsRef.current;
    const scroller = panel?.closest(".app-scroll");
    if (!panel || !scroller || scroller.scrollTop <= 8) return;
    const top =
      panel.getBoundingClientRect().top -
      scroller.getBoundingClientRect().top +
      scroller.scrollTop -
      20;
    scroller.scrollTo({ top: Math.max(0, top), behavior: "auto" });
  }, [category]);

  const setDraftNumber = (key: keyof DefaultsDraft, value: number, min: number, max: number) => {
    if (!Number.isFinite(value)) return;
    const next = Math.min(max, Math.max(min, Math.round(value)));
    setDraft((current) => ({ ...current, [key]: next }));
  };

  const saveDefaults = async () => {
    if (savingDefaults) return;
    setSavingDefaults(true);
    try {
      await onSaveSettings({
        ...DEFAULT_SETTINGS,
        ...settings,
        ...draft,
        language: lang,
        theme,
      });
      onToast(t("settings.saved"));
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setSavingDefaults(false);
    }
  };

  const saveCredentials = async () => {
    if (savingCreds) return;
    setSavingCreds(true);
    try {
      const clean = normalizeCredentials(credDraft);
      await onSaveCredentials(clean);
      setCredDraft(clean);
      onToast(t("settings.credentialsSaved"));
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setSavingCreds(false);
    }
  };

  const clearCredentials = async () => {
    if (clearingCreds) return;
    setClearingCreds(true);
    try {
      await onSaveCredentials({ ...EMPTY_CREDENTIALS });
      setCredDraft({ ...EMPTY_CREDENTIALS });
      onToast(t("settings.credentialsCleared"));
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setClearingCreds(false);
    }
  };

  const applyProviders = async () => {
    if (savingProviders) return;
    setSavingProviders(true);
    try {
      const trimmed = providersDraft.trim();
      await onSaveCustomProviders(trimmed);
      if (!trimmed) setProvidersDraft("");
      onToast(t(trimmed ? "settings.providersSaved" : "settings.providersCleared"));
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setSavingProviders(false);
    }
  };

  const clearProviders = async () => {
    if (clearingProviders) return;
    setClearingProviders(true);
    try {
      await onSaveCustomProviders("");
      setProvidersDraft("");
      onToast(t("settings.providersCleared"));
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setClearingProviders(false);
    }
  };

  const refreshStats = async () => {
    if (loadingStats) return;
    setLoadingStats(true);
    try {
      await onRefreshStats();
    } finally {
      setLoadingStats(false);
    }
  };

  const pruneCache = async () => {
    if (pruning) return;
    setPruning(true);
    try {
      const deleted = await onPruneCache();
      onToast(
        interpolate(t("settings.cachePruned"), { count: formatNumber(deleted, lang) }),
      );
    } catch (error) {
      onToast(errorMessage(error));
    } finally {
      setPruning(false);
    }
  };

  const inputValue = (key: keyof SearchCredentials) => credDraft[key] ?? "";
  const setCredentialField = (key: keyof SearchCredentials, value: string) => {
    setCredDraft((current) => ({ ...current, [key]: value }));
  };
  const hasCredDraft = Object.values(credDraft).some((value) => value.trim() !== "");
  const configured = Boolean(health?.providers.configured);
  const migration = appInfo?.migration;

  const languageItems = [
    {
      value: "fa",
      label: (
        <span className="settings-seg-label">
          <strong>فارسی</strong>
        </span>
      ),
    },
    {
      value: "en",
      label: (
        <span className="settings-seg-label">
          <strong>English</strong>
        </span>
      ),
    },
  ];

  const themeItems = [
    {
      value: "dark",
      label: (
        <span className="settings-seg-label settings-seg-label--row">
          <Moon size={14} />
          <span>{t("theme.dark")}</span>
        </span>
      ),
    },
    {
      value: "light",
      label: (
        <span className="settings-seg-label settings-seg-label--row">
          <Sun size={14} />
          <span>{t("theme.light")}</span>
        </span>
      ),
    },
  ];
  const orderedThemeItems = segmentedOrder(themeItems, lang);

  const statItems = dashboard
    ? [
        {
          label: t("settings.cacheEntries"),
          value: formatNumber(dashboard.cache_entries, lang),
        },
        {
          label: t("settings.totalScans"),
          value: formatNumber(dashboard.total_scans, lang),
        },
        {
          label: t("settings.dbSize"),
          value: formatBytes(dashboard.db_bytes),
        },
        {
          label: t("settings.sitesChecked"),
          value: formatNumber(dashboard.sites_checked, lang),
        },
      ]
    : [];

  const pathItems = appInfo
    ? [
        { label: t("settings.dbPath"), value: appInfo.db_path },
        { label: t("settings.secretsPath"), value: appInfo.secrets_path },
        { label: t("settings.providersPath"), value: appInfo.custom_providers_path },
      ]
    : [];

  const categories: Array<{
    id: SettingsCategory;
    icon: ReactNode;
    label: string;
    description: string;
  }> = [
    {
      id: "general",
      icon: <SlidersHorizontal size={16} />,
      label: t("settings.catGeneral"),
      description: t("settings.catGeneralDesc"),
    },
    {
      id: "scanning",
      icon: <Cpu size={16} />,
      label: t("settings.catScanning"),
      description: t("settings.catScanningDesc"),
    },
    {
      id: "data",
      icon: <Database size={16} />,
      label: t("settings.catData"),
      description: t("settings.catDataDesc"),
    },
    {
      id: "about",
      icon: <Info size={16} />,
      label: t("settings.catAbout"),
      description: t("settings.catAboutDesc"),
    },
  ];

  const activeCategory = categories.find((item) => item.id === category) ?? categories[0];

  return (
    <div className="page-view settings-view">
      <header className="page-header settings-page-head">
        <div>
          <h1>{t("settings.title")}</h1>
          <p>{t("settings.subtitle")}</p>
        </div>
      </header>

      <div className="settings-layout">
        <nav className="settings-nav" aria-label={t("settings.navLabel")}>
          {categories.map((item) => {
            const active = item.id === category;
            return (
              <button
                key={item.id}
                type="button"
                className={`settings-nav-item ${active ? "is-active" : ""}`}
                aria-current={active ? "page" : undefined}
                onClick={() => setCategory(item.id)}
              >
                <span className="settings-nav-icon">{item.icon}</span>
                <span className="settings-nav-copy">
                  <strong>{item.label}</strong>
                  <small>{item.description}</small>
                </span>
              </button>
            );
          })}
        </nav>

        <div className="settings-panels" ref={panelsRef}>
          <section
            className="settings-panel"
            aria-label={activeCategory.label}
            key={category}
          >
            <header className="settings-panel-head">
              <h2>{activeCategory.label}</h2>
              <p>{activeCategory.description}</p>
            </header>

            {category === "general" ? (
              <div className="settings-group">
                <div className="settings-row">
                  <div className="settings-row-copy">
                    <h3>{t("settings.language")}</h3>
                    <p>{t("settings.languageDesc")}</p>
                  </div>
                  <div className="settings-row-control">
                    <SegmentedControl
                      className="settings-lang-seg"
                      items={segmentedOrder(languageItems, lang)}
                      value={lang}
                      onValueChange={(value) => setLang(value as Lang)}
                      aria-label={t("settings.language")}
                    />
                  </div>
                </div>

                <div className="settings-row">
                  <div className="settings-row-copy">
                    <h3>{t("settings.theme")}</h3>
                    <p>{t("settings.themeDesc")}</p>
                  </div>
                  <div
                    className="settings-row-control"
                    onClickCapture={(event) => {
                      const button = (event.target as HTMLElement).closest<HTMLButtonElement>("button.lg-tab");
                      if (!button) return;
                      const control = button.closest(".settings-theme-seg");
                      const buttons = control
                        ? Array.from(control.querySelectorAll<HTMLButtonElement>("button.lg-tab"))
                        : [];
                      const index = buttons.indexOf(button);
                      const next = orderedThemeItems[index]?.value;
                      if (next !== "dark" && next !== "light") return;
                      const rect = button.getBoundingClientRect();
                      setTheme(next, {
                        x: rect.left + rect.width / 2,
                        y: rect.top + rect.height / 2,
                      });
                    }}
                  >
                    <SegmentedControl
                      className="settings-theme-seg"
                      items={orderedThemeItems}
                      value={theme}
                      aria-label={t("settings.theme")}
                    />
                  </div>
                </div>
              </div>
            ) : null}

            {category === "scanning" ? (
              <>
                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <Cpu size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.defaults")}</h3>
                      <p>{t("settings.defaultsDesc")}</p>
                    </div>
                  </div>
                  <div className="settings-form-grid">
                    <NumericField
                      label={t("settings.concurrency")}
                      value={draft.concurrency}
                      display={formatNumber(draft.concurrency, lang)}
                      min={4}
                      max={64}
                      step={2}
                      onChange={(value) => setDraftNumber("concurrency", value, 4, 64)}
                    />
                    <NumericField
                      label={t("settings.requestTimeout")}
                      value={draft.request_timeout_seconds}
                      display={`${formatNumber(draft.request_timeout_seconds, lang)}s`}
                      min={2}
                      max={60}
                      step={1}
                      onChange={(value) =>
                        setDraftNumber("request_timeout_seconds", value, 2, 60)
                      }
                    />
                    <NumericField
                      label={t("settings.scanDeadline")}
                      value={draft.scan_deadline_seconds}
                      display={`${formatNumber(draft.scan_deadline_seconds, lang)}s`}
                      min={10}
                      max={1800}
                      step={10}
                      onChange={(value) =>
                        setDraftNumber("scan_deadline_seconds", value, 10, 1800)
                      }
                    />
                    <NumericField
                      label={t("settings.maxSearchQueries")}
                      value={draft.max_search_queries}
                      display={formatNumber(draft.max_search_queries, lang)}
                      min={1}
                      max={10}
                      step={1}
                      onChange={(value) =>
                        setDraftNumber("max_search_queries", value, 1, 10)
                      }
                    />
                  </div>
                  <div className="settings-actions">
                    <Button
                      variant="filled"
                      size="md"
                      icon={<Save />}
                      loading={savingDefaults}
                      onClick={() => void saveDefaults()}
                    >
                      {t("settings.saveDefaults")}
                    </Button>
                    <span className="settings-action-note">{t("settings.defaultsNote")}</span>
                  </div>
                </section>

                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <KeyRound size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.credentials")}</h3>
                      <p>{t("settings.credentialsDesc")}</p>
                    </div>
                    <span className="settings-badge">
                      <ShieldCheck size={12} />
                      {t("settings.encrypted")}
                    </span>
                  </div>
                  <div className="settings-form-grid settings-form-grid--credentials">
                    <label className="settings-field">
                      <span className="settings-field-label">{t("settings.braveKey")}</span>
                      <Input
                        className="settings-input"
                        size="md"
                        type="password"
                        value={inputValue("brave_api_key")}
                        onValueChange={(value) => setCredentialField("brave_api_key", value)}
                        autoComplete="off"
                        spellCheck={false}
                        dir="ltr"
                      />
                    </label>
                    <label className="settings-field">
                      <span className="settings-field-label">{t("settings.serperKey")}</span>
                      <Input
                        className="settings-input"
                        size="md"
                        type="password"
                        value={inputValue("serper_api_key")}
                        onValueChange={(value) => setCredentialField("serper_api_key", value)}
                        autoComplete="off"
                        spellCheck={false}
                        dir="ltr"
                      />
                    </label>
                    <label className="settings-field">
                      <span className="settings-field-label">{t("settings.tavilyKey")}</span>
                      <Input
                        className="settings-input"
                        size="md"
                        type="password"
                        value={inputValue("tavily_api_key")}
                        onValueChange={(value) => setCredentialField("tavily_api_key", value)}
                        autoComplete="off"
                        spellCheck={false}
                        dir="ltr"
                      />
                    </label>
                    <label className="settings-field">
                      <span className="settings-field-label">{t("settings.searxngUrl")}</span>
                      <Input
                        className="settings-input"
                        size="md"
                        type="text"
                        value={inputValue("searxng_url")}
                        onValueChange={(value) => setCredentialField("searxng_url", value)}
                        placeholder="https://searx.example.org"
                        autoComplete="off"
                        spellCheck={false}
                        dir="ltr"
                      />
                    </label>
                  </div>
                  <div className="settings-actions">
                    <Button
                      variant="filled"
                      size="md"
                      icon={<Save />}
                      loading={savingCreds}
                      disabled={savingCreds || clearingCreds}
                      onClick={() => void saveCredentials()}
                    >
                      {t("settings.saveCredentials")}
                    </Button>
                    <Button
                      destructive
                      size="md"
                      icon={<Trash2 />}
                      loading={clearingCreds}
                      disabled={clearingCreds || savingCreds || (!configured && !hasCredDraft)}
                      onClick={() => void clearCredentials()}
                    >
                      {t("settings.clearCredentials")}
                    </Button>
                  </div>
                </section>

                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <Braces size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.customProviders")}</h3>
                      <p>{t("settings.customProvidersDesc")}</p>
                    </div>
                    <span className="settings-badge">
                      {interpolate(t("settings.customCount"), {
                        count: formatNumber(customProviders.count, lang),
                      })}
                    </span>
                  </div>
                  <textarea
                    className="settings-textarea"
                    value={providersDraft}
                    onChange={(event) => setProvidersDraft(event.target.value)}
                    placeholder={t("settings.customPlaceholder")}
                    aria-label={t("settings.customProviders")}
                    spellCheck={false}
                    dir="ltr"
                    rows={7}
                  />
                  <div className="settings-actions">
                    <Button
                      variant="filled"
                      size="md"
                      icon={<Save />}
                      loading={savingProviders}
                      disabled={savingProviders || clearingProviders}
                      onClick={() => void applyProviders()}
                    >
                      {t("settings.saveProviders")}
                    </Button>
                    <Button
                      destructive
                      size="md"
                      icon={<Trash2 />}
                      loading={clearingProviders}
                      disabled={
                        clearingProviders ||
                        savingProviders ||
                        (!customProviders.count && !providersDraft.trim())
                      }
                      onClick={() => void clearProviders()}
                    >
                      {t("settings.clearProviders")}
                    </Button>
                  </div>
                </section>
              </>
            ) : null}

            {category === "data" ? (
              <>
                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <Activity size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.status")}</h3>
                      <p>{t("settings.statusDesc")}</p>
                    </div>
                  </div>
                  {health ? (
                    <div className="settings-status">
                      <div className="provider-row">
                        <span className="provider-name">
                          <Globe2 size={13} />
                          {t("settings.searchProvider")}
                        </span>
                        <span
                          className={`provider-state ${configured ? "is-ready" : "is-fallback"}`}
                        >
                          {configured ? t("settings.configured") : t("settings.notConfigured")}
                        </span>
                      </div>
                      <div className="settings-meta-list">
                        <div className="settings-meta">
                          <span>{t("settings.primaryEngine")}</span>
                          <b className="mono" dir="ltr">
                            {health.providers.primary && health.providers.primary !== "none"
                              ? health.providers.primary
                              : "—"}
                          </b>
                        </div>
                        {health.providers.last_error ? (
                          <div className="settings-meta">
                            <span>{t("settings.lastSearchError")}</span>
                            <b dir="auto">{health.providers.last_error}</b>
                          </div>
                        ) : null}
                        <div className="settings-meta">
                          <span>{t("settings.activeScans")}</span>
                          <b>{formatNumber(health.active_scans, lang)}</b>
                        </div>
                      </div>
                      <div className="catalog-stats">
                        <div>
                          <strong>{formatNumber(health.catalog.total, lang)}</strong>
                          <span>{t("settings.sitesShort")}</span>
                        </div>
                        <div>
                          <strong>{formatNumber(health.catalog.priority, lang)}</strong>
                          <span>{t("settings.priorityShort")}</span>
                        </div>
                        <div>
                          <strong className="mono" dir="ltr">
                            {health.version}
                          </strong>
                          <span>{t("settings.version")}</span>
                        </div>
                      </div>
                    </div>
                  ) : (
                    <p className="settings-hint">{t("settings.statusUnavailable")}</p>
                  )}
                </section>

                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <HardDrive size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.storage")}</h3>
                      <p>{t("settings.storageDesc")}</p>
                    </div>
                  </div>

                  {pathItems.length ? (
                    <dl className="settings-paths">
                      {pathItems.map((item) => (
                        <div key={item.label}>
                          <dt>{item.label}</dt>
                          <dd className="mono settings-path-dd" dir="ltr">
                            <span className="settings-path-value">{item.value}</span>
                            {item.value ? (
                              <CopyButton
                                compact
                                value={item.value}
                                t={t}
                                labelKey="common.copyPath"
                                className="settings-path-copy"
                              />
                            ) : null}
                          </dd>
                        </div>
                      ))}
                    </dl>
                  ) : null}

                  {migration?.migrated ? (
                    <div className="settings-migration">
                      <div className="settings-migration-head">
                        <Database size={14} />
                        <strong>{t("settings.migration")}</strong>
                      </div>
                      <p>
                        {interpolate(t("settings.migrationText"), {
                          source: formatNumber(migration.source_scans, lang),
                          migrated: formatNumber(migration.migrated_scans, lang),
                          backup: migration.backup_path ?? "—",
                        })}
                      </p>
                    </div>
                  ) : null}

                  {dashboard ? (
                    <div className="settings-stats-grid">
                      {statItems.map((item) => (
                        <div key={item.label}>
                          <strong className="mono" dir="ltr">
                            {item.value}
                          </strong>
                          <span>{item.label}</span>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="settings-hint">{t("settings.statsUnavailable")}</p>
                  )}

                  <div className="settings-actions">
                    <Button
                      size="md"
                      icon={<RefreshCw />}
                      loading={loadingStats}
                      disabled={loadingStats}
                      onClick={() => void refreshStats()}
                    >
                      {t("settings.refreshStats")}
                    </Button>
                    <Button
                      size="md"
                      icon={<Trash2 />}
                      loading={pruning}
                      disabled={pruning || (dashboard !== null && dashboard.cache_entries === 0)}
                      onClick={() => void pruneCache()}
                    >
                      {t("settings.pruneCache")}
                    </Button>
                  </div>
                </section>
              </>
            ) : null}

            {category === "about" ? (
              <>
                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <HelpCircle size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.guide")}</h3>
                      <p>{t("settings.guideDesc")}</p>
                    </div>
                  </div>
                  <ol className="settings-guide-list">
                    <li>{t("settings.guideStep1")}</li>
                    <li>{t("settings.guideStep2")}</li>
                    <li>{t("settings.guideStep3")}</li>
                  </ol>
                  <div className="search-alternative">
                    <strong>{t("settings.searchAlternative")}</strong>
                    <p>{t("settings.searchAlternativeDesc")}</p>
                    <Button
                      size="sm"
                      icon={<ArrowUpRight />}
                      onClick={() => void openExternal("https://docs.searxng.org/")}
                    >
                      {t("settings.searchAlternativeLink")}
                    </Button>
                  </div>
                </section>

                <section className="settings-group">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <Info size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.about")}</h3>
                      <p>{t("settings.aboutText")}</p>
                    </div>
                  </div>
                  <p className="settings-body">{t("settings.dataText")}</p>
                  <div className="settings-actions">
                    <Button
                      size="sm"
                      icon={<ArrowUpRight />}
                      onClick={() =>
                        void openExternal("https://github.com/WebBreacher/WhatsMyName")
                      }
                    >
                      WhatsMyName (CC BY-SA 4.0)
                    </Button>
                  </div>
                </section>

                <section className="settings-group settings-group--warn">
                  <div className="settings-group-head">
                    <span className="settings-group-icon">
                      <ShieldAlert size={16} />
                    </span>
                    <div className="settings-group-heading">
                      <h3>{t("settings.disclaimer")}</h3>
                      <p>{t("settings.disclaimerText")}</p>
                    </div>
                  </div>
                  <div className="ethics-row">
                    <span>
                      <ShieldCheck size={13} /> {t("settings.publicData")}
                    </span>
                    <span>
                      <ShieldCheck size={13} /> {t("settings.noLogin")}
                    </span>
                    <span>
                      <ShieldCheck size={13} /> {t("settings.noCaptcha")}
                    </span>
                  </div>
                </section>
              </>
            ) : null}
          </section>
        </div>
      </div>
    </div>
  );
}

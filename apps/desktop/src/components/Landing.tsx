import { motion } from "framer-motion";
import { Button, Input } from "glisse";
import {
  ArrowLeft,
  ArrowRight,
  Database,
  Info,
  Layers,
  Radar as RadarIcon,
  ScanLine,
  Zap,
} from "lucide-react";
import type { CatalogData, ScanMode } from "../types";
import type { Lang } from "../i18n";
import { formatNumber } from "../i18n";
import { Radar } from "./Radar";
import { Toggle } from "./Primitives";

interface LandingProps {
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  catalog: CatalogData | null;
  username: string;
  setUsername: (value: string) => void;
  mode: ScanMode;
  setMode: (mode: ScanMode) => void;
  includeSearch: boolean;
  setIncludeSearch: (value: boolean) => void;
  onStart: () => void;
  busy: boolean;
  error: string | null;
  searchConfigured?: boolean | null;
}

const modeIcons = {
  quick: Zap,
  standard: ScanLine,
  deep: RadarIcon,
};

export function Landing({
  lang,
  t,
  catalog,
  username,
  setUsername,
  mode,
  setMode,
  includeSearch,
  setIncludeSearch,
  onStart,
  busy,
  error,
  searchConfigured = null,
}: LandingProps) {
  const total = catalog?.stats.total ?? 0;
  const priority = catalog?.stats.priority ?? 0;
  const categories = catalog?.stats.categories ?? 0;
  const cleanUsername = username.trim().replace(/^@+/, "");
  const modeOptions: Array<{ id: ScanMode; title: string; desc: string }> = [
    { id: "quick", title: t("modes.quick.title"), desc: t("modes.quick.desc") },
    { id: "standard", title: t("modes.standard.title"), desc: t("modes.standard.desc") },
    { id: "deep", title: t("modes.deep.title"), desc: t("modes.deep.desc") },
  ];

  return (
    <div className="landing">
      <section className="hero">
        <motion.div
          className="hero-copy"
          initial={{ opacity: 0, y: 18 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.6, ease: [0.22, 1, 0.36, 1] }}
          style={{ willChange: "transform, opacity" }}
        >
          <h1>
            {t("hero.titleA")} <span className="accent">{t("hero.titleAccent")}</span>
          </h1>
          <p className="hero-subtitle">{t("hero.subtitle")}</p>

          <form
            className={`search-shell ${busy ? "is-busy" : ""}`}
            onSubmit={(event) => {
              event.preventDefault();
              onStart();
            }}
          >
            <label htmlFor="username" className="sr-only">
              {t("hero.inputLabel")}
            </label>
            <div className="search-field-row">
              <Input
                id="username"
                className="search-input"
                size="lg"
                icon={
                  <span className="search-at" aria-hidden="true">
                    <bdi dir="ltr">@</bdi>
                  </span>
                }
                value={username}
                onValueChange={setUsername}
                placeholder={t("hero.placeholder")}
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                maxLength={64}
                dir={lang === "fa" ? "ltr" : "auto"}
              />
              <Button
                className="search-submit"
                type="submit"
                size="lg"
                variant="filled"
                loading={busy}
                icon={lang === "fa" ? <ArrowLeft /> : <ArrowRight />}
                disabled={busy || cleanUsername.length < 2}
              >
                {busy ? t("hero.scanning") : t("hero.start")}
              </Button>
            </div>
            {error ? <div className="inline-error">{error}</div> : null}
          </form>

          <div className="mode-section">
            <div className="section-heading-row">
              <span className="section-label">{t("modes.title")}</span>
            </div>
            <div className="mode-grid">
              {modeOptions.map((option) => {
                const Icon = modeIcons[option.id];
                return (
                  <button
                    key={option.id}
                    type="button"
                    className={`mode-card mode-card--${option.id} ${mode === option.id ? "is-selected" : ""}`}
                    aria-pressed={mode === option.id}
                    onClick={() => setMode(option.id)}
                  >
                    <span className="mode-icon">
                      <Icon size={17} />
                    </span>
                    <span className="mode-copy">
                      <strong>{option.title}</strong>
                      <small>{option.desc}</small>
                    </span>
                    <span className="mode-check" aria-hidden="true" />
                  </button>
                );
              })}
              <Toggle
                checked={includeSearch}
                onChange={setIncludeSearch}
                label={t("options.search.title")}
                description={t("options.search.desc")}
              />
            </div>
            {includeSearch && searchConfigured === false ? (
              <p className="inline-note" role="status">
                <Info size={14} />
                <span>{t("options.search.notConfigured")}</span>
              </p>
            ) : null}
          </div>
        </motion.div>

        <motion.div
          className="hero-visual"
          initial={{ opacity: 0, scale: 0.94 }}
          animate={{ opacity: 1, scale: 1 }}
          transition={{ duration: 0.8, delay: 0.12, ease: [0.22, 1, 0.36, 1] }}
          style={{ willChange: "transform, opacity" }}
        >
          <div className="visual-frame">
            <div className="visual-topline">
              <span>
                <span className={`status-dot ${busy ? "is-live" : "is-idle"}`} />
                {busy ? t("visual.scanning") : t("visual.ready")}
              </span>
            </div>
            <Radar active={busy} />
          </div>
        </motion.div>
      </section>

      <section className="stat-strip">
        <div className="stat-cell">
          <Database size={17} />
          <strong>{catalog ? formatNumber(total, lang) : "—"}</strong>
          <span>{t("stats.sites")}</span>
        </div>
        <div className="stat-cell">
          <RadarIcon size={17} />
          <strong>{catalog ? formatNumber(priority, lang) : "—"}</strong>
          <span>{t("stats.priority")}</span>
        </div>
        <div className="stat-cell">
          <Layers size={17} />
          <strong>{catalog ? formatNumber(categories, lang) : "—"}</strong>
          <span>{t("stats.categories")}</span>
        </div>
      </section>
    </div>
  );
}

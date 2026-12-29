import { memo } from "react";
import { ArrowUpRight, BadgeCheck, Clock3, ShieldAlert, ShieldCheck } from "lucide-react";
import type { ScanResult } from "../types";
import type { Lang } from "../i18n";
import { displayDomain } from "../lib/format";
import { ConfidenceBar, SiteAvatar, StatusPill } from "./Primitives";
import { CopyButton } from "./CopyButton";

export const ResultCard = memo(function ResultCard({
  result,
  lang,
  t,
  onSelect,
}: {
  result: ScanResult;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onSelect: (result: ScanResult) => void;
}) {
  const titleIsSite = !result.title || result.title.toLowerCase() === result.site_name.toLowerCase();
  return (
    <article
      className={`result-card status-border-${result.status.replace("_", "-")}`}
      onClick={() => onSelect(result)}
      tabIndex={0}
      role="button"
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onSelect(result);
        }
      }}
    >
      <div className="result-card-head">
        <SiteAvatar name={result.site_name} avatar={result.avatar} category={result.category} />
        <div className="result-identity">
          <div className="result-name-row">
            <h3 dir="auto">{result.site_name}</h3>
            {result.experimental ? <span className="mini-badge">{t("card.beta")}</span> : null}
          </div>
          <span className="result-category">{t(`category.${result.category}`, result.category_label)}</span>
        </div>
        <span className="result-open" aria-hidden="true">
          <ArrowUpRight size={16} />
        </span>
      </div>

      <div className="result-title-row">
        <StatusPill status={result.status} lang={lang} />
        <div className="result-domain-group">
          <span className="result-domain mono" dir="ltr">
            {displayDomain(result.url)}
          </span>
          {result.url ? (
            <CopyButton
              compact
              value={result.url}
              t={t}
              labelKey="common.copyLink"
              className="result-copy"
            />
          ) : null}
        </div>
      </div>

      {!titleIsSite ? <p className="result-title" dir="auto">{result.title}</p> : null}
      {result.description ? <p className="result-description" dir="auto">{result.description}</p> : null}

      <ConfidenceBar value={result.confidence} status={result.status} />

      <div className="result-card-foot">
        <span className={`signal-label ${result.exact ? "is-exact" : "is-variant"}`}>
          {result.exact ? t("card.exact") : `${t("card.variant")} · ${result.variant}`}
        </span>
        <span className="result-flags">
          {result.verified === true ? (
            <span className="flag flag--ok" title={t("card.verified")}>
              <ShieldCheck size={13} />
              {t("card.verified")}
            </span>
          ) : result.verified === false ? (
            <span className="flag flag--warn" title={t("card.unverified")}>
              <ShieldAlert size={13} />
              {t("card.unverified")}
            </span>
          ) : null}
          {result.cached ? (
            <span className="flag flag--muted" title={t("card.cached")}>
              <Clock3 size={12} />
              {t("card.cached")}
            </span>
          ) : null}
          {result.confidence >= 95 ? (
            <span className="flag flag--ok" title={t("card.highConfidence")}>
              <BadgeCheck size={13} />
            </span>
          ) : null}
        </span>
      </div>
    </article>
  );
});

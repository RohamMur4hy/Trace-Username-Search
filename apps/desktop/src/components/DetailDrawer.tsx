import { AnimatePresence, motion } from "framer-motion";
import { Button } from "glisse";
import { useEffect, useRef } from "react";
import { ExternalLink, ShieldAlert, ShieldCheck, ShieldQuestion, X } from "lucide-react";
import type { ScanResult } from "../types";
import type { Lang } from "../i18n";
import { formatDate, formatNumber } from "../i18n";
import { openExternal } from "../lib/external";
import { safeHref } from "../lib/format";
import { ConfidenceBar, SiteAvatar, StatusPill } from "./Primitives";
import { CopyButton } from "./CopyButton";

export function DetailDrawer({
  result,
  lang,
  t,
  onClose,
}: {
  result: ScanResult | null;
  lang: Lang;
  t: (key: string, fallback?: string) => string;
  onClose: () => void;
}) {
  const drawerRef = useRef<HTMLElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (!result) return;
    const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const frame = window.requestAnimationFrame(() => drawerRef.current?.focus());
    const handler = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
        return;
      }
      if (event.key !== "Tab") return;
      const drawer = drawerRef.current;
      if (!drawer) return;
      const focusable = Array.from(
        drawer.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), [tabindex]:not([tabindex="-1"])'),
      ).filter((element) => element.offsetParent !== null);
      if (!focusable.length) {
        event.preventDefault();
        drawer.focus();
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const current = document.activeElement;
      if (event.shiftKey && (current === first || current === drawer || !drawer.contains(current))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (current === last || !drawer.contains(current))) {
        event.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", handler);
    return () => {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("keydown", handler);
      if (previousFocus && previousFocus.isConnected) previousFocus.focus();
    };
  }, [result]);

  return (
    <AnimatePresence>
      {result ? (
        <>
          <motion.div
            className="drawer-backdrop"
            data-glisse-backdrop=""
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            style={{ willChange: "opacity" }}
            onClick={onClose}
          />
          <motion.aside
            ref={drawerRef}
            className="detail-drawer"
            tabIndex={-1}
            initial={{ x: lang === "fa" ? "-100%" : "100%" }}
            animate={{ x: 0 }}
            exit={{ x: lang === "fa" ? "-100%" : "100%" }}
            transition={{ type: "spring", stiffness: 320, damping: 34 }}
            style={{ willChange: "transform, opacity" }}
            role="dialog"
            aria-modal="true"
            aria-label={result.site_name}
          >
            <header className="drawer-head">
              <div className="drawer-identity">
                <SiteAvatar
                  name={result.site_name}
                  avatar={result.avatar}
                  category={result.category}
                  size={52}
                />
                <div>
                  <div className="drawer-title-row">
                    <h2 dir="auto">{result.site_name}</h2>
                    {result.experimental ? <span className="mini-badge">{t("card.beta")}</span> : null}
                  </div>
                  <span className="drawer-category">
                    {t(`category.${result.category}`, result.category_label)}
                  </span>
                </div>
              </div>
              <Button
                variant="glass"
                className="drawer-close"
                onClick={onClose}
                aria-label={t("detail.close")}
                title={t("detail.close")}
                icon={<X />}
              />
            </header>

            <div className="drawer-status-row">
              <StatusPill status={result.status} lang={lang} />
              <span className="drawer-http mono">HTTP {result.http_status ?? "—"}</span>
            </div>

            <div className="drawer-confidence">
              <div className="drawer-confidence-head">
                <span>{t("card.confidence")}</span>
                <b className="mono">{result.confidence}%</b>
              </div>
              <ConfidenceBar value={result.confidence} status={result.status} />
            </div>

            {result.title && result.title.toLowerCase() !== result.site_name.toLowerCase() ? (
              <p className="drawer-result-title" dir="auto">{result.title}</p>
            ) : null}
            {result.description ? <p className="drawer-description" dir="auto">{result.description}</p> : null}

            <div className="drawer-section">
              <span className="section-label">{t("detail.evidence")}</span>
              <div className="evidence-box">
                <span className={`evidence-dot status-${result.status.replace("_", "-")}`} />
                <p dir="auto">{result.evidence || "—"}</p>
              </div>
            </div>

            <div className="drawer-section">
              <span className="section-label">{t("detail.metadata")}</span>
              <dl className="meta-list">
                <div>
                  <dt>{t("detail.username")}</dt>
                  <dd className="mono" dir="auto">{result.variant}</dd>
                </div>
                <div>
                  <dt>{t("detail.reliability")}</dt>
                  <dd dir="auto">{t(`reliability.${result.reliability}`, result.reliability)}</dd>
                </div>
                <div>
                  <dt>{t("detail.responseTime")}</dt>
                  <dd className="mono">
                    {formatNumber(Math.round(result.elapsed_ms), lang)} {t("unit.ms")}
                  </dd>
                </div>
                <div>
                  <dt>{t("detail.checked")}</dt>
                  <dd>{formatDate(result.checked_at, lang)}</dd>
                </div>
                <div>
                  <dt>{t("detail.protection")}</dt>
                  <dd dir="auto">{result.protection.length ? result.protection.join(", ") : "—"}</dd>
                </div>
                <div className="meta-full">
                  <dt>URL</dt>
                  <dd className="mono meta-value-row" dir="ltr">
                    <a
                      className="meta-value-text"
                      href={safeHref(result.url)}
                      onClick={(event) => {
                        event.preventDefault();
                        void openExternal(result.url);
                      }}
                    >
                      {result.url}
                    </a>
                    {result.url ? (
                      <CopyButton
                        compact
                        value={result.url}
                        t={t}
                        labelKey="common.copyLink"
                        className="meta-copy"
                      />
                    ) : null}
                  </dd>
                </div>
                {result.final_url && result.final_url !== result.probe_url ? (
                  <div className="meta-full">
                    <dt>{t("detail.finalUrl")}</dt>
                    <dd className="mono meta-value-row" dir="ltr">
                      <span className="meta-value-text">{result.final_url}</span>
                      {result.final_url !== result.url ? (
                        <CopyButton
                          compact
                          value={result.final_url}
                          t={t}
                          labelKey="common.copyLink"
                          className="meta-copy"
                        />
                      ) : null}
                    </dd>
                  </div>
                ) : null}
              </dl>
            </div>

            <div className="drawer-flags">
              {result.verified === true ? (
                <span className="flag flag--ok"><ShieldCheck size={13} /> {t("card.verified")}</span>
              ) : result.verified === false ? (
                <span className="flag flag--warn"><ShieldAlert size={13} /> {t("card.unverified")}</span>
              ) : (
                <span className="flag flag--muted"><ShieldQuestion size={13} /> {t("card.baselineUnavailable")}</span>
              )}
              <span className={`flag ${result.exact ? "flag--ok" : "flag--muted"}`}>
                {result.exact ? t("card.exact") : `${t("card.variant")}: ${result.variant}`}
              </span>
            </div>

            <footer className="drawer-foot">
              <Button
                variant="filled"
                icon={<ExternalLink />}
                onClick={() => void openExternal(result.url)}
              >
                {t("detail.openProfile")}
              </Button>
            </footer>
          </motion.aside>
        </>
      ) : null}
    </AnimatePresence>
  );
}

import type { CSSProperties, ReactNode } from "react";
import { Spinner as GlassSpinner, Switch } from "glisse";
import { AlertTriangle, CheckCircle2, CircleHelp, LoaderCircle, XCircle } from "lucide-react";
import { categoryColor, initials, statusClass } from "../lib/format";
import type { ResultStatus } from "../types";
import type { Lang } from "../i18n";
import { translate } from "../i18n";

export function StatusPill({
  status,
  lang,
  subtle = false,
}: {
  status: ResultStatus;
  lang: Lang;
  subtle?: boolean;
}) {
  const label = translate(lang, `status.${status}`, status);
  const Icon =
    status === "found" || status === "likely"
      ? CheckCircle2
      : status === "possible"
        ? CircleHelp
        : status === "blocked"
          ? AlertTriangle
          : status === "error"
            ? XCircle
            : CircleHelp;
  return (
    <span className={`status-pill ${statusClass(status)} ${subtle ? "is-subtle" : ""}`}>
      <Icon size={12} strokeWidth={2.5} />
      {label}
    </span>
  );
}

export function ScanStatusPill({
  status,
  lang,
  subtle = false,
}: {
  status: string;
  lang: Lang;
  subtle?: boolean;
}) {
  const tone =
    status === "done"
      ? "found"
      : status === "error"
        ? "error"
        : status === "running" || status === "queued" || status === "searching"
          ? "running"
          : status === "cancelled" || status === "interrupted"
            ? "idle"
            : "possible";
  const Icon =
    tone === "found"
      ? CheckCircle2
      : tone === "error"
        ? XCircle
        : tone === "running"
          ? LoaderCircle
          : tone === "idle"
            ? AlertTriangle
            : CircleHelp;
  return (
    <span className={`status-pill status-${tone} ${subtle ? "is-subtle" : ""}`}>
      <Icon size={12} strokeWidth={2.5} className={tone === "running" ? "spin" : undefined} />
      {translate(lang, `scan.${status}`, status)}
    </span>
  );
}

export function ConfidenceBar({ value, status }: { value: number; status: ResultStatus }) {
  return (
    <div className={`confidence ${statusClass(status)}`}>
      <div className="confidence-track">
        <span style={{ width: `${Math.max(2, Math.min(100, value))}%` }} />
      </div>
      <span className="confidence-value">{value}%</span>
    </div>
  );
}

export function SiteAvatar({
  name,
  avatar,
  category,
  size = 44,
}: {
  name: string;
  avatar?: string;
  category: string;
  size?: number;
}) {
  const color = categoryColor(category);
  return (
    <span
      className="site-avatar"
      style={{ width: size, height: size, borderColor: `${color}55`, background: `${color}12`, color }}
    >
      <span>{initials(name)}</span>
      {avatar ? (
        <img
          src={avatar}
          alt=""
          loading="lazy"
          onError={(event) => {
            event.currentTarget.style.display = "none";
          }}
        />
      ) : null}
    </span>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
}) {
  return (
    <label className={`toggle-row ${checked ? "is-on" : ""}`}>
      <span className="toggle-copy">
        <strong>{label}</strong>
        {description ? <small>{description}</small> : null}
      </span>
      <Switch
        checked={checked}
        onCheckedChange={onChange}
        disabled={disabled}
        aria-label={label}
      />
    </label>
  );
}

export function Spinner({ label }: { label?: string }) {
  return (
    <span className="spinner-wrap">
      <GlassSpinner size="md" aria-label={label || "Loading"} />
      {label ? <span>{label}</span> : null}
    </span>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon?: ReactNode;
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="empty-state">
      <span className="empty-icon">{icon || <CircleHelp size={24} />}</span>
      <h3>{title}</h3>
      {description ? <p>{description}</p> : null}
      {action}
    </div>
  );
}

export function ProgressRing({
  value,
  label,
  size = 96,
}: {
  value: number;
  label?: string;
  size?: number;
}) {
  const pct = Math.max(0, Math.min(100, value));
  return (
    <span
      className="progress-ring"
      style={{ "--ring-value": `${pct}%`, width: size, height: size } as CSSProperties}
      aria-label={`${Math.round(pct)}%`}
    >
      <span className="progress-ring-inner">
        <strong>{Math.round(pct)}%</strong>
        {label ? <small>{label}</small> : null}
      </span>
    </span>
  );
}

export function SectionLabel({ children }: { children: ReactNode }) {
  return <span className="section-label">{children}</span>;
}

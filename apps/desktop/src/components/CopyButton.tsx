import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent,
} from "react";
import { createPortal } from "react-dom";
import { Check, Copy, CopyX } from "lucide-react";
import { copyTextExact } from "../lib/clipboard";

type CopyState = "idle" | "copied" | "error";

export interface CopyButtonProps {
  /** Exact text written to the clipboard; never trimmed or reformatted. */
  value: string;
  t: (key: string, fallback?: string) => string;
  /** i18n key for the idle label; defaults to a generic "Copy". */
  labelKey?: string;
  className?: string;
  compact?: boolean;
}

function CopyTooltip({
  anchor,
  text,
  state,
}: {
  anchor: HTMLElement;
  text: string;
  state: CopyState;
}) {
  const tipRef = useRef<HTMLDivElement>(null);
  const [style, setStyle] = useState<CSSProperties>({
    left: 0,
    top: 0,
    visibility: "hidden",
  });

  useLayoutEffect(() => {
    const place = () => {
      const tip = tipRef.current;
      if (!tip) return;
      const rect = anchor.getBoundingClientRect();
      const width = tip.offsetWidth;
      const height = tip.offsetHeight;
      const margin = 8;
      const gap = 7;
      const center = rect.left + rect.width / 2;
      const left = Math.min(
        Math.max(center, margin + width / 2),
        window.innerWidth - margin - width / 2,
      );
      let top = rect.top - gap - height;
      if (top < margin) top = rect.bottom + gap;
      setStyle({ left, top, visibility: "visible" });
    };
    place();
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [anchor, text]);

  const host = anchor.closest("dialog") ?? document.body;
  return createPortal(
    <div
      ref={tipRef}
      className="copy-tooltip"
      data-tone={state}
      role="presentation"
      style={style}
    >
      {text}
    </div>,
    host,
  );
}

/**
 * Compact icon button that copies one exact value and reports success or
 * failure in place. Built for use inside cards, links, drawers and dialogs:
 * activation never bubbles into a parent action, and the transient checkmark
 * settles back on its own.
 */
export function CopyButton({
  value,
  t,
  labelKey = "common.copy",
  className,
  compact = false,
}: CopyButtonProps) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const timerRef = useRef<number | null>(null);
  const aliveRef = useRef(true);
  const [state, setState] = useState<CopyState>("idle");
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  const label = t(labelKey);
  const copiedLabel = t("common.copied");
  const errorLabel = t("common.copyFailed");
  const accessibleLabel =
    state === "copied" ? copiedLabel : state === "error" ? errorLabel : label;
  const tooltipVisible = state !== "idle" || hovered || focused;
  const Icon = state === "copied" ? Check : state === "error" ? CopyX : Copy;

  const handleClick = useCallback(
    async (event: MouseEvent<HTMLButtonElement>) => {
      // Copy sits inside clickable cards and rows; never let the action open
      // the card, drawer, link or anything else behind it.
      event.preventDefault();
      event.stopPropagation();
      const ok = await copyTextExact(value);
      if (!aliveRef.current) return;
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      setState(ok ? "copied" : "error");
      timerRef.current = window.setTimeout(
        () => {
          timerRef.current = null;
          if (aliveRef.current) setState("idle");
        },
        ok ? 1700 : 2400,
      );
    },
    [value],
  );

  const anchor = buttonRef.current;

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className={`copy-button${compact ? " copy-button--compact" : ""}${
          className ? ` ${className}` : ""
        }`}
        data-state={state}
        aria-label={accessibleLabel}
        onClick={handleClick}
        onKeyDown={(event) => {
          // Enter/Space on the copy button must not trigger a parent card's
          // own keyboard handler before the button's native click fires.
          if (event.key === "Enter" || event.key === " ") event.stopPropagation();
        }}
        onPointerEnter={(event) => {
          if (event.pointerType === "mouse" || event.pointerType === "pen") setHovered(true);
        }}
        onPointerLeave={(event) => {
          if (event.pointerType === "mouse" || event.pointerType === "pen") setHovered(false);
        }}
        onFocus={(event) => {
          // Pointer clicks focus the button too; only keyboard focus should
          // keep the label tooltip open after the pointer leaves.
          let visible = false;
          try {
            visible = event.currentTarget.matches(":focus-visible");
          } catch {
            visible = true;
          }
          setFocused(visible);
        }}
        onBlur={() => setFocused(false)}
      >
        <Icon
          key={state}
          className="copy-button-icon"
          size={compact ? 12 : 14}
          strokeWidth={2.1}
          aria-hidden="true"
        />
        <span className="sr-only" role="status" aria-live="polite">
          {state === "copied" ? copiedLabel : state === "error" ? errorLabel : ""}
        </span>
      </button>
      {tooltipVisible && anchor ? (
        <CopyTooltip anchor={anchor} text={accessibleLabel} state={state} />
      ) : null}
    </>
  );
}

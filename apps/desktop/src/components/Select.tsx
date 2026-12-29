import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown } from "lucide-react";

export interface SelectItem {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface SelectProps {
  items: SelectItem[];
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string) => void;
  size?: "sm" | "md" | "lg";
  className?: string;
  style?: CSSProperties;
  disabled?: boolean;
  placeholder?: string;
  title?: string;
  id?: string;
  "aria-label"?: string;
  "aria-labelledby"?: string;
}

type SelectStatus = "closed" | "opening" | "open" | "closing";

interface MenuPosition {
  top: number;
  left: number;
  maxHeight: number;
  anchorWidth: number;
  placement: "top" | "bottom";
}

const VIEWPORT_GUTTER = 8;
const ANCHOR_GAP = 6;
const MAX_MENU_HEIGHT = 320;
const MIN_MENU_HEIGHT = 48;
/* Kept in sync with the closing transition in styles.css. */
const SELECT_EXIT_MS = 160;
const TYPEAHEAD_WINDOW_MS = 600;

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function firstEnabledIndex(items: SelectItem[]): number {
  return items.findIndex((item) => !item.disabled);
}

function lastEnabledIndex(items: SelectItem[]): number {
  for (let index = items.length - 1; index >= 0; index -= 1) {
    if (!items[index]?.disabled) return index;
  }
  return -1;
}

function prefersReducedMotion(): boolean {
  return (
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/**
 * Trace's select-only combobox.
 *
 * The trigger is a real button that keeps DOM focus while the listbox is open
 * (aria-activedescendant pattern), and the listbox is portaled out of the page
 * flow so overflow-hidden ancestors can never clip it. Position is measured
 * against the trigger and recalculated while any ancestor scrolls or the
 * window resizes, flipping above the trigger when there is not enough room
 * below.
 */
export function Select({
  items,
  value,
  defaultValue,
  onValueChange,
  size = "md",
  className,
  style,
  disabled = false,
  placeholder,
  title,
  id,
  "aria-label": ariaLabel,
  "aria-labelledby": ariaLabelledBy,
}: SelectProps) {
  const baseId = useId();
  const listboxId = `${baseId}-listbox`;

  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLUListElement>(null);
  const optionRefs = useRef<Array<HTMLLIElement | null>>([]);
  const closeTimerRef = useRef<number | null>(null);
  const typeaheadRef = useRef({ query: "", at: 0 });

  const isControlled = value !== undefined;
  const [innerValue, setInnerValue] = useState(defaultValue ?? items[0]?.value ?? "");
  const currentValue = isControlled ? value : innerValue;

  const [status, setStatus] = useState<SelectStatus>("closed");
  const [activeIndex, setActiveIndex] = useState(-1);
  const [rtl, setRtl] = useState(false);
  const [position, setPosition] = useState<MenuPosition | null>(null);

  const visible = status !== "closed";
  const expanded = status === "opening" || status === "open";

  const selectedIndex = useMemo(
    () => items.findIndex((item) => item.value === currentValue),
    [items, currentValue],
  );
  const selectedItem = selectedIndex >= 0 ? items[selectedIndex] : undefined;
  const firstEnabled = firstEnabledIndex(items);
  const lastEnabled = lastEnabledIndex(items);

  const clearCloseTimer = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  const close = useCallback(
    (restoreFocus = false) => {
      clearCloseTimer();
      if (prefersReducedMotion()) {
        setStatus((previous) => (previous === "closed" ? previous : "closed"));
      } else {
        setStatus((previous) => {
          if (previous === "closed") return previous;
          return previous === "closing" ? previous : "closing";
        });
        closeTimerRef.current = window.setTimeout(() => {
          closeTimerRef.current = null;
          setStatus("closed");
        }, SELECT_EXIT_MS);
      }
      if (restoreFocus) {
        triggerRef.current?.focus({ preventScroll: true });
      }
    },
    [clearCloseTimer],
  );

  const openMenu = useCallback(
    (nextActive?: number) => {
      if (disabled || firstEnabled < 0) return;
      clearCloseTimer();
      const selectedIsEnabled = selectedIndex >= 0 && !items[selectedIndex]?.disabled;
      const fallback = selectedIsEnabled ? selectedIndex : firstEnabled;
      setActiveIndex(typeof nextActive === "number" ? nextActive : fallback);
      setStatus((previous) => {
        if (previous === "closed" || previous === "closing") return "opening";
        return previous;
      });
    },
    [clearCloseTimer, disabled, firstEnabled, items, selectedIndex],
  );

  const commit = useCallback(
    (index: number) => {
      const item = items[index];
      if (!item || item.disabled) return;
      if (!isControlled) setInnerValue(item.value);
      if (item.value !== currentValue) onValueChange?.(item.value);
      close(true);
    },
    [close, currentValue, isControlled, items, onValueChange],
  );

  const stepActive = useCallback(
    (from: number, delta: 1 | -1): number => {
      const count = items.length;
      if (!count) return -1;
      let index = from;
      if (index < 0 || index >= count) index = delta > 0 ? -1 : count;
      for (let step = 0; step < count; step += 1) {
        index = (index + delta + count) % count;
        if (!items[index]?.disabled) return index;
      }
      return from >= 0 ? from : -1;
    },
    [items],
  );

  const findTypeahead = useCallback(
    (character: string, from: number): number => {
      const now = performance.now();
      const previous = typeaheadRef.current;
      const query = now - previous.at <= TYPEAHEAD_WINDOW_MS ? previous.query + character : character;
      typeaheadRef.current = { query, at: now };
      const needle = query.trim().toLocaleLowerCase();
      if (!needle) return -1;
      const count = items.length;
      for (let step = 1; step <= count; step += 1) {
        const index = (from + step + count) % count;
        const item = items[index];
        if (!item || item.disabled) continue;
        if (item.label.toLocaleLowerCase().startsWith(needle)) return index;
      }
      return -1;
    },
    [items],
  );

  /* Measure the trigger and the listbox, then place the listbox so it stays
     inside the viewport and opens toward whichever side has more room. */
  const updatePosition = useCallback(() => {
    const trigger = triggerRef.current;
    const menu = menuRef.current;
    if (!trigger || !menu) return;

    const rect = trigger.getBoundingClientRect();
    const viewportWidth = document.documentElement.clientWidth || window.innerWidth;
    const viewportHeight = window.innerHeight || document.documentElement.clientHeight;

    const anchorWidth = Math.min(rect.width, Math.max(0, viewportWidth - VIEWPORT_GUTTER * 2));
    /* Set the custom property before reading layout so the measured width
       already honors the trigger's minimum width. */
    menu.style.setProperty("--select-anchor-width", `${anchorWidth}px`);
    const menuWidth = Math.min(menu.offsetWidth, Math.max(0, viewportWidth - VIEWPORT_GUTTER * 2));
    /* scrollHeight excludes the listbox border; count it so top-placed menus
       keep the same 6px gap to the trigger as bottom-placed ones. */
    const naturalHeight = menu.scrollHeight + Math.max(0, menu.offsetHeight - menu.clientHeight);

    const spaceBelow = viewportHeight - rect.bottom - ANCHOR_GAP - VIEWPORT_GUTTER;
    const spaceAbove = rect.top - ANCHOR_GAP - VIEWPORT_GUTTER;
    const wantedHeight = Math.min(naturalHeight, MAX_MENU_HEIGHT);
    const placeTop = spaceBelow < wantedHeight && spaceAbove > spaceBelow;
    const available = Math.max(0, placeTop ? spaceAbove : spaceBelow);
    /* Stay inside the room on the chosen side; only a viewport shorter than
       the absolute minimum ever lets the list cross the trigger. */
    const maxHeight = Math.min(
      MAX_MENU_HEIGHT,
      Math.max(Math.min(MIN_MENU_HEIGHT, viewportHeight - VIEWPORT_GUTTER * 2), available),
    );
    const height = Math.min(naturalHeight, maxHeight);

    const direction = getComputedStyle(trigger).direction === "rtl";
    let left = direction ? rect.right - menuWidth : rect.left;
    left = clamp(left, VIEWPORT_GUTTER, Math.max(VIEWPORT_GUTTER, viewportWidth - VIEWPORT_GUTTER - menuWidth));

    const rawTop = placeTop ? rect.top - ANCHOR_GAP - height : rect.bottom + ANCHOR_GAP;
    const top = clamp(rawTop, VIEWPORT_GUTTER, Math.max(VIEWPORT_GUTTER, viewportHeight - VIEWPORT_GUTTER - height));
    const placement: MenuPosition["placement"] = placeTop ? "top" : "bottom";

    setRtl(direction);
    setPosition((previous) => {
      if (
        previous &&
        previous.top === top &&
        previous.left === left &&
        previous.maxHeight === maxHeight &&
        previous.anchorWidth === anchorWidth &&
        previous.placement === placement
      ) {
        return previous;
      }
      return { top, left, maxHeight, anchorWidth, placement };
    });
  }, []);

  /* Layout effect keeps the first open frame free of any stale position. */
  useLayoutEffect(() => {
    if (!expanded) return;
    updatePosition();
  }, [expanded, status, updatePosition]);

  /* Flip from the hidden "opening" state to "open" on the next frame so the
     CSS transition (opacity + transform only) has a frame to start from. */
  useEffect(() => {
    if (status !== "opening") return;
    const frame = window.requestAnimationFrame(() => {
      setStatus((previous) => (previous === "opening" ? "open" : previous));
    });
    return () => window.cancelAnimationFrame(frame);
  }, [status]);

  /* While open, follow any scrolling ancestor and window resizes. */
  useEffect(() => {
    if (!expanded) return;
    let frame = 0;
    const schedule = () => {
      if (frame) return;
      frame = window.requestAnimationFrame(() => {
        frame = 0;
        const trigger = triggerRef.current;
        if (!trigger) return;
        const rect = trigger.getBoundingClientRect();
        const viewportWidth = document.documentElement.clientWidth || window.innerWidth;
        const viewportHeight = window.innerHeight || document.documentElement.clientHeight;
        if (
          rect.bottom <= 0 ||
          rect.top >= viewportHeight ||
          rect.right <= 0 ||
          rect.left >= viewportWidth
        ) {
          close(false);
          return;
        }
        updatePosition();
      });
    };
    const onScroll = (event: Event) => {
      const target = event.target;
      if (menuRef.current && target instanceof Node && menuRef.current.contains(target)) return;
      schedule();
    };
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", schedule);
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(schedule) : null;
    if (triggerRef.current) observer?.observe(triggerRef.current);
    return () => {
      if (frame) window.cancelAnimationFrame(frame);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", schedule);
      observer?.disconnect();
    };
  }, [close, expanded, updatePosition]);

  /* Close on presses outside both the trigger and the portaled listbox. */
  useEffect(() => {
    if (!expanded) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (triggerRef.current?.contains(target) || menuRef.current?.contains(target)) return;
      // The adaptive scrollbar overlay is body-hosted above the menu; dragging
      // or paging it must not count as an outside click.
      if (target instanceof Element && target.closest('.adaptive-scrollbar[data-layer="menu"]')) {
        return;
      }
      close(false);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => document.removeEventListener("pointerdown", onPointerDown, true);
  }, [close, expanded]);

  /* Keep the highlighted option valid if the items change while open. */
  useEffect(() => {
    if (!expanded) return;
    setActiveIndex((current) => {
      if (current >= 0 && current < items.length && !items[current]?.disabled) return current;
      const selectedIsEnabled = selectedIndex >= 0 && !items[selectedIndex]?.disabled;
      return selectedIsEnabled ? selectedIndex : firstEnabled;
    });
  }, [expanded, firstEnabled, items, selectedIndex]);

  useEffect(() => {
    if (disabled) close(false);
  }, [close, disabled]);

  useEffect(
    () => () => {
      clearCloseTimer();
    },
    [clearCloseTimer],
  );

  /* Keep the active option inside the listbox's scroll viewport. */
  useEffect(() => {
    if (!visible || activeIndex < 0) return;
    const menu = menuRef.current;
    const option = optionRefs.current[activeIndex];
    if (!menu || !option) return;
    const margin = 6;
    const optionTop = option.offsetTop;
    const optionBottom = optionTop + option.offsetHeight;
    const viewTop = menu.scrollTop;
    const viewBottom = viewTop + menu.clientHeight;
    if (optionTop - margin < viewTop) {
      menu.scrollTop = Math.max(0, optionTop - margin);
    } else if (optionBottom + margin > viewBottom) {
      menu.scrollTop = optionBottom - menu.clientHeight + margin;
    }
  }, [activeIndex, position?.maxHeight, status, visible]);

  const handleClick = () => {
    if (disabled) return;
    if (expanded) {
      close(true);
      return;
    }
    openMenu();
  };

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    if (event.ctrlKey || event.metaKey) return;
    const { key } = event;

    if (!expanded) {
      if (key === "ArrowDown" || key === "Enter" || key === " ") {
        event.preventDefault();
        openMenu();
        return;
      }
      if (key === "ArrowUp") {
        event.preventDefault();
        const selectedIsEnabled = selectedIndex >= 0 && !items[selectedIndex]?.disabled;
        openMenu(selectedIsEnabled ? selectedIndex : lastEnabled);
        return;
      }
      if (key === "Home") {
        event.preventDefault();
        openMenu(firstEnabled);
        return;
      }
      if (key === "End") {
        event.preventDefault();
        openMenu(lastEnabled);
      }
      return;
    }

    switch (key) {
      case "ArrowDown":
        event.preventDefault();
        setActiveIndex((current) => stepActive(current, 1));
        break;
      case "ArrowUp":
        event.preventDefault();
        setActiveIndex((current) => stepActive(current, -1));
        break;
      case "Home":
        event.preventDefault();
        if (firstEnabled >= 0) setActiveIndex(firstEnabled);
        break;
      case "End":
        event.preventDefault();
        if (lastEnabled >= 0) setActiveIndex(lastEnabled);
        break;
      case "PageDown": {
        event.preventDefault();
        setActiveIndex((current) => {
          let next = current;
          for (let step = 0; step < 5; step += 1) next = stepActive(next, 1);
          return next;
        });
        break;
      }
      case "PageUp": {
        event.preventDefault();
        setActiveIndex((current) => {
          let next = current;
          for (let step = 0; step < 5; step += 1) next = stepActive(next, -1);
          return next;
        });
        break;
      }
      case "Enter":
      case " ":
        event.preventDefault();
        if (activeIndex >= 0) commit(activeIndex);
        break;
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        close(true);
        break;
      case "Tab":
        /* Let focus move on naturally; the menu just closes. */
        close(false);
        break;
      default: {
        if (key.length === 1 && !event.altKey) {
          const next = findTypeahead(key, activeIndex);
          if (next >= 0) {
            event.preventDefault();
            setActiveIndex(next);
          }
        }
      }
    }
  };

  const portalTarget =
    visible && typeof document !== "undefined"
      ? triggerRef.current?.closest("dialog") ?? document.body
      : null;

  const menuStyle = position
    ? ({
        top: position.top,
        left: position.left,
        maxHeight: position.maxHeight,
        "--select-anchor-width": `${position.anchorWidth}px`,
      } as CSSProperties)
    : undefined;

  const rootClassName = ["trace-select", className].filter(Boolean).join(" ");

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        id={id}
        className={rootClassName}
        style={style}
        data-size={size}
        data-open={expanded ? "" : undefined}
        data-disabled={disabled ? "" : undefined}
        disabled={disabled}
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={expanded}
        aria-controls={visible ? listboxId : undefined}
        aria-activedescendant={expanded && activeIndex >= 0 ? `${baseId}-option-${activeIndex}` : undefined}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        title={title}
        onClick={handleClick}
        onKeyDown={handleKeyDown}
      >
        <span className="trace-select-value" dir="auto">
          {selectedItem ? selectedItem.label : placeholder ?? ""}
        </span>
        <ChevronDown className="trace-select-chevron" size={15} strokeWidth={1.9} aria-hidden="true" />
      </button>

      {visible && portalTarget
        ? createPortal(
            <ul
              ref={menuRef}
              id={listboxId}
              role="listbox"
              aria-label={ariaLabel}
              tabIndex={-1}
              dir={rtl ? "rtl" : "ltr"}
              className="trace-select-menu"
              data-state={status}
              data-placement={position?.placement ?? "bottom"}
              data-size={size}
              style={{ ...menuStyle, visibility: position ? undefined : "hidden" }}
              onMouseDown={(event) => {
                /* Keep focus on the trigger while pressing an option, but let
                   the list's own scrollbar keep receiving drag events. */
                if ((event.target as HTMLElement).closest?.(".trace-select-option")) {
                  event.preventDefault();
                }
              }}
            >
              {items.map((item, index) => {
                const selected = index === selectedIndex;
                const active = index === activeIndex;
                return (
                  <li
                    key={`${item.value}-${index}`}
                    ref={(node) => {
                      optionRefs.current[index] = node;
                    }}
                    id={`${baseId}-option-${index}`}
                    role="option"
                    aria-selected={selected}
                    aria-disabled={item.disabled ? true : undefined}
                    className="trace-select-option"
                    data-active={active ? "" : undefined}
                    data-selected={selected ? "" : undefined}
                    onMouseMove={() => {
                      if (!item.disabled && index !== activeIndex) setActiveIndex(index);
                    }}
                    onClick={() => commit(index)}
                  >
                    <span className="trace-select-option-label" dir="auto">
                      {item.label}
                    </span>
                    <Check
                      className="trace-select-check"
                      size={14}
                      strokeWidth={2.2}
                      aria-hidden="true"
                    />
                  </li>
                );
              })}
            </ul>,
            portalTarget,
          )
        : null}
    </>
  );
}

import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Modal, SearchField } from "glisse";
import { ArrowRight, Download, Globe2, History, Languages, Plus, Search, SlidersHorizontal } from "lucide-react";
import type { Lang } from "../i18n";

export interface PaletteAction {
  id: string;
  label: string;
  hint?: string;
  icon: "plus" | "history" | "settings" | "json" | "csv" | "html" | "lang";
  run: () => void;
}

const ICONS = {
  plus: Plus,
  history: History,
  settings: SlidersHorizontal,
  json: Download,
  csv: Download,
  html: Globe2,
  lang: Languages,
};

const PaletteRow = memo(function PaletteRow({
  action,
  index,
  active,
  onActive,
  onChoose,
}: {
  action: PaletteAction;
  index: number;
  active: boolean;
  onActive: (index: number) => void;
  onChoose: (action: PaletteAction) => void;
}) {
  const Icon = ICONS[action.icon];
  return (
    <button
      type="button"
      id={`palette-item-${action.id}`}
      role="option"
      aria-selected={active}
      className={`palette-item ${active ? "is-active" : ""}`}
      onMouseEnter={() => onActive(index)}
      onClick={() => onChoose(action)}
    >
      <span className="palette-icon">
        <Icon size={15} />
      </span>
      <span className="palette-label">{action.label}</span>
      {action.hint ? <span className="palette-hint">{action.hint}</span> : null}
      <ArrowRight size={13} className="palette-arrow" />
    </button>
  );
});

export const CommandPalette = memo(function CommandPalette({
  open,
  onClose,
  actions,
  lang,
  t,
}: {
  open: boolean;
  onClose: () => void;
  actions: PaletteAction[];
  lang: Lang;
  t: (key: string, fallback?: string) => string;
}) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return actions;
    return actions.filter(
      (action) =>
        action.label.toLowerCase().includes(needle) ||
        (action.hint || "").toLowerCase().includes(needle),
    );
  }, [actions, query]);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
    const frame = window.requestAnimationFrame(() => {
      inputRef.current?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [open]);

  useEffect(() => {
    setActive(0);
  }, [query]);

  useEffect(() => {
    setActive((current) => Math.min(current, Math.max(filtered.length - 1, 0)));
  }, [filtered.length]);

  const activeId = filtered[active] ? `palette-item-${filtered[active].id}` : undefined;

  useEffect(() => {
    if (!open || !activeId) return;
    const item = document.getElementById(activeId);
    const list = listRef.current;
    if (!item || !list) return;
    const itemRect = item.getBoundingClientRect();
    const listRect = list.getBoundingClientRect();
    if (itemRect.top < listRect.top || itemRect.bottom > listRect.bottom) {
      item.scrollIntoView({ block: "nearest" });
    }
  }, [open, activeId]);

  const move = (delta: number) => {
    setActive((current) => {
      if (!filtered.length) return 0;
      return (current + delta + filtered.length) % filtered.length;
    });
  };

  const choose = (action: PaletteAction) => {
    onClose();
    action.run();
  };

  const onRowActive = useMemo(() => (index: number) => setActive(index), []);
  const onRowChoose = useMemo(() => choose, [onClose]);

  return (
    <Modal
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("command.title")}
      size="lg"
      className="palette-modal"
    >
      <div className="palette-body" dir={lang === "fa" ? "rtl" : "ltr"}>
        <SearchField
          ref={inputRef}
          className="palette-search"
          value={query}
          onValueChange={setQuery}
          placeholder={t("command.placeholder")}
          clearable={false}
          autoComplete="off"
          spellCheck={false}
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          aria-autocomplete="list"
          aria-activedescendant={activeId}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown") {
              event.preventDefault();
              move(1);
            }
            if (event.key === "ArrowUp") {
              event.preventDefault();
              move(-1);
            }
            if (event.key === "Enter" && filtered[active]) {
              event.preventDefault();
              choose(filtered[active]);
            }
          }}
        />
        <div
          ref={listRef}
          className="palette-list"
          id="palette-list"
          role="listbox"
          aria-label={t("command.title")}
        >
          {filtered.length ? (
            filtered.map((action, index) => (
              <PaletteRow
                key={action.id}
                action={action}
                index={index}
                active={index === active}
                onActive={onRowActive}
                onChoose={onRowChoose}
              />
            ))
          ) : (
            <div className="palette-empty" role="status">
              <Search size={16} />
              {t("command.noResults")}
            </div>
          )}
        </div>
        <footer className="palette-foot">
          <span>
            <kbd>↑</kbd>
            <kbd>↓</kbd> {t("command.navigate")}
          </span>
          <span>
            <kbd>↵</kbd> {t("command.select")}
          </span>
          <span>
            <kbd>ESC</kbd> {t("command.close")}
          </span>
        </footer>
      </div>
    </Modal>
  );
});

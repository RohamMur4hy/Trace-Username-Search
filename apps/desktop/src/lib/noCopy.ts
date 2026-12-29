const EDITABLE_SELECTOR = "input, textarea, [contenteditable='true']";

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const editable = target.closest(EDITABLE_SELECTOR);
  if (!editable) return false;
  if (editable instanceof HTMLInputElement) {
    return ![
      "button",
      "checkbox",
      "color",
      "file",
      "hidden",
      "image",
      "radio",
      "range",
      "reset",
      "submit",
    ].includes(editable.type);
  }
  return true;
}

/**
 * Block text selection, copying, cutting, dragging and the context menu across
 * the app UI. Form controls remain editable/selectable so typing still works,
 * but copy/cut events and shortcuts are blocked everywhere.
 */
export function installNoCopyGuard(): void {
  if (typeof document === "undefined") return;

  const block = (event: Event) => {
    event.preventDefault();
  };

  document.addEventListener("copy", block, true);
  document.addEventListener("cut", block, true);
  document.addEventListener("contextmenu", block, true);
  document.addEventListener("dragstart", block, true);
  document.addEventListener(
    "selectstart",
    (event) => {
      if (!isEditableTarget(event.target)) event.preventDefault();
    },
    true,
  );

  window.addEventListener(
    "keydown",
    (event) => {
      if (event.defaultPrevented) return;
      const modifier = event.ctrlKey || event.metaKey;
      if (!modifier || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === "c" || key === "x" || key === "insert") {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (key === "a" && !isEditableTarget(event.target)) {
        event.preventDefault();
        event.stopPropagation();
      }
    },
    true,
  );
}

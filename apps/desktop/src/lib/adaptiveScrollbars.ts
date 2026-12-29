/**
 * Adaptive scrollbars.
 *
 * Native scrollbars stay in the layout as fully transparent gutters (see
 * styles.css) so swapping in the overlay never changes client sizes or causes
 * a reflow. Each scrollable element gets a lightweight fixed-position rail and
 * thumb sitting on that exact gutter:
 *
 *  - idle: a thin, low-contrast pill
 *  - hover: a little wider and brighter
 *  - scrolling: expands fully for a short window after the last scroll
 *  - drag: widest and brightest, with pointer capture
 *
 * The overlay supports vertical and horizontal axes, RTL (thumb and gutter side
 * swap), top-layer dialogs (overlay is hosted inside the dialog), nested scroll
 * containers (clipped to their ancestors), mouse wheel, track paging and touch
 * drag. Discovery is incremental through mutation and resize observation so
 * dynamically mounted views, select menus, the command palette and textareas
 * all get the same treatment.
 */

type Axis = "y" | "x";
type BarState = "idle" | "hover" | "scroll" | "drag";
type Layer = "default" | "raised" | "menu" | "dialog";

interface ClipAncestor {
  el: Element;
  x: boolean;
  y: boolean;
}

interface Bar {
  axis: Axis;
  host: HTMLDivElement;
  rail: HTMLDivElement;
  thumb: HTMLDivElement;
  state: BarState;
  visible: boolean;
  hovered: boolean;
  dragging: boolean;
  scrolling: boolean;
  scrollTimer: number;
  pointerId: number | null;
  dragStartClient: number;
  dragStartScroll: number;
  dragRatio: number;
  maxScroll: number;
  trackLen: number;
  thumbLen: number;
  movable: number;
  trackStart: number;
  rtl: boolean;
  lastPct: number;
}

interface Instance {
  el: HTMLElement;
  root: HTMLElement;
  layer: Layer;
  allowY: boolean;
  allowX: boolean;
  bars: Partial<Record<Axis, Bar>>;
  clipAncestors: ClipAncestor[];
  followUntil: number;
  resizeObserver: ResizeObserver;
  attrObserver: MutationObserver;
}

const SCROLL_IDLE_MS = 560;
const FOLLOW_MS = 420;
const MIN_THUMB = 28;
const MAX_ANCESTOR_WALK = 60;

const OPT_OUT_SELECTOR = ".live-feed, .filter-chips-scroll";
const OVERLAY_CLASS = "adaptive-scrollbar";
const TOOLTIP_CLASS = "copy-tooltip";

const SKIP_TAGS = new Set([
  "HTML",
  "BODY",
  "HEAD",
  "BASE",
  "LINK",
  "META",
  "TITLE",
  "SCRIPT",
  "STYLE",
  "NOSCRIPT",
  "TEMPLATE",
  "BR",
  "WBR",
  "IMG",
  "PICTURE",
  "SOURCE",
  "TRACK",
  "VIDEO",
  "AUDIO",
  "CANVAS",
  "SVG",
  "PATH",
  "CIRCLE",
  "ELLIPSE",
  "RECT",
  "LINE",
  "POLYLINE",
  "POLYGON",
  "G",
  "DEFS",
  "USE",
  "TEXT",
  "INPUT",
  "SELECT",
  "OPTION",
  "OPTGROUP",
  "IFRAME",
  "OBJECT",
  "EMBED",
  "PARAM",
]);

export function installAdaptiveScrollbars(): () => void {
  if (typeof window === "undefined" || typeof document === "undefined") {
    return () => {};
  }
  const html = document.documentElement;
  if (!html || !document.body) return () => {};
  if (html.hasAttribute("data-adaptive-scrollbars")) return () => {};
  if (!supportsWebkitScrollbars()) return () => {};

  const instances = new Map<HTMLElement, Instance>();
  const pendingAdded: Node[] = [];
  const pendingChanged: Element[] = [];
  let pendingFullScan = false;
  let pendingUpdateAll = false;
  let frameId = 0;
  let followFrame = 0;
  let resizeTimer = 0;
  let disposed = false;
  let activeDragCount = 0;
  let cachedScrollbarSize: number | null = null;

  function clamp(value: number, min: number, max: number): number {
    return Math.min(Math.max(value, min), max);
  }

  function prefersReducedMotion(): boolean {
    return (
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    );
  }

  function scrollbarSize(): number {
    if (cachedScrollbarSize === null) {
      const raw = getComputedStyle(html).getPropertyValue("--scrollbar-size").trim();
      const parsed = parseFloat(raw);
      cachedScrollbarSize = Number.isFinite(parsed) && parsed > 0 ? parsed : 8;
    }
    return cachedScrollbarSize;
  }

  function isOverlayNode(node: Element): boolean {
    return (
      node.classList.contains(OVERLAY_CLASS) ||
      node.classList.contains("adaptive-scrollbar-rail") ||
      node.classList.contains("adaptive-scrollbar-thumb") ||
      node.classList.contains(TOOLTIP_CLASS)
    );
  }

  function isOptedOut(el: HTMLElement): boolean {
    return el.matches(OPT_OUT_SELECTOR) || isOverlayNode(el);
  }

  // ------------------------------------------------------------------------
  // State and positioning
  // ------------------------------------------------------------------------

  function setBarState(bar: Bar, state: BarState): void {
    if (bar.state === state) return;
    bar.state = state;
    bar.host.dataset.state = state;
  }

  function syncBarState(bar: Bar): void {
    if (!bar.visible) return;
    const next: BarState = bar.dragging
      ? "drag"
      : bar.scrolling
        ? "scroll"
        : bar.hovered
          ? "hover"
          : "idle";
    setBarState(bar, next);
  }

  function clearScrollTimer(bar: Bar): void {
    if (bar.scrollTimer) {
      window.clearTimeout(bar.scrollTimer);
      bar.scrollTimer = 0;
    }
  }

  function noteBarScroll(bar: Bar): void {
    if (!bar.visible || bar.dragging) return;
    bar.scrolling = true;
    clearScrollTimer(bar);
    bar.scrollTimer = window.setTimeout(() => {
      bar.scrollTimer = 0;
      bar.scrolling = false;
      syncBarState(bar);
    }, SCROLL_IDLE_MS);
    syncBarState(bar);
  }

  function positionBar(bar: Bar, inst: Instance): void {
    if (!bar.visible || bar.maxScroll <= 0 || bar.movable <= 0) return;
    const el = inst.el;
    let progress: number;
    if (bar.axis === "y") {
      progress = el.scrollTop / bar.maxScroll;
    } else {
      progress = (bar.rtl ? -el.scrollLeft : el.scrollLeft) / bar.maxScroll;
    }
    if (!Number.isFinite(progress)) progress = 0;
    progress = clamp(progress, 0, 1);
    const offset =
      bar.axis === "y"
        ? progress * bar.movable
        : bar.rtl
          ? (1 - progress) * bar.movable
          : progress * bar.movable;
    bar.thumb.style.transform =
      bar.axis === "y"
        ? `translate3d(0, ${offset}px, 0)`
        : `translate3d(${offset}px, 0, 0)`;
    const pct = Math.round(progress * 100);
    if (bar.lastPct !== pct) {
      bar.lastPct = pct;
      bar.thumb.setAttribute("aria-valuenow", String(pct));
    }
    bar.thumb.setAttribute("aria-valuetext", `${pct}%`);
  }

  function computeClip(inst: Instance): { left: number; top: number; right: number; bottom: number } {
    let left = 0;
    let top = 0;
    let right = window.innerWidth;
    let bottom = window.innerHeight;
    for (const ancestor of inst.clipAncestors) {
      if (!ancestor.el.isConnected) continue;
      const rect = ancestor.el.getBoundingClientRect();
      if (ancestor.x) {
        if (rect.left > left) left = rect.left;
        if (rect.right < right) right = rect.right;
      }
      if (ancestor.y) {
        if (rect.top > top) top = rect.top;
        if (rect.bottom < bottom) bottom = rect.bottom;
      }
    }
    return { left, top, right, bottom };
  }

  function refreshClipAncestors(inst: Instance): void {
    const list: ClipAncestor[] = [];
    let node = inst.el.parentElement;
    while (node && node !== html && node !== document.body) {
      const style = getComputedStyle(node);
      const x = style.overflowX !== "visible";
      const y = style.overflowY !== "visible";
      if (x || y) list.push({ el: node, x, y });
      node = node.parentElement;
    }
    inst.clipAncestors = list;
  }

  // ------------------------------------------------------------------------
  // Drag, track paging and wheel handling
  // ------------------------------------------------------------------------

  function updateDrag(bar: Bar, inst: Instance, event: PointerEvent): void {
    if (!bar.dragging || event.pointerId !== bar.pointerId) return;
    event.preventDefault();
    const current = bar.axis === "y" ? event.clientY : event.clientX;
    const delta = current - bar.dragStartClient;
    let next = bar.dragStartScroll + delta * bar.dragRatio;
    const el = inst.el;
    if (bar.axis === "y") {
      const max = Math.max(0, el.scrollHeight - el.clientHeight);
      next = clamp(next, 0, max);
      el.scrollTop = next;
    } else {
      const max = Math.max(0, el.scrollWidth - el.clientWidth);
      next = bar.rtl ? clamp(next, -max, 0) : clamp(next, 0, max);
      el.scrollLeft = next;
    }
    positionBar(bar, inst);
  }

  function endDrag(bar: Bar): void {
    if (!bar.dragging) return;
    bar.dragging = false;
    const pointerId = bar.pointerId;
    bar.pointerId = null;
    if (pointerId !== null) {
      try {
        bar.thumb.releasePointerCapture(pointerId);
      } catch {
        // Capture may already be gone if the pointer was cancelled.
      }
    }
    bar.scrolling = false;
    clearScrollTimer(bar);
    activeDragCount = Math.max(0, activeDragCount - 1);
    if (activeDragCount === 0) html.removeAttribute("data-scrollbar-dragging");
    syncBarState(bar);
  }

  function beginDrag(bar: Bar, inst: Instance, event: PointerEvent): void {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    if (!bar.visible || bar.maxScroll <= 0 || bar.movable <= 0) return;
    event.preventDefault();
    event.stopPropagation();
    bar.dragging = true;
    bar.hovered = event.pointerType !== "touch";
    bar.pointerId = event.pointerId;
    bar.dragStartClient = bar.axis === "y" ? event.clientY : event.clientX;
    bar.dragStartScroll = bar.axis === "y" ? inst.el.scrollTop : inst.el.scrollLeft;
    bar.dragRatio = bar.maxScroll / bar.movable;
    bar.scrolling = false;
    clearScrollTimer(bar);
    try {
      bar.thumb.setPointerCapture(event.pointerId);
    } catch {
      // Pointer capture is best-effort; the window still receives the moves.
    }
    activeDragCount += 1;
    html.setAttribute("data-scrollbar-dragging", "");
    syncBarState(bar);
  }

  function pageOnTrack(bar: Bar, inst: Instance, event: MouseEvent): void {
    if (!bar.visible || bar.maxScroll <= 0 || bar.movable <= 0) return;
    const coord = bar.axis === "y" ? event.clientY : event.clientX;
    const relative = coord - bar.trackStart;
    const targetThumb = clamp(relative - bar.thumbLen / 2, 0, bar.movable);
    let progress = bar.movable > 0 ? targetThumb / bar.movable : 0;
    let targetScroll: number;
    if (bar.axis === "y") {
      targetScroll = progress * bar.maxScroll;
    } else if (bar.rtl) {
      // The thumb runs from the right (start) to the left (end).
      progress = 1 - progress;
      targetScroll = -progress * bar.maxScroll;
    } else {
      targetScroll = progress * bar.maxScroll;
    }
    const behavior: ScrollBehavior = prefersReducedMotion() ? "auto" : "smooth";
    if (bar.axis === "y") {
      inst.el.scrollTo({ top: targetScroll, behavior });
    } else {
      inst.el.scrollTo({ left: targetScroll, behavior });
    }
  }

  // ------------------------------------------------------------------------
  // Bar creation and event wiring
  // ------------------------------------------------------------------------

  function ensureBar(inst: Instance, axis: Axis): Bar {
    const existing = inst.bars[axis];
    if (existing) return existing;

    const host = document.createElement("div");
    host.className = OVERLAY_CLASS;
    host.dataset.axis = axis;
    host.dataset.state = "idle";
    host.dataset.layer = inst.layer;
    host.hidden = true;

    const rail = document.createElement("div");
    rail.className = "adaptive-scrollbar-rail";
    const thumb = document.createElement("div");
    thumb.className = "adaptive-scrollbar-thumb";
    thumb.setAttribute("role", "scrollbar");
    thumb.setAttribute("aria-orientation", axis === "y" ? "vertical" : "horizontal");
    thumb.setAttribute("aria-valuemin", "0");
    thumb.setAttribute("aria-valuemax", "100");
    thumb.setAttribute("aria-valuenow", "0");
    if (inst.el.id) thumb.setAttribute("aria-controls", inst.el.id);
    thumb.tabIndex = -1;
    host.append(rail, thumb);

    const bar: Bar = {
      axis,
      host,
      rail,
      thumb,
      state: "idle",
      visible: false,
      hovered: false,
      dragging: false,
      scrolling: false,
      scrollTimer: 0,
      pointerId: null,
      dragStartClient: 0,
      dragStartScroll: 0,
      dragRatio: 1,
      maxScroll: 0,
      trackLen: 0,
      thumbLen: 0,
      movable: 0,
      trackStart: 0,
      rtl: false,
      lastPct: -1,
    };

    host.addEventListener("pointerenter", (event) => {
      if (event.pointerType === "touch") return;
      bar.hovered = true;
      syncBarState(bar);
    });
    host.addEventListener("pointerleave", () => {
      bar.hovered = false;
      syncBarState(bar);
    });

    // A native scrollbar never pulls keyboard focus away from the control the
    // user was working in. Keep focus where it was when pressing the overlay
    // (select trigger, palette search field, textarea, dialog button, ...).
    host.addEventListener("mousedown", (event) => {
      event.preventDefault();
    });

    host.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.target === thumb || thumb.contains(event.target as Node)) return;
      pageOnTrack(bar, inst, event);
    });

    host.addEventListener(
      "wheel",
      (event) => {
        if (!bar.visible || event.ctrlKey) return;
        event.preventDefault();
        event.stopPropagation();
        const el = inst.el;
        const maxY = el.scrollHeight - el.clientHeight;
        const maxX = el.scrollWidth - el.clientWidth;
        if (maxY <= 0 && maxX <= 0) return;
        const lineUnit = event.deltaMode === 1 ? 16 : 1;
        const unitY = event.deltaMode === 2 ? el.clientHeight : lineUnit;
        const unitX = event.deltaMode === 2 ? el.clientWidth : lineUnit;
        let dx = maxX > 0 ? event.deltaX * unitX : 0;
        let dy = maxY > 0 ? event.deltaY * unitY : 0;
        // A horizontal-only strip (nav bars, mode rails, graph stages) should
        // respond to a plain vertical wheel over its overlay gutter. Vertical
        // wheel forward maps to inline progression, which is leftward in RTL.
        if (maxY <= 0 && maxX > 0 && dx === 0 && event.deltaY !== 0) {
          const rtl = getComputedStyle(el).direction === "rtl";
          dx = event.deltaY * unitX * (rtl ? -1 : 1);
        }
        if (dy !== 0) el.scrollTop += dy;
        if (dx !== 0) el.scrollLeft += dx;
      },
      { passive: false },
    );

    thumb.addEventListener("pointerdown", (event) => {
      beginDrag(bar, inst, event);
    });
    thumb.addEventListener("pointermove", (event) => {
      updateDrag(bar, inst, event);
    });
    const onPointerEnd = (event: PointerEvent) => {
      if (event.pointerId === bar.pointerId) endDrag(bar);
    };
    thumb.addEventListener("pointerup", onPointerEnd);
    thumb.addEventListener("pointercancel", onPointerEnd);
    thumb.addEventListener("lostpointercapture", () => {
      if (bar.dragging) endDrag(bar);
    });
    thumb.addEventListener("dragstart", (event) => event.preventDefault());

    inst.root.append(host);
    inst.bars[axis] = bar;
    return bar;
  }

  function hideBar(bar: Bar): void {
    if (bar.dragging) endDrag(bar);
    clearScrollTimer(bar);
    bar.scrolling = false;
    bar.hovered = false;
    bar.lastPct = -1;
    bar.state = "idle";
    bar.host.dataset.state = "idle";
    if (bar.visible || !bar.host.hidden) {
      bar.visible = false;
      bar.host.hidden = true;
    }
  }

  function destroyInstance(inst: Instance): void {
    for (const axis of ["y", "x"] as const) {
      const bar = inst.bars[axis];
      if (bar) {
        hideBar(bar);
        bar.host.remove();
        delete inst.bars[axis];
      }
    }
    inst.attrObserver.disconnect();
    inst.resizeObserver.disconnect();
    inst.followUntil = 0;
    instances.delete(inst.el);
  }

  // ------------------------------------------------------------------------
  // Geometry
  // ------------------------------------------------------------------------

  function layoutBar(inst: Instance, axis: Axis, cs: CSSStyleDeclaration): void {
    const el = inst.el;
    const existing = inst.bars[axis];
    const allowed = axis === "y" ? inst.allowY : inst.allowX;
    if (!allowed) {
      if (existing) hideBar(existing);
      return;
    }

    const scrollSize = axis === "y" ? el.scrollHeight : el.scrollWidth;
    const clientSize = axis === "y" ? el.clientHeight : el.clientWidth;
    const overflow = scrollSize - clientSize;
    if (overflow <= 1) {
      if (existing) hideBar(existing);
      return;
    }

    const rect = el.getBoundingClientRect();
    if (
      rect.width < 2 ||
      rect.height < 2 ||
      cs.visibility === "hidden" ||
      parseFloat(cs.opacity) < 0.05
    ) {
      if (existing) hideBar(existing);
      return;
    }

    const borderLeft = parseFloat(cs.borderLeftWidth) || 0;
    const borderRight = parseFloat(cs.borderRightWidth) || 0;
    const borderTop = parseFloat(cs.borderTopWidth) || 0;
    const borderBottom = parseFloat(cs.borderBottomWidth) || 0;
    const padLeft = rect.left + borderLeft;
    const padRight = rect.right - borderRight;
    const padTop = rect.top + borderTop;
    const padBottom = rect.bottom - borderBottom;
    const padWidth = Math.max(0, padRight - padLeft);
    const padHeight = Math.max(0, padBottom - padTop);
    const vScrollW = Math.max(0, padWidth - el.clientWidth);
    const hScrollH = Math.max(0, padHeight - el.clientHeight);
    const rtl = cs.direction === "rtl";
    const fallback = scrollbarSize();

    let trackX: number;
    let trackY: number;
    let trackW: number;
    let trackH: number;
    if (axis === "y") {
      trackW = vScrollW >= 1 ? vScrollW : fallback;
      trackH = el.clientHeight;
      trackX = rtl ? padLeft : padRight - trackW;
      trackY = padTop;
    } else {
      trackH = hScrollH >= 1 ? hScrollH : fallback;
      trackW = el.clientWidth;
      trackX = padLeft + (rtl ? vScrollW : 0);
      trackY = padBottom - trackH;
    }

    const clip = computeClip(inst);
    const clipLeft = Math.max(clip.left, 0);
    const clipTop = Math.max(clip.top, 0);
    const clipRight = Math.min(clip.right, window.innerWidth);
    const clipBottom = Math.min(clip.bottom, window.innerHeight);
    const visLeft = Math.max(trackX, clipLeft);
    const visRight = Math.min(trackX + trackW, clipRight);
    const visTop = Math.max(trackY, clipTop);
    const visBottom = Math.min(trackY + trackH, clipBottom);
    if (
      trackW < 1 ||
      trackH < 1 ||
      visRight - visLeft < 0.5 ||
      visBottom - visTop < 0.5
    ) {
      if (existing) hideBar(existing);
      return;
    }

    const trackLen = axis === "y" ? trackH : trackW;
    if (trackLen <= 1 || clientSize <= 1) {
      if (existing) hideBar(existing);
      return;
    }
    let thumbLen = (trackLen * clientSize) / scrollSize;
    thumbLen = Math.min(
      trackLen,
      Math.max(Math.min(MIN_THUMB, trackLen), thumbLen),
    );
    const movable = Math.max(0, trackLen - thumbLen);

    const bar = existing ?? ensureBar(inst, axis);
    bar.maxScroll = overflow;
    bar.trackLen = trackLen;
    bar.thumbLen = thumbLen;
    bar.movable = movable;
    bar.trackStart = axis === "y" ? trackY : trackX;
    bar.rtl = rtl;

    bar.host.style.transform = `translate3d(${trackX}px, ${trackY}px, 0)`;
    bar.host.style.width = `${trackW}px`;
    bar.host.style.height = `${trackH}px`;

    const insetTop = Math.max(0, clipTop - trackY);
    const insetRight = Math.max(0, trackX + trackW - clipRight);
    const insetBottom = Math.max(0, trackY + trackH - clipBottom);
    const insetLeft = Math.max(0, clipLeft - trackX);
    if (insetTop > 0.01 || insetRight > 0.01 || insetBottom > 0.01 || insetLeft > 0.01) {
      bar.host.style.clipPath = `inset(${insetTop}px ${insetRight}px ${insetBottom}px ${insetLeft}px)`;
    } else if (bar.host.style.clipPath) {
      bar.host.style.clipPath = "";
    }

    if (axis === "y") {
      bar.thumb.style.height = `${thumbLen}px`;
      bar.thumb.style.width = "";
    } else {
      bar.thumb.style.width = `${thumbLen}px`;
      bar.thumb.style.height = "";
    }

    const wasVisible = bar.visible;
    if (!wasVisible) {
      bar.visible = true;
      bar.host.hidden = false;
    }
    syncBarState(bar);
    positionBar(bar, inst);
    if (!wasVisible) startFollow(inst, FOLLOW_MS);
  }

  function updateInstance(inst: Instance): void {
    if (!inst.el.isConnected) {
      destroyInstance(inst);
      return;
    }
    const cs = getComputedStyle(inst.el);
    if (inst.allowY) layoutBar(inst, "y", cs);
    else {
      const bar = inst.bars.y;
      if (bar) hideBar(bar);
    }
    if (inst.allowX) layoutBar(inst, "x", cs);
    else {
      const bar = inst.bars.x;
      if (bar) hideBar(bar);
    }
  }

  function updateAllInstances(): void {
    for (const inst of Array.from(instances.values())) {
      if (!inst.el.isConnected) {
        destroyInstance(inst);
        continue;
      }
      updateInstance(inst);
    }
  }

  // ------------------------------------------------------------------------
  // Discovery
  // ------------------------------------------------------------------------

  function resolveRoot(el: HTMLElement): { root: HTMLElement; layer: Layer } {
    const dialog = el.closest("dialog");
    if (dialog instanceof HTMLElement) return { root: dialog, layer: "dialog" };
    if (el.classList.contains("trace-select-menu")) {
      return { root: document.body, layer: "menu" };
    }
    if (el.closest(".detail-drawer")) {
      return { root: document.body, layer: "raised" };
    }
    return { root: document.body, layer: "default" };
  }

  function createInstance(el: HTMLElement, allowY: boolean, allowX: boolean): Instance {
    const { root, layer } = resolveRoot(el);
    const attrObserver = new MutationObserver(() => {
      if (!inst.el.isConnected) return;
      startFollow(inst, FOLLOW_MS);
      pendingUpdateAll = true;
      scheduleFrame();
    });
    attrObserver.observe(el, {
      attributes: true,
      attributeFilter: ["style", "class", "dir", "data-state"],
    });
    const motionAncestor = el.closest(".lg-dialog-card, .lg-modal-card");
    if (motionAncestor && motionAncestor !== el) {
      attrObserver.observe(motionAncestor, {
        attributes: true,
        attributeFilter: ["style", "class"],
      });
    }
    const resizeObserver = new ResizeObserver(() => {
      if (!inst.el.isConnected) return;
      startFollow(inst, FOLLOW_MS);
      pendingUpdateAll = true;
      scheduleFrame();
    });
    resizeObserver.observe(el);

    const inst: Instance = {
      el,
      root,
      layer,
      allowY,
      allowX,
      bars: {},
      clipAncestors: [],
      followUntil: 0,
      resizeObserver,
      attrObserver,
    };
    refreshClipAncestors(inst);
    instances.set(el, inst);
    return inst;
  }

  function evaluateElement(el: HTMLElement): void {
    if (!el.isConnected) return;
    const tag = el.tagName;
    if (SKIP_TAGS.has(tag)) return;
    if (isOptedOut(el)) {
      const existing = instances.get(el);
      if (existing) destroyInstance(existing);
      return;
    }
    // Fast path: only elements that actually overflow right now need the
    // expensive computed-style read. Ancestors of DOM mutations are rechecked
    // as content grows, so auto-overflow containers are discovered when their
    // first scrollbar is needed.
    const overY = el.scrollHeight > el.clientHeight + 1;
    const overX = el.scrollWidth > el.clientWidth + 1;
    const existing = instances.get(el);
    if (!overY && !overX) return;

    const style = getComputedStyle(el);
    const oy = style.overflowY;
    const ox = style.overflowX;
    const allowY = oy === "auto" || oy === "scroll" || oy === "overlay";
    const allowX = ox === "auto" || ox === "scroll" || ox === "overlay";
    if (!allowY && !allowX) {
      if (existing) destroyInstance(existing);
      return;
    }
    let inst = existing;
    if (!inst) {
      inst = createInstance(el, allowY, allowX);
    } else if (inst.allowY !== allowY || inst.allowX !== allowX) {
      inst.allowY = allowY;
      inst.allowX = allowX;
      refreshClipAncestors(inst);
    }
  }

  function scanTree(root: Node): void {
    if (root.nodeType === Node.ELEMENT_NODE) {
      const el = root as HTMLElement;
      if (isOverlayNode(el) || el.classList.contains(TOOLTIP_CLASS)) return;
      evaluateElement(el);
    }
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    let next = walker.nextNode();
    while (next) {
      if (next instanceof HTMLElement) {
        if (
          next.classList.contains(OVERLAY_CLASS) ||
          next.classList.contains(TOOLTIP_CLASS)
        ) {
          next = walker.nextNode();
          continue;
        }
        evaluateElement(next);
      }
      next = walker.nextNode();
    }
  }

  function evaluateAncestors(start: Element | null, checked?: Set<Element>): void {
    let node = start;
    let guard = 0;
    while (node && node !== document.body && guard < MAX_ANCESTOR_WALK) {
      guard += 1;
      const already = checked?.has(node) ?? false;
      if (!already) {
        checked?.add(node);
        if (node instanceof HTMLElement) evaluateElement(node);
      }
      node = node.parentElement;
    }
  }

  // ------------------------------------------------------------------------
  // Scheduling
  // ------------------------------------------------------------------------

  function followTick(now: number): void {
    followFrame = 0;
    if (disposed) return;
    let any = false;
    for (const inst of Array.from(instances.values())) {
      if (inst.followUntil > now) {
        any = true;
        updateInstance(inst);
      } else if (inst.followUntil !== 0) {
        inst.followUntil = 0;
      }
    }
    if (any && !followFrame) {
      followFrame = window.requestAnimationFrame(followTick);
    }
  }

  function startFollow(inst: Instance, ms: number): void {
    const until = performance.now() + ms;
    if (until > inst.followUntil) inst.followUntil = until;
    if (!followFrame) followFrame = window.requestAnimationFrame(followTick);
  }

  function flush(): void {
    if (disposed) return;
    let dirty = pendingUpdateAll;
    if (pendingFullScan) {
      pendingFullScan = false;
      if (document.body) scanTree(document.body);
      dirty = true;
    }
    const added = pendingAdded.splice(0);
    if (added.length) dirty = true;
    for (const node of added) {
      if (!node.isConnected) continue;
      if (node.nodeType === Node.ELEMENT_NODE) {
        const el = node as HTMLElement;
        if (isOverlayNode(el) || el.classList.contains(TOOLTIP_CLASS)) continue;
        scanTree(el);
      } else if (node.nodeType === Node.DOCUMENT_FRAGMENT_NODE) {
        scanTree(node);
      }
      evaluateAncestors(node.parentElement);
    }
    const changed = pendingChanged.splice(0);
    if (changed.length) dirty = true;
    if (changed.length) {
      const checked = new Set<Element>();
      for (const el of changed) {
        if (el.isConnected) evaluateAncestors(el, checked);
      }
    }
    pendingUpdateAll = false;
    if (dirty) updateAllInstances();
  }

  function scheduleFrame(): void {
    if (frameId || disposed) return;
    frameId = window.requestAnimationFrame(() => {
      frameId = 0;
      flush();
    });
  }

  function requestFullScan(): void {
    pendingFullScan = true;
    pendingUpdateAll = true;
    scheduleFrame();
  }

  // ------------------------------------------------------------------------
  // Observers and listeners
  // ------------------------------------------------------------------------

  const mutationObserver = new MutationObserver((mutations) => {
    let need = false;
    for (const mutation of mutations) {
      if (mutation.type === "childList") {
        for (const node of mutation.addedNodes) {
          if (node.nodeType === Node.ELEMENT_NODE) {
            const el = node as Element;
            if (isOverlayNode(el) || el.classList.contains(TOOLTIP_CLASS)) continue;
            pendingAdded.push(node);
          } else if (node.nodeType === Node.DOCUMENT_FRAGMENT_NODE) {
            pendingAdded.push(node);
          }
        }
        if (mutation.target instanceof Element) {
          pendingChanged.push(mutation.target);
        } else if (mutation.target.parentElement) {
          pendingChanged.push(mutation.target.parentElement);
        }
        need = true;
      } else if (mutation.type === "characterData") {
        const parent = mutation.target.parentElement;
        if (parent) {
          if (
            parent.classList.contains(TOOLTIP_CLASS) ||
            parent.closest(`.${OVERLAY_CLASS}`)
          ) {
            continue;
          }
          pendingChanged.push(parent);
          need = true;
        }
      } else if (mutation.type === "attributes") {
        if (!(mutation.target instanceof Element)) continue;
        if (mutation.attributeName === "dir") {
          pendingUpdateAll = true;
          need = true;
        } else if (mutation.attributeName === "open" || mutation.attributeName === "hidden") {
          pendingAdded.push(mutation.target);
          pendingUpdateAll = true;
          need = true;
        }
      }
    }
    if (need) {
      pendingUpdateAll = true;
      scheduleFrame();
    }
  });

  mutationObserver.observe(html, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
    attributeFilter: ["open", "dir", "hidden"],
  });

  const onScroll = (event: Event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const inst = instances.get(target as HTMLElement);
    if (!inst) return;
    for (const axis of ["y", "x"] as const) {
      const bar = inst.bars[axis];
      if (bar && bar.visible) {
        noteBarScroll(bar);
        positionBar(bar, inst);
      }
    }
    pendingUpdateAll = true;
    scheduleFrame();
  };
  document.addEventListener("scroll", onScroll, { capture: true, passive: true });

  const onResize = () => {
    pendingUpdateAll = true;
    scheduleFrame();
    if (resizeTimer) window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(() => {
      resizeTimer = 0;
      if (!disposed) requestFullScan();
    }, 180);
  };
  window.addEventListener("resize", onResize, { passive: true });

  const onTransitionEvent = (event: Event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    let touched = false;
    for (const inst of instances.values()) {
      if (inst.el === target || target.contains(inst.el)) {
        startFollow(inst, FOLLOW_MS);
        touched = true;
      }
    }
    if (touched) {
      pendingUpdateAll = true;
      scheduleFrame();
    }
  };
  document.addEventListener("transitionrun", onTransitionEvent, true);
  document.addEventListener("transitionstart", onTransitionEvent, true);
  document.addEventListener("animationstart", onTransitionEvent, true);

  html.setAttribute("data-adaptive-scrollbars", "on");

  if (document.fonts?.ready) {
    void document.fonts.ready.then(() => {
      if (!disposed) requestFullScan();
    });
  }

  requestFullScan();

  return () => {
    disposed = true;
    if (frameId) window.cancelAnimationFrame(frameId);
    if (followFrame) window.cancelAnimationFrame(followFrame);
    if (resizeTimer) window.clearTimeout(resizeTimer);
    frameId = 0;
    followFrame = 0;
    resizeTimer = 0;
    mutationObserver.disconnect();
    document.removeEventListener("scroll", onScroll, true);
    window.removeEventListener("resize", onResize);
    document.removeEventListener("transitionrun", onTransitionEvent, true);
    document.removeEventListener("transitionstart", onTransitionEvent, true);
    document.removeEventListener("animationstart", onTransitionEvent, true);
    for (const inst of Array.from(instances.values())) destroyInstance(inst);
    instances.clear();
    html.removeAttribute("data-adaptive-scrollbars");
    html.removeAttribute("data-scrollbar-dragging");
  };
}

function supportsWebkitScrollbars(): boolean {
  try {
    if (
      window.CSS &&
      typeof window.CSS.supports === "function" &&
      window.CSS.supports("selector(::-webkit-scrollbar)")
    ) {
      return true;
    }
  } catch {
    // Fall through to the Chromium user-agent check.
  }
  return /Chrome\//.test(navigator.userAgent) && !/Firefox\//.test(navigator.userAgent);
}

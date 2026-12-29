import { safeHref } from "./format";

/** Open a validated http(s) URL in the user's default browser. */
export async function openExternal(url: string | undefined | null): Promise<void> {
  const href = safeHref(url);
  if (href === "#") return;
  const bridge = window.nativeApi;
  if (bridge) {
    try {
      await bridge.openExternal(href);
      return;
    } catch {
      // Fall through to window.open, which the desktop shell intercepts.
    }
  }
  window.open(href, "_blank", "noopener,noreferrer");
}

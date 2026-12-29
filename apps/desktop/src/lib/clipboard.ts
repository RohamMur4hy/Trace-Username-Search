/**
 * Copy one exact string on an explicit user action. In the desktop shell this
 * goes through the main-process clipboard IPC, because renderer clipboard
 * permissions are intentionally denied and the global no-copy guard blocks
 * synthetic copy/cut events. Browser dev falls back to the async Clipboard API
 * when it is available, and simply reports failure otherwise.
 */
export async function copyTextExact(text: string): Promise<boolean> {
  if (!text) return false;

  const bridge = window.nativeApi;
  if (bridge?.writeClipboard) {
    try {
      return (await bridge.writeClipboard(text)) === true;
    } catch {
      // Fall through to the web API; a broken bridge should fail softly.
    }
  }

  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Permission denied, insecure context or missing document focus.
  }

  return false;
}

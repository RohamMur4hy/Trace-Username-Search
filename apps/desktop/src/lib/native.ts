export interface NativeSaveDialogOptions {
  title?: string;
  defaultPath?: string;
  filters?: Array<{ name: string; extensions: string[] }>;
}

export interface ServerInfo {
  port: number;
  token: string;
}

export interface NativeApi {
  getServerInfo(): Promise<ServerInfo>;
  showSaveDialog(options: NativeSaveDialogOptions): Promise<string | null>;
  openExternal(url: string): Promise<void>;
  writeClipboard(text: string): Promise<boolean>;
}

declare global {
  interface Window {
    nativeApi?: NativeApi;
  }
}

export function nativeApi(): NativeApi {
  const bridge = window.nativeApi;
  if (!bridge) {
    throw new Error("Trace desktop bridge is unavailable");
  }
  return bridge;
}

import type {
  AppInfo,
  AppSettings,
  CatalogData,
  CreateScanResponse,
  CustomProvidersResponse,
  DashboardStats,
  ExportResponse,
  Health,
  PruneCacheResponse,
  ProviderStatus,
  Scan,
  ScanEvent,
  ScanHistoryFilters,
  ScanListResponse,
  ScanMode,
  SearchCredentials,
} from "./types";
import { nativeApi, type ServerInfo } from "./lib/native";

export type ExportFormat = "json" | "csv" | "html";

const EXPORT_FILTERS: Record<ExportFormat, { name: string; extensions: string[] }> = {
  json: { name: "JSON", extensions: ["json"] },
  csv: { name: "CSV", extensions: ["csv"] },
  html: { name: "HTML", extensions: ["html"] },
};

let serverInfoPromise: Promise<ServerInfo> | null = null;

function serverInfo(): Promise<ServerInfo> {
  if (!serverInfoPromise) {
    let bridge;
    try {
      bridge = nativeApi();
    } catch (error) {
      return Promise.reject(error);
    }
    serverInfoPromise = Promise.resolve(bridge.getServerInfo())
      .then((info) => {
        if (!info || !Number.isInteger(info.port) || info.port <= 0 || info.port > 65535) {
          throw new Error("Trace server returned an invalid port");
        }
        if (typeof info.token !== "string") {
          throw new Error("Trace server returned an invalid session token");
        }
        return { port: info.port, token: info.token };
      })
      .catch((error) => {
        serverInfoPromise = null;
        throw error;
      });
  }
  return serverInfoPromise;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { port, token } = await serverInfo();
  const response = await fetch(`http://127.0.0.1:${port}/${command}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Trace-Token": token },
    body: JSON.stringify(args ?? {}),
  });
  if (!response.ok) {
    const message = await response.text();
    throw new Error(message || `Trace command failed: ${command}`);
  }
  return (await response.json()) as T;
}

export const api = {
  health: () => invoke<Health>("health"),
  catalog: () => invoke<CatalogData>("catalog"),
  providers: () => invoke<ProviderStatus>("providers"),
  appInfo: () => invoke<AppInfo>("app_info"),

  listScans: (filters: ScanHistoryFilters = {}) =>
    invoke<ScanListResponse>("list_scans", {
      filters: {
        q: filters.query?.trim() || null,
        status: filters.status || null,
        mode: filters.mode || null,
        sort: filters.sort || null,
        limit: filters.limit ?? null,
        offset: filters.offset ?? null,
      },
    }),

  getScan: (id: string) => invoke<Scan>("get_scan", { scanId: id }),

  deleteAllScans: () => invoke<{ ok: boolean; deleted: number }>("delete_all_scans"),

  createScan: (payload: {
    username: string;
    mode: ScanMode;
    include_search: boolean;
    concurrency: number;
  }) => invoke<CreateScanResponse>("create_scan", { payload }),

  cancelScan: (id: string) => invoke<{ ok: boolean }>("cancel_scan", { scanId: id }),

  deleteScan: (id: string) => invoke<{ ok: boolean }>("delete_scan", { scanId: id }),

  /** Render an export, ask the user where to save it, and write it to disk. */
  exportScan: async (id: string, format: ExportFormat): Promise<ExportResponse> => {
    const prepared = await invoke<ExportResponse>("export_scan", {
      scanId: id,
      format,
      path: null,
    });
    const chosen = await nativeApi().showSaveDialog({
      title: prepared.filename,
      defaultPath: prepared.filename,
      filters: [EXPORT_FILTERS[format]],
    });
    if (!chosen) {
      return { saved: false, path: null, filename: prepared.filename };
    }
    return invoke<ExportResponse>("export_scan", {
      scanId: id,
      format,
      path: chosen,
    });
  },

  loadSettings: () => invoke<AppSettings>("load_settings"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("save_settings", { settings }),

  loadCredentials: () => invoke<SearchCredentials>("load_credentials"),
  saveCredentials: (credentials: SearchCredentials) =>
    invoke<ProviderStatus>("save_credentials", { credentials }),

  getCustomProviders: () => invoke<CustomProvidersResponse>("get_custom_providers"),
  saveCustomProviders: (json: string) => invoke<CatalogData>("save_custom_providers", { json }),

  pruneCache: (maxAgeSeconds?: number) =>
    invoke<PruneCacheResponse>("prune_cache", { maxAgeSeconds: maxAgeSeconds ?? null }),

  dashboardStats: () => invoke<DashboardStats>("dashboard_stats"),

  /** Subscribe to live scan broadcasts emitted by the Rust engine. */
  onScanEvent: async (handler: (event: ScanEvent) => void): Promise<() => void> => {
    const { port, token } = await serverInfo();
    const socket = new WebSocket(
      `ws://127.0.0.1:${port}/ws/scan-events?token=${encodeURIComponent(token)}`,
    );
    let closed = false;
    const handleMessage = (event: MessageEvent) => {
      if (closed) return;
      try {
        handler(JSON.parse(String(event.data)) as ScanEvent);
      } catch (error) {
        console.error("Trace: invalid scan event payload", error);
      }
    };
    socket.addEventListener("message", handleMessage);
    await new Promise<void>((resolve, reject) => {
      const cleanup = () => {
        socket.removeEventListener("open", handleOpen);
        socket.removeEventListener("error", handleError);
        socket.removeEventListener("close", handleClose);
      };
      const fail = (message: string) => {
        closed = true;
        cleanup();
        socket.removeEventListener("message", handleMessage);
        try {
          socket.close();
        } catch {
          // Ignore close failures on a socket that never opened.
        }
        reject(new Error(message));
      };
      const handleOpen = () => {
        cleanup();
        resolve();
      };
      const handleError = () => fail("Could not connect to the Trace scan event stream");
      const handleClose = () => fail("Trace scan event stream closed before connecting");
      socket.addEventListener("open", handleOpen);
      socket.addEventListener("error", handleError);
      socket.addEventListener("close", handleClose);
    });
    return () => {
      if (closed) return;
      closed = true;
      socket.removeEventListener("message", handleMessage);
      if (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING) {
        socket.close();
      }
    };
  },
};

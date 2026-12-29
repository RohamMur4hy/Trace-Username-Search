const {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  ipcMain,
  Menu,
  protocol,
  session,
  shell,
} = require("electron");
const { spawn, spawnSync } = require("node:child_process");
const { randomBytes } = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");

const APP_SCHEME = "trace";
const APP_HOST = "app";
const APP_TITLE = "Trace";
const APP_ID = "com.trace.desktop";
const DEV_SERVER_URL = (process.env.TRACE_DEV_SERVER_URL || "").trim();
const CONTENT_SECURITY_POLICY = [
  "default-src 'self'",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: https:",
  "font-src 'self' data:",
  "connect-src 'self' http://127.0.0.1:* ws://127.0.0.1:*",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");
const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".ico": "image/x-icon",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
  ".ttf": "font/ttf",
  ".map": "application/json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".wasm": "application/wasm",
};

// The built Vite app uses root-relative asset and font URLs (`/assets/...`,
// `/fonts/...`). Serving `dist/` from a privileged custom scheme keeps those
// URLs intact in the packaged app without modifying the frontend build.
protocol.registerSchemesAsPrivileged([
  {
    scheme: APP_SCHEME,
    privileges: {
      standard: true,
      secure: true,
      supportFetchAPI: true,
      corsEnabled: true,
      stream: true,
    },
  },
]);

app.setName(APP_TITLE);

function homeDir() {
  return process.env.USERPROFILE || process.env.HOME || process.cwd();
}

function defaultLocalDataBase() {
  if (process.platform === "win32") {
    return process.env.LOCALAPPDATA || path.join(homeDir(), "AppData", "Local");
  }
  if (process.platform === "linux") {
    return process.env.XDG_DATA_HOME || path.join(homeDir(), ".local", "share");
  }
  return (
    process.env.APPDATA || path.join(homeDir(), "Library", "Application Support")
  );
}

function defaultRoamingDataBase() {
  if (process.platform === "win32") {
    return process.env.APPDATA || path.join(homeDir(), "AppData", "Roaming");
  }
  if (process.platform === "linux") {
    return process.env.XDG_CONFIG_HOME || path.join(homeDir(), ".config");
  }
  return (
    process.env.APPDATA || path.join(homeDir(), "Library", "Application Support")
  );
}

// Keep Chromium's profile cache out of the roaming data files and make test
// runs with isolated TRACE_*_DATA_DIR overrides fully self-contained.
function initialLocalDataDir() {
  if (process.env.TRACE_LOCAL_DATA_DIR) {
    return path.resolve(process.env.TRACE_LOCAL_DATA_DIR);
  }
  return path.join(defaultLocalDataBase(), "Trace");
}

app.setPath("userData", path.join(initialLocalDataDir(), "electron"));

let mainWindow = null;
let serverChild = null;
let serverExitPromise = null;
let serverPort = 0;
let serverToken = "";
let serverExited = false;
let serverStopPromise = null;
let allowQuit = false;
let quitting = false;

function serverBinaryName() {
  return process.platform === "win32" ? "trace-app.exe" : "trace-app";
}

function resolveServerBinary() {
  if (process.env.TRACE_SERVER_BIN) {
    return path.resolve(process.env.TRACE_SERVER_BIN);
  }
  const binaryName = serverBinaryName();
  if (app.isPackaged) {
    return path.join(process.resourcesPath, binaryName);
  }
  const root = path.resolve(__dirname, "..", "..", "..");
  const profile = process.env.TRACE_SERVER_PROFILE === "release" ? "release" : "debug";
  const candidates = [
    path.join(root, "target", profile, binaryName),
    path.join(root, "target", profile === "release" ? "debug" : "release", binaryName),
  ];
  return candidates.find((candidate) => fs.existsSync(candidate)) || candidates[0];
}

function resolveDataDirs() {
  // TRACE_*_DATA_DIR overrides keep test launches self-contained; otherwise
  // use the platform convention (Windows LOCALAPPDATA/APPDATA, Linux XDG).
  const localDir =
    process.env.TRACE_LOCAL_DATA_DIR ||
    path.join(defaultLocalDataBase(), "Trace");
  const roamingDir =
    process.env.TRACE_ROAMING_DATA_DIR ||
    path.join(defaultRoamingDataBase(), "Trace");
  return { localDir, roamingDir };
}

function windowIconPath() {
  if (process.platform !== "linux") return undefined;
  const packagedIcon = path.join(process.resourcesPath, "icon.png");
  if (app.isPackaged && fs.existsSync(packagedIcon)) return packagedIcon;
  const devIcon = path.join(__dirname, "..", "server", "icons", "icon.png");
  return fs.existsSync(devIcon) ? devIcon : undefined;
}

function waitForExit(exitPromise, timeoutMs) {
  return new Promise((resolve) => {
    let timer = null;
    const timeout = new Promise((resolveTimeout) => {
      timer = setTimeout(() => resolveTimeout(false), timeoutMs);
    });
    Promise.race([exitPromise.then(() => true), timeout]).then((exited) => {
      if (timer) clearTimeout(timer);
      resolve(exited);
    });
  });
}

function forceKillTree(child) {
  return new Promise((resolve) => {
    if (!child || !child.pid || serverExited) {
      resolve();
      return;
    }
    if (process.platform !== "win32") {
      try {
        child.kill("SIGKILL");
      } catch {
        // Ignore already-exited processes.
      }
      resolve();
      return;
    }
    let settled = false;
    const killer = spawn("taskkill", ["/pid", String(child.pid), "/T", "/F"], {
      windowsHide: true,
      stdio: "ignore",
    });
    const finish = () => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve();
    };
    const timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {
        // Ignore already-exited processes.
      }
      finish();
    }, 2500);
    killer.once("exit", finish);
    killer.once("error", () => {
      try {
        child.kill("SIGKILL");
      } catch {
        // Ignore already-exited processes.
      }
      finish();
    });
  });
}

function startServer() {
  return new Promise((resolve, reject) => {
    const binary = resolveServerBinary();
    if (!fs.existsSync(binary)) {
      reject(new Error(`Trace server binary not found: ${binary}`));
      return;
    }
    const { localDir, roamingDir } = resolveDataDirs();
    fs.mkdirSync(localDir, { recursive: true });
    fs.mkdirSync(roamingDir, { recursive: true });

    serverToken = randomBytes(32).toString("hex");
    const env = {
      ...process.env,
      TRACE_LOCAL_DATA_DIR: localDir,
      TRACE_ROAMING_DATA_DIR: roamingDir,
      TRACE_SERVER_TOKEN: serverToken,
    };
    let settled = false;
    let stdoutBuffer = "";
    let stderrBuffer = "";

    const child = spawn(binary, [], {
      env,
      stdio: ["pipe", "pipe", "pipe"],
      windowsHide: true,
    });
    serverChild = child;
    serverExited = false;
    let markExit;
    serverExitPromise = new Promise((resolveExit) => {
      markExit = resolveExit;
    });

    const timeout = setTimeout(() => {
      fail(new Error("Timed out waiting for the Trace server to start"));
    }, 30000);

    function fail(error) {
      if (settled) return;
      settled = true;
      clearTimeout(timeout);
      try {
        child.kill();
      } catch {
        // Ignore already-exited processes.
      }
      reject(error);
    }

    function handleStdoutLine(line) {
      if (!settled) {
        const match = /^TRACE_PORT:(\d+)\s*$/.exec(line.trim());
        if (match) {
          const port = Number(match[1]);
          if (Number.isInteger(port) && port > 0 && port <= 65535) {
            settled = true;
            clearTimeout(timeout);
            serverPort = port;
            resolve(port);
            return;
          }
        }
      }
      if (line.trim()) {
        console.log(`[trace-server] ${line}`);
      }
    }

    child.on("error", (error) => {
      fail(new Error(`Could not start Trace server: ${error.message}`));
    });

    child.on("exit", (code, signal) => {
      serverExited = true;
      markExit();
      if (!settled) {
        fail(
          new Error(
            `Trace server exited before startup (code ${code ?? "null"}, signal ${signal ?? "null"})`,
          ),
        );
        return;
      }
      if (!quitting) {
        console.error(
          `Trace server exited unexpectedly (code ${code ?? "null"}, signal ${signal ?? "null"})`,
        );
        if (app.isReady()) app.quit();
      }
    });

    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdoutBuffer += chunk;
      let newlineIndex = stdoutBuffer.indexOf("\n");
      while (newlineIndex >= 0) {
        const line = stdoutBuffer.slice(0, newlineIndex).replace(/\r$/, "");
        stdoutBuffer = stdoutBuffer.slice(newlineIndex + 1);
        handleStdoutLine(line);
        newlineIndex = stdoutBuffer.indexOf("\n");
      }
    });

    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk) => {
      stderrBuffer += chunk;
      let newlineIndex = stderrBuffer.indexOf("\n");
      while (newlineIndex >= 0) {
        const line = stderrBuffer.slice(0, newlineIndex).replace(/\r$/, "");
        stderrBuffer = stderrBuffer.slice(newlineIndex + 1);
        if (line.trim()) console.error(`[trace-server] ${line}`);
        newlineIndex = stderrBuffer.indexOf("\n");
      }
    });

    child.stdin.on("error", () => {
      // The server may exit right before stdin is closed during shutdown.
    });
  });
}

function stopServer() {
  if (serverStopPromise) return serverStopPromise;
  serverStopPromise = (async () => {
    const child = serverChild;
    const exitPromise = serverExitPromise;
    if (!child || !exitPromise || serverExited) return;

    if (serverPort) {
      const controller = new AbortController();
      const abortTimer = setTimeout(() => controller.abort(), 1500);
      try {
        await fetch(`http://127.0.0.1:${serverPort}/shutdown`, {
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            "X-Trace-Token": serverToken,
          },
          body: "{}",
          signal: controller.signal,
        });
      } catch {
        // The server may close the connection before the response is read.
      } finally {
        clearTimeout(abortTimer);
      }
    }

    try {
      child.stdin.end();
    } catch {
      // Stdin may already be closed.
    }

    const exited = await waitForExit(exitPromise, 7000);
    if (exited || serverExited) return;

    console.warn("Trace server did not exit gracefully; terminating process tree");
    await forceKillTree(child);
    await waitForExit(exitPromise, 1500);
  })();
  return serverStopPromise;
}

function registerAppProtocol() {
  const distDir = path.resolve(__dirname, "..", "dist");
  const distPrefix = distDir.endsWith(path.sep) ? distDir : `${distDir}${path.sep}`;
  protocol.handle(APP_SCHEME, async (request) => {
    try {
      const url = new URL(request.url);
      let pathname = decodeURIComponent(url.pathname);
      if (!pathname || pathname === "/") pathname = "/index.html";
      const filePath = path.resolve(distDir, pathname.replace(/^\/+/, ""));
      if (filePath !== distDir && !filePath.startsWith(distPrefix)) {
        return new Response("Not found", { status: 404 });
      }
      const data = await fs.promises.readFile(filePath);
      const contentType =
        MIME_TYPES[path.extname(filePath).toLowerCase()] || "application/octet-stream";
      return new Response(data, {
        status: 200,
        headers: {
          "Content-Type": contentType,
          "Cache-Control": "no-cache",
          "Content-Security-Policy": CONTENT_SECURITY_POLICY,
          "X-Content-Type-Options": "nosniff",
        },
      });
    } catch {
      return new Response("Not found", { status: 404 });
    }
  });
}

function sanitizeSaveDialogOptions(raw) {
  const options = {};
  if (!raw || typeof raw !== "object") return options;
  if (typeof raw.title === "string" && raw.title) options.title = raw.title;
  if (typeof raw.defaultPath === "string" && raw.defaultPath) {
    options.defaultPath = raw.defaultPath;
  }
  if (Array.isArray(raw.filters)) {
    const filters = raw.filters
      .filter(
        (filter) =>
          filter &&
          typeof filter === "object" &&
          typeof filter.name === "string" &&
          Array.isArray(filter.extensions),
      )
      .map((filter) => ({
        name: filter.name,
        extensions: filter.extensions.filter((ext) => typeof ext === "string" && ext),
      }))
      .filter((filter) => filter.extensions.length > 0);
    if (filters.length > 0) options.filters = filters;
  }
  return options;
}

function registerIpc() {
  ipcMain.handle("trace:get-server-info", () => ({ port: serverPort, token: serverToken }));
  ipcMain.handle("trace:open-external", (_event, rawUrl) => {
    if (typeof rawUrl === "string") openExternalIfSafe(rawUrl);
  });
  ipcMain.handle("trace:show-save-dialog", async (event, rawOptions) => {
    const owner = BrowserWindow.fromWebContents(event.sender) || mainWindow;
    const options = sanitizeSaveDialogOptions(rawOptions);
    const result = owner
      ? await dialog.showSaveDialog(owner, options)
      : await dialog.showSaveDialog(options);
    return result.canceled || !result.filePath ? null : result.filePath;
  });
  // Contextual copy buttons in the renderer use this explicit, validated
  // channel. Renderer clipboard permissions stay denied; only the exact text
  // the user asked to copy is written, and only when it is a sane string.
  ipcMain.handle("trace:write-clipboard", (_event, rawText) => {
    if (typeof rawText !== "string" || rawText.length === 0 || rawText.length > 65536) {
      return false;
    }
    try {
      clipboard.writeText(rawText);
      return true;
    } catch (error) {
      console.error(`Trace: could not write clipboard: ${error.message}`);
      return false;
    }
  });
}

function lockDownSession() {
  const ses = session.defaultSession;
  // The app needs no camera, microphone, geolocation, notifications or web
  // clipboard permissions; deny every renderer permission request. Contextual
  // copy actions go through the main-process clipboard IPC instead.
  ses.setPermissionRequestHandler((_webContents, _permission, callback) => callback(false));
  ses.setPermissionCheckHandler(() => false);
}

function openExternalIfSafe(rawUrl) {
  try {
    const url = new URL(rawUrl);
    if (!["http:", "https:", "mailto:", "tel:"].includes(url.protocol)) return;
    void shell.openExternal(url.toString()).catch((error) => {
      console.error(`Trace: could not open external URL: ${error.message}`);
    });
  } catch {
    // Ignore malformed URLs.
  }
}

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1320,
    height: 880,
    minWidth: 900,
    minHeight: 620,
    resizable: true,
    useContentSize: true,
    title: APP_TITLE,
    icon: windowIconPath(),
    show: false,
    backgroundColor: "#06080a",
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      webSecurity: true,
      spellcheck: false,
      // DevTools stay available for the Vite dev workflow only; the packaged
      // app cannot be inspected or used to copy content from the page.
      devTools: Boolean(DEV_SERVER_URL),
    },
  });

  mainWindow.on("page-title-updated", (event) => {
    event.preventDefault();
  });

  mainWindow.once("ready-to-show", () => {
    if (mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.center();
      mainWindow.show();
    }
  });

  mainWindow.on("closed", () => {
    mainWindow = null;
  });

  const webContents = mainWindow.webContents;
  // Block copy/cut shortcuts, page save/print/view-source and DevTools
  // shortcuts at the shell level (defense in depth on top of the renderer's
  // no-copy guard). Ctrl+V paste and Ctrl+A inside form fields still work.
  webContents.on("before-input-event", (event, input) => {
    if (input.type !== "keyDown") return;
    const key = String(input.key || "").toLowerCase();
    const modifier = input.control || input.meta;
    const blockedCopy =
      modifier &&
      !input.alt &&
      (key === "c" ||
        key === "x" ||
        key === "insert" ||
        key === "s" ||
        key === "p" ||
        key === "u");
    const blockedDevTools =
      !DEV_SERVER_URL &&
      (key === "f12" ||
        (modifier && input.shift && (key === "i" || key === "j" || key === "c")));
    if (blockedCopy || blockedDevTools) {
      event.preventDefault();
    }
  });

  webContents.setWindowOpenHandler(({ url }) => {
    openExternalIfSafe(url);
    return { action: "deny" };
  });

  let allowedOrigin = null;
  if (DEV_SERVER_URL) {
    try {
      allowedOrigin = new URL(DEV_SERVER_URL).origin;
    } catch {
      allowedOrigin = null;
    }
  }
  webContents.on("will-navigate", (event, url) => {
    let target;
    try {
      target = new URL(url);
    } catch {
      return;
    }
    const isAppNavigation = DEV_SERVER_URL
      ? target.origin === allowedOrigin
      : target.protocol === `${APP_SCHEME}:` && target.host === APP_HOST;
    if (isAppNavigation) return;
    event.preventDefault();
    openExternalIfSafe(url);
  });

  webContents.on("did-fail-load", (_event, errorCode, errorDescription, validatedURL) => {
    console.error(`Trace: failed to load ${validatedURL} (${errorCode}): ${errorDescription}`);
  });

  if (DEV_SERVER_URL) {
    mainWindow.loadURL(DEV_SERVER_URL).catch((error) => {
      console.error(`Trace: failed to load dev server: ${error.message}`);
    });
  } else {
    mainWindow.loadURL(`${APP_SCHEME}://${APP_HOST}/index.html`).catch((error) => {
      console.error(`Trace: failed to load application: ${error.message}`);
    });
  }
}

app.on("before-quit", (event) => {
  if (allowQuit) return;
  event.preventDefault();
  if (quitting) return;
  quitting = true;
  stopServer()
    .catch((error) => {
      console.error(`Trace: failed to stop server cleanly: ${error.message}`);
    })
    .finally(() => {
      allowQuit = true;
      app.quit();
    });
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") app.quit();
});

app.on("activate", () => {
  if (BrowserWindow.getAllWindows().length === 0 && serverPort) createWindow();
});

process.on("exit", () => {
  if (!serverChild || serverExited) return;
  try {
    if (process.platform === "win32" && serverChild.pid) {
      spawnSync("taskkill", ["/pid", String(serverChild.pid), "/T", "/F"], {
        windowsHide: true,
        stdio: "ignore",
      });
    } else {
      serverChild.kill("SIGKILL");
    }
  } catch {
    // Best-effort last-resort cleanup.
  }
});

app.whenReady().then(async () => {
  app.setAppUserModelId(APP_ID);
  Menu.setApplicationMenu(null);
  lockDownSession();
  registerAppProtocol();
  registerIpc();
  try {
    await startServer();
  } catch (error) {
    console.error(error);
    dialog.showErrorBox(
      APP_TITLE,
      `Trace could not start.\n\n${error instanceof Error ? error.message : String(error)}`,
    );
    app.quit();
    return;
  }
  createWindow();
});

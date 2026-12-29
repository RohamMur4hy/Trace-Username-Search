import { spawn, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const appDir = path.resolve(__dirname, "..");
const rootDir = path.resolve(appDir, "..", "..");
const isWindows = process.platform === "win32";

function killTree(child) {
  if (!child || !child.pid) return;
  if (isWindows) {
    spawnSync("taskkill", ["/pid", String(child.pid), "/T", "/F"], {
      windowsHide: true,
      stdio: "ignore",
    });
  } else {
    try {
      child.kill("SIGTERM");
    } catch {
      // Ignore already-exited processes.
    }
  }
}

console.log("[trace] building Rust server (debug)...");
const build = spawnSync("cargo", ["build", "-p", "trace-app"], {
  cwd: rootDir,
  stdio: "inherit",
});
if (build.error) {
  console.error(`[trace] failed to run cargo: ${build.error.message}`);
  process.exit(1);
}
if (build.status !== 0) {
  process.exit(build.status ?? 1);
}

const serverBin = path.join(
  rootDir,
  "target",
  "debug",
  isWindows ? "trace-app.exe" : "trace-app",
);
if (!fs.existsSync(serverBin)) {
  console.error(`[trace] server binary not found at ${serverBin}`);
  process.exit(1);
}

const viteBin = path.join(appDir, "node_modules", "vite", "bin", "vite.js");
if (!fs.existsSync(viteBin)) {
  console.error(`[trace] Vite CLI not found at ${viteBin}`);
  process.exit(1);
}

console.log("[trace] starting Vite dev server...");
const vite = spawn(process.execPath, [viteBin], {
  cwd: appDir,
  stdio: "inherit",
  env: process.env,
});

let electron = null;
let shuttingDown = false;

function shutdown(code) {
  if (shuttingDown) return;
  shuttingDown = true;
  if (electron && !electron.killed) killTree(electron);
  killTree(vite);
  process.exit(code ?? 0);
}

process.on("SIGINT", () => shutdown(130));
process.on("SIGTERM", () => shutdown(143));

vite.on("exit", (code) => {
  if (!shuttingDown && !electron) {
    console.error(`[trace] Vite exited before Electron started (code ${code ?? "null"})`);
    process.exit(code ?? 1);
  }
});

async function waitForVite() {
  const deadline = Date.now() + 60000;
  while (Date.now() < deadline) {
    if (shuttingDown) return false;
    try {
      const response = await fetch("http://127.0.0.1:1420/");
      if (response.ok) return true;
    } catch {
      // Vite is still starting.
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  return false;
}

const ready = await waitForVite();
if (!ready) {
  console.error("[trace] timed out waiting for Vite at http://127.0.0.1:1420");
  shutdown(1);
}

const require = createRequire(import.meta.url);
let electronPath;
try {
  electronPath = require("electron");
} catch (error) {
  console.error(`[trace] Electron is not installed: ${error.message}`);
  shutdown(1);
}

console.log("[trace] starting Electron...");
electron = spawn(electronPath, [appDir], {
  cwd: appDir,
  stdio: "inherit",
  env: {
    ...process.env,
    TRACE_DEV_SERVER_URL: "http://127.0.0.1:1420",
    TRACE_SERVER_BIN: serverBin,
    TRACE_SERVER_PROFILE: "debug",
  },
});

electron.on("error", (error) => {
  console.error(`[trace] failed to start Electron: ${error.message}`);
  shutdown(1);
});

electron.on("exit", (code) => {
  shutdown(code ?? 0);
});

const path = require("node:path");

const rootDir = path.resolve(__dirname, "..", "..");
const binaryName = process.platform === "win32" ? "trace-app.exe" : "trace-app";
const serverBinary = process.env.TRACE_SERVER_BIN
  ? path.resolve(process.env.TRACE_SERVER_BIN)
  : path.join(rootDir, "target", "release", binaryName);

module.exports = {
  appId: "com.trace.desktop",
  productName: "Trace",
  directories: {
    output: "release",
  },
  files: [
    "dist/**/*",
    "electron/**/*",
    "package.json",
    "!node_modules/**/*",
  ],
  extraResources: [
    {
      from: serverBinary,
      to: binaryName,
    },
  ],
  asar: true,
  win: {
    target: [{ target: "nsis", arch: ["x64"] }],
    icon: "server/icons/icon.ico",
  },
  nsis: {
    oneClick: false,
    perMachine: false,
    allowToChangeInstallationDirectory: true,
    createDesktopShortcut: true,
    createStartMenuShortcut: true,
    shortcutName: "Trace",
  },
  artifactName: "Trace-${version}-Setup.${ext}",
};

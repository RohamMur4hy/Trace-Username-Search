const path = require("node:path");

const rootDir = path.resolve(__dirname, "..", "..");
const binaryName = process.platform === "win32" ? "trace-app.exe" : "trace-app";
const serverBinary = process.env.TRACE_SERVER_BIN
  ? path.resolve(process.env.TRACE_SERVER_BIN)
  : path.join(rootDir, "target", "release", binaryName);
const linuxIcon = "server/icons/icon.png";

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
    {
      from: linuxIcon,
      to: "icon.png",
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
  linux: {
    target: [
      { target: "AppImage", arch: ["x64"] },
      { target: "deb", arch: ["x64"] },
    ],
    icon: linuxIcon,
    executableName: "trace",
    artifactName: "Trace-${version}-Linux-${arch}.${ext}",
    category: "Utility",
    synopsis: "Local-first username search and digital footprint scanner",
    description:
      "Open-source desktop app for username search and OSINT digital footprint scans. Public pages only: local SQLite history, evidence-based results, optional web search, and JSON/CSV/HTML exports.",
    maintainer: "Trace contributors",
    vendor: "Trace contributors",
    syncDesktopName: true,
    desktop: {
      entry: {
        Comment: "Local-first username search and digital footprint scanner",
        Categories: "Utility;Network;Security;",
        Keywords: "username;search;OSINT;footprint;privacy;",
      },
    },
  },
  deb: {
    packageName: "trace-desktop",
  },
  artifactName: "Trace-${version}-Setup.${ext}",
};

const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("nativeApi", {
  getServerInfo: () => ipcRenderer.invoke("trace:get-server-info"),
  showSaveDialog: (options) => ipcRenderer.invoke("trace:show-save-dialog", options),
  openExternal: (url) => ipcRenderer.invoke("trace:open-external", url),
  writeClipboard: (text) => ipcRenderer.invoke("trace:write-clipboard", text),
});

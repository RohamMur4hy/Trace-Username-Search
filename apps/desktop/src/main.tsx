import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "glisse/styles.css";
import App from "./App";
import "./styles.css";
import { installNoCopyGuard } from "./lib/noCopy";
import { installAdaptiveScrollbars } from "./lib/adaptiveScrollbars";

installNoCopyGuard();
installAdaptiveScrollbars();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

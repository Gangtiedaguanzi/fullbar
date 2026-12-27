import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import { bootTheme } from "./lib/theme";

// 首帧前定好深浅色，不闪
bootTheme();
if (/Windows NT/.test(navigator.userAgent)) document.documentElement.dataset.windows = "";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // 只有独立原生 QA 构建会覆盖此值，常规安装包和预览不打入计时诊断。
  define: { __FULLBAR_QA__: "false" },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/probes/**", "**/local/**", "**/preview/**"] } },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: { rollupOptions: { input: "index.html" } },
  test: { maxWorkers: 2, environment: "node", exclude: ["**/node_modules/**", "dist/**", "src-tauri/target/**", "local/**", ".claude/**"] },
});

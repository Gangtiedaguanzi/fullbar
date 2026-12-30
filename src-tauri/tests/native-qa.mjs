// 在独立应用标识下构建双原生窗口。只启用示例数据和窗口命令，不使用任何已安装版本的设置。
import { build } from "vite";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const qa = resolve(root, "local/native-qa");
const data = resolve(qa, "data");
const web = resolve(qa, "web");
mkdirSync(data, { recursive: true });
const config = JSON.parse(readFileSync(resolve(root, "src-tauri/tauri.conf.json"), "utf8"));
const agy = process.argv.includes("--agy-cached") ? "&agy=cached" : "";
const buddy = process.argv.includes("--workbuddy") ? "&workbuddy=normal" : "";
const agents = process.argv.includes("--agents") ? "&zcode=normal&minimax=normal" : "";
// 订阅示例仅注入两个窗口，保持所有实际读取和联网命令禁用。
const scenario = process.argv.includes("--plans-only")
  ? "&state=missing&claude=missing&agy=missing&ds=missing&zcode=plan&minimax=plan"
  : "&grok=normal" + agy + buddy + agents;
const windows = config.app.windows.map(w => ({
  ...w, title: "FullBar QA " + w.label, url: w.url + "&sample=1&tools=loggedin" + scenario
}));
const env = {
  ...process.env,
  FULLBAR_QA_DIR: data,
  WEBVIEW2_USER_DATA_FOLDER: resolve(qa, "webview"),
  USAGE_COCKPIT_NO_AUTOSTART: "1",
  TAURI_CONFIG: JSON.stringify({
    identifier: "app.fullbar.qa", productName: "FullBar QA",
    app: { windows }, build: { frontendDist: "../local/native-qa/web" }
  }),
};
delete env.USAGE_COCKPIT_IMPORT_LEDGER;
const run = (cmd, args) => {
  const r = spawnSync(cmd, args, { env, cwd: root, stdio: "inherit", windowsHide: true });
  if (r.error) throw r.error;
  if (r.status !== 0) process.exit(r.status ?? 1);
};
await build({ root, envDir: false, define: { __FULLBAR_QA__: "true" }, build: { outDir: web } });
run("cargo", ["build", "--locked", "--offline", "--manifest-path", "src-tauri/Cargo.toml", "--features", "tauri/custom-protocol", "--bin", "usage-cockpit"]);
const ext = process.platform === "win32" ? ".exe" : "";
const binary = resolve(qa, "FullBar-QA" + ext);
copyFileSync(resolve(root, env.CARGO_TARGET_DIR || "src-tauri/target", "debug/usage-cockpit" + ext), binary);
console.log("FullBar QA · app.fullbar.qa · local/native-qa");
if (!process.argv.includes("--build-only")) run(binary, []);

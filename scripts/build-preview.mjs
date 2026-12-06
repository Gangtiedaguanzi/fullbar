// 把 vite build 的产物内联成一个单文件 HTML（双击用浏览器打开，示例数据，不依赖后台）。
// 用法：npm run build && node scripts/build-preview.mjs preview/m1-app.html
// 开发版正在运行时，可以 PREVIEW_DIST=dist-preview 指定另一个构建目录，避免和 dist 冲突。
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";

const out = process.argv[2] ?? "preview/app.html";
const dist = process.env.PREVIEW_DIST ?? "dist";
let html = readFileSync(join(dist, "index.html"), "utf8");

html = html.replace(/<script type="module" crossorigin src="\/?([^"]+)"><\/script>/g, (_, src) => {
  const js = readFileSync(join(dist, src), "utf8").replace(/<\/script/gi, "<\\/script");
  return `<script type="module">${js}</script>`;
});
html = html.replace(/<link rel="stylesheet" crossorigin href="\/?([^"]+)">/g, (_, href) => `<style>${readFileSync(join(dist, href), "utf8")}</style>`);
if (/src="\/assets|href="\/assets/.test(html)) throw new Error("还有没内联的资源");

mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, html);
console.log(`已写入 ${out}（${(html.length / 1024).toFixed(0)} KB）`);

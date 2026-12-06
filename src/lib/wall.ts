// 面板下壁纸的亮度（0–1）：面板底色调的浓度跟着它走（styles.css 的 .panel --wg / --tint-a），
// 亮壁纸上深色面板压浓一点、暗壁纸上浅色面板压浓一点，次要文字始终 ≥ 4.5:1。
// 用的是后台已经模糊好的壁纸小图（backdrop.rs，320 宽），只看面板盖住的那一块，取亮度的 80 分位（偏向亮处，保守）。

export interface Rect { x: number; y: number; w: number; h: number }

/** rgba：ImageData 的像素；iw / ih：图的像素大小；r：面板在图上的区域（图像素） */
export function wallLight(rgba: Uint8ClampedArray, iw: number, ih: number, r: Rect): number | null {
  const x0 = Math.max(0, Math.floor(r.x)), y0 = Math.max(0, Math.floor(r.y));
  const x1 = Math.min(iw, Math.ceil(r.x + r.w)), y1 = Math.min(ih, Math.ceil(r.y + r.h));
  if (x1 <= x0 || y1 <= y0) return null;
  const v: number[] = [];
  for (let y = y0; y < y1; y += 2) {
    for (let x = x0; x < x1; x += 2) {
      const i = (y * iw + x) * 4;
      v.push((0.2126 * rgba[i] + 0.7152 * rgba[i + 1] + 0.0722 * rgba[i + 2]) / 255);
    }
  }
  v.sort((a, b) => a - b);
  return Math.round(v[Math.min(v.length - 1, Math.floor(v.length * 0.8))] * 1000) / 1000;
}

/** 壁纸图按 (bx, by, bw, bh)（CSS 像素，相对窗口）铺着，窗口是 ww × wh：换算成图上的区域 */
export function panelRect(iw: number, ih: number, b: { x: number; y: number; w: number; h: number }, ww: number, wh: number): Rect {
  const sx = iw / b.w, sy = ih / b.h;
  return { x: -b.x * sx, y: -b.y * sy, w: ww * sx, h: wh * sy };
}

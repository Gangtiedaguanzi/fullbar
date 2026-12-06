import { describe, expect, it } from "vitest";
import { panelRect, wallLight } from "./wall";

describe("面板下壁纸亮度", () => {
  // 4×2 的图：左半黑、右半白
  const img = new Uint8ClampedArray(4 * 2 * 4);
  for (let y = 0; y < 2; y++) for (let x = 2; x < 4; x++) img.set([255, 255, 255, 255], (y * 4 + x) * 4);

  it("只看面板盖住的区域", () => {
    expect(wallLight(img, 4, 2, { x: 0, y: 0, w: 2, h: 2 })).toBe(0);
    expect(wallLight(img, 4, 2, { x: 2, y: 0, w: 2, h: 2 })).toBe(1);
  });
  it("区域在图外时没有结果", () => {
    expect(wallLight(img, 4, 2, { x: 10, y: 0, w: 2, h: 2 })).toBeNull();
  });
  it("按壁纸在窗口里的位置和大小换算", () => {
    // 壁纸 1920×1080 CSS 像素，窗口在 (1200, 300)，图 320×180
    const r = panelRect(320, 180, { x: -1200, y: -300, w: 1920, h: 1080 }, 580, 652);
    expect(r.x).toBeCloseTo(200);
    expect(r.y).toBeCloseTo(50);
    expect(r.w).toBeCloseTo(96.67, 1);
  });
});

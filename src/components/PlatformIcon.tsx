// 平台图标：苹果"设置"风格的小方块，品牌底色 + 白色标志（标志是各公司的商标，只用来标识服务）。
import codex from "../assets/logos/codex.svg";
import claude from "../assets/logos/claude.svg";
import antigravity from "../assets/logos/antigravity.svg";
import deepseek from "../assets/logos/deepseek-mask.png";
import type { PlatformId } from "../types";

const GLYPH: Record<PlatformId, string | null> = { overview: null, codex, claude, agy: antigravity, ds: deepseek };

/** 任务页（tasks）用列表图标，和总览一样是中性灰底 */
export function PlatformIcon({ id, size = 18 }: { id: PlatformId | "tasks"; size?: number }) {
  const src = id === "tasks" ? null : GLYPH[id];
  return (
    <span className={`pi pi-${id}`} style={{ width: size, height: size }} aria-hidden="true">
      {src ? (
        <i style={{ WebkitMaskImage: `url("${src}")`, maskImage: `url("${src}")` }} />
      ) : id === "tasks" ? (
        <svg viewBox="0 0 16 16"><g fill="currentColor"><rect x="3" y="3.4" width="2.2" height="2.2" rx=".7" /><rect x="3" y="6.9" width="2.2" height="2.2" rx=".7" /><rect x="3" y="10.4" width="2.2" height="2.2" rx=".7" /><rect x="6.6" y="3.7" width="6.4" height="1.6" rx=".8" /><rect x="6.6" y="7.2" width="6.4" height="1.6" rx=".8" /><rect x="6.6" y="10.7" width="6.4" height="1.6" rx=".8" /></g></svg>
      ) : (
        <svg viewBox="0 0 16 16"><g fill="currentColor"><rect x="3" y="3" width="4.2" height="4.2" rx="1.1" /><rect x="8.8" y="3" width="4.2" height="4.2" rx="1.1" /><rect x="3" y="8.8" width="4.2" height="4.2" rx="1.1" /><rect x="8.8" y="8.8" width="4.2" height="4.2" rx="1.1" /></g></svg>
      )}
    </span>
  );
}

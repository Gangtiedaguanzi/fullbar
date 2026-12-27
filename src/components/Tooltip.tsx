import { useEffect, useRef } from "react";
import { onPanelHover } from "../lib/bridge";

/** 全局悬停提示：任何带 data-tip 的元素都会显示（换行用 \n）。 */
export function Tooltip() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const tip = ref.current!;
    let owner: HTMLElement | null = null;
    let page: Element | null = null;
    const currentPage = () => document.querySelector(".p-body > .page:not(.leave)");
    const hide = () => {
      if (!owner) return;
      observer.disconnect();
      owner = page = null;
      // 淡出期间保留画面，辅助功能树立即移除旧提示。
      tip.setAttribute("aria-hidden", "true");
      tip.classList.remove("show");
    };
    // 仅提示显示时观察。键盘或辅助功能可在指针静止时换页、卸载目标。
    const observer = new MutationObserver(() => {
      if (!owner?.isConnected || !owner.dataset.tip || page !== currentPage() ||
          owner.closest('[aria-hidden="true"], .panel-shell:not([data-phase="open"])')) hide();
    });
    const move = (e: PointerEvent) => {
      const el = (e.target as Element | null)?.closest?.("[data-tip]") as HTMLElement | null;
      if (!el?.dataset.tip || e.buttons || el.closest(".page.leave")) { hide(); return; }
      if (owner !== el) {
        owner = el;
        page = currentPage();
        observer.observe(document.body, {
          subtree: true, childList: true, attributeFilter: ["aria-hidden", "data-phase", "data-tip"],
        });
      }
      if (tip.textContent !== el.dataset.tip) tip.textContent = el.dataset.tip;
      const r = tip.getBoundingClientRect();
      let x = e.clientX + 14, y = e.clientY + 16;
      if (x + r.width > innerWidth - 8) x = e.clientX - r.width - 12;
      if (y + r.height > innerHeight - 8) y = e.clientY - r.height - 12;
      tip.style.left = `${Math.max(4, x)}px`;
      tip.style.top = `${Math.max(4, y)}px`;
      tip.removeAttribute("aria-hidden");
      tip.classList.add("show");
    };
    const leave = (e: PointerEvent) => {
      if (e.target === document || e.target === owner ||
          (e.target instanceof Element && e.target.matches(".panel-shell"))) hide();
    };
    const out = (e: PointerEvent) => { if (!e.relatedTarget) hide(); };
    const unsubscribe = onPanelHover(inside => { if (!inside) hide(); });
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerleave", leave, true);
    document.addEventListener("pointerout", out);
    document.addEventListener("pointercancel", hide);
    document.addEventListener("visibilitychange", hide);
    window.addEventListener("blur", hide);
    return () => {
      observer.disconnect();
      void unsubscribe.then(off => off());
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerleave", leave, true);
      document.removeEventListener("pointerout", out);
      document.removeEventListener("pointercancel", hide);
      document.removeEventListener("visibilitychange", hide);
      window.removeEventListener("blur", hide);
    };
  }, []);
  return <div className="tip" ref={ref} role="tooltip" aria-hidden="true" />;
}

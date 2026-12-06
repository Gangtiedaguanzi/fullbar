const s = { fill: "none", stroke: "currentColor", strokeLinecap: "round", strokeLinejoin: "round" } as const;

/** 图钉：置顶时实心，没置顶时空心（配合按钮底色，一眼看出开 / 关） */
export const PinIcon = ({ on = false }: { on?: boolean }) => (
  <svg viewBox="0 0 16 16" {...s} strokeWidth={1.4}>
    {on && <path d="M9.6 2.2l4.2 4.2-1.9.7-2.4 2.4.2 2.7-1.1 1.1-4.8-4.8 1.1-1.1 2.7.2z" fill="currentColor" stroke="none" />}
    <path d="M9.6 2.2l4.2 4.2-1.9.7-2.4 2.4.2 2.7-1.1 1.1-2.4-2.4L3 14.1M3.8 7.6l1.1-1.1 2.7.2L10 4.3z" />
  </svg>
);
export const FoldIcon = () => <svg viewBox="0 0 16 16" {...s} strokeWidth={1.6}><path d="M4 8h8" /></svg>;
export const CloseIcon = () => <svg viewBox="0 0 16 16" {...s} strokeWidth={1.6}><path d="M4 10l4-4 4 4" /></svg>;
export const RefreshIcon = () => <svg viewBox="0 0 16 16" {...s} strokeWidth={1.5}><path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.8v3h-3" /></svg>;
/** 设置（齿轮） */
export const GearIcon = () => (
  <svg viewBox="0 0 16 16" {...s} strokeWidth={1.4}>
    <circle cx="8" cy="8" r="2.1" />
    <path d="M8 1.8v1.6M8 12.6v1.6M14.2 8h-1.6M3.4 8H1.8M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1M12.4 12.4l-1.1-1.1M4.7 4.7 3.6 3.6" />
    <circle cx="8" cy="8" r="4.6" />
  </svg>
);

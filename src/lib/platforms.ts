import registry from "../platforms.json";
import type { Consent, PlatformId, Snapshots, SourceId } from "../types";

// 和 Rust 共用同一份表。键也是旧设置中的用量授权键，顺序与 JSON 解析器的遍历顺序无关。
type Entry = {
  order: number;
  name: string;
  shortName?: string;
  icon: string;
  /** 同名时跟着用量走，null 表示该平台只提供用量。 */
  quota: Exclude<keyof Consent, "dsHarnessKey" | "updates"> | null;
  usageTip: string;
  quotaTip: string;
  notFoundTip: string;
  quotaSourceTip: string;
};

export const PLATFORMS = registry as Record<SourceId, Entry>;
export const SOURCES = (Object.keys(PLATFORMS) as SourceId[]).sort((a, b) => PLATFORMS[a].order - PLATFORMS[b].order);
export const DEFAULT_SOURCE = SOURCES[0];
export const sourceId = (value: string | null) => SOURCES.find(id => id === value);

export function mapSources<T>(value: (id: SourceId) => T): Record<SourceId, T> {
  return Object.fromEntries(SOURCES.map(id => [id, value(id)])) as Record<SourceId, T>;
}

export const PLATFORM_NAME: Record<PlatformId, string> = { overview: "总览", ...mapSources(id => PLATFORMS[id].name) };
export const EMPTY_SNAPSHOTS: Snapshots = mapSources(() => null);

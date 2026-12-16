// Helpers for the automatic Pine v4/v5 → v6 upgrade in the editor (the
// upgrade itself runs in candela-pine; see upgradePine). Pure, unit-tested.
import type { PineLog } from "./types";

/** The `//@version=N` a source declares, or undefined. */
export function declaredVersion(source: string): number | undefined {
  const m = /^[ \t]*\/\/@version\s*=\s*(\d+)/m.exec(source);
  return m ? Number(m[1]) : undefined;
}

/** Whether the engine upgrades this source before compiling it. */
export function isUpgradable(source: string): boolean {
  const v = declaredVersion(source);
  return v === 4 || v === 5;
}

/** `2024-01-02 09:30` (UTC) for a log line. */
export function logTime(ms: number): string {
  const d = new Date(ms);
  return Number.isNaN(d.getTime()) ? "" : d.toISOString().slice(0, 16).replace("T", " ");
}

/** The newest `max` messages of several indicators, oldest first. */
export function mergeLogs(lists: PineLog[][], max = 500): PineLog[] {
  const all = lists.flat();
  all.sort((a, b) => a.time - b.time || a.barIndex - b.barIndex);
  return all.length > max ? all.slice(all.length - max) : all;
}

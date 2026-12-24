// The favorite drawing tools and the bar that shows them, as they are stored: on this
// device, per user (docs/design.md). Pure; `favoritesStore.ts` reads and writes it.
//
//   candela.favorite-tools.v1[.<userId>][@<server>]
//   { version: 1, tools: DrawingTool[], bar: BarState }
//
// `tools` is in the order they were added. Tools this version does not know stay in the
// store. A value written by a newer version is neither used nor overwritten.
import { scopedKey } from "../api/serverUrl";
import type { Anchor } from "./barPlacement";
import { toolInfo, type ToolInfo } from "./tools";
import type { DrawingTool } from "./types";

const VERSION = 1;

export interface BarState {
  x: Anchor;
  y: Anchor;
  collapsed: boolean;
  vertical: boolean;
}

export interface Favorites {
  /** With the tools this version does not know. */
  tools: string[];
  bar: BarState;
}

/** In the lower left corner, above the time axis. */
export const DEFAULT_BAR: BarState = {
  x: { side: "start", offset: 12 },
  y: { side: "end", offset: 40 },
  collapsed: false,
  vertical: false,
};

export const favoritesKey = (userId: string | undefined, server: string): string =>
  scopedKey(`candela.favorite-tools.v1${userId ? `.${userId}` : ""}`, server);

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

function readAnchor(v: unknown, fallback: Anchor): Anchor {
  if (!isObj(v) || (v.side !== "start" && v.side !== "end")) return fallback;
  if (typeof v.offset !== "number" || !Number.isFinite(v.offset)) return fallback;
  return { side: v.side, offset: Math.max(0, v.offset) };
}

/** What is stored, checked; undefined when a newer version wrote it. */
export function readFavorites(text: string | null): Favorites | undefined {
  let v: unknown;
  try {
    v = JSON.parse(text ?? "null");
  } catch {
    // Broken: starts again.
  }
  if (!isObj(v)) return { tools: [], bar: DEFAULT_BAR };
  if (typeof v.version === "number" && v.version > VERSION) return undefined;
  const tools = Array.isArray(v.tools) ? v.tools : [];
  const bar = isObj(v.bar) ? v.bar : {};
  return {
    tools: [...new Set(tools.filter((t) => typeof t === "string"))],
    bar: {
      x: readAnchor(bar.x, DEFAULT_BAR.x),
      y: readAnchor(bar.y, DEFAULT_BAR.y),
      collapsed: bar.collapsed === true,
      vertical: bar.vertical === true,
    },
  };
}

/** The stored text after `change`. */
function edit(
  text: string | null,
  change: (f: Favorites) => Partial<Favorites>,
): string | null {
  const f = readFavorites(text);
  return f ? JSON.stringify({ version: VERSION, ...f, ...change(f) }) : text;
}

// Pass what is stored now, not an older copy: another tab may have changed it.

/** The stored text with `tool` added at the end or taken out. */
export const withFavorite = (text: string | null, tool: DrawingTool, on: boolean) =>
  edit(text, ({ tools }) => {
    if (!on) return { tools: tools.filter((t) => t !== tool) };
    return { tools: tools.includes(tool) ? tools : [...tools, tool] };
  });

export const withBar = (text: string | null, change: Partial<BarState>) =>
  edit(text, ({ bar }) => ({ bar: { ...bar, ...change } }));

/** The favorites this version has, in their order. */
export const knownTools = (tools: readonly string[]): ToolInfo[] =>
  tools.flatMap((t) => toolInfo(t as DrawingTool) ?? []);

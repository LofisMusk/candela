// The settings last used for each drawing kind, which new drawings start with. Kept on this
// device, per user (provisional, docs/roadmap.md). Pure; `store.ts` reads and writes it.
//
//   candela.drawing-styles.v1[.<userId>][@<server>]
//   { version: 1, kinds: { [kind]: DrawingSettings } }
//
// Kinds this version does not know stay in the store. A value written by a newer version
// is neither used nor overwritten.
import { scopedKey } from "../api/serverUrl";
import { readSettings, type DrawingSettings } from "./style";
import type { DrawingKind, KindInfo } from "./types";

const VERSION = 1;

export const rememberedKey = (userId: string | undefined, server: string): string =>
  scopedKey(`candela.drawing-styles.v1${userId ? `.${userId}` : ""}`, server);

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

/** The stored kinds as they are; undefined when a newer version wrote them. */
function parse(text: string | null): Record<string, unknown> | undefined {
  let v: unknown;
  try {
    v = JSON.parse(text ?? "null");
  } catch {
    return {};
  }
  if (!isObj(v)) return {};
  if (typeof v.version === "number" && v.version > VERSION) return undefined;
  return isObj(v.kinds) ? v.kinds : {};
}

/**
 * The stored text with `kind` changed (`undefined` forgets it). Pass what is stored now,
 * not an older copy: another tab may have changed other kinds.
 */
export function withRemembered(
  text: string | null,
  kind: DrawingKind,
  settings: DrawingSettings | undefined,
): string | null {
  const kinds = parse(text);
  if (!kinds) return text;
  const { [kind]: _, ...rest } = kinds;
  return JSON.stringify({
    version: VERSION,
    kinds: settings ? { ...rest, [kind]: settings } : rest,
  });
}

/** What the engine gives new drawings (`setDrawingDefaults`), checked. */
export function drawingDefaults(
  text: string | null,
  infos: ReadonlyMap<DrawingKind, KindInfo>,
): string {
  const kinds = parse(text) ?? {};
  const out: Record<string, DrawingSettings> = {};
  for (const [kind, info] of infos)
    if (isObj(kinds[kind])) out[kind] = readSettings(info, kinds[kind]);
  return JSON.stringify(out);
}

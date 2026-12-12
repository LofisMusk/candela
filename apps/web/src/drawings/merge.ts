// Pure merge rules of the drawings sync (docs/api-drawings.md "Merge").
// Drawings are opaque JSON objects identified by `id`; the server may return
// them with another key order and number formatting, so they are compared
// with a deep equality, never as strings.
import type { StoredDrawing } from "./storage";

/** Deep equality of JSON values (key order ignored, array order kept). */
export function jsonEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null)
    return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) {
    const bb = b as unknown[];
    return a.length === bb.length && a.every((v, i) => jsonEqual(v, bb[i]));
  }
  const ao = a as Record<string, unknown>;
  const bo = b as Record<string, unknown>;
  // `undefined` values are not JSON: treat them as absent keys.
  const ak = Object.keys(ao).filter((k) => ao[k] !== undefined);
  const bk = Object.keys(bo).filter((k) => bo[k] !== undefined);
  return ak.length === bk.length && ak.every((k) => k in bo && jsonEqual(ao[k], bo[k]));
}

const byId = (list: readonly StoredDrawing[]) => new Map(list.map((d) => [d.id, d]));

/**
 * Three-way merge by drawing id: `base` = the drawings of the version the local
 * copy is based on, `local` = what this device has, `remote` = the server's
 * current drawings. Both sides changed one drawing → the local one wins (the
 * device saving now). Order: `remote`'s, then drawings only in `local`.
 */
export function mergeDrawings(
  base: readonly StoredDrawing[],
  local: readonly StoredDrawing[],
  remote: readonly StoredDrawing[],
): StoredDrawing[] {
  const B = byId(base);
  const L = byId(local);
  const out: StoredDrawing[] = [];
  for (const r of remote) {
    const b = B.get(r.id);
    const l = L.get(r.id);
    if (l) {
      if (b && jsonEqual(l, b)) out.push(r);
      else out.push(l); // only we changed it, or both did (we win)
    } else if (!b) {
      out.push(r); // created elsewhere
    } else if (!jsonEqual(r, b)) {
      out.push(r); // we deleted it, but it was edited elsewhere after our base
    }
    // else: we deleted it and nobody else touched it
  }
  const R = byId(remote);
  for (const l of local) {
    if (R.has(l.id)) continue;
    const b = B.get(l.id);
    // Created here, or deleted elsewhere after we changed it: keep.
    if (!b || !jsonEqual(l, b)) out.push(l);
  }
  return out;
}

/**
 * First sync of the legacy localStorage drawings (base = nothing): the union by
 * id. The same id with different content on both sides keeps the server's
 * drawing and the local one under a new id from `newId`, so nothing is lost.
 */
export function mergeMigration(
  local: readonly StoredDrawing[],
  remote: readonly StoredDrawing[],
  newId: () => string,
): StoredDrawing[] {
  const R = byId(remote);
  const out = [...remote];
  for (const l of local) {
    const r = R.get(l.id);
    if (!r) out.push(l);
    else if (!jsonEqual(l, r)) {
      let id = newId();
      while (R.has(id) || out.some((d) => d.id === id)) id = newId();
      out.push({ ...l, id });
    }
  }
  return out;
}

/** True when two drawing lists are the same (order included). */
export const drawingsEqual = (a: readonly StoredDrawing[], b: readonly StoredDrawing[]) =>
  jsonEqual(a, b);

/**
 * Indexes of the drawings a `422 validation_failed` refused: field errors on
 * `drawings` whose message starts with `drawing <index>: `.
 */
export function refusedIndexes(
  errors: readonly { field: string; message: string }[],
): number[] {
  const out = new Set<number>();
  for (const e of errors) {
    if (e.field !== "drawings") continue;
    const m = /^drawing (\d+): /.exec(e.message);
    if (m) out.add(Number(m[1]));
  }
  return [...out].sort((a, b) => a - b);
}

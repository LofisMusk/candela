// What one step of the undo history did to a list of things with an id (drawings,
// chart indicators), and how to do it again or take it back on a list that may have
// changed since: on another device, or in another tab. Pure and tested.
//
// The rule: a step only touches what still is as the step left it. Newer changes made
// elsewhere always stay, and what was deleted elsewhere stays deleted.
import { jsonEqual } from "../state/json";

/** A drawing or a chart indicator: a JSON object, compared by content. */
export type Doc = Record<string, unknown>;

/** Created (no `from`), removed (no `to`) or changed. */
export interface Change {
  id: string;
  from?: Doc;
  to?: Doc;
  /** Created or removed: its place in the list that has it. */
  at?: number;
}

type IdOf = (doc: Doc) => string;

/** What turned `before` into `after`. A new order alone is not a change. */
export function diffDocs(
  before: readonly Doc[],
  after: readonly Doc[],
  idOf: IdOf,
): Change[] {
  const old = new Map(before.map((d) => [idOf(d), d]));
  const now = new Set(after.map(idOf));
  const out: Change[] = [];
  before.forEach((from, at) => {
    const id = idOf(from);
    if (!now.has(id)) out.push({ id, from, at });
  });
  after.forEach((to, at) => {
    const id = idOf(to);
    const from = old.get(id);
    if (!from) out.push({ id, to, at });
    else if (!jsonEqual(from, to)) out.push({ id, from, to });
  });
  return out;
}

export const invert = (changes: readonly Change[]): Change[] =>
  changes.map(({ id, from, to, at }) => ({
    id,
    ...(to ? { from: to } : {}),
    ...(from ? { to: from } : {}),
    ...(at === undefined ? {} : { at }),
  }));

/** Members whose own members are compared one by one; everything else is one value. */
const NESTED = new Set(["style", "inputs"]);
const isObj = (v: unknown): v is Doc =>
  typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * The change `from` → `to` made to `current`, which someone else changed too: only the
 * members that still have their value of `from`. `undefined`: nothing of it is left.
 */
export function rebase(from: Doc, to: Doc, current: Doc): Doc | undefined {
  const out = { ...current };
  let changed = false;
  for (const key of new Set([...Object.keys(from), ...Object.keys(to)])) {
    const [a, b, c] = [from[key], to[key], current[key]];
    if (jsonEqual(a, b)) continue;
    if (NESTED.has(key) && isObj(a) && isObj(b) && isObj(c)) {
      const inner = rebase(a, b, c);
      if (!inner) continue;
      out[key] = inner;
    } else if (jsonEqual(a, c)) {
      if (b === undefined) delete out[key];
      else out[key] = b;
    } else continue;
    changed = true;
  }
  return changed ? out : undefined;
}

/**
 * Makes `changes` to `list` as far as newer changes allow. `applied` is what really
 * happened, so inverting it takes back exactly that.
 */
export function applyChanges<T extends Doc>(
  list: readonly T[],
  changes: readonly Change[],
  idOf: IdOf,
): { list: T[]; applied: Change[] } {
  const place = new Map(list.map((d, i) => [idOf(d), i]));
  const next: (T | undefined)[] = [...list];
  const applied: Change[] = [];
  const created: Change[] = [];
  for (const change of changes) {
    const { id, from, to } = change;
    const i = place.get(id);
    const current = i === undefined ? undefined : list[i];
    if (from && to) {
      // Deleted elsewhere: it stays deleted.
      if (i === undefined || !current) continue;
      const doc = jsonEqual(current, from) ? to : rebase(from, to, current);
      if (!doc) continue;
      next[i] = doc as T;
      applied.push({ id, from: current, to: doc });
    } else if (from) {
      // Changed elsewhere since: removing it would lose that.
      if (i === undefined || !current || !jsonEqual(current, from)) continue;
      next[i] = undefined;
      applied.push({ id, from: current, at: i });
    } else if (to && !current) created.push(change);
  }
  const out = next.filter((d): d is T => d !== undefined);
  for (const change of created.sort((a, b) => (a.at ?? 0) - (b.at ?? 0))) {
    const at = Math.min(change.at ?? out.length, out.length);
    out.splice(at, 0, change.to as T);
    applied.push({ id: change.id, to: change.to, at });
  }
  return { list: out, applied };
}

/** Two steps in a row as one; what cancels out is dropped. */
export function compose(first: readonly Change[], second: readonly Change[]): Change[] {
  const byId = new Map(first.map((c) => [c.id, c]));
  for (const c of second) {
    const a = byId.get(c.id);
    const from = a ? a.from : c.from;
    const at = a?.at ?? c.at;
    byId.set(c.id, {
      id: c.id,
      ...(from ? { from } : {}),
      ...(c.to ? { to: c.to } : {}),
      ...(at === undefined ? {} : { at }),
    });
  }
  return [...byId.values()].filter((c) => !jsonEqual(c.from, c.to));
}

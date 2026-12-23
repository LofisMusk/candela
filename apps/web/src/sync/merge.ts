// Three-way merge of JSON documents that two sides changed: the user here (`local`) and
// another tab or device (`remote`), both starting from `base`.
//
// - A value only one side changed is taken from that side. When both changed it, `local`
//   wins: the user is looking at it.
// - Objects merge field by field, so a field this app does not know survives. An object
//   whose `kind` differs is one value (an ATR box and a fixed box have other fields).
// - Lists of objects merge member by member (see `memberKeys`). Changing a member beats
//   removing it. The order is that of the side that moved something.
// - Other lists are one value.
import { jsonEqual } from "../state/json";

type Obj = Record<string, unknown>;

const isObj = (v: unknown): v is Obj =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const isObjList = (v: unknown): v is Obj[] => Array.isArray(v) && v.every(isObj);

function memberKey(o: Obj): string {
  if (typeof o.uid === "string") return `uid ${o.uid}`;
  if (typeof o.id === "string") return `id ${o.id}`;
  if (o.type === "section") return `section ${String(o.title)}`;
  if (typeof o.symbol === "string") return `symbol ${o.symbol}`;
  return JSON.stringify(o);
}

/** What the members of a list are recognised by; equal ones are numbered. */
function memberKeys(list: readonly Obj[]): string[] {
  const seen = new Map<string, number>();
  return list.map((o) => {
    const key = memberKey(o);
    const n = seen.get(key) ?? 0;
    seen.set(key, n + 1);
    return n ? `${key} #${n}` : key;
  });
}

const byKey = (list: readonly Obj[]) => {
  const keys = memberKeys(list);
  return new Map(keys.map((k, i) => [k, list[i]!]));
};

/** Whether the members both lists have are in another order. */
function reordered(a: readonly string[], b: readonly string[]): boolean {
  const [inA, inB] = [new Set(a), new Set(b)];
  const [x, y] = [a.filter((k) => inB.has(k)), b.filter((k) => inA.has(k))];
  return x.some((k, i) => k !== y[i]);
}

function mergeLists(base: Obj[], local: Obj[], remote: Obj[]): Obj[] {
  const [b, l, r] = [byKey(base), byKey(local), byKey(remote)];
  const kept = new Map<string, Obj>();
  for (const key of new Set([...l.keys(), ...r.keys()])) {
    const [was, mine, theirs] = [b.get(key), l.get(key), r.get(key)];
    if (mine && theirs) kept.set(key, merge3(was, mine, theirs) as Obj);
    // Removed on the other side: only a member that was changed since stays.
    else if (!was || !jsonEqual(was, mine ?? theirs)) kept.set(key, (mine ?? theirs)!);
  }
  const mine = reordered([...b.keys()], [...l.keys()]);
  const [first, second] = mine ? [l, r] : [r, l];
  const order = [...first.keys()].filter((k) => kept.has(k));
  // Members only the other side has go behind the one they follow there.
  let at = 0;
  for (const key of second.keys()) {
    if (!kept.has(key)) continue;
    const i = order.indexOf(key);
    if (i < 0) order.splice(at++, 0, key);
    else at = i + 1;
  }
  return order.map((k) => kept.get(k)!);
}

export function merge3(base: unknown, local: unknown, remote: unknown): unknown {
  if (jsonEqual(local, remote) || jsonEqual(base, local)) return remote;
  if (jsonEqual(base, remote)) return local;
  if (isObj(local) && isObj(remote) && local.kind === remote.kind) {
    const b = isObj(base) && base.kind === local.kind ? base : {};
    const out: Obj = {};
    for (const key of new Set([...Object.keys(remote), ...Object.keys(local)])) {
      const v = merge3(b[key], local[key], remote[key]);
      if (v !== undefined) out[key] = v;
    }
    return out;
  }
  if (isObjList(local) && isObjList(remote))
    return mergeLists(isObjList(base) ? base : [], local, remote);
  return local;
}

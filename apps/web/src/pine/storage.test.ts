import { describe, expect, it } from "vitest";
import {
  PINE_STORAGE_KEY,
  PINE_STORAGE_VERSION,
  emptyPineData,
  loadPineData,
  migrate,
  savePineData,
  type PineData,
} from "./storage";

function memoryStorage(init: Record<string, string> = {}) {
  const map = new Map(Object.entries(init));
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
    map,
  };
}

const sample: PineData = {
  version: 1,
  scripts: [{ id: "s1", name: "Mine", source: "indicator('x')", created: 1, updated: 2 }],
  charts: {
    default: [
      {
        uid: "a",
        ref: { kind: "builtin", id: "rsi" },
        inputs: { "0": 21 },
        visible: true,
      },
      {
        uid: "b",
        ref: { kind: "script", scriptId: "s1", source: "indicator('x')" },
        inputs: {},
        visible: false,
      },
      {
        uid: "c",
        ref: {
          kind: "script",
          source: "indicator('y')",
          community: { id: "p1", version: 2, title: "Theirs", author: "alice" },
        },
        inputs: {},
        visible: true,
      },
    ],
  },
};

describe("pine storage", () => {
  it("round-trips the current layout", () => {
    const s = memoryStorage();
    expect(savePineData(s, sample)).toBe(true);
    expect(s.map.has(PINE_STORAGE_KEY)).toBe(true);
    expect(loadPineData(s)).toEqual({ data: sample, writable: true });
  });

  it("starts empty without storage, value or with corrupt JSON", () => {
    expect(loadPineData(undefined).data).toEqual(emptyPineData());
    expect(loadPineData(memoryStorage()).data).toEqual(emptyPineData());
    const bad = loadPineData(memoryStorage({ [PINE_STORAGE_KEY]: "{not json" }));
    expect(bad).toEqual({ data: emptyPineData(), writable: true });
  });

  it("keeps working when storage throws", () => {
    const s = {
      getItem: () => {
        throw new Error("SecurityError");
      },
    };
    expect(loadPineData(s).data).toEqual(emptyPineData());
    const full = {
      setItem: () => {
        throw new Error("QuotaExceededError");
      },
    };
    expect(savePineData(full, sample)).toBe(false);
  });

  it("keeps the source when the link to a community script is broken", () => {
    const { data } = migrate({
      version: 1,
      scripts: [],
      charts: {
        default: [
          { uid: "a", ref: { kind: "script", source: "x", community: { id: 5 } } },
        ],
      },
    });
    const ref = data.charts.default?.[0]?.ref;
    expect(ref).toMatchObject({ kind: "script", source: "x" });
    expect(ref?.kind === "script" && ref.community).toBeFalsy();
  });

  it("drops broken entries and fills defaults", () => {
    const { data } = migrate({
      version: 1,
      scripts: [
        { id: "ok", source: "x", created: 5 },
        { id: "", source: "x" },
        { id: "nosrc" },
        "junk",
        { id: "ok", source: "duplicate" },
      ],
      charts: {
        default: [
          { uid: "1", ref: { kind: "builtin", id: "ema" } },
          { uid: "2", ref: { kind: "builtin" } },
          {
            uid: "3",
            ref: { kind: "script", source: "s" },
            inputs: { "0": 1, x: 2, "1": {} },
          },
          { uid: "1", ref: { kind: "builtin", id: "dup" } },
          { ref: { kind: "builtin", id: "no-uid" } },
        ],
        other: "not a list",
      },
    });
    expect(data.scripts).toEqual([
      { id: "ok", name: "Untitled script", source: "x", created: 5, updated: 5 },
    ]);
    expect(data.charts).toEqual({
      default: [
        { uid: "1", ref: { kind: "builtin", id: "ema" }, inputs: {}, visible: true },
        {
          uid: "3",
          ref: { kind: "script", source: "s" },
          inputs: { "0": 1 },
          visible: true,
        },
      ],
    });
  });

  it("treats a value without a version as the current version", () => {
    const { data, writable } = migrate({
      scripts: sample.scripts,
      charts: sample.charts,
    });
    expect(writable).toBe(true);
    expect(data).toEqual(sample);
  });

  it("reads a newer version but never overwrites it", () => {
    const { data, writable } = migrate({ ...sample, version: PINE_STORAGE_VERSION + 1 });
    expect(writable).toBe(false);
    expect(data.scripts).toEqual(sample.scripts);
    expect(data.version).toBe(PINE_STORAGE_VERSION);
  });

  it("ignores values that are not objects", () => {
    for (const raw of [null, 42, "x", [1, 2]]) {
      expect(migrate(raw)).toEqual({ data: emptyPineData(), writable: true });
    }
  });
});

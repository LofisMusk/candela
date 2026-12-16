import { describe, expect, it } from "vitest";
import { declaredVersion, isUpgradable, logTime, mergeLogs } from "./upgrade";
import type { PineLog } from "./types";

const log = (time: number, barIndex: number, message: string): PineLog => ({
  level: "info",
  message,
  barIndex,
  time,
  confirmed: true,
  line: 1,
  column: 1,
  from: 0,
  to: 0,
});

describe("upgrade helpers", () => {
  it("reads the declared version", () => {
    expect(declaredVersion("// title\n//@version=4\nstudy('x')")).toBe(4);
    expect(declaredVersion("//@version = 5\n")).toBe(5);
    expect(declaredVersion("indicator('x')")).toBeUndefined();
    expect(isUpgradable("//@version=5\n")).toBe(true);
    expect(isUpgradable("//@version=6\n")).toBe(false);
    expect(isUpgradable("//@version=3\n")).toBe(false);
  });

  it("formats log times in UTC and merges logs by time", () => {
    expect(logTime(Date.UTC(2024, 0, 2, 9, 30))).toBe("2024-01-02 09:30");
    const merged = mergeLogs([[log(20, 2, "b")], [log(10, 1, "a"), log(30, 3, "c")]], 2);
    expect(merged.map((l) => l.message)).toEqual(["b", "c"]);
  });
});

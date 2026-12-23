import { expect, it } from "vitest";
import { freeName } from "./names";

it("finds a free name", () => {
  expect(freeName("Trend", [])).toBe("Trend");
  expect(freeName("Trend", ["trend", "Trend (2)"])).toBe("Trend (3)");
});

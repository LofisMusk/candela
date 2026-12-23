import { expect, it } from "vitest";
import type { Doc } from "../history/changes";
import { describeChanges } from "./describe";

const line: Doc = {
  id: "a",
  kind: "trend_line",
  points: [],
  style: {},
  locked: false,
  visible: true,
};
const update = (patch: Doc, from = line) =>
  describeChanges([{ id: "a", from, to: { ...from, ...patch } }]);

it("names what happened to a drawing", () => {
  expect(describeChanges([{ id: "a", to: line }])).toBe("add Trend line");
  expect(describeChanges([{ id: "a", from: line }])).toBe("remove Trend line");
  expect(update({ points: [{ time: 1, price: 2 }] })).toBe("move Trend line");
  expect(update({ style: { color: "#F23645FF" } })).toBe("change Trend line");
  expect(update({ locked: true })).toBe("lock Trend line");
  expect(update({ visible: false })).toBe("hide Trend line");
  const note = { ...line, kind: "note", style: { text: "Text" } };
  expect(update({ style: { text: "Buy here" } }, note)).toBe("edit text of Note");
});

it("counts several and copes with drawings of a newer app", () => {
  const other = { ...line, id: "b" };
  expect(
    describeChanges([
      { id: "a", from: line },
      { id: "b", from: other },
    ]),
  ).toBe("remove 2 drawings");
  expect(describeChanges([{ id: "x", from: { id: "x" } }])).toBe("remove drawing");
});

import { describe, expect, it } from "vitest";
import { applyChanges, compose, diffDocs, invert, rebase, type Doc } from "./changes";
import { History, type Step } from "./history";

const idOf = (d: Doc) => d.id as string;
const line = (id: string, price = 1, style: Doc = {}): Doc => ({
  id,
  points: [{ time: 1, price }],
  style,
  locked: false,
});
const ids = (list: readonly Doc[]) => list.map(idOf);

describe("changes", () => {
  it("diffs, applies and inverts exactly, order included", () => {
    const before = [line("a"), line("b"), line("c"), line("d")];
    const after = [line("x"), line("b", 5), line("d"), line("y")];
    const changes = diffDocs(before, after, idOf);
    const there = applyChanges(before, changes, idOf);
    expect(there.list).toEqual(after);
    const back = applyChanges(there.list, invert(there.applied), idOf);
    expect(back.list).toEqual(before);
    expect(applyChanges(back.list, invert(back.applied), idOf).list).toEqual(after);
  });

  it("finds nothing when only the key order differs", () => {
    const a = line("a");
    const b = Object.fromEntries(Object.entries(a).reverse());
    expect(diffDocs([a], [b], idOf)).toEqual([]);
  });

  it("keeps a newer change of another member", () => {
    const red = line("a", 1, { color: "red", width: 1 });
    const blue = line("a", 1, { color: "blue", width: 1 });
    const movedElsewhere = line("a", 9, { color: "blue", width: 3 });
    expect(rebase(blue, red, movedElsewhere)).toEqual(
      line("a", 9, { color: "red", width: 3 }),
    );
  });

  it("removes a member the change had added", () => {
    expect(
      rebase(line("a", 1, { color: "red" }), line("a"), line("a", 2, { color: "red" })),
    ).toEqual(line("a", 2));
  });

  it("does nothing when the same member was changed since", () => {
    const step = [{ id: "a", from: line("a", 2), to: line("a", 1) }];
    const r = applyChanges([line("a", 3)], step, idOf);
    expect(r).toEqual({ list: [line("a", 3)], applied: [] });
  });

  it("leaves deleted what was deleted elsewhere", () => {
    const step = [{ id: "a", from: line("a", 2), to: line("a", 1) }];
    expect(applyChanges([], step, idOf)).toEqual({ list: [], applied: [] });
  });

  it("does not remove a creation that was edited elsewhere", () => {
    const undoCreate = [{ id: "a", from: line("a"), at: 0 }];
    expect(applyChanges([line("a", 7)], undoCreate, idOf).applied).toEqual([]);
  });

  it("does not replace what exists again", () => {
    const undoDelete = [{ id: "a", to: line("a"), at: 0 }];
    expect(applyChanges([line("a", 7)], undoDelete, idOf).list).toEqual([line("a", 7)]);
  });

  it("puts a removed one back even when the list got shorter", () => {
    const undoDelete = [{ id: "z", to: line("z"), at: 8 }];
    expect(ids(applyChanges([line("a")], undoDelete, idOf).list)).toEqual(["a", "z"]);
  });

  it("composes creating and editing, and drops what cancels out", () => {
    const create = [{ id: "a", to: line("a", 1), at: 0 }];
    const edit = [{ id: "a", from: line("a", 1), to: line("a", 2) }];
    expect(compose(create, edit)).toEqual([{ id: "a", to: line("a", 2), at: 0 }]);
    expect(compose(edit, invert(edit))).toEqual([]);
    expect(compose(create, invert(create))).toEqual([]);
  });
});

/** A chart with drawings per symbol and indicators, driven like the app does it. */
class Chart {
  history = new History(5);
  symbol = "BTC";
  drawings: Record<string, Doc[]> = {};
  indicators: Doc[] = [];

  shown = (s: Step) => s.domain === "indicators" || s.scope === this.symbol;
  apply = (s: Step, changes: Step["changes"]) => {
    const list =
      s.domain === "indicators" ? this.indicators : (this.drawings[s.scope!] ?? []);
    const r = applyChanges(list, changes, idOf);
    if (s.domain === "indicators") this.indicators = r.list;
    else this.drawings[s.scope!] = r.list;
    return r.applied;
  };

  draw(next: Doc[], label = "draw", key?: string) {
    const changes = diffDocs(this.drawings[this.symbol] ?? [], next, idOf);
    this.drawings[this.symbol] = next;
    this.history.record(
      { domain: "drawings", scope: this.symbol, label, changes, key },
      this.shown,
    );
  }
  indicate(next: Doc[], label = "indicate") {
    const changes = diffDocs(this.indicators, next, idOf);
    this.indicators = next;
    this.history.record({ domain: "indicators", label, changes }, this.shown);
  }
  undo = () => this.history.run("undo", this.shown, this.apply);
  redo = () => this.history.run("redo", this.shown, this.apply);
  next = (dir: "undo" | "redo") => this.history.next(dir, this.shown)?.label;
}

describe("history", () => {
  it("goes back and forth through drawings and indicators in one order", () => {
    const c = new Chart();
    c.draw([line("a")], "add a");
    c.indicate([{ id: "rsi" }], "add rsi");
    c.draw([line("a", 2)], "move a");
    expect(c.undo().label).toBe("move a");
    expect(c.undo().label).toBe("add rsi");
    expect(c.drawings.BTC).toEqual([line("a")]);
    expect(c.indicators).toEqual([]);
    expect(c.next("undo")).toBe("add a");
    expect(c.next("redo")).toBe("add rsi");
    c.undo();
    expect(c.drawings.BTC).toEqual([]);
    expect(c.next("undo")).toBeUndefined();
    c.redo();
    c.redo();
    c.redo();
    expect(c.drawings.BTC).toEqual([line("a", 2)]);
    expect(c.indicators).toEqual([{ id: "rsi" }]);
    expect(c.next("redo")).toBeUndefined();
  });

  it("ignores steps that changed nothing", () => {
    const c = new Chart();
    c.draw([line("a")]);
    c.undo();
    c.draw([]);
    expect(c.next("undo")).toBeUndefined();
    expect(c.next("redo")).toBe("draw");
  });

  it("a new step ends the redo", () => {
    const c = new Chart();
    c.draw([line("a")]);
    c.undo();
    c.draw([line("b")], "add b");
    expect(c.next("redo")).toBeUndefined();
    expect(c.next("undo")).toBe("add b");
  });

  it("leaves the drawings of another symbol alone until it is shown again", () => {
    const c = new Chart();
    c.draw([line("a")], "add a");
    c.indicate([{ id: "rsi" }], "add rsi");
    c.symbol = "ETH";
    c.draw([line("e")], "add e");
    expect(c.undo().label).toBe("add e");
    expect(c.undo().label).toBe("add rsi");
    expect(c.next("undo")).toBeUndefined();
    expect(c.drawings.BTC).toEqual([line("a")]);
    c.symbol = "BTC";
    expect(c.undo().label).toBe("add a");
    // Drawing on another symbol keeps the redo of this one.
    c.symbol = "ETH";
    c.draw([line("f")]);
    c.symbol = "BTC";
    expect(c.next("redo")).toBe("add a");
  });

  it("skips steps another device made pointless and tries the one before", () => {
    const c = new Chart();
    c.draw([line("a")], "add a");
    c.draw([line("a"), line("b")], "add b");
    c.draw([line("a"), line("b", 2)], "move b");
    c.drawings.BTC = [line("a")]; // b deleted elsewhere
    expect(c.undo()).toEqual({ label: "add a", dropped: 2 });
    expect(c.drawings.BTC).toEqual([]);
  });

  it("says when nothing is left", () => {
    const c = new Chart();
    c.draw([line("a")]);
    c.drawings.BTC = [line("a", 5)];
    expect(c.undo()).toEqual({ dropped: 1 });
    expect(c.drawings.BTC).toEqual([line("a", 5)]);
    expect(c.next("redo")).toBeUndefined();
  });

  it("redoes only what the undo could take back", () => {
    const c = new Chart();
    c.draw([line("a", 1, { color: "red" })]);
    c.draw([line("a", 1, { color: "blue" })], "colour");
    c.drawings.BTC = [line("a", 9, { color: "blue" })]; // moved elsewhere
    c.undo();
    expect(c.drawings.BTC).toEqual([line("a", 9, { color: "red" })]);
    c.redo();
    expect(c.drawings.BTC).toEqual([line("a", 9, { color: "blue" })]);
  });

  it("joins steps with the same key", () => {
    const c = new Chart();
    c.draw([line("note", 1, { text: "Text" })], "add note", "new note");
    c.draw([line("note", 1, { text: "Buy here" })], "edit text", "new note");
    expect(c.undo().label).toBe("add note");
    expect(c.drawings.BTC).toEqual([]);
    c.redo();
    expect(c.drawings.BTC).toEqual([line("note", 1, { text: "Buy here" })]);
  });

  it("keeps the newest steps only", () => {
    const c = new Chart();
    for (let i = 1; i <= 7; i++) c.draw([line("a", i)], `step ${i}`);
    let n = 0;
    while (c.undo().label) n++;
    expect(n).toBe(5);
    expect(c.drawings.BTC).toEqual([line("a", 2)]);
  });
});

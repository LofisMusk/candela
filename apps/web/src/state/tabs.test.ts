import { describe, expect, it } from "vitest";
import { DEFAULT_CONTENT, type LayoutContent } from "./layoutDoc";
import {
  ONE_TAB,
  cleanName,
  closeTab,
  dropIndex,
  followLayouts,
  initialTabs,
  leavesWindow,
  moveTab,
  newLayoutName,
  newTabContent,
  openTab,
  otherLayouts,
  parseTabs,
  renameTab,
  selectTab,
  serializeTabs,
  type Tabs,
} from "./tabs";

const t = (ids: string[], active = ids[0]!): Tabs => ({
  tabs: ids.map((id) => ({ id, name: id.toUpperCase() })),
  active,
});
const ids = (x: Tabs) => x.tabs.map((o) => o.id);

describe("stored tabs", () => {
  it("reads back what it wrote", () => {
    const x = t(["default", "tab-1"], "tab-1");
    expect(parseTabs(serializeTabs(x))).toEqual(x);
  });

  it("refuses other versions and broken text", () => {
    expect(
      parseTabs('{"version":2,"tabs":[{"id":"a","name":"A"}],"active":"a"}'),
    ).toBeUndefined();
    expect(parseTabs("{")).toBeUndefined();
    expect(parseTabs(null)).toBeUndefined();
    expect(parseTabs('{"version":1,"tabs":[],"active":"a"}')).toBeUndefined();
  });

  it("drops bad and repeated ids, and fixes names and the tab in front", () => {
    const raw = JSON.stringify({
      version: 1,
      tabs: [
        { id: "a", name: "  First   one " },
        { id: "a", name: "again" },
        { id: "has space", name: "x" },
        { id: "b", name: "" },
        { id: "c" },
      ],
      active: "gone",
    });
    expect(parseTabs(raw)).toEqual({
      tabs: [
        { id: "a", name: "First one" },
        { id: "b", name: "Layout" },
        { id: "c", name: "Layout" },
      ],
      active: "a",
    });
  });
});

describe("initialTabs", () => {
  const session = t(["default", "s"], "s");
  const last = t(["default", "l"], "l");

  it("prefers the window's own tabs, then the device's last ones, then the default", () => {
    expect(initialTabs({ session, last })).toBe(session);
    expect(initialTabs({ last })).toBe(last);
    expect(initialTabs({})).toBe(ONE_TAB);
  });

  it("opens only the layout of the address, with a known name", () => {
    expect(initialTabs({ url: "l", session, last })).toEqual({
      tabs: [{ id: "l", name: "L" }],
      active: "l",
    });
    expect(initialTabs({ url: "new" })).toEqual({
      tabs: [{ id: "new", name: "Layout" }],
      active: "new",
    });
  });

  it("ignores an address that is no layout id", () => {
    expect(initialTabs({ url: "../x", last })).toBe(last);
    expect(initialTabs({ url: "", last })).toBe(last);
  });
});

describe("changing tabs", () => {
  it("opens a new tab right of the one in front", () => {
    const x = openTab(t(["a", "b", "c"], "a"), { id: "n", name: "N" });
    expect(ids(x)).toEqual(["a", "n", "b", "c"]);
    expect(x.active).toBe("n");
  });

  it("brings an open tab to the front instead of opening it twice", () => {
    const x = openTab(t(["a", "b"]), { id: "b", name: "B" });
    expect(ids(x)).toEqual(["a", "b"]);
    expect(x.active).toBe("b");
  });

  it("closing the tab in front shows the one on its right, else the one on its left", () => {
    expect(closeTab(t(["a", "b", "c"], "b"), "b")).toEqual(t(["a", "c"], "c"));
    expect(closeTab(t(["a", "b", "c"], "c"), "c")).toEqual(t(["a", "b"], "b"));
    expect(closeTab(t(["a", "b", "c"], "a"), "c")).toEqual(t(["a", "b"], "a"));
  });

  it("keeps the last tab", () => {
    const one = t(["a"]);
    expect(closeTab(one, "a")).toBe(one);
  });

  it("moves a tab to a place among the others", () => {
    expect(ids(moveTab(t(["a", "b", "c"]), "a", 2))).toEqual(["b", "c", "a"]);
    expect(ids(moveTab(t(["a", "b", "c"]), "c", 0))).toEqual(["c", "a", "b"]);
    expect(ids(moveTab(t(["a", "b", "c"]), "b", 9))).toEqual(["a", "c", "b"]);
    const x = t(["a", "b"]);
    expect(moveTab(x, "a", 0)).toBe(x);
  });

  it("selects only open tabs", () => {
    expect(selectTab(t(["a", "b"]), "b").active).toBe("b");
    const x = t(["a"]);
    expect(selectTab(x, "zz")).toBe(x);
  });

  it("renames with a clean name and leaves an empty one alone", () => {
    expect(renameTab(t(["a"]), "a", "  Swing   trades ").tabs[0]!.name).toBe(
      "Swing trades",
    );
    const x = t(["a"]);
    expect(renameTab(x, "a", "   ")).toBe(x);
    expect(renameTab(x, "a", "A")).toBe(x);
    expect(cleanName("x".repeat(150))).toHaveLength(100);
  });
});

describe("followLayouts", () => {
  const list = (...l: [string, string, boolean?][]) =>
    l.map(([id, name, deleted]) => ({ id, name, deleted: !!deleted }));

  it("takes the names of the account", () => {
    const x = followLayouts(
      t(["default", "a"]),
      list(["default", "Main"], ["a", "Futures"]),
    );
    expect(x.tabs.map((o) => o.name)).toEqual(["Main", "Futures"]);
  });

  it("closes layouts deleted elsewhere and shows the next tab", () => {
    const x = followLayouts(
      t(["default", "a", "b"], "a"),
      list(["default", "D"], ["a", "A", true], ["b", "B"]),
    );
    expect(ids(x)).toEqual(["default", "b"]);
    expect(x.active).toBe("b");
  });

  it("closes layouts the account does not have, but never the default one", () => {
    const x = followLayouts(t(["default", "a"], "a"), list());
    expect(x).toEqual({ tabs: [{ id: "default", name: "DEFAULT" }], active: "default" });
  });

  it("opens the default layout when nothing is left", () => {
    expect(followLayouts(t(["a"]), list(["a", "A", true]))).toBe(ONE_TAB);
  });

  it("changes nothing when nothing changed", () => {
    const x = t(["default", "a"]);
    expect(followLayouts(x, list(["default", "DEFAULT"], ["a", "A"]))).toBe(x);
  });

  it("lists the layouts that are not open", () => {
    expect(
      otherLayouts(t(["default"]), list(["default", "D"], ["a", "A"], ["b", "B", true])),
    ).toEqual([{ id: "a", name: "A", deleted: false }]);
  });
});

describe("new tabs", () => {
  it("names a layout with the first free number", () => {
    expect(newLayoutName(["Default"])).toBe("Layout 2");
    expect(newLayoutName(["Default", "layout 2", "Layout 3"])).toBe("Layout 4");
  });

  it("shows one chart with the symbol and interval of the chart in front", () => {
    const from: LayoutContent = {
      ...DEFAULT_CONTENT,
      kind: DEFAULT_CONTENT.kind,
      shown: ["default", "chart-2"],
      charts: [
        { ...DEFAULT_CONTENT.charts[0]!, indicators: [] },
        {
          ...DEFAULT_CONTENT.charts[0]!,
          id: "chart-2",
          symbol: "CME:NQ1!",
          timeframe: "5",
          compare: { items: [{ symbol: "CME:ES1!" }] } as never,
          indicators: [{ uid: "x" } as never],
        },
      ],
    };
    const c = newTabContent(from, "chart-2");
    expect(c.shown).toEqual(["default"]);
    expect(c.charts).toHaveLength(1);
    expect(c.charts[0]).toMatchObject({
      id: "default",
      symbol: "CME:NQ1!",
      timeframe: "5",
      compare: { items: [] },
      indicators: [],
    });
  });
});

describe("dragging", () => {
  it("counts the tabs left of the pointer", () => {
    expect(dropIndex([50, 150, 250], 10)).toBe(0);
    expect(dropIndex([50, 150, 250], 160)).toBe(2);
    expect(dropIndex([50, 150, 250], 900)).toBe(3);
  });

  it("leaves the window outside it or far from the strip", () => {
    const strip = { left: 0, top: 0, right: 1000, bottom: 30 };
    const view = { width: 1000, height: 800 };
    expect(leavesWindow({ x: 300, y: 20 }, strip, view)).toBe(false);
    expect(leavesWindow({ x: 300, y: 80 }, strip, view)).toBe(false);
    expect(leavesWindow({ x: 300, y: 120 }, strip, view)).toBe(true);
    expect(leavesWindow({ x: -5, y: 10 }, strip, view)).toBe(true);
    expect(leavesWindow({ x: 300, y: -1 }, strip, view)).toBe(true);
  });
});

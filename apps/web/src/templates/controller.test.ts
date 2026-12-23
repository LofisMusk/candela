import { createRoot } from "solid-js";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import { createTemplates, type TemplateItem } from "./controller";

/** A server with versions, as docs/api-templates.md describes it. */
function setup(cached?: TemplateItem[]) {
  let list: TemplateItem[] = [{ id: "a", name: "Trend", version: 3 }];
  let n = 0;
  const check = (id: string, version: number) => {
    if ((list.find((t) => t.id === id)?.version ?? 0) !== version)
      throw new ApiError(412, "version_conflict", "Conflict");
  };
  const put = vi.fn(async (id: string, version: number, name: string, _: boolean) => {
    check(id, version);
    list = [...list.filter((t) => t.id !== id), { id, name, version: version + 1 }];
  });
  const remove = vi.fn(async (id: string, version: number) => {
    check(id, version);
    list = list.filter((t) => t.id !== id);
  });
  const load = vi.fn(async () => list);
  const m = createRoot(() =>
    createTemplates({ cached, load, put, remove, newId: () => `new${++n}` }),
  );
  const names = () => m.items().map((t) => t.name);
  const elsewhere = (next: TemplateItem[]) => void (list = next);
  return { m, put, remove, load, names, elsewhere };
}
const loaded = (m: { loading: () => boolean }) =>
  vi.waitFor(() => expect(m.loading()).toBe(false));

describe("a list of templates", () => {
  it("shows what was seen last until the server answers", async () => {
    const { m, names } = setup([{ id: "old", name: "Old", version: 1 }]);
    expect(names()).toEqual(["Old"]);
    await loaded(m);
    expect(names()).toEqual(["Trend"]);
  });

  it("saves under a new name", async () => {
    const { m, put, names } = setup();
    await loaded(m);
    m.setName("  Support ");
    expect(await m.save()).toBe(true);
    expect(put).toHaveBeenCalledWith("new1", 0, "Support", true);
    expect(names()).toEqual(["Trend", "Support"]);
    expect(m.name()).toBe("");
  });

  it("asks before it overwrites a template of that name", async () => {
    const { m, put } = setup();
    await loaded(m);
    m.setName("trend");
    expect(await m.save()).toBe(false);
    expect(put).not.toHaveBeenCalled();
    expect(m.ask()?.kind).toBe("overwrite");
    expect(await m.confirm()).toBe(true);
    expect(put).toHaveBeenCalledWith("a", 3, "Trend", true);
    expect(m.ask()).toBeUndefined();
  });

  it("renames without touching the content", async () => {
    const { m, put, names, elsewhere } = setup();
    elsewhere([
      { id: "a", name: "Trend", version: 3 },
      { id: "b", name: "Range", version: 1 },
    ]);
    await loaded(m);
    await m.run(async () => undefined);
    m.rename(
      m.items().find((t) => t.id === "a")!,
      "range",
    );
    await vi.waitFor(() => expect(m.busy()).toBe(false));
    expect(put).toHaveBeenCalledWith("a", 3, "range (2)", false);
    expect(names()).toContain("range (2)");
  });

  it("reports a change on another device and shows the new state", async () => {
    const { m, remove, names, elsewhere } = setup();
    await loaded(m);
    elsewhere([{ id: "a", name: "Renamed", version: 4 }]);
    m.setAsk({ kind: "delete", template: m.items()[0]! });
    expect(await m.confirm()).toBe(false);
    expect(remove).toHaveBeenCalledWith("a", 3);
    expect(m.error()).toContain("another device");
    expect(names()).toEqual(["Renamed"]);
  });

  it("keeps the list when the server cannot be reached", async () => {
    const { m, load, names } = setup();
    await loaded(m);
    load.mockRejectedValue(new Error("offline"));
    expect(await m.run(async () => undefined)).toBe(true);
    expect(names()).toEqual(["Trend"]);
    expect(m.error()).toBeTruthy();
  });
});

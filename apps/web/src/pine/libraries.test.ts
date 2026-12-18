import { describe, expect, it } from "vitest";
import { LibraryCache } from "./libraries";
import { importOptions, importPrefix, type ImportableLibrary } from "./libraryImports";

describe("LibraryCache", () => {
  it("knows sources and refusals", () => {
    const c = new LibraryCache({ "alice/Geo/1": "src1" });
    expect(c.missing(["alice/Geo/1", "alice/Geo/2", "alice/Geo/2"])).toEqual([
      "alice/Geo/2",
    ]);
    expect(
      c.add({
        libraries: [{ path: "alice/Geo/2", source: "src2" }],
        errors: [
          { path: "bob/X/1", message: "not found, or not published by its owner" },
        ],
      }),
    ).toBe(true);
    expect(c.missing(["alice/Geo/2", "bob/X/1"])).toEqual([]);
    expect(c.errors.get("bob/X/1")).toContain("not published");
    expect(c.toJSON()).toEqual({ "alice/Geo/1": "src1", "alice/Geo/2": "src2" });
    // The same answer again is nothing new.
    expect(
      c.add({ libraries: [{ path: "alice/Geo/2", source: "src2" }], errors: [] }),
    ).toBe(false);
    c.clearErrors();
    expect(c.missing(["bob/X/1"])).toEqual(["bob/X/1"]);
  });
});

describe("import completion", () => {
  const libs: ImportableLibrary[] = [
    {
      owner: "alice",
      name: "Geo",
      latest_version: 3,
      mine: true,
      exports: [{ kind: "function", name: "mid", signature: "mid(float a, float b)" }],
    },
    { owner: "bob", name: "Bands", latest_version: 1, mine: false, exports: [] },
  ];

  it("finds the path being typed", () => {
    expect(importPrefix("import ali")).toEqual({ from: 7, text: "ali" });
    expect(importPrefix("import ")).toEqual({ from: 7, text: "" });
    expect(importPrefix("import alice/Geo/1 as g")).toBeUndefined();
    expect(importPrefix("x = 1")).toBeUndefined();
  });

  it("offers latest versions, then older ones", () => {
    expect(importOptions("", libs).map((o) => o.label)).toEqual([
      "alice/Geo/3",
      "bob/Bands/1",
    ]);
    expect(importOptions("B", libs).map((o) => o.label)).toEqual(["bob/Bands/1"]);
    const geo = importOptions("alice/Geo/", libs);
    expect(geo.map((o) => o.label)).toEqual([
      "alice/Geo/3",
      "alice/Geo/2",
      "alice/Geo/1",
    ]);
    expect(geo[0]).toMatchObject({
      detail: "latest · your library",
      info: "mid(float a, float b)",
    });
    expect(importOptions("bob", libs)[0]?.detail).toBe("latest · by bob");
  });
});

import { describe, expect, it } from "vitest";
import { routerBase, stripBase, withBase } from "./basePath";

describe("base path helpers", () => {
  it("give the router's base", () => {
    expect(routerBase("/")).toBe("");
    expect(routerBase("/candela/")).toBe("/candela");
  });

  it("strip the base from full paths", () => {
    expect(stripBase("/settings/account", "/")).toBe("/settings/account");
    expect(stripBase("/candela/settings/account", "/candela/")).toBe("/settings/account");
    expect(stripBase("/candela/", "/candela/")).toBe("/");
    expect(stripBase("/candela", "/candela/")).toBe("/");
    // Not a prefix match on a longer segment.
    expect(stripBase("/candelabra/x", "/candela/")).toBe("/candelabra/x");
  });

  it("build paths under the base", () => {
    expect(withBase("sw.js", "/")).toBe("/sw.js");
    expect(withBase("sw.js", "/candela/")).toBe("/candela/sw.js");
    expect(withBase("/reset-password", "/candela/")).toBe("/candela/reset-password");
  });
});

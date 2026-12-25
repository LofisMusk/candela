import { afterEach, describe, expect, it, vi } from "vitest";
import { desktopShell, openAppWindow } from "./shell";

const g = globalThis as { candelaShell?: unknown; open?: unknown };
afterEach(() => {
  delete g.candelaShell;
  vi.unstubAllGlobals();
});

describe("the desktop shell", () => {
  it("is there only with a post function and a version", () => {
    expect(desktopShell()).toBeUndefined();
    g.candelaShell = { version: 1 };
    expect(desktopShell()).toBeUndefined();
    g.candelaShell = { version: 0, post: () => {} };
    expect(desktopShell()).toBeUndefined();
    g.candelaShell = { version: 1, platform: "macos", post: () => {} };
    expect(desktopShell()?.platform).toBe("macos");
  });

  it("opens a window of the app through it, with the app path", () => {
    const post = vi.fn();
    g.candelaShell = { version: 1, platform: "macos", post };
    const open = vi.fn();
    vi.stubGlobal("open", open);
    openAppWindow("/?layout=tab-1");
    expect(post).toHaveBeenCalledWith({
      v: 1,
      type: "openWindow",
      path: "/?layout=tab-1",
    });
    expect(open).not.toHaveBeenCalled();
  });

  it("opens a browser tab under the base without it", () => {
    const open = vi.fn();
    vi.stubGlobal("open", open);
    openAppWindow("/?layout=tab-1");
    expect(open).toHaveBeenCalledWith(
      `${import.meta.env.BASE_URL}?layout=tab-1`,
      "_blank",
    );
  });
});

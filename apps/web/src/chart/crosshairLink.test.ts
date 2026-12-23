import { describe, expect, it, vi } from "vitest";

vi.mock("../state/workspace", () => ({ chartList: {} }));

import { CrosshairLink } from "./crosshairLink";

function open(link: CrosshairLink) {
  const c = {
    own: undefined as number | undefined,
    linked: undefined as number | undefined,
    frames: 0,
    crosshairTime: () => c.own,
    linkCrosshair: (t: number | undefined) => void (c.linked = t),
  };
  return Object.assign(
    c,
    link.bind(c, () => c.frames++),
  );
}

describe("CrosshairLink", () => {
  it("marks the time on the other charts, until the pointer leaves", () => {
    const link = new CrosshairLink(() => true);
    const [a, b, c] = [open(link), open(link), open(link)];
    a.own = 5;
    a.poll();
    b.poll();
    expect([a.linked, b.linked, c.linked]).toEqual([undefined, 5, 5]);
    // Nothing new: nothing to draw.
    const { frames } = b;
    a.poll();
    expect(b.frames).toBe(frames);
    a.own = undefined;
    a.poll();
    expect([b.linked, c.linked]).toEqual([undefined, undefined]);
  });

  it("follows the pointer to another chart, whichever draws first", () => {
    const link = new CrosshairLink(() => true);
    const [a, b, c] = [open(link), open(link), open(link)];
    a.own = 5;
    a.poll();
    a.own = undefined;
    b.own = 7;
    b.poll();
    a.poll();
    expect([a.linked, b.linked, c.linked]).toEqual([7, undefined, 7]);
    b.unbind();
    expect([a.linked, c.linked]).toEqual([undefined, undefined]);
  });

  it("can be off", () => {
    let on = true;
    const link = new CrosshairLink(() => on);
    const [a, b] = [open(link), open(link)];
    a.own = 5;
    a.poll();
    on = false;
    a.poll();
    expect(b.linked).toBeUndefined();
  });
});

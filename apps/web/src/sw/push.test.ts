import { describe, expect, it } from "vitest";
import { inAppPath, notificationTarget, parsePushPayload } from "./push";

const ORIGIN = "https://candela.example.com";

describe("parsePushPayload", () => {
  it("reads the server's payload", () => {
    expect(
      parsePushPayload({
        title: "BINANCE:BTCUSDT crossed 100000",
        body: "Price 100012.5 crossed above 100000 on 1m",
        url: "/?symbol=BINANCE:BTCUSDT",
        tag: "alert-1",
      }),
    ).toEqual({
      title: "BINANCE:BTCUSDT crossed 100000",
      body: "Price 100012.5 crossed above 100000 on 1m",
      url: "/?symbol=BINANCE:BTCUSDT",
      tag: "alert-1",
    });
  });

  it("falls back for missing or odd fields", () => {
    expect(parsePushPayload({ body: "x", url: 5, tag: "" })).toEqual({
      title: "Candela",
      body: "x",
    });
    expect(parsePushPayload("plain text")).toEqual({
      title: "Candela",
      body: "plain text",
    });
    expect(parsePushPayload(null)).toEqual({ title: "Candela", body: "" });
  });
});

describe("notificationTarget", () => {
  it("resolves paths against the app origin", () => {
    expect(notificationTarget("/?symbol=X", ORIGIN)).toBe(`${ORIGIN}/?symbol=X`);
    expect(notificationTarget("settings/notifications", ORIGIN)).toBe(
      `${ORIGIN}/settings/notifications`,
    );
  });

  it("keeps absolute http(s) URLs", () => {
    expect(notificationTarget("https://other.example/a", ORIGIN)).toBe(
      "https://other.example/a",
    );
  });

  it("opens the start page for anything else", () => {
    expect(notificationTarget(undefined, ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("javascript:alert(1)", ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("data:text/html,x", ORIGIN)).toBe(`${ORIGIN}/`);
    expect(notificationTarget("http://[bad", ORIGIN)).toBe(`${ORIGIN}/`);
  });
});

describe("inAppPath", () => {
  it("routes same-origin targets inside the app", () => {
    expect(inAppPath(`${ORIGIN}/a?b=1#c`, ORIGIN)).toBe("/a?b=1#c");
    expect(inAppPath("https://other.example/a", ORIGIN)).toBeNull();
  });
});

describe("under a base path (GitHub Pages)", () => {
  const SCOPE = "https://lofismusk.github.io/candela/";

  it("opens server links inside the app", () => {
    expect(notificationTarget(undefined, SCOPE)).toBe(SCOPE);
    expect(notificationTarget("/?symbol=X&alert=1", SCOPE)).toBe(
      `${SCOPE}?symbol=X&alert=1`,
    );
    expect(notificationTarget("https://lofismusk.github.io/?symbol=X", SCOPE)).toBe(
      `${SCOPE}?symbol=X`,
    );
    expect(notificationTarget(`${SCOPE}settings/notifications`, SCOPE)).toBe(
      `${SCOPE}settings/notifications`,
    );
    expect(notificationTarget("https://lofismusk.github.io/candela", SCOPE)).toBe(
      "https://lofismusk.github.io/candela",
    );
    expect(notificationTarget("javascript:alert(1)", SCOPE)).toBe(SCOPE);
  });

  it("routes with paths the router expects (without the base)", () => {
    expect(inAppPath(`${SCOPE}?symbol=X#h`, SCOPE)).toBe("/?symbol=X#h");
    expect(inAppPath(`${SCOPE}settings/notifications`, SCOPE)).toBe(
      "/settings/notifications",
    );
    expect(inAppPath("https://lofismusk.github.io/candela", SCOPE)).toBe("/");
    expect(inAppPath("https://lofismusk.github.io/other/x", SCOPE)).toBeNull();
    expect(inAppPath("https://other.example/candela/", SCOPE)).toBeNull();
  });
});
